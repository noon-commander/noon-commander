//! What `diff -r -u` printed, as `f d` shows it (ADR 0175): one below the other, as `diff`
//! printed it, or side by side, what was taken out on the left and what was put in on the right,
//! each line with its number, the times of the files under their paths; in the colors of the
//! theme, the words that changed in a line apart, as SGR sequences that the viewer reads.

use std::cmp::Reverse;
use std::fmt::Write as _;
use std::ops::Range;
use std::os::unix::ffi::OsStrExt as _;
use std::path::PathBuf;

use jiff::fmt::strtime::BrokenDownTime;
use jiff::tz::TimeZone;
use noc_locale::Formats;
use ratatui::backend::IntoCrossterm as _;
use ratatui::style::Style;
use tokio_util::sync::CancellationToken;
use unicode_segmentation::UnicodeSegmentation as _;

use super::cells;
use super::glyphs;
use super::theme::DiffColors;

/// The cells between the two sides: the line between columns, a blank on either side of it.
const SEPARATOR: usize = 3;

/// The cells of `--- ` and `+++ ` in front of the paths of the files, which their times stand
/// under side by side.
const HEADER_MARK: usize = 4;

/// Most pairs of words that the words of two lines are compared by, between what they start and
/// end with alike: 16,384, as 128 words of each. Past it, the two show no words apart, as lines
/// of a minified file, which would take long.
const MOST_PAIRS: usize = 1 << 14;

/// Most pairs of words that all the lines of a comparison are compared by: past it, the rest
/// show no words apart, so that a large comparison shows soon.
const MOST_WORK: usize = 1 << 24;

/// Directory prefixes of the two arguments of a local `diff` with copies, and what to show
/// instead, such as `web:` for `diff-123-4-web/` or nothing for `/srv/`.
#[derive(Debug)]
pub(crate) struct CopyNames {
    pub(crate) printed: [PathBuf; 2],
    pub(crate) shown: [String; 2],
}

impl CopyNames {
    /// Name the originals once, before the first layout. A file may itself contain a diff,
    /// including the very same paths as the headers.
    pub(crate) fn original(&self, unified: &[u8], cancel: &CancellationToken) -> Option<Vec<u8>> {
        let mut out = Vec::with_capacity(unified.len());
        for (kind, line) in classified(unified) {
            if cancel.is_cancelled() {
                return None;
            }
            if matches!(kind, Kind::Header | Kind::Other) {
                self.write(&mut out, line);
            } else {
                out.extend_from_slice(line);
            }
        }
        Some(out)
    }

    pub(crate) fn diagnostic(&self, text: &mut String) {
        let mut out = Vec::new();
        self.write(&mut out, text.as_bytes());
        *text = String::from_utf8_lossy(&out).into_owned();
    }

    /// Match each prefix at most once, at the beginning of a path. A message may name both
    /// sides, in either order and in any language. `/` can be a prefix of the longer one.
    fn write(&self, out: &mut Vec<u8>, line: &[u8]) {
        let mut prefixes = self.printed.each_ref().map(|p| p.as_os_str().as_bytes());
        let mut start = 0;
        for at in 0..line.len() {
            if at < start || at > 0 && !matches!(line[at - 1], b' ' | b'\t' | b'"' | b'\'') {
                continue;
            }
            let Some(side) = (0..2)
                .filter(|&i| !prefixes[i].is_empty() && line[at..].starts_with(prefixes[i]))
                .max_by_key(|&i| prefixes[i].len())
            else {
                continue;
            };
            out.extend_from_slice(&line[start..at]);
            out.extend_from_slice(self.shown[side].as_bytes());
            start = at + prefixes[side].len();
            prefixes[side] = &[];
        }
        out.extend_from_slice(&line[start..]);
    }
}

/// `unified`, what `diff -r -u` printed, as `f d` shows it: where `split`, side by side in lines
/// `width` cells wide, with numbers and the times of the files in `formats`, those times in `tz`,
/// after a clock where `icons`; else as it is. In `colors`, its escape sequences and those of the
/// files made safe. Beside it, the line of the layout where each line of `diff` shows first
/// ([`line_at`]). Nothing once `cancel` stops it.
pub(crate) fn lay_out(
    unified: &[u8],
    (width, split, icons): (u16, bool, bool),
    (formats, tz): (&Formats, &TimeZone),
    colors: &DiffColors,
    cancel: &CancellationToken,
) -> Option<(Vec<u8>, Vec<usize>)> {
    if unified.is_empty() {
        return Some((Vec::new(), Vec::new()));
    }
    let (lines, largest) = read(unified);
    let mut sheet = Sheet {
        text: String::with_capacity(unified.len() * 2),
        rows: 0,
        starts: (0..lines.len()).collect(),
    };
    if split {
        let numbers = cells::width(&formats.integer(largest));
        beside(
            &lines,
            (usize::from(width), numbers, icons),
            (formats, tz, colors),
            &mut sheet,
            cancel,
        )?;
    } else {
        below(&lines, colors, &mut sheet.text, cancel)?;
    }
    Some((sheet.text.into_bytes(), sheet.starts))
}

/// The line of what `diff` printed on the line `row` of a layout where its lines start at
/// `starts`: of those that start there or before, the one that starts last; the first of them
/// where several start on one row, as a line taken out beside the one put in.
pub(crate) fn line_at(starts: &[usize], row: usize) -> Option<usize> {
    starts
        .iter()
        .enumerate()
        .filter(|&(_, &start)| start <= row)
        .max_by_key(|&(line, &start)| (start, Reverse(line)))
        .map(|(line, _)| line)
}

/// The text laid out so far, how many rows it has, and the row where each line of what `diff`
/// printed shows first.
struct Sheet {
    text: String,
    rows: usize,
    starts: Vec<usize>,
}

/// What a run of text is, which gives its color.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Paint {
    Plain,
    /// `---` and `+++`, which name the two files, and what `diff` says of files, such as
    /// `Only in a: x` or `Binary files a and b differ`.
    Header,
    /// `@@`, where a hunk starts in each.
    Hunk,
    Removed,
    Added,
    /// The words that changed in a line taken out, or put in.
    RemovedWord,
    AddedWord,
    /// The number of a line in both, side by side.
    Number,
    /// The time of the file things were taken out of, and of the one they were put in, under
    /// their paths side by side: as quiet as the numbers, but the parts that differ.
    RemovedTime,
    AddedTime,
}

impl Paint {
    /// How it looks in `colors`: plain text in the viewer's own.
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

/// What a line of what `diff` printed is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Kind {
    /// Outside the hunks: what `diff` says of files, such as `Only in a: x`, in its language.
    Other,
    Header,
    Hunk,
    /// In a hunk, in both files, with its number in the old one and in the new.
    Context(u64, u64),
    /// Taken out, with its number in the old file.
    Removed(u64),
    /// Put in, with its number in the new file.
    Added(u64),
    /// `\ No newline at end of file`, of the line before.
    NoNewline,
}

/// A line of what `diff` printed, without its line feed, and what it is.
#[derive(Debug, Clone, Copy)]
struct Line<'a> {
    raw: &'a [u8],
    kind: Kind,
}

impl Line<'_> {
    /// The line as the viewer shows it, its mark too: made safe, tabs to their stops.
    fn text(&self) -> String {
        cells::file_text(self.raw, &mut 0)
    }

    /// Whether it is a line of a file in a hunk, after a mark of one byte.
    fn in_file(&self) -> bool {
        matches!(
            self.kind,
            Kind::Context(..) | Kind::Removed(_) | Kind::Added(_)
        )
    }

    /// The line as it shows in a column: a line of a file without its mark.
    fn in_column(&self) -> String {
        if self.in_file() {
            cells::file_text(self.raw.get(1..).unwrap_or_default(), &mut 0)
        } else {
            self.text()
        }
    }
}

/// Where a hunk is in each file: the number of its next line in the old one and in the new, and
/// how many lines of each are left.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
struct Hunk {
    old: u64,
    new: u64,
    old_left: u64,
    new_left: u64,
}

/// The hunk that `line` starts where it is `@@ -a,b +c,d @@`: `b` lines from line `a` of the old
/// file, and `d` from line `c` of the new; a count left out is 1.
fn hunk_start(line: &[u8]) -> Option<Hunk> {
    let rest = line.strip_prefix(b"@@ -")?;
    let end = rest.windows(3).position(|bytes| bytes == b" @@")?;
    let (old, new) = std::str::from_utf8(&rest[..end]).ok()?.split_once(" +")?;
    let range = |text: &str| -> Option<(u64, u64)> {
        let (start, count) = text.split_once(',').unwrap_or((text, "1"));
        Some((start.parse().ok()?, count.parse().ok()?))
    };
    let ((old, old_left), (new, new_left)) = (range(old)?, range(new)?);
    Some(Hunk {
        old,
        new,
        old_left,
        new_left,
    })
}

impl Hunk {
    /// The number of the next line of the old file, which it takes.
    fn take_old(&mut self) -> u64 {
        let number = self.old;
        (self.old, self.old_left) = (number.saturating_add(1), self.old_left - 1);
        number
    }

    /// The number of the next line of the new file, which it takes.
    fn take_new(&mut self) -> u64 {
        let number = self.new;
        (self.new, self.new_left) = (number.saturating_add(1), self.new_left - 1);
        number
    }
}

/// Each line as printed, including its line feed. A hunk ends after as many lines as its `@@`
/// counts, so that a line taken out that starts with `--` is no header.
fn classified(unified: &[u8]) -> impl Iterator<Item = (Kind, &[u8])> {
    let mut hunk = Hunk::default();
    let mut in_hunk = false;
    let lines = unified.split_inclusive(|&byte| byte == b'\n');
    lines.map(move |line| {
        let raw = line.strip_suffix(b"\n").unwrap_or(line);
        let kind = match raw.first() {
            Some(b' ') | None if hunk.old_left > 0 && hunk.new_left > 0 => {
                Kind::Context(hunk.take_old(), hunk.take_new())
            }
            Some(b'-') if hunk.old_left > 0 => Kind::Removed(hunk.take_old()),
            Some(b'+') if hunk.new_left > 0 => Kind::Added(hunk.take_new()),
            Some(b'\\') if in_hunk => Kind::NoNewline,
            _ => {
                let start = hunk_start(raw);
                hunk = start.unwrap_or_default();
                if start.is_some() {
                    Kind::Hunk
                } else if raw.starts_with(b"--- ") || raw.starts_with(b"+++ ") {
                    Kind::Header
                } else {
                    Kind::Other
                }
            }
        };
        in_hunk = matches!(
            kind,
            Kind::Context(..) | Kind::Removed(_) | Kind::Added(_) | Kind::NoNewline
        );
        (kind, line)
    })
}

/// The lines of `unified`, each with what it is, and the largest number of a line in a hunk.
/// A carriage return at the end of a line goes, as the viewer drops it, but from a line taken
/// out or put in, where it may be what changed. The command line `diff -r` repeats before the
/// `---` of each pair goes, as `---` and `+++` name the pair too.
fn read(unified: &[u8]) -> (Vec<Line<'_>>, u64) {
    let mut lines: Vec<Line<'_>> = Vec::new();
    let mut largest = 0;
    for (kind, line) in classified(unified) {
        let raw = line.strip_suffix(b"\n").unwrap_or(line);
        largest = match kind {
            Kind::Context(old, new) => largest.max(old).max(new),
            Kind::Removed(number) | Kind::Added(number) => largest.max(number),
            _ => largest,
        };
        let raw = match kind {
            Kind::Removed(_) | Kind::Added(_) => raw,
            _ => raw.strip_suffix(b"\r").unwrap_or(raw),
        };
        if kind == Kind::Header
            && raw.starts_with(b"--- ")
            && lines
                .last()
                .is_some_and(|last| last.kind == Kind::Other && last.raw.starts_with(b"diff "))
        {
            lines.pop();
        }
        lines.push(Line { raw, kind });
    }
    (lines, largest)
}

impl Kind {
    /// How a line of this kind looks.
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

/// Adds `lines` to `out` one below the other, in `colors`, and the words that changed; or
/// nothing more once `cancel` stops it.
fn below(
    lines: &[Line<'_>],
    colors: &DiffColors,
    out: &mut String,
    cancel: &CancellationToken,
) -> Option<()> {
    let texts = shown(lines, Line::text, cancel)?;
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

/// Each of `lines` as `show` makes it, or nothing once `cancel` stops it.
fn shown<'a>(
    lines: &[Line<'a>],
    show: fn(&Line<'a>) -> String,
    cancel: &CancellationToken,
) -> Option<Vec<String>> {
    lines
        .iter()
        .map(|line| (!cancel.is_cancelled()).then(|| show(line)))
        .collect()
}

/// The bytes of the words that changed in each line of `lines` taken out or put in, `texts` as
/// they show, by the line in its place on the other side of its change, as side by side shows
/// them; `skip` bytes of each, its mark, left out. None in the other lines; nothing at all once
/// `cancel` stops it.
fn changed_words(
    lines: &[Line<'_>],
    texts: &[String],
    skip: usize,
    cancel: &CancellationToken,
) -> Option<Vec<Vec<Range<usize>>>> {
    let mut words = vec![Vec::new(); lines.len()];
    let mut work = MOST_WORK;
    let mut change: [Vec<usize>; 2] = Default::default();
    let mut pair = |change: &mut [Vec<usize>; 2]| {
        for (&old, &new) in change[0].iter().zip(&change[1]) {
            let shift = |ranges: Vec<Range<usize>>| -> Vec<Range<usize>> {
                ranges
                    .into_iter()
                    .map(|range| range.start + skip..range.end + skip)
                    .collect()
            };
            let (old_text, new_text) = (&texts[old][skip..], &texts[new][skip..]);
            if let Some([taken, put]) = changed(old_text, new_text, &mut work) {
                (words[old], words[new]) = (shift(taken), shift(put));
            }
        }
        change.iter_mut().for_each(Vec::clear);
    };
    for (index, line) in lines.iter().enumerate() {
        if cancel.is_cancelled() {
            return None;
        }
        match line.kind {
            Kind::Removed(_) => {
                if !change[1].is_empty() {
                    pair(&mut change);
                }
                change[0].push(index);
            }
            Kind::Added(_) => change[1].push(index),
            Kind::NoNewline => {}
            _ => pair(&mut change),
        }
    }
    pair(&mut change);
    Some(words)
}

/// The bytes of the words of `old`, a line taken out, and of `new`, the one put in in its place,
/// that are not among the most words both have in the same order. None where they changed in
/// more than 60% of the bytes of both, lines too unlike to pair, or where the pairs of words to
/// compare are more than [`MOST_PAIRS`] or what is left of `work`, which they take.
///
/// shortcut: words are compared as they show, so a tab before a word that changed may show as
/// blanks that changed too; compare the bytes of the files if that turns out to matter.
fn changed(old: &str, new: &str, work: &mut usize) -> Option<[Vec<Range<usize>>; 2]> {
    let (olds, news) = (words(old), words(new));
    let same = |i: usize, j: usize| old[olds[i].clone()] == new[news[j].clone()];
    let shorter = olds.len().min(news.len());
    let start = (0..shorter).take_while(|&i| same(i, i)).count();
    let end = (0..shorter - start)
        .take_while(|&back| same(olds.len() - 1 - back, news.len() - 1 - back))
        .count();
    let [taken, put] = [olds.len(), news.len()].map(|words| words - start - end);
    let pairs = taken.saturating_mul(put);
    if pairs > MOST_PAIRS.min(*work) {
        return None;
    }
    *work -= pairs;
    // The longest run of words in both orders, of the words from `i` and from `j` between them.
    let row = put + 1;
    let mut longest = vec![0_u32; (taken + 1) * row];
    for i in (0..taken).rev() {
        for j in (0..put).rev() {
            longest[i * row + j] = if same(start + i, start + j) {
                longest[(i + 1) * row + j + 1] + 1
            } else {
                longest[(i + 1) * row + j].max(longest[i * row + j + 1])
            };
        }
    }
    let mut kept = [vec![true; olds.len()], vec![true; news.len()]];
    kept[0][start..start + taken].fill(false);
    kept[1][start..start + put].fill(false);
    let (mut i, mut j) = (0, 0);
    while i < taken && j < put {
        if same(start + i, start + j) {
            (kept[0][start + i], kept[1][start + j]) = (true, true);
            (i, j) = (i + 1, j + 1);
        } else if longest[(i + 1) * row + j] >= longest[i * row + j + 1] {
            i += 1;
        } else {
            j += 1;
        }
    }
    let changed = [(&olds, &kept[0]), (&news, &kept[1])].map(|(words, kept)| {
        let mut ranges: Vec<Range<usize>> = Vec::new();
        for (word, _) in words.iter().zip(kept).filter(|(_, kept)| !**kept) {
            match ranges.last_mut() {
                Some(last) if last.end == word.start => last.end = word.end,
                _ => ranges.push(word.clone()),
            }
        }
        ranges
    });
    let bytes: usize = changed.iter().flatten().map(ExactSizeIterator::len).sum();
    (bytes * 10 <= (old.len() + new.len()) * 6).then_some(changed)
}

/// The words of `text` by their bytes, which cover it: runs of letters, digits, and `_`, runs
/// of blanks, and each other character alone; by graphemes, so that an accent stays with its
/// letter, which a run of its own would draw apart.
fn words(text: &str) -> Vec<Range<usize>> {
    runs(text, |c| {
        if c.is_alphanumeric() || c == '_' {
            1
        } else if c.is_whitespace() {
            2
        } else {
            0
        }
    })
}

/// The bytes of the runs of `text`, which cover it: graphemes whose first characters `class`
/// puts in the same class together, but those of class 0, each alone.
fn runs(text: &str, class: fn(char) -> u8) -> Vec<Range<usize>> {
    let class = |grapheme: &str| grapheme.chars().next().map_or(0, class);
    let mut words: Vec<Range<usize>> = Vec::new();
    let mut last = 0;
    for (at, grapheme) in text.grapheme_indices(true) {
        let next = class(grapheme);
        match words.last_mut() {
            Some(word) if next != 0 && next == last => word.end = at + grapheme.len(),
            _ => words.push(at..at + grapheme.len()),
        }
        last = next;
    }
    words
}

/// A line on one side: which of `diff` it is, its number, if it has one, or a mark in its place,
/// as the clock of a time, its text, the bytes of the words that changed in it, and how it looks.
#[derive(Debug, Clone, Copy)]
struct Cell<'a> {
    line: usize,
    number: Option<u64>,
    mark: Option<char>,
    text: &'a str,
    words: &'a [Range<usize>],
    paint: Paint,
}

/// How the rows side by side are laid out: the cells of each side, and of the numbers in front
/// of the lines of a hunk, a blank after them; and how the numbers and the times of the files are
/// written, those times in `tz`, after a clock where `icons`, and in what colors all is.
#[derive(Debug, Clone, Copy)]
struct Columns<'a> {
    sides: [usize; 2],
    gutter: usize,
    formats: &'a Formats,
    tz: &'a TimeZone,
    icons: bool,
    colors: &'a DiffColors,
}

/// Adds `lines` to `out` side by side, in rows `width` cells wide, the numbers of their lines
/// `numbers` cells wide: the lines that were taken out on the left beside those put in on the
/// right, as many rows as the longer side has, the lines in both on both, each wrapped in its
/// column; what is not of a hunk across the whole row, but `---` beside `+++`, their times below
/// them, after a clock where `icons`. Nothing more once `cancel` stops it.
fn beside(
    lines: &[Line<'_>],
    (width, numbers, icons): (usize, usize, bool),
    (formats, tz, colors): (&Formats, &TimeZone, &DiffColors),
    out: &mut Sheet,
    cancel: &CancellationToken,
) -> Option<()> {
    let room = width.saturating_sub(SEPARATOR);
    let sides = [room / 2, room - room / 2];
    let columns = Columns {
        sides,
        // No numbers where they would leave no room for the text.
        gutter: if numbers + 1 < sides[0] {
            numbers + 1
        } else {
            0
        },
        formats,
        tz,
        icons,
        colors,
    };
    let texts = shown(lines, Line::in_column, cancel)?;
    let words = changed_words(lines, &texts, 0, cancel)?;
    let cell = |index: usize, number, paint| Cell {
        line: index,
        number,
        mark: None,
        text: &texts[index],
        words: &words[index],
        paint,
    };
    let mut change: [Vec<Cell<'_>>; 2] = Default::default();
    let mut before = Kind::Other;
    let mut index = 0;
    while let Some(line) = lines.get(index) {
        if cancel.is_cancelled() {
            return None;
        }
        match line.kind {
            Kind::Removed(number) => {
                if !change[1].is_empty() {
                    flush(&mut change, &columns, out);
                }
                change[0].push(cell(index, Some(number), Paint::Removed));
            }
            Kind::Added(number) => change[1].push(cell(index, Some(number), Paint::Added)),
            Kind::NoNewline => {
                let note = cell(index, None, Paint::Plain);
                match before {
                    Kind::Removed(_) => change[0].push(note),
                    Kind::Added(_) => change[1].push(note),
                    _ => row([Some(&note), Some(&note)], &columns, out),
                }
            }
            Kind::Context(old, new) => {
                flush(&mut change, &columns, out);
                let [old, new] = [old, new].map(|number| cell(index, Some(number), Paint::Plain));
                row([Some(&old), Some(&new)], &columns, out);
            }
            Kind::Header
                if line.raw.starts_with(b"---")
                    && lines.get(index + 1).is_some_and(|next| {
                        next.kind == Kind::Header && next.raw.starts_with(b"+++")
                    }) =>
            {
                flush(&mut change, &columns, out);
                headers(index, [line.raw, lines[index + 1].raw], &columns, out);
                index += 1;
            }
            Kind::Header | Kind::Hunk | Kind::Other => {
                flush(&mut change, &columns, out);
                out.starts[index] = out.rows;
                paint(
                    &mut out.text,
                    line.kind.paint().style(colors),
                    &texts[index],
                );
                out.text.push('\n');
                out.rows += 1;
            }
        }
        if line.kind != Kind::NoNewline {
            before = line.kind;
        }
        index += 1;
    }
    flush(&mut change, &columns, out);
    Some(())
}

/// Adds the lines taken out and put in of a change to `out`, each beside the one in its place
/// on the other side, and empties them.
fn flush(change: &mut [Vec<Cell<'_>>; 2], columns: &Columns<'_>, out: &mut Sheet) {
    for index in 0..change[0].len().max(change[1].len()) {
        row([change[0].get(index), change[1].get(index)], columns, out);
    }
    change.iter_mut().for_each(Vec::clear);
}

/// Adds `---` and `+++`, the lines `raw` of what `diff` printed from `line` on, beside each other
/// to `out`: their paths, and on the rows below, under the paths, the times `diff` printed after
/// them, if any, with icons a clock under the last `-` of `---`, each part that differs from the
/// one in its place on the other side apart.
fn headers(line: usize, raw: [&[u8]; 2], columns: &Columns<'_>, out: &mut Sheet) {
    // GNU's `diff` quotes a path with a tab in it, so the last tab starts the time.
    // shortcut: a path with a tab that `diff` prints neither quoted nor dated shows past its last
    // tab as a time; check the shape of the time if such a `diff` turns up.
    let parts = raw.map(|raw| match raw.iter().rposition(|&byte| byte == b'\t') {
        Some(tab) => (&raw[..tab], Some(&raw[tab + 1..])),
        None => (raw, None),
    });
    let paths = parts.map(|(path, _)| cells::file_text(path, &mut 0));
    let [old, new] = [0, 1].map(|side| Cell {
        line: line + side,
        number: None,
        mark: None,
        text: &paths[side],
        words: &[],
        paint: Paint::Header,
    });
    let across = Columns {
        gutter: 0,
        ..*columns
    };
    row([Some(&old), Some(&new)], &across, out);
    let times = parts.map(|(_, time)| {
        let printed = cells::file_text(time?, &mut 0);
        Some(time_text(&printed, (columns.formats, columns.tz)))
    });
    let words = match &times {
        [Some(old), Some(new)] => parts_changed(old, new),
        _ => Default::default(),
    };
    let [old, new] = [(0, Paint::RemovedTime), (1, Paint::AddedTime)].map(|(side, paint)| {
        times[side].as_deref().map(|text| Cell {
            line: line + side,
            number: None,
            mark: columns.icons.then_some(glyphs::CLOCK),
            text,
            words: &words[side],
            paint,
        })
    });
    let under = Columns {
        // Under the paths, the clock as a number under the last `-`, but where that would leave
        // no room for the time.
        gutter: if HEADER_MARK < columns.sides[0] {
            HEADER_MARK
        } else {
            0
        },
        ..*columns
    };
    put([old.as_ref(), new.as_ref()], &under, out);
}

/// `printed`, the time `diff` printed after the path of a file, in `formats` to the second: in
/// `tz` where it has an offset, as GNU's has, else as printed, as Apple's; as it is where it is
/// no such time.
fn time_text(printed: &str, (formats, tz): (&Formats, &TimeZone)) -> String {
    let zoned = BrokenDownTime::parse("%Y-%m-%d %H:%M:%S%.f %z", printed)
        .and_then(|time| time.to_timestamp())
        .map(|stamp| stamp.to_zoned_datetime(tz.clone()).datetime());
    let civil =
        zoned.or_else(|_| BrokenDownTime::parse("%Y-%m-%d %H:%M:%S%.f", printed)?.to_datetime());
    civil.map_or_else(|_| printed.to_owned(), |at| formats.date_time_seconds(at))
}

/// The bytes of the parts of `old` and `new`, two times written alike, that differ from the part
/// in the same place in the other, as a minute from a minute: by their places, not as the words
/// of lines are paired, which could pair the day of one with the hour of the other. Parts are
/// runs of digits, of letters, and of blanks, and each other character alone, so that `14日`
/// is two.
fn parts_changed(old: &str, new: &str) -> [Vec<Range<usize>>; 2] {
    let texts = [old, new];
    let words = texts.map(|text| {
        runs(text, |c| {
            if c.is_numeric() {
                1
            } else if c.is_alphabetic() {
                2
            } else if c.is_whitespace() {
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

/// Adds a line of each side, or none, beside each other to `out`, in as many rows as the
/// longer one wraps to in its column, where both start; blanks at the end of a row go.
fn row(cells: [Option<&Cell<'_>>; 2], columns: &Columns<'_>, out: &mut Sheet) {
    for cell in cells.into_iter().flatten() {
        out.starts[cell.line] = out.rows;
    }
    put(cells, columns, out);
}

/// Adds the rows of [`row`] to `out`, which start no line of `diff`.
fn put(cells: [Option<&Cell<'_>>; 2], columns: &Columns<'_>, out: &mut Sheet) {
    let [left, right] = [0, 1].map(|index| side(cells[index], columns.sides[index], columns));
    let blank = " ".repeat(columns.sides[0]);
    let text = &mut out.text;
    for index in 0..left.len().max(right.len()) {
        let start = text.len();
        text.push_str(left.get(index).unwrap_or(&blank));
        text.push(' ');
        text.push(glyphs::COLUMN);
        text.push(' ');
        if let Some(right) = right.get(index) {
            text.push_str(right);
        }
        let end = start + text[start..].trim_end_matches(' ').len();
        text.truncate(end);
        text.push('\n');
        out.rows += 1;
    }
}

/// The rows of `cell` in a column `width` cells wide, broken after a blank where one fits: in
/// front of the first, its number or its mark, in front of the others blanks; each row padded to
/// the width.
fn side(cell: Option<&Cell<'_>>, width: usize, columns: &Columns<'_>) -> Vec<String> {
    let Some(cell) = cell else {
        return Vec::new();
    };
    let text_width = width.saturating_sub(columns.gutter).max(1);
    let number = cell
        .number
        .map(|number| columns.formats.integer(number))
        .or_else(|| cell.mark.map(String::from))
        .unwrap_or_default();
    let number_style = match cell.paint {
        Paint::Removed | Paint::Added => cell.paint,
        _ => Paint::Number,
    }
    .style(columns.colors);
    let mut rows = Vec::new();
    let mut start = 0;
    for chunk in cells::chop(cell.text, text_width, Some(' ')) {
        let mut row = String::new();
        if columns.gutter > 0 {
            let shown = if rows.is_empty() { number.as_str() } else { "" };
            let room = columns.gutter - 1;
            row.push_str(&" ".repeat(room.saturating_sub(cells::width(shown))));
            paint(&mut row, number_style, shown);
            row.push(' ');
        }
        let styles = cell.paint.with_words(columns.colors);
        paint_words(&mut row, styles, &chunk, (start, cell.words));
        row.push_str(&" ".repeat(text_width.saturating_sub(cells::width(&chunk))));
        start += chunk.len();
        rows.push(row);
    }
    rows
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tui::theme::Theme;

    /// What `lay_out` makes of `unified`, in ISO formats and the colors of the terminal theme:
    /// each SGR sequence as `<…>`, a color of the palette as `<fgN>`, the ends of both as `</>`.
    fn laid_out(unified: &str, width: u16, split: bool) -> String {
        readable(laid(unified, width, split).0)
    }

    /// What `lay_out` makes of `unified`, in ISO formats, UTC, and the colors of the terminal
    /// theme, without icons, and the row where each line of `diff` starts.
    fn laid(unified: &str, width: u16, split: bool) -> (Vec<u8>, Vec<usize>) {
        laid_with(unified, (width, split, false))
    }

    /// [`laid`], with icons where `icons`.
    fn laid_with(unified: &str, (width, split, icons): (u16, bool, bool)) -> (Vec<u8>, Vec<usize>) {
        let colors = Theme::terminal().diff;
        let cancel = CancellationToken::new();
        let formats = Formats::iso();
        lay_out(
            unified.as_bytes(),
            (width, split, icons),
            (&formats, &TimeZone::UTC),
            &colors,
            &cancel,
        )
        .unwrap()
    }

    /// The bytes of `laid`, its escape sequences as [`laid_out`] writes them.
    fn readable(bytes: Vec<u8>) -> String {
        String::from_utf8(bytes)
            .unwrap()
            .replace("\x1b[0m", "</>")
            .replace("\x1b[39m", "</>")
            .replace("\x1b[38;5;", "<fg")
            .replace("\x1b[", "<")
    }

    const TWO_FILES: &str = "\
diff -r -u a/f b/f
--- a/f\t2026-12-14 09:18:43.018000000 +0300
+++ b/f\t2026-12-15 09:21:43.524000000 +0300
@@ -1,3 +1,4 @@
 one
-two
+2
 three
+four
Only in a: g
";

    #[test]
    fn copies_show_their_original_names_but_the_same_paths_in_a_file_stay_as_written() {
        let names = CopyNames {
            printed: ["diff-1-2-web/".into(), "diff-1-3-db/".into()],
            shown: ["web:".into(), "db:".into()],
        };
        let printed = b"--- \"diff-1-2-web/src/a b\"\tdate\n+++ diff-1-3-db/src/b\tdate\n\
            @@ -1,2 +1,2 @@\n --- diff-1-2-web/src/a\n--- diff-1-2-web/src/a\r\n\
            +++ diff-1-3-db/src/b\nOnly in diff-1-3-db/src: x\n\
            Binary files diff-1-2-web/src/x and diff-1-3-db/src/x differ\n\
            Only in diff-1-2-web/src/diff-1-2-web/y: \xff";
        let expected = b"--- \"web:src/a b\"\tdate\n+++ db:src/b\tdate\n\
            @@ -1,2 +1,2 @@\n --- diff-1-2-web/src/a\n--- diff-1-2-web/src/a\r\n\
            +++ diff-1-3-db/src/b\nOnly in db:src: x\n\
            Binary files web:src/x and db:src/x differ\nOnly in web:src/diff-1-2-web/y: \xff";
        let cancel = CancellationToken::new();
        assert_eq!(names.original(printed, &cancel).unwrap(), expected);
        cancel.cancel();
        assert_eq!(names.original(printed, &cancel), None);
    }

    #[test]
    fn a_local_directory_and_a_copy_show_by_name_in_messages_in_any_language() {
        let names = CopyNames {
            printed: ["/".into(), "/run/noc/diff-1-2-web/".into()],
            shown: [String::new(), "web:".into()],
        };
        let mut message = "Только в /run/noc/diff-1-2-web/src: a".to_owned();
        names.diagnostic(&mut message);
        assert_eq!(message, "Только в web:src: a");
        let mut message = "diff: '/a b' and '/run/noc/diff-1-2-web/a b'".to_owned();
        names.diagnostic(&mut message);
        assert_eq!(message, "diff: 'a b' and 'web:a b'");
    }

    #[test]
    fn one_below_the_other_it_is_as_diff_printed_it_in_its_colors_but_its_command_lines() {
        assert_eq!(
            laid_out(TWO_FILES, 40, false),
            "\
<1m--- a/f 2026-12-14 09:18:43.018000000 +0300</>
<1m+++ b/f 2026-12-15 09:21:43.524000000 +0300</>
<fg6m@@ -1,3 +1,4 @@</>
 one
<fg1m-two</>
<fg2m+2</>
 three
<fg2m+four</>
<1mOnly in a: g</>
"
        );
        assert_eq!(laid("", 40, true), (Vec::new(), Vec::new()));
        assert_eq!(
            laid_out("diff -r -u a/x b/x\nOnly in a: y\n", 40, false),
            "<1mdiff -r -u a/x b/x</>\n<1mOnly in a: y</>\n",
            "only before ---"
        );
    }

    #[test]
    fn what_diff_says_of_files_is_in_the_color_of_headers_in_any_language() {
        let said = "Binary files a/x and b/x differ\nТолько в a: g\n";
        let expected = "<1mBinary files a/x and b/x differ</>\n<1mТолько в a: g</>\n";
        assert_eq!(laid_out(said, 40, false), expected);
        assert_eq!(laid_out(said, 40, true), expected);
    }

    #[test]
    fn side_by_side_what_was_taken_out_is_beside_what_was_put_in_with_numbers() {
        assert_eq!(
            laid_out(TWO_FILES, 30, true),
            "\
<1m--- a/f</>       │ <1m+++ b/f</>
    <2m2026-12-</><fg1m<7m1</> │     <2m2026-12-</><fg2m<7m15</>
    <fg1m<7m4</><2m </>        │     <2m 06:</><fg2m<7m21</><2m:43</>
    <2m06:</><fg1m<7m18</><2m:43</>  │
<fg6m@@ -1,3 +1,4 @@</>
<2m1</> one         │ <2m1</> one
<fg1m2</> <fg1mtwo</>         │ <fg2m2</> <fg2m2</>
<2m3</> three       │ <2m3</> three
              │ <fg2m4</> <fg2mfour</>
<1mOnly in a: g</>
"
        );
    }

    #[test]
    fn side_by_side_the_times_stand_under_the_paths_to_the_second_and_differ_by_their_parts() {
        let headers =
            |old: &str, new: &str| laid_out(&format!("--- a\t{old}\n+++ b\t{new}\n"), 60, true);
        let paths = format!("<1m--- a</>{}│ <1m+++ b</>\n", " ".repeat(24));
        assert_eq!(
            headers(
                "2026-12-14 09:18:43.018000000 +0300",
                "2026-12-14 06:18:43.900000000 +0000"
            ),
            format!("{paths}    <2m2026-12-14 06:18:43</>      │     <2m2026-12-14 06:18:43</>\n"),
            "GNU's, in the zone here"
        );
        assert_eq!(
            headers("2026-12-14 09:18:43", "2026-12-15 14:02:07"),
            format!(
                "{paths}    <2m2026-12-</><fg1m<7m14</><2m </><fg1m<7m09</><2m:</><fg1m<7m18</>\
                 <2m:</><fg1m<7m43</>      │     <2m2026-12-</><fg2m<7m15</><2m </>\
                 <fg2m<7m14</><2m:</><fg2m<7m02</><2m:</><fg2m<7m07</>\n"
            ),
            "Apple's, as printed, each part beside the one in its place"
        );
        assert_eq!(
            headers("Mon Dec 14 09:18:43 2026", "Tue Dec 15 09:18:43 2026"),
            format!(
                "{paths}    <fg1m<7mMon</><2m Dec </><fg1m<7m14</><2m 09:18:43 2026</> │     \
                 <fg2m<7mTue</><2m Dec </><fg2m<7m15</><2m 09:18:43 2026</>\n"
            ),
            "another, as it is"
        );
        assert_eq!(
            laid_out("--- a\n+++ b\n", 60, true),
            paths,
            "BusyBox's, none"
        );
        assert_eq!(
            laid_out("--- a\n+++ b\n", 60, false),
            "<1m--- a</>\n<1m+++ b</>\n"
        );
    }

    #[test]
    fn the_parts_of_times_are_digits_apart_from_letters_in_their_places() {
        let changed = |old, new| {
            parts_changed(old, new).map(|ranges| {
                ranges
                    .iter()
                    .map(|range| (range.start, range.end))
                    .collect::<Vec<_>>()
            })
        };
        assert_eq!(
            changed("26年12月14日", "26年12月15日"),
            [vec![(10, 12)], vec![(10, 12)]],
            "the day alone"
        );
        assert_eq!(
            changed("9:05:07 AM", "11:05:07 PM"),
            [vec![(0, 1), (8, 10)], vec![(0, 2), (9, 11)]]
        );
        assert_eq!(
            changed("1 2", "1"),
            [vec![(1, 2), (2, 3)], vec![]],
            "past the other"
        );
    }

    #[test]
    fn with_icons_a_clock_stands_under_the_last_dash_and_the_time_under_the_path() {
        let unified = "--- a\t2026-12-14 09:18:43\n+++ b\t2026-12-14 09:18:43\n";
        let time = format!("  <2m{}</> <2m2026-12-14 09:18:43</>", glyphs::CLOCK);
        let with = readable(laid_with(unified, (60, true, true)).0);
        assert_eq!(
            with.lines().nth(1).unwrap(),
            format!("{time}      │ {time}"),
            "{with}"
        );
        let narrow = readable(laid_with(unified, (30, true, true)).0);
        let rows: Vec<_> = narrow.lines().skip(1).collect();
        assert!(
            rows[0].starts_with(&format!("  <2m{}</> <2m2026-12-", glyphs::CLOCK))
                && rows[1].starts_with("    <"),
            "wrapped, still under the path: {narrow}"
        );
        let without = readable(laid_with(unified, (60, false, true)).0);
        assert!(!without.contains(glyphs::CLOCK), "{without}");
    }

    #[test]
    fn each_line_of_diff_starts_on_a_row_that_tells_where_it_is_the_other_way() {
        let (_, below) = laid(TWO_FILES, 30, false);
        assert_eq!(below, (0..9).collect::<Vec<_>>());
        let (_, beside) = laid(TWO_FILES, 56, true);
        assert_eq!(beside, [0, 0, 2, 3, 4, 4, 5, 6, 7]);
        assert_eq!(line_at(&beside, 1), Some(0), "the times under the paths");
        let (_, narrow) = laid(TWO_FILES, 30, true);
        assert_eq!(narrow[..3], [0, 0, 4], "the times wrapped");
        assert_eq!(line_at(&beside, 4), Some(4), "-two, not +2 beside it");
        assert_eq!(line_at(&beside, 6), Some(7));
        assert_eq!(beside[line_at(&below, 5).unwrap()], 4, "+2 beside -two");
        let wrapped = "@@ -1,2 +1,2 @@\n-同 同 同 旧旧旧旧旧\n+同 同 同 新新新新新\n x\n";
        let (_, starts) = laid(wrapped, 25, true);
        assert_eq!(starts, [0, 1, 1, 4]);
        assert_eq!(line_at(&starts, 3), Some(1), "a row the line wrapped to");
        assert_eq!(line_at(&[], 0), None);
    }

    #[test]
    fn a_layout_that_is_stopped_gives_nothing() {
        let cancel = CancellationToken::new();
        cancel.cancel();
        let colors = Theme::terminal().diff;
        for split in [false, true] {
            let laid = lay_out(
                TWO_FILES.as_bytes(),
                (30, split, false),
                (&Formats::iso(), &TimeZone::UTC),
                &colors,
                &cancel,
            );
            assert_eq!(laid, None, "split: {split}");
        }
    }

    #[test]
    fn a_hunk_ends_where_its_counts_say_so_that_a_line_like_a_header_stays_in_it() {
        let unified = "\
--- a\n+++ b\n@@ -1,2 +1 @@\n---x\n-\\y\n\\ No newline at end of file\n+++z\n";
        let (lines, largest) = read(unified.as_bytes());
        let kinds: Vec<_> = lines.iter().map(|line| line.kind).collect();
        assert_eq!(
            kinds,
            [
                Kind::Header,
                Kind::Header,
                Kind::Hunk,
                Kind::Removed(1),
                Kind::Removed(2),
                Kind::NoNewline,
                Kind::Added(1),
            ]
        );
        assert_eq!(largest, 2);
        let after = read(b"@@ -0,0 +1 @@\n+a\n+b\n\\ x\n").0;
        assert_eq!(after[2].kind, Kind::Other, "past its counts");
        assert_eq!(after[3].kind, Kind::Other);
        assert_eq!(
            read(b"@@ -1 +1 @@ f()\n a\r\n").0[1].kind,
            Kind::Context(1, 1)
        );
        assert_eq!(read(b"@@ -x +1 @@\n-a\n").0[0].kind, Kind::Other);
        let (huge, largest) = read(b"@@ -18446744073709551615,2 +1,0 @@\n-x\n-y\n");
        assert_eq!((huge[2].kind, largest), (Kind::Removed(u64::MAX), u64::MAX));
    }

    #[test]
    fn a_carriage_return_stays_only_where_it_may_be_what_changed() {
        let raws: Vec<_> = read(b"@@ -1,2 +1,2 @@\r\n a\r\n-b\r\n+b\n")
            .0
            .iter()
            .map(|line| line.raw)
            .collect();
        assert_eq!(raws, [&b"@@ -1,2 +1,2 @@"[..], b" a", b"-b\r", b"+b"]);
        assert_eq!(
            laid_out("@@ -1 +1 @@\n-b\r\n+b\n", 20, false),
            "<fg6m@@ -1 +1 @@</>\n<fg1m-b</><fg1m<7m\u{fffd}</>\n<fg2m+b</>\n"
        );
    }

    #[test]
    fn the_words_that_changed_are_those_not_in_both_in_the_same_order() {
        let changed = |old, new| {
            changed(old, new, &mut { MOST_WORK }).map(|sides| {
                sides.map(|ranges| {
                    ranges
                        .iter()
                        .map(|range| (range.start, range.end))
                        .collect::<Vec<_>>()
                })
            })
        };
        assert_eq!(
            changed("let x = 1;", "let y = 1;"),
            Some([vec![(4, 5)], vec![(4, 5)]])
        );
        assert_eq!(
            changed("f(a, b)", "f(c, b, d)"),
            Some([vec![(2, 3)], vec![(2, 3), (6, 9)]])
        );
        assert_eq!(changed("same", "same"), Some([vec![], vec![]]));
        assert_eq!(changed("x = 1", "return y;"), None, "too unlike");
        let long = "a ".repeat(600);
        assert_eq!(changed(&format!("x{long}"), &format!("y{long}z")), None);
        assert_eq!(words("ab_1  +=\u{4e2d}文"), [0..4, 4..6, 6..7, 7..8, 8..14]);
        assert_eq!(words("e\u{301}+\u{301}"), [0..3, 3..6], "accents stay");
        let mut work = 1;
        assert!(changed_at("x 1 y", "x 2 y", &mut work));
        assert_eq!(work, 0, "taken");
        assert!(!changed_at("x 1 y", "x 2 y", &mut work), "none left");
    }

    /// Whether `changed` tells the words apart with `work` left.
    fn changed_at(old: &str, new: &str, work: &mut usize) -> bool {
        changed(old, new, work).is_some()
    }

    #[test]
    fn the_words_that_changed_pair_past_no_newline_and_wrap_with_their_column() {
        let unified = "@@ -1 +1,2 @@\n-x a\n\\ No newline at end of file\n+x b\n+z\n";
        assert_eq!(
            laid_out(unified, 80, false),
            "<fg6m@@ -1 +1,2 @@</>\n<fg1m-x </><fg1m<7ma</>\n\\ No newline at end of file\n\
             <fg2m+x </><fg2m<7mb</>\n<fg2m+z</>\n"
        );
        let split = laid_out(unified, 40, true);
        assert!(
            split.lines().nth(1).unwrap().contains("<fg1m<7ma</>")
                && split.lines().nth(1).unwrap().contains("<fg2m<7mb</>"),
            "{split}"
        );
        assert_eq!(
            laid_out(
                "@@ -1 +1 @@\n-同 同 同 旧旧旧旧旧\n+同 同 同 新新新新新\n",
                25,
                true
            ),
            "\
<fg6m@@ -1 +1 @@</>
<fg1m1</> <fg1m同 同 同 </> │ <fg2m1</> <fg2m同 同 同 </>
  <fg1m<7m旧旧旧旧</>  │   <fg2m<7m新新新新</>
  <fg1m<7m旧</>        │   <fg2m<7m新</>
"
        );
    }

    #[test]
    fn the_words_that_changed_show_reversed_one_below_the_other_and_side_by_side() {
        let unified = "@@ -1 +1 @@\n-same same same bbbbbbbbbbbb\n+same same same cccccccccccc\n";
        assert_eq!(
            laid_out(unified, 80, false),
            "<fg6m@@ -1 +1 @@</>\n<fg1m-same same same </><fg1m<7mbbbbbbbbbbbb</>\n\
             <fg2m+same same same </><fg2m<7mcccccccccccc</>\n"
        );
        assert_eq!(
            laid_out(unified, 25, true),
            "\
<fg6m@@ -1 +1 @@</>
<fg1m1</> <fg1msame </>     │ <fg2m1</> <fg2msame </>
  <fg1msame </>     │   <fg2msame </>
  <fg1msame </>     │   <fg2msame </>
  <fg1m<7mbbbbbbbbb</> │   <fg2m<7mccccccccc</>
  <fg1m<7mbbb</>       │   <fg2m<7mccc</>
"
        );
    }

    #[test]
    fn longer_lines_wrap_in_their_column_and_no_newline_goes_on_its_side() {
        let unified = "\
@@ -9,2 +9,2 @@
-abcdefgh\x1b[2J
\\ No newline
+ab\t中cd
 x
";
        assert_eq!(
            laid_out(unified, 25, true),
            "\
<fg6m@@ -9,2 +9,2 @@</>
 <fg1m9</> <fg1mabcdefgh</> │  <fg2m9</> <fg2mab      </>
   <fg1m\u{fffd}[2J</>     │    <fg2m中cd</>
   \\ No     │
   newline  │
<2m10</> x        │ <2m10</> x
"
        );
        assert_eq!(
            laid_out("@@ -1 +1 @@\n x\n\\ y\n", 20, true),
            "<fg6m@@ -1 +1 @@</>\n<2m1</> x      │ <2m1</> x\n  \\ y    │   \\ y\n",
            "after a line of both, on both"
        );
        assert_eq!(
            laid_out("@@ -100 +100 @@\n-a\n+b\n", 11, true),
            "<fg6m@@ -100 +100 @@</>\n<fg1ma</>    │ <fg2mb</>\n",
            "no numbers where they leave no room"
        );
    }
}
