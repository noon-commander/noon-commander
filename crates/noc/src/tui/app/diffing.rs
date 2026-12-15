//! `f d`: what differs between the files, or the directories, under the cursors of both
//! panels, as diff tells it, in the viewer; one below the other or side by side, which Ctrl+w v
//! and F8 switch, as wide as the screen. `diff` runs on the host where both are on one that has
//! it; else what is on a host is copied here first, once asked.

use std::os::unix::ffi::OsStrExt as _;
use std::path::{Path, PathBuf};

use noc_diff::{CopyNames, DiffShown, DiffView};
use noc_ops::CopyOptions;
use noc_tools::diff::from_shared;
use noc_vfs::{DirEntry, FileKind, Location};
use noc_viewer::Viewer;
use tokio_util::sync::CancellationToken;

use crate::i18n::fl;
use crate::tui::cells;
use crate::tui::describe::Reason;
use crate::tui::dialog::{Button, Dialog, Problem, Text};
use crate::tui::label;
use crate::tui::panel::{child, place_text};
use crate::tui::spinner::Wait;
use crate::tui::tasks::HostHandle;
use crate::tui::transfer;
use crate::tui::window::{Callout, Tone};

use super::editing::copy_path;
use super::{
    Again, App, CopyRequest, DiffRequest, DiffSide, Diffing, Effect, Job, JobKind, Neighbours,
    Open, Purpose, Source, Then, Viewing, Way, file_name,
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
            copy_allowed: false,
        }
    }

    /// What is on a host and not copied here yet.
    fn uncopied(&self) -> Vec<Location> {
        self.sides
            .iter()
            .zip(&self.paths)
            .filter(|(_, path)| path.is_none())
            .map(|(side, _)| side.shown.clone())
            .collect()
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
            Source::Diff { id: job, view, .. } if *job == id && view.shown().is_none()
        )
    }

    /// Whether what `diff` printed shows as it was while the job `id` lays it out again.
    fn fits_diff(&self, id: u64) -> bool {
        matches!(&self.source, Source::Diff { id: job, view, .. } if *job == id && view.fitting())
    }

    /// Whether Ctrl+w v and F8 show the differences the other way.
    pub(super) fn splits(&self) -> bool {
        matches!(&self.source, Source::Diff { view, .. } if view.can_split())
    }

    /// Whether what `f d` compared shows side by side.
    pub(super) fn side_by_side(&self) -> bool {
        matches!(&self.source, Source::Diff { view, .. } if view.split() && view.can_split())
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
    /// `diff`, in the viewer.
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
        if !diffing.copy_allowed {
            let uncopied = diffing.uncopied();
            let mut hosts: Vec<String> = uncopied
                .iter()
                .filter_map(|location| match location {
                    Location::Remote { host, .. } => Some(host.clone()),
                    Location::Local(_) => None,
                })
                .collect();
            hosts.dedup();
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

    /// Runs `diff` for the viewer that has waited since `f d`.
    fn run_diff(
        &self,
        diffing: &Diffing,
        [left, right]: [Location; 2],
        host: Option<HostHandle>,
    ) -> Vec<Effect> {
        // F2 may have changed while the copies were being made, even before the log opened.
        let Some(Viewing {
            source: Source::Diff { view, .. },
            viewer,
            ..
        }) = std::iter::successors(self.viewing.as_ref(), |v| v.under.as_deref())
            .find(|v| v.waits_for_diff(diffing.id))
        else {
            return Vec::new();
        };
        vec![Effect::Diff(DiffRequest {
            id: diffing.id,
            left,
            right,
            host,
            layout: self
                .theme
                .diff_layout(self.diff_width(), view.split(), viewer.wraps()),
            copies: diffing.copies(),
            names: diffing.copy_names(),
            cancel: diffing.cancel.clone(),
        })]
    }

    /// How wide the lines of `f d` are laid out: the whole screen, but the scroll bar of the
    /// viewer.
    fn diff_width(&self) -> u16 {
        self.columns.saturating_sub(1).max(1)
    }

    /// Takes the width of the screen, `columns`, as the terminal says it is, changed or not.
    pub(crate) fn resized(&mut self, columns: u16) -> Vec<Effect> {
        self.columns = columns;
        self.fit_diff()
    }

    /// Fit the columns to the screen and the viewer's wrapping choice. The old layout stays
    /// visible until its replacement arrives.
    pub(super) fn fit_diff(&mut self) -> Vec<Effect> {
        let width = self.diff_width();
        let Some(Viewing {
            source: Source::Diff { id, view, .. },
            viewer,
            ..
        }) = &mut self.viewing
        else {
            return Vec::new();
        };
        let Some(unified) = view.fit(width, viewer.wraps()) else {
            return Vec::new();
        };
        self.last_job += 1;
        *id = self.last_job;
        vec![Effect::ShowDiff {
            id: *id,
            unified,
            layout: self.theme.diff_layout(width, view.split(), viewer.wraps()),
            cancel: view.token().clone(),
        }]
    }

    /// Ctrl+w v or F8 in the viewer of `f d`: what `diff` printed shows again, side by side, or
    /// one below the other, the same line of `diff` on top once laid out, as long lines were; a
    /// layout for another width stops. While the viewer waits, or where nothing differs,
    /// nothing happens.
    pub(super) fn switch_split(&mut self) -> Vec<Effect> {
        let sizes = self.viewer_sizes(None);
        let width = self.diff_width();
        let Some(Viewing {
            source: Source::Diff { id, view, .. },
            viewer,
            wait,
            ..
        }) = &mut self.viewing
        else {
            return Vec::new();
        };
        let Some(unified) = view.switch_split(viewer, sizes) else {
            return Vec::new();
        };
        self.last_job += 1;
        *id = self.last_job;
        *wait = Wait::default();
        vec![Effect::ShowDiff {
            id: *id,
            unified,
            layout: self.theme.diff_layout(width, view.split(), viewer.wraps()),
            cancel: view.token().clone(),
        }]
    }

    /// `R` in the viewer of `f d`: compares the same two again, as they are now, in the same
    /// viewer, which shows them as it did, up to the line on top, once `diff` ends; what is on a
    /// host is copied again without a question, as Copy was pressed for it or none was needed.
    /// While the viewer waits, nothing happens; where the comparison fails, the viewer shows
    /// what it showed before. A layout for another width stops.
    pub(super) fn compare_again(&mut self) -> Vec<Effect> {
        let Some(viewing) = &mut self.viewing else {
            return Vec::new();
        };
        let Source::Diff {
            id, sides, view, ..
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
        diffing.copy_allowed = true;
        viewing.wait = Wait::default();
        let id = diffing.id;
        // No other comparison gets ready: `f d` does not run while a viewer is on top.
        self.diffing = Some(diffing);
        self.diff_on(id)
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
        let mut job = Job::new(job_id, kind, Vec::new(), cancel.clone(), &self.home).then(then);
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
        let problem = Problem::new(fl!("diff-error"), reason.sanitized())
            .at(place_text(&location, &self.home));
        self.show_problem_way(&problem, Way::Again(Again::Diff { id, location }));
        Vec::new()
    }

    /// Asks over the viewer of the comparison `id` before `uncopied`, on `hosts`, is copied
    /// here; Copy the default.
    fn ask_diff_copy(&mut self, id: u64, uncopied: &[Location], hosts: Vec<String>) {
        let mut dialog = Dialog::question(
            &fl!("diff-dialog"),
            &fl!("diff-ask-copy", count = uncopied.len()),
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
        // In front only where the viewer covers the others: a key meant for one must not copy.
        if self.viewer_over() {
            self.dialogs.push_front(open);
        } else {
            self.dialogs.push_back(open);
        }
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
        if remember {
            self.diff_copies.extend(hosts);
        }
        if let Some(diffing) = self.diffing.as_mut().filter(|diffing| diffing.id == id) {
            diffing.copy_allowed = true;
        }
        self.diff_on(id)
    }

    /// Takes what `diff` printed for the comparison `id`, laid out, or why it could not compare.
    /// The viewer waits under the log too, and stays until an error is dismissed; where nothing
    /// differs, it says so. Laid out again for the width of the screen, it takes the place of
    /// what shows, or, where that failed, what shows stays.
    pub(crate) fn diffed(&mut self, id: u64, result: Result<DiffShown, Reason>) -> Vec<Effect> {
        if let Some(diffing) = self.diffing.as_ref().filter(|diffing| diffing.id == id) {
            if !diffing.on_host {
                return Vec::new();
            }
            self.diffing = None;
        }
        let Some((viewing, visible)) =
            self.find_viewer(|v| v.waits_for_diff(id) || v.fits_diff(id))
        else {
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
            // Keep the old layout. Do not retry until the screen changes.
            Err(_) if view.fitting() => Vec::new(),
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
        let Source::Diff { view, .. } = &mut viewing.source else {
            return Vec::new();
        };
        if !view.cancel_reload(&mut viewing.viewer) {
            return self.close_matching_viewer(|viewing| viewing.waits_for_diff(id));
        }
        self.pending
            .retain(|again| !matches!(again, Again::Diff { id: waiting, .. } if *waiting == id));
        let mut effects = self.give_up_diff(id);
        effects.extend(self.fit_diff());
        effects
    }
}
