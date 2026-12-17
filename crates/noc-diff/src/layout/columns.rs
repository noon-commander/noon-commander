//! Pair changed lines and file headers. The viewer fits each pair to the screen.

use std::ops::Range;

use jiff::tz::TimeZone;
use noc_locale::Formats;
use noc_viewer::{Cell as ViewerCell, Row};
use ratatui::style::Modifier;
use ratatui::text::{Line as StyledLine, Span};
use tokio_util::sync::CancellationToken;

use super::{
    Kind, Layout, Line, Paint, Sheet, divider_before, header_pair, header_times, paint_words, shown,
};
use crate::unified::hunk_parts;
use crate::words::changed_words;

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
    let mut before = Kind::Other;
    let mut index = 0;
    while let Some(line) = lines.get(index) {
        if cancel.is_cancelled() {
            return None;
        }
        let new_group = divider_before(lines, index);
        if new_group || line.kind == Kind::Hunk {
            flush(&mut change, &columns, out)?;
        }
        if new_group {
            out.rows.rule();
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
            Kind::Header if header_pair(lines, index) => {
                out.starts[index..=index + 1].fill(out.rows.as_slice().len());
                out.rows.push(headers(
                    &lines[index..=index + 1],
                    [&texts[index], &texts[index + 1]],
                    &columns,
                ));
                index += 1;
            }
            Kind::Hunk => {
                out.starts[index] = out.rows.as_slice().len();
                out.rows.push(heading(line.raw, &columns)?);
            }
            Kind::Other | Kind::Header => {
                out.starts[index] = out.rows.as_slice().len();
                let mut full = painted(&cell(index, None), &columns);
                if let Some(time) = line.time_text((formats, tz)) {
                    let mut column = noc_text::width(&texts[index]);
                    full.push(
                        &noc_text::file_text(b"\t", &mut column),
                        layout.colors.detail,
                    );
                    full.push(&time, layout.colors.detail);
                }
                out.rows.push(Row::Full {
                    cell: full,
                    closing: false,
                });
            }
        }
        if line.kind != Kind::NoNewline {
            before = line.kind;
        }
        index += 1;
    }
    flush(&mut change, &columns, out)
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
fn headers(headers: &[Line<'_>], paths: [&str; 2], columns: &Columns<'_>) -> Row {
    let colors = &columns.layout.colors;
    let times = header_times(headers, (columns.formats, columns.tz), colors);
    let cells = [0, 1].map(|side| {
        let mut cell = ViewerCell::default();
        cell.fill(colors.band);
        cell.push(paths[side], colors.header);
        if let Some(time) = &times[side] {
            let mut suffix = StyledLine::default();
            time.paint(|text, style| {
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
