//! Copying and moving, and the questions they ask.

use std::os::unix::ffi::OsStrExt as _;
use std::path::Path;
use std::time::{Instant, SystemTime};

use noc_ops::{Choice, Conflict, CopyOptions, Resolution, Rest};
use noc_vfs::{Location, Metadata, RemotePath};
use tokio::sync::oneshot;
use tokio_util::sync::CancellationToken;
use unicode_segmentation::UnicodeSegmentation as _;

use crate::i18n::fl;
use crate::tui::cells::{self};
use crate::tui::dialog::{Button, Dialog, DialogEvent, Problem, Text};
use crate::tui::label::{self};
use crate::tui::panel::{self, child, location_text, place_text, stem_chars};
use crate::tui::tabs::PanelId;
use crate::tui::tasks::{TakenFile, TakenName};
use crate::tui::transfer::{self, Sources};
use crate::tui::window::Tone;

use super::editing::as_it_came;
use super::{
    Again, Answer, App, Change, CopyRequest, Effect, Job, JobKind, LinkRequest, Open, Purpose,
    Then, Way, file_name, files_and_dirs, within,
};

impl App {
    /// Asks where F5 copies, or F6 moves, the marked entries of the active panel, or the one
    /// under the cursor, as mc does, or on `..` its directory: the field opens with the other
    /// panel's location.
    pub(super) fn ask_transfer(&mut self, kind: transfer::Kind) {
        let panel = self.panel(self.active);
        let (dir, chosen) = panel.chosen();
        let sources = match chosen.as_slice() {
            [] => return,
            [entry] => Sources::One(prompt_name(&entry.name)),
            many => {
                let (files, dirs) = files_and_dirs(many);
                Sources::Many { files, dirs }
            }
        };
        let names = chosen.iter().map(|entry| entry.name.clone()).collect();
        let other = self.panel(self.active.other()).location().clone();
        let text = location_text(&other);
        let field = (text.clone(), text.graphemes(true).count());
        let panel = (self.shown(self.active), dir);
        self.open_transfer_in(panel, kind, &sources, names, field, Some((text, other)));
    }

    /// Asks where Shift+F5 copies the entry under the cursor of the active panel, or on `..` the
    /// directory shown, not the marked ones, as mc does: the field opens with its name, the
    /// cursor before its last extension, as when it is renamed in its row, so that the copy goes
    /// beside it under the name typed. A name that is not UTF-8 cannot be edited, which an error
    /// says: F5 copies it.
    pub(super) fn ask_duplicate(&mut self) {
        let Some((dir, entry)) = self.panel(self.active).under_cursor() else {
            return;
        };
        let (name, dir_like) = (entry.name.clone(), entry.is_dir_like());
        let Ok(text) = std::str::from_utf8(&name) else {
            let name = cells::sanitize(&name);
            self.show_error(&fl!("duplicate-not-utf8", name = name));
            return;
        };
        let cursor = stem_chars(text, dir_like);
        // Alone, `~` is the home directory.
        let field = if text == "~" {
            ("\\~".to_owned(), cursor + 1)
        } else {
            (text.to_owned(), cursor)
        };
        let sources = Sources::One(prompt_name(&name));
        let (panel, kind) = ((self.shown(self.active), dir), transfer::Kind::Copy);
        self.open_transfer_in(panel, kind, &sources, vec![name], field, None);
    }

    /// Opens the dialog of F5, F6, and Shift+F5 to do `kind` to `names` in `dir`, for `panel`,
    /// which its prompt names as `sources`: a field that opens with a text and the cursor before
    /// its character of that number, and whether to preserve attributes, for a copy or a move
    /// alike. `offered` is the location that the text stands for while it stays as it was.
    pub(super) fn open_transfer_in(
        &mut self,
        (panel, dir): (PanelId, Location),
        kind: transfer::Kind,
        sources: &Sources,
        names: Vec<Vec<u8>>,
        (text, cursor): (String, usize),
        offered: Option<(String, Location)>,
    ) {
        let preserve = self.copy_choices.preserve;
        let dialog = transfer::dialog(kind, sources, (&text, cursor), preserve);
        self.dialogs.push_back(Open {
            dialog,
            purpose: Purpose::Transfer {
                kind,
                panel,
                dir,
                names,
                sources: sources.clone(),
                offered,
            },
        });
    }

    /// Where a typed target points: `host:path` on a host the app knows, its path from its home
    /// directory, or a path from `dir`, where the sources are: on `..` the parent of the
    /// panel's directory, so that a name alone renames that directory.
    pub(super) fn resolve_target(&self, dir: &Location, text: &str) -> Option<Location> {
        if text.is_empty() {
            return None;
        }
        let target = match Location::parse(text) {
            Location::Remote { host, .. } if self.hosts.contains_key(&host) => {
                let path = &text[host.len() + 1..];
                let home = Location::Remote {
                    host,
                    path: RemotePath::default(),
                };
                panel::resolve(&home, &self.home, path)
            }
            _ => panel::resolve(dir, &self.home, text),
        };
        Some(self.absolute(target))
    }

    /// Starts copying or moving `names` from `dir` to `target`, or making links to them there,
    /// and shows its progress; a target that is one of the sources is an error, and so is one in
    /// a source for a copy or a move, and one on another machine for links.
    pub(super) fn start_transfer(
        &mut self,
        kind: transfer::Kind,
        dir: Location,
        names: &[Vec<u8>],
        target: Location,
        typed: Change,
    ) -> Vec<Effect> {
        let sources: Vec<Location> = names.iter().map(|name| child(&dir, name)).collect();
        let at = place_text(&target, &self.home);
        let error = |reason: String| Problem::new(kind.error(), reason).at(at.clone());
        if target == dir || sources.contains(&target) {
            self.show_problem_way(&error(fl!("transfer-same")), Way::Change(typed));
            return Vec::new();
        }
        let link = kind.link();
        if link.is_none()
            && let Some(source) = sources.iter().find(|source| within(source, &target))
        {
            let reason = fl!(
                "transfer-into-itself",
                path = place_text(source, &self.home)
            );
            self.show_problem_way(&error(reason), Way::Change(typed));
            return Vec::new();
        }
        let elsewhere = match (&dir, &target) {
            (Location::Local(_), Location::Local(_)) => false,
            (Location::Remote { host, .. }, Location::Remote { host: other, .. }) => host != other,
            _ => true,
        };
        if link.is_some() && elsewhere {
            let reason = fl!("transfer-link-elsewhere");
            self.show_problem_way(&error(reason), Way::Change(typed));
            return Vec::new();
        }
        let (Ok(from), Ok(to)) = (self.link_for(&dir), self.link_for(&target)) else {
            let away = if self.link_for(&dir).is_err() {
                &dir
            } else {
                &target
            };
            let away = away.clone();
            let again = Again::Transfer {
                kind,
                dir: dir.clone(),
                names: names.to_vec(),
                target: target.clone(),
                typed,
            };
            self.show_not_connected(kind.error(), &away, again);
            return Vec::new();
        };
        // The source, and the target if a panel shows it.
        let mut noted = self.note(&dir);
        noted.extend(self.note(&target));
        self.last_job += 1;
        let id = self.last_job;
        let cancel = CancellationToken::new();
        // Into the target, or to it as a new name in its parent; a move empties the source.
        let changes = [Some(target.clone()), target.parent(), Some(dir.clone())]
            .into_iter()
            .flatten()
            .collect();
        let job_kind = JobKind::Transfer {
            kind,
            from: dir,
            to: target.clone(),
        };
        let moved = match kind {
            transfer::Kind::Move => self.shown_among(&sources),
            _ => Vec::new(),
        };
        let job = Job::new(id, job_kind, changes, cancel.clone(), &self.home).followed(moved);
        let job = match names {
            [_] => job.typed(kind, target.clone(), typed),
            _ => job,
        };
        let options = CopyOptions {
            preserve: self.copy_choices.preserve,
            atomic: self.copy_choices.atomic,
            remove_sources: kind == transfer::Kind::Move,
            overwrite: false,
        };
        let pause = job.pause.subscribe();
        let effect = match link {
            Some(kind) => Effect::Link(LinkRequest {
                id,
                sources,
                target,
                kind,
                host: from,
                cancel,
                pause,
            }),
            None => Effect::Copy(CopyRequest {
                id,
                sources,
                target,
                hosts: (from, to),
                options,
                cancel,
                pause,
            }),
        };
        let mut effects = self.launch(job, effect);
        effects.extend(noted);
        effects
    }

    /// Asks what to do about `asked`, a taken name in the copy or link job `id` (ADR 0060), with
    /// Skip as the default. A job of one entry has no Skip, which would do what Abort does, and
    /// Abort is the default; at its last entry, no combo box asks about the names taken after
    /// it. Links, which have no size or time of their own, have it ask the same of each or not.
    pub(super) fn ask_conflict(&mut self, id: u64, at: Instant, asked: TakenName) {
        let Some(job) = self.jobs.iter_mut().find(|job| job.id == id) else {
            return;
        };
        // Only the original on the host can be replaced without a question.
        if let Some(Then::Discard { edit, .. }) = &job.then
            && asked.target == edit.remote
        {
            if as_it_came(edit.was, &asked.target_metadata) {
                let _ = asked.reply.send(Conflict::once(Choice::Overwrite));
            } else {
                let copy = edit.copy.clone();
                job.view.ask(at);
                self.ask_changed(id, asked, &copy);
            }
            return;
        }
        job.view.ask(at);
        let (single, more, links) = (job.view.single(), job.view.more(), job.kind.links());
        let mut buttons = vec![Button::Overwrite];
        if !single {
            buttons.push(Button::Skip);
        }
        buttons.extend([Button::Rename, Button::Abort]);
        let default = if single { buttons.len() - 1 } else { 1 };
        let source = &asked.source_metadata;
        let new = self.file_text(source.size, source.modified);
        let mut dialog = self.taken_dialog(
            &asked.target,
            &new,
            &asked.target_metadata,
            buttons,
            default,
        );
        if more {
            let mut rests = vec![fl!("copy-exists-ask"), fl!("copy-exists-same")];
            if !links {
                rests.extend([
                    fl!("copy-exists-older"),
                    fl!("copy-exists-smaller"),
                    fl!("copy-exists-larger"),
                    fl!("copy-exists-size-differs"),
                ]);
            }
            dialog = dialog
                .with_line()
                .with_combo_box(&fl!("copy-exists-rest"), &rests, 0);
        }
        let answer = Answer::Job {
            job: id,
            source: asked.source,
            reply: asked.reply,
        };
        self.queue_conflict(Open {
            dialog: dialog.with_focus_on_default(),
            purpose: Purpose::Conflict {
                answer,
                target: asked.target,
                free: asked.free,
            },
        });
    }

    /// Asks what to do about `asked`, the file on a host that `copy`, the edited copy of it, is
    /// to replace in the job `id`, as that file changed while it was edited: Overwrite, Rename…
    /// to put the copy beside it, or Cancel, the default, which leaves the copy where it is, as
    /// the question says. Its lines view the copy and the file there.
    fn ask_changed(&mut self, id: u64, asked: TakenName, copy: &Path) {
        let source = &asked.source_metadata;
        let edited = self.file_text(source.size, source.modified);
        let there = &asked.target_metadata;
        let there = self.file_text(there.size, there.modified);
        let message = [place_text(&asked.target, &self.home), fl!("edit-changed")].join("\n");
        let buttons = vec![Button::Overwrite, Button::Rename, Button::Cancel];
        let copy = cells::sanitize(copy.as_os_str().as_bytes());
        let dialog = Dialog::question(&fl!("edit-ask-title"), &message, buttons, 2, Tone::Warning)
            .with_line()
            .with_item(&fl!("edit-changed-edited"), &edited)
            .with_item(&fl!("edit-changed-host"), &there)
            .with_line()
            .with_text(Text::Line(fl!("edit-changed-kept")))
            .with_text(Text::Wrap(copy))
            .with_focus_on_default();
        let answer = Answer::Job {
            job: id,
            source: asked.source,
            reply: asked.reply,
        };
        self.queue_conflict(Open {
            dialog,
            purpose: Purpose::Conflict {
                answer,
                target: asked.target,
                free: asked.free,
            },
        });
    }

    /// Asks what to do about `taken`, the file at `target`, where a rename or a save, as
    /// `answer` says, was to put a file of `new`, its size and time: the question of a job about
    /// a taken name, for one file, with Overwrite, Rename…, and Cancel, the default.
    pub(super) fn ask_taken(
        &mut self,
        answer: Answer,
        target: Location,
        new: (Option<u64>, Option<SystemTime>),
        taken: TakenFile,
    ) {
        let new = self.file_text(new.0, new.1);
        let buttons = vec![Button::Overwrite, Button::Rename, Button::Cancel];
        let dialog = self
            .taken_dialog(&target, &new, &taken.target, buttons, 2)
            .with_focus_on_default();
        self.dialogs.push_back(Open {
            dialog,
            purpose: Purpose::Conflict {
                answer,
                target,
                free: taken.free,
            },
        });
    }

    /// The question about the taken name `target`, as a warning: its path; then, between lines,
    /// the line of the new file, which says `new`, and that of the file there, `existing`, each
    /// with its size and time, and each viewing its file; then `buttons`, of which `default`
    /// is the default.
    fn taken_dialog(
        &self,
        target: &Location,
        new: &str,
        existing: &Metadata,
        buttons: Vec<Button>,
        default: usize,
    ) -> Dialog {
        let title = fl!("copy-exists-title");
        let existing = self.file_text(existing.size, existing.modified);
        Dialog::question(
            &title,
            &place_text(target, &self.home),
            buttons,
            default,
            Tone::Warning,
        )
        .with_line()
        .with_item(&fl!("copy-exists-new"), new)
        .with_item(&fl!("copy-exists-existing"), &existing)
    }

    /// The size and the time of a file, as the question about a taken name shows them: to the
    /// second, so that files changed in one minute tell apart. What is unknown is dashes, a
    /// time in the shape and the cells of one, so that the sizes line up.
    fn file_text(&self, size: Option<u64>, modified: Option<SystemTime>) -> String {
        let formats = noc_locale::current();
        let unknown = fl!("copy-exists-unknown");
        let size = size.map_or_else(
            || unknown.clone(),
            |bytes| fl!("copy-exists-size", bytes = bytes),
        );
        let mut time = cells::mtime_seconds(modified, &self.tz, &formats);
        if time.is_empty() {
            time = cells::unknown_time_seconds(&unknown, &formats);
        }
        fl!("copy-exists-file", size = size, time = time)
    }

    /// An item previews its file and Rename… asks for a new name. Both keep the question and
    /// its focus for the return. `None` for any other press.
    pub(super) fn set_question_aside(&mut self, event: DialogEvent) -> Option<Vec<Effect>> {
        let Purpose::Conflict {
            answer,
            target,
            free,
        } = &self.dialogs.front()?.purpose
        else {
            return None;
        };
        match event {
            DialogEvent::Opened(index) => {
                let new = match answer {
                    Answer::Job { source, .. } => Ok(source.clone()),
                    Answer::Rename { from, .. } => Ok(from.clone()),
                    Answer::Save { bytes } => Err(bytes.clone()),
                };
                let target = target.clone();
                let question = self.dialogs.pop_front()?;
                Some(match (index, new) {
                    (0, Ok(location)) => self.view_for(location, question),
                    (0, Err(bytes)) => {
                        let name = file_name(&target).unwrap_or_default();
                        let name = String::from_utf8_lossy_owned(name);
                        self.view_text_for(name, bytes, question)
                    }
                    _ => self.view_for(target, question),
                })
            }
            DialogEvent::Pressed(Button::Rename) => {
                // A name that is not UTF-8 cannot be edited; one is typed in its place.
                let name = String::from_utf8(free.clone()).unwrap_or_default();
                let cursor = panel::stem_chars(&name, false);
                let (title, prompt) = (fl!("copy-rename-title"), fl!("copy-rename-prompt"));
                let dialog = Dialog::form(&title, &prompt, &name, &[]).with_cursor(cursor);
                let question = Box::new(self.dialogs.pop_front()?);
                self.dialogs.push_front(Open {
                    dialog,
                    purpose: Purpose::ConflictRename { question },
                });
                Some(Vec::new())
            }
            _ => None,
        }
    }

    /// Does what the question about the taken name `target`, `dialog`, was for, once `event`
    /// closed it: a job hears the answer; a rename or a save goes over the file there after
    /// Overwrite, and does nothing after Cancel. An edited copy that does not go over the file
    /// it came from stays where the question said, and the viewer on that file reads what is
    /// there now.
    pub(super) fn conflict_answered(
        &mut self,
        answer: Answer,
        target: Location,
        event: DialogEvent,
        dialog: &Dialog,
    ) -> Vec<Effect> {
        let overwrite = event == DialogEvent::Pressed(Button::Overwrite);
        match answer {
            Answer::Job { job, reply, .. } => {
                self.answered(job);
                let conflict = conflict_of(event, dialog);
                let abort = conflict.this == Choice::Abort;
                let _ = reply.send(conflict);
                if abort
                    && let Some(found) = self.jobs.iter_mut().find(|found| found.id == job)
                    && let Some(Then::Discard { edit, .. }) = found.then.take_if(
                        |then| matches!(then, Then::Discard { edit, .. } if edit.remote == target),
                    )
                {
                    let mut effects = self.reread_edited(&edit.copy, &edit.remote, &edit.dir);
                    self.copy_kept(&edit.copy, None);
                    effects.push(Effect::Keep(edit.copy));
                    return effects;
                }
            }
            Answer::Rename { panel, from } if overwrite => {
                return self.rename_entry(panel, from, target, true);
            }
            Answer::Save { bytes } if overwrite => return self.write_file(target, bytes, true),
            Answer::Rename { .. } | Answer::Save { .. } => {}
        }
        Vec::new()
    }

    /// Answers `question`, a [`Purpose::Conflict`], with Rename… to `text`, typed from the
    /// directory of the file there: a job copies there, and reads the directory it names again
    /// once it ends; a rename or a save goes there, and asks again if that name is taken too.
    pub(super) fn rename_conflict(&mut self, question: Open, text: &str) -> Vec<Effect> {
        let Purpose::Conflict { answer, target, .. } = question.purpose else {
            return Vec::new();
        };
        let dir = target.parent().unwrap_or(target);
        let location = self.absolute(panel::resolve(&dir, &self.home, text));
        match answer {
            Answer::Job { job, reply, .. } => {
                let path = match &location {
                    Location::Local(path) => path.as_os_str().as_bytes().to_vec(),
                    Location::Remote { path, .. } => path.as_bytes().to_vec(),
                };
                if let Some(dir) = location.parent()
                    && let Some(job) = self.jobs.iter_mut().find(|found| found.id == job)
                    && !job.changes.contains(&dir)
                {
                    job.changes.push(dir);
                }
                self.answered(job);
                let conflict = Conflict {
                    this: Choice::Rename(path),
                    rest: rest_of(&question.dialog),
                };
                let _ = reply.send(conflict);
                Vec::new()
            }
            Answer::Rename { panel, from } => self.rename_entry(panel, from, location, false),
            Answer::Save { bytes } => self.write_file(location, bytes, false),
        }
    }

    /// Asks what to do about `problem`, a failure in the job `id`, which waits for `reply`:
    /// Retry, the default, unless it would fail again, as `retry` says; Skip, unless the entry
    /// is the `single` one, where it would do what Abort does; and Abort. Where `more` entries
    /// come after it, a combo box asks about the failures after it too.
    pub(super) fn failure_question(
        id: u64,
        problem: &Problem,
        (retry, single, more): (bool, bool, bool),
        reply: oneshot::Sender<Resolution>,
    ) -> Open {
        let mut buttons = Vec::new();
        if retry {
            buttons.push(Button::Retry);
        }
        if !single {
            buttons.push(Button::Skip);
        }
        buttons.push(Button::Abort);
        let mut dialog = Dialog::failure(problem, buttons, 0);
        if more {
            let mut rests = vec![fl!("copy-exists-ask"), fl!("failure-skip-all")];
            if problem.code().is_some() {
                rests.push(fl!("failure-skip-same"));
            }
            dialog = dialog
                .with_line()
                .with_combo_box(&fl!("copy-exists-rest"), &rests, 0);
        }
        Open {
            dialog: dialog.with_focus_on_default(),
            purpose: Purpose::Failure {
                job: id,
                retry,
                reply,
            },
        }
    }
}

/// The answer of `dialog`, the question about a taken name, closed by `event`.
fn conflict_of(event: DialogEvent, dialog: &Dialog) -> Conflict {
    let this = match event {
        DialogEvent::Pressed(Button::Overwrite) => Choice::Overwrite,
        DialogEvent::Pressed(Button::Skip) => Choice::Skip,
        _ => Choice::Abort,
    };
    Conflict {
        this,
        rest: rest_of(dialog),
    }
}

/// What the question about a taken name, `dialog`, says to do about the names taken after it,
/// by its combo box.
fn rest_of(dialog: &Dialog) -> Rest {
    const RESTS: [Rest; 6] = [
        Rest::Ask,
        Rest::Same,
        Rest::OverwriteOlder,
        Rest::OverwriteSmaller,
        Rest::OverwriteLarger,
        Rest::OverwriteSizeDiffers,
    ];
    RESTS.get(dialog.chosen(0)).copied().unwrap_or(Rest::Ask)
}

/// A name for the prompt of a dialog, where `&` marks the letter of the field; a name's is a
/// character.
pub(super) fn prompt_name(name: &[u8]) -> String {
    label::escape(&cells::sanitize(name))
}
