//! Lay out a unified diff in the colors of the caller, as SGR sequences the viewer reads.

use std::cmp::Reverse;
use std::fmt::Write as _;
use std::ops::Range;

use jiff::tz::TimeZone;
use noc_locale::Formats;
use noc_viewer::{Paired, Part, Want, part_of_painted};
use ratatui::backend::IntoCrossterm as _;
use ratatui::style::Style;
use tokio_util::sync::CancellationToken;

use crate::unified::{CopyNames, Kind, Line, read};
use crate::words::changed_words;

mod columns;
#[cfg(test)]
mod tests;

/// Styles over the viewer's text. Plain lines inherit the viewer's own colors.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DiffColors {
    /// `---` and `+++`, which name the two files, and what `diff` says of files, such as
    /// `Only in a: x`.
    pub header: Style,
    /// `@@`, where a hunk starts in each.
    pub hunk: Style,
    /// The numbers of the lines in both side by side: quieter than the text.
    pub number: Style,
    /// The lines taken out, and those put in, with their numbers side by side.
    pub removed: Style,
    pub added: Style,
    /// The words that changed in them, apart from the rest of their line.
    pub removed_word: Style,
    pub added_word: Style,
}

/// How to show a comparison, both the first time and when laid out again.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Layout {
    /// Cells available for text, without the viewer's scroll bar.
    pub width: u16,
    pub split: bool,
    /// Break long lines in their columns; otherwise the viewer scrolls both together.
    pub wrap: bool,
    pub colors: DiffColors,
    /// The one-cell divider between columns, and the optional mark before file times.
    pub column: char,
    pub clock: Option<char>,
}

/// A comparison ready for the viewer. Keep the originals for a change of layout, even after
/// the files compared are gone.
#[derive(Debug, PartialEq, Eq)]
pub struct DiffShown {
    /// The painted text, empty where nothing differs.
    pub output: Vec<u8>,
    /// What `diff` printed with the original names in place of those of copies.
    pub unified: Vec<u8>,
    /// The row on which each line of the unified diff starts.
    pub starts: Vec<usize>,
    pub width: u16,
    pub wrap: bool,
    /// Scrollable ranges of unwrapped pairs, by byte offset in `output`.
    pub pairs: Vec<(usize, Paired)>,
    /// The last line of stderr when only part of the comparison succeeded.
    pub trouble: Option<String>,
}

impl DiffShown {
    /// The part of the painted text the viewer asks for.
    pub fn part(&self, want: Want) -> Part {
        part_of_painted(&self.output, want).with_columns(&self.output, &self.pairs)
    }

    /// Of the lines starting at or before `row`, the one that starts last; the first of them
    /// where several start on one row, as a line taken out beside the one put in.
    pub(crate) fn line_at(&self, row: usize) -> Option<usize> {
        self.starts
            .iter()
            .enumerate()
            .filter(|&(_, &start)| start <= row)
            .max_by_key(|&(line, &start)| (start, Reverse(line)))
            .map(|(line, _)| line)
    }
}

impl Layout {
    /// Lay out `unified`, with `names` only the first time, in `formats` and time zone `tz`.
    /// Run off the drawing thread. Nothing once `cancel` stops the work.
    pub fn lay_out(
        &self,
        unified: Vec<u8>,
        names: Option<&CopyNames>,
        formats: &Formats,
        tz: &TimeZone,
        cancel: &CancellationToken,
    ) -> Option<DiffShown> {
        let unified = match names {
            Some(names) => names.original(&unified, cancel)?,
            None => unified,
        };
        let (lines, largest) = read(&unified);
        let mut sheet = Sheet {
            text: String::with_capacity(unified.len() * 2),
            rows: 0,
            starts: (0..lines.len()).collect(),
            pairs: Vec::new(),
        };
        if self.split {
            let numbers = noc_text::width(&formats.integer(largest));
            columns::beside(&lines, self, numbers, (formats, tz), &mut sheet, cancel)?;
        } else {
            below(&lines, &self.colors, &mut sheet.text, cancel)?;
        }
        Some(DiffShown {
            output: sheet.text.into_bytes(),
            unified,
            starts: sheet.starts,
            width: self.width,
            wrap: self.wrap,
            pairs: sheet.pairs,
            trouble: None,
        })
    }
}

/// The text laid out so far, how many rows it has, and the row where each line of what `diff`
/// printed shows first.
struct Sheet {
    text: String,
    rows: usize,
    starts: Vec<usize>,
    pairs: Vec<(usize, Paired)>,
}

/// What a run of text is, which gives its color.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Paint {
    Plain,
    Header,
    Hunk,
    Removed,
    Added,
    RemovedWord,
    AddedWord,
    Number,
    /// As quiet as the numbers, but the parts that differ.
    RemovedTime,
    AddedTime,
}

impl Paint {
    fn style(self, colors: &DiffColors) -> Style {
        match self {
            Self::Plain => Style::new(),
            Self::Header => colors.header,
            Self::Hunk => colors.hunk,
            Self::Removed => colors.removed,
            Self::Added => colors.added,
            Self::RemovedWord => colors.removed_word,
            Self::AddedWord => colors.added_word,
            Self::Number | Self::RemovedTime | Self::AddedTime => colors.number,
        }
    }

    /// How it looks in `colors`, and how the words that changed in text that looks as this do.
    fn with_words(self, colors: &DiffColors) -> [Style; 2] {
        let word = match self {
            Self::Removed | Self::RemovedTime => Self::RemovedWord,
            Self::Added | Self::AddedTime => Self::AddedWord,
            other => other,
        };
        [self.style(colors), word.style(colors)]
    }
}

impl Kind {
    fn paint(self) -> Paint {
        match self {
            // Not by its words, which `diff` may print in the language of its locale.
            Self::Header | Self::Other => Paint::Header,
            Self::Hunk => Paint::Hunk,
            Self::Removed(_) => Paint::Removed,
            Self::Added(_) => Paint::Added,
            Self::Context(..) | Self::NoNewline => Paint::Plain,
        }
    }
}

/// Adds `text` to `out` in the first of `styles`, but the bytes of `words` in it, which start
/// `start` bytes into the line, in the second.
fn paint_words(
    out: &mut String,
    [style, word_style]: [Style; 2],
    text: &str,
    (start, words): (usize, &[Range<usize>]),
) {
    let mut at = 0;
    for word in words {
        let from = word.start.saturating_sub(start).min(text.len());
        let to = word.end.saturating_sub(start).min(text.len());
        if from < to {
            paint(out, style, &text[at..from]);
            paint(out, word_style, &text[from..to]);
            at = to;
        }
    }
    paint(out, style, &text[at..]);
}

/// Adds `text` to `out` in `style`, as SGR sequences, which end with it.
fn paint(out: &mut String, style: Style, text: &str) {
    if style == Style::new() || text.is_empty() {
        out.push_str(text);
        return;
    }
    // Writing to a `String` does not fail.
    let _ = write!(out, "{}", style.into_crossterm().apply(text));
}

/// Adds `lines` to `out` one below the other, in `colors`, and the words that changed; or
/// nothing more once `cancel` stops it.
fn below(
    lines: &[Line<'_>],
    colors: &DiffColors,
    out: &mut String,
    cancel: &CancellationToken,
) -> Option<()> {
    let texts = shown(lines, false, cancel)?;
    let words = changed_words(lines, &texts, 1, cancel)?;
    for ((line, text), words) in lines.iter().zip(&texts).zip(&words) {
        if cancel.is_cancelled() {
            return None;
        }
        paint_words(out, line.kind.paint().with_words(colors), text, (0, words));
        out.push('\n');
    }
    Some(())
}

/// Make the text safe before coloring it. In columns, omit the mark before expanding tabs.
fn shown(lines: &[Line<'_>], split: bool, cancel: &CancellationToken) -> Option<Vec<String>> {
    lines
        .iter()
        .map(|line| {
            if cancel.is_cancelled() {
                return None;
            }
            let raw = match line.kind {
                Kind::Context(..) | Kind::Removed(_) | Kind::Added(_) if split => {
                    line.raw.get(1..).unwrap_or_default()
                }
                _ => line.raw,
            };
            Some(noc_text::file_text(raw, &mut 0))
        })
        .collect()
}
