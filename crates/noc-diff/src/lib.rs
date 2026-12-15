//! A comparison in the file viewer (ADR 0175). The app runs `diff` and [`Layout::lay_out`]
//! in the background. [`DiffView`] keeps the comparison and its position across layouts; the
//! same [`Viewer`] as for files draws and scrolls the parts that [`DiffShown::part`] supplies.

use noc_viewer::{Command, Sizes, Viewer};
use tokio_util::sync::CancellationToken;

mod layout;
mod unified;
mod words;

pub use layout::{DiffColors, DiffShown, Layout};
pub use unified::CopyNames;

/// What is replacing the first layout or one already on screen.
#[derive(Debug)]
enum Change {
    /// The other way, with the line of `diff` that was on top when the switch was requested.
    Switch(Option<usize>),
    /// New column dimensions or wrapping, while the old layout can still scroll.
    Fit(u16, bool),
    /// A fresh comparison. Keep the old one until the new one succeeds.
    Reload,
}

/// The source of a viewer showing a diff. The app supplies the viewer it already manages for
/// scrolling, drawing and the stack of open files.
#[derive(Debug)]
pub struct DiffView {
    split: bool,
    shown: Option<DiffShown>,
    change: Option<Change>,
    cancel: CancellationToken,
}

impl DiffView {
    /// Start waiting for a comparison, side by side where `split`.
    pub fn new(split: bool) -> Self {
        Self {
            split,
            shown: None,
            change: None,
            cancel: CancellationToken::new(),
        }
    }

    /// What stops the current comparison or layout. Take a new token after each request.
    pub fn token(&self) -> &CancellationToken {
        &self.cancel
    }

    /// The layout to read parts from, unless waiting for a comparison or a switch.
    pub fn shown(&self) -> Option<&DiffShown> {
        self.shown.as_ref().filter(|_| !self.reloading())
    }

    pub fn split(&self) -> bool {
        self.split
    }

    pub fn can_split(&self) -> bool {
        self.shown().is_some_and(|shown| !shown.output.is_empty())
    }

    pub fn fitting(&self) -> bool {
        matches!(self.change, Some(Change::Fit(..)))
    }

    pub fn reloading(&self) -> bool {
        matches!(self.change, Some(Change::Reload))
    }

    /// Lay out the columns again for a new width or wrapping choice. Stop a layout no longer
    /// wanted even if the columns are back to the way they are on display.
    pub fn fit(&mut self, width: u16, wrap: bool) -> Option<Vec<u8>> {
        if !self.split
            || !self.can_split()
            || matches!(self.change, Some(Change::Fit(w, r)) if (w, r) == (width, wrap))
        {
            return None;
        }
        self.stop_fitting();
        let shown = self.shown.as_ref()?;
        if (shown.width, shown.wrap) == (width, wrap) {
            return None;
        }
        self.change = Some(Change::Fit(width, wrap));
        self.cancel = CancellationToken::new();
        // shortcut: each layout copies what diff printed; share it if large comparisons make
        // resizing slow.
        Some(shown.unified.clone())
    }

    /// Switch between unified and side by side, returning the original text to lay out again.
    /// Keep the viewer's wrapping choice, but reset its column for the new layout.
    pub fn switch_split(&mut self, viewer: &mut Viewer, sizes: Sizes) -> Option<Vec<u8>> {
        if !self.can_split() {
            return None;
        }
        self.stop_fitting();
        let shown = self.shown.take()?;
        self.change = Some(Change::Switch(viewer.line().and_then(|n| shown.line_at(n))));
        self.cancel = CancellationToken::new();
        self.split = !self.split;
        let wraps = viewer.wraps();
        *viewer = Viewer::new(viewer.title().to_owned(), sizes);
        if viewer.wraps() != wraps {
            viewer.handle(Command::ToggleWrap);
        }
        Some(shown.unified)
    }

    /// Start a fresh comparison if the viewer is ready, as for a file reload.
    pub fn reload(&mut self, viewer: &mut Viewer) -> bool {
        if viewer.loading() || self.shown().is_none() {
            return false;
        }
        self.stop_fitting();
        self.change = Some(Change::Reload);
        self.cancel = CancellationToken::new();
        viewer.reload();
        true
    }

    /// Restore the previous comparison if this was a reload.
    pub fn cancel_reload(&mut self, viewer: &mut Viewer) -> bool {
        if !self.reloading() {
            return false;
        }
        self.cancel.cancel();
        self.change = None;
        viewer.cancel_reload();
        true
    }

    fn stop_fitting(&mut self) {
        if self.fitting() {
            self.cancel.cancel();
            self.change = None;
        }
    }

    /// Accept the current request's result. A resize keeps the position at the time the new
    /// layout arrives, since the user could scroll while it was being prepared.
    pub fn take(&mut self, viewer: &mut Viewer, shown: DiffShown) {
        let top = match self.change.take() {
            Some(Change::Fit(..)) => {
                let line = viewer.line().and_then(|n| self.shown.as_ref()?.line_at(n));
                viewer.reload();
                Some(line.unwrap_or_default())
            }
            Some(Change::Switch(line)) => line,
            Some(Change::Reload) | None => None,
        };
        if let Some(&row) = top.and_then(|line| shown.starts.get(line)) {
            viewer.handle(Command::Top(row));
        }
        self.shown = Some(shown);
    }
}
