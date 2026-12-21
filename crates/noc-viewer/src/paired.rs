//! A document of linked columns. Rows are indexed before the first part is asked for, so a
//! jump can land on a whole pair without scanning the text or knowing the screen width.

use std::ops::Range;
use std::sync::Arc;

use ratatui::style::Style;
use ratatui::text::{Line, Span};

use crate::paint::Paint;
use crate::read::{Part, Stamp, Want};

/// One side of a row. Its optional label stays at the right of the gutter, before a space.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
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
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Row {
    Full {
        cell: Cell,
        closing: bool,
    },
    Pair {
        cells: [Option<Cell>; 2],
        /// Width of each fixed label column, including the space after the label. With no
        /// label column, leave a space on each side of the divider instead.
        gutter: usize,
        /// Branch from the vertical guide instead of showing a label.
        heading: bool,
        /// Draw a rule below both cells, after any wrapping.
        closing: bool,
    },
}

/// A guide and at least one cell of text on each side of the divider.
const MIN_GUIDES: usize = 5;

/// The room for text on each side and the fixed prefix, including the guide. Drop the labels
/// before the guides, so a group stays connected even where its numbers do not fit.
pub(crate) fn geometry(width: usize, gutter: usize, heading: bool) -> ([usize; 2], usize) {
    let room = width.saturating_sub(1);
    let left = room / 2;
    let prefix = if width < MIN_GUIDES {
        0
    } else if gutter == 0 || gutter >= left - 1 {
        1
    } else if heading {
        // A branch and two spaces.
        4.min(left - 1)
    } else {
        gutter + 1
    };
    let fixed = prefix + usize::from(gutter == 0 && left > 2);
    ([left - fixed, room - left - fixed], prefix)
}

/// Styled rows prepared off the drawing thread, shared with the viewer's window.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Rows {
    items: Vec<Row>,
    /// Cumulative byte lengths, counting one line feed even for an empty row.
    ends: Vec<u64>,
    gutter: usize,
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
            Row::Full { cell, .. } => bytes(cell),
            Row::Pair { cells, gutter, .. } => {
                self.gutter = self.gutter.max(*gutter);
                cells.iter().flatten().map(bytes).sum()
            }
        };
        let end = self.byte_len() + u64::try_from(len).unwrap_or(u64::MAX) + 1;
        self.ends.push(end);
        self.items.push(row);
    }

    pub fn as_slice(&self) -> &[Row] {
        &self.items
    }

    /// Size in the byte offsets used by [`Self::part`].
    pub fn byte_len(&self) -> u64 {
        self.ends.last().copied().unwrap_or(0)
    }

    /// Return whether earlier rows need wrapping again. A new widest label is rare.
    pub(crate) fn append(&mut self, mut tail: Self, divider: bool) -> bool {
        if self.items.is_empty() {
            *self = tail;
            return false;
        }
        if divider {
            self.rule();
        }
        let wider = tail.gutter > self.gutter;
        if self.gutter != tail.gutter {
            let width = self.gutter.max(tail.gutter);
            let narrow = if wider {
                &mut self.items
            } else {
                &mut tail.items
            };
            for row in narrow {
                if let Row::Pair { gutter, .. } = row
                    && *gutter > 0
                {
                    *gutter = width;
                }
            }
            self.gutter = width;
        }
        let offset = self.byte_len();
        self.ends
            .extend(tail.ends.into_iter().map(|end| offset + end));
        self.items.extend(tail.items);
        wider
    }

    /// Separate the next group from the previous one, if any, without adding a logical row.
    pub fn rule(&mut self) {
        if let Some(Row::Pair { closing, .. } | Row::Full { closing, .. }) = self.items.last_mut() {
            *closing = true;
        }
    }

    /// The start of a logical row, or the end of the document past the last row.
    pub fn offset(&self, index: usize) -> u64 {
        let row = index.min(self.ends.len());
        row.checked_sub(1).map_or(0, |i| self.ends[i])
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
        let last = last.max(first + 1).min(self.items.len());
        let offset = self.offset(first);
        Part {
            want,
            offset,
            first_line: None,
            len: self.offset(last) - offset,
            lines: Vec::new(),
            whole_lines: true,
            paint: Vec::new(),
            rows: Some(Window {
                document: Arc::clone(self),
                range: first..last,
            }),
            binary: false,
            open: false,
            end: last == self.items.len(),
            stopped: false,
            stamp: Stamp {
                size: Some(self.byte_len()),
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
        &self.document.items[self.range.clone()]
    }
}
