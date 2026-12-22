//! Hosts: connecting, listing, and their settings.

use std::sync::Arc;
use std::time::Instant;

use noc_config::{HostConfig, Hosts, SftpHost};
use noc_ops::Algorithm;
use noc_ssh::askpass::PromptKind;
use noc_vfs::{Location, RemotePath};
use secrecy::SecretString;
use tokio_util::sync::CancellationToken;

use crate::i18n::fl;
use crate::tui::cd;
use crate::tui::cells::{self};
use crate::tui::configuration::{run_of, run_text};
use crate::tui::describe::{self, Reason};
use crate::tui::dialog::{Ask, Button, Dialog, DialogEvent, Problem, Reply, Text};
use crate::tui::keymap::Action;
use crate::tui::machine::Identity;
use crate::tui::menu::LocationMenu;
use crate::tui::panel::{
    Destination, Failure, HostState, HostStatus, ListError, ListErrorKind, ListRequest, Listed,
};
use crate::tui::places::volume_of;
use crate::tui::tabs::PanelId;
use crate::tui::tasks::HostHandle;
use crate::tui::window::Tone;

use super::{
    Again, Answer, App, Edited, Effect, HOST_OTHER_DIR, HOST_RUN, HOST_START_DIR, Host, Message,
    Open, Purpose, Side, Silence, Then, Way, cd_text, names_an_entry, parse_expected, waits_for,
};

impl App {
    /// Opens the dialog of F4 on the host `name`: its settings from `hosts.toml`.
    pub(super) fn ask_edit_host(&mut self, name: String) {
        let old = self.host_settings.get(&name).cloned();
        let sftp = match &old {
            Some(HostConfig::Sftp(sftp)) => sftp.clone(),
            None => SftpHost::default(),
        };
        let current = [self.active, self.active.other()]
            .into_iter()
            .find_map(|side| match self.panel(side).location() {
                Location::Remote { host, path } if *host == name && !path.as_bytes().is_empty() => {
                    Some(String::from_utf8_lossy(path.as_bytes()).into_owned())
                }
                _ => None,
            });
        let text = |value: &Option<String>| value.clone().unwrap_or_default();
        let fields = [
            (fl!("host-start-dir"), text(&sftp.start_dir)),
            (fl!("host-other-dir"), text(&sftp.other_dir)),
            (fl!("host-run"), sftp.run.as_ref().map_or_default(run_text)),
        ];
        let checks = [(fl!("host-remember-dir"), sftp.remember_dir)];
        let mut buttons = vec![Button::Ok, Button::Cancel];
        if current.is_some() {
            buttons.insert(1, Button::UseCurrent);
        }
        let title = fl!("host-edit-title", host = cells::sanitize(name.as_bytes()));
        let dialog = Dialog::fields(&title, &fields, &checks, buttons)
            .with_placeholder(HOST_START_DIR, &fl!("host-start-dir-placeholder"))
            .with_placeholder(HOST_OTHER_DIR, &fl!("host-other-dir-placeholder"))
            .with_placeholder(HOST_RUN, &run_text(&self.config.shell.run));
        self.dialogs.push_back(Open {
            dialog,
            purpose: Purpose::EditHost { name, old, current },
        });
    }

    /// Whether the dialog in front stays open after `event`: Use Current fills in a field, and
    /// OK on host settings that are not valid, or on an expected checksum that is none, shows
    /// why over it.
    pub(super) fn keeps_open(&mut self, event: DialogEvent) -> bool {
        let Some(Open { dialog, purpose }) = self.dialogs.front_mut() else {
            return false;
        };
        let current = match purpose {
            Purpose::EditHost { current, .. } => current,
            // Without a name, OK does nothing; a rename takes a name in its directory alone.
            Purpose::ConflictRename { question } => {
                if event != DialogEvent::Pressed(Button::Ok) {
                    return false;
                }
                let text = dialog.text();
                if text.trim().is_empty() {
                    return true;
                }
                let renames = matches!(
                    question.purpose,
                    Purpose::Conflict {
                        answer: Answer::Rename { .. },
                        ..
                    }
                );
                if !renames || names_an_entry(text) {
                    return false;
                }
                let name = cells::sanitize(text.as_bytes());
                self.show_error_over(&fl!("rename-invalid", name = name));
                return true;
            }
            Purpose::Checksum { expect: true, .. } if event == DialogEvent::Pressed(Button::Ok) => {
                let typed = dialog.text().trim();
                if typed.is_empty() || parse_expected(typed, Algorithm::Sha256).is_some() {
                    return false;
                }
                let text = cells::sanitize(typed.as_bytes());
                self.show_error_over(&fl!("checksum-expected-invalid", text = text));
                return true;
            }
            _ => return false,
        };
        match event {
            DialogEvent::Pressed(Button::UseCurrent) => {
                if let Some(current) = current {
                    dialog.set_text(HOST_START_DIR, current);
                }
                true
            }
            DialogEvent::Pressed(Button::Ok) => {
                let other_dir = dialog.text_of(HOST_OTHER_DIR).trim();
                if !other_dir.is_empty() && noc_config::local_dir(other_dir, &self.home).is_none() {
                    self.show_error_over(&fl!("host-other-dir-invalid"));
                    return true;
                }
                let run = dialog.text_of(HOST_RUN).trim();
                if let Err(reason) = (!run.is_empty()).then(|| run_of(run)).transpose() {
                    self.show_error_over(&fl!("host-run-invalid", reason = reason));
                    return true;
                }
                false
            }
            _ => false,
        }
    }

    /// Takes the end of an [`Effect::SaveHost`]: the host settings now, which the location menu
    /// shows at once, or why they could not be saved.
    pub(crate) fn host_saved(
        &mut self,
        name: String,
        host: Option<HostConfig>,
        result: Result<Arc<Hosts>, Reason>,
    ) -> Vec<Effect> {
        match result {
            Ok(hosts) => {
                self.host_settings = hosts;
                self.reload_menu()
            }
            Err(reason) => {
                let problem = Problem::new(fl!("host-save-error"), reason.sanitized());
                self.show_problem_way(&problem, Way::Again(Again::SaveHost { name, host }));
                Vec::new()
            }
        }
    }

    /// Sends `panel` to `destination`.
    pub(super) fn go(&mut self, panel: PanelId, destination: Destination) -> Vec<Effect> {
        let Some(shown) = self.panel_of_mut(panel) else {
            return Vec::new();
        };
        let request = shown.go(destination);
        self.open(panel, request)
    }

    /// Sends a new request of `panel`. Opening a host sends the panel that shows on the other
    /// side to the host's `other_dir`, if it has one.
    pub(super) fn open(&mut self, panel: PanelId, request: ListRequest) -> Vec<Effect> {
        let other_dir = match &request.location {
            Location::Remote { host, path } if path.as_bytes().is_empty() => self
                .host_settings
                .get(host)
                .and_then(HostConfig::other_dir)
                .and_then(|dir| noc_config::local_dir(dir, &self.home)),
            _ => None,
        };
        let mut effects = self.route(panel, request);
        if let Some(dir) = other_dir {
            let other = panel.side.other();
            let request = self
                .panel_mut(other)
                .go(Destination::to(Location::Local(dir)));
            effects.extend(self.route(self.shown(other), request));
        }
        effects
    }

    /// Sends a panel's request where it can be answered. A host that is not connected gets
    /// connected first; its panels' requests go out once it is. Opening a host with
    /// `remember_dir` resumes its last directory.
    pub(super) fn route(&mut self, panel: PanelId, mut request: ListRequest) -> Vec<Effect> {
        if let Location::Remote { host, path } = &request.location
            && path.as_bytes().is_empty()
            && self
                .host_settings
                .get(host)
                .is_some_and(HostConfig::remember_dir)
        {
            request.resume = self.last_dirs.get(host).cloned();
        }
        let Location::Remote { host, .. } = &request.location else {
            return vec![Effect::List {
                panel,
                request,
                host: None,
            }];
        };
        match self.hosts.get(host) {
            Some(Host::Connected { handle, .. }) => {
                let host = Some(handle.clone());
                vec![Effect::List {
                    panel,
                    request,
                    host,
                }]
            }
            Some(Host::Connecting { .. } | Host::Stalled { .. }) => Vec::new(),
            None => {
                let host = host.clone();
                self.connect(&host)
            }
        }
    }

    /// Starts connecting to `host`, which is not connected.
    pub(super) fn connect(&mut self, host: &str) -> Vec<Effect> {
        self.failed.remove(host);
        self.connections += 1;
        let connection = self.connections;
        let stop = CancellationToken::new();
        let state = Host::Connecting {
            connection,
            stop: stop.clone(),
            declined: Vec::new(),
        };
        self.hosts.insert(host.to_owned(), state);
        vec![Effect::Connect {
            host: host.to_owned(),
            connection,
            stop,
        }]
    }

    /// Stops what the panel on `side` waits for. Giving up a connection affects every panel
    /// and job on the host.
    pub(super) fn cancel(&mut self, side: Side) -> Vec<Effect> {
        let Some(request) = self.panel(side).pending_request() else {
            return Vec::new();
        };
        if let Location::Remote { host, .. } = request.location
            && matches!(self.hosts.get(&host), Some(Host::Connecting { .. }))
        {
            return self.ask_disconnect(&host);
        }
        self.panel_mut(side).cancel();
        Vec::new()
    }

    /// The host that F4 and F8 act on: the one under the cursor of the location menu, else the
    /// one the active panel shows.
    pub(super) fn chosen_host(&self) -> Option<String> {
        if let Some(menu) = &self.menu {
            return menu.chosen_host().map(str::to_owned);
        }
        match self.panel(self.active).location() {
            Location::Remote { host, .. } => Some(host.clone()),
            Location::Local(_) => None,
        }
    }

    /// Closes the connection to the host that F8 acts on, or stops connecting to it.
    pub(super) fn disconnect_chosen(&mut self) -> Vec<Effect> {
        match self.chosen_host() {
            Some(host) => self.ask_disconnect(&host),
            None => Vec::new(),
        }
    }

    /// Asks before a disconnect or a cancelled connection attempt stops jobs (ADR 0103).
    pub(super) fn ask_disconnect(&mut self, host: &str) -> Vec<Effect> {
        if self.jobs_on(host) == 0 {
            return self.disconnect(host);
        }
        self.ask_stop_jobs(host, None);
        Vec::new()
    }

    /// The host whose jobs `event` would stop by giving up a connection or cancelling an ssh
    /// prompt during reconnection.
    pub(super) fn stops_jobs(&self, open: &Open, event: DialogEvent) -> Option<String> {
        let host = match &open.purpose {
            Purpose::Ssh {
                host, stops: true, ..
            } if matches!(
                event,
                DialogEvent::Cancelled | DialogEvent::Pressed(Button::Cancel)
            ) && matches!(self.hosts.get(host), Some(Host::Connecting { .. })) =>
            {
                host
            }
            Purpose::Reconnect { host, .. }
                if event != DialogEvent::Pressed(Button::Retry)
                    && matches!(self.hosts.get(host), Some(Host::Stalled { .. })) =>
            {
                host
            }
            Purpose::Silent(silence)
                if !matches!(
                    event,
                    DialogEvent::Pressed(Button::Wait | Button::Reconnect)
                ) && self.is_connection(&silence.host, silence.connection) =>
            {
                &silence.host
            }
            _ => return None,
        };
        (self.jobs_on(host) > 0).then(|| host.clone())
    }

    /// Hold the original prompt and its answer until the user agrees to stop the jobs.
    pub(super) fn ask_stop_jobs(&mut self, host: &str, held: Option<(Box<Open>, DialogEvent)>) {
        let shown = cells::sanitize(host.as_bytes());
        let message = fl!("disconnect-jobs", count = self.jobs_on(host), host = shown);
        let buttons = vec![Button::Yes, Button::No];
        let title = fl!("disconnect-title");
        let dialog = Dialog::question(&title, &message, buttons, 1, Tone::Warning);
        self.dialogs.push_front(Open {
            dialog,
            purpose: Purpose::Disconnect {
                host: host.to_owned(),
                held,
            },
        });
    }

    /// How many jobs work on `host`, waiting or not.
    fn jobs_on(&self, host: &str) -> usize {
        (self.jobs.iter())
            .filter(|job| job.hosts.iter().any(|on| on == host))
            .count()
    }

    /// Closes the connection to `host`, or stops connecting to it. Panels on that host stay
    /// there, with their entries toned down, until they read their directories again.
    pub(super) fn disconnect(&mut self, host: &str) -> Vec<Effect> {
        self.forget_silence(host);
        let mut effects = self.forget_pending(host);
        effects.extend(self.end_jobs_on(host));
        let Some(state) = self.hosts.remove(host) else {
            return effects;
        };
        state.stop();
        self.edit_connection(host, false);
        for panel in self.panels_mut() {
            if matches!(state, Host::Connected { .. }) {
                panel.drop_host(host);
            } else if waits_for(panel, host) {
                panel.cancel();
            }
        }
        self.sync_connected();
        effects
    }

    /// Takes the address, the user, and the `ProxyJump`, if any, that `ssh -G` gave for a host.
    pub(crate) fn resolved(
        &mut self,
        host: String,
        address: String,
        user: &str,
        jump: Option<String>,
    ) {
        let known = &mut self.ssh_g;
        known
            .users
            .insert(host.clone(), cells::sanitize(user.as_bytes()));
        match jump {
            Some(jump) => known
                .jumps
                .insert(host.clone(), cells::sanitize(jump.as_bytes())),
            None => known.jumps.remove(&host),
        };
        known.resolving.remove(&host);
        known.unresolved.remove(&host);
        known.addresses.insert(host, address);
        if let Some(menu) = &mut self.menu {
            menu.set_addresses(self.ssh_g.addresses.clone());
        }
    }

    /// Takes that `ssh -G` runs for `host`, from the location menu.
    pub(crate) fn resolving(&mut self, host: String) {
        self.ssh_g.resolving.insert(host);
    }

    /// Takes that `ssh -G` failed for `host`; it does not run for it again until `R` in the
    /// location menu.
    pub(crate) fn not_resolved(&mut self, host: String) {
        self.ssh_g.resolving.remove(&host);
        self.ssh_g.unresolved.insert(host);
    }

    /// The `ssh -G` that the location menu asks for, if that changed since the last call: for the
    /// host under its cursor, unless this run resolved it, or tried and failed, or it runs for it
    /// already; else for none, which stops one that waits to start.
    pub(crate) fn take_resolve(&mut self) -> Option<Effect> {
        let known = &self.ssh_g;
        let wanted = (self.menu.as_ref())
            .and_then(LocationMenu::chosen_host)
            .filter(|host| {
                !known.addresses.contains_key(*host)
                    && !known.unresolved.contains(*host)
                    && !known.resolving.contains(*host)
            })
            .map(str::to_owned);
        if wanted == known.asked {
            return None;
        }
        self.ssh_g.asked.clone_from(&wanted);
        Some(Effect::Resolve(wanted))
    }

    /// What the location menu and the panels show for a host.
    pub(super) fn host_state(&self, host: &str) -> HostState {
        let status = match self.hosts.get(host) {
            Some(Host::Connecting { .. }) => HostStatus::Connecting,
            Some(Host::Connected { .. }) => HostStatus::Connected,
            Some(Host::Stalled { .. }) => HostStatus::Stalled,
            None if self.failed.contains_key(host) => HostStatus::Failed,
            None => HostStatus::Idle,
        };
        let identity = match self.hosts.get(host) {
            Some(Host::Connected { identity, .. }) => identity.clone(),
            _ => None,
        };
        HostState {
            status,
            address: self.ssh_g.addresses.get(host).cloned(),
            jump: self.ssh_g.jumps.get(host).cloned(),
            unresolved: self.ssh_g.unresolved.contains(host),
            reason: self.failed.get(host).cloned(),
            identity,
        }
    }

    /// Takes who the connection `connection` to `host` runs as there, for its panels to set
    /// apart what is its own.
    pub(crate) fn identified(&mut self, host: &str, connection: u64, identity: Option<Identity>) {
        if let Some(Host::Connected {
            connection: current,
            identity: known,
            ..
        }) = self.hosts.get_mut(host)
            && *current == connection
        {
            *known = identity;
        }
    }

    /// Takes the home directory of the connection `connection` to `host`, from which paths
    /// typed with `~` on it start.
    pub(crate) fn home_found(&mut self, host: &str, connection: u64, home: Option<RemotePath>) {
        if let Some(Host::Connected {
            connection: current,
            home: known,
            ..
        }) = self.hosts.get_mut(host)
            && *current == connection
        {
            *known = home;
        }
    }

    /// `location` with a path from the home directory of its host made absolute, where that is
    /// known, so that it compares with the paths of panels and jobs, which are absolute.
    pub(super) fn absolute(&self, location: Location) -> Location {
        let Location::Remote { host, path } = location else {
            return location;
        };
        let path = match self.hosts.get(&host) {
            Some(Host::Connected {
                home: Some(home), ..
            }) => cd::from_home(home, &path),
            _ => path,
        };
        Location::Remote { host, path }
    }

    /// Takes the result of an [`Effect::List`]. A failure asks what to do, unless the panel
    /// went up past a directory that is not there either, on its way to one that is.
    pub(crate) fn listed(
        &mut self,
        panel: PanelId,
        generation: u64,
        result: Result<Listed, ListError>,
    ) -> Vec<Effect> {
        self.sync_connected();
        let lights = self.config.ui.highlight_changes;
        let Some(tab) = self.tab_mut(panel) else {
            return Vec::new();
        };
        let before = tab.panel.location().clone();
        tab.panel.light_changes(lights);
        let failure = tab.panel.listed(generation, result);
        let location = tab.panel.location().clone();
        if location != before {
            tab.previous = Some(before);
            // A new visit, which counts in zoxide again; a jump counted already.
            let arriving = tab.arriving.take();
            tab.noted =
                matches!(&location, Location::Local(path) if arriving.as_ref() == Some(path));
            if let Location::Local(path) = &location
                && let Some(volume) = volume_of(&self.volumes, path)
            {
                self.recent.use_volume(&volume.mount_point);
            }
        }
        if let Location::Remote { host, path } = location
            && !path.as_bytes().is_empty()
        {
            self.last_dirs.insert(host, path);
        }
        match failure {
            Some(failure) => self.list_failed(panel, failure),
            None => Vec::new(),
        }
    }

    /// Reports that `panel` could not read a directory, in a dialog with the ways out: OK,
    /// Retry, Up where it leads elsewhere, Go to. A directory that is not there on the way up
    /// is passed by. Each panel has one such dialog, the last failure's.
    fn list_failed(&mut self, panel: PanelId, failure: Failure) -> Vec<Effect> {
        if failure.climbing
            && failure.error.kind == ListErrorKind::NotFound
            && let Some(parent) = failure.parent
        {
            return self.climb(panel, parent);
        }
        let Some(shown) = self.panel_of(panel) else {
            return Vec::new();
        };
        let up = failure
            .parent
            .as_ref()
            .is_some_and(|parent| parent.location() != shown.location());
        let mut buttons = vec![Button::Retry];
        if up {
            buttons.push(Button::Up);
        }
        buttons.extend([Button::GoTo, Button::Cancel]);
        // A panel left with nothing to show goes up; any other tries again.
        let first = if up && failure.stranded {
            Button::Up
        } else {
            Button::Retry
        };
        let default = buttons
            .iter()
            .position(|&button| button == first)
            .unwrap_or_default();
        let reason = Reason {
            text: failure.error.reason.clone(),
            code: failure.error.code,
        };
        let problem = Problem::new(fl!("list-failed"), reason).at(failure.shown.clone());
        let dialog = Dialog::failure(&problem, buttons, default);
        let open = Open {
            dialog,
            purpose: Purpose::ListFailed { panel, failure },
        };
        let earlier = self.dialogs.iter_mut().find(|open| {
            matches!(open.purpose, Purpose::ListFailed { panel: failed, .. } if failed == panel)
        });
        match earlier {
            Some(earlier) => *earlier = open,
            None => self.dialogs.push_back(open),
        }
        Vec::new()
    }

    /// Takes the button that closed the dialog of [`App::list_failed`].
    pub(super) fn list_failed_closed(
        &mut self,
        panel: PanelId,
        failure: Failure,
        event: DialogEvent,
    ) -> Vec<Effect> {
        match event {
            DialogEvent::Pressed(Button::Retry) => self.go(panel, failure.destination),
            DialogEvent::Pressed(Button::Up) => match failure.parent {
                Some(parent) => self.climb(panel, parent),
                None => Vec::new(),
            },
            DialogEvent::Pressed(Button::GoTo) => {
                self.ask_go_to_in(panel, &cd_text(failure.destination.location()));
                Vec::new()
            }
            _ => Vec::new(),
        }
    }

    /// Sends `panel` up to `destination`, and on up past directories that are not there.
    pub(super) fn climb(&mut self, panel: PanelId, destination: Destination) -> Vec<Effect> {
        let Some(shown) = self.panel_of_mut(panel) else {
            return Vec::new();
        };
        let request = shown.climb(destination);
        self.open(panel, request)
    }

    /// Asks what to do instead of `action` in the panel on `side`, if it needs the host of the
    /// panel and the host is not connected. The entries the panel kept can be looked through.
    pub(super) fn ask_connect(&mut self, side: Side, action: Action) -> bool {
        let panel = self.panel(side);
        if works_unconnected(action) || (works_offline(action) && panel.has_entries()) {
            return false;
        }
        let Some(host) = panel.not_connected() else {
            return false;
        };
        // A file or a valid pair can already open its viewer, which asks to connect itself.
        if (action == Action::Diff && self.compared().is_ok())
            || (action == Action::View
                && panel.entry_under_cursor().is_some_and(|e| !e.is_dir_like()))
        {
            return false;
        }
        let message = fl!(
            "reconnect-not-connected",
            host = cells::sanitize(host.as_bytes())
        );
        let buttons = vec![Button::Connect, Button::Local, Button::Cancel];
        let dialog = Dialog::question(&fl!("reconnect-title"), &message, buttons, 0, Tone::Error);
        let panel = self.shown(side);
        self.queue_over_log(Open {
            dialog,
            purpose: Purpose::NotConnected { panel },
        });
        true
    }

    /// Whether `action` waits in the panel on `side`, which is veiled while it reads another
    /// location: what needs its entries does nothing, as the rows it would act on are gone from
    /// sight. Sorting holds for the rows to come, and the command line, whose prompt says where
    /// it runs, needs no entries.
    pub(super) fn holds_back(&self, side: Side, action: Action) -> bool {
        let works = matches!(
            action,
            Action::SortByName
                | Action::SortByExtension
                | Action::SortByTime
                | Action::SortBySize
                | Action::Shell
                | Action::Command
                | Action::CommandHistory
        );
        self.panel(side).veiled() && !works_unconnected(action) && !works
    }

    /// Takes the button that closed the dialog of [`App::ask_connect`].
    pub(super) fn not_connected_closed(
        &mut self,
        panel: PanelId,
        event: DialogEvent,
    ) -> Vec<Effect> {
        let Some(shown) = self.panel_of(panel) else {
            return Vec::new();
        };
        let destination = match event {
            DialogEvent::Pressed(Button::Connect) => shown.here(),
            DialogEvent::Pressed(Button::Local) => shown
                .last_local()
                .unwrap_or_else(|| Destination::to(Location::Local(self.home.clone()))),
            _ => return Vec::new(),
        };
        self.go(panel, destination)
    }

    /// Takes the handle of a host that [`Effect::Connect`] connected, and sends the requests
    /// that waited for it.
    pub(crate) fn connected(
        &mut self,
        host: &str,
        connection: u64,
        handle: HostHandle,
    ) -> Vec<Effect> {
        let Some(state) = self.hosts.get_mut(host) else {
            return Vec::new();
        };
        let Host::Connecting {
            connection: current,
            stop,
            ..
        } = state
        else {
            return Vec::new();
        };
        if *current != connection || stop.is_cancelled() {
            return Vec::new();
        }
        if let Some(relink) = self.links.get(host) {
            relink.connected(handle.clone());
        }
        *state = Host::Connected {
            connection,
            stop: stop.clone(),
            handle,
            identity: None,
            home: None,
            quiet: None,
        };
        self.recent.use_host(host);
        self.edit_connection(host, true);
        self.resume_jobs();
        let mut effects = Vec::new();
        for id in self.panel_ids() {
            // A tab that a workspace restored hidden asks once it shows.
            if let Some(tab) = self.tabs(id.side).get(id.tab)
                && tab.deferred.is_none()
                && let Some(request) = tab.panel.pending_request()
                && waits_for(&tab.panel, host)
            {
                effects.extend(self.route(id, request));
            }
        }
        effects.extend(self.do_pending(host));
        effects
    }

    /// Takes the end of an [`Effect::Connect`]: a failed attempt, or a closed connection.
    pub(crate) fn closed(
        &mut self,
        host: &str,
        connection: u64,
        reason: Option<&str>,
    ) -> Vec<Effect> {
        self.close(host, connection, reason, true)
    }

    /// The end of the connection `connection` to `host`, as [`App::closed`] takes it; Connection
    /// asks whether to connect again only if `ask`.
    fn close(
        &mut self,
        host: &str,
        connection: u64,
        reason: Option<&str>,
        ask: bool,
    ) -> Vec<Effect> {
        match self.hosts.get(host) {
            Some(state @ (Host::Connecting { .. } | Host::Connected { .. }))
                if state.connection() == connection => {}
            _ => return Vec::new(),
        }
        let Some(state) = self.hosts.remove(host) else {
            return Vec::new();
        };
        self.forget_silence(host);
        // A late error must not revive the jobs the user agreed to stop at an ssh prompt.
        let reason = match &state {
            Host::Connecting { stop, .. } if stop.is_cancelled() => None,
            _ => reason,
        };
        if let Some(reason) = reason {
            let reason = reason.split_whitespace().collect::<Vec<_>>().join(" ");
            (self.failed).insert(host.to_owned(), cells::sanitize(reason.as_bytes()));
        }
        // Jobs wait for a host that was lost, and end with one that was asked to stop.
        let mut effects = Vec::new();
        if let Some(reason) = reason {
            let lost = matches!(state, Host::Connected { .. });
            self.hosts
                .insert(host.to_owned(), Host::Stalled { connection, lost });
            self.hold_jobs(host, ask);
            if lost {
                for panel in self.panels_mut() {
                    panel.lose_host(host);
                }
            }
            if ask {
                // A failed Connect has no worker yet. Never send these edits on a later Retry.
                for again in std::mem::take(&mut self.pending) {
                    match again {
                        Again::SendBack(edit) if is_on(&edit.remote, host) => self.lost_edit(edit),
                        other => self.pending.push(other),
                    }
                }
                if !self.recovering_on(host) {
                    self.ask_reconnect(host, reason, lost);
                }
            }
        } else {
            effects.extend(self.forget_pending(host));
            effects.extend(self.end_jobs_on(host));
            for panel in self.panels_mut() {
                if matches!(state, Host::Connected { .. }) {
                    panel.drop_host(host);
                } else if waits_for(panel, host) {
                    panel.cancel();
                }
            }
        }
        self.edit_connection(host, false);
        self.sync_connected();
        effects
    }

    /// Connection must not cover an upload that is stopping, its recovery or a local save.
    fn recovering_on(&self, host: &str) -> bool {
        self.recovery_job_on(host) || self.dialogs.iter().any(|open| open.recovers_on(host))
    }

    pub(super) fn recovery_job_on(&self, host: &str) -> bool {
        self.jobs.iter().any(|job| {
            matches!(
                &job.then,
                Some(Then::Discard { edit, recovery, .. }) if is_on(&edit.remote, host)
                    && (recovery.is_some() || job.cancel.is_cancelled())
            )
        })
    }

    /// If recovery already explained the loss, ask only for other work still waiting. A late
    /// successful upload bypasses recovery, so the usual connection question still applies.
    pub(super) fn after_recovery(&mut self, edit: &Edited, uploaded: bool) {
        if !uploaded && let Some(path) = &edit.aside {
            self.message = Some(Message::Warning(describe::original_aside(path)));
        }
        let Location::Remote { host, .. } = &edit.remote else {
            return;
        };
        let Some(&Host::Stalled { lost, .. }) = self.hosts.get(host) else {
            return;
        };
        if self.recovering_on(host) {
            return;
        }
        let entering = self
            .panels_mut()
            .any(|panel| !panel.stays_on(panel.location()) && waits_for(panel, host));
        if uploaded
            || entering
            || self.jobs_on(host) > 0
            || self
                .pending
                .iter()
                .any(|again| again.hosts().contains(&host.as_str()))
        {
            let reason = self.failed[host].clone();
            self.ask_reconnect(host, &reason, lost);
        } else {
            self.hosts.remove(host);
            for panel in self.panels_mut() {
                panel.drop_host(host);
            }
            self.sync_connected();
        }
    }

    /// Asks whether to connect to `host` again, after the attempt failed for `reason` or, if
    /// `lost`, the connection was lost.
    fn ask_reconnect(&mut self, host: &str, reason: &str, lost: bool) {
        let shown = cells::sanitize(host.as_bytes());
        let why = cells::sanitize_lines(reason);
        let head = if lost {
            fl!("reconnect-lost", host = shown)
        } else {
            fl!("reconnect-failed", host = shown)
        };
        let buttons = vec![Button::Retry, Button::Cancel];
        let problem = Problem::new(head, why);
        let dialog = Dialog::failure_titled(&fl!("reconnect-title"), &problem, buttons, 0);
        self.queue_over_log(Open {
            dialog,
            purpose: Purpose::Reconnect {
                host: host.to_owned(),
                reason: reason.to_owned(),
            },
        });
    }

    /// Asks what to do about `host`, whose SFTP server has kept requests waiting for `seconds`
    /// without a byte (ADR 0099): Reconnect, the default, Wait, or Cancel. A question already
    /// open for it stays, as its answer is the same.
    pub(crate) fn silent(&mut self, host: &str, connection: u64, seconds: u64) {
        let asked = (self.dialogs.iter())
            .any(|open| open.silence().is_some_and(|silence| silence.host == host));
        if asked || !self.is_connection(host, connection) {
            return;
        }
        let shown = cells::sanitize(host.as_bytes());
        let message = fl!("reconnect-silent", host = shown, seconds = seconds);
        let buttons = vec![Button::Reconnect, Button::Wait, Button::Cancel];
        let dialog = Dialog::question(&fl!("reconnect-title"), &message, buttons, 0, Tone::Warning)
            .with_line()
            .with_text(Text::Wrap(fl!("reconnect-silent-hint")));
        let silence = Silence {
            host: host.to_owned(),
            connection,
            seconds,
        };
        self.queue_over_log(Open {
            dialog,
            purpose: Purpose::Silent(silence),
        });
    }

    /// Takes since when the SFTP server of the connection `connection` to `host` has said
    /// nothing while requests wait, which the jobs on it show (ADR 0099).
    pub(crate) fn quiet(&mut self, host: &str, connection: u64, since: Instant) {
        if let Some(Host::Connected {
            connection: current,
            quiet,
            ..
        }) = self.hosts.get_mut(host)
            && *current == connection
        {
            *quiet = Some(since);
        }
    }

    /// Closes the question of [`App::silent`], and ends what [`App::quiet`] took: the SFTP
    /// server has sent something again.
    pub(crate) fn heard(&mut self, host: &str, connection: u64) {
        if let Some(Host::Connected {
            connection: current,
            quiet,
            ..
        }) = self.hosts.get_mut(host)
            && *current == connection
        {
            *quiet = None;
        }
        self.dialogs.retain(|open| {
            !open
                .silence()
                .is_some_and(|silence| silence.host == host && silence.connection == connection)
        });
    }

    /// Closes the question of [`App::silent`] about `host`, whose connection has ended.
    fn forget_silence(&mut self, host: &str) {
        self.dialogs
            .retain(|open| open.silence().is_none_or(|silence| silence.host != host));
    }

    /// Whether `connection` is the one `host` is connected through.
    fn is_connection(&self, host: &str, connection: u64) -> bool {
        matches!(self.hosts.get(host), Some(Host::Connected { connection: current, .. })
            if *current == connection)
    }

    /// Does what the question of [`App::silent`] was answered with. Reconnect ends the
    /// connection and connects again at once, without asking, so the jobs on the host go on
    /// through the next one; Wait keeps it, and the question comes again after another timeout;
    /// Cancel, as Esc, disconnects the host, and its jobs end.
    pub(super) fn silent_closed(&mut self, silence: &Silence, event: DialogEvent) -> Vec<Effect> {
        let Silence {
            host,
            connection,
            seconds,
        } = silence;
        let (host, connection) = (host.as_str(), *connection);
        if !self.is_connection(host, connection) {
            return Vec::new();
        }
        match event {
            DialogEvent::Pressed(Button::Wait) => Vec::new(),
            DialogEvent::Pressed(Button::Reconnect) => {
                if let Some(state) = self.hosts.get(host) {
                    state.stop();
                }
                let reason = fl!("error-sftp-silent", seconds = seconds);
                let mut effects = self.close(host, connection, Some(&reason), false);
                effects.extend(self.reconnect(host));
                effects
            }
            _ => self.disconnect(host),
        }
    }

    /// Does what Connection was answered with after `host` failed for `reason`: Retry tries
    /// again, anything else gives it up.
    pub(super) fn reconnect_closed(
        &mut self,
        host: &str,
        reason: &str,
        event: DialogEvent,
    ) -> Vec<Effect> {
        if event == DialogEvent::Pressed(Button::Retry) {
            return self.reconnect(host);
        }
        self.give_up(host, reason)
    }

    /// Tries `host` again, for the panels that wait for it, after Retry.
    pub(super) fn reconnect(&mut self, host: &str) -> Vec<Effect> {
        if !matches!(self.hosts.get(host), Some(Host::Stalled { .. })) {
            return Vec::new();
        }
        self.hosts.remove(host);
        let effects = self.connect(host);
        self.sync_connected();
        effects
    }

    /// Stops waiting for `host`, which could not be reached for `reason`, after Cancel: the
    /// panels that were to open it stay where they were; those on it stay there with their
    /// entries toned down, until a key in one asks to connect. The dialog said why already.
    pub(super) fn give_up(&mut self, host: &str, reason: &str) -> Vec<Effect> {
        if !matches!(self.hosts.get(host), Some(Host::Stalled { .. })) {
            return Vec::new();
        }
        self.hosts.remove(host);
        let mut effects = self.forget_pending(host);
        effects.extend(self.end_jobs_on(host));
        for panel in self.panels_mut() {
            let Some(request) = panel.pending_request() else {
                continue;
            };
            if !waits_for(panel, host) {
                continue;
            }
            if is_on(panel.location(), host) {
                panel.drop_host(host);
            } else {
                panel.listed(request.generation, Err(ListError::other(reason.to_owned())));
            }
        }
        self.sync_connected();
        effects
    }

    /// Queues a dialog for a question from ssh.
    pub(crate) fn ask(&mut self, ask: Ask) {
        let dialog = Dialog::prompt(&ask.context, &ask.message, ask.kind);
        // ssh takes a password, a code, or a server's question declined for an empty answer,
        // which fails and is asked again; a host key or a confirmation declined ends there.
        let stops = matches!(ask.kind, PromptKind::Secret | PromptKind::Question);
        self.queue_over_log(Open {
            dialog,
            purpose: Purpose::Ssh {
                id: ask.id,
                host: ask.context,
                stops,
                reply: Some(ask.reply),
            },
        });
    }

    /// Queues a dialog for information from ssh, whose Cancel stops connecting: ssh waits for
    /// something done outside, such as a touch of a security key, which the dialog cannot do.
    pub(crate) fn notice(&mut self, id: u64, context: &str, message: &str) {
        let dialog = Dialog::notice(context, message);
        self.queue_over_log(Open {
            dialog,
            purpose: Purpose::Ssh {
                id,
                host: context.to_owned(),
                stops: true,
                reply: None,
            },
        });
    }

    /// Sends ssh the answer to a prompt from connecting to `host`, if it has a `reply`.
    /// Declining one that `stops` stops the attempt, and leaves the prompt unanswered until it
    /// ends.
    pub(super) fn answer_ssh(
        &mut self,
        host: &str,
        stops: bool,
        reply: Option<Reply>,
        answer: Option<SecretString>,
    ) {
        match self.hosts.get_mut(host) {
            Some(Host::Connecting { stop, declined, .. }) if stops && answer.is_none() => {
                stop.cancel();
                declined.extend(reply);
            }
            _ => {
                if let Some(reply) = reply {
                    reply.send(answer);
                }
            }
        }
    }

    /// Closes the dialog of a prompt or notice that ssh no longer waits for.
    pub(crate) fn prompt_closed(&mut self, id: u64) {
        self.dialogs.retain(|open| {
            !matches!(open.connection_question(), Purpose::Ssh { id: shown, .. } if *shown == id)
        });
    }

    /// Stops every connection and connection attempt, for quitting.
    pub(crate) fn disconnect_all(&mut self) {
        for (_, state) in self.hosts.drain() {
            state.stop();
        }
        // Only the viewer on screen reads; those under it wait for nothing.
        if let Some(viewing) = self.viewing.take() {
            viewing.cancel.cancel();
        }
    }
}

impl Open {
    pub(super) fn recovers_on(&self, host: &str) -> bool {
        matches!(
            &self.purpose,
            Purpose::RecoverEdit { edit, .. } | Purpose::SaveEdit { edit, .. }
                if is_on(&edit.remote, host)
        )
    }
}

/// Whether `location` is on `host`.
fn is_on(location: &Location, host: &str) -> bool {
    matches!(location, Location::Remote { host: shown, .. } if shown == host)
}

/// Whether `action` does its work in a panel on a host that is not connected, without asking
/// to connect: it leaves the panel, goes elsewhere, or does not touch its entries. Reload
/// connects by itself.
fn works_unconnected(action: Action) -> bool {
    matches!(
        action,
        Action::Quit
            | Action::Help
            | Action::KeyHints
            | Action::Redraw
            | Action::UserScreen
            | Action::Jobs
            | Action::Configuration
            | Action::Cancel
            | Action::NormalMode
            | Action::SwitchPanel
            | Action::FocusLeft
            | Action::FocusRight
            | Action::SwapPanels
            | Action::NewTab
            | Action::CloseTab
            | Action::NextTab
            | Action::PrevTab
            | Action::GoToTab
            | Action::LastTab
            | Action::TabList
            | Action::LocationMenu
            | Action::OtherPanel
            | Action::PullDown
            | Action::PullDownLast
            | Action::Reload
            | Action::Disconnect
            | Action::EditHost
            | Action::Jump
            | Action::GoToDir
            | Action::JumpBack
            | Action::JumpForward
            | Action::SaveWorkspace
            | Action::Workspaces
            | Action::ToggleHidden
    )
}

/// Whether `action` only looks through the entries a panel kept from a host that is not
/// connected: it moves the cursor or scrolls, searches, sorts, marks, or selects.
fn works_offline(action: Action) -> bool {
    matches!(
        action,
        Action::Up
            | Action::Down
            | Action::PageUp
            | Action::PageDown
            | Action::HalfPageUp
            | Action::HalfPageDown
            | Action::Home
            | Action::End
            | Action::ScrollLeft
            | Action::ScrollRight
            | Action::ScrollHalfLeft
            | Action::ScrollHalfRight
            | Action::ScrollStart
            | Action::ScrollEnd
            | Action::ShowFull
            | Action::PanelInfo
            | Action::QuickSearch
            | Action::QuickSearchBack
            | Action::NextMatch
            | Action::PrevMatch
            | Action::SearchMode
            | Action::SearchPlain
            | Action::SearchFzf
            | Action::SearchRegex
            | Action::SearchGlob
            | Action::CaseMode
            | Action::CaseSmart
            | Action::CaseIgnore
            | Action::CaseMatch
            | Action::Abort
            | Action::SortByName
            | Action::SortByExtension
            | Action::SortByTime
            | Action::SortBySize
            | Action::Mark
            | Action::MarkUp
            | Action::InvertMarks
            | Action::Select
            | Action::Unselect
            | Action::VisualMode
            | Action::VisualLineMode
            | Action::OtherEnd
            | Action::Reselect
    )
}
