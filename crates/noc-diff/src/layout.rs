//! A unified diff in the colors of the caller, as painted text or linked rows.

use std::cmp::Reverse;
use std::fmt::Write as _;
use std::ops::Range;
use std::sync::Arc;

use jiff::tz::TimeZone;
use noc_locale::Formats;
use noc_viewer::{Part, Rows, Want, part_of_painted};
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
    /// Behind metadata, the line numbers and the divider between columns.
    pub band: Style,
    /// The paths of the two files.
    pub header: Style,
    /// The hunk ranges, together in `@@` or each over its column.
    pub hunk: Style,
    /// `---` and `+++`, file times and messages such as `Only in a: x`.
    pub detail: Style,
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
    /// The row on which each line of the unified diff starts.
    pub starts: Vec<usize>,
    /// The last line of stderr when only part of the comparison succeeded.
    pub trouble: Option<String>,
}

impl DiffShown {
    /// The part of the comparison the viewer asks for.
    pub fn part(&self, want: Want) -> Part {
        match &self.output {
            Output::Unified(bytes) => part_of_painted(bytes, want),
            Output::Split(rows) => rows.part(want),
        }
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
        let (output, starts) = if self.split {
            let mut sheet = Sheet {
                rows: Rows::default(),
                starts: vec![0; lines.len()],
            };
            let numbers = noc_text::width(&formats.integer(largest));
            columns::beside(&lines, self, numbers, (formats, tz), &mut sheet, cancel)?;
            (Output::Split(Arc::new(sheet.rows)), sheet.starts)
        } else {
            let mut text = String::with_capacity(unified.len() * 2);
            below(&lines, &self.colors, &mut text, cancel)?;
            (
                Output::Unified(text.into_bytes()),
                (0..lines.len()).collect(),
            )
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
    RemovedWord,
    AddedWord,
}

impl Paint {
    fn on_band(self) -> bool {
        matches!(self, Self::Header | Self::Hunk | Self::Note)
    }

    fn style(self, colors: &DiffColors) -> Style {
        match self {
            Self::Plain => Style::new(),
            Self::Header => colors.header,
            Self::Hunk => colors.hunk,
            Self::Removed => colors.removed,
            Self::Added => colors.added,
            Self::RemovedWord => colors.removed_word,
            Self::AddedWord => colors.added_word,
            Self::Note => colors.detail,
        }
    }

    /// How it looks in `colors`, and how the words that changed in text that looks as this do.
    fn with_words(self, colors: &DiffColors) -> [Style; 2] {
        let word = match self {
            Self::Removed => Self::RemovedWord,
            Self::Added => Self::AddedWord,
            other => other,
        };
        [self.style(colors), word.style(colors)]
    }
}

impl Kind {
    fn paint(self) -> Paint {
        match self {
            // Not by its words, which `diff` may print in the language of its locale.
            Self::Header => Paint::Header,
            Self::Other | Self::NoNewline => Paint::Note,
            Self::Hunk => Paint::Hunk,
            Self::Removed(_) => Paint::Removed,
            Self::Added(_) => Paint::Added,
            Self::Context(..) => Paint::Plain,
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
    for (index, line) in lines.iter().enumerate() {
        if cancel.is_cancelled() {
            return None;
        }
        let text = &texts[index];
        let tone = line.kind.paint();
        if tone.on_band() {
            // Erase to the end of the line in the band's color before painting the text.
            paint(out, colors.band, "\x1b[K");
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
    let (other, prefix) = if texts[index].starts_with("--- ") {
        (index + 1, "+++ ")
    } else {
        (index.saturating_sub(1), "--- ")
    };
    if lines
        .get(other)
        .is_some_and(|line| line.kind == Kind::Header)
        && texts[other].starts_with(prefix)
    {
        noc_text::width(&texts[other]).saturating_sub(noc_text::width(&texts[index])) + 1
    } else {
        1
    }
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
                Kind::Context(..) | Kind::Removed(_) | Kind::Added(_) if split => {
                    line.raw.get(1..).unwrap_or_default()
                }
                _ => line.raw,
            };
            Some(noc_text::file_text(raw, &mut 0))
        })
        .collect()
}
