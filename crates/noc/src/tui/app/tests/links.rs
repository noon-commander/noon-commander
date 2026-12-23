use std::assert_matches;

use super::*;

/// The only effect, which must start a link job: its id, sources, target, kind, and whether it
/// goes through a host.
fn link_job(effects: Vec<Effect>) -> (u64, Vec<Location>, Location, LinkKind, bool) {
    match one(effects) {
        Effect::Link(LinkRequest {
            id,
            sources,
            target,
            kind,
            host,
            ..
        }) => (id, sources, target, kind, host.is_some()),
        other => panic!("expected a link job, got {other:?}"),
    }
}

/// A symlink `name` to a file, which holds `text`.
fn symlink(name: &str, text: &[u8]) -> DirEntry {
    let mut entry = file(name, text.len() as u64);
    entry.metadata.kind = FileKind::Symlink;
    entry.target_kind = Some(FileKind::File);
    entry.link_target = Some(text.to_vec());
    entry
}

/// What `/srv` holds: the symlink `link`, to `target`, and the file `plain`.
fn srv() -> Listing {
    Listing::Dir(vec![symlink("link", b"../data/target"), file("plain", 1)])
}

/// An app on `/srv`, which holds [`srv`]; the cursor of the left panel on `link`.
fn with_link() -> App {
    let (mut app, effects) = App::new(Path::new("/srv"), Path::new("/home/me"), &config());
    answer(&mut app, effects, &srv());
    app.handle(action(Action::Down));
    app
}

#[test]
fn f_s_f_v_and_f_l_link_into_the_other_panel_without_attributes() {
    let kinds = [
        (
            Action::Symlink,
            LinkKind::Symlink,
            "Symlink to \"left\" at:",
        ),
        (
            Action::RelativeSymlink,
            LinkKind::RelativeSymlink,
            "Relative symlink to \"left\" at:",
        ),
        (
            Action::HardLink,
            LinkKind::HardLink,
            "Hard link to \"left\" at:",
        ),
    ];
    for (command, kind, prompt) in kinds {
        let mut app = two_directories();
        app.handle(action(command));
        let text = screen(&mut app);
        assert!(text.contains(prompt), "{text}");
        assert!(text.contains("/srv/right"), "{text}");
        assert!(!text.contains("Preserve attributes"), "{text}");
        let (_, sources, target, made, remote) = link_job(app.handle(action(Action::Confirm)));
        assert_eq!(sources, [local("/srv/left")], "{kind:?}");
        assert_eq!((target, made, remote), (local("/srv/right"), kind, false));
        assert!(app.copy_choices.preserve, "kept for copies: {kind:?}");
    }
}

#[test]
fn a_taken_name_of_a_link_offers_the_same_for_the_rest_and_no_sizes() {
    let mut app = two_directories();
    app.handle(action(Action::Symlink));
    let (id, ..) = link_job(app.handle(action(Action::Confirm)));
    let counts = Counts {
        total: 2,
        ..Counts::default()
    };
    app.job_event(id, report(local("/srv/left"), counts));
    let text = screen_of(&mut app, 16);
    assert!(
        text.contains(" Symlink ") && text.contains("Linking"),
        "{text}"
    );

    let (reply, mut answer) = oneshot::channel();
    let taken = TakenName {
        source: local("/srv/left"),
        target: local("/srv/right/left"),
        source_metadata: dir("left").metadata,
        target_metadata: file("left", 1).metadata,
        free: b"left_2".to_vec(),
        reply,
    };
    let at = Instant::now();
    let taken = Box::new(taken);
    app.job_event(id, JobEvent::Exists { at, taken });
    // Alt+t opens the list of the rest.
    app.handle(Resolved::Hotkey('t'));
    let text = screen_of(&mut app, 20);
    assert!(text.contains("Same as this one"), "{text}");
    assert!(!text.contains("Overwrite if older"), "{text}");
    app.handle(action(Action::Down));
    app.handle(action(Action::Confirm));
    app.handle(Resolved::Hotkey('o'));
    let overwrite = Conflict {
        this: Choice::Overwrite,
        rest: Rest::Same,
    };
    assert_eq!(answer.try_recv(), Ok(overwrite));
}

#[test]
fn a_link_on_another_machine_than_its_source_is_refused() {
    let (mut app, _) = on_a_host();
    app.handle(action(Action::HardLink));
    assert!(app.handle(action(Action::Confirm)).is_empty());
    let text = screen_of(&mut app, 16);
    let reason = "A link goes on the machine of what it leads to";
    assert!(
        shows_problem(&text, "Cannot make a hard link at", Some("/"), reason),
        "{text}"
    );
    assert!(
        text.contains("{ Change destination… } [ Cancel ]"),
        "{text}"
    );
}

#[test]
fn f_shift_s_changes_what_the_symlink_under_the_cursor_holds() {
    let mut app = with_link();
    app.handle(action(Action::EditSymlink));
    assert_eq!(app.context(), Context::PathInput);
    let text = screen(&mut app);
    assert!(text.contains("Edit symlink"), "{text}");
    assert!(text.contains("Symlink \"link\" points to:"), "{text}");
    assert_eq!(
        app.dialogs.front().map(|open| open.dialog.text()),
        Some("../data/target")
    );
    assert!(keys(&mut app, &["ctrl-u", "enter"]).is_empty());
    assert_eq!(app.context(), Context::PathInput);
    type_text(&mut app, " ");
    assert!(app.dialogs[0].dialog.button_enabled(Button::Ok));
    // Tab completes from the directory of the symlink, but no `~`, which it would hold as typed.
    retype(&mut app, "pl");
    let Effect::ListNames { dir, .. } = one(app.handle(action(Action::Complete))) else {
        panic!("expected the names to complete");
    };
    assert_eq!(dir, Some(local("/srv")));
    app.completion = None;
    retype(&mut app, "~/");
    assert!(app.handle(action(Action::Complete)).is_empty());
    retype(&mut app, "elsewhere");
    let Effect::Retarget {
        panel,
        link,
        text,
        host,
    } = one(app.handle(action(Action::Confirm)))
    else {
        panic!("expected a new target");
    };
    assert_eq!(
        (&link, text.as_slice(), host.is_none()),
        (&local("/srv/link"), &b"elsewhere"[..], true)
    );
    assert!(app.panel(Side::Left).wait().is_some(), "waits for it");

    // A failure says why, with Retry.
    let busy = Err(Reason::from("busy".to_owned()));
    assert!(app.retargeted(panel, &link, text.clone(), busy).is_empty());
    let text_shown = screen_of(&mut app, 16);
    assert!(
        shows_problem(
            &text_shown,
            "Cannot change the symlink",
            Some("/srv/link"),
            "busy"
        ),
        "{text_shown}"
    );
    let again = one(app.handle(action(Action::Confirm)));
    assert_matches!(again, Effect::Retarget { text: retyped, .. } if retyped == b"elsewhere");

    // Done, the panel reads its directory again, the cursor on the symlink.
    let effects = app.retargeted(panel, &link, text, Ok(()));
    assert_eq!(listings(&effects)[0], (Side::Left, local("/srv")));
}

#[test]
fn f_shift_s_and_g_s_want_a_symlink_and_g_s_goes_where_it_leads() {
    let mut app = with_link();
    app.handle(action(Action::Down));
    for command in [Action::EditSymlink, Action::FollowSymlink] {
        assert!(app.handle(action(command)).is_empty());
        let text = screen_of(&mut app, 16);
        assert!(text.contains("\"plain\" is not a symlink"), "{text}");
        app.handle(action(Action::Confirm));
    }

    app.handle(action(Action::Up));
    let Effect::Follow { panel, link, host } = one(app.handle(action(Action::FollowSymlink)))
    else {
        panic!("expected a look where it leads");
    };
    assert_eq!((&link, host.is_none()), (&local("/srv/link"), true));
    let missing = Err(Reason::from("No such file or directory".to_owned()));
    assert!(app.followed(panel, &link, missing).is_empty());
    let text = screen_of(&mut app, 16);
    assert!(
        shows_problem(
            &text,
            "Cannot follow the symlink",
            Some("/srv/link"),
            "No such"
        ),
        "{text}"
    );
    assert_matches!(
        one(app.handle(action(Action::Confirm))),
        Effect::Follow { .. },
        "Retry"
    );

    // To the directory of what it leads to, the cursor on it, and Ctrl+o comes back.
    let effects = app.followed(panel, &link, Ok(local("/data/target")));
    assert_eq!(listings(&effects), [(Side::Left, local("/data"))]);
    let listing = Listing::Dir(vec![file("other", 1), file("target", 1)]);
    answer(&mut app, effects, &listing);
    assert_eq!(cursor_name(&app, Side::Left), "target");
    let effects = app.handle(action(Action::JumpBack));
    assert_eq!(listings(&effects), [(Side::Left, local("/srv"))]);
    answer(&mut app, effects, &srv());

    // A panel that went elsewhere meanwhile stays there.
    app.handle(action(Action::Home));
    app.handle(action(Action::Down));
    let Effect::Follow { panel, link, .. } = one(app.handle(action(Action::FollowSymlink))) else {
        panic!("expected a look where it leads");
    };
    let effects = app.handle(action(Action::Parent));
    assert_eq!(listings(&effects), [(Side::Left, local("/"))]);
    assert!(
        app.followed(panel, &link, Ok(local("/data/target")))
            .is_empty()
    );
}
