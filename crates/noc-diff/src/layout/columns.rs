//! Pair changed lines and file headers, wrapping or scrolling each side in its own column.

use std::ops::Range;

use jiff::fmt::strtime::BrokenDownTime;
use jiff::tz::TimeZone;
use noc_locale::Formats;
use noc_viewer::Paired;
use tokio_util::sync::CancellationToken;

use super::{Kind, Layout, Line, Paint, Sheet, paint, paint_words, shown};
use crate::words::{changed_words, runs};

/// The cells between the two sides: the line between columns, a blank on either side of it.
const SEPARATOR: usize = 3;

/// The cells of `--- ` and `+++ ` in front of the paths of the files, which their times stand
/// under side by side.
const HEADER_MARK: usize = 4;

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

/// The cells of each side and of the numbers in front of the lines of a hunk, a blank after
/// them; and how the numbers and the times of the files are written.
#[derive(Debug, Clone, Copy)]
struct Columns<'a> {
    sides: [usize; 2],
    gutter: usize,
    formats: &'a Formats,
    tz: &'a TimeZone,
    layout: &'a Layout,
}

/// Adds `lines` to `out` side by side: the lines that were taken out on the left beside those
/// put in on the right, as many rows as the longer side has, the lines in both on both, each
/// in its column; what is not of a hunk across the whole row, but `---` beside `+++`,
/// their times below them. Nothing more once `cancel` stops it.
pub(super) fn beside(
    lines: &[Line<'_>],
    layout: &Layout,
    numbers: usize,
    (formats, tz): (&Formats, &TimeZone),
    out: &mut Sheet,
    cancel: &CancellationToken,
) -> Option<()> {
    let room = usize::from(layout.width).saturating_sub(SEPARATOR);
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
        layout,
    };
    let texts = shown(lines, true, cancel)?;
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
                    line.kind.paint().style(&layout.colors),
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
    let paths = parts.map(|(path, _)| noc_text::file_text(path, &mut 0));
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
        let printed = noc_text::file_text(time?, &mut 0);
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
            mark: columns.layout.clock,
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
    if !columns.layout.wrap {
        if cells.iter().any(Option::is_some) {
            unwrapped(cells, columns, out);
        }
        return;
    }
    let [left, right] = [0, 1].map(|index| side(cells[index], columns.sides[index], columns));
    let blank = " ".repeat(columns.sides[0]);
    let text = &mut out.text;
    for index in 0..left.len().max(right.len()) {
        let start = text.len();
        text.push_str(left.get(index).unwrap_or(&blank));
        text.push(' ');
        text.push(columns.layout.column);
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

/// Keep both sides whole. Only their text scrolls, even if it contains the divider itself.
fn unwrapped(cells: [Option<&Cell<'_>>; 2], columns: &Columns<'_>, out: &mut Sheet) {
    let offset = out.text.len();
    let mut at = 0;
    let text = [0, 1].map(|index| {
        if index == 1 {
            out.text.push(' ');
            out.text.push(columns.layout.column);
            out.text.push(' ');
            at += 2 + columns.layout.column.len_utf8();
        }
        let cell = cells[index];
        at += gutter(&mut out.text, cell, columns);
        let start = at;
        if let Some(cell) = cell {
            let styles = cell.paint.with_words(&columns.layout.colors);
            paint_words(&mut out.text, styles, cell.text, (0, cell.words));
            at += cell.text.len();
        }
        start..at
    });
    let widths = columns.sides.map(|width| width - columns.gutter);
    out.pairs.push((offset, Paired { text, widths }));
    out.text.push('\n');
    out.rows += 1;
}

/// Write the fixed part before a line and return its byte length without the colors.
fn gutter(out: &mut String, cell: Option<&Cell<'_>>, columns: &Columns<'_>) -> usize {
    if columns.gutter == 0 {
        return 0;
    }
    let Some(cell) = cell else {
        out.push_str(&" ".repeat(columns.gutter));
        return columns.gutter;
    };
    let number = cell
        .number
        .map(|number| columns.formats.integer(number))
        .or_else(|| cell.mark.map(String::from))
        .unwrap_or_default();
    let style = match cell.paint {
        Paint::Removed | Paint::Added => cell.paint,
        _ => Paint::Number,
    }
    .style(&columns.layout.colors);
    let blanks = (columns.gutter - 1).saturating_sub(noc_text::width(&number));
    out.push_str(&" ".repeat(blanks));
    paint(out, style, &number);
    out.push(' ');
    blanks + number.len() + 1
}

/// The rows of `cell` in a column `width` cells wide, broken after a blank where one fits: in
/// front of the first, its number or its mark, in front of the others blanks; each row padded to
/// the width.
fn side(cell: Option<&Cell<'_>>, width: usize, columns: &Columns<'_>) -> Vec<String> {
    let Some(cell) = cell else {
        return Vec::new();
    };
    let text_width = width.saturating_sub(columns.gutter).max(1);
    let mut rows = Vec::new();
    let mut start = 0;
    for chunk in noc_text::chop(cell.text, text_width, Some(' ')) {
        let mut row = String::new();
        gutter(&mut row, rows.is_empty().then_some(cell), columns);
        let styles = cell.paint.with_words(&columns.layout.colors);
        paint_words(&mut row, styles, &chunk, (start, cell.words));
        row.push_str(&" ".repeat(text_width.saturating_sub(noc_text::width(&chunk))));
        start += chunk.len();
        rows.push(row);
    }
    rows
}

#[cfg(test)]
mod tests {
    use super::*;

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
}
