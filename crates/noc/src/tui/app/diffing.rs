//! `f d`: what differs between the files, or the directories, under the cursors of both
//! panels, as delta or diff tells it, in the viewer; delta one below the other or side by side,
//! which Ctrl+w v switches. `diff` runs on the host where both are on one that has it; else
//! what is on a host is copied here first.

use std::path::{Path, PathBuf};

use noc_ops::CopyOptions;
use noc_tools::diff::Compared;
use noc_vfs::{DirEntry, FileKind, Location};
use noc_viewer::{Command as ViewerCommand, Viewer};
use tokio_util::sync::CancellationToken;

use crate::i18n::fl;
use crate::tui::cells;
use crate::tui::describe::Reason;
use crate::tui::dialog::Problem;
use crate::tui::panel::{child, location_text};
use crate::tui::spinner::Wait;
use crate::tui::tasks::HostHandle;
use crate::tui::theme::ColorDepth;
use crate::tui::transfer;

use super::editing::copy_path;
use super::{
    Again, App, CopyRequest, DiffLook, DiffRequest, DiffSide, Diffing, Effect, Host, Job, JobKind,
    Message, Neighbours, Source, Then, Viewing, Way, file_name,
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

/// What the line of the mode or a dialog says once the program of `f d` ended.
enum Said {
    Nothing,
    /// The two are the same.
    Same,
    /// What it said went wrong, after it printed what it could.
    Trouble(String),
    Failed(Reason),
}

impl App {
    /// What `f d` compares: the entry under the cursor of the active panel, then the one of the
    /// other panel, `..` standing for the directory shown; or what the line of the mode says
    /// where they are not two files, or two directories.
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
                self.message = Some(Message::Warning(message));
                Vec::new()
            }
        }
    }

    /// Compares `sides`: once the symlinks among them on a host are resolved, and what is on a
    /// host is copied, the viewer waits for the program. One that was getting ready goes, with
    /// its copies.
    pub(super) fn start_diff(&mut self, sides: [DiffSide; 2]) -> Vec<Effect> {
        let mut effects = self.give_up_diff();
        self.last_job += 1;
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
        self.diffing = Some(Diffing::new(self.last_job, sides, runs));
        effects.extend(self.diff_on());
        effects
    }

    /// Takes away what `f d` was getting ready, and the directories of the copies it made. The
    /// job that copies for it aborts, and its copy goes once it ends.
    fn take_diffing(&mut self) -> Vec<PathBuf> {
        let Some(diffing) = self.diffing.take() else {
            return Vec::new();
        };
        let copying = self
            .jobs
            .iter()
            .find(|job| matches!(job.then, Some(Then::Diff { id, .. }) if id == diffing.id));
        if let Some(job) = copying.map(|job| job.id) {
            self.abort_job(job);
        }
        diffing.copies()
    }

    /// Takes away what `f d` was getting ready, and removes the copies it made.
    fn give_up_diff(&mut self) -> Vec<Effect> {
        let copies = self.take_diffing();
        if copies.is_empty() {
            return Vec::new();
        }
        vec![Effect::RemoveCopies(copies)]
    }

    /// The next step of what `f d` gets ready: `diff` on the host of both, which goes on once
    /// that has none; or where a symlink on a host leads, then a copy of what is on a host, then
    /// the program, in the viewer.
    fn diff_on(&mut self) -> Vec<Effect> {
        let Some(diffing) = &self.diffing else {
            return Vec::new();
        };
        let id = diffing.id;
        if diffing.on_host {
            let sides = diffing.sides.clone();
            let Ok(host) = self.handle_for(&sides[0].shown) else {
                return self.diff_failed(&sides[0].shown, fl!("error-connection-closed").into());
            };
            let shown = sides.map(|side| side.shown);
            return self.run_diff(id, (shown.clone(), shown), host, Vec::new());
        }
        if let Some(index) = diffing.real.iter().position(Option::is_none) {
            let location = diffing.sides[index].shown.clone();
            let Ok(host) = self.handle_for(&location) else {
                return self.diff_failed(&location, fl!("error-connection-closed").into());
            };
            return vec![Effect::ResolveLink { id, location, host }];
        }
        if let Some(index) = diffing.paths.iter().position(Option::is_none) {
            let Some(location) = diffing.real[index].clone() else {
                return Vec::new();
            };
            let name = file_name(&diffing.sides[index].shown);
            return self.copy_for_diff(id, location, name);
        }
        let copies = diffing.copies();
        let Some(Diffing {
            sides,
            paths: [Some(left), Some(right)],
            ..
        }) = self.diffing.take()
        else {
            return Vec::new();
        };
        self.last_job += 1;
        let paths = [left, right].map(Location::Local);
        let shown = sides.map(|side| side.shown);
        self.run_diff(self.last_job, (shown, paths), None, copies)
    }

    /// Runs the program of `f d` as the comparison `id` of `paths`, through `host` where they
    /// are on it, in a viewer titled with where they are `shown`; `copies` go once it ends.
    fn run_diff(
        &mut self,
        id: u64,
        (shown, [left, right]): ([Location; 2], [Location; 2]),
        host: Option<HostHandle>,
        copies: Vec<PathBuf>,
    ) -> Vec<Effect> {
        let name = fl!(
            "diff-title",
            left = location_text(&shown[0]),
            right = location_text(&shown[1])
        );
        let cancel = CancellationToken::new();
        let viewer = Viewer::new(name.clone(), self.viewer_sizes(None));
        let split = self.config.diff.split;
        let source = Source::Diff {
            id,
            name,
            output: None,
            unified: None,
            split,
            cancel: cancel.clone(),
        };
        self.open_viewer(viewer, source, Neighbours::Alone);
        vec![Effect::Diff(DiffRequest {
            id,
            left,
            right,
            host,
            look: self.diff_look(split),
            copies,
            cancel,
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

    /// Ctrl+w v in the viewer of `f d`: delta shows what `diff` printed again, side by side, or
    /// one below the other, from the start, as long lines were. The line of the mode says that
    /// only delta shows them side by side; while the viewer waits, nothing happens.
    pub(super) fn switch_split(&mut self) -> Vec<Effect> {
        let sizes = self.viewer_sizes(None);
        let look = self.diff_look(false);
        let Some(viewing) = &mut self.viewing else {
            return Vec::new();
        };
        let Source::Diff {
            id,
            name,
            output: output @ Some(_),
            unified,
            split,
            cancel,
        } = &mut viewing.source
        else {
            return Vec::new();
        };
        let Some(printed) = unified.take() else {
            self.message = Some(Message::Warning(fl!("diff-split-delta")));
            return Vec::new();
        };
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
            return self.diff_failed(&location, fl!("error-connection-closed").into());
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
            return self.diff_on();
        }
        let mut copies: Vec<PathBuf> = copy.parent().map(Path::to_path_buf).into_iter().collect();
        if self
            .diffing
            .as_ref()
            .is_some_and(|diffing| diffing.id == id)
        {
            copies.extend(self.take_diffing());
        }
        vec![Effect::RemoveCopies(copies)]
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
                self.diff_on()
            }
            Err(reason) => {
                let location = diffing.sides[index].shown.clone();
                self.diff_failed(&location, reason)
            }
        }
    }

    /// Says that what `f d` was getting ready failed at `location`, for `reason`; Retry, or
    /// Connect, compares the two again. Its copies go.
    fn diff_failed(&mut self, location: &Location, reason: Reason) -> Vec<Effect> {
        let sides = self.diffing.as_ref().map(|diffing| diffing.sides.clone());
        let effects = self.give_up_diff();
        let problem =
            Problem::new(fl!("diff-error"), reason.sanitized()).at(location_text(location));
        match sides {
            Some(sides) => self.show_problem_way(&problem, Way::Again(Again::Diff(sides))),
            None => self.show_problem(&problem),
        }
        effects
    }

    /// Takes what the program of `f d` printed for the comparison `id`, or why it could not
    /// compare. The viewer that waits for it, on screen or under the log, shows it; it goes
    /// where the two are the same, which the line of the mode says, or where it failed, which a
    /// dialog says.
    pub(crate) fn diffed(&mut self, id: u64, result: Result<Compared, Reason>) -> Vec<Effect> {
        let (output, said) = match result {
            Ok(Compared { output, .. }) if output.is_empty() => ((output, None), Said::Same),
            Ok(Compared {
                output,
                trouble,
                unified,
            }) => (
                (output, unified),
                trouble.map_or(Said::Nothing, Said::Trouble),
            ),
            Err(reason) => ((Vec::new(), None), Said::Failed(reason)),
        };
        // Where there is nothing to show, its viewer goes.
        let shows = matches!(said, Said::Nothing | Said::Trouble(_));
        let Some((name, effects)) = self.end_diff(id, shows.then_some(output)) else {
            return Vec::new();
        };
        match said {
            Said::Nothing => {}
            Said::Same => self.message = Some(Message::Info(fl!("diff-same"))),
            Said::Trouble(line) => {
                let reason = cells::sanitize(line.as_bytes());
                self.message = Some(Message::Warning(fl!("diff-trouble", reason = reason)));
            }
            Said::Failed(reason) => {
                self.show_problem(&Problem::new(fl!("diff-error"), reason.sanitized()).at(name));
            }
        }
        effects
    }

    /// Takes that the host of the comparison `id` has no `diff`: the viewer that waits for it
    /// goes, and what is there is copied here to compare, as from two hosts.
    pub(crate) fn no_diff_on_host(&mut self, id: u64) -> Vec<Effect> {
        if self.diffing.as_ref().is_none_or(|diffing| diffing.id != id) {
            return Vec::new();
        }
        let Some((_, mut effects)) = self.end_diff(id, None) else {
            return Vec::new();
        };
        if let Some(diffing) = &mut self.diffing {
            diffing.on_host = false;
        }
        effects.extend(self.diff_on());
        effects
    }

    /// Gives the viewer that waits for the comparison `id`, on screen or under the log,
    /// `output`: what the program printed, and what `diff` printed for delta; without it, the
    /// viewer goes. Its name and what comes of it; none where no viewer waits for it.
    fn end_diff(
        &mut self,
        id: u64,
        output: Option<(Vec<u8>, Option<Vec<u8>>)>,
    ) -> Option<(String, Vec<Effect>)> {
        let waits = |viewing: &Viewing| matches!(&viewing.source, Source::Diff { id: shown, output: None, .. } if *shown == id);
        if self.viewing.as_ref().is_some_and(waits) {
            let name = self.viewing.as_ref().map_or_default(Viewing::name);
            let Some(output) = output else {
                return Some((name, self.close_viewer()));
            };
            if let Some(Viewing { source, .. }) = &mut self.viewing {
                set_output(source, output);
            }
            return Some((name, self.read_more()));
        }
        // It waits under another viewer while the log covers it.
        let mut over = self.viewing.as_mut();
        while let Some(viewing) = over {
            if viewing.under.as_deref().is_some_and(waits) {
                let mut under = viewing.under.take()?;
                let name = under.name();
                match output {
                    Some(output) => {
                        set_output(&mut under.source, output);
                        viewing.under = Some(under);
                    }
                    None => viewing.under = under.under.take(),
                }
                return Some((name, Vec::new()));
            }
            over = viewing.under.as_deref_mut();
        }
        None
    }
}

/// Gives `source`, the output of `f d` that waits, what the program printed, and what `diff`
/// printed for delta.
fn set_output(source: &mut Source, (printed, by_diff): (Vec<u8>, Option<Vec<u8>>)) {
    if let Source::Diff {
        output, unified, ..
    } = source
    {
        *output = Some(printed);
        *unified = by_diff;
    }
}
