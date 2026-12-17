//! A document of linked columns. Rows are indexed before the first part is asked for, so a
//! jump can land on a whole pair without scanning the text or knowing the screen width.

use std::ops::Range;
use std::sync::Arc;

use ratatui::style::Style;
use ratatui::text::{Line, Span};

use crate::paint::Paint;
use crate::read::{Part, Stamp, Want};

/// One side of a row. Its optional label stays at the right of the gutter, before a space.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct Cell {
    pub label: Span<'static>,
    /// Draw a heavy guide in the label's style, including on continuation rows.
    pub heavy_guide: bool,
    /// At the right edge only when the whole text, a space and this line fit together.
    pub suffix: Option<Box<Line<'static>>>,
    pub(crate) text: String,
    pub(crate) paint: Paint,
}

impl Cell {
    /// Fill the column. A labeled cell fills only the text area, through its own wraps.
    pub fn fill(&mut self, style: Style) {
        self.paint.fill = style;
    }

    /// Append terminal-safe text, with tabs already expanded, in `style`.
    pub fn push(&mut self, text: &str, style: Style) {
        if text.is_empty() {
            return;
        }
        let last = self.paint.runs.last().map_or(Style::new(), |run| run.1);
        if style != last {
            self.paint.runs.push((self.text.len(), style));
        }
        self.text.push_str(text);
    }

    pub fn text(&self) -> &str {
        &self.text
    }

    /// Style changes by byte offset within [`Self::text`].
    pub fn runs(&self) -> &[(usize, Style)] {
        &self.paint.runs
    }
}

/// A logical row. A missing side leaves its text blank but keeps the gutter.
#[derive(Debug, PartialEq, Eq)]
pub enum Row {
    Full(Cell),
    /// Full width, with a guide beside the text and corners on separate screen rows.
    Bracketed {
        cell: Cell,
        opening: bool,
        closing: bool,
    },
    Pair {
        cells: [Option<Cell>; 2],
        /// Width of each fixed label column, including the space after the label. A nonzero
        /// gutter has a vertical guide in its leading margin.
        gutter: usize,
        /// Start the line beside the labels with a corner instead of a label.
        heading: bool,
        /// Close the group on a screen row below both cells, after any wrapping.
        closing: bool,
    },
}

/// Drop the margins beside the divider on a very narrow screen, and both gutters when the
/// narrower side has no room left for text.
pub(crate) fn geometry(width: usize, gutter: usize, heading: bool) -> ([usize; 2], usize) {
    let room = width.saturating_sub(if width >= 5 { 3 } else { 1 });
    let left = room / 2;
    let gutter = if gutter == 0 || gutter >= left {
        0
    } else if heading {
        // A corner and two spaces, counting the leading margin as the first cell.
        3.min(left - 1)
    } else {
        gutter
    };
    ([left - gutter, room - left - gutter], gutter)
}

/// Styled rows prepared off the drawing thread, shared with the viewer's window.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct Rows {
    rows: Vec<Row>,
    /// Cumulative byte lengths, counting one line feed even for an empty row.
    ends: Vec<u64>,
}

impl Rows {
    pub fn push(&mut self, row: Row) {
        let bytes = |cell: &Cell| {
            let suffix = cell
                .suffix
                .iter()
                .flat_map(|line| &line.spans)
                .map(|span| span.content.len())
                .sum::<usize>();
            cell.text.len() + cell.label.content.len() + suffix
        };
        let len = match &row {
            Row::Full(cell) | Row::Bracketed { cell, .. } => bytes(cell),
            Row::Pair { cells, .. } => cells.iter().flatten().map(bytes).sum(),
        };
        let end = self.offset(self.rows.len()) + u64::try_from(len).unwrap_or(u64::MAX) + 1;
        self.ends.push(end);
        self.rows.push(row);
    }

    pub fn as_slice(&self) -> &[Row] {
        &self.rows
    }

    /// End a group without adding a logical row or changing its byte offsets.
    pub fn close_group(&mut self) {
        if let Some(
            Row::Pair {
                gutter: 1..,
                closing,
                ..
            }
            | Row::Bracketed { closing, .. },
        ) = self.rows.last_mut()
        {
            *closing = true;
        }
    }

    pub(crate) fn offset(&self, index: usize) -> u64 {
        index.checked_sub(1).map_or(0, |i| self.ends[i])
    }

    pub(crate) fn row_at(&self, byte: u64) -> usize {
        self.ends.partition_point(|&end| end <= byte)
    }

    /// The window of complete rows for `want`. A jump includes the row containing its first
    /// byte, even if a single pair is larger than a part. Its text is already in memory.
    pub fn part(self: &Arc<Self>, want: Want) -> Part {
        let first = self.row_at(want.offset);
        let limit = want.offset.saturating_add(want.length);
        let last = self.row_at(limit);
        let last = last.max(first + 1).min(self.rows.len());
        let offset = self.offset(first);
        Part {
            want,
            offset,
            len: self.offset(last) - offset,
            lines: Vec::new(),
            paint: Vec::new(),
            rows: Some(Window {
                document: Arc::clone(self),
                range: first..last,
            }),
            binary: false,
            open: false,
            end: last == self.rows.len(),
            stopped: false,
            stamp: Stamp {
                size: Some(self.offset(self.rows.len())),
                modified: None,
            },
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Window {
    pub(crate) document: Arc<Rows>,
    pub(crate) range: Range<usize>,
}

impl Window {
    pub(crate) fn rows(&self) -> &[Row] {
        &self.document.rows[self.range.clone()]
    }
}
