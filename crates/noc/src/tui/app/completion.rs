//! Completing paths, hosts, and commands in fields.

use std::path::PathBuf;

use noc_vfs::{DirEntry, Location};
use ratatui::style::Style;

use crate::tui::cd;
use crate::tui::complete::{self, Candidate, Choices, Kind, Offer, Outcome, Quote};
use crate::tui::panel::{Destination, Panel};
use crate::tui::search::Slot;
use crate::tui::spinner::Wait;
use crate::tui::window::SKELETON_ROWS;

use super::{App, Completes, Completing, Effect, FieldCompletion, FieldHosts, Host, Pick, Purpose};

impl App {
    /// What the path field of a dialog for `purpose` completes: from which directory, what it
    /// takes, and which hosts; and where `:` starts, for Go to directory only.
    fn completion_of(&self, purpose: &Purpose) -> Option<FieldCompletion> {
        let (panel, offer, hosts) = match purpose {
            Purpose::GoToDir { panel } => (*panel, Offer::Dirs, FieldHosts::All),
            // From where the sources are, as the field is read.
            Purpose::Transfer { dir, .. } => {
                return Some(FieldCompletion {
                    here: dir.clone(),
                    last_local: None,
                    offer: Offer::Any,
                    hosts: FieldHosts::Connected,
                });
            }
            Purpose::Mkdir { panel } => (*panel, Offer::Dirs, FieldHosts::None),
            // From the directory of the symlink, as its target is read.
            Purpose::Retarget { link, .. } => {
                return Some(FieldCompletion {
                    here: link.parent()?,
                    last_local: None,
                    offer: Offer::Any,
                    hosts: FieldHosts::None,
                });
            }
            Purpose::SaveFile { dir, .. } | Purpose::SaveEdit { dir, .. } => {
                return Some(FieldCompletion {
                    here: dir.clone(),
                    last_local: None,
                    offer: Offer::Any,
                    hosts: FieldHosts::None,
                });
            }
            _ => return None,
        };
        let shown = self.panel_of(panel)?;
        let last_local =
            matches!(purpose, Purpose::GoToDir { .. }).then(|| self.last_local(shown).0);
        Some(FieldCompletion {
            here: shown.location().clone(),
            last_local,
            offer,
            hosts,
        })
    }

    /// Where `:` leads in Go to directory of `panel`: its directory if it is local, else the
    /// last local one it showed, else the home directory; as a path, and as where to go with
    /// the cursor where it was.
    pub(super) fn last_local(&self, panel: &Panel) -> (PathBuf, Destination) {
        let destination = match panel.location() {
            Location::Local(_) => panel.here(),
            Location::Remote { .. } => panel
                .last_local()
                .unwrap_or_else(|| Destination::to(Location::Local(self.home.clone()))),
        };
        let dir = match destination.location() {
            Location::Local(dir) => dir.clone(),
            Location::Remote { .. } => self.home.clone(),
        };
        (dir, destination)
    }

    /// Completes the path before the cursor in the field of the dialog in front: lists the
    /// directory it is in, read as that dialog reads its text, and the hosts it may name. `pick`
    /// says what goes in, if anything; after an edit, Left, or Right, `old` is the completion
    /// whose list showed, or whose names were on their way.
    pub(super) fn complete(&mut self, pick: Pick, old: Option<Completing>) -> Vec<Effect> {
        let Some(open) = self.dialogs.front() else {
            return Vec::new();
        };
        if !open.dialog.completes() {
            return Vec::new();
        }
        let Some(FieldCompletion {
            here,
            last_local,
            offer,
            hosts,
        }) = self.completion_of(&open.purpose)
        else {
            return Vec::new();
        };
        let Some(open) = self.dialogs.front_mut() else {
            return Vec::new();
        };
        let before = open.dialog.around_cursor().0.to_owned();
        // A symlink holds `~` as typed, which leads to no home directory.
        if matches!(open.purpose, Purpose::Retarget { .. }) && before.starts_with('~') {
            return Vec::new();
        }
        if before == "~" && pick != Pick::None {
            open.dialog.replace_before_cursor("~/");
            return Vec::new();
        }
        let connected: Vec<String> = self
            .hosts
            .iter()
            .filter(|(_, state)| matches!(state, Host::Connected { .. }))
            .map(|(host, _)| host.clone())
            .collect();
        let is_host = |host: &str| match hosts {
            FieldHosts::All => true,
            FieldHosts::Connected => connected.iter().any(|known| known == host),
            FieldHosts::None => false,
        };
        let split = complete::split(&before, last_local.is_some(), is_host);
        let word = match before.split_once(':') {
            Some(("", _)) if last_local.is_some() => 1,
            Some((host, _)) if !host.is_empty() && !host.contains('/') && is_host(host) => {
                host.len() + 1
            }
            _ => 0,
        };
        let dir = cd::directory(
            &split.dir,
            &here,
            &self.home,
            last_local.as_deref(),
            is_host,
        );
        // A host that is not connected has nothing to list.
        let host = self.handle_for(&dir).unwrap_or(None);
        let list_hosts = split.hosts && hosts == FieldHosts::All;
        let completing = Completing {
            generation: 0,
            target: Completes::Field,
            pick,
            before,
            keep: split.dir,
            word,
            prefix: split.prefix,
            offer,
            quote: Quote::Plain,
            hosts: if split.hosts { hosts } else { FieldHosts::None },
            connected,
            cursor: None,
            names: None,
            choices: None,
            input: self.search_opens(Slot::Completion),
            switched: false,
            wait: Wait::default(),
        };
        let Some(generation) = self.begin(completing, old) else {
            return Vec::new();
        };
        vec![Effect::ListNames {
            generation,
            dir: Some(dir),
            host,
            hosts: list_hosts,
        }]
    }

    /// Starts `completing` under a new generation, which it returns for the listing of its
    /// names; or, where `old`, the completion before an edit, Left, or Right, has the same
    /// directory, with its names, which it filters at once, or its wait for them, with no
    /// listing. The list before, `old`'s or the one in front as Ctrl+d lists it again, stays
    /// until the names come, its rows taking no keys, so that it does not blink; with none, a
    /// list of no rows stands for it, as long as the last one was. A wait that goes on keeps
    /// its time, so that the rows do not show again between skeletons (ADR 0150).
    fn begin(&mut self, completing: Completing, old: Option<Completing>) -> Option<u64> {
        let old = match old {
            Some(old) if old.keep == completing.keep => {
                self.completion = Some(Completing {
                    generation: old.generation,
                    names: old.names,
                    choices: old.choices,
                    wait: old.wait,
                    ..completing
                });
                self.offer();
                return None;
            }
            old => old.or_else(|| self.completion.take()),
        };
        let (choices, wait) = match old.filter(|old| old.target == completing.target) {
            Some(old) if old.waits() => (old.choices, old.wait),
            Some(old) => (old.choices, Wait::default()),
            None => (None, Wait::default()),
        };
        let rows = self.sizes.completion.unwrap_or(usize::from(SKELETON_ROWS));
        self.completions += 1;
        self.completion = Some(Completing {
            generation: self.completions,
            choices: Some(choices.unwrap_or_else(|| Choices::to_come(rows))),
            wait,
            ..completing
        });
        Some(self.completions)
    }

    /// Completes the word before the cursor on the command line, as vim's `:!` does: in a
    /// local panel, the first word as a command of `$PATH`, unless it names a directory, and
    /// the others as files from the panel's directory, where the command runs; on a host, every
    /// word as files there, through its session. Names go in escaped for the shell. With
    /// `pick` and `old`, as [`App::complete`]; an edit into another word closes the list,
    /// as a blank ends vim's completion.
    pub(super) fn complete_command(&mut self, pick: Pick, old: Option<Completing>) -> Vec<Effect> {
        let Some(line) = &mut self.command_line else {
            return Vec::new();
        };
        let Some((lead, command)) = line.command_before_cursor() else {
            return Vec::new();
        };
        let word = complete::word(command);
        let keep = format!("{lead}{}", word.keep);
        let start = lead.len() + word.start;
        if old.as_ref().is_some_and(|old| old.word != start) {
            return Vec::new();
        }
        let before = line.before_cursor().to_owned();
        if pick != Pick::None && word.dir.is_empty() && &before[keep.len()..] == "~" {
            line.replace_before_cursor(&format!("{keep}~/"));
            return Vec::new();
        }
        let here = self.panel(self.active).location().clone();
        let commands = word.first && word.dir.is_empty() && matches!(here, Location::Local(_));
        let dir = cd::directory(&word.dir, &here, &self.home, None, |_| false);
        // `~` on a host is relative, where the panels' paths are absolute.
        let listed = self.absolute(dir.clone());
        let cursor = self
            .panel(self.active)
            .under_cursor()
            .filter(|(at, _)| !commands && *at == listed)
            .map(|(_, entry)| entry.name.clone());
        let completing = Completing {
            generation: 0,
            target: Completes::CommandLine,
            pick,
            before,
            keep,
            word: start,
            prefix: word.prefix,
            offer: Offer::Any,
            quote: Quote::Shell,
            hosts: FieldHosts::None,
            connected: Vec::new(),
            cursor,
            names: None,
            choices: None,
            input: self.search_opens(Slot::Completion),
            switched: false,
            wait: Wait::default(),
        };
        let Some(generation) = self.begin(completing, old) else {
            return Vec::new();
        };
        if commands {
            return vec![Effect::ListCommands {
                generation,
                dirs: self.command_dirs.clone(),
                with_dirs: false,
            }];
        }
        // A command named by its path, as vim's `:!` completes it: directories and programs.
        if word.first
            && let Location::Local(path) = &dir
        {
            return vec![Effect::ListCommands {
                generation,
                dirs: vec![path.clone()],
                with_dirs: true,
            }];
        }
        // The line opens on a host only while it is connected.
        let host = self.handle_for(&dir).unwrap_or(None);
        vec![Effect::ListNames {
            generation,
            dir: Some(dir),
            host,
            hosts: false,
        }]
    }

    /// Takes the result of an [`Effect::ListNames`] or [`Effect::ListCommands`], and offers
    /// the names that match, unless the text before the cursor changed meanwhile.
    pub(crate) fn names(
        &mut self,
        generation: u64,
        entries: Result<Vec<DirEntry>, String>,
        hosts: &[String],
    ) {
        let Some(completing) = &self.completion else {
            return;
        };
        if completing.generation != generation || completing.names.is_some() {
            return;
        }
        if self.before_cursor(completing.target) != Some(completing.before.as_str()) {
            self.completion = None;
            return;
        }
        let entries = entries.unwrap_or_else(|reason| {
            tracing::debug!(%reason, "cannot list names to complete");
            Vec::new()
        });
        let looks = (self.decor, &self.theme);
        let mut candidates = complete::from_names(entries, completing.offer, looks);
        let aliases = match completing.hosts {
            FieldHosts::All => hosts,
            FieldHosts::Connected => &completing.connected[..],
            FieldHosts::None => &[],
        };
        let server = self.decor.icons().then_some(self.theme.glyphs.hosts.idle);
        candidates.extend(aliases.iter().map(|alias| Candidate {
            name: alias.clone(),
            kind: Kind::Host,
            icon: server,
            style: Style::new(),
        }));
        if let Some(completing) = &mut self.completion {
            completing.names = Some(candidates);
        }
        self.offer();
        if let Some(choices) = (self.completion.as_ref()).and_then(|now| now.choices.as_ref())
            && choices.matches() > 0
        {
            self.sizes.completion = Some(choices.matches());
        }
    }

    /// Matches the names listed against the part typed, as the list matches now: one goes in the
    /// field; of several, a list of them shows, with none chosen, and with `Pick::Common` the
    /// start they share goes in, though what was typed stays what the list puts back, as in
    /// vim (ADR 0129). With `Pick::None`, a list shows even one, with none put in. With none,
    /// it closes, or after a switch of how it matches says so (ADR 0161).
    pub(super) fn offer(&mut self) {
        let hidden = self.config.ui.show_hidden;
        let Some(completing) = &mut self.completion else {
            return;
        };
        let Some(names) = &completing.names else {
            return;
        };
        let (target, quote, pick) = (completing.target, completing.quote, completing.pick);
        let keep = completing.keep.clone();
        let text = match complete::complete(&completing.prefix, names, hidden, completing.input) {
            Outcome::Nothing => {
                completing.choices = completing.switched.then(Choices::nothing);
                None
            }
            Outcome::One(candidate) if pick == Pick::Common => {
                completing.choices = None;
                Some(candidate.typed(quote))
            }
            Outcome::One(candidate) => {
                completing.choices = Some(Choices::new(vec![candidate], quote, 0));
                None
            }
            Outcome::List(items) => {
                let common = match pick {
                    Pick::Common => complete::common(&completing.prefix, &items, completing.input),
                    Pick::None => None,
                };
                let first = completing
                    .cursor
                    .as_deref()
                    .and_then(|name| items.iter().position(|item| item.name.as_bytes() == name))
                    .unwrap_or(0);
                completing.choices = Some(Choices::new(items, quote, first));
                common.map(|common| quote.quoted(&common))
            }
        };
        if !self.lists(target) {
            self.completion = None;
        }
        if let Some(text) = text {
            self.put_before_cursor(target, &format!("{keep}{text}"));
        }
    }
}
