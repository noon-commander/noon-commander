use std::assert_matches;

use noc_tools::diff::{Background, Compared};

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

/// The only effect, which must run the program of `f d`.
fn diff_request(effects: Vec<Effect>) -> DiffRequest {
    match one(effects) {
        Effect::Diff(request) => request,
        other => panic!("expected a comparison, got {other:?}"),
    }
}

/// The tone of the dialog in front, if one is.
fn dialog_tone(app: &App) -> Option<Tone> {
    app.dialog_in_front().map(|open| open.dialog.tone())
}

/// What the program printed: `output`, and nothing on stderr.
fn printed(output: &[u8]) -> Compared {
    Compared {
        output: output.to_vec(),
        trouble: None,
        delta_trouble: None,
        unified: None,
    }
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
    assert_eq!(app.context(), Context::Viewer);
    let text = screen_of(&mut app, 12);
    assert!(text.contains("/srv/a ↔ /srv/b"), "{text}");
    assert!(app.read_more().is_empty(), "it waits for the program");
    let output = b"--- /srv/a\n+++ /srv/b\n\x1b[31m-one\x1b[0m\n\x1b[32m+two\x1b[0m\x1b[K\n";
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

/// The only effect, which must show what `diff` printed with delta again.
fn shown_again(effects: Vec<Effect>) -> (u64, Vec<u8>, DiffLook, CancellationToken) {
    match one(effects) {
        Effect::ShowDiff {
            id,
            unified,
            look,
            cancel,
            ..
        } => (id, unified, look, cancel),
        other => panic!("expected delta again, got {other:?}"),
    }
}

#[test]
fn ctrl_w_v_shows_what_delta_showed_side_by_side_and_back_again() {
    let mut app = on_two_files();
    app.config.diff.split = true;
    app.config.ui.theme = "noon-light".to_owned();
    app.set_color_depth(ColorDepth::Indexed);
    let request = diff_request(keys(&mut app, &["f", "d"]));
    let light = DiffLook {
        split: true,
        background: Some(Background::Light),
        true_color: false,
        syntax_theme: "OneHalfLight".to_owned(),
    };
    assert_eq!(
        request.look, light,
        "as [diff] split, the theme, and the terminal say"
    );
    assert!(keys(&mut app, &["ctrl-w", "v"]).is_empty(), "it waits");
    let by_delta = Compared {
        unified: Some(b"-a\n+b\n".to_vec()),
        ..printed(b"beside\n")
    };
    app.diffed(request.id, Ok(by_delta));
    let (id, unified, look, cancel) = shown_again(keys(&mut app, &["ctrl-w", "v"]));
    let below = DiffLook {
        split: false,
        ..light
    };
    assert_eq!((unified.as_slice(), look), (&b"-a\n+b\n"[..], below));
    let viewer = &app.viewing.as_ref().unwrap().viewer;
    assert!(viewer.loading() && viewer.wraps(), "wrapped, as it was");
    assert!(
        keys(&mut app, &["ctrl-w", "v"]).is_empty(),
        "it waits again"
    );
    assert!(app.diffed(request.id, Ok(printed(b"late\n"))).is_empty());
    let below = Compared {
        unified: Some(unified),
        ..printed(b"below\n")
    };
    assert!(app.diffed(id, Ok(below)).is_empty());
    let text = screen_of(&mut app, 12);
    assert!(text.contains("below") && !text.contains("late"), "{text}");
    keys(&mut app, &["f2"]);
    // As the theme, the terminal, and the settings are now.
    app.config.ui.theme = "terminal".to_owned();
    app.config.diff.syntax_theme = "GitHub".to_owned();
    app.set_color_depth(ColorDepth::TrueColor);
    let (_, unified, look, waiting) = shown_again(keys(&mut app, &["ctrl-w", "v"]));
    let beside = DiffLook {
        split: true,
        background: None,
        true_color: true,
        syntax_theme: "GitHub".to_owned(),
    };
    assert_eq!((unified.as_slice(), look), (&b"-a\n+b\n"[..], beside));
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
    let by_delta = Compared {
        unified: Some(b"-a\n+b\n".to_vec()),
        ..printed(b"below\n")
    };
    app.diffed(request.id, Ok(by_delta));
    assert_eq!(f8(&app), Some((Action::ToggleSplit, "Split".to_owned())));
    assert!(screen_of(&mut app, 12).contains("8Split"));
    let (id, unified, look, _) = shown_again(keys(&mut app, &["f8"]));
    assert_eq!((unified.as_slice(), look.split), (&b"-a\n+b\n"[..], true));
    let beside = Compared {
        unified: Some(unified),
        ..printed(b"beside\n")
    };
    app.diffed(id, Ok(beside));
    assert_eq!(f8(&app), Some((Action::ToggleSplit, "Unsplit".to_owned())));
    app.handle(action(Action::Cancel));

    // What was not kept to show again, nothing that differs, and a file viewed.
    for output in [&b"-a\n"[..], b""] {
        let request = diff_request(keys(&mut app, &["f", "d"]));
        app.diffed(request.id, Ok(printed(output)));
        assert_eq!(f8(&app), None, "{output:?}");
        app.handle(action(Action::Cancel));
    }
    keys(&mut app, &["f3"]);
    assert_eq!(app.context(), Context::Viewer);
    assert_eq!(f8(&app), None);
}

#[test]
fn without_delta_ctrl_w_v_shows_what_diff_printed_side_by_side_too() {
    let mut app = on_two_files();
    let request = diff_request(keys(&mut app, &["f", "d"]));
    assert!(!request.look.split);
    let by_diff = Compared {
        unified: Some(b"-a\n".to_vec()),
        ..printed(b"\x1b[31m-a\x1b[0m\n")
    };
    app.diffed(request.id, Ok(by_diff));
    assert_eq!(request.colors, app.theme.diff);
    app.config.ui.theme = "catppuccin-latte".to_owned();
    app.set_color_depth(ColorDepth::Indexed);
    let effects = keys(&mut app, &["ctrl-w", "v"]);
    assert_matches!(
        &effects[..],
        [Effect::ShowDiff { unified, look, colors, .. }]
            if unified == b"-a\n" && look.split && *colors == app.theme.diff,
        "in the colors of the theme now"
    );
    assert_ne!(request.colors, app.theme.diff);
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

    // delta printed nothing of what diff did, as its config may omit it.
    let request = diff_request(keys(&mut app, &["f", "d"]));
    let omitted = Compared {
        unified: Some(b"Only in /srv/b: x\n".to_vec()),
        ..printed(b"")
    };
    app.diffed(request.id, Ok(omitted));
    let text = screen_of(&mut app, 12);
    assert!(
        text.contains("Only in /srv/b: x") && !text.contains("No differences."),
        "{text}"
    );
    app.handle(action(Action::Cancel));

    let request = diff_request(keys(&mut app, &["f", "d"]));
    let reason = "delta is not installed".to_owned().into();
    app.diffed(request.id, Err(reason));
    assert!(app.viewing.is_some(), "the error covers the viewer");
    let text = screen_of(&mut app, 12);
    assert!(
        shows_problem(
            &text,
            "Cannot compare",
            Some("/srv/a ↔ /srv/b"),
            "delta is not installed"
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
    let partly = Ok(Compared {
        trouble: Some("diff: /srv/b/x: Permission denied\x1b[2J".to_owned()),
        unified: Some(output.to_vec()),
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
    let split = Compared {
        unified: Some(unified),
        ..printed(b"beside\n")
    };
    app.diffed(id, Ok(split));
    let text = screen(&mut app);
    assert!(text.lines().nth(1).unwrap().contains(warning), "{text}");
    assert!(text.lines().nth(2).unwrap().contains("beside"), "{text}");
}

#[test]
fn what_diff_alone_printed_fits_the_viewer_side_by_side() {
    let mut app = on_two_files();
    let request = diff_request(keys(&mut app, &["f", "d"]));
    let unified = b"diff -r -u /srv/a /srv/b\n--- /srv/a\n+++ /srv/b\n@@ -98,3 +98,4 @@\n \
        one\n-two\n+2\n three\n+a line too long for its column\n";
    let formats = noc_locale::Formats::iso();
    let output = crate::tui::unified::lay_out(unified, (39, true), &formats, &app.theme.diff);
    let by_diff = Compared {
        unified: Some(unified.to_vec()),
        ..printed(&output)
    };
    app.diffed(request.id, Ok(by_diff));
    let mut terminal = Terminal::new(TestBackend::new(40, 12)).unwrap();
    terminal
        .draw(|frame| app.render(frame, Instant::now(), &TimeZone::UTC))
        .unwrap();
    insta::assert_snapshot!(terminal.backend());
}

#[test]
fn what_diff_alone_printed_shows_in_the_colors_of_the_theme() {
    let mut app = on_two_files();
    app.config.ui.theme = "catppuccin-mocha".to_owned();
    app.set_color_depth(ColorDepth::TrueColor);
    let request = diff_request(keys(&mut app, &["f", "d"]));
    let unified = b"@@ -1 +1 @@\n-let x = 1;\n+let y = 1;\n";
    let formats = noc_locale::Formats::iso();
    let output = crate::tui::unified::lay_out(unified, (39, false), &formats, &request.colors);
    let by_diff = Compared {
        unified: Some(unified.to_vec()),
        ..printed(&output)
    };
    app.diffed(request.id, Ok(by_diff));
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
    let partial = Compared {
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

#[test]
fn a_warning_from_delta_only_lasts_until_it_shows_the_diff_again() {
    for trouble in [None, Some("unreadable file")] {
        let mut app = on_two_files();
        let request = diff_request(keys(&mut app, &["f", "d"]));
        let compared = Compared {
            trouble: trouble.map(str::to_owned),
            unified: Some(b"-a\n+b\n".to_vec()),
            ..printed(b"below\n")
        };
        app.diffed(request.id, Ok(compared));
        let original = screen(&mut app);
        let (id, unified, ..) = shown_again(keys(&mut app, &["ctrl-w", "v"]));
        let partial = Compared {
            delta_trouble: Some("bad format".to_owned()),
            unified: Some(unified),
            ..printed(b"partial\n")
        };
        app.diffed(id, Ok(partial));
        assert!(screen(&mut app).contains("▌ ! Not all compared: bad format"));

        let (id, unified, ..) = shown_again(keys(&mut app, &["ctrl-w", "v"]));
        let again = Compared {
            unified: Some(unified),
            ..printed(b"below\n")
        };
        app.diffed(id, Ok(again));
        assert_eq!(
            screen(&mut app),
            original,
            "comparison warning: {trouble:?}"
        );
    }
}

#[test]
fn under_the_log_it_shows_what_came() {
    let mut app = on_two_files();
    app.about.files = Some(crate::tui::help::Files {
        home: PathBuf::from("/home/me"),
        config: PathBuf::from("/home/me/.config/noc/config.toml"),
        hosts: PathBuf::from("/home/me/.config/noc/hosts.toml"),
        workspaces: PathBuf::from("/home/me/.local/share/noc/workspaces.toml"),
        history: PathBuf::from("/home/me/.local/state/noc/history.toml"),
        recent: PathBuf::from("/home/me/.local/state/noc/recent.toml"),
        log: Ok(PathBuf::from("/home/me/.local/state/noc/logs/noc.log")),
    });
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
    let Effect::Copy(CopyRequest { id, cancel, .. }) = one(keys(&mut app, &["f", "d"])) else {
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
    let (id, sources, target, ends, options) = copy_job(keys(&mut app, &["f", "d"]));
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
    assert_eq!(request.copies, [dir]);
    let text = screen_of(&mut app, 12);
    assert!(text.contains(title), "{text}");
}

#[test]
fn a_disconnected_panel_connects_in_the_viewer_and_goes_on_copying() {
    let mut app = on_a_host_and_here();
    app.disconnect("web");
    assert!(keys(&mut app, &["f", "d"]).is_empty());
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
    let (id, _, target, _, _) = copy_job(keys(&mut app, &["f", "d"]));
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
    let Effect::ResolveLink {
        id, location, host, ..
    } = one(keys(&mut app, &["f", "d"]))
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
    let Effect::ResolveLink { id, .. } = one(keys(&mut app, &["f", "d"])) else {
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
/// a file, with the cursor of the left panel on `notes`, and of the right one on `old`; and the
/// connection to `web`.
fn both_on_a_host() -> (App, u64) {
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
    (app, connection)
}

#[test]
fn on_one_host_diff_runs_there_and_where_it_has_none_they_are_copied_here() {
    use crate::tui::machine::Identity;

    let (mut app, connection) = both_on_a_host();
    // Until id ran there, the host may serve SFTP alone, which would answer for diff.
    let Effect::ResolveLink { id, cancel, .. } = one(keys(&mut app, &["f", "d"])) else {
        panic!("expected the symlink first");
    };
    assert_eq!(app.context(), Context::Viewer);
    keys(&mut app, &["esc"]);
    assert!(cancel.is_cancelled());
    assert!(app.link_resolved(id, Ok(remote("web", "/old"))).is_empty());
    app.identified("web", connection, Identity::parse(b"1000\n", b"1000\n"));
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
    let text = screen_of(&mut app, 12);
    assert!(
        text.contains("web:/home/deploy/notes ↔ web:/home/deploy/old"),
        "{text}"
    );
    let viewer = app.viewing.as_ref().unwrap().id;
    let effects = app.no_diff_on_host(request.id);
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
    assert!(!request.cancel.is_cancelled());
    app.diffed(local.id, Ok(printed(b"-old\n+new\n")));
    assert_eq!(app.viewing.as_ref().unwrap().id, viewer);
    assert!(screen_of(&mut app, 12).contains("+new"));
    keys(&mut app, &["esc"]);
    assert_eq!(app.context(), Context::Panel);
}

#[test]
fn aborting_the_second_copy_removes_both_and_closes_the_waiting_viewer() {
    let (mut app, _) = both_on_a_host();
    let Effect::ResolveLink { id, .. } = one(keys(&mut app, &["f", "d"])) else {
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
