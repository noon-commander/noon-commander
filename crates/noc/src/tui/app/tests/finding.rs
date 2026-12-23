use std::assert_matches;

use super::*;

/// What ripgrep found, as the search reports it.
fn findings(hits: Vec<Hit>) -> Vec<Finding> {
    hits.into_iter().map(Finding::Hit).collect()
}

/// The search the effects start, which must be one.
fn find_request(effects: &[Effect]) -> &FindRequest {
    let [Effect::Find(request)] = effects else {
        panic!("expected a search, got {effects:?}");
    };
    request
}

#[test]
#[expect(
    clippy::single_range_in_vec_init,
    reason = "matches are ranges; one is common"
)]
fn f_slash_lists_the_files_then_searches_as_the_text_is_typed() {
    let mut app = with_files(&["a1", "b2"]);
    let effects = keys(&mut app, &["f", "/"]);
    let request = find_request(&effects);
    assert_eq!(request.location, local("/srv"));
    assert!(request.host.is_none());
    assert_eq!(request.delay, Duration::ZERO, "the files show at once");
    assert!(request.query.lines().lists_files());
    assert_eq!(request.query.lines().max_per_file, 100);
    assert!(request.query.lines().walk.hidden, "as the panels show them");
    assert_eq!(request.max_results, 10_000);
    let (first, cancel) = (request.generation, request.cancel.clone());
    assert_eq!(&app.fkey_actions()[2..4], &[None, None]);
    assert_eq!(
        app.place(),
        (Mode::Insert, Context::FindInput),
        "typing in its text"
    );
    let screen = screen_of(&mut app, 24);
    assert!(
        screen.contains("═ Find · Text · rg ═"),
        "no dots in the title: {screen}"
    );
    // As the Configuration dialog changes it, with the dialog open.
    app.config.search.delay_ms = 250;
    let effects = keys(&mut app, &["r"]);
    let request = find_request(&effects);
    assert_eq!(request.query.lines().pattern, "r");
    assert_eq!(
        request.delay,
        Duration::from_millis(250),
        "[search] delay_ms"
    );
    assert!(cancel.is_cancelled(), "the search before stops");
    let generation = request.generation;
    app.found(first, vec![Finding::Hit(Hit::File(b"stale".to_vec()))]);
    assert_eq!(&app.fkey_actions()[2..4], &[None, None]);
    app.found(
        generation,
        findings(vec![
            Hit::File(b"src/run/main.rs".to_vec()),
            Hit::Line {
                number: 3,
                text: b"fn run() {}".to_vec(),
                matches: vec![3..4],
            },
        ]),
    );
    assert!(app.fkey_actions()[2..4].iter().all(Option::is_some));
    app.find_ended(generation, Ok(FindSummary::default()));
    let text = screen_of(&mut app, 24);
    assert!(
        text.contains(&format!("─ {} /srv ─", app.theme.glyphs.kinds.dir))
            && text.contains("Pattern (--smart-case):")
            && text.contains(&format!(" {}  ║", app.theme.glyphs.search_modes.regex))
            && text.contains("1 line"),
        "{text}"
    );
    assert!(
        text.contains("src/run/main.rs") && !text.contains("stale"),
        "{text}"
    );
    assert!(text.contains("{ Go to result }"), "{text}");
    // Tab goes to the files, whose globs search again.
    let effects = keys(&mut app, &["tab", "*", "."]);
    assert_eq!(effects.len(), 2);
    assert_eq!(find_request(&effects[1..]).query.lines().globs, ["*."]);
    assert_eq!(&app.fkey_actions()[2..4], &[None, None], "stale rows");
    // Esc leaves Insert mode in the field, and again closes the dialog, which stops the
    // search.
    let cancel = find_request(&effects[1..]).cancel.clone();
    keys(&mut app, &["esc"]);
    assert_eq!(app.place(), (Mode::Normal, Context::FindInput));
    keys(&mut app, &["esc"]);
    assert_eq!(app.context(), Context::Panel);
    assert!(cancel.is_cancelled());
}

#[test]
fn f_slash_on_a_host_searches_through_its_connection() {
    let mut app = at_slash();
    let effects = enter_host(&mut app, Side::Left, 1);
    let Effect::Connect { connection, .. } = one(effects) else {
        panic!("expected a connection");
    };
    let (handle, _requests) = HostHandle::channel();
    let effects = app.connected("web", connection, handle);
    answer(&mut app, effects, &Listing::Dir(Vec::new()));
    let effects = keys(&mut app, &["f", "/"]);
    let request = find_request(&effects);
    assert_matches!(request.location, Location::Remote { .. });
    assert!(request.host.is_some(), "its connection");
}

/// The app with the search of a tree open on `/srv`, which found `src/run/main.rs` with a
/// line 3 that matches, under the cursor, which has the focus.
#[expect(
    clippy::single_range_in_vec_init,
    reason = "matches are ranges; one is common"
)]
fn found_main(app: &mut App) {
    let effects = app.handle(action(Action::FindFile));
    let generation = find_request(&effects).generation;
    app.found(
        generation,
        findings(vec![
            Hit::File(b"src/run/main.rs".to_vec()),
            Hit::Line {
                number: 3,
                text: b"fn run() {}".to_vec(),
                matches: vec![3..6],
            },
        ]),
    );
    app.find_ended(generation, Ok(FindSummary::default()));
    // Past the two fields.
    keys(app, &["tab", "tab", "down"]);
    assert_eq!(app.context(), Context::Find);
}

#[test]
fn enter_on_a_file_found_goes_there_and_the_jump_list_keeps_where_the_panel_was() {
    let mut app = with_files(&["a1", "b2"]);
    found_main(&mut app);
    let effects = keys(&mut app, &["enter"]);
    assert_eq!(app.context(), Context::Panel);
    let [Effect::List { request, .. }] = &effects[..] else {
        panic!("expected a listing, got {effects:?}");
    };
    assert_eq!(request.location, local("/srv/src/run"));
    answer(
        &mut app,
        effects,
        &Listing::Dir(vec![file("lib.rs", 1), file("main.rs", 1)]),
    );
    assert_eq!(cursor_name(&app, Side::Left), "main.rs");
    keys(&mut app, &["ctrl-o"]);
    assert_eq!(app.panel(Side::Left).heading().0, local("/srv"));
}

#[test]
fn ctrl_slash_r_refreshes_find_like_alt_r_while_typing_the_pattern() {
    let mut app = loaded();
    keys(&mut app, &["f", "/", "a"]);
    for shortcut in [&["alt-r"][..], &["ctrl-/", "r"]] {
        let effects = keys(&mut app, shortcut);
        assert_eq!(find_request(&effects).query.lines().pattern, "a");
        assert_eq!(app.place(), (Mode::Insert, Context::FindInput));
    }
}

#[test]
fn refreshing_from_view_keeps_the_result_keys_available() {
    let mut app = with_files(&["a1", "b2"]);
    found_main(&mut app);
    // Past Go to result to View.
    let first = keys(&mut app, &["tab", "tab", "shift-r"]);
    let generation = find_request(&first).generation;
    assert_eq!(app.place(), (Mode::Normal, Context::Find));
    assert!(keys(&mut app, &["enter", "e"]).is_empty());
    let next = keys(&mut app, &["shift-r"]);
    let fresh = find_request(&next).generation;
    assert_ne!(fresh, generation);
    app.found(fresh, findings(vec![Hit::File(b"new.rs".to_vec())]));
    let effects = keys(&mut app, &["e"]);
    answer_sniff(&mut app, effects, TEXT);
    assert_matches!(
        app.take_handover(),
        Some(Handover::Edit { file, .. }) if file == Path::new("/srv/new.rs")
    );
}

#[test]
fn f3_views_a_file_found_at_its_line_and_f4_edits_it_there() {
    let mut app = with_files(&["a1", "b2"]);
    found_main(&mut app);
    let effects = keys(&mut app, &["f3"]);
    let Some(Effect::Read(ReadRequest { id, location, .. })) = effects.first() else {
        panic!("expected a read, got {effects:?}");
    };
    assert_eq!(*location, local("/srv/src/run/main.rs"));
    assert_eq!(app.context(), Context::Viewer);
    app.read(*id, Err("temporarily unavailable".to_owned().into()));
    let Effect::Read(retried) = one(app.handle(action(Action::Confirm))) else {
        panic!("expected another read");
    };
    let text = (1..=40)
        .map(|n| format!("line {n}"))
        .collect::<Vec<_>>()
        .join("\n");
    app.read(retried.id, Ok(whole(text)));
    let screen = screen_of(&mut app, 12);
    assert!(
        screen.contains("line 3") && !screen.contains("line 2\n"),
        "{screen}"
    );
    // The viewer goes, and the dialog is there again.
    keys(&mut app, &["q"]);
    assert_eq!(app.context(), Context::Find);
    let effects = keys(&mut app, &["f4"]);
    answer_sniff(&mut app, effects, TEXT);
    assert_matches!(
        app.take_handover(),
        Some(Handover::Edit { file, line: Some(3), .. })
            if file == Path::new("/srv/src/run/main.rs"),
    );
}

#[test]
#[expect(
    clippy::single_range_in_vec_init,
    reason = "matches are ranges; one is common"
)]
fn bracket_f_in_the_viewer_goes_through_the_files_found_with_the_cursor() {
    let mut app = with_files(&["a1"]);
    let effects = app.handle(action(Action::FindFile));
    let generation = find_request(&effects).generation;
    let line = |number| Hit::Line {
        number,
        text: b"fn run() {}".to_vec(),
        matches: vec![3..6],
    };
    app.found(
        generation,
        findings(vec![
            Hit::File(b"a.rs".to_vec()),
            line(2),
            line(4),
            Hit::File(b"src/b.rs".to_vec()),
            line(5),
        ]),
    );
    app.find_ended(generation, Ok(FindSummary::default()));
    keys(&mut app, &["tab", "tab", "down", "down"]);
    let effects = keys(&mut app, &["f3"]);
    let Some(Effect::Read(ReadRequest { id, location, .. })) = effects.first() else {
        panic!("expected a read, got {effects:?}");
    };
    assert_eq!(*location, local("/srv/a.rs"));
    app.read(*id, Ok(whole("text")));
    assert!(keys(&mut app, &["[", "f"]).is_empty(), "the first");
    let cursor = app.find.as_ref().unwrap().file_cursor();
    for step in [&["]", "f"][..], &["shift-r", "]", "f"]] {
        let effects = keys(&mut app, step);
        let Some(Effect::Read(request)) = effects.last() else {
            panic!("expected the next file");
        };
        assert_eq!(request.location, local("/srv/src/b.rs"));
        app.read(request.id, Err("gone".to_owned().into()));
        keys(&mut app, &["esc"]);
        assert_eq!(app.find.as_ref().unwrap().file_cursor(), cursor);
        assert!(screen_of(&mut app, 12).contains("/srv/a.rs"));
    }
    let effects = keys(&mut app, &["]", "f"]);
    let Some(Effect::Read(ReadRequest { id, location, .. })) = effects.first() else {
        panic!("expected a read, got {effects:?}");
    };
    assert_eq!(*location, local("/srv/src/b.rs"));
    let text = forty();
    app.read(*id, Ok(whole(text)));
    let screen = screen_of(&mut app, 12);
    assert!(
        screen.contains("line 5") && !screen.contains("line 4 "),
        "from the line that matched: {screen}"
    );
    assert!(keys(&mut app, &["]", "f"]).is_empty(), "the last");
    keys(&mut app, &["q"]);
    assert_eq!(app.context(), Context::Find);
    let effects = keys(&mut app, &["e"]);
    answer_sniff(&mut app, effects, TEXT);
    assert_matches!(
        app.take_handover(),
        Some(Handover::Edit { file, line: Some(5), .. }) if file == Path::new("/srv/src/b.rs"),
    );
}

/// Forty lines, `line 1` to `line 40`.
fn forty() -> String {
    (1..=40)
        .map(|n| format!("line {n}"))
        .collect::<Vec<_>>()
        .join("\n")
}

#[test]
fn g_f_and_e_view_and_edit_a_file_found_as_f3_and_f4_do() {
    let mut app = with_files(&["a1", "b2"]);
    found_main(&mut app);
    assert_eq!(app.place(), (Mode::Normal, Context::Find));
    let effects = keys(&mut app, &["g", "f"]);
    let Some(Effect::Read(ReadRequest { location, .. })) = effects.first() else {
        panic!("expected a read, got {effects:?}");
    };
    assert_eq!(*location, local("/srv/src/run/main.rs"));
    assert_eq!(app.context(), Context::Viewer);
    keys(&mut app, &["q"]);
    assert_eq!(app.context(), Context::Find);
    let effects = keys(&mut app, &["e"]);
    answer_sniff(&mut app, effects, TEXT);
    assert_matches!(
        app.take_handover(),
        Some(Handover::Edit { file, line: Some(3), .. })
            if file == Path::new("/srv/src/run/main.rs"),
    );
}

#[test]
fn files_and_dirs_find_names_with_fd_and_enter_opens_a_directory() {
    let mut app = with_files(&["a1", "b2"]);
    keys(&mut app, &["f", "/"]);
    // g t in Normal mode shows the next tab of the title, round, the focus staying in the field.
    let effects = keys(&mut app, &["esc", "g", "t"]);
    assert_eq!(app.place(), (Mode::Normal, Context::FindInput));
    let request = find_request(&effects);
    let FindQuery::Names(query) = &request.query else {
        panic!("expected a search by name, got {:?}", request.query);
    };
    assert!(query.pattern.is_empty() && query.walk.hidden);
    let generation = request.generation;
    let found = Finding::Entry {
        path: b"src/run".to_vec(),
        dir: true,
        matches: Vec::new(),
    };
    app.found(generation, vec![found]);
    app.find_ended(generation, Ok(FindSummary::default()));
    // Enter in the field goes to the rows, and Enter there into the directory.
    keys(&mut app, &["enter"]);
    assert_eq!(app.place(), (Mode::Normal, Context::Find));
    assert_eq!(&app.fkey_actions()[2..4], &[None, None], "a directory");
    assert!(keys(&mut app, &["f3", "f4"]).is_empty());
    let effects = keys(&mut app, &["enter"]);
    assert_eq!(app.context(), Context::Panel);
    let [Effect::List { request, .. }] = &effects[..] else {
        panic!("expected a listing, got {effects:?}");
    };
    assert_eq!(request.location, local("/srv/src/run"));
}

#[test]
fn f_f_opens_the_search_by_name_typing_in_its_text() {
    let mut app = with_files(&["a1", "b2"]);
    let effects = keys(&mut app, &["f", "f"]);
    let request = find_request(&effects);
    let FindQuery::Names(query) = &request.query else {
        panic!("expected a search by name, got {:?}", request.query);
    };
    assert_eq!(query.pattern, "");
    assert_eq!(request.location, local("/srv"));
    assert_eq!(app.place(), (Mode::Insert, Context::FindInput));
    let effects = keys(&mut app, &["m"]);
    let FindQuery::Names(query) = &find_request(&effects).query else {
        panic!("expected a search by name");
    };
    assert_eq!(query.pattern, "m");
    // Alt+2 shows the tab of Text while typing, g T in Normal mode the one before, round, and
    // a count before g t the tab of that number; Alt+1 in Normal mode the first.
    let lines = |effects: &[Effect]| matches!(find_request(effects).query, FindQuery::Lines(_));
    let effects = keys(&mut app, &["alt-2"]);
    assert!(lines(&effects));
    assert_eq!(app.place(), (Mode::Insert, Context::FindInput));
    keys(&mut app, &["n"]);
    let effects = keys(&mut app, &["esc", "g", "shift-t"]);
    assert!(!lines(&effects));
    assert!(lines(&keys(&mut app, &["2", "g", "t"])));
    assert!(!lines(&keys(&mut app, &["alt-1"])));
    assert_eq!(app.place(), (Mode::Normal, Context::FindInput));
    assert!(lines(&keys(&mut app, &["alt-2"])));
    let effects = keys(&mut app, &["a", "x"]);
    let FindQuery::Lines(query) = &find_request(&effects).query else {
        panic!("expected a search of lines");
    };
    assert_eq!(query.pattern, "mnx", "the text stays as typed");
}

#[test]
fn the_pattern_by_name_opens_as_it_matched_last_apart_from_the_text() {
    let mut app = with_files(&["a1"]);
    let syntax = |effects: &[Effect]| match &find_request(effects).query {
        FindQuery::Names(query) => query.syntax,
        FindQuery::Lines(query) => panic!("expected a search by name, got {query:?}"),
    };
    keys(&mut app, &["f", "f"]);
    let glob = noc_tools::fd::Syntax::Glob;
    assert_eq!(syntax(&keys(&mut app, &["ctrl-s", "g"])), glob);
    keys(&mut app, &["esc", "esc"]);
    assert_eq!(app.context(), Context::Panel);
    assert_eq!(syntax(&keys(&mut app, &["f", "f"])), glob, "as it was last");
    let effects = keys(&mut app, &["alt-2"]);
    assert!(
        find_request(&effects).query.lines().regex,
        "ripgrep's text keeps its own way"
    );
}

#[test]
fn the_options_open_as_they_were_last_and_first_with_the_hidden_files_as_the_panels() {
    let mut app = with_files(&["a1"]);
    let walk = |effects: &[Effect]| match &find_request(effects).query {
        FindQuery::Names(query) => query.walk,
        FindQuery::Lines(query) => panic!("expected a search by name, got {query:?}"),
    };
    assert!(walk(&keys(&mut app, &["f", "f"])).hidden, "as the panels");
    keys(&mut app, &["alt-o"]);
    assert_eq!(app.place(), (Mode::Normal, Context::ComboBox));
    // Alt+L checks --follow, and Space takes the check of --hidden, under the cursor.
    assert!(
        keys(&mut app, &["alt-l", "space"]).is_empty(),
        "no search yet"
    );
    let taken = walk(&keys(&mut app, &["enter"]));
    assert!(taken.follow && !taken.hidden);
    keys(&mut app, &["esc"]);
    assert_eq!(app.context(), Context::Panel);
    let effects = keys(&mut app, &["f", "f"]);
    assert_eq!(walk(&effects), taken, "as they were last");
}

#[test]
fn ctrl_pgdn_and_ctrl_pgup_switch_the_modes_while_typing_too() {
    let mut app = with_files(&["a1", "b2"]);
    keys(&mut app, &["f", "/", "m"]);
    let names = |effects: &[Effect]| matches!(find_request(effects).query, FindQuery::Names(_));
    assert!(names(&keys(&mut app, &["ctrl-pagedown"])));
    assert_eq!(app.place(), (Mode::Insert, Context::FindInput));
    let effects = keys(&mut app, &["n"]);
    let FindQuery::Names(query) = &find_request(&effects).query else {
        panic!("expected a search by name");
    };
    assert_eq!(query.pattern, "mn", "typing on");
    // In the filter of what it found, which goes on taking text, and on the rows.
    keys(&mut app, &["esc", "/"]);
    assert_eq!(app.place(), (Mode::Insert, Context::Find));
    assert!(!names(&keys(&mut app, &["ctrl-pageup"])));
    assert_eq!(app.place(), (Mode::Insert, Context::Find));
    assert!(names(&keys(&mut app, &["alt-1"])), "Alt and a number too");
    assert_eq!(app.place(), (Mode::Insert, Context::Find));
    assert!(!names(&keys(&mut app, &["alt-2"])));
    keys(&mut app, &["esc"]);
    assert_eq!(app.place(), (Mode::Normal, Context::Find));
    assert!(names(&keys(&mut app, &["ctrl-pageup"])), "round");
}

#[test]
#[expect(
    clippy::single_range_in_vec_init,
    reason = "matches are ranges; one is common"
)]
fn slash_filters_what_was_found_and_the_filter_opens_as_it_matched_last() {
    let mut app = with_files(&["a1"]);
    let effects = app.handle(action(Action::FindFile));
    let generation = find_request(&effects).generation;
    let line = |number, text: &str| Hit::Line {
        number,
        text: text.as_bytes().to_vec(),
        matches: vec![3..6],
    };
    app.found(
        generation,
        findings(vec![
            Hit::File(b"a.rs".to_vec()),
            line(2, "fn one() {}"),
            Hit::File(b"src/b.rs".to_vec()),
            line(5, "fn two() {}"),
        ]),
    );
    app.find_ended(generation, Ok(FindSummary::default()));
    // Past the two fields, to the rows.
    keys(&mut app, &["tab", "tab"]);
    assert_eq!(app.place(), (Mode::Normal, Context::Find));
    assert!(keys(&mut app, &["/", "t", "w"]).is_empty(), "no new search");
    assert_eq!(app.place(), (Mode::Insert, Context::Find));
    assert_eq!(app.key_place().search, Some(search::Kind::FOUND));
    let screen = screen_of(&mut app, 24);
    assert!(
        screen.contains(&filter("tw")) && screen.contains("src/b.rs") && !screen.contains("a.rs"),
        "{screen}"
    );
    assert!(screen.contains("1 of 2 lines in 1 of 2 files"), "{screen}");
    keys(&mut app, &["ctrl-s", "r"]);
    // A paste in Normal mode types in the filter too.
    keys(&mut app, &["esc"]);
    assert_eq!(app.place(), (Mode::Normal, Context::Find));
    app.paste("o");
    assert_eq!(app.place(), (Mode::Insert, Context::Find));
    assert!(screen_of(&mut app, 24).contains(&filter("two")));
    let effects = keys(&mut app, &["enter"]);
    assert_eq!(app.context(), Context::Panel);
    let [Effect::List { request, .. }] = &effects[..] else {
        panic!("expected a listing, got {effects:?}");
    };
    assert_eq!(request.location, local("/srv/src"));
    assert_eq!(app.search_opens(Slot::FindFilter).way(), Way::Regex);
}

#[test]
fn slash_opens_the_filter_from_a_field_in_normal_mode_or_after_ctrl_o() {
    let mut app = with_files(&["a1"]);
    keys(&mut app, &["f", "/"]);
    assert_eq!(app.place(), (Mode::Insert, Context::FindInput));
    assert!(
        keys(&mut app, &["ctrl-o", "/"]).is_empty(),
        "no new search: no text was typed"
    );
    assert_eq!(app.place(), (Mode::Insert, Context::Find));
    keys(&mut app, &["x", "esc"]);
    assert_eq!(app.place(), (Mode::Normal, Context::Find));
    // Alt+p goes back to the text, in Insert mode; after Esc, `/` opens the filter again.
    keys(&mut app, &["alt-p", "esc"]);
    assert_eq!(app.place(), (Mode::Normal, Context::FindInput));
    keys(&mut app, &["/"]);
    assert_eq!(app.place(), (Mode::Insert, Context::Find));
    assert!(screen_of(&mut app, 24).contains(&filter("x")));
    // The text field took no `/`, and goes back to Insert mode as Ctrl+o leaves it.
    keys(&mut app, &["alt-p"]);
    let effects = keys(&mut app, &["a"]);
    assert_eq!(find_request(&effects).query.lines().pattern, "a");
}

#[test]
fn the_wheel_scrolls_the_rows_of_the_search_wherever_the_focus_is() {
    let mut app = with_files(&["a1"]);
    let effects = app.handle(action(Action::FindFile));
    let generation = find_request(&effects).generation;
    let hits = (0..60)
        .map(|n| Finding::Hit(Hit::File(format!("f{n:02}").into_bytes())))
        .collect();
    app.found(generation, hits);
    app.find_ended(generation, Ok(FindSummary::default()));
    assert!(screen_of(&mut app, 30).contains("f00"));
    press(&mut app, Press::WheelDown, 40, 15);
    let text = screen_of(&mut app, 30);
    assert!(!text.contains("f00") && text.contains("f10"), "{text}");
    assert_eq!(app.context(), Context::FindInput, "the focus stays");
}
