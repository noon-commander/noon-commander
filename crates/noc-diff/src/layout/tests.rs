use noc_viewer::{Cell, Row};
use ratatui::style::Color;

use super::*;

fn layout(split: bool) -> Layout {
    let plain = Style::new();
    Layout {
        split,
        clock: None,
        colors: DiffColors {
            header: plain.bold(),
            hunk: plain.fg(Color::Cyan),
            number: plain.dim(),
            removed: plain.fg(Color::Red),
            added: plain.fg(Color::Green),
            removed_word: plain.fg(Color::Red).reversed(),
            added_word: plain.fg(Color::Green).reversed(),
        },
    }
}

fn laid_with(unified: &str, layout: Layout) -> DiffShown {
    layout
        .lay_out(
            unified.as_bytes().to_vec(),
            None,
            &Formats::iso(),
            &TimeZone::UTC,
            &CancellationToken::new(),
        )
        .unwrap()
}

/// Each SGR sequence as `<…>`, a color of the palette as `<fgN>`, the ends of both as `</>`.
fn below(unified: &str) -> String {
    let Output::Unified(bytes) = laid_with(unified, layout(false)).output else {
        panic!("expected unified output");
    };
    String::from_utf8(bytes)
        .unwrap()
        .replace("\x1b[0m", "</>")
        .replace("\x1b[39m", "</>")
        .replace("\x1b[38;5;", "<fg")
        .replace("\x1b[", "<")
}

fn split(unified: &str) -> Arc<Rows> {
    let Output::Split(rows) = laid_with(unified, layout(true)).output else {
        panic!("expected columns");
    };
    rows
}

fn pair(row: &Row) -> [&Cell; 2] {
    let Row::Pair {
        cells: [Some(left), Some(right)],
        ..
    } = row
    else {
        panic!("expected two sides, got {row:?}");
    };
    [left, right]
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
fn one_below_the_other_it_is_as_diff_printed_it_in_its_colors_but_its_command_lines() {
    assert_eq!(
        below(TWO_FILES),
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
    assert_eq!(
        below("diff -r -u a/x b/x\nOnly in a: y\n"),
        "<1mdiff -r -u a/x b/x</>\n<1mOnly in a: y</>\n",
        "only before ---"
    );
}

#[test]
fn what_diff_says_of_files_spans_both_columns_in_the_color_of_headers_in_any_language() {
    let said = "Binary files a/x and b/x differ\nТолько в a: g\n";
    let expected = "<1mBinary files a/x and b/x differ</>\n<1mТолько в a: g</>\n";
    assert_eq!(below(said), expected);
    let rows = split(said);
    assert_eq!(rows.as_slice().len(), 2);
    for (row, line) in rows.as_slice().iter().zip(said.lines()) {
        let Row::Full(cell) = row else {
            panic!("expected a full row")
        };
        assert_eq!(cell.text(), line);
        assert_eq!(cell.runs(), [(0, layout(true).colors.header)]);
    }
}

#[test]
fn side_by_side_what_was_taken_out_is_beside_what_was_put_in_with_numbers() {
    let document = split(TWO_FILES);
    let rows = document.as_slice();
    assert_eq!(rows.len(), 8);
    assert!(matches!(&rows[2], Row::Full(hunk) if hunk.text() == "@@ -1,3 +1,4 @@"));
    let [old, new] = pair(&rows[4]);
    assert_eq!([old.text(), new.text()], ["two", "2"]);
    assert_eq!(
        [old.label.content.as_ref(), new.label.content.as_ref()],
        ["2", "2"]
    );
    let colors = layout(true).colors;
    for (cell, style) in [(old, colors.removed), (new, colors.added)] {
        assert_eq!(cell.label.style, style);
        assert_eq!(cell.runs(), [(0, style)]);
    }
    let same = pair(&rows[5]);
    assert_eq!(same.map(Cell::text), ["three", "three"]);
    assert!(same.iter().all(|cell| cell.label.style == colors.number));
    assert!(matches!(
        &rows[6],
        Row::Pair { cells: [None, Some(cell)], .. }
            if cell.text() == "four" && cell.label.content == "4"
    ));
}

#[test]
fn times_stand_under_the_paths_to_the_second_and_differ_by_their_parts() {
    let headers = |old: &str, new: &str| split(&format!("--- a\t{old}\n+++ b\t{new}\n"));
    let document = headers(
        "2026-12-14 09:18:43.018000000 +0300",
        "2026-12-14 06:18:43.900000000 +0000",
    );
    let rows = document.as_slice();
    assert_eq!(pair(&rows[0]).map(Cell::text), ["--- a", "+++ b"]);
    let times = pair(&rows[1]);
    assert_eq!(times.map(Cell::text), ["2026-12-14 06:18:43"; 2], "GNU's");
    let colors = layout(true).colors;
    for time in times {
        assert_eq!(time.runs(), [(0, colors.number)]);
    }
    let document = headers("2026-12-14 09:18:43", "2026-12-15 14:02:07");
    let times = pair(&document.as_slice()[1]);
    assert_eq!(
        times.map(Cell::text),
        ["2026-12-14 09:18:43", "2026-12-15 14:02:07"],
        "Apple's, as printed"
    );
    for (cell, changed) in times
        .into_iter()
        .zip([colors.removed_word, colors.added_word])
    {
        let quiet = colors.number;
        assert_eq!(
            cell.runs(),
            [
                (0, quiet),
                (8, changed),
                (10, quiet),
                (11, changed),
                (13, quiet),
                (14, changed),
                (16, quiet),
                (17, changed)
            ]
        );
    }
    let document = headers("Mon Dec 14 09:18:43 2026", "Tue Dec 15 09:18:43 2026");
    assert_eq!(
        pair(&document.as_slice()[1]).map(Cell::text),
        ["Mon Dec 14 09:18:43 2026", "Tue Dec 15 09:18:43 2026"]
    );
    assert_eq!(
        split("--- a\n+++ b\n").as_slice().len(),
        1,
        "BusyBox's, no times"
    );
    assert_eq!(below("--- a\n+++ b\n"), "<1m--- a</>\n<1m+++ b</>\n");
}

#[test]
fn the_clock_is_a_fixed_label_under_the_last_dash() {
    let clock = Layout {
        clock: Some('@'),
        ..layout(true)
    };
    let Output::Split(document) = laid_with(TWO_FILES, clock).output else {
        panic!("expected columns");
    };
    let times = &document.as_slice()[1];
    assert!(matches!(times, Row::Pair { gutter: 4, .. }));
    for cell in pair(times) {
        assert_eq!(cell.label.content, "@");
        assert_eq!(cell.label.style, clock.colors.number);
    }
}

#[test]
fn each_line_of_diff_starts_on_a_logical_row_that_tells_where_it_is_the_other_way() {
    let below = laid_with(TWO_FILES, layout(false));
    assert_eq!(below.starts, (0..9).collect::<Vec<_>>());
    let beside = laid_with(TWO_FILES, layout(true));
    assert_eq!(beside.starts, [0, 0, 2, 3, 4, 4, 5, 6, 7]);
    assert_eq!(beside.line_at(1), Some(0), "the times under the paths");
    assert_eq!(beside.line_at(4), Some(4), "-two, not +2 beside it");
    assert_eq!(beside.line_at(6), Some(7));
    assert_eq!(
        beside.starts[below.line_at(5).unwrap()],
        4,
        "+2 beside -two"
    );
    let wrapped = "@@ -1,2 +1,2 @@\n-同 同 同 旧旧旧旧旧\n+同 同 同 新新新新新\n x\n";
    assert_eq!(laid_with(wrapped, layout(true)).starts, [0, 1, 1, 2]);
    let empty = laid_with("", layout(true));
    assert!(empty.output.is_empty() && empty.starts.is_empty());
    assert_eq!(empty.line_at(0), None);
}

#[test]
fn a_layout_that_is_stopped_gives_nothing() {
    let cancel = CancellationToken::new();
    cancel.cancel();
    for split in [false, true] {
        let laid = layout(split).lay_out(
            TWO_FILES.as_bytes().to_vec(),
            None,
            &Formats::iso(),
            &TimeZone::UTC,
            &cancel,
        );
        assert_eq!(laid, None, "split: {split}");
    }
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
        below("@@ -1 +1 @@\n-b\r\n+b\n"),
        "<fg6m@@ -1 +1 @@</>\n<fg1m-b</><fg1m<7m\u{fffd}</>\n<fg2m+b</>\n"
    );
}

#[test]
fn changed_words_pair_past_no_newline_in_both_layouts() {
    let unified = "@@ -1 +1,2 @@\n-x a\n\\ No newline at end of file\n+x b\n+z\n";
    assert_eq!(
        below(unified),
        "<fg6m@@ -1 +1,2 @@</>\n<fg1m-x </><fg1m<7ma</>\n\\ No newline at end of file\n\
         <fg2m+x </><fg2m<7mb</>\n<fg2m+z</>\n"
    );
    let document = split(unified);
    let [old, new] = pair(&document.as_slice()[1]);
    let colors = layout(true).colors;
    assert_eq!(old.runs(), [(0, colors.removed), (2, colors.removed_word)]);
    assert_eq!(new.runs(), [(0, colors.added), (2, colors.added_word)]);
    let unified = "@@ -1 +1 @@\n-same same same bbbbbbbbbbbb\n+same same same cccccccccccc\n";
    assert_eq!(
        below(unified),
        "<fg6m@@ -1 +1 @@</>\n<fg1m-same same same </><fg1m<7mbbbbbbbbbbbb</>\n\
         <fg2m+same same same </><fg2m<7mcccccccccccc</>\n"
    );
    let document = split(unified);
    let [old, new] = pair(&document.as_slice()[1]);
    assert_eq!(old.runs()[1], (15, colors.removed_word));
    assert_eq!(new.runs()[1], (15, colors.added_word));
}

#[test]
fn columns_are_safe_and_no_newline_goes_on_its_side() {
    let unified = "@@ -9,2 +9,2 @@\n-abcdefgh\x1b[2J\n\\ No newline\n+ab\t中 │ cd\n x\n";
    let document = split(unified);
    let rows = document.as_slice();
    assert_eq!(
        pair(&rows[1]).map(Cell::text),
        ["abcdefgh\u{fffd}[2J", "ab      中 │ cd"]
    );
    assert!(matches!(
        &rows[2],
        Row::Pair { cells: [Some(note), None], gutter: 3 } if note.text() == "\\ No newline"
    ));
    let document = split("@@ -1 +1 @@\n x\n\\ y\n");
    assert_eq!(pair(&document.as_slice()[2]).map(Cell::text), ["\\ y"; 2]);
}
