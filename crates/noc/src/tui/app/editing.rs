//! Editing files with the editor and opening them externally.

use std::os::unix::ffi::OsStrExt as _;
use std::path::{Path, PathBuf};
use std::time::SystemTime;

use noc_vfs::{FileKind, Location, Metadata};
use noc_viewer::Stamp;
use tokio_util::sync::CancellationToken;

use crate::i18n::fl;
use crate::tui::cells::{self};
use crate::tui::describe::{self, Reason};
use crate::tui::dialog::{Button, Dialog, Problem, Text};
use crate::tui::panel::{child, home_text, place_text, short_size};
use crate::tui::save;
use crate::tui::tasks::HostLink;
use crate::tui::transfer::{self};
use crate::tui::window::Tone;

use super::{
    Again, App, EditChange, EditFailure, EditRecovery, Edited, Editing, Effect, Handover, Job,
    JobKind, Message, Open, PanelId, Purpose, Sniffed, Sniffing, Then, Way,
};

impl App {
    /// Edits the file under the cursor of the active panel with F4: a local one where it is, a
    /// remote one as a local copy, which goes back if it changes; after a question if it looks
    /// binary or is large.
    pub(super) fn edit(&mut self) -> Vec<Effect> {
        let panel = self.panel(self.active);
        let dir = panel.location().clone();
        let Some(name) = panel
            .entry_under_cursor()
            .filter(|entry| !entry.is_dir_like())
            .map(|entry| entry.name.clone())
        else {
            return Vec::new();
        };
        self.ask_edit(self.shown(self.active), dir, &name, None)
    }

    /// Edits the file `name` in `dir`, at `line` if there is one, once its first bytes and its
    /// size are read, which tell whether it asks first. On a host that is not connected, it
    /// says so at once.
    pub(super) fn ask_edit(
        &mut self,
        origin: PanelId,
        dir: Location,
        name: &[u8],
        line: Option<u64>,
    ) -> Vec<Effect> {
        let location = child(&dir, name);
        let Ok(host) = self.handle_for(&location) else {
            return self.edit_file(origin, dir, name, line, None);
        };
        self.last_job += 1;
        let id = self.last_job;
        self.edits.sniffing = Some(Sniffing {
            id,
            origin,
            dir,
            name: name.to_vec(),
            line,
        });
        vec![Effect::Sniff { id, location, host }]
    }

    /// Takes what [`Effect::Sniff`] `id` read of the file that F4 is to edit, and edits it,
    /// after a question if that is to come first. A local file that could not be read goes to
    /// the editor all the same, which tells why; one on a host is not copied, as the copy would
    /// take a symlink whose end could not be told for the file, and an error says why, with
    /// Retry.
    pub(crate) fn sniffed(&mut self, id: u64, result: Result<Sniffed, Reason>) -> Vec<Effect> {
        let Some(Sniffing {
            origin,
            dir,
            name,
            line,
            ..
        }) = self.edits.sniffing.take_if(|sniffing| sniffing.id == id)
        else {
            return Vec::new();
        };
        match result {
            Ok(sniffed) => self.edit_sniffed(origin, dir, name, line, sniffed),
            Err(reason) if matches!(dir, Location::Remote { .. }) => {
                let path = place_text(&child(&dir, &name), &self.home);
                let problem = Problem::new(fl!("edit-error"), reason.sanitized()).at(path);
                let again = Again::EditFile {
                    origin,
                    dir,
                    name,
                    line,
                };
                self.show_problem_way(&problem, Way::Again(again));
                Vec::new()
            }
            Err(reason) => {
                let reason = reason.one_line();
                tracing::info!(%reason, "cannot tell whether a file to edit is binary");
                self.edit_file(origin, dir, &name, line, None)
            }
        }
    }

    /// Edits the file `name` in `dir`, at `line`, as `sniffed` tells it is, and where: one that
    /// looks binary, or one larger than `edit.large_mib`, after a question whose default is
    /// Cancel.
    pub(super) fn edit_sniffed(
        &mut self,
        origin: PanelId,
        dir: Location,
        name: Vec<u8>,
        line: Option<u64>,
        sniffed: Sniffed,
    ) -> Vec<Effect> {
        let limit = self.config.edit.large_mib.saturating_mul(1 << 20);
        let large = sniffed.size.filter(|&size| limit > 0 && size > limit);
        let shown = cells::sanitize(&name);
        let real = sniffed.real;
        let mut message = match (sniffed.binary, large) {
            (false, None) => return self.edit_file(origin, dir, &name, line, real),
            (true, None) => fl!("edit-ask-binary", name = shown),
            (false, Some(size)) => fl!("edit-ask-large", name = shown, size = short_size(size)),
            (true, Some(size)) => {
                fl!(
                    "edit-ask-binary-large",
                    name = shown,
                    size = short_size(size)
                )
            }
        };
        if let Location::Remote { host, .. } = &dir {
            let host = cells::sanitize(host.as_bytes());
            message.push('\n');
            message.push_str(&fl!("edit-ask-remote", host = host));
        }
        let buttons = vec![Button::Edit, Button::Cancel];
        let dialog = Dialog::question(&fl!("edit-ask-title"), &message, buttons, 1, Tone::Warning);
        self.queue_over_log(Open {
            dialog,
            purpose: Purpose::EditAnyway {
                origin,
                dir,
                name,
                line,
                real,
            },
        });
        Vec::new()
    }

    /// Edits the file `name` in `dir`, at `line` if there is one: a local one where it is, a
    /// remote one as a local copy under that name, which goes back if it changes. On a host,
    /// the file is at `real`, where `name` is a symlink to it.
    pub(super) fn edit_file(
        &mut self,
        origin: PanelId,
        dir: Location,
        name: &[u8],
        line: Option<u64>,
        real: Option<Location>,
    ) -> Vec<Effect> {
        let location = real.unwrap_or_else(|| child(&dir, name));
        let Location::Remote { host, .. } = &location else {
            if let Location::Local(path) = location {
                let noted = self.note(&dir);
                self.open_editor(Editing {
                    origin,
                    file: path,
                    remote: None,
                    dir,
                    line,
                    reviewing: false,
                    aside: None,
                });
                return noted;
            }
            return Vec::new();
        };
        let Ok(Some(handle)) = self.link_for(&location) else {
            let again = Again::EditFile {
                origin,
                dir: dir.clone(),
                name: name.to_vec(),
                line,
            };
            self.show_not_connected(fl!("edit-error"), &location, again);
            return Vec::new();
        };
        self.last_job += 1;
        let file = copy_path(&self.runtime_dir, ("edit", self.last_job), host, name);
        let then = Then::Edit(Editing {
            origin,
            file: file.clone(),
            remote: Some(location.clone()),
            dir,
            line,
            reviewing: false,
            aside: None,
        });
        self.download(location, handle, file, then)
    }

    /// Fetch one private copy for the editor or a comparison, keeping its job in front.
    pub(super) fn download(
        &mut self,
        source: Location,
        host: HostLink,
        copy: PathBuf,
        then: Then,
    ) -> Vec<Effect> {
        let id = self.last_job;
        let cancel = CancellationToken::new();
        let kind = JobKind::Transfer {
            kind: transfer::Kind::Copy,
            from: source.parent().unwrap_or_else(|| source.clone()),
            to: Location::Local(copy.clone()),
        };
        let mut job = Job::new(id, kind, Vec::new(), cancel.clone(), &self.home).then(then);
        if let Location::Remote { host, .. } = &source {
            job.hosts.push(host.clone());
        }
        let pause = job.pause.subscribe();
        self.jobs.push(job);
        vec![Effect::Download {
            id,
            source,
            host,
            copy,
            cancel,
            pause,
        }]
    }

    pub(super) fn open_editor(&mut self, editing: Editing) {
        let handover = Handover::Edit {
            file: editing.file.clone(),
            line: editing.line,
            copy: editing.remote.is_some(),
        };
        // Edit in recovery must reopen this copy before any downloads ready in the meantime.
        if editing.reviewing {
            self.edits.ready.push_front(editing);
            self.handovers.push_front(handover);
        } else {
            self.edits.ready.push_back(editing);
            self.handovers.push_back(handover);
        }
    }

    pub(super) fn review_edit(&mut self, edit: Edited) {
        // If the user restores the original in the editor, no upload will resume waiting jobs.
        self.after_recovery(&edit, false);
        self.open_editor(Editing {
            origin: edit.origin,
            file: edit.copy,
            remote: Some(edit.remote),
            dir: edit.dir,
            line: edit.line,
            reviewing: true,
            aside: edit.aside,
        });
    }

    pub(super) fn edit_holds_terminal(&mut self) -> bool {
        if self.edits.holding.is_none() {
            self.edits.holding = self.front_edit_index().map(|index| self.jobs[index].id);
        }
        self.edits.holding.is_some()
            || self.waiting_edits().next().is_some()
            || self.dialogs.iter().any(|open| {
                matches!(
                    open.purpose,
                    Purpose::RecoverEdit { .. }
                        | Purpose::SaveEdit { .. }
                        | Purpose::Problem {
                            way: Way::Again(Again::Edit(Editing {
                                reviewing: true,
                                ..
                            })),
                        }
                )
            })
    }

    /// Opens the marked entries of the active panel, or the one under the cursor, or on `..` its
    /// directory, with the programs of the desktop, as vim's `gx`. On a host, the line of the
    /// mode says that only local files open so.
    pub(super) fn system_open(&mut self) -> Vec<Effect> {
        let (dir, chosen) = self.panel(self.active).chosen();
        if chosen.is_empty() {
            return Vec::new();
        }
        let Location::Local(here) = &dir else {
            self.message = Some(Message::Warning(fl!("message-open-remote")));
            return Vec::new();
        };
        let paths = chosen
            .iter()
            .map(|entry| here.join(std::ffi::OsStr::from_bytes(&entry.name)))
            .collect();
        let mut effects = vec![Effect::Open(paths)];
        effects.extend(self.note(&dir));
        effects
    }

    /// Takes the failure of an [`Effect::Open`]: the path that did not open, and why.
    pub(crate) fn open_failed(&mut self, path: &Path, reason: Reason) {
        let path = home_text(path, &self.home);
        let reason = reason.sanitized();
        self.show_problem(&Problem::new(fl!("open-error"), reason).at(path));
    }

    /// Takes the result of the editor, including a change saved before an unsuccessful exit.
    pub(crate) fn edited(
        &mut self,
        result: Result<Option<EditChange>, EditFailure>,
    ) -> Vec<Effect> {
        let Some(mut editing) = self.edits.ready.pop_front() else {
            return Vec::new();
        };
        match result {
            Ok(changed) => self.finish_edit(editing, changed),
            Err(error) => {
                let reason = match error {
                    EditFailure::Failed(reason) => reason,
                    EditFailure::Unverified(reason) => {
                        editing.reviewing = true;
                        reason
                    }
                };
                let path = editing.remote.as_ref().map_or_else(
                    || home_text(&editing.file, &self.home),
                    |remote| place_text(remote, &self.home),
                );
                let mut reason = reason.sanitized().with_code();
                if let Some(path) = &editing.aside {
                    reason.push('\n');
                    reason.push_str(&describe::original_aside(path));
                }
                if editing.remote.is_some() {
                    let copy = home_text(&editing.file, &self.home);
                    reason.push('\n');
                    reason.push_str(&fl!("edit-copy-path", copy = copy));
                }
                let problem = Problem::new(fl!("edit-error"), reason).at(path);
                self.show_problem_way(&problem, Way::Again(Again::Edit(editing)));
                Vec::new()
            }
        }
    }

    /// Uploads waiting for a connection, before they have a job of their own.
    pub(super) fn waiting_edits(&self) -> impl DoubleEndedIterator<Item = (&String, &PathBuf)> {
        self.pending.iter().filter_map(|again| match again {
            Again::SendBack(Edited {
                remote: Location::Remote { host, .. },
                copy,
                ..
            }) => Some((host, copy)),
            _ => None,
        })
    }

    pub(crate) fn copy_kept(&mut self, path: &Path, reason: Option<Reason>) -> Vec<Effect> {
        self.edits.kept.insert(path.to_owned());
        // A cleanup result can arrive after F10. Show it before asking again with No selected.
        let quitting = self.dismiss_quit();
        if let Some(reason) = reason {
            let path = home_text(path, &self.home);
            self.show_problem(&Problem::new(fl!("edit-copy-kept"), reason.sanitized()).at(path));
        }
        if quitting {
            return self.ask_quit();
        }
        Vec::new()
    }

    /// Local files refresh in place. After Edit in recovery, only Upload sends changes back.
    pub(super) fn finish_edit(
        &mut self,
        editing: Editing,
        changed: Option<EditChange>,
    ) -> Vec<Effect> {
        let Some(remote) = editing.remote else {
            let mut effects = self.reload(&editing.dir);
            if changed.is_some() {
                effects.extend(self.reread(&Location::Local(editing.file)));
            }
            return effects;
        };
        let Some(EditChange { was, error }) = changed else {
            if let Some(path) = &editing.aside {
                self.message = Some(Message::Warning(describe::original_aside(path)));
                return self.keep_edit(editing.file);
            }
            return vec![Effect::Discard(editing.file)];
        };
        let edit = Edited {
            origin: editing.origin,
            copy: editing.file,
            remote,
            dir: editing.dir,
            was,
            line: editing.line,
            aside: editing.aside,
        };
        if editing.reviewing || error.is_some() {
            self.recover_edit(
                edit,
                EditRecovery::Review(error.map(Reason::sanitized)),
                None,
            );
            return Vec::new();
        }
        self.send_back(edit, None)
    }

    /// Uploads the edit or saves a local copy. Refresh only panels on the side being written,
    /// including the directory of a symlink edited on a host.
    pub(super) fn send_back(
        &mut self,
        edit: Edited,
        save: Option<(Location, EditRecovery)>,
    ) -> Vec<Effect> {
        // Connect may have finished while Quit was offering the copy that now goes back.
        self.dismiss_quit();
        let (target, recovery, mut changes) = match save {
            Some((target, recovery)) => (target, Some(recovery), Vec::new()),
            None => (edit.remote.clone(), None, vec![edit.dir.clone()]),
        };
        let Ok(host) = self.link_for(&target) else {
            self.lost_edit(edit);
            return Vec::new();
        };
        self.last_job += 1;
        let id = self.last_job;
        let cancel = CancellationToken::new();
        let copy = edit.copy.clone();
        let then = Then::Discard {
            edit,
            recovery,
            failure: None,
        };
        let kind = JobKind::Transfer {
            kind: transfer::Kind::Copy,
            from: Location::Local(copy.parent().map_or_default(Path::to_path_buf)),
            to: target.clone(),
        };
        changes.extend(target.parent().filter(|parent| !changes.contains(parent)));
        let job = Job::new(id, kind, changes, cancel.clone(), &self.home).then(then);
        let pause = job.pause.subscribe();
        self.jobs.push(job);
        vec![Effect::SendBack {
            id,
            copy,
            target,
            host,
            cancel,
            pause,
        }]
    }

    /// There is no worker to wait for if the host went away before the upload started.
    pub(super) fn lost_edit(&mut self, edit: Edited) {
        let reason = match &edit.remote {
            Location::Remote { host, .. } => self.failed.get(host).cloned(),
            Location::Local(_) => None,
        };
        let reason = reason.unwrap_or_else(|| fl!("error-connection-closed"));
        self.recover_edit(edit, EditRecovery::UploadNotStarted(reason.into()), None);
    }

    /// Keep the original recovery choices and any error across attempts to save a local copy.
    pub(super) fn recover_edit(
        &mut self,
        edit: Edited,
        recovery: EditRecovery,
        save_error: Option<Reason>,
    ) {
        let mut lines = vec![place_text(&edit.remote, &self.home)];
        lines.extend(recovery.reason().map(Reason::with_code));
        if let Location::Remote { host, .. } = &edit.remote {
            // A loss reported while the editor had the terminal may already have queued this.
            self.dialogs.retain(|open| {
                !matches!(&open.purpose, Purpose::Reconnect { host: name, .. } if name == host)
            });
            if let Some(lost) = self.failed.get(host)
                && recovery.reason().is_none_or(|reason| lost != &reason.text)
            {
                lines.push(lost.clone());
            }
        }
        if let Some(error) = save_error {
            lines.extend([fl!("edit-save-failed"), error.sanitized().with_code()]);
        }
        lines.extend(edit.aside.as_ref().map(describe::original_aside));
        let copy = home_text(&edit.copy, &self.home);
        let buttons = recovery.buttons(self.handle_for(&edit.remote).is_ok());
        let dialog = Dialog::question(
            &recovery.title(),
            &lines.join("\n"),
            buttons,
            0,
            Tone::Error,
        )
        .with_message_below_line([fl!("edit-temporary"), copy].join("\n"));
        self.queue_over_log(Open {
            dialog,
            purpose: Purpose::RecoverEdit { edit, recovery },
        });
    }

    pub(super) fn edit_connection(&mut self, host: &str, connected: bool) {
        for open in &mut self.dialogs {
            if let Purpose::RecoverEdit { edit, recovery } = &open.purpose
                && matches!(&edit.remote, Location::Remote { host: name, .. } if name == host)
            {
                // The worker can report a failed SFTP request before ssh reports why it ended.
                if let Some(lost) = self.failed.get(host)
                    && recovery.reason().is_none_or(|reason| lost != &reason.text)
                {
                    open.dialog.append_message(lost);
                }
                open.dialog.set_buttons(recovery.buttons(connected));
            }
        }
    }

    pub(super) fn ask_save_edit(&mut self, edit: Edited, recovery: EditRecovery) {
        let panel = self.panel(edit.origin.side.other());
        let (mut dir, _) = self.last_local(panel);
        // Show in tab can leave this panel on the very copy the user wants to save.
        if dir.starts_with(&self.runtime_dir) {
            dir.clone_from(&self.home);
        }
        let dir = Location::Local(dir);
        let name = edit
            .copy
            .file_name()
            .and_then(|name| name.to_str())
            .unwrap_or_default();
        let name = if name == "~" || name.starts_with("\\~") {
            format!("./{name}")
        } else {
            name.to_owned()
        };
        let dialog = save::dialog(&fl!("edit-save-title"), &name)
            .with_text(Text::Wrap(place_text(&dir, &self.home)));
        self.dialogs.push_front(Open {
            dialog,
            purpose: Purpose::SaveEdit {
                dir,
                edit,
                recovery,
            },
        });
    }

    pub(super) fn keep_edit(&mut self, copy: PathBuf) -> Vec<Effect> {
        let mut effects = self.copy_kept(&copy, None);
        effects.insert(0, Effect::Keep(copy));
        effects
    }

    /// Reads `remote` again in the viewers on it, where the edited `copy` of it went back or
    /// was kept, and the name it was edited by in `dir`, which the copy has, where that is a
    /// symlink to it.
    pub(super) fn reread_edited(
        &mut self,
        copy: &Path,
        remote: &Location,
        dir: &Location,
    ) -> Vec<Effect> {
        let mut effects = self.reread(remote);
        if let Some(name) = copy.file_name()
            && child(dir, name.as_bytes()) != *remote
        {
            effects.extend(self.reread(&child(dir, name.as_bytes())));
        }
        effects
    }
}

impl EditRecovery {
    fn title(&self) -> String {
        match self {
            Self::UploadNotStarted(_) => fl!("edit-upload-not-started"),
            Self::UploadFailed(_) => fl!("edit-upload-failed"),
            Self::Review(_) => fl!("edit-review-changes"),
        }
    }

    fn reason(&self) -> Option<&Reason> {
        match self {
            Self::UploadNotStarted(reason) | Self::UploadFailed(reason) => Some(reason),
            Self::Review(error) => error.as_ref(),
        }
    }

    fn buttons(&self, connected: bool) -> Vec<Button> {
        let retry = if connected {
            Button::RetryUpload
        } else {
            Button::ConnectAndUpload
        };
        let (first, second) = match self {
            Self::UploadNotStarted(_) | Self::UploadFailed(_) => (retry, Button::Edit),
            Self::Review(_) => (Button::Edit, Button::Upload),
        };
        vec![
            first,
            second,
            Button::SaveAs,
            Button::ShowInTab(1),
            Button::Keep,
        ]
    }
}

/// Whether `there`, the file on a host that the edited copy is to replace, is as the copy `was`
/// before the editor, as it came: of its size and time, to the second, as SFTP keeps it. What a
/// side does not tell is not as it was.
pub(super) fn as_it_came(was: Stamp, there: &Metadata) -> bool {
    let seconds = |time: Option<SystemTime>| {
        let since = time.and_then(|time| time.duration_since(SystemTime::UNIX_EPOCH).ok());
        since.map(|since| since.as_secs())
    };
    there.kind == FileKind::File
        && was.size.is_some()
        && was.size == there.size
        && seconds(was.modified).is_some_and(|time| Some(time) == seconds(there.modified))
}

/// Where F4, or `f c`, by `purpose`, copies the file `name` of `host` for job `id`:
/// `edit-PID-N-host/name` in `runtime_dir`, or `diff-PID-N-host/name`. The file keeps its own
/// name, by which editors know its kind, in a directory of its own, which names the host.
pub(super) fn copy_path(
    runtime_dir: &Path,
    (purpose, id): (&str, u64),
    host: &str,
    name: &[u8],
) -> PathBuf {
    let mut dir = format!("{purpose}-{}-{id}-", std::process::id());
    let host = host.replace('/', "_");
    let mut end = host.len().min(NAME_MAX.saturating_sub(dir.len()));
    while !host.is_char_boundary(end) {
        end -= 1;
    }
    dir.push_str(&host[..end]);
    let name = std::ffi::OsStr::from_bytes(name);
    let name = Path::new(name)
        .file_name()
        .unwrap_or_else(|| "copy".as_ref());
    runtime_dir.join(dir).join(name)
}

/// The longest name of a file, in bytes, on the file systems of macOS and Linux.
const NAME_MAX: usize = 255;
