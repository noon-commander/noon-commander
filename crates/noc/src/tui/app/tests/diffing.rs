use std::assert_matches;

use noc_diff::{DiffShown, Output};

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
        Effect::Diff(request) => *request,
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

/// A prepainted comparison with nothing on stderr.
fn printed(output: &[u8]) -> DiffShown {
    DiffShown {
        output: Output::Unified(output.to_vec()),
        unified: output.to_vec(),
        starts: Vec::new(),
        trouble: None,
    }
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
    assert_eq!(app.fkey_actions()[5], None);
    assert!(keys(&mut app, &["f6"]).is_empty());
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
    assert_eq!(app.fkey_actions()[5], None);
    app.handle(action(Action::Cancel));
    keys(&mut app, &["f3"]);
    assert_eq!(app.context(), Context::Viewer);
    assert_eq!(f8(&app), None);
    assert_eq!(app.fkey_actions()[5], None);
    assert!(keys(&mut app, &["g", "shift-s"]).is_empty());
}

#[test]
fn f6_shows_the_plain_output_with_original_names_and_g_s_brings_the_formatting_back() {
    let mut app = on_two_files();
    app.config.ui.theme = "noon-dark".to_owned();
    app.set_color_depth(ColorDepth::TrueColor);
    let request = diff_request(keys(&mut app, &["f", "d"]));
    let names = CopyNames {
        printed: [PathBuf::new(), "diff-1-2-web/".into()],
        shown: [String::new(), "web:".to_owned()],
    };
    let printed = b"diff -r -u a diff-1-2-web/b\n--- a\t2026-12-14 09:18:43.018000000 +0300\n\
        +++ diff-1-2-web/b\t2026-12-15 09:21:43.524000000 +0300\n@@ -1 +1 @@\n-old\n+new\x1b[31m\n";
    let shown = request
        .layout
        .lay_out(
            printed.to_vec(),
            Some(&names),
            &noc_locale::Formats::iso(),
            &TimeZone::UTC,
            &request.cancel,
        )
        .unwrap();
    app.diffed(request.id, Ok(shown));
    let before = screen_of(&mut app, 12);
    assert!(
        before.contains("6Raw") && !before.contains("diff -r"),
        "{before}"
    );
    assert!(
        before.contains("new·[31m") && !before.contains("+new"),
        "{before}"
    );
    assert!(keys(&mut app, &["f6"]).is_empty());
    let mut terminal = Terminal::new(TestBackend::new(80, 12)).unwrap();
    terminal
        .draw(|frame| app.render(frame, Instant::now(), &TimeZone::UTC))
        .unwrap();
    let raw = terminal.backend().to_string();
    assert!(raw.contains("diff -r -u a web:b"), "{raw}");
    assert!(
        raw.contains("--- a   2026-12-14 09:18:43.018000000 +0300"),
        "{raw}"
    );
    assert!(
        raw.contains("+++ web:b") && !raw.contains("diff-1-2-web"),
        "{raw}"
    );
    assert!(
        raw.contains("+new·[31m") && raw.contains("6Parsed"),
        "{raw}"
    );
    let panel = app.theme.panel;
    for y in 1..=6 {
        let cell = &terminal.backend().buffer()[(0, y)];
        assert_eq!((cell.fg, cell.bg), (panel.fg.unwrap(), panel.bg.unwrap()));
    }
    assert!(keys(&mut app, &["g", "shift-s"]).is_empty());
    assert_eq!(screen_of(&mut app, 12), before);
}

#[test]
fn split_from_raw_always_opens_two_columns() {
    let mut app = on_two_files();
    let request = diff_request(keys(&mut app, &["f", "d"]));
    app.diffed(request.id, Ok(laid_with(request.layout, &thirty_changed())));
    assert!(keys(&mut app, &["f6"]).is_empty());
    let before = on_top(&mut app, 80);
    let effects = keys(&mut app, &["f8"]);
    assert_eq!(on_top(&mut app, 80), before);
    finish_layout(&mut app, effects);
    let split = screen_of(&mut app, 12);
    assert!(split.lines().nth(1).unwrap().starts_with("\"├─"), "{split}");
    assert!(
        split.contains("8Unsplit") && split.contains("6Raw"),
        "{split}"
    );
    assert!(keys(&mut app, &["g", "shift-s"]).is_empty());
    let raw = screen_of(&mut app, 12);
    assert!(raw.contains("8Split") && raw.contains("6Parsed"), "{raw}");
    assert!(keys(&mut app, &["ctrl-w", "v"]).is_empty());
    assert_eq!(screen_of(&mut app, 12), split);
}

#[test]
fn reload_in_raw_keeps_the_line_and_wrapping_and_f6_returns_to_the_pair() {
    let mut app = on_two_files();
    app.config.diff.split = true;
    let request = diff_request(keys(&mut app, &["f", "d"]));
    let mut printed = b"diff -r -u a b\n--- a\n+++ b\n".to_vec();
    printed.extend(thirty_changed());
    app.diffed(request.id, Ok(laid_with(request.layout, &printed)));
    keys(&mut app, &["f2", "f6"]);
    keys(&mut app, &["j"; 43]);
    let raw = on_top(&mut app, 80);
    assert!(raw[0].starts_with("+new 10"), "{raw:?}");
    let again = diff_request(keys(&mut app, &["shift-r"]));
    assert_eq!(app.fkey_actions()[5], None);
    app.diffed(again.id, Ok(laid_with(again.layout, &printed)));
    assert_eq!(on_top(&mut app, 80), raw);
    assert!(keys(&mut app, &["f6"]).is_empty());
    assert!(on_top(&mut app, 80)[0].starts_with("┃10 old 10"));
    assert!(!app.viewing.as_ref().unwrap().viewer.wraps());
    assert!(keys(&mut app, &["f6"]).is_empty());
    assert!(on_top(&mut app, 80)[0].starts_with("-old 10"));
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
    app.config.ui.theme = "catppuccin-latte".to_owned();
    app.set_color_depth(ColorDepth::Indexed);
    let effects = keys(&mut app, &["ctrl-w", "v"]);
    assert_matches!(
        &effects[..],
        [Effect::ShowDiff { unified, layout, .. }]
            if unified == b"-a\n" && layout.split && layout.colors == app.theme.diff,
        "in the colors of the theme now"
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
    assert!(screen_of(&mut app, 12).contains("No differences."));
    let lines: Vec<u8> = (1..=40)
        .flat_map(|n| format!("-{n}\n").into_bytes())
        .collect();
    let shown = |lines: &[u8]| DiffShown {
        unified: lines.to_vec(),
        ..printed(lines)
    };
    app.diffed(first.id, Ok(shown(&lines)));
    assert!(!screen_of(&mut app, 12).contains("No differences."));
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
    let waiting = screen_of(&mut app, 12);
    assert!(
        waiting.contains("Not all compared") && waiting.contains("-a"),
        "{waiting}"
    );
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
    assert!(keys(&mut app, &["f6"]).is_empty());
    let raw = screen(&mut app);
    assert!(raw.lines().nth(1).unwrap().contains(warning), "{raw}");
    assert!(raw.lines().nth(2).unwrap().contains("-a"), "{raw}");
}

#[test]
fn what_diff_printed_fits_the_viewer_side_by_side() {
    let mut app = on_two_files();
    app.config.diff.split = true;
    let request = diff_request(keys(&mut app, &["f", "d"]));
    let unified = b"Only in /srv/a: README.md\nBinary files /srv/a/logo and /srv/b/logo differ\n\
        diff -r -u /srv/a /srv/b\n\
        --- /srv/a\t2026-12-14 09:18:43.018000000 +0300\n\
        +++ /srv/b\t2026-12-15 09:21:43.524000000 +0300\n@@ -98,3 +98,4 @@\n \
        one\n-two\n+2\n three\n+a line too long for its column\n\
        @@ -108 +109 @@\n-old\n+new\nOnly in /srv/b: config.toml\n";
    app.diffed(request.id, Ok(laid_with(request.layout, unified)));
    let mut terminal = Terminal::new(TestBackend::new(58, 18)).unwrap();
    terminal
        .draw(|frame| app.render(frame, Instant::now(), &TimeZone::UTC))
        .unwrap();
    insta::assert_snapshot!(terminal.backend());
}

#[test]
fn leading_messages_wrap_across_both_columns_and_scroll_together() {
    let mut app = on_two_files();
    app.config.diff.split = true;
    let request = diff_request(keys(&mut app, &["f", "d"]));
    let mut unified = b"Only in a: abcdefghijklmn\nOnly in b: x\n".to_vec();
    unified.extend(thirty_changed());
    app.diffed(request.id, Ok(laid_with(request.layout, &unified)));

    assert!(on_top(&mut app, 6)[0].starts_with("Only"));
    assert!(on_top(&mut app, 20)[0].starts_with("Only in a: "));
    keys(&mut app, &["j"]);
    let [continuation, second] = on_top(&mut app, 20);
    assert!(
        continuation.starts_with("»abcdefghijklmn"),
        "{continuation}"
    );
    assert!(second.starts_with("Only in b: x"), "{second}");
    assert!(on_top(&mut app, 80)[0].starts_with("Only in a: abcdefghijklmn"));

    keys(&mut app, &["f2"]);
    assert!(on_top(&mut app, 20)[0].starts_with("Only in a: abcdefg»"));
    keys(&mut app, &["l"]);
    let [first, second] = on_top(&mut app, 20);
    assert!(first.starts_with("«ly in a: abcdefgh»"), "{first}");
    assert!(second.starts_with("«ly in b: x"), "{second}");
    keys(&mut app, &["z", "e"]);
    assert!(on_top(&mut app, 20)[0].starts_with("« a: abcdefghijklmn"));

    keys(&mut app, &["j", "j"]);
    let [closing, next] = on_top(&mut app, 80);
    assert!(closing.starts_with(&"─".repeat(79)), "{closing}");
    assert!(next.starts_with("├─  -1,30"), "{next}");
    keys(&mut app, &["f6"]);
    assert!(on_top(&mut app, 80)[0].starts_with("Only in b: x"));
    keys(&mut app, &["f6"]);
    assert!(on_top(&mut app, 80)[0].starts_with("Only in b: x"));
    let effects = keys(&mut app, &["f8"]);
    finish_layout(&mut app, effects);
    assert!(on_top(&mut app, 80)[0].starts_with("Only in b: x"));
}

#[test]
fn a_unified_divider_keeps_the_first_message_in_place_across_views() {
    let mut app = on_two_files();
    let request = diff_request(keys(&mut app, &["f", "d"]));
    let mut unified = b"@@ -1,2 +1,2 @@\n-old\n+new\n same\nOnly in a: x\nOnly in b: y\n".to_vec();
    unified.extend(thirty_changed());
    app.diffed(request.id, Ok(laid_with(request.layout, &unified)));

    keys(&mut app, &["j"; 4]);
    let [divider, first] = on_top(&mut app, 80);
    assert!(divider.starts_with(&"─".repeat(79)), "{divider}");
    assert!(first.starts_with("Only in a: x"), "{first}");
    assert!(screen_of(&mut app, 12).contains("5/67"));

    keys(&mut app, &["f6"]);
    assert!(on_top(&mut app, 80)[0].starts_with("Only in a: x"));
    keys(&mut app, &["f6"]);
    let messages = on_top(&mut app, 80);
    assert!(messages[0].starts_with("Only in a: x"));
    assert!(messages[1].starts_with("Only in b: y"));
    let effects = keys(&mut app, &["f8"]);
    finish_layout(&mut app, effects);
    let [first, second] = on_top(&mut app, 80);
    assert!(first.starts_with("Only in a: x"), "{first}");
    assert!(second.starts_with("Only in b: y"), "{second}");
    let effects = keys(&mut app, &["f8"]);
    finish_layout(&mut app, effects);
    assert_eq!(on_top(&mut app, 80), messages);
}

#[test]
fn one_rule_separates_adjacent_files_after_the_last_wrap_even_without_line_numbers() {
    let mut app = on_two_files();
    app.config.diff.split = true;
    let request = diff_request(keys(&mut app, &["f", "d"]));
    let mut unified = b"@@ -9 +9 @@\n-abcdefgh\n+ijklmnop\n--- c\n+++ d\n".to_vec();
    unified.extend(thirty_changed());
    app.diffed(request.id, Ok(laid_with(request.layout, &unified)));

    let [range, _] = on_top(&mut app, 18);
    assert!(range.starts_with("├─  -9   ├─  +9"), "{range}");
    keys(&mut app, &["j", "j"]);
    let [continuation, last] = on_top(&mut app, 18);
    assert!(
        continuation.starts_with("┃   »efg ┃   »mno"),
        "{continuation}"
    );
    assert!(last.starts_with("┃   »h   ┃   »p"), "{last}");
    keys(&mut app, &["j"]);
    let [_, bottom] = on_top(&mut app, 18);
    let rule = "─".repeat(17);
    assert!(bottom.starts_with(&rule), "{bottom}");
    assert!(on_top(&mut app, 80)[0].starts_with("┃ 9 abcdefgh"));
    keys(&mut app, &["j"]);
    let [top, next] = on_top(&mut app, 18);
    assert!(top.starts_with(&rule), "{top}");
    assert!(next.starts_with("│c       │ d"), "{next}");

    keys(&mut app, &["f6"]);
    assert!(on_top(&mut app, 80)[0].starts_with("-abcdefgh"));
    keys(&mut app, &["f6", "f2", "j"]);
    assert!(on_top(&mut app, 18)[0].starts_with(&rule));
    let [rule, paths] = on_top(&mut app, 10);
    assert!(rule.starts_with(&"─".repeat(9)), "{rule}");
    assert!(paths.starts_with("│c   │ d"), "{paths}");
    keys(&mut app, &["k"]);
    assert!(on_top(&mut app, 10)[0].starts_with("┃ab» ┃ij»"));
}

#[test]
fn each_time_fits_after_its_own_path_or_hides_until_the_column_is_wide_enough() {
    let mut app = on_two_files();
    app.config.diff.split = true;
    app.config.ui.icons = true;
    app.set_color_depth(ColorDepth::TrueColor);
    let request = diff_request(keys(&mut app, &["f", "d"]));
    let unified =
        "--- a/文\t2026-12-14 09:18:43\n+++ b\t2026-12-14 09:21:43\n@@ -1 +1 @@\n-a\n+b\n";
    app.diffed(
        request.id,
        Ok(laid_with(request.layout, unified.as_bytes())),
    );
    for _ in 0..2 {
        // The left path takes four cells. Each time needs nineteen and a space.
        let [wide, range] = on_top(&mut app, 53);
        assert!(wide.starts_with("│a/文 2026-12-14 09:18:43"), "{wide}");
        assert!(wide.contains(" │ b    2026-12-14 09:21:43"), "{wide}");
        assert!(range.starts_with("├─  -1"), "{range}");
        let [narrow, range] = on_top(&mut app, 51);
        assert!(
            narrow.starts_with("│a/文 ") && !narrow.contains("09:18:43"),
            "{narrow}"
        );
        assert!(narrow.contains(" │ b   2026-12-14 09:21:43"), "{narrow}");
        assert!(range.starts_with("├─  -1"), "{range}");
        assert!(!on_top(&mut app, 43)[0].contains("2026"));
        assert_eq!(on_top(&mut app, 53)[0], wide);
        assert!(keys(&mut app, &["f2"]).is_empty());
    }
}

#[test]
fn headers_and_changes_fill_their_own_areas_but_messages_and_notes_use_the_panel() {
    let unified = b"--- a\t2026-12-14 09:18:43\n+++ b\n@@ -8,2 +8,3 @@\n \
        same\n--- removed\n\\ No newline\n+++ added\n+extra\n\
        Only in b: release notes with a name long enough to wrap onto another row\n\
        --- c\n+++ d\n@@ -0,0 +1 @@\n+more\n";
    for split in [false, true] {
        let mut app = on_two_files();
        app.config.diff.split = split;
        app.config.ui.theme = "noon-dark".to_owned();
        app.set_color_depth(ColorDepth::TrueColor);
        let request = diff_request(keys(&mut app, &["f", "d"]));
        app.diffed(request.id, Ok(laid_with(request.layout, unified)));
        let mut terminal = Terminal::new(TestBackend::new(61, 19)).unwrap();
        terminal
            .draw(|frame| app.render(frame, Instant::now(), &TimeZone::UTC))
            .unwrap();
        let buffer = terminal.backend().buffer();
        let diff = app.theme.diff;
        let band = diff.band.bg.unwrap();
        let removed = diff.removed.bg.unwrap();
        let added = diff.added.bg.unwrap();
        let panel = app.theme.panel.bg.unwrap();
        let (file_rows, message_rows, note_x) = if split {
            (3..6, 7..9, 4)
        } else {
            (4..9, 10..12, 0)
        };
        let message = &buffer[(0, message_rows.start)];
        assert_eq!(message.symbol(), "O");
        assert_eq!(message.fg, app.theme.panel.fg.unwrap());
        assert!(!message.modifier.contains(ratatui::style::Modifier::BOLD));
        assert_eq!(buffer[(1, message_rows.start + 1)].style(), message.style());
        assert_eq!(
            buffer[(note_x, file_rows.start + 2)].fg,
            app.theme.diff.detail.fg.unwrap()
        );
        if split {
            let hunk = diff.hunk.fg.unwrap();
            for x in [0, 31] {
                for (y, symbol) in [(1, "│"), (2, "├"), (3, "│")] {
                    let cell = &buffer[(x, y)];
                    assert_eq!(cell.symbol(), symbol, "{x},{y}");
                    assert_eq!(cell.fg, hunk);
                }
            }
            for (x, y, symbol, ink) in [
                (0, 4, "┃", diff.removed_number.fg.unwrap()),
                (31, 4, "┃", diff.added_number.fg.unwrap()),
                (0, 5, "│", hunk),
                (31, 5, "┃", diff.added_number.fg.unwrap()),
            ] {
                let cell = &buffer[(x, y)];
                assert_eq!((cell.symbol(), cell.fg), (symbol, ink), "{x},{y}");
            }
        }
        assert_eq!(buffer[(0, message_rows.start + 1)].symbol(), "»");
        for x in 0..61 {
            assert_eq!(buffer[(x, message_rows.start - 1)].symbol(), "─");
            assert_eq!(buffer[(x, message_rows.end)].symbol(), "─");
            let gutter = split && matches!(x, 0..=3 | 30..=34);
            for y in 1..=11 {
                let background = match (split, y, x) {
                    // Inside the hunk, --- and +++ are changes, not headers.
                    (true, 4, 4..=29) | (false, 5, _) => removed,
                    (true, 4 | 5, 35..) | (false, 7 | 8, _) => added,
                    _ if file_rows.contains(&y) && !gutter => panel,
                    _ if message_rows.contains(&y) => panel,
                    _ => band,
                };
                assert_eq!(buffer[(x, y)].bg, background, "{x},{y} split={split}");
            }
        }
    }
}

#[test]
fn an_empty_changed_line_has_a_background_but_an_absent_or_shorter_side_does_not() {
    let mut app = on_two_files();
    app.config.diff.split = true;
    let request = diff_request(keys(&mut app, &["f", "d"]));
    let unified = b"@@ -1,2 +1,3 @@\n-\n+abcdefghijklmnopqrst\n x\n+\n";
    app.diffed(request.id, Ok(laid_with(request.layout, unified)));
    let mut terminal = Terminal::new(TestBackend::new(25, 10)).unwrap();
    terminal
        .draw(|frame| app.render(frame, Instant::now(), &TimeZone::UTC))
        .unwrap();
    let cells = terminal.backend().buffer();
    let panel = app.theme.panel.bg.unwrap();
    let removed = app.theme.diff.removed.bg.unwrap();
    let added = app.theme.diff.added.bg.unwrap();
    for (y, left, right) in [
        (2, removed, added),
        (3, panel, added),
        (4, panel, added),
        (5, panel, panel),
        (6, panel, added),
    ] {
        for x in 3..12 {
            assert_eq!(cells[(x, y)].bg, left, "{x},{y}");
            assert_eq!(cells[(x + 13, y)].bg, right, "right at {x},{y}");
        }
    }
}

#[test]
fn a_wrapped_newline_note_uses_the_file_background_on_either_side() {
    let left_note = b"@@ -1 +1 @@\n-old\n\\ No newline at end of file\n+new\n";
    let right_note = b"@@ -1 +1 @@\n-old\n+new\n\\ No newline at end of file\n";
    for (unified, note_x) in [(left_note, 3), (right_note, 24)] {
        let mut app = on_two_files();
        app.config.diff.split = true;
        let request = diff_request(keys(&mut app, &["f", "d"]));
        app.diffed(request.id, Ok(laid_with(request.layout, unified)));
        let mut terminal = Terminal::new(TestBackend::new(41, 8)).unwrap();
        terminal
            .draw(|frame| app.render(frame, Instant::now(), &TimeZone::UTC))
            .unwrap();
        let cells = terminal.backend().buffer();
        let band = app.theme.diff.band.bg.unwrap();
        let panel = app.theme.panel.bg.unwrap();
        assert_eq!(cells[(note_x, 3)].symbol(), "\\");
        assert_eq!(cells[(note_x, 4)].symbol(), "»");
        for x in [0, 21] {
            assert_eq!(cells[(x, 2)].symbol(), "┃");
            for y in [3, 4] {
                assert_eq!(cells[(x, y)].symbol(), "│");
            }
        }
        for x in 0..41 {
            let background = if matches!(x, 0..=2 | 20..=23) {
                band
            } else {
                panel
            };
            for y in [3, 4] {
                assert_eq!(cells[(x, y)].bg, background, "{x},{y} note_x={note_x}");
            }
        }
    }
}

#[test]
fn the_end_line_and_the_space_below_it_use_the_metadata_background_in_every_theme() {
    use ratatui::style::Modifier;

    let unified = b"Only in a: file\n@@ -1 +1 @@\n-old\n+new\n";
    for &name in Theme::NAMES {
        for split in [false, true] {
            let mut app = on_two_files();
            app.config.diff.split = split;
            app.config.ui.theme = name.to_owned();
            app.set_color_depth(ColorDepth::TrueColor);
            let request = diff_request(keys(&mut app, &["f", "d"]));
            app.diffed(request.id, Ok(laid_with(request.layout, unified)));
            let mut terminal = Terminal::new(TestBackend::new(40, 10)).unwrap();
            terminal
                .draw(|frame| app.render(frame, Instant::now(), &TimeZone::UTC))
                .unwrap();
            let cells = terminal.backend().buffer();
            let last_text = if split { 4 } else { 5 };
            let stroke = &cells[(15, last_text + 1)];
            assert_eq!(stroke.symbol(), "─", "beside (EOF)");
            assert!(stroke.modifier.contains(Modifier::DIM));
            for x in 0..40 {
                assert_eq!(cells[(x, 2)], *stroke, "{name} split={split} at {x},2");
            }
            let background = |x: u16, y: u16| {
                let cell = &cells[(x, y)];
                (cell.bg, cell.modifier.contains(Modifier::REVERSED))
            };
            let style = app.theme.diff.band;
            let band = (
                style.bg.unwrap_or_default(),
                style.add_modifier.contains(Modifier::REVERSED),
            );
            assert_ne!(background(6, last_text), band, "{name} split={split}");
            for y in last_text + 1..8 {
                for x in 0..40 {
                    assert_eq!(background(x, y), band, "{name} split={split} at {x},{y}");
                }
            }
        }
    }
}

#[test]
fn a_wrapped_path_keeps_the_band_up_to_the_scroll_bar_on_both_sides() {
    use ratatui::style::Modifier;

    let unified = b"--- a/very-long-file-name-on-one-side\n+++ b\n@@ -1 +1 @@\n-old\n+new\n";
    for split in [false, true] {
        let mut app = on_two_files();
        app.config.diff.split = split;
        app.config.ui.theme = "terminal".to_owned();
        app.set_color_depth(ColorDepth::TrueColor);
        let request = diff_request(keys(&mut app, &["f", "d"]));
        app.diffed(request.id, Ok(laid_with(request.layout, unified)));
        let mut terminal = Terminal::new(TestBackend::new(24, 6)).unwrap();
        terminal
            .draw(|frame| app.render(frame, Instant::now(), &TimeZone::UTC))
            .unwrap();
        let buffer = terminal.backend().buffer();
        assert_eq!(buffer[(u16::from(split), 2)].symbol(), "»", "split={split}");
        if split {
            for x in [0, 12] {
                assert_eq!(buffer[(x, 2)].symbol(), "│");
            }
        }
        for x in 0..24 {
            assert_eq!(
                buffer[(x, 2)].modifier.contains(Modifier::REVERSED),
                x < 23,
                "column {x} split={split}"
            );
        }
    }
}

#[test]
fn f2_cuts_both_columns_and_scrolls_their_text_together() {
    let mut app = on_two_files();
    app.config.diff.split = true;
    let request = diff_request(keys(&mut app, &["f", "d"]));
    let unified = b"@@ -1,2 +1,3 @@\n-abcdefghij old\n+abcdefghij new\n x\n+abcdefghij alone\n";
    app.diffed(request.id, Ok(laid_with(request.layout, unified)));
    let mut terminal = Terminal::new(TestBackend::new(25, 12)).unwrap();
    let mut draw = |app: &mut App| {
        terminal
            .draw(|frame| app.render(frame, Instant::now(), &TimeZone::UTC))
            .unwrap();
        terminal.backend().to_string()
    };
    let wrapped = draw(&mut app);
    assert!(wrapped.contains("┃1 abcdefghi ┃1 abcdefghi"), "{wrapped}");
    assert!(wrapped.contains("┃  »j old    ┃  »j new"), "{wrapped}");
    assert!(wrapped.contains("│            ┃  »j alone"), "{wrapped}");
    assert!(keys(&mut app, &["f2"]).is_empty());
    let cut = draw(&mut app);
    assert!(cut.contains("┃1 abcdefgh» ┃1 abcdefgh»"), "{cut}");
    assert!(cut.lines().nth(3).unwrap().contains("│2 x         │2 x"));
    assert!(cut.contains("│            ┃3 abcdefgh»"), "{cut}");
    assert!(keys(&mut app, &["l"]).is_empty());
    let shifted = draw(&mut app);
    assert!(shifted.contains("┃1 «cdefghi» ┃1 «cdefghi»"), "{shifted}");
    keys(&mut app, &["h"]);
    assert_eq!(draw(&mut app), cut);
    keys(&mut app, &["z", "shift-l"]);
    let half = draw(&mut app);
    assert!(half.contains("┃1 «fghij o» ┃1 «fghij n»"), "{half}");
    keys(&mut app, &["z", "e"]);
    let end = draw(&mut app);
    assert!(end.contains("┃1 «ij old   ┃1 «ij new"), "{end}");
    assert!(end.contains("│            ┃3 «ij alone"), "{end}");
    assert!(end.lines().nth(5).unwrap().contains("(EOF)"), "{end}");
    keys(&mut app, &["z", "s"]);
    assert_eq!(draw(&mut app), cut);
    assert!(keys(&mut app, &["f2"]).is_empty());
    assert_eq!(draw(&mut app), wrapped);
}

#[test]
fn a_wide_grapheme_does_not_move_the_other_column_wrapped_or_cut() {
    let mut app = on_two_files();
    app.config.diff.split = true;
    let request = diff_request(keys(&mut app, &["f", "d"]));
    let unified = "@@ -1,2 +1 @@\n-❤️abcdefghijklmnopqrs\n-b\n+abcdefghijk\n";
    app.diffed(
        request.id,
        Ok(laid_with(request.layout, unified.as_bytes())),
    );
    for wrapped in [true, false] {
        let mut terminal = Terminal::new(TestBackend::new(26, 10)).unwrap();
        terminal
            .draw(|frame| app.render(frame, Instant::now(), &TimeZone::UTC))
            .unwrap();
        let cells = terminal.backend().buffer();
        let band = app.theme.diff.band.bg.unwrap();
        let panel = app.theme.panel.bg.unwrap();
        assert_eq!(cells[(12, 2)].symbol(), " ", "{:?}", terminal.backend());
        assert_eq!(cells[(16, 2)].symbol(), "a");
        let unpaired = if wrapped { 5 } else { 3 };
        for y in 2..=unpaired {
            for x in [0, 1, 2, 12, 13, 14, 15] {
                assert_eq!(cells[(x, y)].bg, band, "{x},{y} wrapped={wrapped}");
            }
        }
        assert_eq!(cells[(16, unpaired)].bg, panel);
        assert_eq!(cells[(11, unpaired)].bg, app.theme.diff.removed.bg.unwrap());
        if wrapped {
            assert_eq!(cells[(1, 3)].symbol(), " ");
            assert_eq!(cells[(14, 3)].symbol(), " ");
            assert_eq!(cells[(3, 3)].symbol(), "»");
            assert_eq!(cells[(4, 3)].symbol(), "h");
            assert_eq!(cells[(16, 3)].symbol(), "»");
            assert_eq!(cells[(17, 3)].symbol(), "k");
            assert_eq!(cells[(0, 4)].symbol(), "┃");
            assert_eq!(cells[(13, 4)].symbol(), "│", "the right line ended first");
            assert_eq!(cells[(16, 4)].symbol(), " ");
            assert!(keys(&mut app, &["f2"]).is_empty());
        }
    }
}

#[test]
fn changed_lines_color_the_number_and_the_guide_but_keep_the_band_across_wraps() {
    use ratatui::style::Modifier;

    let unified = b"@@ -1,2 +1,2 @@\n\
        -same same same bbbbbbbbbbbb\n+same same same cccccccccccc\n x\n";
    for &name in Theme::NAMES {
        for depth in [ColorDepth::TrueColor, ColorDepth::Indexed] {
            let mut app = on_two_files();
            app.config.diff.split = true;
            app.config.ui.icons = true;
            app.config.ui.theme = name.to_owned();
            app.set_color_depth(depth);
            let request = diff_request(keys(&mut app, &["f", "d"]));
            app.diffed(request.id, Ok(laid_with(request.layout, unified)));
            let mut terminal = Terminal::new(TestBackend::new(25, 12)).unwrap();
            terminal
                .draw(|frame| app.render(frame, Instant::now(), &TimeZone::UTC))
                .unwrap();
            let cells = terminal.backend().buffer();
            let visible = |x: u16, y: u16| {
                let cell = &cells[(x, y)];
                if cell.modifier.contains(Modifier::REVERSED) {
                    (cell.bg, cell.fg)
                } else {
                    (cell.fg, cell.bg)
                }
            };
            let diff = app.theme.diff;
            let changes = [
                (3, "b", diff.removed_number, diff.removed, diff.removed_word),
                (16, "c", diff.added_number, diff.added, diff.added_word),
            ];
            for (x, letter, marker, fill, style) in changes {
                let number = &cells[(x - 2, 2)];
                let common = &cells[(x - 2, 7)];
                assert_eq!(number.symbol(), "1");
                assert_eq!(common.symbol(), "2");
                let ink = marker.fg.unwrap();
                let background = visible(x - 2, 7).1;
                assert_ne!(ink, background, "{name} {depth:?}");
                assert_eq!(visible(x - 2, 2), (ink, background), "{name} {depth:?}");
                for y in 2..=6 {
                    let guide = &cells[(x - 3, y)];
                    assert_eq!(guide.symbol(), "┃");
                    assert!(!guide.modifier.contains(Modifier::BOLD));
                    assert_eq!(guide.style(), number.style(), "{name} {depth:?}");
                    assert_eq!(visible(x - 2, y).1, background, "{name} {depth:?}");
                }
                let accent = app.theme.truncated;
                for y in 3..=6 {
                    let mark = &cells[(x, y)];
                    assert_eq!(mark.symbol(), app.theme.glyphs.marks.after);
                    assert_eq!(mark.fg, accent.fg.unwrap_or_default(), "{name}");
                    assert_eq!(mark.bg, fill.bg.unwrap(), "{name}");
                    assert_eq!(mark.modifier, accent.add_modifier, "{name}");
                }
                for y in [5, 6] {
                    let word = &cells[(x + 1, y)];
                    assert_eq!(word.symbol(), letter, "{:?}", terminal.backend());
                    assert_eq!(word.bg, style.bg.unwrap_or_default(), "{name}");
                    assert_eq!(word.modifier, style.add_modifier, "{name}");
                    assert_ne!(visible(x + 1, y).1, visible(x, 2).1, "{name} {depth:?}");
                }
                let line = (visible(x, 7).0, fill.bg.unwrap());
                for (y, start) in [(2, x), (3, x + 1), (4, x + 1)] {
                    for column in start..x + 9 {
                        assert_eq!(visible(column, y), line, "{name} {depth:?} at {column},{y}");
                    }
                }
                assert_eq!(visible(x + 8, 6), line, "after the last word in {name}");
            }
        }
    }
}

#[test]
fn f2_needs_no_task_and_f8_and_r_keep_the_wrapping_and_position() {
    let mut app = on_two_files();
    app.config.diff.split = true;
    let request = diff_request(keys(&mut app, &["f", "d"]));
    let unified = thirty_changed();
    app.diffed(request.id, Ok(laid_with(request.layout, &unified)));
    assert!(keys(&mut app, &["f2"]).is_empty());
    keys(&mut app, &["j"; 10]);
    let [top, next] = on_top(&mut app, 18);
    assert!(top.starts_with("┃10 old» ┃10 new»"), "{top}");
    assert!(next.starts_with("┃11 old» ┃11 new»"), "{next}");
    for _ in 0..2 {
        let effects = keys(&mut app, &["f8"]);
        finish_layout(&mut app, effects);
    }
    assert_eq!(on_top(&mut app, 18)[0], top);
    let again = diff_request(keys(&mut app, &["shift-r"]));
    assert!(again.layout.split && !app.viewing.as_ref().unwrap().viewer.wraps());
    app.diffed(again.id, Ok(laid_with(again.layout, &unified)));
    assert_eq!(on_top(&mut app, 18)[0], top);
    assert!(on_top(&mut app, 10)[0].starts_with("┃ol» ┃ne»"));
    assert!(on_top(&mut app, 80)[0].starts_with("┃10 old 10"));
}

#[test]
fn what_diff_printed_shows_in_the_colors_of_the_theme() {
    let mut app = on_two_files();
    app.config.ui.theme = "catppuccin-mocha".to_owned();
    app.set_color_depth(ColorDepth::TrueColor);
    let request = diff_request(keys(&mut app, &["f", "d"]));
    let unified = b"@@ -1 +1 @@\n-let x = 1;\n+let y = 1;\n";
    assert_eq!(request.layout.colors, app.theme.diff);
    app.diffed(request.id, Ok(laid_with(request.layout, unified)));
    let mut terminal = Terminal::new(TestBackend::new(40, 8)).unwrap();
    terminal
        .draw(|frame| app.render(frame, Instant::now(), &TimeZone::UTC))
        .unwrap();
    let buffer = terminal.backend().buffer();
    let (diff, panel) = (app.theme.diff, app.theme.panel);
    let style = |x: u16| (buffer[(x, 2)].fg, buffer[(x, 2)].bg);
    assert_eq!(buffer[(0, 2)].symbol(), "l", "{:?}", terminal.backend());
    assert_eq!(style(0), (panel.fg.unwrap(), diff.removed.bg.unwrap()));
    let word = (diff.removed_word.fg.unwrap(), diff.removed_word.bg.unwrap());
    assert_eq!((buffer[(4, 2)].symbol(), style(4)), ("x", word));
    assert_eq!(style(5), style(0), "the line goes on as it was");
    assert_eq!(style(39), style(0), "through the trailing blanks");
    assert_eq!(buffer[(4, 3)].bg, diff.added_word.bg.unwrap());
    assert_eq!(buffer[(39, 3)].bg, diff.added.bg.unwrap());
}

#[test]
fn unified_changes_fill_wrapped_rows_up_to_the_scroll_bar_in_every_theme() {
    let unified = b"@@ -1,2 +1,2 @@\n-abcdefghijklmnopqrst\n+ABCDEFGHIJKLMNOPQRST\n x\n";
    for &name in Theme::NAMES {
        for depth in [ColorDepth::TrueColor, ColorDepth::Indexed] {
            let mut app = on_two_files();
            app.config.ui.theme = name.to_owned();
            app.set_color_depth(depth);
            let request = diff_request(keys(&mut app, &["f", "d"]));
            app.diffed(request.id, Ok(laid_with(request.layout, unified)));
            let mut terminal = Terminal::new(TestBackend::new(17, 8)).unwrap();
            terminal
                .draw(|frame| app.render(frame, Instant::now(), &TimeZone::UTC))
                .unwrap();
            assert_eq!(app.scroll_bars()[0].1.area().x, 16);
            let cells = terminal.backend().buffer();
            let normal = app.theme.panel;
            assert_ne!(cells[(1, 2)].bg, cells[(1, 4)].bg, "{name} {depth:?}");
            for y in [2, 4] {
                let line = &cells[(1, y)];
                assert_eq!(line.fg, normal.fg.unwrap_or_default(), "{name} {depth:?}");
                assert_ne!(line.bg, normal.bg.unwrap_or_default(), "{name} {depth:?}");
                for row in [y, y + 1] {
                    assert_eq!(cells[(15, row)].bg, line.bg, "{name} {depth:?} at {row}");
                    assert_ne!(cells[(16, row)].bg, line.bg, "scroll bar in {name}");
                }
            }
        }
    }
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

/// The first two rows of the text of the viewer, without the quotes of the screen.
fn on_top(app: &mut App, width: u16) -> [String; 2] {
    let mut terminal = Terminal::new(TestBackend::new(width, 12)).unwrap();
    terminal
        .draw(|frame| app.render(frame, Instant::now(), &TimeZone::UTC))
        .unwrap();
    let screen = terminal.backend().to_string();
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
fn the_viewer_fits_both_columns_to_each_frame_keeping_the_pair_on_top() {
    let mut app = on_two_files();
    app.config.diff.split = true;
    let request = diff_request(keys(&mut app, &["f", "d"]));
    let unified = thirty_changed();
    assert!(
        app.diffed(request.id, Ok(laid_with(request.layout, &unified)))
            .is_empty()
    );
    keys(&mut app, &["j"; 10]);
    let before = on_top(&mut app, 80);
    assert!(before[0].starts_with("┃10 old 10"), "{before:?}");
    let narrow = on_top(&mut app, 18);
    assert!(
        narrow[0].starts_with("┃10 old  ┃10 new") && narrow[1].starts_with("┃   »10  ┃   »10"),
        "{narrow:?}"
    );
    assert!(keys(&mut app, &["j"]).is_empty());
    assert!(on_top(&mut app, 18)[0].starts_with("┃   »10  ┃   »10"));
    assert_eq!(on_top(&mut app, 80), before);
    assert!(app.read_more().is_empty());
    assert!(!request.cancel.is_cancelled());
}

#[test]
fn a_failed_r_restores_the_columns_at_the_current_width() {
    let mut app = on_two_files();
    app.config.diff.split = true;
    let request = diff_request(keys(&mut app, &["f", "d"]));
    app.diffed(request.id, Ok(laid_with(request.layout, &thirty_changed())));
    keys(&mut app, &["j"; 10]);
    assert!(on_top(&mut app, 60)[0].starts_with("┃10 old 10                    ┃10 new"));
    let again = diff_request(keys(&mut app, &["shift-r"]));
    app.diffed(again.id, Err("diff is not installed".to_owned().into()));
    assert!(app.handle(action(Action::Cancel)).is_empty());
    let [top, _] = on_top(&mut app, 40);
    assert!(top.starts_with("┃10 old 10          ┃10 new"), "{top}");
}

#[test]
fn a_comparison_covered_by_the_log_fits_when_uncovered() {
    let mut app = on_two_files();
    app.about.files = Some(files());
    app.config.diff.split = true;
    let request = diff_request(keys(&mut app, &["f", "d"]));
    app.handle(action(Action::ViewLog));
    assert!(
        app.diffed(request.id, Ok(laid_with(request.layout, &thirty_changed())))
            .is_empty()
    );
    assert!(app.handle(action(Action::Cancel)).is_empty());
    let [_, pair] = on_top(&mut app, 40);
    assert!(pair.starts_with("┃ 1 old 1           ┃ 1 new"), "{pair}");
}

#[test]
fn ctrl_w_v_shows_the_same_line_of_diff_on_top_both_ways() {
    let mut app = on_two_files();
    let request = diff_request(keys(&mut app, &["f", "d"]));
    let unified = thirty_changed();
    app.diffed(request.id, Ok(laid_with(request.layout, &unified)));
    keys(&mut app, &["j"; 40]);
    let shown = on_top(&mut app, 80);
    assert!(shown[0].starts_with("new 10"), "{shown:?}");
    let effects = keys(&mut app, &["ctrl-w", "v"]);
    assert_eq!(on_top(&mut app, 80), shown);
    finish_layout(&mut app, effects);
    let beside = on_top(&mut app, 80);
    assert!(beside[0].starts_with("┃10 old 10"), "{beside:?}");
    let effects = keys(&mut app, &["f8"]);
    assert_eq!(on_top(&mut app, 80), beside);
    assert!(on_top(&mut app, 40)[0].starts_with("┃10 old 10          ┃10 new"));
    assert!(screen_of(&mut app, 12).contains("┃10 old 10"));
    assert!(app.scroll_bars().is_empty(), "the old bar takes no input");
    assert!(keys(&mut app, &["f8", "j", "shift-r"]).is_empty());
    finish_layout(&mut app, effects);
    let [below, _] = on_top(&mut app, 80);
    assert!(below.starts_with("old 10"), "the left one: {below}");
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
