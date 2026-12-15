use noc_viewer::{Command, Sizes, Viewer};
use ratatui::style::Color;

use super::*;
use crate::DiffView;

/// A one-cell mark supplied by the caller, independent of its icon set.
const CLOCK: char = '@';

fn layout(width: u16, split: bool) -> Layout {
    let plain = Style::new();
    Layout {
        width,
        split,
        wrap: true,
        column: '│',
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

/// Each SGR sequence as `<…>`, a color of the palette as `<fgN>`, the ends of both as `</>`.
fn laid_out(unified: &str, width: u16, split: bool) -> String {
    readable(laid(unified, width, split).output)
}

fn laid(unified: &str, width: u16, split: bool) -> DiffShown {
    laid_with(unified, layout(width, split))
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
    let empty = laid("", 40, true);
    assert!(empty.output.is_empty() && empty.starts.is_empty());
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
fn with_icons_a_clock_stands_under_the_last_dash_and_the_time_under_the_path() {
    let unified = "--- a\t2026-12-14 09:18:43\n+++ b\t2026-12-14 09:18:43\n";
    let time = format!("  <2m{CLOCK}</> <2m2026-12-14 09:18:43</>");
    let clock = |width, split| Layout {
        clock: Some(CLOCK),
        ..layout(width, split)
    };
    let with = readable(laid_with(unified, clock(60, true)).output);
    assert_eq!(
        with.lines().nth(1).unwrap(),
        format!("{time}      │ {time}"),
        "{with}"
    );
    let narrow = readable(laid_with(unified, clock(30, true)).output);
    let rows: Vec<_> = narrow.lines().skip(1).collect();
    assert!(
        rows[0].starts_with(&format!("  <2m{CLOCK}</> <2m2026-12-"))
            && rows[1].starts_with("    <"),
        "wrapped, still under the path: {narrow}"
    );
    let without = readable(laid_with(unified, clock(60, false)).output);
    assert!(!without.contains(CLOCK), "{without}");
}

#[test]
fn each_line_of_diff_starts_on_a_row_that_tells_where_it_is_the_other_way() {
    let below = laid(TWO_FILES, 30, false);
    assert_eq!(below.starts, (0..9).collect::<Vec<_>>());
    let beside = laid(TWO_FILES, 56, true);
    assert_eq!(beside.starts, [0, 0, 2, 3, 4, 4, 5, 6, 7]);
    assert_eq!(beside.line_at(1), Some(0), "the times under the paths");
    let narrow = laid(TWO_FILES, 30, true);
    assert_eq!(narrow.starts[..3], [0, 0, 4], "the times wrapped");
    assert_eq!(beside.line_at(4), Some(4), "-two, not +2 beside it");
    assert_eq!(beside.line_at(6), Some(7));
    assert_eq!(
        beside.starts[below.line_at(5).unwrap()],
        4,
        "+2 beside -two"
    );
    let wrapped = "@@ -1,2 +1,2 @@\n-同 同 同 旧旧旧旧旧\n+同 同 同 新新新新新\n x\n";
    let shown = laid(wrapped, 25, true);
    assert_eq!(shown.starts, [0, 1, 1, 4]);
    assert_eq!(shown.line_at(3), Some(1), "a row the line wrapped to");
    assert_eq!(laid("", 30, true).line_at(0), None);
}

#[test]
fn wrapping_keeps_the_divider_after_a_composed_character() {
    let unified = "@@ -1 +1 @@\n a❤️bc\n";
    assert_eq!(
        laid_out(unified, 11, true),
        "<fg6m@@ -1 +1 @@</>\n<2m1</> a  │ <2m1</> a\n  ❤️ │   ❤️\n  bc │   bc\n"
    );
}

#[test]
fn unwrapped_columns_keep_one_row_per_pair_and_the_time_below_the_path() {
    let unified = "--- a/long/path\t2026-12-14 09:18:43\n+++ b\t2026-12-15 09:18:43\n\
                   @@ -1 +1 @@\n-ab\t中 │ old\n+ab\t中 │ new\n\\ No newline at end of file\n";
    let shown = laid_with(
        unified,
        Layout {
            wrap: false,
            clock: Some(CLOCK),
            ..layout(21, true)
        },
    );
    assert_eq!(shown.starts, [0, 0, 2, 3, 3, 4]);
    let rows = readable(shown.output);
    let lines: Vec<_> = rows.lines().collect();
    assert_eq!(lines.len(), 5, "{rows}");
    assert_eq!(lines[0], "<1m--- a/long/path</> │ <1m+++ b</>");
    assert!(lines[1].contains("09:18:43"), "{rows}");
    assert!(lines[3].contains("ab      中 │ "), "{rows}");
    assert!(lines[4].ends_with("\\ No newline at end of file"), "{rows}");
    assert_eq!(shown.pairs.len(), 4, "the hunk header spans the row");
}

#[test]
fn resizing_keeps_the_line_scrolled_to_while_the_new_layout_was_on_its_way() {
    let sizes = Sizes {
        part: 4096,
        window: 8192,
        ahead: 0,
    };
    let mut viewer = Viewer::new(String::new(), sizes);
    let mut view = DiffView::new(true);
    view.take(&mut viewer, laid(TWO_FILES, 56, true));
    viewer.take(view.shown().unwrap().part(viewer.want().unwrap()));
    let text = view.fit(30, true).unwrap();
    viewer.handle(Command::Top(4)); // The pair of lines containing "two" and "2".
    assert_eq!(viewer.line(), Some(4));
    let narrow = layout(30, true)
        .lay_out(text, None, &Formats::iso(), &TimeZone::UTC, view.token())
        .unwrap();
    view.take(&mut viewer, narrow);
    viewer.take(view.shown().unwrap().part(viewer.want().unwrap()));
    assert_eq!(
        viewer.line(),
        Some(6),
        "the file times now take two more rows"
    );
}

#[test]
fn a_layout_that_is_stopped_gives_nothing() {
    let cancel = CancellationToken::new();
    cancel.cancel();
    for split in [false, true] {
        let laid = layout(30, split).lay_out(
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
        laid_out("@@ -1 +1 @@\n-b\r\n+b\n", 20, false),
        "<fg6m@@ -1 +1 @@</>\n<fg1m-b</><fg1m<7m\u{fffd}</>\n<fg2m+b</>\n"
    );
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
