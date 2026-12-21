use noc_viewer::{Cell, Command, Row, Sizes, Taken};
use ratatui::style::Color;

use super::*;
use crate::{DiffView, Toggle};

fn layout(split: bool) -> Layout {
    let plain = Style::new();
    Layout {
        split,
        colors: DiffColors {
            band: plain.reversed(),
            header: plain.bold(),
            hunk: plain.fg(Color::Cyan),
            detail: plain.dim(),
            number: plain.fg(Color::Gray),
            removed_number: plain.fg(Color::Red),
            added_number: plain.fg(Color::Green),
            removed: plain.bg(Color::Red),
            added: plain.bg(Color::Green),
            removed_word: plain.bg(Color::LightRed),
            added_word: plain.bg(Color::LightGreen),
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

/// Show the SGR colors as `<fgNm>` or `<bgNm>`, an erase as `<fill>`, an insert as `<divider>`.
fn below(unified: &str) -> String {
    let Output::Unified(bytes) = laid_with(unified, layout(false)).output else {
        panic!("expected unified output");
    };
    String::from_utf8(bytes.into_bytes())
        .unwrap()
        .replace("\x1b[7m\x1b[K\x1b[0m", "<band>")
        .replace("\x1b[K\x1b[49m", "<fill>")
        .replace("\x1b[L", "<divider>")
        .replace("\x1b[0m", "</>")
        .replace("\x1b[39m", "</>")
        .replace("\x1b[49m", "</>")
        .replace("\x1b[38;5;", "<fg")
        .replace("\x1b[48;5;", "<bg")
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
fn unified_divides_messages_from_the_hunk_without_giving_them_the_headers_band() {
    assert_eq!(
        below(TWO_FILES),
        "\
<band><2m--- </><1ma/f</> <2m2026-12-</><bg9m14</><2m 06:</><bg9m18</><2m:43</>
<band><2m+++ </><1mb/f</> <2m2026-12-</><bg10m15</><2m 06:</><bg10m21</><2m:43</>
<band><fg6m@@ -1,3 +1,4 @@</>
one
<bg1m<fill>two
<bg2m<fill>2
three
<bg2m<fill>four
<divider>Only in a: g
"
    );
    let messages = "diff -r -u a/x b/x\nOnly in a: y\n";
    assert_eq!(
        below(messages),
        messages,
        "hide the command only before ---"
    );
}

#[test]
fn dividers_separate_message_groups_from_file_text_and_its_notes() {
    let unified = "\
@@ -1,2 +1 @@
-old
 Only in a: file text
Only in a: x
Only in b: y
@@ -1 +0,0 @@
-last
\\ No newline at end of file
Binary files a/z and b/z differ
";
    assert_eq!(
        below(unified),
        "\
<band><fg6m@@ -1,2 +1 @@</>
<bg1m<fill>old
Only in a: file text
<divider>Only in a: x
Only in b: y
<divider><band><fg6m@@ -1 +0,0 @@</>
<bg1m<fill>last
<2m\\ No newline at end of file</>
<divider>Binary files a/z and b/z differ
"
    );
}

#[test]
fn unified_strips_only_the_hunk_mark_before_expanding_tabs_and_comparing_words() {
    let unified = "@@ -1,5 +1,5 @@\n   indented\n-\tlet x\n+\tlet y\n--- old\n+++ new\n-\n+\n \n";
    assert_eq!(
        below(unified),
        "\
<band><fg6m@@ -1,5 +1,5 @@</>
  indented
<bg1m<fill>        let <bg9mx</>
<bg2m<fill>        let <bg10my</>
<bg1m<fill>-- old
<bg2m<fill>++ new
<bg1m<fill>
<bg2m<fill>

"
    );
}

#[test]
fn a_tab_keeps_its_line_color_when_the_words_around_it_change_width() {
    let unified = "@@ -1 +1 @@\n-user 1\told\n+user 12\tnew\n";
    assert_eq!(
        below(unified),
        "<band><fg6m@@ -1 +1 @@</>\n\
         <bg1m<fill>user <bg9m1</>  <bg9mold</>\n\
         <bg2m<fill>user <bg10m12</> <bg10mnew</>\n"
    );
    let document = split(unified);
    let [old, new] = pair(&document.as_slice()[1]);
    let colors = layout(true).colors;
    for (cell, end, word) in [(old, 6, colors.removed_word), (new, 7, colors.added_word)] {
        assert_eq!(cell.runs(), [(5, word), (end, Style::new()), (8, word)]);
    }
}

#[test]
fn different_blanks_stand_out_even_when_they_look_alike() {
    let unified = "@@ -1 +1 @@\n-user 1\told\n+user 1  old\n";
    assert_eq!(
        below(unified),
        "<band><fg6m@@ -1 +1 @@</>\n\
         <bg1m<fill>user 1<bg9m  </>old\n\
         <bg2m<fill>user 1<bg10m  </>old\n"
    );
    let colors = layout(true).colors;
    for (before, after, start) in [("1\t", "1  ", 6), ("12 ", "12\t", 7), ("1 \t", "1\t", 6)] {
        let diff = format!("@@ -1 +1 @@\n-user {before}old\n+user {after}old\n");
        let document = split(&diff);
        let [old, new] = pair(&document.as_slice()[1]);
        assert_eq!(old.text(), new.text());
        for (cell, word) in [(old, colors.removed_word), (new, colors.added_word)] {
            assert_eq!(cell.runs(), [(start, word), (8, Style::new())], "{diff}");
        }
    }
}

#[test]
fn tab_stops_follow_cells_but_highlights_follow_displayed_bytes() {
    let unified = "@@ -1,2 +1,2 @@\n-文\tx\t\tend\n-\told\n+e\u{301}\txx\t\tend\n+\tnew\n";
    let document = split(unified);
    let [old, new] = pair(&document.as_slice()[1]);
    let colors = layout(true).colors;
    let plain = Style::new();
    let (removed, added) = (colors.removed_word, colors.added_word);
    assert_eq!(
        old.runs(),
        [(0, removed), (3, plain), (9, removed), (10, plain)]
    );
    assert_eq!(
        new.runs(),
        [(0, added), (3, plain), (10, added), (12, plain)]
    );
    let [old, new] = pair(&document.as_slice()[2]);
    assert_eq!(old.runs(), [(8, removed)]);
    assert_eq!(new.runs(), [(8, added)]);
}

#[test]
fn a_grapheme_that_includes_the_first_space_does_not_split_a_tab() {
    let unified = "@@ -1 +1 @@\n-user 1\u{113d1}\told\n+user 12\u{113d1}\tnew\n";
    let document = split(unified);
    let [old, new] = pair(&document.as_slice()[1]);
    let colors = layout(true).colors;
    for (cell, end, word) in [(old, 6, colors.removed_word), (new, 7, colors.added_word)] {
        let last = cell.text().len() - 3;
        assert_eq!(cell.runs(), [(5, word), (end, Style::new()), (last, word)]);
    }
}

#[test]
fn unified_times_line_up_one_cell_after_the_wider_path_of_each_pair() {
    let unified = "\
--- old\t2026-12-14 09:18:43
+++ new/long\t2026-12-15 09:21:43
--- a/文\t2026-12-16 10:00:00
+++ b/x\t2026-12-17 11:00:00
";
    assert_eq!(
        below(unified),
        "\
<band><2m--- </><1mold</>      <2m2026-12-</><bg9m14</><2m 09:</><bg9m18</><2m:43</>
<band><2m+++ </><1mnew/long</> <2m2026-12-</><bg10m15</><2m 09:</><bg10m21</><2m:43</>
<divider><band><2m--- </><1ma/文</> <2m2026-12-</><bg9m16</><2m </><bg9m10</><2m:00:00</>
<band><2m+++ </><1mb/x</>  <2m2026-12-</><bg10m17</><2m </><bg10m11</><2m:00:00</>
"
    );
}

#[test]
fn a_tab_in_a_header_counts_the_sign_only_in_one_column() {
    let file = "--- a\tb\told\n+++ c\td\tnew\n";
    let mut stream = StreamLayout::new(layout(false));
    let part = chunk(&mut stream, file);
    assert!(
        std::str::from_utf8(part.text.as_slice())
            .unwrap()
            .contains("a   b")
    );
    let paths = pair(&part.sheet.rows.as_slice()[0]);
    assert_eq!(paths.map(Cell::text), ["a       b", "c       d"]);
}

#[test]
fn unified_compares_local_times_to_the_second_even_across_midnight() {
    let unified = "\
--- a\t2026-12-15 01:18:43.018000000 +0300
+++ b\t2026-12-14 22:18:43.999999999 +0000
";
    assert_eq!(
        below(unified),
        "\
<band><2m--- </><1ma</> <2m2026-12-14 22:18:43</>
<band><2m+++ </><1mb</> <2m2026-12-14 22:18:43</>
"
    );
}

#[test]
fn messages_use_plain_file_text_in_any_language() {
    let said = "Binary files a/x and b/x differ\nТолько в a: g\n";
    assert_eq!(below(said), said);
    let rows = split(said);
    assert_eq!(rows.as_slice().len(), 2);
    for (row, line) in rows.as_slice().iter().zip(said.lines()) {
        let Row::Full { cell, closing } = row else {
            panic!("expected a full-width message")
        };
        assert!(!closing, "no rule in a messages-only comparison");
        assert_eq!(cell.text(), line);
        assert_eq!(cell.runs(), []);
    }
}

#[test]
fn a_lone_header_separates_message_groups_without_joining_either() {
    let unified = "Only in a: x\n--- a/path\t2026-12-14 09:18:43.123456789 +0300\nOnly in b: y\n";
    assert_eq!(
        below(unified),
        "Only in a: x\n<divider><band><2m--- </><1ma/path</> <2m2026-12-14 06:18:43</>\n\
         <divider>Only in b: y\n"
    );
    let rows = split(unified);
    assert!(matches!(
        rows.as_slice(),
        [
            Row::Full { closing: true, .. },
            Row::Full { cell, closing: true },
            Row::Full { closing: false, .. },
        ] if cell.text() == "a/path  2026-12-14 06:18:43"
    ));
}

#[test]
fn side_by_side_what_was_taken_out_is_beside_what_was_put_in_with_numbers() {
    let document = split(TWO_FILES);
    let rows = document.as_slice();
    assert_eq!(rows.len(), 7);
    assert_eq!(pair(&rows[1]).map(Cell::text), ["-1,3", "+1,4"]);
    let [old, new] = pair(&rows[3]);
    assert_eq!([old.text(), new.text()], ["two", "2"]);
    assert_eq!(
        [old.label.content.as_ref(), new.label.content.as_ref()],
        ["2", "2"]
    );
    let colors = layout(true).colors;
    for (cell, ink) in [(old, Color::Red), (new, Color::Green)] {
        assert_eq!(cell.label.style, colors.band.bg(ink));
        assert!(cell.heavy_guide);
        assert!(cell.runs().is_empty(), "ordinary text over the fill");
    }
    let same = pair(&rows[4]);
    assert_eq!(same.map(Cell::text), ["three", "three"]);
    for cell in same {
        assert_eq!(cell.label.style, colors.band.bg(Color::Gray));
        assert!(!cell.heavy_guide);
    }
    assert!(matches!(
        &rows[5],
        Row::Pair { cells: [None, Some(cell)], closing: true, .. }
            if cell.text() == "four" && cell.label.content == "4"
    ));
}

#[test]
fn each_range_keeps_its_count_as_printed_and_the_heading_follows_once() {
    let unified = "@@ -0,0 +1 @@ fn example() \x1b[2J\n+first\n@@ -9 +10,0 @@\n-last\n";
    assert!(!below(unified).contains("<divider>"), "one file, two hunks");
    let document = split(unified);
    let rows = document.as_slice();
    assert!(matches!(
        rows,
        [
            Row::Pair { heading: true, .. },
            Row::Pair { closing: false, .. },
            Row::Pair { heading: true, .. },
            Row::Pair { closing: false, .. },
        ]
    ));
    let [old, new] = pair(&rows[0]);
    assert_eq!(old.text(), "-0,0");
    assert_eq!(new.text(), "+1 fn example() \u{fffd}[2J");
    let colors = layout(true).colors;
    assert_eq!(new.runs(), [(0, colors.hunk), (2, colors.detail)]);
    assert_eq!(pair(&rows[2]).map(Cell::text), ["-9", "+10,0"]);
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
fn times_share_the_paths_row_to_the_second_and_differ_by_their_parts() {
    fn times(row: &Row) -> [&ratatui::text::Line<'static>; 2] {
        pair(row).map(|cell| cell.suffix.as_deref().unwrap())
    }

    let headers = |old: &str, new: &str| split(&format!("--- a\t{old}\n+++ b\t{new}\n"));
    let document = headers(
        "2026-12-14 09:18:43.018000000 +0300",
        "2026-12-14 06:18:43.900000000 +0000",
    );
    let rows = document.as_slice();
    assert_eq!(pair(&rows[0]).map(Cell::text), ["a", "b"]);
    assert!(matches!(rows, [Row::Pair { gutter: 0, .. }]));
    let colors = layout(true).colors;
    for time in times(&rows[0]) {
        assert_eq!(time.to_string(), "2026-12-14 06:18:43", "GNU's");
        assert!(time.spans.iter().all(|span| span.style == colors.detail));
    }
    let document = headers("2026-12-14 09:18:43", "2026-12-15 14:02:07");
    let stamps = times(&document.as_slice()[0]);
    assert_eq!(
        stamps.map(ToString::to_string),
        ["2026-12-14 09:18:43", "2026-12-15 14:02:07"],
        "Apple's, as printed"
    );
    for (time, changed) in stamps
        .into_iter()
        .zip([colors.removed_word, colors.added_word])
    {
        let quiet = colors.detail;
        assert_eq!(
            time.spans.iter().map(|span| span.style).collect::<Vec<_>>(),
            [
                quiet, changed, quiet, changed, quiet, changed, quiet, changed
            ]
        );
        assert_eq!(time.spans[0].content, "2026-12-");
    }
    let unknown = "--- a\tMon Dec 14 09:18:43 2026\n+++ b\tTue Dec 15 09:18:43 2026\n";
    let document = split(unknown);
    assert_eq!(
        times(&document.as_slice()[0]).map(ToString::to_string),
        ["Mon Dec 14 09:18:43 2026", "Tue Dec 15 09:18:43 2026"]
    );
    assert_eq!(
        below(unknown),
        "\
<band><2m--- </><1ma</> <bg9mMon</><2m Dec </><bg9m14</><2m 09:18:43 2026</>
<band><2m+++ </><1mb</> <bg10mTue</><2m Dec </><bg10m15</><2m 09:18:43 2026</>
"
    );
    let document = split("--- a\n+++ b\n");
    assert_eq!(document.as_slice().len(), 1, "BusyBox's, no times");
    for cell in pair(&document.as_slice()[0]) {
        assert!(cell.suffix.is_none());
    }
    assert_eq!(
        below("--- a\n+++ b\n"),
        "<band><2m--- </><1ma</>\n<band><2m+++ </><1mb</>\n"
    );
}

#[test]
fn a_time_on_only_one_side_stays_with_its_path() {
    let unified = "--- long\n+++ b\t2026-12-14 09:18:43.123456789\n";
    assert_eq!(
        below(unified),
        "<band><2m--- </><1mlong</>\n<band><2m+++ </><1mb</>    <2m2026-12-14 09:18:43</>\n"
    );
    let document = split(unified);
    let [left, right] = pair(&document.as_slice()[0]);
    assert!(left.suffix.is_none());
    assert_eq!(
        right.suffix.as_ref().unwrap().to_string(),
        "2026-12-14 09:18:43"
    );
    assert!(right.label.content.is_empty());
}

#[test]
fn each_line_of_diff_starts_on_a_logical_row_that_tells_where_it_is_the_other_way() {
    let below = laid_with(TWO_FILES, layout(false));
    assert_eq!(below.starts, [0, 0, 1, 2, 3, 4, 5, 6, 7, 8]);
    let beside = laid_with(TWO_FILES, layout(true));
    assert_eq!(beside.starts, [0, 0, 0, 1, 2, 3, 3, 4, 5, 6]);
    assert_eq!(beside.line_at(0), Some(0), "the command before the paths");
    assert_eq!(beside.line_at(1), Some(3), "the hunk right after the paths");
    assert_eq!(beside.line_at(3), Some(5), "-two, not +2 beside it");
    assert_eq!(beside.line_at(5), Some(8));
    assert_eq!(
        beside.starts[below.line_at(5).unwrap()],
        3,
        "+2 beside -two"
    );
    let wrapped = "@@ -1,2 +1,2 @@\n-同 同 同 旧旧旧旧旧\n+同 同 同 新新新新新\n x\n";
    assert_eq!(laid_with(wrapped, layout(true)).starts, [0, 1, 1, 2]);
    let empty = laid_with("", layout(true));
    assert!(empty.output.is_empty() && empty.starts.is_empty());
    assert_eq!(empty.line_at(0), None);
}

#[test]
fn each_hidden_command_maps_to_its_own_headers_in_both_layouts() {
    let printed = format!("{TWO_FILES}{TWO_FILES}");
    for (split, header) in [(false, 9), (true, 7)] {
        let shown = laid_with(&printed, layout(split));
        assert_eq!(shown.line_at(header), Some(10));
        assert_eq!(&shown.starts[10..12], &[header, header]);
        assert_eq!(shown.line_at(header + 3), Some(if split { 15 } else { 14 }));
    }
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
        "<band><fg6m@@ -1 +1 @@</>\n<bg1m<fill>b<bg9m\u{fffd}</>\n<bg2m<fill>b\n"
    );
}

#[test]
fn changed_words_pair_past_no_newline_in_both_layouts() {
    let unified = "@@ -1 +1,2 @@\n-x a\n\\ No newline at end of file\n+x b\n+z\n";
    assert_eq!(
        below(unified),
        "<band><fg6m@@ -1 +1,2 @@</>\n<bg1m<fill>x <bg9ma</>\n\
         <2m\\ No newline at end of file</>\n<bg2m<fill>x <bg10mb</>\n<bg2m<fill>z\n"
    );
    let document = split(unified);
    let [old, new] = pair(&document.as_slice()[1]);
    let colors = layout(true).colors;
    assert_eq!(old.runs(), [(2, colors.removed_word)]);
    assert_eq!(new.runs(), [(2, colors.added_word)]);
    let unified = "@@ -1 +1 @@\n-same same same bbbbbbbbbbbb\n+same same same cccccccccccc\n";
    assert_eq!(
        below(unified),
        "<band><fg6m@@ -1 +1 @@</>\n<bg1m<fill>same same same <bg9mbbbbbbbbbbbb</>\n\
         <bg2m<fill>same same same <bg10mcccccccccccc</>\n"
    );
    let document = split(unified);
    let [old, new] = pair(&document.as_slice()[1]);
    assert_eq!(old.runs(), [(15, colors.removed_word)]);
    assert_eq!(new.runs(), [(15, colors.added_word)]);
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
        Row::Pair { cells: [Some(note), None], gutter: 3, .. } if note.text() == "\\ No newline"
    ));
    let document = split("@@ -1 +1 @@\n x\n\\ y\n");
    assert_eq!(pair(&document.as_slice()[2]).map(Cell::text), ["\\ y"; 2]);
}

const SIZES: Sizes = Sizes {
    part: 128,
    window: 4096,
    ahead: 4096,
};

fn chunk(stream: &mut StreamLayout, printed: &str) -> DiffChunk {
    stream
        .push(
            printed.as_bytes().to_vec(),
            &Formats::iso(),
            &TimeZone::UTC,
            &CancellationToken::new(),
        )
        .unwrap()
}

fn read_more(view: &DiffView, viewer: &mut Viewer) {
    for _ in 0..100 {
        let Some(want) = viewer.want() else {
            return;
        };
        let part = view.shown().unwrap().part(want, view.raw());
        assert_eq!(viewer.take(part), Taken::Read);
    }
    panic!("the viewer keeps asking for parts");
}

fn visible_text(view: &DiffView) -> &str {
    let shown = view.shown().unwrap();
    let text = match &shown.output {
        _ if view.raw() => &shown.unified,
        Output::Unified(text) => text,
        Output::Split(_) => panic!("expected one column"),
    };
    std::str::from_utf8(text.as_slice()).unwrap()
}

#[test]
fn a_line_longer_than_the_file_limit_is_one_part_in_raw_and_unified() {
    let shown = laid_with("-a long line\n", layout(false));
    let want = Want {
        length: 2,
        most: 2,
        ..Viewer::new(String::new(), SIZES).want().unwrap()
    };
    for raw in [true, false] {
        assert!(shown.part(want, raw).end, "raw={raw}");
    }
}

#[test]
fn streamed_groups_positions_and_numbers_match_a_single_layout() {
    let pairs = format!("{TWO_FILES}--- a\n+++ b\n@@ -999 +1000 @@\n-old\tx\n+older\ty\n");
    for split in [false, true] {
        let mut view = DiffView::new(split);
        let mut viewer = Viewer::new(String::new(), SIZES);
        let mut stream = StreamLayout::new(layout(split));
        let mut printed = String::new();
        for piece in [
            "Only in a: x\n",
            "Only in b: y\n",
            TWO_FILES,
            "Binary files a/z and b/z differ\n",
            &pairs,
            "--- a\n+++ b\n@@ -1 +1 @@\n-a\n+z\n\\ No newline at end of file\n",
            "Only in b: z\n",
        ] {
            view.append(&mut viewer, chunk(&mut stream, piece));
            read_more(&view, &mut viewer);
            printed.push_str(piece);
            assert_eq!(view.shown().unwrap(), &laid_with(&printed, layout(split)));
            assert_eq!(viewer.line(), Some(0));
        }
        view.finish_stream(&mut viewer);
        read_more(&view, &mut viewer);
        assert_eq!(view.shown().unwrap(), &laid_with(&printed, layout(split)));
    }
}

#[test]
fn switching_with_only_the_end_marker_on_screen_keeps_it_there() {
    let mut view = DiffView::new(false);
    let mut viewer = Viewer::new(String::new(), SIZES);
    view.take(&mut viewer, laid_with(TWO_FILES, layout(false)));
    viewer.handle(Command::Top(9));
    read_more(&view, &mut viewer);
    assert_eq!(viewer.line(), Some(9));
    for line in [10, 9] {
        assert_eq!(view.switch(Toggle::Raw, &mut viewer, SIZES), None);
        read_more(&view, &mut viewer);
        assert_eq!(viewer.line(), Some(line));
    }
}

#[test]
fn switching_far_from_the_start_reads_at_the_mapped_line_in_each_view() {
    let sizes = Sizes {
        part: 32,
        window: 64,
        ahead: 0,
    };
    let mut view = DiffView::new(false);
    let mut viewer = Viewer::new(String::new(), sizes);
    let mut stream = StreamLayout::new(layout(false));
    let prefix = "Only in a: file\n".repeat(80);
    let change = "diff -r -u a b\n--- a\n+++ b\n@@ -1,3 +1,2 @@\n-A\n-B\n-C\n+X\n+Y\n";
    let text = format!("{prefix}{change}");
    view.append(&mut viewer, chunk(&mut stream, &text));
    viewer.handle(Command::Top(87)); // +Y, with the command hidden.
    read_more(&view, &mut viewer);
    for (toggle, row) in [
        (Toggle::Raw, 88),
        (Toggle::Split, 83), // B and Y, followed by C on its own.
        (Toggle::Raw, 85),   // -B, the first printed line of the pair.
        (Toggle::Raw, 83),
        (Toggle::Split, 84),
    ] {
        assert_eq!(view.switch(toggle, &mut viewer, sizes), None);
        let shown = view.shown().unwrap();
        let offset = match &shown.output {
            _ if view.raw() => text.find(if row == 88 { "+Y" } else { "-B" }).unwrap(),
            Output::Split(rows) => usize::try_from(rows.offset(row)).unwrap(),
            Output::Unified(bytes) => {
                let painted = std::str::from_utf8(bytes.as_slice()).unwrap();
                painted.match_indices('\n').nth(row - 1).unwrap().0 + 1
            }
        };
        let want = viewer.want().unwrap();
        assert_eq!(want.offset, u64::try_from(offset).unwrap());
        assert_eq!(want.length, sizes.part);
        read_more(&view, &mut viewer);
        assert_eq!(viewer.line(), Some(row));
    }
    view.finish_stream(&mut viewer);
    assert!(view.reload(&mut viewer));
    let longer = text.replace("Only in a:", "Only in a/longer:");
    let replacement = laid_with(&longer, layout(false));
    let Output::Unified(bytes) = &replacement.output else {
        panic!("expected unified output");
    };
    let painted = std::str::from_utf8(bytes.as_slice()).unwrap();
    let offset = painted.match_indices('\n').nth(83).unwrap().0 + 1;
    view.take(&mut viewer, replacement);
    assert_eq!(
        viewer.want().unwrap().offset,
        u64::try_from(offset).unwrap()
    );
    read_more(&view, &mut viewer);
    assert_eq!(viewer.line(), Some(84));
}

#[test]
fn a_jump_in_a_later_batch_numbers_the_line_for_switches_and_reload() {
    let sizes = Sizes {
        part: 32,
        window: 64,
        ahead: 0,
    };
    let first = format!("Only in a: {}\n", "x".repeat(65_400));
    let second = format!(
        "{}diff -r -u a b\n--- a\n+++ b\n@@ -1 +1 @@\n-left\n+right\n{}",
        "Only in a: file\n".repeat(20),
        "Only in b: next\n".repeat(40)
    );
    let printed = format!("{first}{second}");
    for raw in [false, true] {
        let mut view = DiffView::new(true);
        let mut viewer = Viewer::new(String::new(), sizes);
        let mut stream = StreamLayout::new(layout(true));
        view.append(&mut viewer, chunk(&mut stream, &first));
        read_more(&view, &mut viewer);
        view.append(&mut viewer, chunk(&mut stream, &second));
        read_more(&view, &mut viewer);
        assert_eq!(view.switch(Toggle::Split, &mut viewer, sizes), None);
        read_more(&view, &mut viewer);
        if raw {
            assert_eq!(view.switch(Toggle::Raw, &mut viewer, sizes), None);
            read_more(&view, &mut viewer);
        }
        assert_eq!(view.shown().unwrap(), &laid_with(&printed, layout(false)));
        let at = visible_text(&view).find("right").unwrap() + 2;
        viewer.handle(Command::Bar(at));
        let want = viewer.want().unwrap();
        assert!(want.new && want.after_feed);
        assert_eq!(want.offset, at as u64);
        read_more(&view, &mut viewer);
        let row = if raw { 26 } else { 25 };
        assert_eq!(viewer.line(), Some(row));
        view.append(&mut viewer, chunk(&mut stream, "Only in b: last\n"));
        read_more(&view, &mut viewer);
        assert_eq!(viewer.line(), Some(row));
        view.finish_stream(&mut viewer);
        assert!(view.reload(&mut viewer));
        let replacement = printed.replace("Only in a:", "Only in longer:");
        view.take(&mut viewer, laid_with(&replacement, layout(false)));
        let text = visible_text(&view);
        let offset = text[..text.find("right").unwrap()].rfind('\n').unwrap() + 1;
        assert_eq!(viewer.want().unwrap().offset, offset as u64);
        read_more(&view, &mut viewer);
        assert_eq!(viewer.line(), Some(row));
        assert_eq!(view.switch(Toggle::Raw, &mut viewer, sizes), None);
        read_more(&view, &mut viewer);
        assert_eq!(viewer.line(), Some(if raw { 25 } else { 26 }));
    }
}

#[test]
fn a_streamed_reload_jumps_when_the_saved_row_arrives_unless_the_reader_moved() {
    let sizes = Sizes {
        part: 32,
        window: 64,
        ahead: 0,
    };
    let line = "Only in a/longer: file\n";
    for (first, moved) in [(1, false), (84, false), (1, true)] {
        let mut view = DiffView::new(false);
        let mut viewer = Viewer::new(String::new(), sizes);
        view.take(&mut viewer, laid_with(&line.repeat(100), layout(false)));
        viewer.handle(Command::Top(84));
        read_more(&view, &mut viewer);
        assert!(view.reload(&mut viewer));
        let mut stream = StreamLayout::new(layout(false));
        view.append(&mut viewer, chunk(&mut stream, &line.repeat(first)));
        if first == 84 {
            let part = view.shown().unwrap().part(viewer.want().unwrap(), false);
            assert_eq!(viewer.take(part), Taken::Read);
            let bytes = u64::try_from(first * line.len()).unwrap();
            assert_eq!(viewer.want().unwrap().offset, bytes - sizes.part);
        }
        read_more(&view, &mut viewer);
        if moved {
            viewer.handle(Command::Top(0));
        }
        view.append(&mut viewer, chunk(&mut stream, &line.repeat(100 - first)));
        if !moved {
            let want = viewer.want().unwrap();
            assert_eq!(want.offset, 84 * u64::try_from(line.len()).unwrap());
            assert_eq!(want.length, sizes.part);
        }
        read_more(&view, &mut viewer);
        assert_eq!(viewer.line(), Some(if moved { 0 } else { 84 }));
    }
}

#[test]
fn a_live_switch_keeps_the_comparison_the_top_line_and_wrapping() {
    let mut view = DiffView::new(false);
    let mut viewer = Viewer::new(String::new(), SIZES);
    let mut stream = StreamLayout::new(layout(false));
    let token = view.token().clone();
    let mut printed = TWO_FILES.replace(" one", &format!(" {}", "x".repeat(256)));
    view.append(&mut viewer, chunk(&mut stream, &printed));
    read_more(&view, &mut viewer);
    assert!(!view.reload(&mut viewer));
    viewer.handle(Command::ToggleWrap);
    viewer.handle(Command::Top(5));
    for (toggle, raw, split, line) in [
        (Toggle::Raw, true, false, 6),
        (Toggle::Split, false, true, 3),
        (Toggle::Raw, true, true, 5),
        (Toggle::Raw, false, true, 3),
        (Toggle::Split, false, false, 4),
    ] {
        assert_eq!(view.switch(toggle, &mut viewer, SIZES), None);
        read_more(&view, &mut viewer);
        assert_eq!((view.raw(), view.split()), (raw, split));
        assert_eq!(viewer.line(), Some(line));
        view.append(&mut viewer, chunk(&mut stream, TWO_FILES));
        printed.push_str(TWO_FILES);
        read_more(&view, &mut viewer);
        assert_eq!(view.shown().unwrap(), &laid_with(&printed, layout(split)));
        assert_eq!(viewer.line(), Some(line));
        assert!(!viewer.wraps());
    }
    assert!(!token.is_cancelled());
    token.cancel();
    assert!(
        view.token().is_cancelled(),
        "the worker still has the same token"
    );
    view.finish_stream(&mut viewer);
    assert_eq!(viewer.line(), Some(4));
    assert_eq!(
        view.switch(Toggle::Split, &mut viewer, SIZES),
        Some(printed.into_bytes()),
        "a later switch uses the current theme"
    );
    assert!(!view.token().is_cancelled());
}

#[test]
fn a_reload_replaces_the_old_stream_only_when_output_arrives_or_finishes_empty() {
    let mut view = DiffView::new(true);
    let mut viewer = Viewer::new(String::new(), SIZES);
    let start = || StreamLayout::new(layout(true));
    view.append(&mut viewer, chunk(&mut start(), TWO_FILES));
    view.finish_stream(&mut viewer);
    read_more(&view, &mut viewer);
    viewer.handle(Command::Top(3));
    assert!(view.reload(&mut viewer));
    assert!(view.shown().is_none());
    assert!(view.cancel_reload(&mut viewer));
    assert_eq!(
        view.shown().unwrap().unified.as_slice(),
        TWO_FILES.as_bytes()
    );
    assert_eq!(viewer.line(), Some(3));
    assert!(view.reload(&mut viewer));
    let next = "one\ntwo\nthree\nfour\nfive\n";
    view.append(&mut viewer, chunk(&mut start(), next));
    read_more(&view, &mut viewer);
    assert!(!view.cancel_reload(&mut viewer));
    assert_eq!(view.shown().unwrap().unified.as_slice(), next.as_bytes());
    assert_eq!(viewer.line(), Some(3));
    view.finish_stream(&mut viewer);
    assert!(view.reload(&mut viewer));
    view.finish_stream(&mut viewer);
    read_more(&view, &mut viewer);
    assert_eq!(view.shown().unwrap(), &laid_with("", layout(true)));
    assert!(!viewer.loading() && !view.can_switch());
    assert_eq!(viewer.size(), Some(0));
}

#[test]
fn a_stream_compares_words_once_and_keeps_its_work_limit_across_chunks() {
    let mut stream = StreamLayout::new(layout(true));
    stream.work = 1;
    let file = "--- a\n+++ b\n@@ -1 +1 @@\n-same x\n+same y\n";
    let first = chunk(&mut stream, file);
    assert_eq!(stream.work, 0);
    assert_eq!(
        Output::Unified(first.text),
        laid_with(file, layout(false)).output
    );
    assert_eq!(first.sheet.rows, *split(file));
    let next = chunk(&mut stream, file);
    assert_eq!(pair(&next.sheet.rows.as_slice()[2])[0].runs(), []);
    let cancel = CancellationToken::new();
    cancel.cancel();
    assert!(
        stream
            .push(file.into(), &Formats::iso(), &TimeZone::UTC, &cancel)
            .is_none()
    );
}
