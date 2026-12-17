//! Pair changed lines and file headers. The viewer fits each pair to the screen.

use std::ops::Range;

use jiff::fmt::strtime::BrokenDownTime;
use jiff::tz::TimeZone;
use noc_locale::Formats;
use noc_viewer::{Cell as ViewerCell, Row};
use ratatui::style::Modifier;
use ratatui::text::{Line as StyledLine, Span};
use tokio_util::sync::CancellationToken;

use super::{Kind, Layout, Line, Paint, Sheet, paint_words, shown};
use crate::unified::hunk_parts;
use crate::words::{changed_words, runs};

/// A line on one side: which of `diff` it is, its number if it has one, its text, the bytes of
/// the words that changed in it, and how it looks.
#[derive(Debug, Clone, Copy)]
struct Cell<'a> {
    line: usize,
    number: Option<u64>,
    text: &'a str,
    words: &'a [Range<usize>],
    paint: Paint,
}

/// The space for numbers and how the numbers and the times of the files are written.
#[derive(Debug, Clone, Copy)]
struct Columns<'a> {
    gutter: usize,
    formats: &'a Formats,
    tz: &'a TimeZone,
    layout: &'a Layout,
    cancel: &'a CancellationToken,
}

/// Adds `lines` to `out` side by side: the lines that were taken out on the left beside those
/// put in on the right, as many rows as the longer side has, the lines in both on both, each
/// in its column. Paths, times and hunk ranges stand over their own columns. Messages span
/// both. Nothing more once `cancel` stops it.
pub(super) fn beside(
    lines: &[Line<'_>],
    layout: &Layout,
    numbers: usize,
    (formats, tz): (&Formats, &TimeZone),
    out: &mut Sheet,
    cancel: &CancellationToken,
) -> Option<()> {
    let columns = Columns {
        gutter: numbers + 1,
        formats,
        tz,
        layout,
        cancel,
    };
    let texts = shown(lines, true, cancel)?;
    let words = changed_words(lines, &texts, cancel)?;
    let cell = |index: usize, number| Cell {
        line: index,
        number,
        text: &texts[index],
        words: &words[index],
        paint: lines[index].kind.paint(),
    };
    let mut change: [Vec<Cell<'_>>; 2] = Default::default();
    // A group at the start needs no divider above it, as one at the end needs none below.
    let mut before = Kind::Other;
    let mut index = 0;
    while let Some(line) = lines.get(index) {
        if cancel.is_cancelled() {
            return None;
        }
        let continues = before == Kind::Other && line.kind == Kind::Other;
        if !continues && matches!(line.kind, Kind::Header | Kind::Hunk | Kind::Other) {
            flush(&mut change, &columns, out)?;
            out.rows.close_group();
        }
        match line.kind {
            Kind::Removed(number) => {
                if !change[1].is_empty() {
                    flush(&mut change, &columns, out)?;
                }
                change[0].push(cell(index, Some(number)));
            }
            Kind::Added(number) => change[1].push(cell(index, Some(number))),
            Kind::NoNewline => {
                let note = cell(index, None);
                match before {
                    Kind::Removed(_) => change[0].push(note),
                    Kind::Added(_) => change[1].push(note),
                    _ => row([Some(&note), Some(&note)], &columns, out),
                }
            }
            Kind::Context(old, new) => {
                flush(&mut change, &columns, out)?;
                let [old, new] = [old, new].map(|number| cell(index, Some(number)));
                row([Some(&old), Some(&new)], &columns, out);
            }
            Kind::Header
                if line.raw.starts_with(b"---")
                    && lines.get(index + 1).is_some_and(|next| {
                        next.kind == Kind::Header && next.raw.starts_with(b"+++")
                    }) =>
            {
                out.starts[index..=index + 1].fill(out.rows.as_slice().len());
                out.rows.push(headers(
                    [*line, lines[index + 1]],
                    [&texts[index], &texts[index + 1]],
                    &columns,
                ));
                index += 1;
            }
            Kind::Hunk => {
                out.starts[index] = out.rows.as_slice().len();
                out.rows.push(heading(line.raw, &columns)?);
            }
            Kind::Other => {
                out.starts[index] = out.rows.as_slice().len();
                out.rows.push(Row::Grouped {
                    cell: painted(&cell(index, None), &columns),
                    opening: !continues,
                    closing: false,
                });
            }
            Kind::Header => {
                out.starts[index] = out.rows.as_slice().len();
                let mut full = painted(&cell(index, None), &columns);
                if let Some(time) = line.inline_time(&texts[index]) {
                    full.push(&time, layout.colors.detail);
                }
                out.rows.push(Row::Full(full));
            }
        }
        if line.kind != Kind::NoNewline {
            before = line.kind;
        }
        index += 1;
    }
    flush(&mut change, &columns, out)?;
    if before != Kind::Other {
        out.rows.close_group();
    }
    Some(())
}

fn heading(raw: &[u8], columns: &Columns<'_>) -> Option<Row> {
    let (ranges, suffix) = hunk_parts(raw)?;
    let colors = &columns.layout.colors;
    let [left, mut right] = ranges.map(|range| {
        let mut cell = ViewerCell::default();
        cell.fill(colors.band);
        cell.push(range, colors.hunk);
        cell
    });
    if !suffix.is_empty() {
        right.push(&noc_text::file_text(suffix, &mut 0), colors.detail);
    }
    Some(Row::Pair {
        cells: [Some(left), Some(right)],
        gutter: columns.gutter,
        heading: true,
        closing: false,
    })
}

/// Adds the lines taken out and put in of a change to `out`, each beside the one in its place
/// on the other side, and empties them.
fn flush(change: &mut [Vec<Cell<'_>>; 2], columns: &Columns<'_>, out: &mut Sheet) -> Option<()> {
    for index in 0..change[0].len().max(change[1].len()) {
        if columns.cancel.is_cancelled() {
            return None;
        }
        row([change[0].get(index), change[1].get(index)], columns, out);
    }
    change.iter_mut().for_each(Vec::clear);
    Some(())
}

/// The viewer decides whether the time fits beside the path when it knows the column width.
fn headers(headers: [Line<'_>; 2], paths: [&str; 2], columns: &Columns<'_>) -> Row {
    let times = headers.map(|header| {
        let printed = noc_text::file_text(&header.raw[header.header_tab()? + 1..], &mut 0);
        Some(time_text(&printed, (columns.formats, columns.tz)))
    });
    let words = match &times {
        [Some(old), Some(new)] => parts_changed(old, new),
        _ => Default::default(),
    };
    let colors = &columns.layout.colors;
    let changed = [colors.removed_word, colors.added_word];
    let cells = [0, 1].map(|side| {
        let mut cell = ViewerCell::default();
        cell.fill(colors.band);
        cell.push(paths[side], colors.header);
        if let Some(time) = &times[side] {
            let styles = [colors.detail, changed[side]];
            let mut suffix = StyledLine::default();
            paint_words(styles, time, &words[side], |text, style| {
                if !text.is_empty() {
                    suffix.push_span(Span::styled(text.to_owned(), style));
                }
            });
            cell.suffix = Some(Box::new(suffix));
        }
        Some(cell)
    });
    Row::Pair {
        cells,
        gutter: 0,
        heading: false,
        closing: false,
    }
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

/// Both lines start on the same logical row, however the viewer wraps them.
fn row(cells: [Option<&Cell<'_>>; 2], columns: &Columns<'_>, out: &mut Sheet) {
    for cell in cells.into_iter().flatten() {
        out.starts[cell.line] = out.rows.as_slice().len();
    }
    let cells = cells.map(|cell| cell.map(|cell| painted(cell, columns)));
    out.rows.push(Row::Pair {
        cells,
        gutter: columns.gutter,
        heading: false,
        closing: false,
    });
}

fn painted(cell: &Cell<'_>, columns: &Columns<'_>) -> ViewerCell {
    let mut content = ViewerCell::default();
    let colors = &columns.layout.colors;
    if let Some(fill) = cell.paint.fill(colors) {
        content.fill(fill);
    }
    if let Some(number) = cell.number {
        let mut ink = match cell.paint {
            Paint::Removed => colors.removed_number,
            Paint::Added => colors.added_number,
            _ => colors.number,
        };
        content.heavy_guide = matches!(cell.paint, Paint::Removed | Paint::Added);
        let band = colors.band;
        // In reverse video the background color is the ink of the digits.
        if band.add_modifier.contains(Modifier::REVERSED) {
            std::mem::swap(&mut ink.fg, &mut ink.bg);
        }
        content.label = Span::styled(columns.formats.integer(number), band.patch(ink));
    }
    let styles = cell.paint.with_words(colors);
    paint_words(styles, cell.text, cell.words, |text, style| {
        content.push(text, style);
    });
    content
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
