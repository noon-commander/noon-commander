//! A comparison in the file viewer (ADR 0175). The app runs `diff` and [`Layout::lay_out`] or
//! [`StreamLayout::push`] in the background. [`DiffView`] keeps the comparison and its position
//! across layouts; the file [`Viewer`] draws and scrolls the parts from [`DiffShown::part`].

use noc_viewer::{Command, Sizes, Viewer};
use tokio_util::sync::CancellationToken;

mod layout;
mod unified;
mod words;

pub use layout::{DiffChunk, DiffColors, DiffShown, Layout, Output, StreamLayout};
pub use unified::CopyNames;

/// Which view to turn on or off.
#[derive(Debug, Clone, Copy)]
pub enum Toggle {
    Raw,
    Split,
}

/// What is replacing the first layout or one already on screen.
#[derive(Debug)]
enum Change {
    /// The other way, with the line of `diff` that was on top when the switch was requested.
    Switch(Option<usize>),
    /// A fresh comparison. Keep the old one until the new one succeeds.
    Reload,
}

/// The source of a viewer showing a diff. The app supplies the viewer it already manages for
/// scrolling, drawing and the stack of open files.
#[derive(Debug)]
pub struct DiffView {
    split: bool,
    raw: bool,
    shown: Option<DiffShown>,
    /// While a comparison grows, switching columns must leave its worker running.
    other: Option<(Output, Vec<usize>)>,
    change: Option<Change>,
    cancel: CancellationToken,
}

impl DiffView {
    /// Start waiting for a comparison, side by side where `split`.
    pub fn new(split: bool) -> Self {
        Self {
            split,
            raw: false,
            shown: None,
            other: None,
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

    /// The formatted layout, kept while the viewer shows the raw text.
    pub fn split(&self) -> bool {
        self.split
    }

    pub fn raw(&self) -> bool {
        self.raw
    }

    pub fn can_switch(&self) -> bool {
        self.shown().is_some_and(|shown| !shown.output.is_empty())
    }

    pub fn reloading(&self) -> bool {
        matches!(self.change, Some(Change::Reload))
    }

    /// Add a complete chunk in the order it was laid out. Only the first one replaces the
    /// previous comparison on reload.
    pub fn append(&mut self, viewer: &mut Viewer, mut chunk: DiffChunk) {
        if chunk.unified.is_empty() {
            return;
        }
        if let (Some(shown), Some((output, starts))) = (&mut self.shown, &mut self.other) {
            shown.unified.append(&mut chunk.unified);
            chunk.extend(viewer, &mut shown.output, &mut shown.starts);
            chunk.extend(viewer, output, starts);
            viewer.stream(Some(shown.size(self.raw)));
        } else {
            let (shown, other) = chunk.first(self.split);
            self.other = Some(other);
            self.take(viewer, shown);
        }
    }

    /// Mark the available text final, including a comparison with no differences. Later changes
    /// of columns lay out the kept original in the theme then in use.
    pub fn finish_stream(&mut self, viewer: &mut Viewer) {
        self.other = None;
        viewer.stream(None);
        if self.shown().is_none() {
            self.take(viewer, DiffShown::empty(self.split));
        }
    }

    /// Switch views, returning the original text only when it needs a new layout. Keep the
    /// viewer's wrapping choice, but reset its column for the new view.
    pub fn switch(&mut self, toggle: Toggle, viewer: &mut Viewer, sizes: Sizes) -> Option<Vec<u8>> {
        if !self.can_switch() {
            return None;
        }
        let mut shown = self.shown.take()?;
        let line = if self.raw {
            viewer.line()
        } else {
            viewer.line().and_then(|row| shown.line_at(row))
        };
        self.change = Some(Change::Switch(line));
        let mut next = Viewer::new(viewer.title().to_owned(), sizes);
        if next.wraps() != viewer.wraps() {
            next.handle(Command::ToggleWrap);
        }
        let previous = std::mem::replace(viewer, next);
        // Even an immediate switch needs the old screen size to know how many parts to read.
        viewer.keep_visible(previous);
        // Split from raw always opens two columns, even when they are already laid out.
        if matches!(toggle, Toggle::Raw) || self.raw && self.split {
            self.raw = !self.raw;
            self.take(viewer, shown);
            return None;
        }
        self.raw = false;
        self.split = !self.split;
        if let Some((output, starts)) = &mut self.other {
            std::mem::swap(output, &mut shown.output);
            std::mem::swap(starts, &mut shown.starts);
            self.take(viewer, shown);
            return None;
        }
        self.cancel = CancellationToken::new();
        Some(shown.unified)
    }

    /// Start a fresh comparison if the viewer is ready, as for a file reload.
    pub fn reload(&mut self, viewer: &mut Viewer) -> bool {
        if viewer.loading() || self.other.is_some() || self.shown().is_none() {
            return false;
        }
        self.change = Some(Change::Reload);
        self.cancel = CancellationToken::new();
        viewer.reload_keeping_top();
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

    /// Accept the current request's result, restoring the logical row after a switch.
    pub fn take(&mut self, viewer: &mut Viewer, shown: DiffShown) {
        if let Some(Change::Switch(Some(line))) = self.change.take() {
            let row = if self.raw {
                Some(line)
            } else {
                shown.starts.get(line).copied()
            };
            if let Some(row) = row {
                viewer.handle(Command::Top(row));
            }
        }
        if self.other.is_some() {
            viewer.stream(Some(shown.size(self.raw)));
        }
        self.shown = Some(shown);
    }
}
