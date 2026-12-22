//! Editing files with the editor and opening them externally.

use std::os::unix::ffi::OsStrExt as _;
use std::path::{Path, PathBuf};
use std::time::SystemTime;

use noc_vfs::{FileKind, Location, Metadata};
use noc_viewer::Stamp;
use tokio_util::sync::CancellationToken;

use crate::i18n::fl;
use crate::tui::cells::{self};
use crate::tui::describe::Reason;
use crate::tui::dialog::{Button, Dialog, Problem};
use crate::tui::panel::{child, home_text, place_text, short_size};
use crate::tui::tasks::HostLink;
use crate::tui::transfer::{self};
use crate::tui::window::Tone;

use super::{
    Again, App, Editing, Effect, Handover, Job, JobKind, Message, Open, Purpose, Sniffed, Sniffing,
    Then, Way,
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
        self.ask_edit(dir, &name, None)
    }

    /// Edits the file `name` in `dir`, at `line` if there is one, once its first bytes and its
    /// size are read, which tell whether it asks first. On a host that is not connected, it
    /// says so at once.
    pub(super) fn ask_edit(
        &mut self,
        dir: Location,
        name: &[u8],
        line: Option<u64>,
    ) -> Vec<Effect> {
        let location = child(&dir, name);
        let Ok(host) = self.handle_for(&location) else {
            return self.edit_file(dir, name, line, None);
        };
        self.last_job += 1;
        let id = self.last_job;
        self.edits.sniffing = Some(Sniffing {
            id,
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
            dir, name, line, ..
        }) = self.edits.sniffing.take_if(|sniffing| sniffing.id == id)
        else {
            return Vec::new();
        };
        match result {
            Ok(sniffed) => self.edit_sniffed(dir, name, line, sniffed),
            Err(reason) if matches!(dir, Location::Remote { .. }) => {
                let path = place_text(&child(&dir, &name), &self.home);
                let problem = Problem::new(fl!("edit-error"), reason.sanitized()).at(path);
                let again = Again::EditFile { dir, name, line };
                self.show_problem_way(&problem, Way::Again(again));
                Vec::new()
            }
            Err(reason) => {
                let reason = reason.one_line();
                tracing::info!(%reason, "cannot tell whether a file to edit is binary");
                self.edit_file(dir, &name, line, None)
            }
        }
    }

    /// Edits the file `name` in `dir`, at `line`, as `sniffed` tells it is, and where: one that
    /// looks binary, or one larger than `edit.large_mib`, after a question whose default is
    /// Cancel.
    pub(super) fn edit_sniffed(
        &mut self,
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
            (false, None) => return self.edit_file(dir, &name, line, real),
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
        self.dialogs.push_back(Open {
            dialog,
            purpose: Purpose::EditAnyway {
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
                    file: path,
                    remote: None,
                    dir,
                    line,
                });
                return noted;
            }
            return Vec::new();
        };
        let Ok(Some(handle)) = self.link_for(&location) else {
            let again = Again::EditFile {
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
            file: file.clone(),
            remote: Some(location.clone()),
            dir,
            line,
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
        self.handovers.push_back(Handover::Edit {
            file: editing.file.clone(),
            line: editing.line,
            copy: editing.remote.is_some(),
        });
        self.edits.ready.push_back(editing);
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

    /// Takes the end of the editor: how the file was before, if it changed, or why the editor
    /// could not run. A changed copy of a remote file goes back.
    pub(crate) fn edited(&mut self, result: Result<Option<Stamp>, Reason>) -> Vec<Effect> {
        let Some(editing) = self.edits.ready.pop_front() else {
            return Vec::new();
        };
        match result {
            Ok(changed) => self.finish_edit(editing, changed),
            Err(reason) => {
                let path = editing.remote.as_ref().map_or_else(
                    || home_text(&editing.file, &self.home),
                    |remote| place_text(remote, &self.home),
                );
                let mut reason = reason.sanitized();
                if editing.remote.is_some() {
                    let copy = home_text(&editing.file, &self.home);
                    reason.text.push('\n');
                    reason.text.push_str(&fl!("edit-copy-path", copy = copy));
                }
                let problem = Problem::new(fl!("edit-error"), reason).at(path);
                self.show_problem_way(&problem, Way::Again(Again::Edit(editing)));
                Vec::new()
            }
        }
    }

    /// The hosts of uploads waiting for Connect, before they have a job of their own.
    pub(super) fn waiting_edits(&self) -> impl DoubleEndedIterator<Item = &String> {
        self.pending.iter().filter_map(|again| match again {
            Again::SendBack {
                remote: Location::Remote { host, .. },
                ..
            } => Some(host),
            _ => None,
        })
    }

    pub(crate) fn copy_kept(&mut self, path: &Path, reason: Option<Reason>) {
        self.edits.kept.insert(path.to_owned());
        // A cleanup result can arrive after F10. Show it before asking again with No selected.
        let quitting = self
            .dialogs
            .iter()
            .any(|o| matches!(o.purpose, Purpose::Quit));
        if quitting {
            self.dialogs.retain(|o| !matches!(o.purpose, Purpose::Quit));
        }
        if let Some(reason) = reason {
            let path = home_text(path, &self.home);
            self.show_problem(&Problem::new(fl!("edit-copy-kept"), reason.sanitized()).at(path));
        }
        if quitting {
            self.ask_quit();
        }
    }

    /// Ends the edit of `editing`: panels on a local file's directory read it again, and so
    /// does the viewer on the file if it `changed`, which says how it was before; the copy of a
    /// remote file goes back if it changed, and goes away if not.
    pub(super) fn finish_edit(&mut self, editing: Editing, changed: Option<Stamp>) -> Vec<Effect> {
        let Some(remote) = editing.remote else {
            let mut effects = self.reload(&editing.dir);
            if changed.is_some() {
                effects.extend(self.reread(&Location::Local(editing.file)));
            }
            return effects;
        };
        let Some(was) = changed else {
            return vec![Effect::Discard(editing.file)];
        };
        self.send_back(editing.file, remote, editing.dir, was)
    }

    /// Copies `copy`, the edited copy of `remote`, back over it, and removes it then; panels on
    /// `dir`, and on the directory of `remote` where a symlink in `dir` leads to it, read them
    /// again. A `remote` that is no longer as the copy `was` before the editor is asked about
    /// first ([`App::ask_changed`]).
    pub(super) fn send_back(
        &mut self,
        copy: PathBuf,
        remote: Location,
        dir: Location,
        was: Stamp,
    ) -> Vec<Effect> {
        let Ok(Some(handle)) = self.link_for(&remote) else {
            self.keep_edit(copy, remote, dir, was, &fl!("error-connection-closed"));
            return Vec::new();
        };
        self.last_job += 1;
        let id = self.last_job;
        let cancel = CancellationToken::new();
        let then = Then::Discard {
            copy: copy.clone(),
            remote: remote.clone(),
            dir: dir.clone(),
            was,
        };
        let kind = JobKind::Transfer {
            kind: transfer::Kind::Copy,
            from: Location::Local(copy.parent().map_or_default(Path::to_path_buf)),
            to: remote.clone(),
        };
        let mut changes = vec![dir];
        changes.extend(remote.parent().filter(|parent| !changes.contains(parent)));
        let job = Job::new(id, kind, changes, cancel.clone(), &self.home).then(then);
        let pause = job.pause.subscribe();
        self.jobs.push(job);
        vec![Effect::SendBack {
            id,
            copy,
            target: remote,
            host: Some(handle),
            cancel,
            pause,
        }]
    }

    /// Says that `copy`, the edited copy of `remote`, which `was` so before the editor, could
    /// not go back, `why`, and where it stays; Retry sends it again.
    pub(super) fn keep_edit(
        &mut self,
        copy: PathBuf,
        remote: Location,
        dir: Location,
        was: Stamp,
        why: &str,
    ) {
        let shown = cells::sanitize(copy.as_os_str().as_bytes());
        let reason = [why.to_owned(), fl!("edit-kept-copy", copy = shown)].join("\n");
        let problem = Problem::new(fl!("edit-kept"), reason).at(place_text(&remote, &self.home));
        let again = Again::SendBack {
            copy,
            remote,
            dir,
            was,
        };
        self.show_problem_way(&problem, Way::Again(again));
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
