//! A unified diff as plain text, painted text or linked rows.

use std::fmt::Write as _;
use std::ops::Range;
use std::sync::Arc;

use jiff::fmt::strtime::BrokenDownTime;
use jiff::tz::TimeZone;
use noc_locale::Formats;
use noc_viewer::{Part, Rows, Viewer, Want, part_of_lines, part_of_painted};
use ratatui::backend::IntoCrossterm as _;
use ratatui::style::Style;
use tokio_util::sync::CancellationToken;

use crate::IndexedText;
use crate::unified::{CopyNames, Kind, Line, read};
use crate::words::{MOST_WORK, Tabs, changed_words, runs};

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
    Unified(IndexedText),
    Split(Arc<Rows>),
}

impl Output {
    pub fn is_empty(&self) -> bool {
        match self {
            Self::Unified(text) => text.as_slice().is_empty(),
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
    pub unified: IndexedText,
    /// The logical row for each line of `unified`, including hidden command lines.
    pub starts: Vec<usize>,
    /// The last line of stderr when only part of the comparison succeeded.
    pub trouble: Option<String>,
}

impl DiffShown {
    pub(crate) fn empty(split: bool) -> Self {
        Self {
            output: if split {
                Output::Split(Arc::default())
            } else {
                Output::Unified(IndexedText::default())
            },
            unified: IndexedText::default(),
            starts: Vec::new(),
            trouble: None,
        }
    }

    pub(crate) fn size(&self, raw: bool) -> u64 {
        let text = match &self.output {
            _ if raw => &self.unified,
            Output::Unified(text) => text,
            Output::Split(rows) => return rows.byte_len(),
        };
        u64::try_from(text.as_slice().len()).unwrap_or(u64::MAX)
    }

    /// The part of the comparison the viewer asks for, as printed where `raw`.
    pub fn part(&self, want: Want, raw: bool) -> Part {
        let text = match &self.output {
            _ if raw => &self.unified,
            Output::Unified(text) => text,
            Output::Split(rows) => return rows.part(want),
        };
        let read = if raw { part_of_lines } else { part_of_painted };
        read(text.as_slice(), want).number_jump(|byte| text.line(byte))
    }

    /// Only unified rows are in printed order: a run of additions can go back to the first
    /// removal in linked columns.
    fn lines(&self, raw: bool) -> usize {
        match &self.output {
            _ if raw => self.starts.len(),
            Output::Unified(_) => self.starts.last().map_or(0, |row| row + 1),
            Output::Split(rows) => rows.as_slice().len(),
        }
    }

    pub(crate) fn top(&self, viewer: &Viewer, raw: bool) -> Option<usize> {
        let row = viewer.line()?;
        if raw {
            Some(row)
        } else if row == self.lines(false) {
            Some(self.starts.len())
        } else {
            self.line_at(row)
        }
    }

    pub(crate) fn restore(&self, viewer: &mut Viewer, raw: bool, line: Option<usize>) {
        let lines = self.lines(raw);
        let top = line.and_then(|line| {
            if raw {
                Some(line)
            } else if line == self.starts.len() {
                Some(lines)
            } else {
                self.starts.get(line).copied()
            }
        });
        viewer.set_lines(lines, top, |row| self.offset(raw, row));
    }

    fn offset(&self, raw: bool, row: usize) -> u64 {
        let text = match &self.output {
            _ if raw => &self.unified,
            Output::Unified(text) => text,
            Output::Split(rows) => return rows.offset(row),
        };
        u64::try_from(text.offset(row)).unwrap_or(u64::MAX)
    }

    /// The first printed line on `row`: the command before the headers or the left of a pair.
    pub(crate) fn line_at(&self, row: usize) -> Option<usize> {
        if matches!(self.output, Output::Unified(_)) {
            let line = self.starts.partition_point(|&start| start < row);
            return (self.starts.get(line) == Some(&row)).then_some(line);
        }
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
        let (prepared, mut starts) = Prepared::new(&unified, &mut { MOST_WORK }, cancel)?;
        let output = if self.split {
            let rows = prepared.beside(self, (formats, tz), &mut starts, cancel)?;
            Output::Split(Arc::new(rows))
        } else {
            let mut text = String::with_capacity(unified.len() * 2);
            below(&prepared, &self.colors, (formats, tz), &mut text, cancel)?;
            Output::Unified(IndexedText::new(text.into_bytes(), cancel)?)
        };
        Some(DiffShown {
            output,
            unified: IndexedText::new(unified, cancel)?,
            starts,
            trouble: None,
        })
    }
}

/// The two views of a growing comparison share the parse and the word comparisons.
struct Prepared<'a> {
    lines: Vec<Line<'a>>,
    texts: Vec<String>,
    words: Vec<Vec<Range<usize>>>,
    largest: u64,
}

impl<'a> Prepared<'a> {
    fn new(
        unified: &'a [u8],
        work: &mut usize,
        cancel: &CancellationToken,
    ) -> Option<(Self, Vec<usize>)> {
        if cancel.is_cancelled() {
            return None;
        }
        let (lines, largest, starts) = read(unified);
        let mut tabs = Tabs::new();
        let texts = shown(&lines, &mut tabs, cancel)?;
        let words = changed_words(&lines, &texts, &tabs, work, cancel)?;
        Some((
            Self {
                lines,
                texts,
                words,
                largest,
            },
            starts,
        ))
    }

    fn beside(
        &self,
        layout: &Layout,
        locale: (&Formats, &TimeZone),
        starts: &mut [usize],
        cancel: &CancellationToken,
    ) -> Option<Rows> {
        let mut sheet = Sheet {
            rows: Rows::default(),
            starts: vec![0; self.lines.len()],
        };
        let numbers = noc_text::width(&locale.0.integer(self.largest));
        columns::beside(self, layout, numbers, locale, &mut sheet, cancel)?;
        for row in starts {
            *row = sheet.starts[*row];
        }
        Some(sheet.rows)
    }
}

/// Lays out complete file pairs and messages in order, keeping only the state between chunks.
#[derive(Debug)]
pub struct StreamLayout {
    layout: Layout,
    work: usize,
    last: Option<Kind>,
    raw_bytes: usize,
    raw_lines: usize,
    painted_bytes: usize,
    lines: usize,
    rows: usize,
}

/// One addition to a comparison, ready to show in either layout or as printed.
#[derive(Debug)]
pub struct DiffChunk {
    pub(crate) unified: IndexedText,
    text: IndexedText,
    starts: Vec<usize>,
    sheet: Sheet,
    divider: bool,
}

impl StreamLayout {
    pub fn new(layout: Layout) -> Self {
        Self {
            layout,
            work: MOST_WORK,
            last: None,
            raw_bytes: 0,
            raw_lines: 0,
            painted_bytes: 0,
            lines: 0,
            rows: 0,
        }
    }

    /// Run off the drawing thread. The caller has restored original paths and ended each
    /// file's output with a line feed. Nothing once `cancel` stops the work.
    pub fn push(
        &mut self,
        unified: Vec<u8>,
        formats: &Formats,
        tz: &TimeZone,
        cancel: &CancellationToken,
    ) -> Option<DiffChunk> {
        let unified = IndexedText::chunk(unified, self.raw_bytes, self.raw_lines, cancel)?;
        let (prepared, mut starts) = Prepared::new(unified.as_slice(), &mut self.work, cancel)?;
        let divider = self
            .last
            .zip(prepared.lines.first())
            .is_some_and(|(last, first)| separates(last, first.kind));
        let mut text = String::with_capacity(unified.as_slice().len() * 2);
        if divider {
            text.push_str("\x1b[L");
        }
        let locale = (formats, tz);
        below(&prepared, &self.layout.colors, locale, &mut text, cancel)?;
        let mut paired = starts.clone();
        let rows = prepared.beside(&self.layout, locale, &mut paired, cancel)?;
        for start in &mut starts {
            *start += self.lines;
        }
        for start in &mut paired {
            *start += self.rows;
        }
        let text = IndexedText::chunk(text.into_bytes(), self.painted_bytes, self.lines, cancel)?;
        if let Some(line) = prepared.lines.last() {
            self.last = Some(line.kind);
        }
        self.raw_bytes += unified.as_slice().len();
        self.raw_lines += starts.len();
        self.painted_bytes += text.as_slice().len();
        self.lines += prepared.lines.len();
        self.rows += rows.as_slice().len();
        Some(DiffChunk {
            unified,
            text,
            starts,
            sheet: Sheet {
                rows,
                starts: paired,
            },
            divider,
        })
    }
}

impl DiffChunk {
    /// Move the first chunk into place, even when a single file fills the whole comparison.
    pub(crate) fn first(self, split: bool) -> (DiffShown, (Output, Vec<usize>)) {
        let below = (Output::Unified(self.text), self.starts);
        let beside = (Output::Split(Arc::new(self.sheet.rows)), self.sheet.starts);
        let ((output, starts), other) = if split {
            (beside, below)
        } else {
            (below, beside)
        };
        let shown = DiffShown {
            output,
            unified: self.unified,
            starts,
            trouble: None,
        };
        (shown, other)
    }

    pub(crate) fn extend(
        &mut self,
        viewer: &mut Viewer,
        output: &mut Output,
        starts: &mut Vec<usize>,
    ) {
        match output {
            Output::Unified(text) => {
                text.append(&mut self.text);
                starts.append(&mut self.starts);
            }
            Output::Split(rows) => {
                viewer.append_rows(rows, std::mem::take(&mut self.sheet.rows), self.divider);
                starts.append(&mut self.sheet.starts);
            }
        }
    }
}

/// The logical rows so far and the row where each line of what `diff` printed shows first.
#[derive(Debug)]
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
    index > 0
        && separates(lines[index - 1].kind, lines[index].kind)
        && !header_pair(lines, index - 1)
}

fn separates(previous: Kind, next: Kind) -> bool {
    next == Kind::Header || (next == Kind::Other) != (previous == Kind::Other)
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
    prepared: &Prepared<'_>,
    colors: &DiffColors,
    locale: (&Formats, &TimeZone),
    out: &mut String,
    cancel: &CancellationToken,
) -> Option<()> {
    let Prepared {
        lines,
        texts,
        words,
        ..
    } = prepared;
    let mut index = 0;
    while let Some(line) = lines.get(index) {
        if cancel.is_cancelled() {
            return None;
        }
        if divider_before(lines, index) {
            // Insert a screen row, not a line that would shift the positions across views.
            out.push_str("\x1b[L");
        }
        if line.kind == Kind::Header {
            let end = index + if header_pair(lines, index) { 2 } else { 1 };
            let times = header_times(&lines[index..end], locale, colors);
            // The four cells of the sign change where a tab in a path stops.
            let paths: Vec<_> = lines[index..end]
                .iter()
                .map(|line| noc_text::file_text(line.header(), &mut 0))
                .collect();
            let widest = paths.iter().map(|s| noc_text::width(s)).max().unwrap_or(0);
            for (text, time) in paths.iter().zip(times) {
                let (sign, path) = text.split_at(HEADER_PREFIX);
                paint(out, colors.band, "\x1b[K");
                paint(out, colors.detail, sign);
                paint(out, colors.header, path);
                if let Some(time) = time {
                    out.extend(std::iter::repeat_n(' ', widest + 1 - noc_text::width(text)));
                    time.paint(|s, style| paint(out, style, s));
                }
                out.push('\n');
            }
            index = end;
            continue;
        }
        let tone = line.kind.paint();
        if let Some(fill) = tone.fill(colors) {
            paint(out, fill, "\x1b[K");
        }
        let text = &texts[index];
        paint_words(tone.with_words(colors), text, &words[index], |s, style| {
            paint(out, style, s);
        });
        out.push('\n');
        index += 1;
    }
    Some(())
}

struct HeaderTime {
    text: String,
    changed: Vec<Range<usize>>,
    styles: [Style; 2],
}

impl HeaderTime {
    fn paint(&self, push: impl FnMut(&str, Style)) {
        paint_words(self.styles, &self.text, &self.changed, push);
    }
}

/// Compare the displayed parts, so neither the original offsets nor fractions count.
fn header_times(
    headers: &[Line<'_>],
    locale: (&Formats, &TimeZone),
    colors: &DiffColors,
) -> [Option<HeaderTime>; 2] {
    let changed = [colors.removed_word, colors.added_word];
    let mut times = [0, 1].map(|side| {
        Some(HeaderTime {
            text: headers.get(side)?.time_text(locale)?,
            changed: Vec::new(),
            styles: [colors.detail, changed[side]],
        })
    });
    if let [Some(old), Some(new)] = &mut times
        && old.text != new.text
    {
        [old.changed, new.changed] = parts_changed(&old.text, &new.text);
    }
    times
}

impl<'a> Line<'a> {
    fn header(self) -> &'a [u8] {
        &self.raw[..self.header_tab().unwrap_or(self.raw.len())]
    }

    fn header_tab(self) -> Option<usize> {
        // GNU's `diff` quotes a path with a tab in it, so the last tab starts the time.
        // shortcut: check the time's shape if a diff prints undated paths with unquoted tabs.
        if self.kind != Kind::Header {
            return None;
        }
        self.raw.iter().rposition(|&byte| byte == b'\t')
    }

    /// GNU's offset gives an instant in `tz`; Apple's time has no offset to convert.
    fn time_text(self, (formats, tz): (&Formats, &TimeZone)) -> Option<String> {
        let printed = noc_text::file_text(&self.raw[self.header_tab()? + 1..], &mut 0);
        let zoned = BrokenDownTime::parse("%Y-%m-%d %H:%M:%S%.f %z", &printed)
            .and_then(|time| time.to_timestamp())
            .map(|stamp| stamp.to_zoned_datetime(tz.clone()).datetime());
        let civil = zoned
            .or_else(|_| BrokenDownTime::parse("%Y-%m-%d %H:%M:%S%.f", &printed)?.to_datetime());
        Some(civil.map_or_else(|_| printed, |at| formats.date_time_seconds(at)))
    }
}

/// Compare parts by position: matching words could pair a day with an hour. Separate digits
/// from letters so that `14日` is two parts.
fn parts_changed(old: &str, new: &str) -> [Vec<Range<usize>>; 2] {
    let texts = [old, new];
    let words = texts.map(|text| {
        runs(text, |g| {
            if g.starts_with(char::is_numeric) {
                1
            } else if g.starts_with(char::is_alphabetic) {
                2
            } else if g.starts_with(char::is_whitespace) {
                3
            } else {
                0
            }
        })
    });
    [0, 1].map(|side| {
        let (theirs, text) = (&words[1 - side], texts[1 - side]);
        words[side]
            .iter()
            .enumerate()
            .filter(|&(at, word)| {
                theirs
                    .get(at)
                    .is_none_or(|other| texts[side][word.clone()] != text[other.clone()])
            })
            .map(|(_, word)| word.clone())
            .collect()
    })
}

/// Make the text safe before coloring it. File times have their own style in both layouts.
fn shown(lines: &[Line<'_>], tabs: &mut Tabs, cancel: &CancellationToken) -> Option<Vec<String>> {
    lines
        .iter()
        .enumerate()
        .map(|(index, line)| {
            if cancel.is_cancelled() {
                return None;
            }
            let raw = match line.kind {
                Kind::Header => &line.header()[HEADER_PREFIX..],
                Kind::Context(..) | Kind::Removed(_) | Kind::Added(_) => {
                    line.raw.get(1..).unwrap_or_default()
                }
                _ => line.raw,
            };
            Some(noc_text::file_text_with_tabs(raw, &mut 0, |tab| {
                if matches!(line.kind, Kind::Removed(_) | Kind::Added(_)) {
                    tabs.entry(index).or_default().push(tab);
                }
            }))
        })
        .collect()
}
