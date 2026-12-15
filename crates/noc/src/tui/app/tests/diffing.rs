use std::assert_matches;

use noc_diff::DiffShown;

use super::*;
use crate::tui::window::Tone;

/// An app on `/srv`, which holds the directory `d` and the files `a` and `b`, with the cursor
/// of the left panel on `a`, and of the right one on `b`.
fn on_two_files() -> App {
    let (mut app, effects) = App::new(Path::new("/srv"), Path::new("/home/me"), &config());
    let entries = vec![file("a", 1), file("b", 2), dir("d")];
    answer(&mut app, effects, &Listing::Dir(entries));
    keys(&mut app, &["j", "j"]);
    app.active = Side::Right;
    keys(&mut app, &["j", "j", "j"]);
    app.active = Side::Left;
    app
}

/// The only effect, which must run `diff`.
fn diff_request(effects: Vec<Effect>) -> DiffRequest {
    match one(effects) {
        Effect::Diff(request) => request,
        other => panic!("expected a comparison, got {other:?}"),
    }
}

/// Copy in the question that `effects`, none, wait for, before what is on a host is copied here.
fn copy_first(app: &mut App, effects: &[Effect]) -> Vec<Effect> {
    assert!(effects.is_empty(), "{effects:?}");
    assert_matches!(
        app.dialog_in_front().map(|open| &open.purpose),
        Some(Purpose::DiffCopy { .. })
    );
    keys(app, &["enter"])
}

/// The tone of the dialog in front, if one is.
fn dialog_tone(app: &App) -> Option<Tone> {
    app.dialog_in_front().map(|open| open.dialog.tone())
}

/// What `diff` printed, `output`, as it shows, as wide as the screen of an app that has not been
/// told its size, and nothing on stderr.
fn printed(output: &[u8]) -> DiffShown {
    DiffShown {
        output: output.to_vec(),
        unified: output.to_vec(),
        starts: Vec::new(),
        width: 79,
        wrap: true,
        pairs: Vec::new(),
        trouble: None,
    }
}

/// `unified`, what `diff` printed, as `f d` lays it out in lines `width` cells wide, side by
/// side where `split`, in ISO formats, UTC, and the colors and the icons of the theme of `app`.
fn laid(app: &App, unified: &[u8], width: u16, split: bool) -> DiffShown {
    laid_with(app.theme.diff_layout(width, split, true), unified)
}

fn laid_with(layout: Layout, unified: &[u8]) -> DiffShown {
    layout
        .lay_out(
            unified.to_vec(),
            None,
            &noc_locale::Formats::iso(),
            &TimeZone::UTC,
            &CancellationToken::new(),
        )
        .unwrap()
}

/// Complete a layout from the kept output, without running `diff` again.
fn finish_layout(app: &mut App, effects: Vec<Effect>) {
    let Effect::ShowDiff {
        id,
        layout,
        unified,
        ..
    } = one(effects)
    else {
        panic!("expected the diff laid out again");
    };
    assert!(app.diffed(id, Ok(laid_with(layout, &unified))).is_empty());
}

#[test]
fn f_d_shows_what_differs_between_the_entries_under_both_cursors_in_their_colors() {
    let mut app = on_two_files();
    let request = diff_request(keys(&mut app, &["f", "d"]));
    assert_eq!(
        (request.left, request.right, request.copies),
        (local("/srv/a"), local("/srv/b"), Vec::new())
    );
    assert!(request.host.is_none());
    assert!(request.names.is_none());
    assert_eq!(app.context(), Context::Viewer);
    let text = screen_of(&mut app, 12);
    assert!(text.contains("/srv/a ↔ /srv/b"), "{text}");
    assert!(app.read_more().is_empty(), "it waits for diff");
    let output = b"--- /srv/a\n+++ /srv/b\n\x1b[31m-one\x1b[0m\n\x1b[32m+two\x1b[0m\n";
    assert!(app.diffed(request.id, Ok(printed(output))).is_empty());
    let text = screen_of(&mut app, 12);
    assert!(text.contains("-one") && text.contains("+two"), "{text}");
    assert!(
        !text.contains("[31m") && !text.contains('\u{fffd}'),
        "{text}"
    );
    app.handle(action(Action::Cancel));
    assert_eq!(app.context(), Context::Panel);
    assert!(
        request.cancel.is_cancelled(),
        "closed, it stops nothing more"
    );
}

/// The only effect, which must lay out what `diff` printed again.
fn shown_again(effects: Vec<Effect>) -> (u64, Vec<u8>, bool, CancellationToken) {
    match one(effects) {
        Effect::ShowDiff {
            id,
            unified,
            layout,
            cancel,
        } => (id, unified, layout.split, cancel),
        other => panic!("expected the diff again, got {other:?}"),
    }
}

#[test]
fn ctrl_w_v_shows_what_diff_printed_side_by_side_and_back_again() {
    let mut app = on_two_files();
    app.config.diff.split = true;
    let request = diff_request(keys(&mut app, &["f", "d"]));
    assert!(request.layout.split, "as [diff] split says");
    assert!(keys(&mut app, &["ctrl-w", "v"]).is_empty(), "it waits");
    let beside = DiffShown {
        unified: b"-a\n+b\n".to_vec(),
        ..printed(b"beside\n")
    };
    app.diffed(request.id, Ok(beside));
    let (id, unified, split, cancel) = shown_again(keys(&mut app, &["ctrl-w", "v"]));
    assert_eq!((unified.as_slice(), split), (&b"-a\n+b\n"[..], false));
    let viewer = &app.viewing.as_ref().unwrap().viewer;
    assert!(viewer.loading() && viewer.wraps(), "wrapped, as it was");
    assert!(
        keys(&mut app, &["ctrl-w", "v"]).is_empty(),
        "it waits again"
    );
    assert!(app.diffed(request.id, Ok(printed(b"late\n"))).is_empty());
    let below = DiffShown {
        unified,
        ..printed(b"below\n")
    };
    assert!(app.diffed(id, Ok(below)).is_empty());
    let text = screen_of(&mut app, 12);
    assert!(text.contains("below") && !text.contains("late"), "{text}");
    keys(&mut app, &["f2"]);
    let (_, unified, split, waiting) = shown_again(keys(&mut app, &["ctrl-w", "v"]));
    assert_eq!((unified.as_slice(), split), (&b"-a\n+b\n"[..], true));
    assert!(
        !app.viewing.as_ref().unwrap().viewer.wraps(),
        "cut, as F2 left it"
    );
    app.handle(action(Action::Cancel));
    assert!(waiting.is_cancelled() && !cancel.is_cancelled());
    assert_eq!(app.context(), Context::Panel);
}

#[test]
fn f8_switches_as_ctrl_w_v_and_the_bar_shows_it_only_where_it_can() {
    let f8 = |app: &App| app.fkey_actions()[7].clone();
    let mut app = on_two_files();
    let request = diff_request(keys(&mut app, &["f", "d"]));
    assert_eq!(f8(&app), None, "it waits");
    let below = DiffShown {
        unified: b"-a\n+b\n".to_vec(),
        ..printed(b"below\n")
    };
    app.diffed(request.id, Ok(below));
    assert_eq!(f8(&app), Some((Action::ToggleSplit, "Split".to_owned())));
    assert!(screen_of(&mut app, 12).contains("8Split"));
    let (id, unified, split, _) = shown_again(keys(&mut app, &["f8"]));
    assert_eq!((unified.as_slice(), split), (&b"-a\n+b\n"[..], true));
    let beside = DiffShown {
        unified,
        ..printed(b"beside\n")
    };
    app.diffed(id, Ok(beside));
    assert_eq!(f8(&app), Some((Action::ToggleSplit, "Unsplit".to_owned())));
    app.handle(action(Action::Cancel));

    // Nothing that differs, and a file viewed.
    let request = diff_request(keys(&mut app, &["f", "d"]));
    app.diffed(request.id, Ok(printed(b"")));
    assert_eq!(f8(&app), None);
    app.handle(action(Action::Cancel));
    keys(&mut app, &["f3"]);
    assert_eq!(app.context(), Context::Viewer);
    assert_eq!(f8(&app), None);
}

#[test]
fn ctrl_w_v_lays_out_what_diff_printed_in_the_colors_of_the_theme_now() {
    let mut app = on_two_files();
    let request = diff_request(keys(&mut app, &["f", "d"]));
    assert!(!request.layout.split);
    let shown = DiffShown {
        unified: b"-a\n".to_vec(),
        ..printed(b"\x1b[31m-a\x1b[0m\n")
    };
    app.diffed(request.id, Ok(shown));
    assert_eq!(request.layout.colors, app.theme.diff);
    assert_eq!(request.layout.clock.is_some(), app.config.ui.icons);
    app.config.ui.theme = "catppuccin-latte".to_owned();
    app.config.ui.icons = !app.config.ui.icons;
    app.set_color_depth(ColorDepth::Indexed);
    let effects = keys(&mut app, &["ctrl-w", "v"]);
    assert_matches!(
        &effects[..],
        [Effect::ShowDiff { unified, layout, .. }]
            if unified == b"-a\n" && layout.split && layout.colors == app.theme.diff
                && layout.clock == app.config.ui.icons.then_some(glyphs::CLOCK)
                && layout.column == glyphs::COLUMN,
        "in the colors and the icons of the theme now"
    );
    assert_ne!(request.layout.colors, app.theme.diff);
}

#[test]
fn r_compares_the_same_two_again_as_they_show_up_to_the_line_on_top() {
    let mut app = on_two_files();
    let request = diff_request(keys(&mut app, &["f", "d"]));
    assert!(keys(&mut app, &["shift-r"]).is_empty(), "it waits");
    app.diffed(request.id, Ok(printed(b"")));
    let first = diff_request(keys(&mut app, &["shift-r"]));
    assert!(!screen_of(&mut app, 12).contains("No differences."));
    let lines: Vec<u8> = (1..=40)
        .flat_map(|n| format!("-{n}\n").into_bytes())
        .collect();
    let shown = |lines: &[u8]| DiffShown {
        unified: lines.to_vec(),
        ..printed(lines)
    };
    app.diffed(first.id, Ok(shown(&lines)));
    let (id, unified, ..) = shown_again(keys(&mut app, &["f8"]));
    app.diffed(id, Ok(shown(&unified)));
    keys(&mut app, &["j", "j", "j"]);
    let again = diff_request(keys(&mut app, &["shift-r"]));
    assert_eq!(
        (again.left, again.right, again.layout.split),
        (local("/srv/a"), local("/srv/b"), true),
        "the same two, as they show"
    );
    assert!(keys(&mut app, &["shift-r"]).is_empty(), "it waits again");
    assert!(app.diffed(id, Ok(printed(b"late\n"))).is_empty());
    app.diffed(again.id, Ok(shown(&lines)));
    let text = screen_of(&mut app, 12);
    assert!(text.lines().nth(1).unwrap().starts_with("\"-4 "), "{text}");
    app.handle(action(Action::Cancel));
    assert!(again.cancel.is_cancelled());
}

#[test]
fn r_that_fails_shows_what_the_viewer_showed_before() {
    let mut app = on_two_files();
    let request = diff_request(keys(&mut app, &["f", "d"]));
    let partly = DiffShown {
        trouble: Some("diff: /srv/b/x: Permission denied".to_owned()),
        ..printed(b"-a\n")
    };
    app.diffed(request.id, Ok(partly));
    let again = diff_request(keys(&mut app, &["shift-r"]));
    app.diffed(again.id, Err("diff is not installed".to_owned().into()));
    app.handle(action(Action::Cancel));
    assert_eq!(app.context(), Context::Viewer);
    assert!(again.cancel.is_cancelled());
    let text = screen_of(&mut app, 12);
    assert!(
        text.contains("Not all compared") && text.contains("-a"),
        "{text}"
    );
    diff_request(keys(&mut app, &["shift-r"]));
}

#[test]
fn r_copies_what_is_on_a_host_again_without_asking() {
    let mut app = on_a_host_and_here();
    let effects = keys(&mut app, &["f", "d"]);
    let (id, ..) = copy_job(copy_first(&mut app, &effects));
    let request = diff_request(app.job_event(id, JobEvent::Finished { complete: true }));
    let names = request.names.unwrap();
    app.diffed(request.id, Ok(printed(b"-a\n")));
    let (id, sources, ..) = copy_job(keys(&mut app, &["shift-r"]));
    assert_eq!(sources, [remote("web", "/home/deploy/notes")]);
    assert!(app.dialog_in_front().is_none());
    let effects = app.job_event(id, JobEvent::Finished { complete: false });
    assert_matches!(&effects[..], [Effect::RemoveCopies(_)]);
    assert_eq!(app.context(), Context::Viewer);
    assert!(screen_of(&mut app, 12).contains("-a"), "as before");
    let (id, ..) = copy_job(keys(&mut app, &["shift-r"]));
    let again = diff_request(app.job_event(id, JobEvent::Finished { complete: true }));
    let fresh = again.names.unwrap();
    assert_eq!(fresh.shown, names.shown);
    assert_ne!(fresh.printed, names.printed, "a new copy");
}

#[test]
fn esc_while_it_waits_stops_the_program_and_its_answer_goes_nowhere() {
    let mut app = on_two_files();
    let request = diff_request(keys(&mut app, &["f", "d"]));
    app.handle(action(Action::Cancel));
    assert!(request.cancel.is_cancelled());
    assert_eq!(app.context(), Context::Panel);
    assert!(app.diffed(request.id, Ok(printed(b"-a\n"))).is_empty());
    assert_eq!(app.context(), Context::Panel);
}

#[test]
fn the_same_say_so_in_the_viewer_and_a_failure_says_why() {
    let mut app = on_two_files();
    let request = diff_request(keys(&mut app, &["f", "d"]));
    app.diffed(request.id, Ok(printed(b"")));
    assert_eq!(app.context(), Context::Viewer);
    assert!(
        keys(&mut app, &["ctrl-w", "v"]).is_empty(),
        "nothing to show the other way"
    );
    let text = screen_of(&mut app, 12);
    assert!(
        text.lines().nth(1).unwrap().contains("▌ i No differences."),
        "{text}"
    );
    assert!(!text.contains("(EOF)"), "{text}");
    app.handle(action(Action::Cancel));
    assert_eq!(app.context(), Context::Panel);

    let request = diff_request(keys(&mut app, &["f", "d"]));
    let reason = "diff is not installed".to_owned().into();
    app.diffed(request.id, Err(reason));
    assert!(app.viewing.is_some(), "the error covers the viewer");
    let text = screen_of(&mut app, 12);
    assert!(
        shows_problem(
            &text,
            "Cannot compare",
            Some("/srv/a ↔ /srv/b"),
            "diff is not installed"
        ),
        "{text}"
    );

    app.handle(action(Action::Cancel));
    assert_eq!(app.context(), Context::Panel);
}

#[test]
fn a_partial_comparison_keeps_its_warning_above_the_text_when_scrolled_or_split() {
    let mut app = on_two_files();
    let request = diff_request(keys(&mut app, &["f", "d"]));
    let output = b"-a\n+b\n-c\n+d\n-e\n+f\n";
    let partly = Ok(DiffShown {
        trouble: Some("diff: /srv/b/x: Permission denied\x1b[2J".to_owned()),
        ..printed(output)
    });
    app.diffed(request.id, partly);
    assert_eq!(app.context(), Context::Viewer);
    let warning = "▌ ! Not all compared: diff: /srv/b/x: Permission denied?[2J";
    let before = screen(&mut app);
    assert!(before.lines().nth(1).unwrap().contains(warning), "{before}");
    assert!(before.lines().nth(2).unwrap().contains("-a"), "{before}");
    assert!(!before.contains("+f"), "{before}");
    assert_eq!(app.scroll_bars()[0].1.area().y, 2);
    keys(&mut app, &["j"]);
    let after = screen(&mut app);
    assert!(after.lines().nth(1).unwrap().contains(warning), "{after}");
    assert!(after.contains("+f") && !after.contains("-a"), "{after}");

    let (id, unified, ..) = shown_again(keys(&mut app, &["ctrl-w", "v"]));
    let split = DiffShown {
        unified,
        ..printed(b"beside\n")
    };
    app.diffed(id, Ok(split));
    let text = screen(&mut app);
    assert!(text.lines().nth(1).unwrap().contains(warning), "{text}");
    assert!(text.lines().nth(2).unwrap().contains("beside"), "{text}");
}

#[test]
fn what_diff_printed_fits_the_viewer_side_by_side() {
    let mut app = on_two_files();
    let request = diff_request(keys(&mut app, &["f", "d"]));
    let unified = b"diff -r -u /srv/a /srv/b\n\
        --- /srv/a\t2026-12-14 09:18:43.018000000 +0300\n\
        +++ /srv/b\t2026-12-15 09:21:43.524000000 +0300\n@@ -98,3 +98,4 @@\n \
        one\n-two\n+2\n three\n+a line too long for its column\n";
    app.resized(56);
    app.diffed(request.id, Ok(laid(&app, unified, 55, true)));
    let mut terminal = Terminal::new(TestBackend::new(56, 12)).unwrap();
    terminal
        .draw(|frame| app.render(frame, Instant::now(), &TimeZone::UTC))
        .unwrap();
    insta::assert_snapshot!(terminal.backend());
}

#[test]
fn f2_cuts_both_columns_and_scrolls_their_text_together() {
    let mut app = on_two_files();
    app.config.diff.split = true;
    app.resized(26);
    let request = diff_request(keys(&mut app, &["f", "d"]));
    let unified = b"@@ -1,2 +1,3 @@\n-abcdefghij old\n+abcdefghij new\n x\n+abcdefghij alone\n";
    app.diffed(request.id, Ok(laid_with(request.layout, unified)));
    let mut terminal = Terminal::new(TestBackend::new(26, 12)).unwrap();
    let mut draw = |app: &mut App| {
        terminal
            .draw(|frame| app.render(frame, Instant::now(), &TimeZone::UTC))
            .unwrap();
        terminal.backend().to_string()
    };
    let wrapped = draw(&mut app);
    assert!(wrapped.contains("1 abcdefghi │ 1 abcdefghi"), "{wrapped}");
    let effects = keys(&mut app, &["f2"]);
    finish_layout(&mut app, effects);
    let cut = draw(&mut app);
    assert!(cut.contains("1 abcdefgh» │ 1 abcdefgh»"), "{cut}");
    assert!(cut.lines().nth(3).unwrap().contains("2 x         │ 2 x"));
    assert!(cut.contains("            │ 3 abcdefgh»"), "{cut}");
    assert!(keys(&mut app, &["l"]).is_empty());
    let shifted = draw(&mut app);
    assert!(shifted.contains("1 «cdefghi» │ 1 «cdefghi»"), "{shifted}");
    keys(&mut app, &["h"]);
    assert_eq!(draw(&mut app), cut);
    keys(&mut app, &["z", "shift-l"]);
    let half = draw(&mut app);
    assert!(half.contains("1 «fghij o» │ 1 «fghij n»"), "{half}");
    keys(&mut app, &["z", "e"]);
    let end = draw(&mut app);
    assert!(end.contains("1 «ij old   │ 1 «ij new"), "{end}");
    assert!(end.contains("            │ 3 «ij alone"), "{end}");
    keys(&mut app, &["z", "s"]);
    assert_eq!(draw(&mut app), cut);
    let effects = keys(&mut app, &["f2"]);
    finish_layout(&mut app, effects);
    assert_eq!(draw(&mut app), wrapped);
}

#[test]
fn a_wide_grapheme_in_a_cut_line_does_not_move_the_other_column() {
    let mut app = on_two_files();
    app.config.diff.split = true;
    app.resized(26);
    let request = diff_request(keys(&mut app, &["f", "d"]));
    let unified = "@@ -1 +1 @@\n-❤️abcdefghi\n+abcdefghijk\n";
    app.diffed(
        request.id,
        Ok(laid_with(request.layout, unified.as_bytes())),
    );
    let effects = keys(&mut app, &["f2"]);
    finish_layout(&mut app, effects);
    let mut terminal = Terminal::new(TestBackend::new(26, 8)).unwrap();
    terminal
        .draw(|frame| app.render(frame, Instant::now(), &TimeZone::UTC))
        .unwrap();
    let cells = terminal.backend().buffer();
    assert_eq!(cells[(12, 2)].symbol(), "│", "{:?}", terminal.backend());
    assert_eq!(cells[(16, 2)].symbol(), "a");
}

#[test]
fn only_the_latest_width_and_wrapping_apply_and_f8_and_r_keep_them() {
    let mut app = on_two_files();
    app.config.diff.split = true;
    let request = diff_request(keys(&mut app, &["f", "d"]));
    let unified = thirty_changed();
    app.diffed(request.id, Ok(laid_with(request.layout, &unified)));
    let (old, _, cancel) = laid_again(keys(&mut app, &["f2"]));
    assert!(keys(&mut app, &["f2"]).is_empty());
    assert!(cancel.is_cancelled());
    assert!(app.diffed(old, Ok(printed(b"late\n"))).is_empty());
    let (_, _, cancel) = laid_again(app.resized(18));
    let effects = keys(&mut app, &["f2"]);
    assert!(cancel.is_cancelled());
    keys(&mut app, &["j"; 10]);
    finish_layout(&mut app, effects);
    let [top, next] = on_top(&mut app);
    assert!(top.starts_with("10 old» │ 10 new»"), "{top}");
    assert!(next.starts_with("11 old» │ 11 new»"), "{next}");
    for _ in 0..2 {
        let effects = keys(&mut app, &["f8"]);
        finish_layout(&mut app, effects);
    }
    assert_eq!(on_top(&mut app)[0], top);
    let again = diff_request(keys(&mut app, &["shift-r"]));
    assert!(again.layout.split && !again.layout.wrap);
    app.diffed(again.id, Ok(laid_with(again.layout, &unified)));
    assert_eq!(on_top(&mut app)[0], top);
    let effects = app.resized(80);
    finish_layout(&mut app, effects);
    assert!(on_top(&mut app)[0].starts_with("10 old 10"));
}

#[test]
fn what_diff_printed_shows_in_the_colors_of_the_theme() {
    let mut app = on_two_files();
    app.config.ui.theme = "catppuccin-mocha".to_owned();
    app.set_color_depth(ColorDepth::TrueColor);
    let request = diff_request(keys(&mut app, &["f", "d"]));
    let unified = b"@@ -1 +1 @@\n-let x = 1;\n+let y = 1;\n";
    assert_eq!(request.layout.colors, app.theme.diff);
    app.diffed(request.id, Ok(laid(&app, unified, 39, false)));
    let mut terminal = Terminal::new(TestBackend::new(40, 8)).unwrap();
    terminal
        .draw(|frame| app.render(frame, Instant::now(), &TimeZone::UTC))
        .unwrap();
    let buffer = terminal.backend().buffer();
    let (diff, panel) = (app.theme.diff, app.theme.panel);
    let style = |x: u16| (buffer[(x, 2)].fg, buffer[(x, 2)].bg);
    assert_eq!(buffer[(0, 2)].symbol(), "-", "{:?}", terminal.backend());
    assert_eq!(style(1), (diff.removed.fg.unwrap(), panel.bg.unwrap()));
    let word = (diff.removed_word.fg.unwrap(), diff.removed_word.bg.unwrap());
    assert_eq!((buffer[(5, 2)].symbol(), style(5)), ("x", word));
    assert_eq!(style(6), style(1), "the line goes on as it was");
    assert_eq!(buffer[(5, 3)].bg, diff.added_word.bg.unwrap());
}

#[test]
fn a_long_warning_wraps_above_the_diff_and_its_scroll_bar_as_the_viewer_resizes() {
    let mut app = on_two_files();
    let request = diff_request(keys(&mut app, &["f", "d"]));
    let reason = "diff: /srv/123456789012345678901234567890/private: Permission denied";
    let partial = DiffShown {
        trouble: Some(reason.to_owned()),
        ..printed(b"-a\n+b\n-c\n+d\n-e\n+f\n")
    };
    app.diffed(request.id, Ok(partial));
    let draw = |app: &mut App, width, height| {
        let mut terminal = Terminal::new(TestBackend::new(width, height)).unwrap();
        terminal
            .draw(|frame| app.render(frame, Instant::now(), &TimeZone::UTC))
            .unwrap();
        terminal.backend().to_string()
    };
    let text = draw(&mut app, 40, 9);
    let rows: Vec<_> = text.lines().collect();
    assert!(rows[1].contains("▌ ! Not all compared: diff:"), "{text}");
    assert!(
        rows[2].contains("▌   /srv/123456789012345678901234567890▐"),
        "{text}"
    );
    assert!(
        rows[3].contains("▌   /private: Permission denied"),
        "{text}"
    );
    assert!(rows[4].contains("-a"), "{text}");
    assert_eq!(app.scroll_bars()[0].1.area().y, 4);
    keys(&mut app, &["j"]);
    let scrolled = draw(&mut app, 40, 9);
    let after: Vec<_> = scrolled.lines().collect();
    assert_eq!(&rows[1..4], &after[1..4]);
    assert!(after[4].contains("+b"), "{scrolled}");

    let short = draw(&mut app, 40, 6);
    assert!(short.lines().nth(2).unwrap().contains("»▐"), "{short}");
    assert!(short.lines().nth(3).unwrap().contains("+b"), "{short}");
    let tiny = draw(&mut app, 5, 9);
    assert!(tiny.lines().nth(2).unwrap().contains("+b"), "{tiny}");
    let wide = screen(&mut app);
    assert!(wide.lines().nth(1).unwrap().contains(reason), "{wide}");
    assert_eq!(app.scroll_bars()[0].1.area().y, 2);
}

/// What `diff` printed of 30 lines taken out, `old 1` to `old 30`, each with the line put in in
/// its place, `new 1` to `new 30`.
fn thirty_changed() -> Vec<u8> {
    let mut unified = b"@@ -1,30 +1,30 @@\n".to_vec();
    for (mark, word) in [('-', "old"), ('+', "new")] {
        for n in 1..=30 {
            unified.extend(format!("{mark}{word} {n}\n").bytes());
        }
    }
    unified
}

/// The only effect, which must lay out what `diff` printed again side by side: its job, how
/// wide, and what stops it.
fn laid_again(effects: Vec<Effect>) -> (u64, u16, CancellationToken) {
    match one(effects) {
        Effect::ShowDiff {
            id,
            layout: Layout {
                split: true, width, ..
            },
            cancel,
            ..
        } => (id, width, cancel),
        other => panic!("expected the diff laid out side by side again, got {other:?}"),
    }
}

/// The first two rows of the text of the viewer, without the quotes of the screen.
fn on_top(app: &mut App) -> [String; 2] {
    let screen = screen_of(app, 12);
    let row = |index| {
        screen
            .lines()
            .nth(index)
            .unwrap()
            .trim_matches('"')
            .to_owned()
    };
    [row(1), row(2)]
}

#[test]
fn a_new_width_lays_out_what_shows_side_by_side_again_the_same_line_of_diff_on_top() {
    let mut app = on_two_files();
    app.config.diff.split = true;
    let request = diff_request(keys(&mut app, &["f", "d"]));
    assert_eq!(request.layout.width, 79, "the screen but the scroll bar");
    let unified = thirty_changed();
    assert!(
        app.diffed(request.id, Ok(laid(&app, &unified, 79, true)))
            .is_empty()
    );
    keys(&mut app, &["j"; 10]);
    let before = on_top(&mut app);
    assert!(before[0].starts_with("10 old 10"), "{before:?}");

    let (first, width, cancel) = laid_again(app.resized(18));
    assert_eq!(width, 17);
    assert!(app.resized(18).is_empty(), "laid out for it already");
    assert!(!app.viewing.as_ref().unwrap().viewer.loading(), "no dots");
    assert_eq!(on_top(&mut app), before, "as it was meanwhile");
    let (second, width, wider) = laid_again(app.resized(30));
    assert_eq!(width, 29);
    assert!(cancel.is_cancelled(), "no longer wanted");
    assert!(
        app.diffed(first, Ok(laid(&app, &unified, 17, true)))
            .is_empty()
    );
    assert_eq!(on_top(&mut app), before, "too late");
    let (third, _, _) = laid_again(app.resized(18));
    assert!(wider.is_cancelled());
    app.diffed(second, Ok(laid(&app, &unified, 29, true)));
    assert_eq!(on_top(&mut app), before, "too late");

    assert!(
        app.diffed(third, Ok(laid(&app, &unified, 17, true)))
            .is_empty()
    );
    let narrow = on_top(&mut app);
    assert!(
        narrow[0].starts_with("10 old  │ 10 new") && narrow[1].starts_with("   10   │    10"),
        "{narrow:?}"
    );
    let (back, ..) = laid_again(app.resized(80));
    let (_, _, cancel) = laid_again(app.resized(70));
    assert!(app.resized(18).is_empty(), "as it is laid out");
    assert!(cancel.is_cancelled());
    assert!(
        app.diffed(back, Ok(laid(&app, &unified, 79, true)))
            .is_empty()
    );
    assert_eq!(on_top(&mut app), narrow, "stopped");
}

#[test]
fn one_below_the_other_a_new_width_lays_out_nothing_and_esc_or_r_stop_a_layout() {
    let mut app = on_two_files();
    let request = diff_request(keys(&mut app, &["f", "d"]));
    let unified = thirty_changed();
    app.diffed(request.id, Ok(laid(&app, &unified, 79, false)));
    assert!(
        app.resized(40).is_empty(),
        "the viewer wraps or cuts the lines"
    );
    let (id, width, _) = laid_again(keys(&mut app, &["f8"]));
    assert_eq!(width, 39);
    assert!(app.resized(60).is_empty(), "it waits");
    let (_, width, cancel) = laid_again(app.diffed(id, Ok(laid(&app, &unified, 39, true))));
    assert_eq!(width, 59, "come for another width");
    keys(&mut app, &["esc"]);
    assert!(cancel.is_cancelled());

    app.config.diff.split = true;
    let request = diff_request(keys(&mut app, &["f", "d"]));
    app.diffed(request.id, Ok(laid(&app, &unified, 59, true)));
    let (_, _, cancel) = laid_again(app.resized(50));
    let again = diff_request(keys(&mut app, &["shift-r"]));
    assert!(cancel.is_cancelled());
    assert_eq!(again.layout.width, 49);
    app.resized(40);
    app.diffed(again.id, Err("diff is not installed".to_owned().into()));
    let (_, width, _) = laid_again(app.handle(action(Action::Cancel)));
    assert_eq!(width, 39, "what showed before, for the screen now");
}

#[test]
fn under_the_log_it_fits_once_back_and_a_layout_that_failed_waits_for_another_width() {
    let mut app = on_two_files();
    app.about.files = Some(files());
    app.config.diff.split = true;
    let request = diff_request(keys(&mut app, &["f", "d"]));
    let unified = thirty_changed();
    app.diffed(request.id, Ok(laid(&app, &unified, 79, true)));
    app.handle(action(Action::ViewLog));
    assert!(app.resized(40).is_empty(), "under the log");
    let (id, width, _) = laid_again(app.handle(action(Action::Cancel)));
    assert_eq!(width, 39, "once on screen again");
    app.handle(action(Action::ViewLog));
    assert!(
        app.diffed(id, Ok(laid(&app, &unified, 39, true)))
            .is_empty()
    );
    assert!(app.handle(action(Action::Cancel)).is_empty());
    let [_, pair] = on_top(&mut app);
    assert_eq!(pair.find('│'), Some(19), "laid out under the log: {pair}");

    let (id, ..) = laid_again(app.resized(50));
    assert!(
        app.diffed(id, Err("it panicked".to_owned().into()))
            .is_empty()
    );
    assert!(app.dialog_in_front().is_none(), "nothing to say");
    assert!(app.resized(50).is_empty(), "not again for the same width");
    assert_eq!(on_top(&mut app)[1], pair, "as it was");
    let (_, width, _) = laid_again(app.resized(60));
    assert_eq!(width, 59);
}

#[test]
fn ctrl_w_v_shows_the_same_line_of_diff_on_top_both_ways() {
    let mut app = on_two_files();
    let request = diff_request(keys(&mut app, &["f", "d"]));
    let unified = thirty_changed();
    app.diffed(request.id, Ok(laid(&app, &unified, 79, false)));
    keys(&mut app, &["j"; 40]);
    let [shown, _] = on_top(&mut app);
    assert!(shown.starts_with("+new 10"), "{shown}");
    let (id, ..) = laid_again(keys(&mut app, &["ctrl-w", "v"]));
    app.diffed(id, Ok(laid(&app, &unified, 79, true)));
    let [beside, _] = on_top(&mut app);
    assert!(beside.starts_with("10 old 10"), "beside -old 10: {beside}");
    let (id, ..) = shown_again(keys(&mut app, &["f8"]));
    app.diffed(id, Ok(laid(&app, &unified, 79, false)));
    let [below, _] = on_top(&mut app);
    assert!(below.starts_with("-old 10"), "the left one: {below}");
}

/// The files of a run, as About tells them, the log among them.
fn files() -> crate::tui::help::Files {
    crate::tui::help::Files {
        home: PathBuf::from("/home/me"),
        config: PathBuf::from("/home/me/.config/noc/config.toml"),
        hosts: PathBuf::from("/home/me/.config/noc/hosts.toml"),
        workspaces: PathBuf::from("/home/me/.local/share/noc/workspaces.toml"),
        history: PathBuf::from("/home/me/.local/state/noc/history.toml"),
        recent: PathBuf::from("/home/me/.local/state/noc/recent.toml"),
        log: Ok(PathBuf::from("/home/me/.local/state/noc/logs/noc.log")),
    }
}

#[test]
fn under_the_log_it_shows_what_came() {
    let mut app = on_two_files();
    app.about.files = Some(files());
    for (output, shown) in [(&b""[..], "No differences."), (b"-a\n", "-a")] {
        let request = diff_request(keys(&mut app, &["f", "d"]));
        app.handle(action(Action::ViewLog));
        assert!(app.diffed(request.id, Ok(printed(output))).is_empty());
        app.handle(action(Action::Cancel));
        assert_eq!(app.context(), Context::Viewer, "{output:?}");
        let text = screen_of(&mut app, 12);
        assert!(text.contains(shown), "{text}");
        app.handle(action(Action::Cancel));
    }
}

#[test]
fn another_comparison_aborts_the_copy_of_the_one_before() {
    let mut app = on_a_host_and_here();
    let effects = keys(&mut app, &["f", "d"]);
    let Effect::Copy(CopyRequest { id, cancel, .. }) = one(copy_first(&mut app, &effects)) else {
        panic!("expected a copy job");
    };
    app.diff();
    assert!(cancel.is_cancelled());
    let effects = app.job_event(id, JobEvent::Finished { complete: false });
    assert_matches!(&effects[..], [Effect::RemoveCopies(_)]);
}

#[test]
fn only_two_files_or_two_directories_compare_and_ctrl_x_takes_the_other_first() {
    let mut app = on_two_files();
    keys(&mut app, &["k"]);
    assert!(
        keys(&mut app, &["f", "d"]).is_empty(),
        "a directory and a file"
    );
    assert_eq!(dialog_tone(&app), Some(Tone::Warning));
    assert!(screen_of(&mut app, 12).contains("Diff compares two files, or two directories."));
    app.handle(action(Action::Cancel));
    assert!(!app.command_status(Action::Diff).enabled);
    keys(&mut app, &["k"]);
    assert!(keys(&mut app, &["f", "d"]).is_empty(), "nothing on ..");
    assert_eq!(dialog_tone(&app), Some(Tone::Warning));
    assert!(screen_of(&mut app, 12).contains("Nothing to compare"));
    app.handle(action(Action::Cancel));
    assert_eq!(app.context(), Context::Panel);
    // A directory with a directory, and with Ctrl+x, the other panel's first.
    keys(&mut app, &["j"]);
    app.active = Side::Right;
    keys(&mut app, &["g", "g", "j"]);
    app.active = Side::Left;
    assert!(app.command_status(Action::Diff).enabled);
    let request = diff_request(on_other(&mut app, Action::Diff));
    assert_eq!(
        (request.left, request.right),
        (local("/srv/d"), local("/srv/d"))
    );
}

/// An app whose left panel is on `web:/home/deploy`, which holds `notes` and `current`, a
/// symlink to a directory, and whose right panel is on `/`, which holds `notes` and `app`.
fn on_a_host_and_here() -> App {
    let (mut app, _) = on_a_host();
    app.active = Side::Right;
    let effects = app.handle(action(Action::Reload));
    answer(
        &mut app,
        effects,
        &Listing::Dir(vec![dir("app"), file("notes", 3)]),
    );
    keys(&mut app, &["j", "j"]);
    app.active = Side::Left;
    app
}

#[test]
fn what_is_on_a_host_is_copied_first_and_the_copies_go_once_it_is_compared() {
    let mut app = on_a_host_and_here();
    let effects = keys(&mut app, &["f", "d"]);
    let (id, sources, target, ends, options) = copy_job(copy_first(&mut app, &effects));
    let title = "web:/home/deploy/notes ↔ /notes";
    let text = screen_of(&mut app, 24);
    assert!(text.contains(title) && text.contains("Counting"), "{text}");
    assert_eq!(sources, [remote("web", "/home/deploy/notes")]);
    let own = format!("/run/noc/diff-{}-{id}-web/notes", std::process::id());
    assert_eq!(target, local(&own));
    assert_eq!(ends, (true, false));
    assert!(options.preserve && options.overwrite && !options.remove_sources);
    let request = diff_request(app.job_event(id, JobEvent::Finished { complete: true }));
    assert_eq!(
        (request.left, request.right),
        (local(&own), local("/notes"))
    );
    let dir = PathBuf::from(&own).parent().unwrap().to_path_buf();
    let names = request.names.unwrap();
    assert_eq!(names.printed, [dir.join(""), PathBuf::from("/")]);
    assert_eq!(names.shown, ["web:", ""]);
    assert_eq!(request.copies, [dir]);
    let text = screen_of(&mut app, 12);
    assert!(text.contains(title), "{text}");
}

#[test]
fn a_copy_from_a_host_asks_first_and_stops_asking_for_it_until_quit_where_checked() {
    let mut app = on_a_host_and_here();
    assert!(keys(&mut app, &["f", "d"]).is_empty());
    let text = screen_of(&mut app, 16);
    assert!(
        text.contains("Copy it here first?")
            && text.contains("web:/home/deploy/notes")
            && text.contains("Copy from web without asking")
            && text.contains("{ Copy }"),
        "{text}"
    );
    // Cancel copies nothing and remembers nothing, the box checked or not.
    assert!(
        keys(&mut app, &["alt-w", "esc"]).is_empty(),
        "nothing copied"
    );
    assert!(app.viewing.is_none());
    assert_eq!(app.context(), Context::Panel);
    // Copy alone asks again next time.
    let effects = keys(&mut app, &["f", "d"]);
    let (id, ..) = copy_job(copy_first(&mut app, &effects));
    app.job_event(id, JobEvent::Finished { complete: false });
    assert!(keys(&mut app, &["f", "d"]).is_empty(), "asks again");
    keys(&mut app, &["alt-w"]);
    let (id, ..) = copy_job(keys(&mut app, &["enter"]));
    app.job_event(id, JobEvent::Finished { complete: false });
    copy_job(keys(&mut app, &["f", "d"]));
}

/// An app whose left panel is on `web:/home/deploy` and right one on `worker:/srv`, each with
/// the cursor on `notes`.
fn on_two_hosts() -> App {
    let mut app = at_slash();
    for (side, number, host, path) in [
        (Side::Left, 1, "web", "/home/deploy"),
        (Side::Right, 2, "worker", "/srv"),
    ] {
        let Effect::Connect { connection, .. } = one(enter_host(&mut app, side, number)) else {
            panic!("expected a connection");
        };
        let (handle, _requests) = HostHandle::channel();
        let Effect::List { panel, request, .. } = one(app.connected(host, connection, handle))
        else {
            panic!("expected a listing");
        };
        let listed = Listed {
            location: remote(host, path),
            listing: Listing::Dir(vec![file("notes", 1)]),
            this: None,
            space: None,
            owners: Names::default(),
        };
        app.listed(panel, request.generation, Ok(listed));
        app.active = side;
        keys(&mut app, &["j"]);
    }
    app.active = Side::Left;
    app.set_runtime_dir(PathBuf::from("/run/noc"));
    app
}

#[test]
fn from_two_hosts_it_names_both_and_asks_until_both_are_checked() {
    let mut app = on_two_hosts();
    app.diff_copies.insert("web".to_owned());
    assert!(
        keys(&mut app, &["f", "d"]).is_empty(),
        "worker is not checked"
    );
    let text = screen_of(&mut app, 16);
    assert!(
        text.contains("Copy them here first?")
            && text.contains("web:/home/deploy/notes")
            && text.contains("worker:/srv/notes")
            && text.contains("Copy from web and worker without asking"),
        "{text}"
    );
    keys(&mut app, &["alt-w"]);
    let (first, sources, ..) = copy_job(keys(&mut app, &["enter"]));
    assert_eq!(sources, [remote("web", "/home/deploy/notes")]);
    let (second, sources, ..) =
        copy_job(app.job_event(first, JobEvent::Finished { complete: true }));
    assert_eq!(sources, [remote("worker", "/srv/notes")]);
    let request = diff_request(app.job_event(second, JobEvent::Finished { complete: true }));
    assert_eq!(request.copies.len(), 2);
    assert_eq!(request.names.unwrap().shown, ["web:", "worker:"]);
    keys(&mut app, &["esc"]);
    let (id, ..) = copy_job(keys(&mut app, &["f", "d"]));
    app.job_event(id, JobEvent::Finished { complete: false });
}

#[test]
fn a_disconnected_panel_connects_in_the_viewer_and_goes_on_copying() {
    let mut app = on_a_host_and_here();
    app.disconnect("web");
    let effects = keys(&mut app, &["f", "d"]);
    assert!(copy_first(&mut app, &effects).is_empty());
    let viewer = app.viewing.as_ref().unwrap().id;
    assert!(screen_of(&mut app, 16).contains("{ Connect }"));
    let Effect::Connect { connection, .. } = one(app.handle(action(Action::Confirm))) else {
        panic!("expected a connection");
    };
    let (handle, _requests) = HostHandle::channel();
    let effects = app.connected("web", connection, handle);
    assert!(effects.iter().any(|e| matches!(e, Effect::List { .. })));
    assert!(effects.iter().any(|e| matches!(e, Effect::Copy(_))));
    assert_eq!(app.viewing.as_ref().unwrap().id, viewer);
}

#[test]
fn a_copy_that_did_not_finish_goes_and_nothing_is_compared() {
    let mut app = on_a_host_and_here();
    let effects = keys(&mut app, &["f", "d"]);
    let (id, _, target, _, _) = copy_job(copy_first(&mut app, &effects));
    let effects = app.job_event(id, JobEvent::Finished { complete: false });
    let Location::Local(copy) = target else {
        panic!("expected a local copy");
    };
    assert_matches!(
        &effects[..],
        [Effect::RemoveCopies(dirs)] if dirs[..] == [copy.parent().unwrap().to_path_buf()]
    );
    assert_eq!(app.context(), Context::Panel);
}

#[test]
fn a_symlink_on_a_host_is_compared_as_where_it_leads() {
    let (mut app, _) = on_a_host();
    let mut link = file("current", 9);
    link.metadata.kind = FileKind::Symlink;
    link.target_kind = Some(FileKind::Dir);
    let effects = app.handle(action(Action::Reload));
    let Effect::List { panel, request, .. } = one(effects) else {
        panic!("expected a listing");
    };
    let listed = Listed {
        location: remote("web", "/home/deploy"),
        listing: Listing::Dir(vec![link]),
        this: None,
        space: None,
        owners: Names::default(),
    };
    app.listed(panel, request.generation, Ok(listed));
    app.active = Side::Right;
    let effects = app.handle(action(Action::Reload));
    answer(&mut app, effects, &Listing::Dir(vec![dir("app")]));
    keys(&mut app, &["j"]);
    app.active = Side::Left;
    keys(&mut app, &["g", "g", "j"]);
    let effects = keys(&mut app, &["f", "d"]);
    let Effect::ResolveLink {
        id, location, host, ..
    } = one(copy_first(&mut app, &effects))
    else {
        panic!("expected where the symlink leads first");
    };
    assert_eq!(
        (location, host.is_some()),
        (remote("web", "/home/deploy/current"), true)
    );
    let real = remote("web", "/srv/releases/42");
    let (job, sources, target, _, _) = copy_job(app.link_resolved(id, Ok(real.clone())));
    assert_eq!(sources, [real]);
    let own = format!("/run/noc/diff-{}-{job}-web/current", std::process::id());
    assert_eq!(target, local(&own), "under the name shown");
    let effects = app.job_event(job, JobEvent::Finished { complete: false });
    assert_matches!(&effects[..], [Effect::RemoveCopies(_)]);

    // Where it leads cannot be told: Retry asks again.
    let effects = keys(&mut app, &["f", "d"]);
    let Effect::ResolveLink { id, .. } = one(copy_first(&mut app, &effects)) else {
        panic!("expected where the symlink leads first");
    };
    let reason = "The host does not tell where the symlink leads."
        .to_owned()
        .into();
    assert!(app.link_resolved(id, Err(reason)).is_empty());
    let viewer = app.viewing.as_ref().unwrap().id;
    let text = screen_of(&mut app, 12);
    assert!(
        shows_problem(
            &text,
            "Cannot compare",
            Some("web:/home/deploy/current"),
            "The host does not tell"
        ),
        "{text}"
    );
    assert_matches!(
        &app.handle(action(Action::Confirm))[..],
        [Effect::ResolveLink { .. }]
    );
    assert_eq!(app.viewing.as_ref().unwrap().id, viewer);
    app.link_resolved(id, Err("gone".to_owned().into()));
    app.handle(action(Action::Cancel));
    assert_eq!(app.context(), Context::Panel);
}

/// An app with both panels on `web:/home/deploy`, which holds `notes`, and `old`, a symlink to
/// a file, with the cursor of the left panel on `notes`, and of the right one on `old`.
fn both_on_a_host() -> App {
    let mut app = at_slash();
    let Effect::Connect { connection, .. } = one(enter_host(&mut app, Side::Left, 1)) else {
        panic!("expected a connection");
    };
    enter_host(&mut app, Side::Right, 1);
    let mut old = file("old", 2);
    old.metadata.kind = FileKind::Symlink;
    old.target_kind = Some(FileKind::File);
    let (handle, _requests) = HostHandle::channel();
    for effect in app.connected("web", connection, handle) {
        let Effect::List { panel, request, .. } = effect else {
            panic!("expected a listing, got {effect:?}");
        };
        let listed = Listed {
            location: remote("web", "/home/deploy"),
            listing: Listing::Dir(vec![file("notes", 1), old.clone()]),
            this: None,
            space: None,
            owners: Names::default(),
        };
        app.listed(panel, request.generation, Ok(listed));
    }
    app.set_runtime_dir(PathBuf::from("/run/noc"));
    keys(&mut app, &["j"]);
    app.active = Side::Right;
    keys(&mut app, &["j", "j"]);
    app.active = Side::Left;
    app
}

#[test]
fn on_one_host_diff_runs_there_and_where_it_has_none_they_are_copied_here() {
    let mut app = both_on_a_host();
    // Whether the host runs programs, its task finds out as it starts diff.
    let request = diff_request(keys(&mut app, &["f", "d"]));
    assert_eq!(
        (&request.left, &request.right, &request.copies[..]),
        (
            &remote("web", "/home/deploy/notes"),
            &remote("web", "/home/deploy/old"),
            &[][..]
        ),
        "the symlink as it is, which diff follows there"
    );
    assert!(request.host.is_some());
    assert!(request.names.is_none());
    let text = screen_of(&mut app, 12);
    assert!(
        text.contains("web:/home/deploy/notes ↔ web:/home/deploy/old"),
        "{text}"
    );
    let viewer = app.viewing.as_ref().unwrap().id;
    let effects = app.no_diff_on_host(request.id);
    let text = screen_of(&mut app, 16);
    assert!(
        text.contains("web:/home/deploy/notes") && text.contains("web:/home/deploy/old"),
        "both are asked for: {text}"
    );
    let effects = copy_first(&mut app, &effects);
    assert_matches!(
        &effects[..],
        [Effect::ResolveLink { location, .. }] if *location == remote("web", "/home/deploy/old")
    );
    assert_eq!(app.context(), Context::Viewer);
    assert_eq!(app.viewing.as_ref().unwrap().id, viewer);
    assert!(app.no_diff_on_host(request.id).is_empty(), "once");
    let real = remote("web", "/home/deploy/old-notes");
    let (first, ..) = copy_job(app.link_resolved(request.id, Ok(real)));
    assert_eq!(app.viewing.as_ref().unwrap().id, viewer);
    let (second, ..) = copy_job(app.job_event(first, JobEvent::Finished { complete: true }));
    assert_eq!(app.viewing.as_ref().unwrap().id, viewer);
    let local = diff_request(app.job_event(second, JobEvent::Finished { complete: true }));
    assert!(local.host.is_none());
    assert_eq!(local.copies.len(), 2);
    assert_eq!(local.names.unwrap().shown, ["", ""]);
    assert!(!request.cancel.is_cancelled());
    app.diffed(local.id, Ok(printed(b"-old\n+new\n")));
    assert_eq!(app.viewing.as_ref().unwrap().id, viewer);
    assert!(screen_of(&mut app, 12).contains("+new"));
    keys(&mut app, &["esc"]);
    assert_eq!(app.context(), Context::Panel);
}

#[test]
fn copies_from_one_host_use_the_shared_directory_of_the_originals() {
    let mut app = both_on_a_host();
    for (side, dir) in [(Side::Left, "/p/v1"), (Side::Right, "/p/v2")] {
        app.active = side;
        let Effect::List { panel, request, .. } = one(app.handle(action(Action::Reload))) else {
            panic!("expected a listing");
        };
        let listed = Listed {
            location: remote("web", dir),
            listing: Listing::Dir(vec![file("notes", 1)]),
            this: None,
            space: None,
            owners: Names::default(),
        };
        app.listed(panel, request.generation, Ok(listed));
        keys(&mut app, &["g", "g", "j"]);
    }
    let request = diff_request(keys(&mut app, &["f", "d"]));
    let effects = app.no_diff_on_host(request.id);
    let (first, ..) = copy_job(copy_first(&mut app, &effects));
    let (second, ..) = copy_job(app.job_event(first, JobEvent::Finished { complete: true }));
    let local = diff_request(app.job_event(second, JobEvent::Finished { complete: true }));
    let names = local.names.unwrap();
    assert_eq!(names.shown, ["v2/", "v1/"], "active panel first");
    let [a, b] = names.printed.each_ref().map(|dir| dir.display());
    let printed = format!("--- {a}notes\n+++ {b}notes\n");
    let shown = local
        .layout
        .lay_out(
            printed.into_bytes(),
            Some(&names),
            &noc_locale::Formats::iso(),
            &TimeZone::UTC,
            &local.cancel,
        )
        .unwrap();
    assert_eq!(shown.unified, b"--- v2/notes\n+++ v1/notes\n");
}

#[test]
fn the_question_that_comes_late_waits_behind_the_dialog_in_front() {
    let mut app = both_on_a_host();
    let request = diff_request(keys(&mut app, &["f", "d"]));
    app.show_error("Something else.");
    assert!(app.no_diff_on_host(request.id).is_empty());
    assert_matches!(
        app.dialog_in_front().map(|open| &open.purpose),
        Some(Purpose::Info)
    );
    assert!(
        keys(&mut app, &["enter"]).is_empty(),
        "Enter copies nothing"
    );
    assert_matches!(
        app.dialog_in_front().map(|open| &open.purpose),
        Some(Purpose::DiffCopy { .. })
    );
}

#[test]
fn aborting_the_second_copy_removes_both_and_closes_the_waiting_viewer() {
    let mut app = both_on_a_host();
    let request = diff_request(keys(&mut app, &["f", "d"]));
    let effects = app.no_diff_on_host(request.id);
    let Effect::ResolveLink { id, .. } = one(copy_first(&mut app, &effects)) else {
        panic!("expected the symlink first");
    };
    let (first, ..) = copy_job(app.link_resolved(id, Ok(remote("web", "/old"))));
    let (second, ..) = copy_job(app.job_event(first, JobEvent::Finished { complete: true }));
    let effects = app.job_event(second, JobEvent::Finished { complete: false });
    let mut removed = Vec::new();
    for effect in effects {
        let Effect::RemoveCopies(dirs) = effect else {
            panic!("nothing to compare");
        };
        removed.extend(dirs);
    }
    assert_eq!(removed.len(), 2);
    assert_ne!(removed[0], removed[1]);
    assert_eq!(app.context(), Context::Panel);
}
