//! `f d`: what differs between the files, or the directories, under the cursors of both
//! panels, in the viewer. Ctrl+w v and F8 switch between one column and two, g S and F6 between
//! the formatted and raw views. Directory results arrive while the walk continues.

use std::os::unix::ffi::OsStrExt as _;
use std::path::{Path, PathBuf};
use std::time::Instant;

use noc_diff::{CopyNames, DiffShown, DiffView, Toggle};
use noc_tools::diff::from_shared;
use noc_vfs::{DirEntry, FileKind, Location};
use noc_viewer::Viewer;
use tokio_util::sync::CancellationToken;

use crate::i18n::fl;
use crate::tui::cells;
use crate::tui::describe::Reason;
use crate::tui::dialog::{Button, Dialog, Problem, Text};
use crate::tui::label;
use crate::tui::panel::{child, place_text, short_size};
use crate::tui::spinner::Wait;
use crate::tui::tasks::{HostHandle, JobEvent, TreeEvent, TreeProgress, TreeStage};
use crate::tui::transfer;
use crate::tui::window::{Callout, Tone};

use super::editing::copy_path;
use super::{
    Again, App, DiffRequest, DiffSide, Diffing, Effect, Job, JobKind, Neighbours, Open, Purpose,
    Source, Then, TreeRequest, Viewing, Way, file_name,
};

fn tree_status(job: &mut Job, update: &TreeProgress, home: &Path) {
    let activity = match update.stage {
        TreeStage::Scanning => fl!("diff-scanning"),
        TreeStage::Comparing => fl!("diff-comparing"),
        TreeStage::Formatting => fl!("diff-formatting"),
        TreeStage::Downloading { done, total } => {
            let bytes = total.map_or_else(
                || short_size(done),
                |size| fl!("pair", first = short_size(done), second = short_size(size)),
            );
            fl!("diff-downloading", bytes = bytes)
        }
    };
    let path = match update.stage {
        TreeStage::Formatting => String::new(),
        _ => place_text(&update.path, home),
    };
    let counts = fl!(
        "diff-counts",
        dirs = update.dirs,
        files = update.files,
        differences = update.differences
    );
    job.view.comparing(activity, path, counts);
}

impl DiffSide {
    /// The entry `entry` in `dir`.
    fn new(dir: &Location, entry: &DirEntry) -> Self {
        let shown = child(dir, &entry.name);
        let directory = entry.is_dir_like();
        // A directory walk opens its selected root on the original machine.
        let link = !directory
            && matches!(shown, Location::Remote { .. })
            && entry.metadata.kind == FileKind::Symlink;
        Self {
            shown,
            link,
            directory,
        }
    }
}

impl Diffing {
    /// The comparison `id` of `sides` for `view`, where nothing is known yet but what is local;
    /// `diff` runs first on the host of both, if they are on one.
    fn new(id: u64, sides: [DiffSide; 2], view: &DiffView) -> Self {
        let real = sides.clone().map(|side| (!side.link).then_some(side.shown));
        let paths = sides.clone().map(|side| match side.shown {
            Location::Local(path) => Some(path),
            Location::Remote { .. } => None,
        });
        let on_host = matches!(
            sides.each_ref().map(|side| &side.shown),
            [Location::Remote { host, .. }, Location::Remote { host: other, .. }] if host == other
        );
        Self {
            id,
            cancel: view.token().clone(),
            sides,
            on_host,
            real,
            paths,
            permission: None,
            copy_allowed: false,
        }
    }

    /// What is on a host and not copied here yet.
    fn uncopied(&self) -> (Vec<Location>, Vec<String>) {
        let paths: Vec<_> = self
            .sides
            .iter()
            .zip(&self.paths)
            .filter(|(_, path)| path.is_none())
            .map(|(side, _)| side.shown.clone())
            .collect();
        let mut hosts: Vec<_> = paths
            .iter()
            .filter_map(|location| match location {
                Location::Remote { host, .. } => Some(host.clone()),
                Location::Local(_) => None,
            })
            .collect();
        hosts.dedup();
        (paths, hosts)
    }

    /// The directories of the copies made of the sides on a host.
    fn copies(&self) -> Vec<PathBuf> {
        self.sides
            .iter()
            .zip(&self.paths)
            .filter(|(side, _)| matches!(side.shown, Location::Remote { .. }))
            .filter_map(|(_, path)| path.as_deref()?.parent().map(Path::to_path_buf))
            .collect()
    }

    /// Copies keep their names, even symlinks. Only what comes before the name changes.
    fn copy_names(&self) -> Option<CopyNames> {
        let [Some(left), Some(right)] = &self.paths else {
            return None;
        };
        let directory = |mut path: PathBuf| {
            path.pop();
            path.push("");
            path
        };
        let sides = self.sides.each_ref().map(|side| &side.shown);
        let shown = match sides {
            [Location::Local(_), Location::Local(_)] => return None,
            [
                Location::Remote { host, path: a },
                Location::Remote {
                    host: other,
                    path: b,
                },
            ] if host == other => {
                let (_, paths) = from_shared((a.as_path().as_os_str(), b.as_path().as_os_str()));
                // shortcut: keep local diff's quoting, revisit if these labels serve as patches.
                paths.map(|path| cells::sanitize(directory(path).as_os_str().as_bytes()))
            }
            _ => sides.map(|side| match side {
                Location::Local(_) => String::new(),
                Location::Remote { host, .. } => format!("{}:", cells::sanitize(host.as_bytes())),
            }),
        };
        let (_, paths) = from_shared((left.as_os_str(), right.as_os_str()));
        Some(CopyNames {
            printed: paths.map(directory),
            shown,
        })
    }
}

impl Viewing {
    fn waits_for_diff(&self, id: u64) -> bool {
        matches!(
            &self.source,
            Source::Diff { id: job, view, walking, .. }
                if *job == id && (*walking || view.shown().is_none())
        )
    }
}

impl App {
    /// F6 and F8 apply only once there are differences to show.
    pub(super) fn switchable_diff(&self) -> Option<&DiffView> {
        match &self.viewing.as_ref()?.source {
            Source::Diff { view, .. } if view.can_switch() => Some(view),
            _ => None,
        }
    }

    /// What `f d` compares: the entry under the cursor of the active panel, then the one of the
    /// other panel, `..` standing for the directory shown; or what a dialog says where they are
    /// not two files, or two directories.
    pub(super) fn compared(&self) -> Result<[DiffSide; 2], String> {
        let [Some((dir, entry)), Some((other_dir, other_entry))] =
            [self.active, self.active.other()].map(|side| self.panel(side).under_cursor())
        else {
            return Err(fl!("diff-nothing"));
        };
        // What a symlink leads to; nothing for a dangling one.
        let kind = |entry: &DirEntry| match entry.metadata.kind {
            FileKind::Symlink => entry.target_kind,
            kind => Some(kind),
        };
        let file = |kind| matches!(kind, Some(FileKind::File | FileKind::Unknown));
        let (one, two) = (kind(entry), kind(other_entry));
        let dirs = one == Some(FileKind::Dir) && two == Some(FileKind::Dir);
        if !(dirs || file(one) && file(two)) {
            return Err(fl!("diff-kinds"));
        }
        Ok([
            DiffSide::new(&dir, entry),
            DiffSide::new(&other_dir, other_entry),
        ])
    }

    /// Compares what is under the cursors of both panels with `f d`, or says why not.
    pub(super) fn diff(&mut self) -> Vec<Effect> {
        match self.compared() {
            Ok(sides) => self.start_diff(sides),
            Err(message) => {
                self.dialogs.push_back(Open {
                    dialog: Dialog::warning(&fl!("diff-dialog"), &message),
                    purpose: Purpose::Info,
                });
                Vec::new()
            }
        }
    }

    /// Opens the viewer before any work on either side, even where both need copying.
    fn start_diff(&mut self, sides: [DiffSide; 2]) -> Vec<Effect> {
        let mut effects = Vec::new();
        if let Some(diffing) = &self.diffing {
            effects.extend(self.close_diff(diffing.id));
        }
        self.last_job += 1;
        let id = self.last_job;
        let name = fl!(
            "diff-title",
            left = place_text(&sides[0].shown, &self.home),
            right = place_text(&sides[1].shown, &self.home)
        );
        let view = DiffView::new(self.config.diff.split);
        let diffing = Diffing::new(id, sides.clone(), &view);
        let viewer = Viewer::new(name, self.viewer_sizes(None));
        let source = Source::Diff {
            id,
            sides: Box::new(sides),
            view,
            callout: None,
            walking: false,
            copy_allowed: false,
        };
        self.open_viewer(viewer, source, Neighbours::Alone);
        self.diffing = Some(diffing);
        effects.extend(self.diff_on(id));
        effects
    }

    /// The job still copying removes its own copy once it ends.
    pub(super) fn give_up_diff(&mut self, id: u64) -> Vec<Effect> {
        let Some(diffing) = self.diffing.take_if(|diffing| diffing.id == id) else {
            return Vec::new();
        };
        if diffing.sides[0].directory {
            diffing.cancel.cancel();
            return self.job_event(id, JobEvent::Finished { complete: false });
        }
        let copying = self
            .jobs
            .iter()
            .find(|job| matches!(job.then, Some(Then::Diff { id, .. }) if id == diffing.id));
        if let Some(job) = copying.map(|job| job.id) {
            self.abort_job(job);
        }
        let copies = diffing.copies();
        if copies.is_empty() {
            return Vec::new();
        }
        vec![Effect::RemoveCopies(copies)]
    }

    /// Directories get one worker for the whole walk. Single files use the ordinary copy window.
    pub(super) fn diff_on(&mut self, id: u64) -> Vec<Effect> {
        let Some(diffing) = self.diffing.as_ref().filter(|diffing| diffing.id == id) else {
            return Vec::new();
        };
        if diffing.sides[0].directory {
            let roots = diffing.sides.clone().map(|side| side.shown);
            return self.start_tree(id, roots, diffing.cancel.clone());
        }
        if diffing.on_host {
            let paths = diffing.sides.clone().map(|side| side.shown);
            let Ok(host) = self.handle_for(&paths[0]) else {
                return self.diff_failed(
                    id,
                    paths[0].clone(),
                    fl!("error-connection-closed").into(),
                );
            };
            return self.run_diff(diffing, paths, host);
        }
        if !diffing.copy_allowed {
            let (uncopied, hosts) = diffing.uncopied();
            if hosts.iter().any(|host| !self.diff_copies.contains(host)) {
                self.ask_diff_copy(id, &uncopied, hosts);
                return Vec::new();
            }
        }
        if let Some(index) = diffing.real.iter().position(Option::is_none) {
            let location = diffing.sides[index].shown.clone();
            let Ok(host) = self.handle_for(&location) else {
                return self.diff_failed(id, location, fl!("error-connection-closed").into());
            };
            return vec![Effect::ResolveLink {
                id,
                location,
                host,
                cancel: diffing.cancel.clone(),
            }];
        }
        if let Some(index) = diffing.paths.iter().position(Option::is_none) {
            let Some(location) = diffing.real[index].clone() else {
                return Vec::new();
            };
            let name = file_name(&diffing.sides[index].shown);
            return self.copy_for_diff(id, location, name);
        }
        let [Some(left), Some(right)] = &diffing.paths else {
            return Vec::new();
        };
        let paths = [left.clone(), right.clone()].map(Location::Local);
        let effects = self.run_diff(diffing, paths, None);
        // The task owns the copies now, including their removal on cancellation.
        self.diffing = None;
        effects
    }

    fn start_tree(
        &mut self,
        id: u64,
        roots: [Location; 2],
        cancel: CancellationToken,
    ) -> Vec<Effect> {
        let mut hosts = [None, None];
        let mut job = Job::new(id, JobKind::Compare, Vec::new(), cancel.clone(), &self.home);
        for (link, root) in hosts.iter_mut().zip(&roots) {
            let Ok(handle) = self.link_for(root) else {
                return self.diff_failed(id, root.clone(), fl!("error-connection-closed").into());
            };
            *link = handle;
            if let Location::Remote { host, .. } = root
                && !job.hosts.contains(host)
            {
                job.hosts.push(host.clone());
            }
        }
        tree_status(&mut job, &TreeProgress::new(&roots), &self.home);
        let Some((viewing, _)) = self.find_viewer(|v| v.waits_for_diff(id)) else {
            return Vec::new();
        };
        let Source::Diff { view, walking, .. } = &mut viewing.source else {
            return Vec::new();
        };
        *walking = true;
        let split = view.split();
        let pause = job.pause.subscribe();
        self.jobs.push(job);
        let dir = self
            .runtime_dir
            .join(format!("diff-{}-{id}", std::process::id()));
        vec![Effect::CompareDirs(Box::new(TreeRequest {
            id,
            roots,
            hosts,
            dir,
            layout: self.theme.diff_layout(split),
            cancel,
            pause,
        }))]
    }

    /// A change of layout keeps the walk's id. Results from a closed viewer cannot reach
    /// its successor, even if the previous worker is still removing a partial download.
    pub(crate) fn tree_event(&mut self, id: u64, event: TreeEvent) -> Vec<Effect> {
        let Some(tree) = self
            .diffing
            .as_mut()
            .filter(|d| d.id == id && d.sides[0].directory)
        else {
            return Vec::new();
        };
        if tree.cancel.is_cancelled() {
            return self.close_diff(id);
        }
        match event {
            TreeEvent::Permission(reply) => {
                let (roots, hosts) = tree.uncopied();
                if tree.copy_allowed || hosts.iter().all(|h| self.diff_copies.contains(h)) {
                    let _ = reply.send(());
                } else {
                    tree.permission = Some(reply);
                    if let Some(job) = self.jobs.iter_mut().find(|job| job.id == id) {
                        job.view.ask(Instant::now());
                    }
                    self.ask_diff_copy(id, &roots, hosts);
                }
            }
            TreeEvent::Progress(update) => {
                if let Some(job) = self.jobs.iter_mut().find(|job| job.id == id)
                    && !job.background
                {
                    tree_status(job, &update, &self.home);
                }
            }
            TreeEvent::Chunk(chunk) => {
                if let Some((viewing, visible)) = self.find_viewer(|v| v.waits_for_diff(id))
                    && let Source::Diff { view, callout, .. } = &mut viewing.source
                {
                    *callout = None;
                    view.append(&mut viewing.viewer, *chunk);
                    if visible {
                        return self.read_more();
                    }
                }
            }
            TreeEvent::Aborted => return self.close_diff(id),
            TreeEvent::Finished(result) => return self.finish_tree(id, result),
        }
        Vec::new()
    }

    fn finish_tree(&mut self, id: u64, result: Result<(), Reason>) -> Vec<Effect> {
        self.diffing = None;
        let mut effects = self.job_event(
            id,
            JobEvent::Finished {
                complete: result.is_ok(),
            },
        );
        let Some((viewing, visible)) = self.find_viewer(|v| v.waits_for_diff(id)) else {
            return effects;
        };
        let Source::Diff {
            view,
            callout,
            walking,
            ..
        } = &mut viewing.source
        else {
            return effects;
        };
        *walking = false;
        match result {
            Err(reason) if view.shown().is_none() => {
                effects.extend(self.diffed(id, Err(reason)));
                return effects;
            }
            Err(reason) => {
                *callout = Some((
                    Callout::Warning,
                    fl!("diff-trouble", reason = reason.sanitized().one_line()),
                ));
            }
            Ok(()) if view.shown().is_none() => *callout = Some((Callout::Info, fl!("diff-same"))),
            Ok(()) => *callout = None,
        }
        view.finish_stream(&mut viewing.viewer);
        if visible {
            effects.extend(self.read_more());
        }
        effects
    }

    /// Runs `diff` for the viewer that has waited since `f d`.
    fn run_diff(
        &self,
        diffing: &Diffing,
        [left, right]: [Location; 2],
        host: Option<HostHandle>,
    ) -> Vec<Effect> {
        let Some(Viewing {
            source: Source::Diff { view, .. },
            ..
        }) = std::iter::successors(self.viewing.as_ref(), |v| v.under.as_deref())
            .find(|v| v.waits_for_diff(diffing.id))
        else {
            return Vec::new();
        };
        vec![Effect::Diff(Box::new(DiffRequest {
            id: diffing.id,
            left,
            right,
            host,
            layout: self.theme.diff_layout(view.split()),
            copies: diffing.copies(),
            names: diffing.copy_names(),
            cancel: diffing.cancel.clone(),
        }))]
    }

    /// A switch to raw or back can read the kept text at once. Only a change of columns
    /// needs another layout.
    pub(super) fn switch_diff(&mut self, toggle: Toggle) -> Vec<Effect> {
        let sizes = self.viewer_sizes(None);
        let Some(Viewing {
            source: Source::Diff { id, view, .. },
            viewer,
            wait,
            ..
        }) = &mut self.viewing
        else {
            return Vec::new();
        };
        let Some(unified) = view.switch(toggle, viewer, sizes) else {
            return self.read_more();
        };
        self.last_job += 1;
        *id = self.last_job;
        *wait = Wait::default();
        vec![Effect::ShowDiff {
            id: *id,
            unified,
            layout: self.theme.diff_layout(view.split()),
            cancel: view.token().clone(),
        }]
    }

    /// `R` compares the same two again. Only reuse permission that was actually given:
    /// on the previous walk there may have been no files to download.
    /// While the viewer waits, nothing happens; where the comparison fails, the viewer shows
    /// what it showed before.
    pub(super) fn compare_again(&mut self) -> Vec<Effect> {
        let Some(viewing) = &mut self.viewing else {
            return Vec::new();
        };
        let Source::Diff {
            id,
            sides,
            view,
            copy_allowed,
            walking: false,
            ..
        } = &mut viewing.source
        else {
            return Vec::new();
        };
        if !view.reload(&mut viewing.viewer) {
            return Vec::new();
        }
        self.last_job += 1;
        *id = self.last_job;
        let mut diffing = Diffing::new(*id, (**sides).clone(), view);
        diffing.copy_allowed = *copy_allowed;
        viewing.wait = Wait::default();
        let id = diffing.id;
        // No other comparison gets ready: `f d` does not run while a viewer is on top.
        self.diffing = Some(diffing);
        self.diff_on(id)
    }

    /// Copy the file selected directly under its own name.
    fn copy_for_diff(&mut self, id: u64, location: Location, name: Option<Vec<u8>>) -> Vec<Effect> {
        let Location::Remote { host, .. } = &location else {
            return Vec::new();
        };
        let host = host.clone();
        let Ok(Some(handle)) = self.link_for(&location) else {
            return self.diff_failed(id, location, fl!("error-connection-closed").into());
        };
        self.last_job += 1;
        let job_id = self.last_job;
        let name = name.unwrap_or_else(|| host.as_bytes().to_vec());
        let copy = copy_path(&self.runtime_dir, ("diff", job_id), &host, &name);
        let cancel = CancellationToken::new();
        let kind = JobKind::Transfer {
            kind: transfer::Kind::Copy,
            from: location.parent().unwrap_or_else(|| location.clone()),
            to: Location::Local(copy.clone()),
        };
        let then = Then::Diff {
            id,
            copy: copy.clone(),
        };
        let mut job = Job::new(job_id, kind, Vec::new(), cancel.clone(), &self.home).then(then);
        job.hosts.push(host);
        let pause = job.pause.subscribe();
        self.jobs.push(job);
        vec![Effect::CopyForDiff {
            id: job_id,
            source: location,
            host: handle,
            copy,
            cancel,
            pause,
        }]
    }

    /// The job failed before acquiring its own directory. Do not remove someone else's.
    pub(crate) fn copy_dir_failed(&mut self, job_id: u64, reason: Reason) -> Vec<Effect> {
        let Some(job) = self.jobs.iter_mut().find(|job| job.id == job_id) else {
            return Vec::new();
        };
        let cancelled = job.cancel.is_cancelled();
        let then = job.then.take();
        let mut effects = self.job_event(job_id, JobEvent::Finished { complete: false });
        match then {
            Some(Then::Diff { id, .. }) if cancelled => effects.extend(self.close_diff(id)),
            Some(Then::Diff { id, .. }) => {
                if let Some(d) = self.diffing.as_ref().filter(|d| d.id == id)
                    && let Some(location) = d.uncopied().0.into_iter().next()
                {
                    effects.extend(self.diff_failed(id, location, reason));
                }
            }
            Some(Then::Edit) => {
                self.editing = None;
                self.show_problem(&Problem::new(fl!("edit-error"), reason.sanitized()));
            }
            _ => {}
        }
        effects
    }

    /// Takes the end of the job that copied a side of the comparison `id` to `copy`:
    /// `complete`, it goes on; else, or where it is no longer wanted, the copies go.
    pub(super) fn copied_for_diff(
        &mut self,
        id: u64,
        copy: PathBuf,
        complete: bool,
    ) -> Vec<Effect> {
        let side = self
            .diffing
            .as_mut()
            .filter(|diffing| diffing.id == id && complete)
            .and_then(|diffing| diffing.paths.iter_mut().find(|path| path.is_none()));
        if let Some(path) = side {
            *path = Some(copy);
            return self.diff_on(id);
        }
        let mut effects = self.close_diff(id);
        if let Some(dir) = copy.parent() {
            effects.push(Effect::RemoveCopies(vec![dir.to_path_buf()]));
        }
        effects
    }

    /// Takes where the symlink of the comparison `id` leads, and goes on; or says why that is
    /// not known.
    pub(crate) fn link_resolved(
        &mut self,
        id: u64,
        result: Result<Location, Reason>,
    ) -> Vec<Effect> {
        let Some(diffing) = self.diffing.as_mut().filter(|diffing| diffing.id == id) else {
            return Vec::new();
        };
        let Some(index) = diffing.real.iter().position(Option::is_none) else {
            return Vec::new();
        };
        match result {
            Ok(location) => {
                diffing.real[index] = Some(location);
                self.diff_on(id)
            }
            Err(reason) => {
                let location = diffing.sides[index].shown.clone();
                self.diff_failed(id, location, reason)
            }
        }
    }

    /// Says that what `f d` was getting ready failed at `location`, for `reason`; Retry, or
    /// Connect, resumes that step in the same viewer.
    fn diff_failed(&mut self, id: u64, location: Location, reason: Reason) -> Vec<Effect> {
        let problem = Problem::new(fl!("diff-error"), reason.sanitized())
            .at(place_text(&location, &self.home));
        self.show_problem_way(&problem, Way::Again(Again::Diff { id, location }));
        Vec::new()
    }

    /// Asks over the viewer of the comparison `id` before `uncopied`, on `hosts`, is copied
    /// here; Copy the default.
    fn ask_diff_copy(&mut self, id: u64, uncopied: &[Location], hosts: Vec<String>) {
        let question = if self.diffing.as_ref().is_some_and(|d| d.sides[0].directory) {
            fl!("diff-ask-pairs")
        } else {
            fl!("diff-ask-copy", count = uncopied.len())
        };
        let mut dialog = Dialog::question(
            &fl!("diff-dialog"),
            &question,
            vec![Button::Copy, Button::Cancel],
            0,
            Tone::Plain,
        );
        for location in uncopied {
            dialog = dialog.with_text(Text::Line(place_text(location, &self.home)));
        }
        let name = |host: Option<&String>| {
            label::escape(&cells::sanitize(
                host.map_or(&b""[..], |host| host.as_bytes()),
            ))
        };
        let remember = fl!(
            "diff-ask-remember",
            count = hosts.len(),
            host = name(hosts.first()),
            other = name(hosts.get(1))
        );
        let open = Open {
            dialog: dialog.with_separator().with_check(&remember, false),
            purpose: Purpose::DiffCopy { id, hosts },
        };
        // A key meant for an already visible question must never authorize a download.
        self.queue_over_log(open);
    }

    /// Takes the answer to the question before the comparison `id` copies from `hosts`: `copy`,
    /// and from then on without asking where `remember`; else the viewer closes.
    pub(super) fn diff_copy_answered(
        &mut self,
        id: u64,
        hosts: Vec<String>,
        copy: bool,
        remember: bool,
    ) -> Vec<Effect> {
        if !copy {
            return self.close_diff(id);
        }
        let Some(diffing) = self.diffing.as_mut().filter(|d| d.id == id) else {
            return Vec::new();
        };
        if remember {
            self.diff_copies.extend(hosts);
        }
        diffing.copy_allowed = true;
        let permission = diffing.permission.take();
        if let Some((viewing, _)) = self.find_viewer(|v| v.waits_for_diff(id))
            && let Source::Diff { copy_allowed, .. } = &mut viewing.source
        {
            *copy_allowed = true;
        }
        if let Some(reply) = permission {
            self.answered(id);
            let _ = reply.send(());
            Vec::new()
        } else {
            self.diff_on(id)
        }
    }

    /// Takes what `diff` printed for the comparison `id`, laid out, or why it could not compare.
    /// The viewer waits under the log too, and stays until an error is dismissed; where nothing
    /// differs, it says so.
    pub(crate) fn diffed(&mut self, id: u64, result: Result<DiffShown, Reason>) -> Vec<Effect> {
        if let Some(diffing) = self.diffing.as_ref().filter(|diffing| diffing.id == id) {
            if !diffing.on_host {
                return Vec::new();
            }
            self.diffing = None;
        }
        let Some((viewing, visible)) = self.find_viewer(|v| v.waits_for_diff(id)) else {
            return Vec::new();
        };
        let Source::Diff { view, callout, .. } = &mut viewing.source else {
            return Vec::new();
        };
        match result {
            Ok(mut shown) => {
                if let Some(line) = shown.trouble.take() {
                    let reason = cells::sanitize(line.as_bytes());
                    *callout = Some((Callout::Warning, fl!("diff-trouble", reason = reason)));
                } else if shown.output.is_empty() {
                    *callout = Some((Callout::Info, fl!("diff-same")));
                } else if view.reloading() {
                    *callout = None;
                }
                view.take(&mut viewing.viewer, shown);
                if visible {
                    self.read_more()
                } else {
                    Vec::new()
                }
            }
            Err(reason) => {
                let problem =
                    Problem::new(fl!("diff-error"), reason.sanitized()).at(viewing.name());
                self.dialogs.push_front(Open {
                    dialog: Dialog::problem(&problem),
                    purpose: Purpose::DiffFailed(id),
                });
                Vec::new()
            }
        }
    }

    /// A host without `diff` needs the same copies as two hosts.
    pub(crate) fn no_diff_on_host(&mut self, id: u64) -> Vec<Effect> {
        let Some(diffing) = self.diffing.as_mut().filter(|d| d.id == id && d.on_host) else {
            return Vec::new();
        };
        diffing.on_host = false;
        self.diff_on(id)
    }

    /// Gives up the comparison `id`: the viewer that `R` compared in again shows what it showed
    /// before, as `R` in the viewer of a file does (ADR 0176), for the width of the screen now;
    /// else it closes.
    pub(super) fn close_diff(&mut self, id: u64) -> Vec<Effect> {
        let Some((viewing, _)) = self.find_viewer(|viewing| viewing.waits_for_diff(id)) else {
            return Vec::new();
        };
        let Source::Diff { view, walking, .. } = &mut viewing.source else {
            return Vec::new();
        };
        if !view.cancel_reload(&mut viewing.viewer) {
            return self.close_matching_viewer(|viewing| viewing.waits_for_diff(id));
        }
        *walking = false;
        self.pending
            .retain(|again| !matches!(again, Again::Diff { id: waiting, .. } if *waiting == id));
        self.give_up_diff(id)
    }
}
