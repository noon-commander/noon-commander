//! `f d`: what differs between the files, or the directories, under the cursors of both
//! panels, as delta or diff tells it, in the viewer; delta one below the other or side by side,
//! which Ctrl+w v and F8 switch. `diff` runs on the host where both are on one that has it;
//! else what is on a host is copied here first.

use std::path::{Path, PathBuf};

use noc_ops::CopyOptions;
use noc_tools::diff::Compared;
use noc_vfs::{DirEntry, FileKind, Location};
use noc_viewer::{Command as ViewerCommand, Viewer};
use tokio_util::sync::CancellationToken;

use crate::i18n::fl;
use crate::tui::cells;
use crate::tui::describe::Reason;
use crate::tui::dialog::{Dialog, Problem};
use crate::tui::panel::{child, location_text};
use crate::tui::spinner::Wait;
use crate::tui::tasks::HostHandle;
use crate::tui::theme::ColorDepth;
use crate::tui::transfer;
use crate::tui::window::Callout;

use super::editing::copy_path;
use super::{
    Again, App, CopyRequest, DiffLook, DiffRequest, DiffSide, Diffing, Effect, Host, Job, JobKind,
    Message, Neighbours, Open, Purpose, Source, Then, Viewing, Way, file_name,
};

impl DiffSide {
    /// The entry `entry` in `dir`.
    fn new(dir: &Location, entry: &DirEntry) -> Self {
        let shown = child(dir, &entry.name);
        let link =
            matches!(shown, Location::Remote { .. }) && entry.metadata.kind == FileKind::Symlink;
        Self { shown, link }
    }
}

impl Diffing {
    /// The comparison `id` of `sides`, where nothing is known yet but what is local; `diff` runs
    /// on the host of both where it `runs` programs.
    fn new(id: u64, sides: [DiffSide; 2], runs: impl Fn(&str) -> bool) -> Self {
        let real = sides.clone().map(|side| (!side.link).then_some(side.shown));
        let paths = sides.clone().map(|side| match side.shown {
            Location::Local(path) => Some(path),
            Location::Remote { .. } => None,
        });
        let on_host = matches!(
            sides.each_ref().map(|side| &side.shown),
            [Location::Remote { host, .. }, Location::Remote { host: other, .. }]
                if host == other && runs(host)
        );
        Self {
            id,
            cancel: CancellationToken::new(),
            sides,
            on_host,
            real,
            paths,
        }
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
}

impl Viewing {
    fn waits_for_diff(&self, id: u64) -> bool {
        matches!(&self.source, Source::Diff { id: shown, output: None, .. } if *shown == id)
    }

    /// Whether Ctrl+w v and F8 have delta show the differences the other way.
    pub(super) fn splits(&self) -> bool {
        matches!(
            &self.source,
            Source::Diff { output: Some(output), unified: Some(_), .. } if !output.is_empty()
        )
    }

    /// Whether delta shows what `f d` compared side by side.
    pub(super) fn side_by_side(&self) -> bool {
        matches!(
            &self.source,
            Source::Diff {
                split: true,
                unified: Some(_),
                ..
            }
        )
    }
}

impl App {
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
            left = location_text(&sides[0].shown),
            right = location_text(&sides[1].shown)
        );
        // A host where `id` ran runs programs; one for SFTP alone would answer for `diff`.
        let runs = |host: &str| {
            matches!(
                self.hosts.get(host),
                Some(Host::Connected {
                    identity: Some(_),
                    ..
                })
            )
        };
        let diffing = Diffing::new(id, sides, runs);
        let viewer = Viewer::new(name.clone(), self.viewer_sizes(None));
        let source = Source::Diff {
            id,
            name,
            output: None,
            unified: None,
            callout: None,
            delta_warning: None,
            split: self.config.diff.split,
            cancel: diffing.cancel.clone(),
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

    /// The next step of what `f d` gets ready: `diff` on the host of both, which goes on once
    /// that has none; or where a symlink on a host leads, then a copy of what is on a host, then
    /// the program, in the viewer.
    pub(super) fn diff_on(&mut self, id: u64) -> Vec<Effect> {
        let Some(diffing) = self.diffing.as_ref().filter(|diffing| diffing.id == id) else {
            return Vec::new();
        };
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

    /// Runs the program for the viewer that has waited since `f d`.
    fn run_diff(
        &self,
        diffing: &Diffing,
        [left, right]: [Location; 2],
        host: Option<HostHandle>,
    ) -> Vec<Effect> {
        vec![Effect::Diff(DiffRequest {
            id: diffing.id,
            left,
            right,
            host,
            look: self.diff_look(self.config.diff.split),
            copies: diffing.copies(),
            cancel: diffing.cancel.clone(),
        })]
    }

    /// How delta shows what `f d` compared: side by side where `split`, for the background of
    /// the theme, in the colors the terminal has, code in those of `diff.syntax_theme`, or else
    /// of the theme.
    fn diff_look(&self, split: bool) -> DiffLook {
        let syntax_theme = match self.config.diff.syntax_theme.as_str() {
            "" => self.theme.syntax,
            named => named,
        };
        DiffLook {
            split,
            background: self.theme.background,
            true_color: self.color_depth == ColorDepth::TrueColor,
            syntax_theme: syntax_theme.to_owned(),
        }
    }

    /// Ctrl+w v or F8 in the viewer of `f d`: delta shows what `diff` printed again, side by
    /// side, or one below the other, from the start, as long lines were. The line of the mode
    /// says that only delta shows them side by side; while the viewer waits, or where nothing
    /// differs, nothing happens.
    pub(super) fn switch_split(&mut self) -> Vec<Effect> {
        let sizes = self.viewer_sizes(None);
        let look = self.diff_look(false);
        let Some(viewing) = &mut self.viewing else {
            return Vec::new();
        };
        let Source::Diff {
            id,
            name,
            output,
            unified,
            delta_warning,
            split,
            cancel,
            ..
        } = &mut viewing.source
        else {
            return Vec::new();
        };
        if output.as_ref().is_none_or(Vec::is_empty) {
            return Vec::new();
        }
        let Some(printed) = unified.take() else {
            self.message = Some(Message::Warning(fl!("diff-split-delta")));
            return Vec::new();
        };
        *delta_warning = None;
        self.last_job += 1;
        (*id, *output, *split, *cancel) = (self.last_job, None, !*split, CancellationToken::new());
        let wraps = viewing.viewer.wraps();
        viewing.viewer = Viewer::new(name.clone(), sizes);
        if viewing.viewer.wraps() != wraps {
            viewing.viewer.handle(ViewerCommand::ToggleWrap);
        }
        viewing.wait = Wait::default();
        vec![Effect::ShowDiff {
            id: *id,
            unified: printed,
            look: DiffLook {
                split: *split,
                ..look
            },
            cancel: cancel.clone(),
        }]
    }

    /// Copies `location`, on a host, here for the comparison `id`, under its own `name`, or
    /// the name of its host, in a job that stays in front, as F4 copies a file.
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
        let mut job = Job::new(job_id, kind, Vec::new(), cancel.clone()).then(then);
        job.hosts.push(host);
        let pause = job.pause.subscribe();
        self.jobs.push(job);
        let make_dir = copy.parent().map(Path::to_path_buf);
        vec![Effect::Copy(CopyRequest {
            id: job_id,
            sources: vec![location],
            target: Location::Local(copy),
            hosts: (Some(handle), None),
            options: CopyOptions {
                preserve: true,
                atomic: false,
                remove_sources: false,
                overwrite: true,
            },
            make_dir,
            cancel,
            pause,
        })]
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
        let problem =
            Problem::new(fl!("diff-error"), reason.sanitized()).at(location_text(&location));
        self.show_problem_way(&problem, Way::Again(Again::Diff { id, location }));
        Vec::new()
    }

    /// Takes what the program of `f d` printed for the comparison `id`, or why it could not
    /// compare. The viewer waits under the log too, and stays until an error is dismissed;
    /// where nothing differs, it says so.
    pub(crate) fn diffed(&mut self, id: u64, result: Result<Compared, Reason>) -> Vec<Effect> {
        if let Some(diffing) = self.diffing.as_ref().filter(|diffing| diffing.id == id) {
            if !diffing.on_host {
                return Vec::new();
            }
            self.diffing = None;
        }
        let Some((viewing, visible)) = self.find_viewer(|viewing| viewing.waits_for_diff(id))
        else {
            return Vec::new();
        };
        match result {
            Ok(mut compared) => {
                // delta's own config may leave out all that differs, as `Only in` lines.
                if compared.output.is_empty()
                    && let Some(raw) = &compared.unified
                {
                    compared.output.clone_from(raw);
                }
                if let Source::Diff {
                    output,
                    unified,
                    callout,
                    delta_warning,
                    ..
                } = &mut viewing.source
                {
                    let warning = |line: String| {
                        let reason = cells::sanitize(line.as_bytes());
                        (Callout::Warning, fl!("diff-trouble", reason = reason))
                    };
                    *delta_warning = compared.delta_trouble.map(warning);
                    if let Some(line) = compared.trouble {
                        *callout = Some(warning(line));
                    } else if compared.output.is_empty() {
                        *callout = Some((Callout::Info, fl!("diff-same")));
                    }
                    *output = Some(compared.output);
                    *unified = compared.unified;
                }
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

    pub(super) fn close_diff(&mut self, id: u64) -> Vec<Effect> {
        self.close_matching_viewer(|viewing| viewing.waits_for_diff(id))
    }
}
