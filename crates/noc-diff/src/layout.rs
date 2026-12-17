//! A unified diff as plain text, painted text or linked rows.

use std::fmt::Write as _;
use std::ops::Range;
use std::sync::Arc;

use jiff::tz::TimeZone;
use noc_locale::Formats;
use noc_viewer::{Part, Rows, Want, part_of, part_of_painted};
use ratatui::backend::IntoCrossterm as _;
use ratatui::style::Style;
use tokio_util::sync::CancellationToken;

use crate::unified::{CopyNames, Kind, Line, read};
use crate::words::changed_words;

mod columns;
#[cfg(test)]
mod tests;

/// `--- ` or `+++ ` on a file header, never on a line of file text.
const HEADER_PREFIX: usize = 4;

/// Styles over the viewer's text. Plain lines inherit the viewer's own colors.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DiffColors {
    /// Behind file headers, hunk ranges, line number fields and the divider between columns.
    pub band: Style,
    /// The paths of the two files.
    pub header: Style,
    /// The hunk ranges, together in `@@` or each over its column.
    pub hunk: Style,
    /// `---` and `+++`, file times, hunk headings and missing-newline notes.
    pub detail: Style,
    /// The numbers of common lines side by side: quieter than the text.
    pub number: Style,
    /// The numbers and guides of removed and added lines side by side.
    pub removed_number: Style,
    pub added_number: Style,
    /// Behind the text of removed and added lines, to the edge of the column.
    pub removed: Style,
    pub added: Style,
    /// The words that changed in them, apart from the rest of their line.
    pub removed_word: Style,
    pub added_word: Style,
}

/// How to show a comparison, both the first time and when laid out again.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Layout {
    pub split: bool,
    pub colors: DiffColors,
}

/// Width-independent input for the viewer.
#[derive(Debug, PartialEq, Eq)]
pub enum Output {
    Unified(Vec<u8>),
    Split(Arc<Rows>),
}

impl Output {
    pub fn is_empty(&self) -> bool {
        match self {
            Self::Unified(text) => text.is_empty(),
            Self::Split(rows) => rows.as_slice().is_empty(),
        }
    }
}

/// A comparison ready for the viewer. Keep the originals for a change of layout, even after
/// the files compared are gone.
#[derive(Debug, PartialEq, Eq)]
pub struct DiffShown {
    pub output: Output,
    /// What `diff` printed with the original names in place of those of copies.
    pub unified: Vec<u8>,
    /// The logical row for each line of `unified`, including hidden command lines.
    pub starts: Vec<usize>,
    /// The last line of stderr when only part of the comparison succeeded.
    pub trouble: Option<String>,
}

impl DiffShown {
    /// The part of the comparison the viewer asks for, as printed where `raw`.
    pub fn part(&self, want: Want, raw: bool) -> Part {
        if raw {
            return part_of(&self.unified, want);
        }
        match &self.output {
            Output::Unified(bytes) => part_of_painted(bytes, want),
            Output::Split(rows) => rows.part(want),
        }
    }

    /// The first printed line on `row`: the command before the headers or the left of a pair.
    pub(crate) fn line_at(&self, row: usize) -> Option<usize> {
        self.starts.iter().position(|&start| start == row)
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
        let (lines, largest, mut starts) = read(&unified);
        let output = if self.split {
            let mut sheet = Sheet {
                rows: Rows::default(),
                starts: vec![0; lines.len()],
            };
            let numbers = noc_text::width(&formats.integer(largest));
            columns::beside(&lines, self, numbers, (formats, tz), &mut sheet, cancel)?;
            for row in &mut starts {
                *row = sheet.starts[*row];
            }
            Output::Split(Arc::new(sheet.rows))
        } else {
            let mut text = String::with_capacity(unified.len() * 2);
            below(&lines, &self.colors, &mut text, cancel)?;
            Output::Unified(text.into_bytes())
        };
        Some(DiffShown {
            output,
            unified,
            starts,
            trouble: None,
        })
    }
}

/// The logical rows so far and the row where each line of what `diff` printed shows first.
struct Sheet {
    rows: Rows,
    starts: Vec<usize>,
}

/// What a run of text is, which gives its color.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Paint {
    Plain,
    Header,
    Hunk,
    Note,
    Removed,
    Added,
}

impl Paint {
    fn fill(self, colors: &DiffColors) -> Option<Style> {
        match self {
            Self::Header | Self::Hunk => Some(colors.band),
            Self::Removed => Some(colors.removed),
            Self::Added => Some(colors.added),
            Self::Plain | Self::Note => None,
        }
    }

    /// The text and the words that changed in it, over the row's fill.
    fn with_words(self, colors: &DiffColors) -> [Style; 2] {
        let plain = Style::new();
        match self {
            Self::Plain => [plain; 2],
            Self::Header => [colors.header; 2],
            Self::Hunk => [colors.hunk; 2],
            Self::Note => [colors.detail; 2],
            Self::Removed => [plain, colors.removed_word],
            Self::Added => [plain, colors.added_word],
        }
    }
}

impl Kind {
    fn paint(self) -> Paint {
        match self {
            Self::Header => Paint::Header,
            Self::NoNewline => Paint::Note,
            Self::Hunk => Paint::Hunk,
            Self::Removed(_) => Paint::Removed,
            Self::Added(_) => Paint::Added,
            Self::Context(..) | Self::Other => Paint::Plain,
        }
    }
}

/// Paint a whole line in the first style, except for the changed words, in the second.
fn paint_words(
    [style, word_style]: [Style; 2],
    text: &str,
    words: &[Range<usize>],
    mut push: impl FnMut(&str, Style),
) {
    let mut at = 0;
    for word in words {
        push(&text[at..word.start], style);
        push(&text[word.clone()], word_style);
        at = word.end;
    }
    push(&text[at..], style);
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

/// Both layouts keep a pair of headers and all its hunks together. Consecutive messages
/// outside the hunks form a group of their own.
fn divider_before(lines: &[Line<'_>], index: usize) -> bool {
    if index == 0 {
        return false;
    }
    let kind = lines[index].kind;
    if kind == Kind::Header {
        return !header_pair(lines, index - 1);
    }
    (kind == Kind::Other) != (lines[index - 1].kind == Kind::Other)
}

fn header_pair(lines: &[Line<'_>], index: usize) -> bool {
    let [left, right, ..] = &lines[index..] else {
        return false;
    };
    left.kind == Kind::Header
        && left.raw.starts_with(b"--- ")
        && right.kind == Kind::Header
        && right.raw.starts_with(b"+++ ")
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
    let words = changed_words(lines, &texts, cancel)?;
    for (index, line) in lines.iter().enumerate() {
        if cancel.is_cancelled() {
            return None;
        }
        let text = &texts[index];
        let tone = line.kind.paint();
        if divider_before(lines, index) {
            // Insert a screen row, not a line that would shift the positions across views.
            out.push_str("\x1b[L");
        }
        if let Some(fill) = tone.fill(colors) {
            paint(out, fill, "\x1b[K");
        }
        if tone == Paint::Header {
            let (sign, path) = text.split_at(HEADER_PREFIX);
            paint(out, colors.detail, sign);
            paint(out, colors.header, path);
            if let Some(tab) = line.header_tab() {
                out.extend(std::iter::repeat_n(' ', time_gap(lines, &texts, index)));
                let time = noc_text::file_text(&line.raw[tab + 1..], &mut 0);
                paint(out, colors.detail, &time);
            }
        } else {
            paint_words(tone.with_words(colors), text, &words[index], |s, style| {
                paint(out, style, s);
            });
        }
        out.push('\n');
    }
    Some(())
}

/// Both times start one cell past the wider header of this `---` / `+++` pair.
fn time_gap(lines: &[Line<'_>], texts: &[String], index: usize) -> usize {
    let other = if header_pair(lines, index) {
        index + 1
    } else if index > 0 && header_pair(lines, index - 1) {
        index - 1
    } else {
        return 1;
    };
    noc_text::width(&texts[other]).saturating_sub(noc_text::width(&texts[index])) + 1
}

impl Line<'_> {
    fn header_tab(self) -> Option<usize> {
        // GNU's `diff` quotes a path with a tab in it, so the last tab starts the time.
        // shortcut: check the time's shape if a diff prints undated paths with unquoted tabs.
        if self.kind != Kind::Header {
            return None;
        }
        self.raw.iter().rposition(|&byte| byte == b'\t')
    }

    fn inline_time(self, path: &str) -> Option<String> {
        let tab = self.header_tab()?;
        let mut column = noc_text::width(path);
        Some(noc_text::file_text(&self.raw[tab..], &mut column))
    }
}

/// Make the text safe before coloring it. File times have their own style in both layouts.
fn shown(lines: &[Line<'_>], split: bool, cancel: &CancellationToken) -> Option<Vec<String>> {
    lines
        .iter()
        .map(|line| {
            if cancel.is_cancelled() {
                return None;
            }
            let raw = match line.kind {
                Kind::Header => {
                    let header = &line.raw[..line.header_tab().unwrap_or(line.raw.len())];
                    if split {
                        &header[HEADER_PREFIX..]
                    } else {
                        header
                    }
                }
                Kind::Context(..) | Kind::Removed(_) | Kind::Added(_) => {
                    line.raw.get(1..).unwrap_or_default()
                }
                _ => line.raw,
            };
            Some(noc_text::file_text(raw, &mut 0))
        })
        .collect()
}
