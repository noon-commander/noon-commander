//! The F3 viewer and the reads it waits for.

use std::time::Instant;

use noc_diff::Toggle;
use noc_scroll::Motion;
use noc_vfs::{DirEntry, Location};
use noc_viewer::{
    Checked, Command as ViewerCommand, Part as ViewerPart, Progress as ReadProgress,
    Sizes as ViewerSizes, Stamp, Taken, Viewer, Want, part_of,
};
use tokio_util::sync::CancellationToken;

use crate::i18n::fl;
use crate::tui::cells::{self};
use crate::tui::describe::Reason;
use crate::tui::dialog::Problem;
use crate::tui::find::{FindCursor, FindEvent};
use crate::tui::keymap::{Action, Resolved};
use crate::tui::panel::{self, child, place_text};
use crate::tui::reading::Reading;
use crate::tui::spinner::Wait;
use crate::tui::window::Callout;

use super::{
    Again, App, Completes, CoveredInput, Diffing, Effect, Host, Message, Neighbours, Open,
    PollRequest, PreviousFile, Purpose, ReadRequest, Results, Scrolled, Source, Step, Viewing, Way,
    file_name, sums_file, sums_name, viewer_command,
};

/// A file of no more bytes is read whole once its first part shows, and the end of a file no
/// further from what was read is read up to rather than jumped to: as much as the viewer read
/// before it showed anything, when its parts were that large, so that such files still have
/// all their lines counted.
const READ_AHEAD: u64 = 16 << 20;

impl Viewing {
    pub(super) fn read_diff(&mut self) {
        if let Source::Diff { view, .. } = &self.source
            && let Some(shown) = view.shown()
        {
            take_parts(&mut self.viewer, |want| shown.part(want, view.raw()));
        }
    }

    /// A read or poll already answered can still arrive after cancellation.
    fn interrupt(&mut self, last_job: &mut u64) {
        self.cancel.cancel();
        self.cancel = CancellationToken::new();
        *last_job += 1;
        self.id = *last_job;
        self.reading = None;
        self.finished = None;
        self.stepping = None;
        self.polling = false;
    }

    /// Keep the previous view until the replacement arrives. A job can still be adding to
    /// readable text, so another reload must wait for it to finish.
    fn reload(&mut self, last_job: &mut u64, after_edit: bool) -> bool {
        if self.busy() {
            return false;
        }
        match &mut self.source {
            Source::File(_) => {
                if after_edit {
                    self.viewer.reload_keeping_top();
                } else {
                    self.viewer.reload();
                }
                self.read_after_draw = false;
                self.interrupt(last_job);
            }
            Source::Text { .. } => return false,
            Source::Diff { id, view, .. } => {
                if !view.reload(&mut self.viewer) {
                    return false;
                }
                *last_job += 1;
                *id = *last_job;
            }
        }
        self.wait = Wait::default();
        true
    }

    /// Returns whether `App::read_more` should check for another part or a poll. Only a file
    /// can be followed, even when the text of another source grows on screen.
    fn handle(&mut self, action: Action) -> bool {
        if action == Action::Follow {
            if matches!(self.source, Source::File(_)) {
                self.viewer.follow(!self.viewer.following());
            }
        } else if let Some(command) = viewer_command(action) {
            self.viewer.handle(command);
            if action == Action::End && matches!(self.source, Source::File(_)) {
                self.read_after_draw = true;
            }
        } else {
            return false;
        }
        true
    }

    /// A jump requested during the first read needs a frame with text before its next read.
    fn waits_for_draw(&self) -> bool {
        self.read_after_draw && !self.viewer.loading()
    }

    /// A step to another file or reopening the log replaces only the top viewer. Keep the
    /// location and cursor of the text still on screen, even across several quick steps.
    fn replace_file(&mut self, old: Self, found: Option<FindCursor>) {
        old.cancel.cancel();
        self.under = old.under;
        self.covered = old.covered;
        self.log = old.log;
        if let Source::File(location) = old.source
            && self.viewer.keep_visible(old.viewer)
        {
            self.previous = old
                .previous
                .or_else(|| Some(Box::new(PreviousFile { location, found })));
        }
    }
}

impl App {
    /// Views the file under the cursor of the active panel, as F3 does in mc; a directory
    /// opens as with Enter.
    pub(super) fn view(&mut self) -> Vec<Effect> {
        let side = self.active;
        let panel = self.panel(side);
        let file = panel
            .entry_under_cursor()
            .filter(|entry| !entry.is_dir_like())
            .map(|entry| child(panel.location(), &entry.name));
        let Some(location) = file else {
            if let Some(request) = self.panel_mut(side).handle(Action::Enter) {
                return self.open(self.shown(side), request);
            }
            return Vec::new();
        };
        let dir = self.panel(side).location().clone();
        let neighbours = Neighbours::Panel(self.shown(side));
        self.view_file(location, &dir, None, neighbours)
    }

    /// Views the file at `location`, in `dir`, from `line` if there is one, among
    /// `neighbours`.
    pub(super) fn view_file(
        &mut self,
        location: Location,
        dir: &Location,
        line: Option<u64>,
        neighbours: Neighbours,
    ) -> Vec<Effect> {
        let sizes = self.viewer_sizes(Some(&location));
        let mut viewer = Viewer::new(place_text(&location, &self.home), sizes);
        if let Some(line) = line {
            let line = usize::try_from(line.saturating_sub(1)).unwrap_or(usize::MAX);
            viewer.handle(ViewerCommand::Top(line));
        }
        self.open_viewer(viewer, Source::File(location), neighbours);
        let mut effects = self.read_more();
        effects.extend(self.note(dir));
        effects
    }

    /// Views the file at `location`, in `dir`, from `line`, in place of the one the viewer
    /// shows, which is among the same `neighbours`: `] f` and `[ f`. Its lines wrap, or are cut,
    /// as they were; it is over the viewer that one was over, and in front of what the log
    /// covered, if that was the log.
    fn view_beside(
        &mut self,
        location: Location,
        dir: &Location,
        line: Option<u64>,
        neighbours: Neighbours,
        found: Option<FindCursor>,
    ) -> Vec<Effect> {
        let Some(old) = self.take_viewer() else {
            return self.view_file(location, dir, line, neighbours);
        };
        // A command may have opened while the listing for ] f was on its way.
        let input = self.cover_input();
        let effects = self.view_file(location, dir, line, neighbours);
        if let Some(input) = input {
            self.restore_input(*input);
        }
        if let Some(viewing) = &mut self.viewing {
            if viewing.viewer.wraps() != old.viewer.wraps() {
                viewing.viewer.handle(ViewerCommand::ToggleWrap);
            }
            viewing.replace_file(old, found);
        }
        effects
    }

    /// Views the file at `location` for `question`, which waits for the viewer to close and
    /// any lost hosts to reconnect.
    pub(super) fn view_for(&mut self, location: Location, question: Open) -> Vec<Effect> {
        let sizes = self.viewer_sizes(Some(&location));
        let viewer = Viewer::new(place_text(&location, &self.home), sizes);
        self.open_viewer(viewer, Source::File(location), Neighbours::Alone);
        if let Some(viewing) = &mut self.viewing {
            viewing.question = Some(Box::new(question));
        }
        self.read_more()
    }

    /// Views `bytes`, the file a save would write, under `name`, for `question`, about a taken
    /// name, which comes back in front once the viewer closes.
    pub(super) fn view_text_for(
        &mut self,
        name: String,
        bytes: Vec<u8>,
        question: Open,
    ) -> Vec<Effect> {
        let viewer = Viewer::new(cells::sanitize(name.as_bytes()), self.viewer_sizes(None));
        let source = Source::Text {
            name,
            bytes,
            results: None,
        };
        self.open_viewer(viewer, source, Neighbours::Alone);
        if let Some(viewing) = &mut self.viewing {
            viewing.question = Some(Box::new(question));
        }
        self.read_more()
    }

    /// Views the log of this run from its end, in front of the windows and the dialogs, which
    /// are there again once it closes; a dialog that comes in front of them later stands in
    /// front of it. Over a viewer, which is there again too; in place of the log, if that is on
    /// screen. Without a log, says why there is none.
    pub(super) fn view_log(&mut self) -> Vec<Effect> {
        let log = self.about.files.as_ref().map(|files| &files.log);
        let path = match log {
            Some(Ok(path)) => path.clone(),
            Some(Err(reason)) => {
                let reason = cells::sanitize(reason.as_bytes());
                self.message = Some(Message::Warning(fl!("log-none", reason = reason)));
                return Vec::new();
            }
            None => return Vec::new(),
        };
        let location = Location::Local(path);
        let sizes = self.viewer_sizes(Some(&location));
        let mut viewer = Viewer::new(place_text(&location, &self.home), sizes);
        viewer.handle(ViewerCommand::Scroll(Motion::End));
        let replaced = self.viewing.take_if(|viewing| {
            viewing.log.is_some()
                && viewing.failed.is_none()
                && self.command_line.is_none()
                && self.completion.is_none()
        });
        self.open_viewer(viewer, Source::File(location), Neighbours::Dir);
        let covered = self.dialogs.iter().map(|open| open.dialog.id()).collect();
        if let Some(viewing) = &mut self.viewing {
            if let Some(old) = replaced {
                viewing.replace_file(old, None);
            }
            viewing.log = Some(covered);
        }
        // The windows it covers go at once, rather than shrink over it.
        self.frames.stage.settle();
        self.read_more()
    }

    /// Whether the viewer is in front of the windows: for a question about a taken name, with
    /// the log, or over the location menu.
    pub(super) fn viewer_over(&self) -> bool {
        self.viewing.as_ref().is_some_and(|viewing| {
            viewing.question.is_some() || viewing.log.is_some() || viewing.menu
        })
    }

    /// A timeout can arrive while Stop and recover asks for confirmation. Keep it behind the
    /// edit until recovery ends or the host replies. The log still covers its own dialogs.
    fn dialog_covered(&self, open: &Open) -> bool {
        if open
            .silence()
            .is_some_and(|s| self.recovery_job_on(&s.host))
        {
            return true;
        }
        std::iter::successors(self.viewing.as_ref(), |v| v.under.as_deref())
            .filter_map(|v| v.log.as_ref())
            .any(|under| under.contains(&open.dialog.id()))
    }

    pub(super) fn dialog_in_front(&self) -> Option<&Open> {
        self.dialogs
            .front()
            .filter(|open| !self.dialog_covered(open))
    }

    /// A command started in the log can need several prompts. Keep them in order above it.
    pub(super) fn queue_over_log(&mut self, open: Open) {
        let at = self.dialogs.iter().position(|queued| {
            self.dialog_covered(queued)
                || queued.silence().is_some_and(|s| open.recovers_on(&s.host))
                // Job questions can arrive while the editor still has the terminal.
                || matches!(open.purpose, Purpose::RecoverEdit { .. })
                    && matches!(queued.purpose, Purpose::Failure { .. } | Purpose::Conflict { .. })
        });
        self.dialogs.insert(at.unwrap_or(self.dialogs.len()), open);
    }

    /// Views the checksums of the window `results` as the lines of a file of them, under the
    /// name Save offers; the window goes back in front once the viewer closes (ADR 0058).
    pub(super) fn view_sums(&mut self, results: Results) -> Vec<Effect> {
        let name = sums_name(&results);
        let bytes = sums_file(&results.lines);
        let viewer = Viewer::new(cells::sanitize(name.as_bytes()), self.viewer_sizes(None));
        let results = Some(Box::new(results));
        self.open_viewer(
            viewer,
            Source::Text {
                name,
                bytes,
                results,
            },
            Neighbours::Alone,
        );
        self.read_more()
    }

    /// How much of the file at `location`, or of text the app holds, the viewer reads at once,
    /// and holds: `viewer.part_mib` and `viewer.window_mib`; and how much it reads ahead of the
    /// screen. On a host, where every part read is sent, a part is `viewer.host_part_kib`, and
    /// it reads nothing ahead.
    pub(super) fn viewer_sizes(&self, location: Option<&Location>) -> ViewerSizes {
        let bytes = |count: std::num::NonZeroUsize, unit: u64| {
            u64::try_from(count.get())
                .unwrap_or(u64::MAX)
                .saturating_mul(unit)
        };
        let (kibibyte, mebibyte) = (1 << 10, 1 << 20);
        let viewer = &self.config.viewer;
        let (part, ahead) = match location {
            Some(Location::Remote { .. }) => (bytes(viewer.host_part_kib, kibibyte), 0),
            _ => (bytes(viewer.part_mib, mebibyte), READ_AHEAD),
        };
        ViewerSizes {
            part,
            window: bytes(viewer.window_mib, mebibyte),
            ahead,
        }
    }

    fn take_viewer(&mut self) -> Option<Viewing> {
        // A listing for ] f can arrive while the mouse holds a list above the viewer.
        if matches!(self.grab, Some((Scrolled::Viewer, _))) {
            self.release_thumb();
        }
        self.viewing.take()
    }

    /// Shows `viewer` on `source`, among `neighbours`, over the viewer on screen, if any, which
    /// is there again once it closes; in front of the location menu if that is open, which is
    /// not drawn under a viewer.
    pub(super) fn open_viewer(&mut self, viewer: Viewer, source: Source, neighbours: Neighbours) {
        let under = self.take_viewer().map(|covered| self.cover(covered));
        self.last_job += 1;
        self.viewing = Some(Viewing {
            id: self.last_job,
            opened: self.last_job,
            job: None,
            viewer,
            wait: Wait::default(),
            source,
            callout: None,
            reading: None,
            read_after_draw: false,
            failed: None,
            previous: None,
            finished: None,
            cancel: CancellationToken::new(),
            question: None,
            log: None,
            menu: self.menu.is_some(),
            neighbours,
            stepping: None,
            polling: false,
            under,
            covered: self.cover_input(),
        });
    }

    /// Ctrl+\ can open a viewer over a command line, its history, or a path completion.
    fn cover_input(&mut self) -> Option<Box<CoveredInput>> {
        (self.command_line.is_some() || self.completion.is_some()).then(|| {
            Box::new(CoveredInput {
                line: self.command_line.take(),
                history: self.history_window.take(),
                completion: self.completion.take(),
            })
        })
    }

    fn restore_input(&mut self, input: CoveredInput) {
        self.command_line = input.line;
        self.history_window = input.history;
        self.completion = input.completion;
    }

    /// A covered viewer resumes its reads when it comes back. A read already stopped by Cancel
    /// must still deliver its last fragment or restore the previous file under the covering view.
    fn cover(&mut self, mut viewing: Viewing) -> Box<Viewing> {
        if !viewing.reading.as_ref().is_some_and(Reading::stopped) {
            viewing.interrupt(&mut self.last_job);
        }
        Box::new(viewing)
    }

    /// Start a jump only once the terminal has received the frame with the end marker.
    pub(crate) fn read_after_draw(&mut self, drawn: Instant) -> Vec<Effect> {
        let Some(viewing) = &mut self.viewing else {
            return Vec::new();
        };
        if !viewing.waits_for_draw() || viewing.reading.is_some() {
            return Vec::new();
        }
        viewing.read_after_draw = false;
        let effects = self.read_more();
        // The frame missed this wait. A silent host may send no progress to wake the loop.
        if let Some(reading) = self.viewing.as_ref().and_then(|v| v.reading.as_ref())
            && let Some(wait) = reading.wait()
        {
            wait.since(drawn);
        }
        effects
    }

    /// Reads the part the viewer wants next, unless it reads one already; while it follows the
    /// file and wants none, looks at the file again a moment later. Text that the app holds
    /// gives every part it wants at once, including the output of `f c` once it arrives.
    pub(super) fn read_more(&mut self) -> Vec<Effect> {
        let Some(viewing) = &mut self.viewing else {
            return Vec::new();
        };
        if viewing.reading.is_some() || viewing.failed.is_some() || viewing.waits_for_draw() {
            return Vec::new();
        }
        let location = match &viewing.source {
            Source::File(location) => location,
            Source::Text { bytes, .. } => {
                take_parts(&mut viewing.viewer, |want| part_of(bytes, want));
                return Vec::new();
            }
            Source::Diff { .. } => {
                viewing.read_diff();
                return Vec::new();
            }
        };
        let want = viewing.viewer.want();
        if want.is_none() && (!viewing.viewer.following() || viewing.polling) {
            return Vec::new();
        }
        let location = location.clone();
        let id = viewing.id;
        let cancel = viewing.cancel.clone();
        let Some(want) = want else {
            viewing.polling = true;
            return vec![Effect::Poll(PollRequest {
                id,
                host: self.handle_for(&location).ok().flatten(),
                location,
                cancel,
            })];
        };
        let stop = CancellationToken::new();
        viewing.reading = Some(Reading::new(want, stop.clone()));
        vec![Effect::Read(ReadRequest {
            id,
            host: self.handle_for(&location).ok().flatten(),
            location,
            want,
            stop,
            cancel,
        })]
    }

    /// Takes the part [`Effect::Read`] read for the viewer `id`, and reads the next one it
    /// wants. An error leaves the part and the goal of the read in place for Retry.
    pub(crate) fn read(&mut self, id: u64, result: Result<ViewerPart, Reason>) -> Vec<Effect> {
        let Some((viewing, visible)) = self.find_viewer(|v| v.id == id) else {
            return Vec::new();
        };
        let Some(reading) = viewing.reading.take() else {
            return Vec::new();
        };
        let stopped = reading.stopped();
        match result {
            Ok(part) => {
                if !part.stopped {
                    let now = Instant::now();
                    viewing.finished = reading.finish(now);
                }
                let taken = viewing.viewer.take(part);
                if stopped && viewing.viewer.loading() {
                    return self.cancel_read(|v| v.id == id);
                }
                if taken == Taken::Changed {
                    viewing.wait = Wait::default();
                    let path = viewing.name();
                    self.message = Some(Message::Warning(fl!("viewer-changed", path = path)));
                } else if !viewing.viewer.loading() {
                    viewing.previous = None;
                }
            }
            Err(_) if stopped => return self.cancel_read(|v| v.id == id),
            Err(reason) => {
                let Source::File(location) = &viewing.source else {
                    return Vec::new();
                };
                let head = if viewing.viewer.loading() {
                    fl!("viewer-error")
                } else {
                    viewing.viewer.stop();
                    fl!("viewer-read-error")
                };
                let problem = Problem::new(head, reason.sanitized()).at(viewing.name());
                let again = Again::Read {
                    id,
                    location: location.clone(),
                };
                viewing.failed = Some(id);
                self.show_problem_way(&problem, Way::Again(again));
                return Vec::new();
            }
        }
        if visible {
            self.read_more()
        } else {
            Vec::new()
        }
    }

    /// The stopped read had no usable part, even if the log now covers its viewer.
    pub(crate) fn read_stopped(&mut self, id: u64) -> Vec<Effect> {
        self.cancel_read(|v| v.id == id && v.reading.as_ref().is_some_and(Reading::stopped))
    }

    /// Retry keeps the requested line or byte, even under the log.
    pub(super) fn answer_read(&mut self, id: u64, retry: bool) -> Vec<Effect> {
        let waits = |viewing: &Viewing| viewing.failed == Some(id);
        if !retry {
            return self.cancel_read(waits);
        }
        let Some((viewing, visible)) = self.find_viewer(waits) else {
            return Vec::new();
        };
        viewing.failed = None;
        viewing.viewer.resume();
        viewing.wait = Wait::default();
        if visible {
            self.read_more()
        } else {
            Vec::new()
        }
    }

    /// Return to the last readable file, or to what opened the viewer if it never had one.
    fn cancel_read(&mut self, waits: impl Fn(&Viewing) -> bool) -> Vec<Effect> {
        let Some((viewing, _)) = self.find_viewer(&waits) else {
            return Vec::new();
        };
        viewing.viewer.cancel_reload();
        if viewing.viewer.loading() {
            return self.close_matching_viewer(waits);
        }
        viewing.reading = None;
        viewing.failed = None;
        if let Some(previous) = viewing.previous.take() {
            let name = file_name(&previous.location);
            viewing.source = Source::File(previous.location);
            match viewing.neighbours {
                Neighbours::Panel(panel) => {
                    if let (Some(panel), Some(name)) = (self.panel_of_mut(panel), name) {
                        panel.put_cursor_on(&name);
                    }
                }
                Neighbours::Found => {
                    if let (Some(find), Some(cursor)) = (&mut self.find, previous.found) {
                        find.restore_cursor(cursor);
                    }
                }
                Neighbours::Dir | Neighbours::Alone => {}
            }
        } else {
            // Otherwise the next poll asks for the same unreadable bytes.
            viewing.viewer.follow(false);
        }
        Vec::new()
    }

    /// Shows how far [`Effect::Read`] is with the part of the viewer `id`.
    pub(crate) fn read_progress(&mut self, id: u64, progress: ReadProgress) {
        if let Some(reading) = self
            .viewing
            .as_mut()
            .filter(|viewing| viewing.id == id)
            .and_then(|viewing| viewing.reading.as_mut())
        {
            reading.progress(progress, Instant::now());
        }
    }

    /// Takes a key for the viewer, or for the window of the part it reads while it shows: F1
    /// shows the help over it. A move may ask for another part.
    pub(super) fn handle_viewer(&mut self, input: Resolved) -> Vec<Effect> {
        if let Some(viewing) = &mut self.viewing
            && viewing.window_shown()
            && let Some(reading) = &mut viewing.reading
        {
            if reading.handle(input) {
                reading.stop();
                viewing.viewer.follow(false);
                viewing.viewer.stop();
            }
            return Vec::new();
        }
        let Resolved::Action(action) = input else {
            return Vec::new();
        };
        if self.viewing.as_ref().is_some_and(|v| v.failed.is_some())
            && !matches!(action, Action::Cancel | Action::Quit)
        {
            return Vec::new();
        }
        match action {
            // The help would open under it.
            Action::Help if self.viewer_over() => {}
            Action::Help => {
                self.help = Some(self.help_screen());
            }
            Action::Shell | Action::Command => {
                if !self.ask_connect(self.active, action) {
                    self.open_command_line(action);
                }
            }
            Action::Quit | Action::Cancel => return self.close_viewer(),
            Action::Edit => return self.edit_viewed(),
            Action::SystemOpen => return self.open_viewed(),
            Action::Reload => return self.reload_viewed(),
            Action::NextFile | Action::PrevFile => {
                return self.view_neighbour(action == Action::NextFile);
            }
            Action::Jobs => {
                if let Some(id) = self.viewing.as_ref().and_then(|viewing| viewing.job)
                    && let Some(view) = self.show_job(id)
                {
                    view.focus_background();
                }
            }
            Action::ToggleRaw => return self.switch_diff(Toggle::Raw),
            Action::ToggleSplit => return self.switch_diff(Toggle::Split),
            action => {
                if let Some(viewing) = &mut self.viewing
                    && viewing.handle(action)
                {
                    return self.read_more();
                }
            }
        }
        Vec::new()
    }

    /// Edits the file of the viewer with F4, at the line on top, once its start is read: after
    /// a question if it looks binary or is large. On a host, it looks at the file there first,
    /// as F4 in the panels does, which tells where a symlink leads. The viewer stays, and reads
    /// the file again once the editor changed it.
    fn edit_viewed(&mut self) -> Vec<Effect> {
        let Some((location, sniffed, line)) =
            self.viewing.as_ref().and_then(|v| v.to_edit(&self.jobs))
        else {
            return Vec::new();
        };
        let (Some(dir), Some(name)) = (location.parent(), file_name(&location)) else {
            return Vec::new();
        };
        let origin = self.shown(self.active);
        if matches!(location, Location::Remote { .. }) {
            return self.ask_edit(origin, dir, &name, line);
        }
        self.edit_sniffed(origin, dir, name, line, sniffed)
    }

    /// Opens the file of the viewer with the programs of the desktop, as `g x` does in the
    /// panels; on a host, the line of the mode says that only local files open so.
    fn open_viewed(&mut self) -> Vec<Effect> {
        let Some(location) = self.viewing.as_ref().and_then(|v| v.to_open(&self.jobs)) else {
            return Vec::new();
        };
        match location {
            Location::Local(path) => vec![Effect::Open(vec![path.clone()])],
            Location::Remote { .. } => {
                self.message = Some(Message::Warning(fl!("message-open-remote")));
                Vec::new()
            }
        }
    }

    /// Rereads the file at the visible end or the current position, or repeats the comparison.
    fn reload_viewed(&mut self) -> Vec<Effect> {
        let Some(viewing) = &mut self.viewing else {
            return Vec::new();
        };
        if !viewing.reload(&mut self.last_job, false) {
            return Vec::new();
        }
        let Some(diffing) = Diffing::for_source(&viewing.source) else {
            return self.read_more();
        };
        let id = diffing.id;
        self.diffing = Some(diffing);
        self.diff_on(id)
    }

    /// Reads the file at `location` again in the viewers that show it: the editor changed it.
    /// One under another viewer reads it once it is on screen again.
    pub(super) fn reread(&mut self, location: &Location) -> Vec<Effect> {
        // A confirmed upload can reach us after the connection closed. Retry will supply
        // the new handle; Cancel restores the readable text as for any interrupted reload.
        let waiting = match location {
            Location::Local(_) => false,
            Location::Remote { host, .. } => match self.hosts.get(host) {
                Some(Host::Connected { .. }) => false,
                Some(_) => true,
                None => return Vec::new(),
            },
        };
        let mut on_screen = false;
        let mut next = self.viewing.as_mut();
        let mut top = true;
        while let Some(viewing) = next {
            if matches!(&viewing.source, Source::File(shown) if shown == location)
                && viewing.reload(&mut self.last_job, true)
            {
                if waiting {
                    viewing.failed = Some(viewing.id);
                    self.pending.push(Again::Read {
                        id: viewing.id,
                        location: location.clone(),
                    });
                } else {
                    on_screen |= top;
                }
            }
            top = false;
            next = viewing.under.as_deref_mut();
        }
        if on_screen {
            return self.read_more();
        }
        Vec::new()
    }

    /// Takes how the file of the viewer `id`, which it follows, is now: what was added to it is
    /// read, and a file that changed otherwise is read again. A file that cannot be looked at
    /// stops the following, and the line of the mode says why.
    pub(crate) fn polled(&mut self, id: u64, result: Result<Stamp, Reason>) -> Vec<Effect> {
        let Some((viewing, visible)) = self.find_viewer(|v| v.id == id) else {
            return Vec::new();
        };
        viewing.polling = false;
        if !visible || !viewing.viewer.following() {
            return Vec::new();
        }
        let path = viewing.name();
        match result {
            Ok(stamp) => {
                let checked = viewing.viewer.check(stamp);
                if viewing.viewer.loading() {
                    viewing.wait = Wait::default();
                }
                if checked == Checked::Changed {
                    self.message = Some(Message::Warning(fl!("viewer-changed", path = path)));
                }
            }
            Err(reason) => {
                viewing.viewer.follow(false);
                let reason = reason.sanitized().one_line();
                self.message = Some(Message::Warning(fl!(
                    "viewer-follow-stopped",
                    path = path,
                    reason = reason
                )));
                return Vec::new();
            }
        }
        self.read_more()
    }

    /// Views the file a count of files after the one the viewer shows, or before it, among its
    /// neighbours: the files of the panel it was viewed from, whose cursor goes along; those the
    /// search of a tree found, likewise; or those of its directory, which it lists first. No
    /// further than the last or the first.
    fn view_neighbour(&mut self, forward: bool) -> Vec<Effect> {
        let count = self.extra.times();
        let Some(Viewing {
            source: Source::File(location),
            neighbours,
            ..
        }) = &self.viewing
        else {
            return Vec::new();
        };
        let (location, neighbours) = (location.clone(), *neighbours);
        match neighbours {
            Neighbours::Panel(id) => {
                let Some(name) = file_name(&location) else {
                    return Vec::new();
                };
                let Some(panel) = self.panel_of_mut(id) else {
                    return Vec::new();
                };
                let Some(next) = panel.file_beside(&name, forward, count) else {
                    return Vec::new();
                };
                panel.put_cursor_on(&next);
                let dir = panel.location().clone();
                self.view_beside(child(&dir, &next), &dir, None, neighbours, None)
            }
            Neighbours::Found => {
                let Some(find) = self.find.as_mut() else {
                    return Vec::new();
                };
                let cursor = find.file_cursor();
                let event = find.step_file(forward, count);
                let Some(FindEvent::View {
                    location: dir,
                    name,
                    line,
                }) = event
                else {
                    return Vec::new();
                };
                self.view_beside(child(&dir, &name), &dir, line, neighbours, cursor)
            }
            Neighbours::Dir => {
                let Some(dir) = location.parent() else {
                    return Vec::new();
                };
                let Ok(host) = self.handle_for(&dir) else {
                    return Vec::new();
                };
                self.last_job += 1;
                let id = self.last_job;
                if let Some(viewing) = &mut self.viewing {
                    viewing.stepping = Some(Step { id, forward, count });
                }
                vec![Effect::ListSiblings { id, dir, host }]
            }
            Neighbours::Alone => Vec::new(),
        }
    }

    /// Takes the entries of the directory of the file of the viewer, listed for the step `id` of
    /// `] f` or `[ f`, and views the file it goes to there, in the order of the active panel.
    pub(crate) fn siblings(
        &mut self,
        id: u64,
        result: Result<Vec<DirEntry>, Reason>,
    ) -> Vec<Effect> {
        let Some(viewing) = &mut self.viewing else {
            return Vec::new();
        };
        let Some(step) = viewing.stepping.take_if(|step| step.id == id) else {
            return Vec::new();
        };
        let Source::File(location) = &viewing.source else {
            return Vec::new();
        };
        let location = location.clone();
        let (Some(dir), Some(name)) = (location.parent(), file_name(&location)) else {
            return Vec::new();
        };
        let entries = match result {
            Ok(entries) => entries,
            Err(reason) => {
                let (path, reason) = (place_text(&dir, &self.home), reason.sanitized().one_line());
                self.message = Some(Message::Warning(fl!(
                    "viewer-list-error",
                    path = path,
                    reason = reason
                )));
                return Vec::new();
            }
        };
        let files = panel::files_in_order(entries, self.panel(self.active));
        let Some(next) = panel::beside(&files, &name, step.forward, step.count) else {
            return Vec::new();
        };
        self.view_beside(child(&dir, &next), &dir, None, Neighbours::Dir, None)
    }

    /// The viewer that waits for an answer, and whether it is on screen rather than covered.
    pub(super) fn find_viewer(
        &mut self,
        waits: impl Fn(&Viewing) -> bool,
    ) -> Option<(&mut Viewing, bool)> {
        let mut viewing = self.viewing.as_mut()?;
        let mut visible = true;
        while !waits(viewing) {
            viewing = viewing.under.as_deref_mut()?;
            visible = false;
        }
        Some((viewing, visible))
    }

    /// Closes the viewer on screen and resumes the one under it.
    pub(super) fn close_viewer(&mut self) -> Vec<Effect> {
        self.close_matching_viewer(|_| true)
    }

    /// Abort keeps readable output, including the previous view during a reload (ADR 0176).
    /// `None` leaves other jobs to the usual job controls.
    pub(super) fn abort_viewer(
        &mut self,
        matches: impl Fn(&Viewing) -> bool,
    ) -> Option<Vec<Effect>> {
        let (viewing, visible) = self.find_viewer(&matches)?;
        let job = viewing.job;
        let Source::Diff { id, view, .. } = &mut viewing.source else {
            return Some(if viewing.viewer.loading() {
                self.close_matching_viewer(matches)
            } else {
                self.stop_viewer_job(job)
            });
        };
        if view.shown().is_some() {
            view.finish_stream(&mut viewing.viewer);
            viewing.callout = Some((Callout::Warning, fl!("diff-aborted")));
        } else if !view.cancel_reload(&mut viewing.viewer) {
            return Some(self.close_matching_viewer(matches));
        }
        let id = *id;
        let mut effects = self.stop_viewer_job(job);
        effects.extend(self.give_up_diff(id));
        if visible {
            effects.extend(self.read_more());
        }
        Some(effects)
    }

    /// A comparison or a connection may end while the log covers its viewer.
    fn close_matching_viewer(&mut self, matches: impl Fn(&Viewing) -> bool) -> Vec<Effect> {
        let visible = self.viewing.as_ref().is_some_and(&matches);
        let closed = if visible {
            self.take_viewer().map(|mut viewing| {
                self.viewing = viewing.under.take().map(|under| *under);
                viewing
            })
        } else {
            let Some((above, _)) = self.find_viewer(|v| v.under.as_deref().is_some_and(&matches))
            else {
                return Vec::new();
            };
            above.under.take().map(|mut viewing| {
                above.under = viewing.under.take();
                above.covered = viewing.covered.take();
                *viewing
            })
        };
        let Some(viewing) = closed else {
            return Vec::new();
        };
        let mut effects = self.stop_viewer_job(viewing.job);
        viewing.cancel.cancel();
        if let Some(id) = viewing.failed {
            self.pending.retain(
                |again| !matches!(again, Again::Read { id: waiting, .. } if *waiting == id),
            );
        }
        if let Source::Diff { id, view, .. } = &viewing.source {
            view.token().cancel();
            effects.extend(self.give_up_diff(*id));
        }
        if let Source::Text {
            results: Some(results),
            ..
        } = viewing.source
        {
            self.results.push_front(*results);
        }
        if let Some(question) = viewing.question {
            self.restore_conflict(*question);
        }
        if visible {
            self.restore_input(viewing.covered.map_or_default(|input| *input));
            if let Some(window) = &mut self.history_window {
                window.set_history(&self.history);
            }
            // A reply to a covered list may have arrived while another line had the keys.
            if let Some(list) = self.completion.as_ref().filter(|list| list.waits()) {
                effects.extend(match list.target {
                    Completes::CommandLine => self.complete_command(list.pick, None),
                    Completes::Field => self.complete(list.pick, None),
                });
            }
            effects.extend(self.read_more());
        }
        effects
    }
}

/// Gives `viewer` every part it wants of text that the app holds, as `part` cuts it.
fn take_parts(viewer: &mut Viewer, part: impl Fn(Want) -> ViewerPart) {
    // A part it takes and wants again would come round for ever.
    let mut last = None;
    while let Some(want) = viewer.want().filter(|want| Some(*want) != last) {
        viewer.take(part(want));
        last = Some(want);
    }
}
