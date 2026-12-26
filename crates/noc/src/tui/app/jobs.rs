//! Jobs: starting them, their events, and the list of them.

use std::collections::HashMap;
use std::time::Instant;

use noc_ops::{Decision, Resolution, Step};
use noc_vfs::{FileKind, Location};
use tokio_util::sync::CancellationToken;

use crate::i18n::fl;
use crate::tui::cells::{self};
use crate::tui::dialog::{Button, Dialog, Problem};
use crate::tui::jobs::{JobsEvent, Row};
use crate::tui::keymap::{Resolved, Typed};
use crate::tui::panel::{Destination, Panel, child, place_text};
use crate::tui::progress::{Found, JobView};
use crate::tui::tasks::{HostHandle, HostLink, JobEvent, Relink};
use crate::tui::window::Tone;

use super::{
    Again, App, EditRecovery, Effect, Host, Job, JobKind, Open, Purpose, Shown, Sight, Then, Way,
    below, files_and_dirs, within,
};

impl App {
    /// Gives a key to the job in front, if there is one, with its count: Abort asks before it
    /// stops it, Send to background returns to the panels or viewer, and Pause and Resume hold
    /// and continue it.
    pub(super) fn handle_job(&mut self, input: Resolved) -> bool {
        let typed = Typed {
            resolved: input,
            extra: self.extra,
        };
        let Some(index) = self.front_job_index() else {
            return false;
        };
        let job = &mut self.jobs[index];
        match job.view.handle(typed) {
            Some(Button::Abort) => {
                let id = job.id;
                self.ask_abort(id);
            }
            Some(Button::Background) => job.background = true,
            Some(button @ (Button::Pause | Button::Resume)) => {
                let id = job.id;
                self.pause_job(id, button == Button::Pause);
            }
            _ => {}
        }
        true
    }

    /// Pause holds the job `id`, if `paused`, and Resume lets it go on.
    fn pause_job(&mut self, id: u64, paused: bool) {
        if let Some(job) = self.jobs.iter_mut().find(|job| job.id == id) {
            job.pause.send_replace(paused);
            job.view.pause(paused, Instant::now());
        }
    }

    /// Gives a key to the list of jobs, if it is open, with its count: Show brings a job to the
    /// front, in place of the list; Pause and Resume hold the selected job and let it go on.
    pub(super) fn handle_jobs_list(&mut self, input: Resolved) -> bool {
        let rows = self.job_rows();
        let typed = Typed {
            resolved: input,
            extra: self.extra,
        };
        let Some(list) = &mut self.jobs_list else {
            return false;
        };
        match list.handle(typed, &rows) {
            JobsEvent::Pending => {}
            JobsEvent::Show(id) => {
                self.show_job(id);
                self.jobs_list = None;
            }
            JobsEvent::Pause { id, paused } => self.pause_job(id, paused),
            JobsEvent::Abort(id) => self.ask_abort(id),
            JobsEvent::Closed => self.jobs_list = None,
        }
        true
    }

    pub(super) fn show_job(&mut self, id: u64) -> Option<&mut JobView> {
        let job = self.jobs.iter_mut().find(|job| job.id == id)?;
        job.background = false;
        Some(&mut job.view)
    }

    /// Asks before Abort stops the job `id`, with No as the default, so that a stray Esc or
    /// `q` does not throw its work away, nor a job that waits its turn (ADR 0102, ADR 0108);
    /// one already aborting is left as it is.
    fn ask_abort(&mut self, id: u64) {
        let Some(job) = self.jobs.iter().find(|job| job.id == id) else {
            return;
        };
        if job.cancel.is_cancelled() {
            return;
        }
        self.dialogs.push_front(Open {
            dialog: abort_question(job),
            purpose: Purpose::Abort { job: id },
        });
    }

    /// Stops the job `id`; one that waits goes at once, as it has not started.
    pub(super) fn abort_job(&mut self, id: u64) -> Vec<Effect> {
        if let Some(effects) = self.abort_viewer(|v| v.job == Some(id)) {
            return effects;
        }
        let Some(job) = self.jobs.iter_mut().find(|job| job.id == id) else {
            return Vec::new();
        };
        if job.queued.is_some() {
            self.end_job(id);
        } else {
            if let Some(Then::Discard {
                recovery: None,
                failure,
                ..
            }) = &mut job.then
                && let Some((_, since)) = quiet_of(&self.hosts, &job.hosts)
            {
                let seconds = since.elapsed().as_secs();
                *failure = Some(fl!("error-sftp-silent", seconds = seconds).into());
            }
            job.abort();
            self.dialogs.retain(|open| !open.asks_for(id));
        }
        Vec::new()
    }

    /// The worker owns its temporary files. Its questions go away with the viewer's job,
    /// including any that arrived while Abort was asking.
    pub(super) fn stop_viewer_job(&mut self, id: Option<u64>) -> Vec<Effect> {
        let Some(job) = id.and_then(|id| self.end_job(id)) else {
            return Vec::new();
        };
        job.cancel.cancel();
        self.start_queued()
    }

    /// The jobs, as the list shows them.
    pub(super) fn job_rows(&self) -> Vec<Row> {
        let now = Instant::now();
        self.jobs
            .iter()
            .map(|job| {
                let summary = job.view.summary(now);
                Row {
                    id: job.id,
                    title: job.view.title().to_owned(),
                    state: summary.state,
                    shade: summary.shade,
                    speed: summary.speed,
                    left: summary.left,
                    current: summary.current,
                    pause: job.view.pause_button(),
                    abort: job.view.abort_button(),
                }
            })
            .collect()
    }

    /// The job `id` has the answer to its question and goes on, with its clock.
    pub(super) fn answered(&mut self, id: u64) {
        if let Some(job) = self.jobs.iter_mut().find(|job| job.id == id) {
            job.view.answered(Instant::now());
        }
    }

    /// A later download must leave the controls of an upload or local save accessible. A
    /// preview of its overwrite question or a log opened over it still takes precedence.
    pub(super) fn front_edit_index(&self) -> Option<usize> {
        let opened = self.viewing.as_ref().map_or(0, |viewing| viewing.opened);
        self.jobs.iter().rposition(|job| {
            job.id > opened && !job.background && matches!(job.then, Some(Then::Discard { .. }))
        })
    }

    pub(super) fn front_job_index(&self) -> Option<usize> {
        self.front_edit_index()
            .or_else(|| self.jobs.iter().rposition(|job| !job.background))
    }

    pub(super) fn in_front(&self) -> Option<&Job> {
        self.front_job_index().map(|index| &self.jobs[index])
    }

    /// How much the screen shows of `job`: its window while it is in front, else its row while
    /// the list of jobs is open, else only its share of the corner.
    pub(super) fn sight(&self, job: &Job) -> Sight {
        if !job.background {
            Sight::Window
        } else if self.jobs_list.is_some() {
            Sight::Row
        } else {
            Sight::Corner
        }
    }

    /// Asks before F8 deletes the marked entries of the active panel, or the one under the
    /// cursor, in red with Yes as the default, as mc does; or on `..` its directory, with No as
    /// the default, as the cursor lands there in every directory it enters.
    pub(super) fn ask_delete(&mut self) {
        let panel = self.panel(self.active);
        let (dir, chosen) = panel.chosen();
        let message = match chosen.as_slice() {
            [] => return,
            [entry] => {
                let name = cells::sanitize(&entry.name);
                if entry.metadata.kind == FileKind::Dir {
                    fl!("delete-directory", name = name)
                } else {
                    fl!("delete-file", name = name)
                }
            }
            many => {
                let (files, dirs) = files_and_dirs(many);
                fl!("delete-many", files = files, dirs = dirs)
            }
        };
        let names = chosen.iter().map(|entry| entry.name.clone()).collect();
        let buttons = vec![Button::Yes, Button::No];
        let default = usize::from(&dir != panel.location());
        let title = fl!("delete-title");
        let dialog = Dialog::question(&title, &message, buttons, default, Tone::Warning);
        self.dialogs.push_back(Open {
            dialog,
            purpose: Purpose::Delete { dir, names },
        });
    }

    /// Starts deleting `names` in `dir`, and shows its progress.
    pub(super) fn start_delete(&mut self, dir: Location, names: &[Vec<u8>]) -> Vec<Effect> {
        let Ok(host) = self.link_for(&dir) else {
            let again = Again::Delete {
                dir: dir.clone(),
                names: names.to_vec(),
            };
            self.show_not_connected(fl!("delete-error"), &dir, again);
            return Vec::new();
        };
        let targets: Vec<Location> = names.iter().map(|name| child(&dir, name)).collect();
        let noted = self.note(&dir);
        self.last_job += 1;
        let id = self.last_job;
        let cancel = CancellationToken::new();
        let job = Job::new(id, JobKind::Delete, vec![dir], cancel.clone(), &self.home)
            .followed(self.shown_among(&targets));
        let effect = Effect::Delete {
            id,
            targets,
            host,
            cancel,
            pause: job.pause.subscribe(),
        };
        let mut effects = self.launch(job, effect);
        effects.extend(noted);
        effects
    }

    /// Those of `sources` that panels show or are in, shown or hidden: a job that moves or
    /// deletes them takes those panels along.
    pub(super) fn shown_among(&self, sources: &[Location]) -> Vec<Location> {
        let panels: Vec<&Panel> = self
            .panel_ids()
            .into_iter()
            .filter_map(|id| self.panel_of(id))
            .collect();
        sources
            .iter()
            .filter(|source| panels.iter().any(|panel| within(source, panel.location())))
            .cloned()
            .collect()
    }

    /// Takes the panels on `source` or in it, which a job or Shift+F6 moved or deleted, along:
    /// to the same place in where it was `placed`, or else up once a reading finds it gone. A
    /// panel already going elsewhere, not into `source`, keeps that newer request.
    pub(crate) fn take_along(
        &mut self,
        source: &Location,
        placed: Option<&Location>,
    ) -> Vec<Effect> {
        let mut effects = Vec::new();
        for id in self.panel_ids() {
            // shortcut: a panel whose newer request fails stays on the gone source, upgrade if
            // users hit it.
            let Some(panel) = self.panel_of(id).filter(|panel| {
                panel
                    .pending_request()
                    .is_none_or(|request| within(source, &request.location))
            }) else {
                continue;
            };
            let Some(names) = below(source, panel.location()) else {
                continue;
            };
            let destination = placed.map_or_else(
                || panel.here(),
                |to| Destination::to(names.iter().fold(to.clone(), |at, name| child(&at, name))),
            );
            effects.extend(if placed.is_some() {
                self.go(id, destination)
            } else {
                self.climb(id, destination)
            });
        }
        effects
    }

    /// Starts `job` with `effect`, or lets it wait while as many jobs run as
    /// `transfer.parallel_jobs` allows. The jobs of F4 never wait.
    pub(super) fn launch(&mut self, mut job: Job, effect: Effect) -> Vec<Effect> {
        let running = self.jobs.iter().filter(|job| job.queued.is_none()).count();
        if job.then.is_some() || running < self.parallel_jobs {
            self.jobs.push(job);
            return vec![effect];
        }
        job.view.wait();
        job.queued = Some(effect);
        self.jobs.push(job);
        Vec::new()
    }

    /// Starts the jobs that wait, the oldest first, as far as `transfer.parallel_jobs` allows;
    /// Abort, if it asks about one of them, asks again about a job that runs, with No.
    pub(super) fn start_queued(&mut self) -> Vec<Effect> {
        let mut running = self.jobs.iter().filter(|job| job.queued.is_none()).count();
        let mut effects = Vec::new();
        for job in &mut self.jobs {
            if running >= self.parallel_jobs {
                break;
            }
            if let Some(effect) = job.queued.take() {
                job.view.scanning(Found::default(), Instant::now());
                effects.push(effect);
                running += 1;
                for open in &mut self.dialogs {
                    if matches!(open.purpose, Purpose::Abort { job: asked } if asked == job.id) {
                        open.dialog = abort_question(job);
                    }
                }
            }
        }
        effects
    }

    /// Takes a report from the job `id`, as [`App::job_event`] does, and tells whether the
    /// screen changes with it. A job reports every chunk it moves, which come in batches up to
    /// 50 a second, while its window, or its row in the list of jobs, changes only when what it
    /// shows does, and the corner shows only how far the jobs in the background are together,
    /// in percent: the screen draws when one of these changes, not for every batch.
    pub(crate) fn job_report(&mut self, id: u64, event: JobEvent) -> (Vec<Effect>, bool) {
        if !event.is_progress() {
            return (self.job_event(id, event), true);
        }
        let now = Instant::now();
        let shown = self.job_shown(id, now);
        let corner = self.corner();
        let effects = self.job_event(id, event);
        let changes = self.job_shown(id, now) != shown || self.corner() != corner;
        (effects, changes)
    }

    /// What the screen shows at `now` of the job `id` beyond its share of the corner.
    fn job_shown(&self, id: u64, now: Instant) -> Option<Shown> {
        let job = self.jobs.iter().find(|job| job.id == id)?;
        match self.sight(job) {
            Sight::Window => Some(Shown::Window(Box::new(job.view.look(now)))),
            Sight::Row => Some(Shown::Row(job.view.look(now).row())),
            Sight::Corner => None,
        }
    }

    /// Takes a report from the job `id`: progress for its window, a failure for a dialog
    /// that waits for an answer, or its end.
    pub(crate) fn job_event(&mut self, id: u64, event: JobEvent) -> Vec<Effect> {
        let Some(job) = self.jobs.iter_mut().find(|job| job.id == id) else {
            return Vec::new();
        };
        match event {
            JobEvent::Scanning { at, found } => {
                job.typed = None;
                job.view.scanning(found, at);
            }
            JobEvent::Progress {
                current,
                target,
                reports,
            } => {
                job.typed = None;
                if let Some((&(at, counts), before)) = reports.split_last() {
                    for &(at, counts) in before {
                        job.view.passed(counts, at);
                    }
                    let target = target.as_ref().map(|target| place_text(target, &self.home));
                    job.view
                        .working(place_text(&current, &self.home), target, counts, at);
                }
            }
            JobEvent::Exists { .. } | JobEvent::Failed { .. } if job.cancel.is_cancelled() => {}
            JobEvent::OwnershipChanged { path, reason } => {
                let problem = Problem::new(fl!("step-set-attributes"), reason.sanitized())
                    .at(place_text(&path, &self.home));
                self.show_problem(&problem);
            }
            JobEvent::Exists { at, taken } => self.ask_conflict(id, at, *taken),
            JobEvent::Placed { source, target } => {
                if let Some((_, placed)) = job.followed.iter_mut().find(|(at, _)| *at == source) {
                    *placed = Some(target);
                }
            }
            JobEvent::Failed {
                at,
                path,
                step,
                reason,
                retry,
                reply,
            } => {
                job.view.failed(at);
                let away = away_of(&self.hosts, &job.hosts);
                if let Some(Then::Discard { failure, .. }) = &mut job.then {
                    // Finish the attempt before offering the same guarded file to another job.
                    // An explicit Reconnect on a silent host can still resume this attempt.
                    *failure = Some(reason.clone());
                    if !retry || away.is_none() {
                        let _ = reply.send(Resolution::once(Decision::Abort));
                        return Vec::new();
                    }
                }
                // Before any work, the user can still change the destination.
                if !retry && let Some((kind, target, typed)) = job.typed.take() {
                    let _ = reply.send(Resolution::once(Decision::Abort));
                    let problem = Problem::new(kind.error(), reason.sanitized())
                        .at(place_text(&target, &self.home));
                    self.show_problem_way(&problem, Way::Change(typed));
                    return Vec::new();
                }
                let title = step_text(&job.kind, step);
                let problem =
                    Problem::new(title, reason.sanitized()).at(place_text(&path, &self.home));
                let (single, more) = (job.view.single(), job.view.more());
                let question = Self::failure_question(id, &problem, (retry, single, more), reply);
                if let Some(host) = away {
                    job.view.away(Some(cells::sanitize(host.as_bytes())));
                    job.held = Some(Box::new(question));
                } else if matches!(job.then, Some(Then::Edit(_))) {
                    self.queue_over_log(question);
                } else {
                    self.dialogs.push_back(question);
                }
            }
            JobEvent::Permissions(mut visited) => {
                if let JobKind::Attributes { inodes, .. } = &mut job.kind {
                    visited.extend(inodes.drain());
                    *inodes = visited;
                }
            }
            JobEvent::Sums(sums) => {
                if let Some(hashing) = &mut job.hashing {
                    hashing.sums = Some(sums);
                }
            }
            JobEvent::EditFailed(reason) => {
                if let Some(Then::Discard { failure, .. }) = &mut job.then {
                    *failure = Some(reason);
                }
                return self.job_finished(id, false);
            }
            JobEvent::UploadFailed { aside } => {
                if let Some(Then::Discard { edit, .. }) = &mut job.then {
                    edit.aside = aside;
                }
                return self.job_finished(id, false);
            }
            JobEvent::Finished { complete } => return self.job_finished(id, complete),
        }
        Vec::new()
    }

    fn job_finished(&mut self, id: u64, complete: bool) -> Vec<Effect> {
        let Some(job) = self.end_job(id) else {
            return Vec::new();
        };
        if let Some(hashing) = job.hashing {
            self.show_sums(id, hashing);
        }
        // Abort can still stop the editor or comparison, but cannot undo a committed upload.
        let aborted = matches!(job.then, Some(Then::Edit(_) | Then::Diff { .. }))
            && job.cancel.is_cancelled();
        let mut effects = job
            .then
            .map_or_else(Vec::new, |then| self.follow_up(then, complete && !aborted));
        for (source, placed) in job.followed {
            effects.extend(self.take_along(&source, placed.as_ref()));
        }
        if let JobKind::Attributes { inodes, .. } = job.kind {
            for tab in self.left.iter_mut().chain(self.right.iter_mut()) {
                tab.panel.permissions_changed(&job.changes, &inodes);
            }
        } else {
            for (index, dir) in job.changes.iter().enumerate() {
                if !job.changes[..index].contains(dir) {
                    effects.extend(self.reload(dir));
                }
            }
        }
        effects.extend(self.start_queued());
        effects
    }

    /// Takes the job `id` away, with the questions it asked.
    fn end_job(&mut self, id: u64) -> Option<Job> {
        let index = self.jobs.iter().position(|job| job.id == id)?;
        let job = self.jobs.remove(index);
        self.edits.holding.take_if(|held| *held == id);
        self.dialogs.retain(|open| !open.asks_for(job.id));
        let mut next = self.viewing.as_mut();
        while let Some(viewing) = next {
            if viewing.job == Some(id) {
                viewing.job = None;
            }
            if viewing
                .question
                .as_ref()
                .is_some_and(|open| open.asks_for(job.id))
            {
                viewing.question = None;
            }
            next = viewing.under.as_deref_mut();
        }
        Some(job)
    }

    pub(super) fn queue_conflict(&mut self, question: Open) {
        if let Some(question) = self.ready_conflict(question) {
            self.queue_over_log(question);
        }
    }

    pub(super) fn restore_conflict(&mut self, question: Open) {
        if let Some(question) = self.ready_conflict(question) {
            self.dialogs.push_front(question);
        }
    }

    /// A job can lose its host before the question arrives or while a preview or Rename is open.
    fn ready_conflict(&mut self, question: Open) -> Option<Open> {
        if let Some(job) = self.jobs.iter_mut().find(|job| question.asks_for(job.id)) {
            if job.cancel.is_cancelled() {
                return None;
            }
            if away_of(&self.hosts, &job.hosts).is_some() {
                job.held = Some(Box::new(question));
                return None;
            }
        }
        Some(question)
    }

    /// Jobs wait for the next connection. An interrupted F4 upload goes to recovery unless
    /// the user already chose Reconnect in the question about a silent server.
    pub(super) fn hold_jobs(&mut self, host: &str, recover: bool) {
        let shown = cells::sanitize(host.as_bytes());
        for job in &mut self.jobs {
            if !job.hosts.iter().any(|on| on == host) {
                continue;
            }
            if recover && job.uploads_edit() {
                job.stop_upload(self.failed.get(host));
                self.dialogs.retain(|open| !open.asks_for(job.id));
                continue;
            }
            job.view.away(Some(shown.clone()));
            let asked = self.dialogs.iter().position(|open| {
                matches!(
                    open.purpose,
                    Purpose::Failure { .. } | Purpose::Conflict { .. }
                ) && open.asks_for(job.id)
            });
            if let Some(open) = asked.and_then(|index| self.dialogs.remove(index)) {
                job.held = Some(Box::new(open));
            }
        }
    }

    /// Tells each job whether a host it works on says nothing, as its connection knows
    /// (ADR 0099).
    pub(super) fn sync_quiet(&mut self) {
        for job in &mut self.jobs {
            job.view
                .quiet(quiet_of(&self.hosts, &job.hosts), job.uploads_edit());
        }
    }

    /// Lets the jobs whose hosts are all connected again go on, trying again what failed as
    /// one was lost.
    pub(super) fn resume_jobs(&mut self) {
        let now = Instant::now();
        for index in 0..self.jobs.len() {
            let job = &mut self.jobs[index];
            if away_of(&self.hosts, &job.hosts).is_some() {
                continue;
            }
            job.view.away(None);
            let Some(open) = job.held.take() else {
                continue;
            };
            if let Purpose::Failure {
                retry: true, reply, ..
            } = open.purpose
            {
                job.view.answered(now);
                if let Some(Then::Discard { failure, .. }) = &mut job.then {
                    *failure = None;
                }
                let _ = reply.send(Resolution::once(Decision::Retry));
            } else if matches!(job.then, Some(Then::Edit(_)))
                || matches!(open.purpose, Purpose::Conflict { .. })
            {
                self.queue_over_log(*open);
            } else {
                self.dialogs.push_back(*open);
            }
        }
    }

    /// Stops the jobs on `host`, which the user gave up or disconnected. Only the worker can
    /// tell whether an upload was already confirmed or a comparison created its directory.
    pub(super) fn end_jobs_on(&mut self, host: &str) -> Vec<Effect> {
        let lost: Vec<u64> = self
            .jobs
            .iter()
            .filter(|job| job.hosts.iter().any(|on| on == host))
            .map(|job| job.id)
            .collect();
        let mut effects = Vec::new();
        for id in lost {
            if let Some(stopped) = self.abort_viewer(|v| v.job == Some(id)) {
                effects.extend(stopped);
                continue;
            }
            let Some(job) = self.jobs.iter_mut().find(|job| job.id == id) else {
                continue;
            };
            if job.uploads_edit() {
                job.stop_upload(self.failed.get(host));
                self.dialogs.retain(|open| !open.asks_for(id));
                continue;
            }
            if let Some(Then::Diff { id: comparison, .. }) = job.then {
                effects.extend(self.close_diff(comparison));
                self.abort_job(id);
                continue;
            }
            let Some(job) = self.end_job(id) else {
                continue;
            };
            job.cancel.cancel();
            if let Some(then) = job.then {
                effects.extend(self.follow_up(then, false));
            }
        }
        effects.extend(self.start_queued());
        effects
    }

    /// Does what follows a job of F4 or `f c` once it ends, `complete` if it did all it was
    /// asked: opens the editor on a copy that came, or removes a copy that went back, and the
    /// viewer on the file reads it again; or goes on comparing. A partial copy goes; an edited
    /// one that did not go back stays, and the user hears where.
    fn follow_up(&mut self, then: Then, complete: bool) -> Vec<Effect> {
        match (then, complete) {
            (Then::Diff { id, copy }, complete) => self.copied_for_diff(id, copy, complete),
            (Then::Edit(editing), true) => {
                self.open_editor(editing);
                Vec::new()
            }
            (Then::Edit(editing), false) => vec![Effect::Discard(editing.file)],
            (Then::Discard { edit, recovery, .. }, true) => {
                let mut effects = Vec::new();
                if recovery.is_none() {
                    effects = self.reread_edited(&edit.copy, &edit.remote, &edit.dir);
                }
                self.after_recovery(&edit, recovery.is_none());
                effects.insert(0, Effect::Discard(edit.copy));
                effects
            }
            (
                Then::Discard {
                    edit,
                    recovery,
                    failure,
                },
                false,
            ) => {
                if let Some(recovery) = recovery {
                    self.recover_edit(edit, recovery, failure);
                } else {
                    let reason = failure.unwrap_or_else(|| fl!("edit-kept-stopped").into());
                    self.recover_edit(edit, EditRecovery::UploadFailed(reason.sanitized()), None);
                }
                Vec::new()
            }
        }
    }

    /// Reads `dir` again in the panels that show it and go nowhere else, with their cursors
    /// where they were; hidden tabs read it once they show.
    pub(super) fn reload(&mut self, dir: &Location) -> Vec<Effect> {
        let mut effects = Vec::new();
        for id in self.panel_ids() {
            let shown = self.is_shown(id);
            let Some(tab) = self.tab_mut(id) else {
                continue;
            };
            if !tab.panel.stays_on(dir) {
                continue;
            }
            if shown {
                let here = tab.panel.here();
                let request = tab.panel.go(here);
                effects.extend(self.route(id, request));
            } else {
                tab.stale = true;
            }
        }
        effects
    }

    /// How a job reaches the host of `location`, if it is remote; `Err` if the host is not
    /// connected.
    pub(super) fn link_for(&mut self, location: &Location) -> Result<Option<HostLink>, ()> {
        let Location::Remote { host, .. } = location else {
            return Ok(None);
        };
        let Some(Host::Connected { handle, .. }) = self.hosts.get(host) else {
            return Err(());
        };
        let relink = self
            .links
            .entry(host.clone())
            .or_insert_with(|| Relink::new(handle.clone()));
        Ok(Some(relink.link()))
    }

    /// How to reach `location`: `None` here, the handle of its host if that is connected,
    /// and an error if it is not.
    pub(super) fn handle_for(&self, location: &Location) -> Result<Option<HostHandle>, ()> {
        match location {
            Location::Remote { host, .. } => match self.hosts.get(host) {
                Some(Host::Connected { handle, .. }) => Ok(Some(handle.clone())),
                _ => Err(()),
            },
            Location::Local(_) => Ok(None),
        }
    }

    /// Stops every job, for quitting; they clean up before the connections go.
    pub(crate) fn stop_jobs(&self) {
        for job in &self.jobs {
            job.cancel.cancel();
        }
    }
}

impl Job {
    fn abort(&mut self) {
        self.cancel.cancel();
        self.view.abort();
        // A host can reconnect before the worker reports that it stopped.
        self.held = None;
    }

    /// Leave the guarded copy with the worker until it reports whether the write committed.
    fn stop_upload(&mut self, reason: Option<&String>) {
        if let Some(Then::Discard { failure, .. }) = &mut self.then
            && failure.is_none()
        {
            *failure = reason.cloned().map(Into::into);
        }
        // A refresh would reconnect the host before the user chose what to do.
        self.changes.clear();
        self.abort();
    }
}

/// The question before Abort stops `job`, under its title, with Yes and No, No the default:
/// whether it has started tells what is lost.
fn abort_question(job: &Job) -> Dialog {
    let message = if job.queued.is_some() {
        fl!("job-abort-ask-waiting")
    } else if job.kind == JobKind::Compare {
        fl!("diff-abort-ask")
    } else if job.uploads_edit() {
        fl!("job-abort-edit")
    } else {
        fl!("job-abort-ask")
    };
    let buttons = vec![Button::Yes, Button::No];
    Dialog::question(job.view.title(), &message, buttons, 1, Tone::Warning)
}

/// What a job could not do, over the path it could not do it to.
fn step_text(kind: &JobKind, step: Step) -> String {
    match step {
        Step::Create | Step::Write | Step::SetAttributes if *kind == JobKind::Compare => {
            fl!("diff-copy-error")
        }
        Step::Inspect => fl!("step-inspect"),
        Step::List => fl!("step-list"),
        Step::Read => fl!("step-read"),
        Step::Create => fl!("step-create"),
        Step::Write => fl!("step-write"),
        Step::SetAttributes => fl!("step-set-attributes"),
        Step::Rename => fl!("step-rename"),
        Step::Remove => fl!("step-remove"),
    }
}

/// The first of `on`, the hosts of a job, that is not connected among `hosts`.
fn away_of<'a>(hosts: &HashMap<String, Host>, on: &'a [String]) -> Option<&'a String> {
    on.iter()
        .find(|host| !matches!(hosts.get(*host), Some(Host::Connected { .. })))
}

/// The first of `on`, the hosts of a job, whose SFTP server says nothing among `hosts`, as
/// shown, and since when.
fn quiet_of(hosts: &HashMap<String, Host>, on: &[String]) -> Option<(String, Instant)> {
    on.iter().find_map(|host| match hosts.get(host) {
        Some(Host::Connected {
            quiet: Some(since), ..
        }) => Some((cells::sanitize(host.as_bytes()), *since)),
        _ => None,
    })
}
