use super::*;
use crate::about::Detected;

fn found(version: &str, path: &str) -> Program {
    Program {
        version: Detected::Found(version.to_owned()),
        path: Detected::Found(path.to_owned()),
    }
}

#[test]
fn the_help_opens_on_about_and_then_where_it_was_left() {
    let mut app = loaded();
    app.handle(action(Action::Help));
    let text = screen_of(&mut app, 30);
    assert!(
        text.contains("Noon Commander") && text.contains("Search and renaming"),
        "{text}"
    );
    // The section and how far down it was last until the help opens again, from anywhere.
    app.handle(action(Action::NextField));
    for _ in 0..3 {
        app.handle(action(Action::Down));
    }
    app.handle(action(Action::Confirm));
    let top = screen_of(&mut app, 30);
    assert!(top.contains("Text fields in Insert mode"), "{top}");
    app.handle(action(Action::Down));
    let left = screen_of(&mut app, 30);
    assert!(!left.contains("Text fields in Insert mode"), "{left}");
    app.handle(action(Action::Cancel));
    app.handle(action(Action::Help));
    assert_eq!(screen_of(&mut app, 30), left);
    // A click on Keys goes back to the group chosen last.
    app.handle(action(Action::NextField));
    app.handle(action(Action::Home));
    assert!(screen_of(&mut app, 30).contains(" Help · About "));
    let (x, y) = find(&mut app, " Keys  ");
    press(&mut app, Press::Click, x, y);
    assert!(screen_of(&mut app, 30).contains(" Help · Keys · Text fields "));
}

#[test]
fn slash_searches_the_help_in_insert_mode_and_it_keeps_how_it_matches() {
    let mut app = loaded();
    app.handle(action(Action::Help));
    keys(&mut app, &["/", "r", "e"]);
    app.paste("gex");
    assert_eq!(app.place(), (Mode::Insert, Context::Help));
    assert_eq!(mode_of(&mut app), "INSERT · Help");
    let text = screen_of(&mut app, 30);
    assert!(text.contains(&filter("regex")), "{text}");
    keys(&mut app, &["ctrl-s", "r", "esc"]);
    assert_eq!(app.place(), (Mode::Normal, Context::Help));
    assert_eq!(app.search_opens(Slot::Help).way(), Way::Regex);
    // An answer of a tool keeps the search, and the next help opens without it.
    app.detected(Tool::Fd, found("fd 10.5.0", "/usr/bin/fd"));
    assert!(screen_of(&mut app, 30).contains(&filter("regex")));
    keys(&mut app, &["esc", "g", "?"]);
    assert_eq!(app.context(), Context::Help);
    assert!(!screen_of(&mut app, 30).contains(&filter("")));
}

#[test]
fn about_shows_the_tools_once_they_answer_and_asks_again_for_another_program() {
    let mut app = loaded();
    app.handle(action(Action::Help));
    screen_of(&mut app, 40);
    app.handle(action(Action::End));
    let text = screen_of(&mut app, 40);
    assert!(text.contains("External tools"), "{text}");
    app.detected(Tool::Editor, found("hx --vsplit", "/usr/bin/hx"));
    app.detected(Tool::Zoxide, found("zoxide 0.9.8", "/usr/bin/zoxide"));
    app.detected(
        Tool::Ripgrep,
        found("ripgrep 15.2.0", "/opt/homebrew/bin/rg"),
    );
    app.detected(Tool::Fd, found("fd 10.5.0", "/usr/bin/fd"));
    let text = screen_of(&mut app, 40);
    assert!(
        [
            "hx --vsplit",
            "/usr/bin/hx",
            "zoxide 0.9.8",
            "/usr/bin/zoxide",
            "ripgrep 15.2.0",
            "/opt/homebrew/bin/rg",
            "fd 10.5.0",
            "/usr/bin/fd",
        ]
        .iter()
        .all(|fact| text.contains(fact)),
        "the open help shows them: {text}"
    );
    assert_eq!(app.context(), Context::Help);

    let mut new = config();
    new.edit.editor = vec!["hx".to_owned()];
    let effects = app.apply_config(config(), new);
    assert!(
        effects
            .iter()
            .any(|effect| matches!(effect, Effect::Detect(Tool::Editor))),
        "{effects:?}"
    );
    let mut new = config();
    new.zoxide.program = PathBuf::from("/opt/zoxide");
    let effects = app.apply_config(config(), new);
    assert!(
        effects
            .iter()
            .any(|effect| matches!(effect, Effect::Detect(Tool::Zoxide))),
        "{effects:?}"
    );
    let mut new = config();
    new.search.program = PathBuf::from("/opt/rg");
    let effects = app.apply_config(config(), new);
    assert!(
        effects
            .iter()
            .any(|effect| matches!(effect, Effect::Detect(Tool::Ripgrep))),
        "{effects:?}"
    );
    let mut new = config();
    new.search.fd = PathBuf::from("fdfind");
    let effects = app.apply_config(config(), new);
    assert!(
        effects
            .iter()
            .any(|effect| matches!(effect, Effect::Detect(Tool::Fd))),
        "{effects:?}"
    );
    let mut new = config();
    new.diff.program = PathBuf::from("/opt/gdiff");
    let effects = app.apply_config(config(), new);
    assert!(
        effects
            .iter()
            .any(|effect| matches!(effect, Effect::Detect(Tool::Diff))),
        "{effects:?}"
    );
    let mut new = config();
    new.ui.show_hidden.toggle();
    let effects = app.apply_config(config(), new);
    assert!(
        !effects
            .iter()
            .any(|effect| matches!(effect, Effect::Detect(_)))
    );
}

#[test]
fn f1_opens_the_help_under_any_prompt() {
    let mut app = loaded();
    app.handle(action(Action::Help));
    assert_eq!(app.context(), Context::Help);
    assert!(screen(&mut app).contains("Help"));
    assert!(screen(&mut app).contains("10Cancel"));

    let (password, answer) = ask(1, PromptKind::Secret, "deploy@web's password: ");
    app.ask(password);
    assert_eq!(
        app.context(),
        Context::DialogInput,
        "the prompt takes the keys"
    );
    assert!(screen(&mut app).contains("password"));
    app.handle(action(Action::Cancel));
    assert_eq!(answer.try_recv(), Ok(None));
    assert_eq!(app.context(), Context::Help, "back to the help");
    app.handle(action(Action::Cancel));
    assert_eq!(app.context(), Context::Panel);
    assert!(!app.quits());
}

#[test]
fn says_at_the_start_that_it_cannot_write_the_log() {
    let mut app = loaded();
    let error = std::io::Error::from(std::io::ErrorKind::PermissionDenied);
    app.cannot_log(Path::new("/home/me/.local/state/noc/logs"), &error);
    let text = screen_of(&mut app, 24);
    assert!(
        text.contains("Cannot write the log")
            && text.contains("~/.local/state/noc/logs")
            && text.contains("permission denied"),
        "{text}"
    );
    app.handle(action(Action::Cancel));
    assert_eq!(app.context(), Context::Panel, "and runs on");
}
