use super::*;
use crate::i18n::fl;
use crate::tui::search::Case;

#[test]
fn ctrl_c_in_the_list_of_completions_closes_the_dialog_as_everywhere() {
    let mut app = loaded();
    app.handle(action(Action::GoToDir));
    type_text(&mut app, "left/");
    let (generation, ..) = names_request(&app.handle(action(Action::Complete)));
    app.names(generation, Ok(names_of(&[("a", true), ("b", true)])), &[]);
    assert_eq!(app.context(), Context::Completion);
    keys(&mut app, &["ctrl-c"]);
    assert!(app.dialogs.is_empty());
}

#[test]
fn completing_a_path_preserves_graphemes_on_both_sides_of_the_cursor() {
    let mut app = loaded();
    app.handle(action(Action::GoToDir));
    type_text(&mut app, "cafe\u{301}/p👩‍💻");
    keys(&mut app, &["left"]);
    let (generation, dir, ..) = names_request(&keys(&mut app, &["tab"]));
    assert_eq!(dir, local("/srv/cafe\u{301}"));
    app.names(generation, Ok(names_of(&[("p❤️", true)])), &[]);
    assert_eq!(field(&app), "cafe\u{301}/p❤️/|👩‍💻");
}

#[test]
fn tab_completes_go_to_dir_from_the_directory_typed() {
    let mut app = loaded();
    app.handle(action(Action::GoToDir));
    type_text(&mut app, "left/pr");
    let (generation, dir, through, hosts) = names_request(&app.handle(action(Action::Complete)));
    assert_eq!((dir, through, hosts), (local("/srv/left"), false, false));
    let entries = [
        ("project-b", true),
        ("project-a", true),
        ("press.txt", false),
    ];
    app.names(generation, Ok(names_of(&entries)), &[]);
    assert_eq!(
        field(&app),
        "left/project-|",
        "the start they share, as vim's wildmode=longest:full,full; no files"
    );
    assert_eq!(app.place(), (Mode::Insert, Context::Completion));
    let text = screen_of(&mut app, 20);
    assert!(
        text.contains("project-a/") && text.contains("project-b/"),
        "{text}"
    );

    // Moves put each match in at once, round through what was typed, as in vim.
    let mut after = |keys_typed: &[&str]| {
        keys(&mut app, keys_typed);
        field(&app)
    };
    assert_eq!(
        after(&["tab"]),
        "left/project-a/|",
        "the first in the list's order"
    );
    assert_eq!(after(&["tab"]), "left/project-b/|");
    assert_eq!(
        after(&["tab"]),
        "left/pr|",
        "after the last, what was typed, without the start they share, as in vim"
    );
    assert_eq!(after(&["ctrl-n"]), "left/project-a/|");
    assert_eq!(after(&["backtab"]), "left/pr|", "before the first, too");
    assert_eq!(after(&["backtab"]), "left/project-b/|");
    assert_eq!(after(&["ctrl-p"]), "left/project-a/|");
    assert_eq!(after(&["up"]), "left/pr|");
    assert_eq!(after(&["down"]), "left/project-a/|");
    assert_eq!(after(&["pagedown"]), "left/project-b/|");
    assert_eq!(after(&["pagedown"]), "left/pr|");
    assert_eq!(after(&["pageup"]), "left/project-b/|");
    // Ctrl+y keeps the match.
    assert_eq!(after(&["ctrl-y"]), "left/project-b/|");
    assert_eq!(app.place(), (Mode::Insert, Context::PathInput));

    // Ctrl+e puts back what was typed.
    let two = names_of(&[("x", true), ("y", true)]);
    let (generation, dir, ..) = names_request(&keys(&mut app, &["tab"]));
    assert_eq!(dir, local("/srv/left/project-b"));
    app.names(generation, Ok(two.clone()), &[]);
    assert_eq!(field(&app), "left/project-b/|", "nothing they share");
    keys(&mut app, &["ctrl-n"]);
    assert_eq!(field(&app), "left/project-b/x/|");
    keys(&mut app, &["ctrl-e"]);
    assert_eq!(field(&app), "left/project-b/|");
    assert_eq!(app.place(), (Mode::Insert, Context::PathInput));

    // Esc puts back what was typed, as Ctrl+e, in Insert mode; then it goes to Normal mode.
    let (generation, ..) = names_request(&app.handle(action(Action::Complete)));
    app.names(generation, Ok(two.clone()), &[]);
    keys(&mut app, &["esc"]);
    assert_eq!(app.place(), (Mode::Insert, Context::PathInput));
    assert_eq!(field(&app), "left/project-b/|");
    keys(&mut app, &["esc"]);
    assert_eq!(app.place(), (Mode::Normal, Context::PathInput));

    // Other keys close the list and go to the field, with the match in it; typing edits the
    // field, and lists the directory it goes into.
    app.dialogs[0].dialog.set_text(0, "left/");
    let (generation, ..) = names_request(&app.handle(action(Action::Complete)));
    app.names(generation, Ok(two.clone()), &[]);
    keys(&mut app, &["down"]);
    let (_, dir, ..) = names_request(&app.handle(Resolved::Insert('z')));
    assert_eq!(dir, local("/srv/left/x"));
    assert_eq!(app.context(), Context::Completion, "waiting for the names");
    assert_eq!(field(&app), "left/x/z|");
    // The list stays meanwhile, then a skeleton of its size stands for its rows.
    let now = Instant::now();
    assert!(screen_at(&mut app, 20, now).contains("y/"));
    let veiled = screen_at(&mut app, 20, now + spinner::DELAY);
    assert!(!veiled.contains("y/"), "{veiled}");
    assert_eq!(skeleton_rows(&veiled), 2, "{veiled}");
    keys(&mut app, &["ctrl-e"]);

    // An edit while the names are on their way filters them once they come, as in the list.
    let (generation, ..) = names_request(&app.handle(action(Action::Complete)));
    assert!(
        app.handle(action(Action::Backspace)).is_empty(),
        "the same directory"
    );
    app.names(generation, Ok(names_of(&[("xyz", true)])), &[]);
    assert_eq!(field(&app), "left/x/|", "none put in, as after an edit");
    assert_eq!(app.context(), Context::Completion);
    keys(&mut app, &["ctrl-e"]);
    // A reply that nothing matches is dropped: names that start with a dot, where the panels
    // hide them.
    app.config.ui.show_hidden = false;
    let (generation, ..) = names_request(&app.handle(action(Action::Complete)));
    app.names(generation, Ok(names_of(&[(".git", true)])), &[]);
    assert_eq!(field(&app), "left/x/|");
    assert_eq!(app.context(), Context::PathInput);
    // Where the panels show them, they complete with no dot typed.
    app.config.ui.show_hidden = true;
    let (generation, ..) = names_request(&app.handle(action(Action::Complete)));
    app.names(generation, Ok(names_of(&[(".git", true)])), &[]);
    assert_eq!(field(&app), "left/x/.git/|");
}

#[test]
fn left_and_right_in_the_list_complete_as_tab_in_the_directory_above_and_the_one_chosen() {
    let mut app = loaded();
    app.handle(action(Action::GoToDir));
    type_text(&mut app, "left/project-b/");
    let two = names_of(&[("x", true), ("y", true)]);
    let (generation, ..) = names_request(&keys(&mut app, &["tab"]));
    app.names(generation, Ok(two.clone()), &[]);
    let (generation, dir, ..) = names_request(&keys(&mut app, &["down", "right"]));
    assert_eq!(field(&app), "left/project-b/x/|");
    assert_eq!(dir, local("/srv/left/project-b/x"));
    let shared = names_of(&[("report-1", true), ("report-2", true)]);
    app.names(generation, Ok(shared), &[]);
    assert_eq!(field(&app), "left/project-b/x/report-|");
    assert_eq!(app.context(), Context::Completion);
    keys(&mut app, &["tab"]);
    let (generation, dir, ..) = names_request(&keys(&mut app, &["left"]));
    assert_eq!(
        (field(&app), dir),
        ("left/project-b/|".to_owned(), local("/srv/left/project-b"))
    );
    // The list stays until the names come, its rows taking no keys, then a skeleton of its
    // size stands for them.
    let now = Instant::now();
    let young = screen_at(&mut app, 20, now);
    assert!(young.contains("report-2/"), "{young}");
    keys(&mut app, &["down", "ctrl-y"]);
    assert_eq!(field(&app), "left/project-b/|");
    let veiled = screen_at(&mut app, 20, now + spinner::DELAY);
    assert_eq!(skeleton_rows(&veiled), 2, "{veiled}");
    app.names(generation, Ok(two), &[]);
    assert_eq!(field(&app), "left/project-b/|");
    keys(&mut app, &["down", "down", "ctrl-e"]);
    assert_eq!(field(&app), "left/project-b/|");
}

#[test]
fn tab_puts_in_the_start_the_matches_share_which_ctrl_e_takes_out_as_in_vim() {
    let mut app = loaded();
    app.handle(action(Action::GoToDir));
    type_text(&mut app, "left/doc");
    let (generation, ..) = names_request(&keys(&mut app, &["tab"]));
    let entries = names_of(&[
        ("Documents", true),
        ("Documentation", true),
        ("Downloads", true),
    ]);
    app.names(generation, Ok(entries.clone()), &[]);
    assert_eq!(field(&app), "left/Document|", "as the names have it");
    assert_eq!(app.context(), Context::Completion);
    let text = screen_of(&mut app, 20);
    assert!(
        text.contains("Documents/") && !text.contains("Downloads/"),
        "{text}"
    );
    keys(&mut app, &["tab"]);
    assert_eq!(field(&app), "left/Documentation/|", "then the first");
    keys(&mut app, &["tab", "tab"]);
    assert_eq!(field(&app), "left/doc|", "round, what was typed");
    // Esc puts back what was typed, as Ctrl+e; Enter keeps what is in the field.
    keys(&mut app, &["ctrl-e"]);
    let (generation, ..) = names_request(&keys(&mut app, &["tab"]));
    app.names(generation, Ok(entries.clone()), &[]);
    keys(&mut app, &["esc"]);
    assert_eq!(field(&app), "left/doc|");
    assert_eq!(app.context(), Context::PathInput);
    let (generation, ..) = names_request(&keys(&mut app, &["tab"]));
    app.names(generation, Ok(entries), &[]);
    assert!(keys(&mut app, &["enter"]).is_empty());
    assert_eq!(field(&app), "left/Document|");
    assert_eq!(app.context(), Context::PathInput, "the dialog stays");
}

#[test]
fn ok_follows_the_path_inserted_or_restored_by_completion() {
    let mut app = loaded();
    app.handle(action(Action::GoToDir));
    let (generation, ..) = names_request(&keys(&mut app, &["tab"]));
    assert!(!app.dialogs[0].dialog.button_enabled(Button::Ok));
    let entries = names_of(&[("src", true), ("srv", true)]);
    app.names(generation, Ok(entries), &[]);
    assert_eq!(field(&app), "sr|");
    assert!(app.dialogs[0].dialog.button_enabled(Button::Ok));
    assert!(keys(&mut app, &["ctrl-e", "enter"]).is_empty());
    assert_eq!(app.context(), Context::PathInput);
    assert_eq!(field(&app), "|");
    assert!(!app.dialogs[0].dialog.button_enabled(Button::Ok));

    let (generation, ..) = names_request(&keys(&mut app, &["tab"]));
    app.names(generation, Ok(names_of(&[("left", true)])), &[]);
    let effects = keys(&mut app, &["enter"]);
    assert_eq!(listings(&effects), [(Side::Left, local("/srv/left"))]);
}

#[test]
fn enter_in_the_list_of_completions_keeps_the_match_and_the_next_confirms() {
    let mut app = loaded();
    app.handle(action(Action::GoToDir));
    type_text(&mut app, "ri");
    let (generation, ..) = names_request(&app.handle(action(Action::Complete)));
    app.names(
        generation,
        Ok(names_of(&[("right", true), ("rig", true)])),
        &[],
    );
    assert_eq!(field(&app), "rig|", "the start they share");
    assert!(keys(&mut app, &["tab", "tab", "enter"]).is_empty());
    assert_eq!(field(&app), "right/|");
    assert_eq!(
        app.context(),
        Context::PathInput,
        "the list closed, the dialog not"
    );
    // With none chosen, what was typed: a new name stays as it is.
    app.dialogs[0].dialog.set_text(0, "ri");
    let (generation, ..) = names_request(&keys(&mut app, &["ctrl-d"]));
    app.names(
        generation,
        Ok(names_of(&[("right", true), ("rig", true)])),
        &[],
    );
    assert!(keys(&mut app, &["enter"]).is_empty());
    assert_eq!(field(&app), "ri|");
    assert_eq!(app.context(), Context::PathInput);
    app.dialogs[0].dialog.set_text(0, "right/");
    let effects = keys(&mut app, &["enter"]);
    assert!(app.dialogs.is_empty());
    let [Effect::List { request, .. }] = &effects[..] else {
        panic!("expected a listing, got {effects:?}");
    };
    assert_eq!(request.location, local("/srv/right"));
}

#[test]
fn ctrl_d_lists_the_matches_and_typing_filters_them() {
    let mut app = loaded();
    app.config.ui.default_search_mode = SearchMode::Plain;
    app.handle(action(Action::GoToDir));
    type_text(&mut app, "left/p");
    let (generation, dir, ..) = names_request(&keys(&mut app, &["ctrl-d"]));
    assert_eq!(dir, local("/srv/left"));
    let entries = names_of(&[
        ("plum", true),
        ("pear", true),
        ("plan", true),
        ("apple", true),
    ]);
    app.names(generation, Ok(entries.clone()), &[]);
    assert_eq!(field(&app), "left/p|", "none put in");
    assert_eq!(app.context(), Context::Completion);
    let text = screen_of(&mut app, 20);
    assert!(
        text.contains("pear/") && text.contains("plum/") && !text.contains("apple/"),
        "{text}"
    );

    // Typing filters the names listed, without listing them again, and Backspace widens them.
    assert!(keys(&mut app, &["l"]).is_empty());
    assert_eq!(field(&app), "left/pl|");
    let text = screen_of(&mut app, 20);
    assert!(text.contains("plan/") && !text.contains("pear/"), "{text}");
    assert!(keys(&mut app, &["backspace"]).is_empty());
    assert!(screen_of(&mut app, 20).contains("pear/"));
    // Tab puts in the next, from what was typed, and keeps the only one left.
    keys(&mut app, &["tab"]);
    assert_eq!(field(&app), "left/pear/|");
    keys(&mut app, &["ctrl-e", "l", "u"]);
    assert_eq!(field(&app), "left/plu|");
    assert_eq!(app.context(), Context::PathInput, "Ctrl+e closed it");
    let (generation, ..) = names_request(&keys(&mut app, &["ctrl-d"]));
    app.names(generation, Ok(entries.clone()), &[]);
    assert_eq!(app.context(), Context::Completion, "a list of one");
    keys(&mut app, &["tab"]);
    assert_eq!(field(&app), "left/plum/|");
    assert_eq!(app.context(), Context::PathInput, "kept");

    // A `/` lists the directory it names; Ctrl+y keeps the first, none being chosen.
    app.dialogs[0].dialog.set_text(0, "left/");
    let (generation, ..) = names_request(&keys(&mut app, &["ctrl-space"]));
    app.names(generation, Ok(entries.clone()), &[]);
    let (generation, dir, ..) = names_request(&keys(&mut app, &["p", "e", "a", "r", "/"]));
    assert_eq!(dir, local("/srv/left/pear"));
    app.names(generation, Ok(names_of(&[("a", true), ("b", true)])), &[]);
    assert_eq!(field(&app), "left/pear/|");
    keys(&mut app, &["ctrl-y"]);
    assert_eq!(field(&app), "left/pear/a/|");
    assert_eq!(app.context(), Context::PathInput);

    // What was typed before the names came filters them; nothing matching closes the list.
    app.dialogs[0].dialog.set_text(0, "left/");
    let (generation, ..) = names_request(&keys(&mut app, &["ctrl-d"]));
    assert!(keys(&mut app, &["p", "l"]).is_empty(), "no new listing");
    app.names(generation, Ok(entries.clone()), &[]);
    let text = screen_of(&mut app, 20);
    assert!(text.contains("plan/") && !text.contains("pear/"), "{text}");
    // A paste filters it too, but one the field takes nothing of leaves it.
    assert!(app.paste("\n").is_empty());
    assert_eq!(app.context(), Context::Completion);
    assert!(app.paste("z").is_empty());
    assert!(app.completion.is_none());
    assert_eq!(field(&app), "left/plz|");
}

#[test]
fn ctrl_d_in_the_list_lists_what_was_typed_again_and_its_rows_take_nothing_meanwhile() {
    let mut app = loaded();
    app.handle(action(Action::GoToDir));
    type_text(&mut app, "left/p");
    let (generation, ..) = names_request(&keys(&mut app, &["tab"]));
    app.names(
        generation,
        Ok(names_of(&[("plum", true), ("pear", true)])),
        &[],
    );
    keys(&mut app, &["tab"]);
    assert_eq!(field(&app), "left/pear/|");
    // Ctrl+d puts back what was typed and lists its directory again, not the one chosen; the
    // list stays until the names come, so that it does not blink, and once the wait shows, a
    // skeleton of its rows stands for them.
    let (_, dir, ..) = names_request(&keys(&mut app, &["ctrl-d"]));
    assert_eq!(dir, local("/srv/left"));
    assert_eq!(field(&app), "left/p|");
    assert_eq!(app.context(), Context::Completion);
    // Its rows take no keys and no clicks meanwhile, as they may not be those to come.
    let (x, y) = find(&mut app, "plum/");
    press(&mut app, Press::DoubleClick, x, y);
    keys(&mut app, &["down", "tab", "pagedown", "ctrl-y"]);
    assert_eq!(field(&app), "left/p|");
    assert_eq!(app.context(), Context::Completion);
    let veiled = screen_at(&mut app, 20, Instant::now() + spinner::DELAY);
    assert!(!veiled.contains("plum/"), "{veiled}");
    assert_eq!(skeleton_rows(&veiled), 2, "as many as it had: {veiled}");
    // Ctrl+d again lists them again, the wait going on, so that the rows do not come back.
    let shows = |app: &App| app.completion.as_ref().and_then(|now| now.wait.shows());
    let before = shows(&app);
    let (generation, ..) = names_request(&keys(&mut app, &["ctrl-d"]));
    assert!(before.is_some());
    assert_eq!(shows(&app), before);
    let three = names_of(&[("plum", true), ("pear", true), ("peach", true)]);
    app.names(generation, Ok(three), &[]);
    assert!(screen_of(&mut app, 20).contains("peach/"));
    assert_eq!(field(&app), "left/p|", "none put in");
    keys(&mut app, &["down"]);
    assert_eq!(field(&app), "left/peach/|", "the rows that came take them");
    // Nothing matching now closes it.
    let (generation, ..) = names_request(&keys(&mut app, &["ctrl-d"]));
    app.names(generation, Ok(names_of(&[("kiwi", true)])), &[]);
    assert!(app.completion.is_none());
    assert_eq!(field(&app), "left/p|");
}

#[test]
fn while_the_names_come_a_skeleton_as_long_as_the_last_list_stands_for_it() {
    let mut app = loaded();
    app.handle(action(Action::GoToDir));
    type_text(&mut app, "left/");
    let (generation, ..) = names_request(&keys(&mut app, &["tab"]));
    // The list is open from the Tab on, but shows only once the wait does: one row the first
    // time.
    assert_eq!(app.place(), (Mode::Insert, Context::Completion));
    let start = Instant::now();
    let young = screen_at(&mut app, 20, start);
    assert_eq!(skeleton_rows(&young), 0, "{young}");
    assert_eq!(app.spin_due(start), Some(start + spinner::DELAY));
    let waiting = screen_at(&mut app, 20, start + spinner::DELAY);
    assert_eq!(skeleton_rows(&waiting), 1, "{waiting}");
    keys(&mut app, &["down", "tab", "ctrl-y"]);
    assert_eq!(field(&app), "left/|", "no rows to take");
    let three = names_of(&[("alpha", true), ("beta", true), ("bravo", true)]);
    app.names(generation, Ok(three.clone()), &[]);
    assert!(screen_of(&mut app, 20).contains("alpha/"));

    // Then as many as that list had; typing filters what comes, as in the list.
    keys(&mut app, &["ctrl-e"]);
    let (generation, ..) = names_request(&keys(&mut app, &["tab"]));
    assert_eq!(skeleton_rows(&screen_of(&mut app, 20)), 3);
    assert!(keys(&mut app, &["b"]).is_empty(), "the same directory");
    app.names(generation, Ok(three.clone()), &[]);
    assert_eq!(field(&app), "left/b|", "none put in, as after an edit");
    let text = screen_of(&mut app, 20);
    assert!(
        text.contains("beta/") && text.contains("bravo/") && !text.contains("alpha/"),
        "{text}"
    );

    // Esc, Ctrl+e, and Enter close it, the names coming too late.
    keys(&mut app, &["ctrl-e"]);
    for key in ["esc", "ctrl-e", "enter"] {
        let (generation, ..) = names_request(&keys(&mut app, &["tab"]));
        keys(&mut app, &[key]);
        assert_eq!(app.place(), (Mode::Insert, Context::PathInput), "{key}");
        app.names(generation, Ok(three.clone()), &[]);
        assert!(app.completion.is_none(), "{key}");
        assert_eq!(field(&app), "left/b|", "{key}");
    }
    assert_eq!(app.dialogs.len(), 1, "Enter closed the list alone");

    // Over the command line too, as many rows as the last list had as its names came.
    app.handle(action(Action::Cancel));
    app.handle(action(Action::Shell));
    type_text(&mut app, "cat ");
    let (generation, ..) = names_request(&keys(&mut app, &["tab"]));
    assert_eq!(app.context(), Context::CommandCompletion);
    let text = screen_of(&mut app, 20);
    assert_eq!(skeleton_rows(&text), 2, "{text}");
    app.names(generation, Ok(three), &[]);
    assert!(screen_of(&mut app, 20).contains("alpha/"));
}

#[test]
fn the_skeleton_of_the_list_of_completions_stands_where_its_rows_will() {
    let mut app = loaded();
    app.handle(action(Action::GoToDir));
    type_text(&mut app, "left/");
    let (generation, ..) = names_request(&keys(&mut app, &["tab"]));
    let three = names_of(&[("alpha", true), ("beta", true), ("bravo", true)]);
    app.names(generation, Ok(three), &[]);
    let names = screen_of_size(&mut app, (60, 14));
    keys(&mut app, &["ctrl-d"]);
    let field = screen_of_size(&mut app, (60, 14));
    app.handle(action(Action::Cancel));
    app.handle(action(Action::Shell));
    type_text(&mut app, "cat ");
    keys(&mut app, &["tab"]);
    let line = screen_of_size(&mut app, (60, 14));
    insta::assert_snapshot!(format!("{names}\n{field}\n{line}"));
}

/// The lines of the screen `text` with a skeleton in the list of completions.
fn skeleton_rows(text: &str) -> usize {
    text.lines().filter(|line| line.contains("│ ---")).count()
}

/// The screen `width` by `height`, once spinners that start now show.
fn screen_of_size(app: &mut App, (width, height): (u16, u16)) -> String {
    let now = Instant::now();
    let mut terminal = Terminal::new(TestBackend::new(width, height)).unwrap();
    for at in [now, now + spinner::DELAY] {
        terminal
            .draw(|frame| app.render(frame, at, &TimeZone::UTC))
            .unwrap();
    }
    terminal.backend().to_string()
}

#[test]
fn right_on_what_is_no_directory_closes_the_list_and_moves_the_cursor() {
    let mut app = loaded();
    app.handle(action(Action::GoToDir));
    type_text(&mut app, "p");
    let (generation, ..) = names_request(&keys(&mut app, &["left", "ctrl-d"]));
    app.names(
        generation,
        Ok(names_of(&[("pear", true), ("plum", true)])),
        &[],
    );
    assert_eq!(app.context(), Context::Completion);
    assert_eq!(field(&app), "|p");
    assert!(
        keys(&mut app, &["right"]).is_empty(),
        "what was typed is no directory"
    );
    assert!(app.completion.is_none());
    assert_eq!(field(&app), "p|");

    // On the command line too.
    app.handle(action(Action::Cancel));
    app.handle(action(Action::Shell));
    type_text(&mut app, "cat a");
    let (generation, ..) = names_request(&keys(&mut app, &["left", "ctrl-d"]));
    app.names(generation, Ok(names_of(&[("a", false), ("b", false)])), &[]);
    assert_eq!(line_text(&app), "cat |a");
    assert!(keys(&mut app, &["right"]).is_empty());
    assert_eq!(app.context(), Context::CommandLine);
    assert_eq!(line_text(&app), "cat a|");
}

#[test]
fn shift_tab_completes_as_tab_then_goes_from_the_last_match() {
    let mut app = loaded();
    app.handle(action(Action::GoToDir));
    type_text(&mut app, "left/p");
    let (generation, ..) = names_request(&keys(&mut app, &["backtab"]));
    let entries = names_of(&[("plum", true), ("pear", true), ("plan", true)]);
    app.names(generation, Ok(entries), &[]);
    assert_eq!(field(&app), "left/p|", "none put in, as with Tab");
    assert_eq!(app.context(), Context::Completion);
    keys(&mut app, &["backtab"]);
    assert_eq!(field(&app), "left/plum/|", "the last in the list's order");
    keys(&mut app, &["backtab"]);
    assert_eq!(field(&app), "left/plan/|", "then the one before");
    // One match goes in, as with Tab.
    keys(&mut app, &["ctrl-e"]);
    app.dialogs[0].dialog.set_text(0, "left/pe");
    let (generation, ..) = names_request(&keys(&mut app, &["backtab"]));
    app.names(generation, Ok(names_of(&[("pear", true)])), &[]);
    assert_eq!(field(&app), "left/pear/|");
    assert_eq!(app.context(), Context::PathInput);

    // On the command line too, from the last though the panel's cursor is on another.
    app.handle(action(Action::Cancel));
    app.handle(action(Action::Down));
    assert_eq!(cursor_name(&app, Side::Left), "left");
    app.handle(action(Action::Shell));
    type_text(&mut app, "cat ");
    let (generation, ..) = names_request(&keys(&mut app, &["backtab"]));
    let two = names_of(&[("left", true), ("right", true)]);
    app.names(generation, Ok(two), &[]);
    assert_eq!(line_text(&app), "cat |");
    keys(&mut app, &["backtab"]);
    assert_eq!(line_text(&app), "cat right/|");
}

#[test]
fn with_icons_the_names_still_start_under_the_word_their_icons_before_it() {
    let config = Config {
        ui: UiConfig {
            icons: true,
            ..ui()
        },
        ..config()
    };
    let (mut app, effects) = App::new(Path::new("/srv"), Path::new("/home/me"), &config);
    answer(&mut app, effects, &Listing::Dir(vec![dir("left")]));
    app.handle(action(Action::Shell));
    type_text(&mut app, "cat ");
    let (generation, ..) = names_request(&keys(&mut app, &["ctrl-d"]));
    let entries = names_of(&[("main.rs", false), ("src", true)]);
    app.names(generation, Ok(entries.clone()), &[]);
    let (word, line) = find(&mut app, "cat ");
    for (entry, above) in entries.iter().zip([3, 2]) {
        let icon = Decor::new(true).kind(entry);
        let (at, row) = find(&mut app, &format!("{icon} {}", entry.display_name()));
        assert_eq!((at + 2, row + above), (word + 4, line), "{icon}");
    }
}

#[test]
fn page_keys_go_as_far_as_the_list_shows() {
    let mut app = loaded();
    app.handle(action(Action::GoToDir));
    let (generation, ..) = names_request(&keys(&mut app, &["tab"]));
    let names: Vec<String> = (0..30).map(|n| format!("d{n:02}")).collect();
    let entries: Vec<(&str, bool)> = names.iter().map(|name| (name.as_str(), true)).collect();
    app.names(generation, Ok(names_of(&entries)), &[]);
    assert_eq!(field(&app), "d|");
    // From what was typed, the first; then ten rows on, as ten show at most.
    screen_of(&mut app, 30);
    keys(&mut app, &["pagedown"]);
    assert_eq!(field(&app), "d00/|");
    keys(&mut app, &["pagedown"]);
    assert_eq!(field(&app), "d10/|");
}

#[test]
fn typing_on_the_command_line_filters_the_list_in_its_word() {
    let mut app = loaded();
    app.handle(action(Action::Shell));
    type_text(&mut app, "cat ");
    let (generation, ..) = names_request(&keys(&mut app, &["ctrl-d"]));
    let entries = names_of(&[("alpha", false), ("beta", false), ("bravo", false)]);
    app.names(generation, Ok(entries.clone()), &[]);
    assert_eq!(line_text(&app), "cat |");
    assert_eq!(app.context(), Context::CommandCompletion);
    assert!(keys(&mut app, &["b"]).is_empty());
    let text = screen_of(&mut app, 20);
    assert!(text.contains("bravo") && !text.contains("alpha"), "{text}");
    // The names start under the word, a blank and the frame before them.
    let (word, line) = find(&mut app, "cat b");
    let (name, row) = find(&mut app, "bravo");
    assert_eq!((name, row + 2), (word + 4, line));
    let bar = find(&mut app, "│ bravo");
    assert_eq!(bar.0 + 2, name);
    // As wide as vim's pop-up menu at least.
    let wide = format!("│ {:<15} │", "bravo");
    assert_eq!(find(&mut app, &wide), bar);
    // Ctrl+d in it puts back what was typed and lists it again, the list staying meanwhile.
    keys(&mut app, &["down"]);
    assert_eq!(line_text(&app), "cat beta|");
    let (generation, ..) = names_request(&keys(&mut app, &["ctrl-d"]));
    assert_eq!(line_text(&app), "cat b|");
    assert_eq!(app.context(), Context::CommandCompletion);
    app.names(generation, Ok(entries.clone()), &[]);
    assert_eq!(app.context(), Context::CommandCompletion);
    keys(&mut app, &["r", "tab"]);
    assert_eq!(line_text(&app), "cat bravo|", "the only one, kept");
    assert_eq!(app.context(), Context::CommandLine);

    // Commands are listed whole, once: edits filter them either way.
    keys(&mut app, &["ctrl-u"]);
    type_text(&mut app, "gitk");
    let (generation, _) = commands_request(&keys(&mut app, &["ctrl-d"]));
    let commands = names_of(&[("gitk", false), ("git", false), ("zsh", false)]);
    app.names(generation, Ok(commands), &[]);
    assert!(screen_of(&mut app, 20).contains("gitk"));
    assert!(keys(&mut app, &["backspace"]).is_empty(), "no new listing");
    assert_eq!(line_text(&app), "git|");
    let text = screen_of(&mut app, 20);
    assert!(text.contains("gitk") && !text.contains("zsh"), "{text}");
    assert!(keys(&mut app, &["k"]).is_empty());
    keys(&mut app, &["tab"]);
    assert_eq!(line_text(&app), "gitk|", "the only one left");
    assert_eq!(app.context(), Context::CommandLine);
    keys(&mut app, &["ctrl-u"]);
    type_text(&mut app, "cat bravo");

    // A blank starts another word, which closes the list.
    let (generation, ..) = names_request(&keys(&mut app, &["ctrl-d"]));
    app.names(generation, Ok(entries), &[]);
    assert_eq!(app.context(), Context::CommandCompletion);
    assert!(keys(&mut app, &["space"]).is_empty());
    assert!(app.completion.is_none());
    assert_eq!(line_text(&app), "cat bravo |");
}

#[test]
fn ctrl_s_in_the_list_matches_what_was_typed_again_its_way_and_case_kept() {
    let mut app = loaded();
    app.config.ui.default_search_mode = SearchMode::Plain;
    app.handle(action(Action::GoToDir));
    type_text(&mut app, "left/p");
    let (generation, ..) = names_request(&keys(&mut app, &["tab"]));
    let entries = names_of(&[
        ("plum", true),
        ("pear", true),
        ("apple", true),
        ("Pie", true),
    ]);
    app.names(generation, Ok(entries.clone()), &[]);
    keys(&mut app, &["tab"]);
    assert_eq!(field(&app), "left/pear/|");
    let text = screen_of(&mut app, 20);
    assert!(
        text.contains("Pie/") && !text.contains("apple/") && text.contains("Aa ="),
        "by their start, with smart case: {text}"
    );
    // As fzf: what was typed goes back, none chosen, and the names listed match again.
    assert!(
        keys(&mut app, &["ctrl-s", "f"]).is_empty(),
        "no new listing"
    );
    assert_eq!(field(&app), "left/p|");
    assert_eq!(app.context(), Context::Completion);
    let text = screen_of(&mut app, 20);
    assert!(text.contains("apple/") && text.contains("Aa ~"), "{text}");
    // With case, and the next way, round.
    keys(&mut app, &["down", "ctrl-s", "m"]);
    assert_eq!(field(&app), "left/p|");
    let text = screen_of(&mut app, 20);
    assert!(!text.contains("Pie/") && text.contains("AA ~"), "{text}");
    keys(&mut app, &["ctrl-s", "ctrl-s"]);
    let text = screen_of(&mut app, 20);
    assert!(text.contains("AA =") && !text.contains("apple/"), "{text}");
    // A way the list has not does nothing, nor types.
    keys(&mut app, &["ctrl-s", "r"]);
    assert_eq!(field(&app), "left/p|");
    assert_eq!(app.context(), Context::Completion);
    // The next list matches as this one did.
    keys(&mut app, &["ctrl-s", "f", "ctrl-e"]);
    assert_eq!(app.context(), Context::PathInput);
    let (generation, ..) = names_request(&keys(&mut app, &["ctrl-d"]));
    app.names(generation, Ok(entries), &[]);
    let opens = app.search_opens(Slot::Completion);
    assert_eq!((opens.way(), opens.case()), (Way::Fzf, Case::Match));
    assert!(screen_of(&mut app, 20).contains("AA ~"));
    // By their start again, with smart case; an edit filters them so.
    keys(&mut app, &["ctrl-s", "p", "ctrl-s", "a"]);
    assert!(screen_of(&mut app, 20).contains("Pie/"));
    type_text(&mut app, "x");
    assert!(app.completion.is_none(), "nothing starts with it");
    assert_eq!(field(&app), "left/px|");
    let opens = app.search_opens(Slot::Completion);
    assert_eq!((opens.way(), opens.case()), (Way::Plain, Case::Smart));
}

#[test]
fn on_the_command_line_fzf_matches_any_command_and_a_switch_to_none_says_so() {
    let mut app = loaded();
    app.set_command_dirs(vec![PathBuf::from("/usr/bin")]);
    app.handle(action(Action::Shell));
    type_text(&mut app, "mt");
    let (generation, _) = commands_request(&keys(&mut app, &["tab"]));
    let commands = names_of(&[("mytool", false), ("mount", false), ("zsh", false)]);
    app.names(generation, Ok(commands), &[]);
    assert_eq!(app.context(), Context::CommandCompletion);
    let text = screen_of(&mut app, 20);
    assert!(
        text.contains("mytool") && text.contains("mount") && !text.contains("zsh"),
        "{text}"
    );
    // No command starts with it: the list stays, and says so, for the next switch.
    assert!(keys(&mut app, &["ctrl-s", "p"]).is_empty());
    assert_eq!(line_text(&app), "mt|");
    assert_eq!(app.context(), Context::CommandCompletion);
    let text = screen_of(&mut app, 20);
    assert!(
        text.contains(&fl!("picker-nothing")) && !text.contains("mount"),
        "{text}"
    );
    assert_eq!(app.search_opens(Slot::Completion).way(), Way::Plain);
    keys(&mut app, &["ctrl-s", "f"]);
    let text = screen_of(&mut app, 20);
    assert!(text.contains("mytool") && text.contains("mount"), "{text}");
}

#[test]
fn a_switch_that_nothing_matches_keeps_the_list_and_the_dialog_until_an_edit() {
    let mut app = loaded();
    app.handle(action(Action::GoToDir));
    type_text(&mut app, "left/d");
    let (generation, ..) = names_request(&keys(&mut app, &["ctrl-d"]));
    let entries = names_of(&[("Documents", true), ("Desktop", true)]);
    app.names(generation, Ok(entries.clone()), &[]);
    assert!(screen_of(&mut app, 20).contains("Documents/"));
    // Case ignored, then case, which nothing matches: the list stays and says so, and takes the
    // next Ctrl+s Ctrl+c, which goes back to smart case rather than close the dialog.
    keys(&mut app, &["ctrl-s", "ctrl-c", "ctrl-s", "ctrl-c"]);
    assert_eq!(app.context(), Context::Completion);
    let text = screen_of(&mut app, 20);
    assert!(
        text.contains(&fl!("picker-nothing")) && !text.contains("Documents/"),
        "{text}"
    );
    // Its moves put back what was typed, which it is.
    keys(&mut app, &["tab", "down", "up"]);
    assert_eq!(field(&app), "left/d|");
    assert_eq!(app.context(), Context::Completion);
    keys(&mut app, &["ctrl-s", "ctrl-c"]);
    assert!(!app.dialogs.is_empty());
    assert_eq!(field(&app), "left/d|");
    let opens = app.search_opens(Slot::Completion);
    assert_eq!(opens.case(), Case::Smart);
    assert!(screen_of(&mut app, 20).contains("Documents/"));
    // Ctrl+y keeps what was typed, closing it.
    keys(&mut app, &["ctrl-s", "m"]);
    assert_eq!(app.context(), Context::Completion);
    keys(&mut app, &["ctrl-y"]);
    assert!(app.completion.is_none());
    assert_eq!(field(&app), "left/d|");
    // An edit that nothing matches closes it, as ever.
    app.dialogs[0].dialog.set_text(0, "left/o");
    let (generation, ..) = names_request(&keys(&mut app, &["ctrl-d"]));
    app.names(generation, Ok(entries), &[]);
    assert!(screen_of(&mut app, 20).contains("Documents/"), "as fzf");
    keys(&mut app, &["ctrl-s", "p"]);
    assert!(screen_of(&mut app, 20).contains(&fl!("picker-nothing")));
    type_text(&mut app, "x");
    assert!(app.completion.is_none());
    assert_eq!(field(&app), "left/ox|");
    assert_eq!(app.context(), Context::PathInput);
}

#[test]
fn a_switch_while_the_names_come_again_matches_them_once_they_come() {
    let mut app = loaded();
    app.config.ui.default_search_mode = SearchMode::Plain;
    app.handle(action(Action::GoToDir));
    type_text(&mut app, "left/p");
    let (generation, ..) = names_request(&keys(&mut app, &["tab"]));
    let entries = names_of(&[("plum", true), ("pear", true), ("apple", true)]);
    app.names(generation, Ok(entries.clone()), &[]);
    let (generation, ..) = names_request(&keys(&mut app, &["ctrl-d"]));
    assert!(keys(&mut app, &["ctrl-s", "f"]).is_empty());
    assert_eq!(field(&app), "left/p|");
    assert_eq!(
        app.context(),
        Context::Completion,
        "the list stays meanwhile"
    );
    app.names(generation, Ok(entries), &[]);
    assert_eq!(field(&app), "left/p|", "none put in");
    assert_eq!(app.context(), Context::Completion);
    let text = screen_of(&mut app, 20);
    assert!(text.contains("apple/") && text.contains("Aa ~"), "{text}");
    // Where nothing matches the names that come, it says so, and the next wait is as long as
    // the last list that had rows.
    let (generation, ..) = names_request(&keys(&mut app, &["ctrl-d"]));
    keys(&mut app, &["ctrl-s", "p"]);
    app.names(generation, Ok(names_of(&[("kiwi", true)])), &[]);
    assert_eq!(app.context(), Context::Completion);
    assert!(screen_of(&mut app, 20).contains(&fl!("picker-nothing")));
    keys(&mut app, &["esc"]);
    names_request(&keys(&mut app, &["tab"]));
    let veiled = screen_of(&mut app, 20);
    assert_eq!(skeleton_rows(&veiled), 3, "{veiled}");
}

#[test]
fn a_click_on_a_glyph_of_the_list_switches_it_as_the_keys_after_ctrl_s() {
    let mut app = loaded();
    app.handle(action(Action::GoToDir));
    let (generation, ..) = names_request(&keys(&mut app, &["tab"]));
    let entries = names_of(&[("alpha", true), ("beta", true)]);
    app.names(generation, Ok(entries), &[]);
    keys(&mut app, &["tab"]);
    assert_eq!(field(&app), "alpha/|");
    let (x, y) = find(&mut app, "Aa ~");
    press(&mut app, Press::Click, x + 3, y);
    assert_eq!(field(&app), "|", "what was typed");
    assert!(!app.dialogs[0].dialog.button_enabled(Button::Ok));
    assert_eq!(app.context(), Context::Completion);
    assert_eq!(find(&mut app, "Aa ="), (x, y));
    press(&mut app, Press::DoubleClick, x + 3, y);
    assert_eq!(find(&mut app, "Aa ="), (x, y), "no more than the click");
    press(&mut app, Press::Click, x, y);
    assert_eq!(find(&mut app, "aa ="), (x, y));
}

#[test]
fn a_click_on_the_list_of_completions_puts_a_match_in_and_a_double_click_keeps_it() {
    let mut app = loaded();
    app.handle(action(Action::GoToDir));
    let (generation, ..) = names_request(&app.handle(action(Action::Complete)));
    let entries = names_of(&[("alpha", true), ("beta", true), ("gamma", true)]);
    app.names(generation, Ok(entries), &[]);
    assert_eq!(field(&app), "|");
    let (x, y) = find(&mut app, "gamma/");
    press(&mut app, Press::Click, x, y);
    assert_eq!(field(&app), "gamma/|");
    assert!(app.dialogs[0].dialog.button_enabled(Button::Ok));
    assert_eq!(app.context(), Context::Completion, "the list stays");
    let (x, y) = find(&mut app, "beta/");
    press(&mut app, Press::Click, x, y);
    press(&mut app, Press::DoubleClick, x, y);
    assert_eq!(field(&app), "beta/|");
    assert_eq!(
        app.context(),
        Context::PathInput,
        "a double click closes it"
    );
}

#[test]
fn go_to_dir_completes_hosts_and_home() {
    let mut app = loaded();
    app.handle(action(Action::GoToDir));
    type_text(&mut app, "~");
    assert!(app.handle(action(Action::Complete)).is_empty());
    assert_eq!(field(&app), "~/|");
    app.handle(action(Action::DeleteToStart));
    type_text(&mut app, "we");
    let (generation, dir, _, hosts) = names_request(&app.handle(action(Action::Complete)));
    assert_eq!((dir, hosts), (local("/srv"), true));
    app.names(
        generation,
        Ok(names_of(&[("left", true)])),
        &["web".to_owned(), "db".to_owned()],
    );
    assert_eq!(field(&app), "web:|");
    // On a host that is not connected, there is nothing to read.
    type_text(&mut app, "/v");
    let (_, dir, through, hosts) = names_request(&app.handle(action(Action::Complete)));
    assert_eq!((dir, through, hosts), (remote("web", "/"), false, false));
}

#[test]
fn f5_completes_files_and_connected_hosts_and_f7_takes_no_hosts() {
    // The left panel is on web, at /home/deploy, with its cursor on notes.
    let (mut app, _) = on_a_host();
    app.handle(action(Action::Copy));
    app.handle(action(Action::DeleteToStart));
    type_text(&mut app, "w");
    let (generation, _, _, hosts) = names_request(&app.handle(action(Action::Complete)));
    assert!(!hosts, "F5 knows the connected hosts itself");
    app.names(generation, Ok(names_of(&[("x", false)])), &[]);
    assert_eq!(field(&app), "web:|");
    type_text(&mut app, "no");
    let (generation, dir, through, _) = names_request(&app.handle(action(Action::Complete)));
    assert_eq!((dir, through), (remote("web", "."), true));
    app.names(generation, Ok(names_of(&[("notes", false)])), &[]);
    assert_eq!(field(&app), "web:notes|");
    app.handle(action(Action::Cancel));

    app.handle(action(Action::Mkdir));
    app.handle(action(Action::DeleteToStart));
    type_text(&mut app, "web:x/");
    let (_, dir, ..) = names_request(&app.handle(action(Action::Complete)));
    assert_eq!(
        dir,
        remote("web", "/home/deploy/web:x"),
        "F7 names no hosts"
    );
}

/// The text of the command line, with `|` at the cursor.
fn line_text(app: &App) -> String {
    let line = app.command_line.as_ref().expect("the command line");
    let before = line.before_cursor();
    format!("{before}|{}", &line.text()[before.len()..])
}

/// The listing of commands that a Tab asks for: its generation and directories.
fn commands_request(effects: &[Effect]) -> (u64, Vec<PathBuf>) {
    match effects {
        [
            Effect::ListCommands {
                generation,
                dirs,
                with_dirs: false,
            },
        ] => (*generation, dirs.clone()),
        other => panic!("expected a listing of commands, got {other:?}"),
    }
}

#[test]
fn tab_on_the_command_line_completes_a_command_then_files_escaped_for_the_shell() {
    let mut app = loaded();
    let path = vec![PathBuf::from("/opt/bin"), PathBuf::from("/usr/bin")];
    app.set_command_dirs(path.clone());
    app.handle(action(Action::Shell));
    type_text(&mut app, "my");
    let (generation, dirs) = commands_request(&keys(&mut app, &["tab"]));
    assert_eq!(dirs, path);
    let commands = names_of(&[("mytool", false), ("my tool", false)]);
    app.names(generation, Ok(commands), &[]);
    assert_eq!(line_text(&app), "my|", "nothing more they share");
    assert_eq!(app.place(), (Mode::Insert, Context::CommandCompletion));
    keys(&mut app, &["tab"]);
    assert_eq!(line_text(&app), "my\\ tool|", "the first, escaped");
    // The list goes above the line, where the name starts, after the prompt `/srv $ `.
    assert_eq!(find(&mut app, "mytool"), (7, 8));
    assert_eq!(find(&mut app, "my tool"), (7, 7));
    keys(&mut app, &["tab", "ctrl-y"]);
    assert_eq!(line_text(&app), "mytool|");
    assert_eq!(app.context(), Context::CommandLine);

    // Later words are files and directories, from the panel's directory.
    type_text(&mut app, " sr");
    let (generation, dir, through, hosts) = names_request(&keys(&mut app, &["tab"]));
    assert_eq!((dir, through, hosts), (local("/srv"), false, false));
    let entries = [("src dir", true), ("srv.txt", false), ("other", false)];
    app.names(generation, Ok(names_of(&entries)), &[]);
    assert_eq!(line_text(&app), "mytool sr|");
    keys(&mut app, &["tab"]);
    assert_eq!(line_text(&app), "mytool src\\ dir/|");
    keys(&mut app, &["tab"]);
    assert_eq!(line_text(&app), "mytool srv.txt|");
    keys(&mut app, &["ctrl-e"]);
    assert_eq!(line_text(&app), "mytool sr|");
    // The start they share goes in escaped too, and edits filter by it.
    type_text(&mut app, "c");
    let (generation, ..) = names_request(&keys(&mut app, &["tab"]));
    let shared = [("src dir a", false), ("src dir b", false), ("srv", false)];
    app.names(generation, Ok(names_of(&shared)), &[]);
    assert_eq!(line_text(&app), "mytool src\\ dir\\ |");
    keys(&mut app, &["b"]);
    let text = screen_of(&mut app, 20);
    assert!(
        text.contains("src dir b") && !text.contains("src dir a"),
        "{text}"
    );
    keys(&mut app, &["tab"]);
    assert_eq!(
        line_text(&app),
        "mytool src\\ dir\\ b|",
        "the only one left"
    );
    app.command_line.as_mut().unwrap().set_text("mytool sr");
    assert_eq!(line_text(&app), "mytool sr|");

    // Escapes are taken out to match, and the word's directory is where it looks.
    type_text(&mut app, "c\\ d");
    let (generation, ..) = names_request(&keys(&mut app, &["tab"]));
    app.names(generation, Ok(names_of(&[("src dir", true)])), &[]);
    assert_eq!(line_text(&app), "mytool src\\ dir/|");
    assert_eq!(app.context(), Context::CommandLine, "one match, no list");
    let (generation, dir, ..) = names_request(&keys(&mut app, &["tab"]));
    assert_eq!(dir, local("/srv/src dir"));
    app.names(generation, Ok(names_of(&[("a$b", false)])), &[]);
    assert_eq!(line_text(&app), "mytool src\\ dir/a\\$b|");

    // `~` alone becomes `~/`, the home directory, as absolute paths are absolute.
    type_text(&mut app, " ~");
    assert!(keys(&mut app, &["tab"]).is_empty());
    assert_eq!(line_text(&app), "mytool src\\ dir/a\\$b ~/|");
    let (_, dir, ..) = names_request(&keys(&mut app, &["tab"]));
    assert_eq!(dir, local("/home/me"));
    type_text(&mut app, " /usr/b");
    let (_, dir, ..) = names_request(&keys(&mut app, &["tab"]));
    assert_eq!(dir, local("/usr"));
    // Enter while the names are on their way closes the list, as in it; the next one runs.
    app.handle(action(Action::Confirm));
    assert!(app.take_run().is_none());
    app.handle(action(Action::Confirm));
    let run = app.take_run().expect("a command");
    assert_eq!(run.command, "mytool src\\ dir/a\\$b ~/ /usr/b");

    // A first word with a slash names a program, or a directory, as vim's `:!` has it.
    app.handle(action(Action::Shell));
    type_text(&mut app, "./scr");
    let effects = keys(&mut app, &["tab"]);
    let [
        Effect::ListCommands {
            dirs, with_dirs, ..
        },
    ] = &effects[..]
    else {
        panic!("expected a listing of programs, got {effects:?}");
    };
    assert_eq!(
        (&dirs[..], *with_dirs),
        (&[PathBuf::from("/srv")][..], true)
    );
    // Ctrl+c closes the line, from the list too.
    let typed = ["ctrl-e", "ctrl-u", "c", "a", "t", " ", "tab"];
    let (generation, ..) = names_request(&keys(&mut app, &typed));
    app.names(generation, Ok(names_of(&[("a", false), ("b", false)])), &[]);
    assert_eq!(app.context(), Context::CommandCompletion);
    keys(&mut app, &["ctrl-c"]);
    assert!(app.command_line.is_none());
}

#[test]
fn the_list_on_the_command_line_passes_other_keys_to_the_line() {
    let mut app = loaded();
    let two = names_of(&[("left", true), ("right", true)]);
    // Enter keeps the match, and the next one runs the command with it.
    app.handle(action(Action::Shell));
    type_text(&mut app, "cat ");
    let (generation, ..) = names_request(&keys(&mut app, &["ctrl-i"]));
    app.names(generation, Ok(two.clone()), &[]);
    assert_eq!(line_text(&app), "cat |");
    keys(&mut app, &["tab", "tab", "enter"]);
    assert!(app.take_run().is_none(), "the list closed, the line not");
    assert_eq!(line_text(&app), "cat right/|");
    keys(&mut app, &["enter"]);
    assert_eq!(app.take_run().expect("a command").command, "cat right/");
    // Esc puts back what was typed; the next one closes the line, as vim's.
    app.handle(action(Action::Shell));
    type_text(&mut app, "cat ");
    let (generation, ..) = names_request(&keys(&mut app, &["tab"]));
    app.names(generation, Ok(two), &[]);
    keys(&mut app, &["tab"]);
    assert_eq!(line_text(&app), "cat left/|");
    keys(&mut app, &["esc"]);
    assert_eq!(line_text(&app), "cat |");
    assert_eq!(app.context(), Context::CommandLine);
    keys(&mut app, &["esc"]);
    assert!(app.command_line.is_none());
    // In Normal mode, Tab does nothing.
    app.handle(action(Action::Shell));
    type_text(&mut app, "cat ");
    keys(&mut app, &["ctrl-f"]);
    assert!(keys(&mut app, &["tab"]).is_empty());
    assert!(app.completion.is_none());
}

#[test]
fn the_command_line_puts_in_the_entry_under_the_cursor_first() {
    let mut app = loaded();
    let two = names_of(&[("left", true), ("right", true)]);
    app.handle(action(Action::End));
    app.handle(action(Action::Shell));
    type_text(&mut app, "cat ");
    let (generation, ..) = names_request(&keys(&mut app, &["tab"]));
    app.names(generation, Ok(two.clone()), &[]);
    assert_eq!(line_text(&app), "cat |", "none yet");
    keys(&mut app, &["tab"]);
    assert_eq!(
        line_text(&app),
        "cat right/|",
        "the cursor's, in the list's order"
    );
    keys(&mut app, &["tab"]);
    assert_eq!(line_text(&app), "cat |", "after the last, what was typed");
    keys(&mut app, &["tab"]);
    assert_eq!(line_text(&app), "cat left/|", "then round from the first");
    // Ctrl+y, with none chosen, keeps the cursor's too.
    keys(&mut app, &["ctrl-e"]);
    let (generation, ..) = names_request(&keys(&mut app, &["ctrl-d"]));
    app.names(generation, Ok(two.clone()), &[]);
    keys(&mut app, &["ctrl-y"]);
    assert_eq!(line_text(&app), "cat right/|");

    // `./` names the panel's directory too.
    app.command_line.as_mut().unwrap().set_text("cat ");
    type_text(&mut app, "./");
    let (generation, ..) = names_request(&keys(&mut app, &["tab"]));
    app.names(generation, Ok(two), &[]);
    keys(&mut app, &["tab"]);
    assert_eq!(line_text(&app), "cat ./right/|");

    // In another directory, the first, though a name there is the cursor's.
    keys(&mut app, &["ctrl-y"]);
    type_text(&mut app, " left/");
    let (generation, dir, ..) = names_request(&keys(&mut app, &["tab"]));
    assert_eq!(dir, local("/srv/left"));
    let other = names_of(&[("a", false), ("right", false)]);
    app.names(generation, Ok(other), &[]);
    keys(&mut app, &["tab"]);
    assert_eq!(line_text(&app), "cat ./right/ left/a|");

    // A command from `$PATH`, the first too.
    keys(&mut app, &["ctrl-c"]);
    app.handle(action(Action::Shell));
    type_text(&mut app, "ri");
    let (generation, ..) = commands_request(&keys(&mut app, &["tab"]));
    let commands = names_of(&[("ria", false), ("right", false)]);
    app.names(generation, Ok(commands), &[]);
    keys(&mut app, &["tab"]);
    assert_eq!(line_text(&app), "ria|");
}

#[test]
fn on_dotdot_the_command_line_puts_in_the_directory_shown_first() {
    let (mut app, effects) = App::new(Path::new("/srv/x"), Path::new("/home/me"), &config());
    answer_in(&mut app, effects, &Listing::Dir(Vec::new()));
    app.handle(action(Action::Shell));
    type_text(&mut app, "cat ../");
    let (generation, dir, ..) = names_request(&keys(&mut app, &["tab"]));
    assert_eq!(dir, local("/srv"));
    app.names(generation, Ok(names_of(&[("a", true), ("x", true)])), &[]);
    keys(&mut app, &["tab"]);
    assert_eq!(line_text(&app), "cat ../x/|");
}

#[test]
fn on_a_host_the_command_line_finds_the_cursor_from_the_home_directory_too() {
    let (mut app, connection) = on_a_host();
    app.home_found("web", connection, Some(RemotePath::from("/home/deploy")));
    app.handle(action(Action::Shell));
    type_text(&mut app, "cat ~/");
    let (generation, dir, ..) = names_request(&keys(&mut app, &["tab"]));
    assert_eq!(
        dir,
        remote("web", "."),
        "relative, where the panel's path is not"
    );
    let entries = names_of(&[("app", true), ("notes", false)]);
    app.names(generation, Ok(entries), &[]);
    keys(&mut app, &["tab"]);
    assert_eq!(line_text(&app), "cat ~/notes|");
}

#[test]
fn colon_completes_after_its_bang_and_a_host_completes_files_there() {
    let mut app = loaded();
    app.handle(action(Action::Command));
    type_text(&mut app, "wq");
    assert!(keys(&mut app, &["tab"]).is_empty(), "no shell command");
    app.command_line.as_mut().unwrap().set_text("");
    type_text(&mut app, "!gi");
    let (generation, _) = commands_request(&keys(&mut app, &["tab"]));
    app.names(generation, Ok(names_of(&[("git", false)])), &[]);
    assert_eq!(line_text(&app), "!git|");

    // On a host, every word completes as files there, through its session.
    let (mut app, _) = on_a_host();
    app.handle(action(Action::Shell));
    type_text(&mut app, "no");
    let (generation, dir, through, hosts) = names_request(&keys(&mut app, &["tab"]));
    assert_eq!(
        (dir, through, hosts),
        (remote("web", "/home/deploy"), true, false)
    );
    app.names(generation, Ok(names_of(&[("notes", false)])), &[]);
    assert_eq!(line_text(&app), "notes|");
    type_text(&mut app, " ~/s");
    let (_, dir, ..) = names_request(&keys(&mut app, &["tab"]));
    assert_eq!(dir, remote("web", "."));
}

#[test]
fn a_click_on_the_list_over_the_command_line_puts_a_match_in() {
    let mut app = loaded();
    app.handle(action(Action::Shell));
    type_text(&mut app, "cat ");
    let (generation, ..) = names_request(&keys(&mut app, &["tab"]));
    let entries = names_of(&[("alpha", false), ("beta", false), ("gamma", false)]);
    app.names(generation, Ok(entries), &[]);
    let (x, y) = find(&mut app, "beta");
    press(&mut app, Press::Click, x, y);
    assert_eq!(line_text(&app), "cat beta|");
    assert_eq!(app.context(), Context::CommandCompletion);
    let (x, y) = find(&mut app, "gamma");
    // Three lines up: alpha, what was typed, and round to gamma.
    press(&mut app, Press::WheelUp, x, y);
    assert_eq!(line_text(&app), "cat gamma|", "the wheel moves as Ctrl+p");
    press(&mut app, Press::Click, 0, 0);
    assert_eq!(
        app.context(),
        Context::CommandLine,
        "a press elsewhere closes it"
    );
    assert_eq!(line_text(&app), "cat gamma|");
}
