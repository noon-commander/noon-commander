use std::assert_matches;
use std::num::NonZeroUsize;

use super::*;
use crate::tui::help::Files;

/// The files of the About page, with `log` for the file of the log.
pub(super) fn files(log: Result<PathBuf, String>) -> Files {
    Files {
        home: PathBuf::from("/home/me"),
        config: PathBuf::from("/home/me/.config/noc/config.toml"),
        hosts: PathBuf::from("/home/me/.config/noc/hosts.toml"),
        workspaces: PathBuf::from("/home/me/.local/share/noc/workspaces.toml"),
        history: PathBuf::from("/home/me/.local/state/noc/history.toml"),
        recent: PathBuf::from("/home/me/.local/state/noc/recent.toml"),
        log,
    }
}

const LOG: &str = "/home/me/.local/state/noc/logs/noc-20261105T120000Z-42.log";

#[test]
fn the_log_shows_from_its_end_in_front_of_what_is_open_which_comes_back() {
    let mut app = with_files(&["a1"]);
    app.about.files = Some(files(Ok(PathBuf::from(LOG))));
    app.handle(action(Action::Help));
    assert_eq!(app.context(), Context::Help);
    let help = screen_of(&mut app, 30);
    assert!(help.contains("Search and renaming"), "{help}");
    let Effect::Read(ReadRequest {
        id, location, host, ..
    }) = one(app.handle(action(Action::ViewLog)))
    else {
        panic!("expected a read");
    };
    assert_eq!((location, host.is_none()), (local(LOG), true));
    assert_eq!(app.context(), Context::Viewer);
    let text = (1..=40)
        .map(|n| format!("line {n}"))
        .collect::<Vec<_>>()
        .join("\n");
    app.read(id, Ok(whole(text)));
    let screen = screen_of(&mut app, 30);
    assert!(
        screen.contains("line 40") && !screen.contains("line 1 "),
        "{screen}"
    );
    let title = "~/.local/state/noc/logs/noc-20261105T120000Z-42.log";
    assert!(screen.contains(title), "the home directory as ~: {screen}");
    assert_eq!(app.viewing.as_ref().unwrap().name(), title);
    assert!(
        !screen.contains("Search and renaming"),
        "the help is behind it: {screen}"
    );
    // F1 would open the help under it.
    app.handle(action(Action::Help));
    assert_eq!(app.context(), Context::Viewer);
    app.handle(action(Action::Cancel));
    assert_eq!(app.context(), Context::Help);
}

#[test]
fn the_log_shows_in_front_of_the_viewer_and_a_text_field_in_insert_mode() {
    let mut app = with_files(&["a1"]);
    app.about.files = Some(files(Ok(PathBuf::from(LOG))));
    app.handle(action(Action::Command));
    assert_eq!(app.place().0, Mode::Insert);
    let Effect::Read(ReadRequest { location, .. }) = one(app.handle(action(Action::ViewLog)))
    else {
        panic!("expected a read");
    };
    assert_eq!(location, local(LOG));
    assert_eq!(app.place(), (Mode::Normal, Context::Viewer));
    app.handle(action(Action::Quit));
    assert_eq!(app.place().1, Context::CommandLine);
    assert!(!app.quits());
}

#[test]
fn the_log_shows_in_front_of_a_dialog_which_comes_back_as_it_was() {
    let mut app = with_files(&["a1"]);
    app.about.files = Some(files(Ok(PathBuf::from(LOG))));
    app.handle(action(Action::Mkdir));
    typed(&mut app, "new");
    assert_eq!(app.place(), (Mode::Insert, Context::PathInput));
    let Effect::Read(ReadRequest { id, .. }) = one(app.handle(action(Action::ViewLog))) else {
        panic!("expected a read");
    };
    assert_eq!(app.place(), (Mode::Normal, Context::Viewer));
    app.read(id, Ok(whole("the last line\n")));
    let screen = screen_of(&mut app, 30);
    assert!(screen.contains("the last line"), "{screen}");
    assert!(!screen.contains("Create a new directory"), "{screen}");
    // A dialog that comes after it stands in front of it.
    app.show_error_over("boom");
    assert_eq!(app.context(), Context::Dialog);
    assert!(screen_of(&mut app, 30).contains("boom"));
    app.handle(action(Action::Confirm));
    assert_eq!(app.place(), (Mode::Normal, Context::Viewer));
    app.handle(action(Action::Cancel));
    assert_eq!(app.place(), (Mode::Insert, Context::PathInput));
    let screen = screen_of(&mut app, 30);
    assert!(
        screen.contains("Create a new directory") && screen.contains("new"),
        "{screen}"
    );
}

#[test]
fn without_a_log_it_says_why() {
    let mut app = with_files(&["a1"]);
    app.about.files = Some(files(Err("Permission denied".to_owned())));
    assert!(app.handle(action(Action::ViewLog)).is_empty());
    assert_eq!(app.context(), Context::Panel);
    assert_eq!(
        app.message,
        Some(Message::Warning(
            "This run has no log: Permission denied".to_owned()
        ))
    );
}

#[test]
fn a_log_that_cannot_be_read_is_viewed_again_by_retry() {
    let mut app = with_files(&["a1"]);
    app.about.files = Some(files(Ok(PathBuf::from(LOG))));
    app.handle(action(Action::Mkdir));
    let Effect::Read(ReadRequest { id, .. }) = one(app.handle(action(Action::ViewLog))) else {
        panic!("expected a read");
    };
    app.read(id, Err("no such file".to_owned().into()));
    assert_eq!(app.context(), Context::Dialog);
    assert!(app.viewer_over());
    let Effect::Read(request) = one(app.handle(action(Action::Confirm))) else {
        panic!("expected a read");
    };
    assert_eq!(request.location, local(LOG));
    app.read(request.id, Ok(whole(forty_lines())));
    assert!(screen_of(&mut app, 12).contains("line 40"));
    keys(&mut app, &["esc"]);
    assert_eq!(app.context(), Context::PathInput);
}

#[test]
fn f3_views_files_and_opens_directories() {
    let (mut app, effects) = App::new(Path::new("/srv"), Path::new("/home/me"), &config());
    answer(
        &mut app,
        effects,
        &Listing::Dir(vec![dir("sub"), file("notes", 12)]),
    );
    app.handle(action(Action::End));
    let Effect::Read(ReadRequest {
        id,
        location,
        host,
        cancel,
        ..
    }) = one(app.handle(action(Action::View)))
    else {
        panic!("expected a read");
    };
    assert_eq!((location, host.is_none()), (local("/srv/notes"), true));
    assert_eq!(app.context(), Context::Viewer);
    // While it is read, the dots stand in place of its icon, and its window shows how far.
    let text = screen(&mut app);
    let rows: Vec<&str> = text.lines().map(|row| row.trim_matches('"')).collect();
    assert!(rows[0].starts_with(" … /srv/notes "), "{text}");
    assert!(text.contains("Reading") && !text.contains("---"), "{text}");
    app.read(id + 1, Ok(whole(*b"not this")));
    app.read(id, Ok(whole(*b"hello\nworld\n")));
    let text = screen(&mut app);
    assert!(text.starts_with("\"   /srv/notes "), "{text}");
    assert!(text.contains("hello") && !text.contains("---"), "{text}");
    assert!(
        text.contains("2Unwrap") && text.contains("10Quit"),
        "{text}"
    );
    // F2 says what it does now.
    keys(&mut app, &["f2"]);
    assert!(screen(&mut app).contains("2Wrap"), "cut, F2 wraps");
    keys(&mut app, &["f2"]);

    // F1 shows the help over it, and Esc goes back to it.
    app.handle(action(Action::Help));
    assert_eq!(app.context(), Context::Help);
    app.handle(action(Action::Cancel));
    assert_eq!(app.context(), Context::Viewer);
    app.handle(action(Action::Quit));
    assert_eq!(app.context(), Context::Panel);
    assert!(cancel.is_cancelled(), "a read in flight stops");
    assert!(!app.quits(), "Quit closes the viewer, not the app");

    // On a directory, F3 opens it.
    app.handle(action(Action::Home));
    app.handle(action(Action::Down));
    let Effect::List { request, .. } = one(app.handle(action(Action::View))) else {
        panic!("expected a listing");
    };
    assert_eq!(request.location, local("/srv/sub"));
}

#[test]
fn a_file_viewed_from_a_line_shows_it_at_the_top() {
    let mut app = with_files(&["a1"]);
    let effects = app.view_file(local("/srv/a1"), &local("/srv"), Some(3), Neighbours::Dir);
    let Some(Effect::Read(ReadRequest { id, .. })) = effects.first() else {
        panic!("expected a read, got {effects:?}");
    };
    let text = (1..=40)
        .map(|n| format!("line {n}"))
        .collect::<Vec<_>>()
        .join("\n");
    app.read(*id, Ok(whole(text)));
    let screen = screen_of(&mut app, 12);
    assert!(
        screen.contains("line 3") && !screen.contains("line 2 "),
        "{screen}"
    );
}

#[test]
fn a_file_that_cannot_be_read_is_an_error() {
    let (mut app, effects) = App::new(Path::new("/srv"), Path::new("/home/me"), &config());
    answer(&mut app, effects, &Listing::Dir(vec![file("secret", 1)]));
    app.handle(action(Action::Down));
    let Effect::Read(ReadRequest { id, .. }) = one(app.handle(action(Action::View))) else {
        panic!("expected a read");
    };
    app.read(id, Err("permission denied".to_owned().into()));
    assert_eq!(app.context(), Context::Dialog);
    assert!(app.viewing.is_some());
    let text = screen_of(&mut app, 12);
    assert!(
        shows_problem(
            &text,
            "Cannot view",
            Some("/srv/secret"),
            "permission denied"
        ),
        "{text}"
    );
    // Retry views it again.
    let Effect::Read(ReadRequest { location, .. }) = one(app.handle(action(Action::Confirm)))
    else {
        panic!("expected a read");
    };
    assert_eq!(location, local("/srv/secret"));
    assert_eq!(app.context(), Context::Viewer);
}

#[test]
fn retry_after_a_lost_connection_uses_the_new_session_and_cancel_leaves_no_viewer() {
    for reconnect in [true, false] {
        let (mut app, connection) = on_a_host();
        let Effect::Read(request) = one(keys(&mut app, &["f3"])) else {
            panic!("expected a read");
        };
        app.closed("web", connection, Some("connection lost"));
        app.handle(action(Action::Cancel));
        app.read(request.id, Err("closed".to_owned().into()));
        assert!(screen_of(&mut app, 16).contains("{ Connect and retry } [ Cancel ]"));
        let Effect::Connect { connection, .. } = one(app.handle(action(Action::Confirm))) else {
            panic!("expected Connect");
        };
        assert_eq!(app.context(), Context::Viewer);
        if reconnect {
            let (handle, _requests) = HostHandle::channel();
            let effects = app.connected("web", connection, handle);
            assert!(effects.iter().any(|effect| {
                matches!(effect, Effect::Read(read)
                    if read.host.is_some() && read.location == request.location)
            }));
        } else {
            app.closed("web", connection, Some("still down"));
            app.handle(action(Action::Cancel));
            assert_eq!(app.context(), Context::Panel);
        }
        assert!(app.pending.is_empty());
    }
}

#[test]
fn an_error_on_a_host_that_is_not_connected_offers_to_connect() {
    let (mut app, connection) = on_a_host();
    // If the connection drops during the F8 prompt, reconnecting resumes the confirmed delete.
    app.handle(action(Action::Down));
    app.handle(action(Action::Delete));
    app.closed("web", connection, Some("Broken pipe"));
    assert!(app.handle(action(Action::Confirm)).is_empty());
    app.handle(action(Action::Cancel));
    let text = screen_of(&mut app, 16);
    assert!(text.contains("Cannot delete"), "{text}");
    assert!(text.contains("The connection is closed"), "{text}");
    assert!(text.contains("{ Connect and delete } [ Cancel ]"), "{text}");
    let Effect::Connect { connection, .. } = one(app.handle(action(Action::Confirm))) else {
        panic!("expected a connection");
    };
    assert!(app.dialogs.is_empty(), "nothing more");
    // Once connected, it deletes.
    let (handle, _requests) = HostHandle::channel();
    let effects = app.connected("web", connection, handle);
    let deletes = effects
        .iter()
        .any(|effect| matches!(effect, Effect::Delete { .. }));
    assert!(deletes, "{effects:?}");
    assert!(app.pending.is_empty());

    // What waits for a host goes once the host does.
    app.pending.push(Again::Delete {
        dir: remote("web", "/home/deploy"),
        names: vec![b"notes".to_vec()],
    });
    app.disconnect("web");
    assert!(app.pending.is_empty());
}

#[test]
fn a_rename_changes_and_a_write_retries_and_cancel_does_nothing() {
    let (mut app, effects) = App::new(Path::new("/srv"), Path::new("/home/me"), &config());
    answer(&mut app, effects, &Listing::Dir(vec![file("a", 1)]));
    let panel = app.shown(Side::Left);
    let (from, to) = (local("/srv/a"), local("/srv/b"));
    let busy = || Err(Refused::Failed("Busy".to_owned().into()));
    // A rename that failed: Change name… opens its field again, with the name typed.
    app.entry_renamed(panel, &from, &to, busy());
    assert!(screen_of(&mut app, 16).contains("{ Change name… } [ Cancel ]"));
    assert!(app.handle(action(Action::Confirm)).is_empty());
    assert_eq!(app.context(), Context::Rename);
    let typed = app
        .panel_mut(Side::Left)
        .rename_field()
        .map(|field| field.text().to_owned());
    assert_eq!(typed.as_deref(), Some("b"));
    let again = one(app.handle(action(Action::Confirm)));
    assert_matches!(
        &again,
        Effect::Rename { from: f, to: t, replace: false, .. } if *f == from && *t == to,
    );
    app.entry_renamed(panel, &from, &to, busy());
    assert!(app.handle(action(Action::Cancel)).is_empty());
    assert!(app.dialogs.is_empty());

    // A save that failed writes the same bytes again.
    let location = local("/srv/SUMS");
    let write = one(app.write_file(location.clone(), b"x".to_vec(), false));
    assert_matches!(write, Effect::WriteFile { .. });
    app.written(&location, busy());
    let Effect::WriteFile {
        location: again,
        bytes,
        ..
    } = one(app.handle(action(Action::Confirm)))
    else {
        panic!("expected the file to be written again");
    };
    assert_eq!((again, bytes), (location, b"x".to_vec()));
}

/// The size of `/srv/big`: more than the viewer reads ahead of the screen.
const BIG: u64 = 100 << 20;

/// The viewer of `/srv/big` with the read it starts.
fn view_big() -> (App, Effect) {
    let (mut app, effects) = App::new(Path::new("/srv"), Path::new("/home/me"), &config());
    answer(&mut app, effects, &Listing::Dir(vec![file("big", BIG)]));
    app.handle(action(Action::Down));
    let read = one(app.handle(action(Action::View)));
    (app, read)
}

/// The part of `/srv/big` that `want` asks for, holding `bytes`.
fn part_of_big(want: Want, bytes: &[u8]) -> ViewerPart {
    let stamp = Stamp {
        size: Some(BIG),
        modified: None,
    };
    ViewerPart::new(want, bytes, (false, false), stamp)
}

#[test]
fn a_read_that_takes_long_shows_a_window_that_stops_it() {
    let (mut app, read) = view_big();
    let Effect::Read(ReadRequest {
        id,
        want,
        stop,
        cancel,
        ..
    }) = read
    else {
        panic!("expected a read");
    };
    assert_eq!(want.offset, 0);
    let text = screen_of(&mut app, 16);
    assert!(
        text.contains("Reading") && text.contains("{ Cancel }"),
        "{text}"
    );
    assert_eq!(app.context(), Context::Dialog);
    assert_eq!(app.place().0, Mode::Normal);
    app.read_progress(
        id,
        ReadProgress {
            read: 250,
            total: 1000,
            size: Some(1000),
        },
    );
    let text = screen_of(&mut app, 16);
    assert!(text.contains("25.0%"), "{text}");

    // Esc stops the read and keeps what it has read.
    app.handle(action(Action::Cancel));
    assert!(stop.is_cancelled() && !cancel.is_cancelled());
    assert_eq!(app.context(), Context::Viewer);
    let mut part = part_of_big(want, b"one\ntwo\n");
    part.stopped = true;
    assert!(
        app.read(id, Ok(part)).is_empty(),
        "a stopped read starts no other"
    );
    let text = screen_of(&mut app, 16);
    assert!(text.contains("two") && text.contains("(MORE)"), "{text}");
    assert!(!text.contains("Reading"), "{text}");
}

#[test]
fn the_window_of_a_read_ends_full_and_then_goes() {
    let (mut app, read) = view_big();
    let Effect::Read(ReadRequest { id, want, .. }) = read else {
        panic!("expected a read");
    };
    let start = Instant::now();
    let at = |ms| start + Duration::from_millis(ms);
    screen_at(&mut app, 16, at(0));
    let progress = ReadProgress {
        read: 980,
        total: 1000,
        size: Some(1000),
    };
    app.read_progress(id, progress);
    let text = screen_at(&mut app, 16, at(200));
    assert!(text.contains("98.0%"), "{text}");

    // The part comes before a report of its end: the window shows it full, over the text,
    // and leaves the keys to the viewer.
    app.read(id, Ok(part_of_big(want, b"one\ntwo\n")));
    let text = screen_at(&mut app, 16, at(300));
    assert!(text.contains("100.0%") && text.contains("two"), "{text}");
    assert_eq!(app.context(), Context::Viewer);
    let goes = app.spin_due(at(300)).unwrap();
    assert_eq!(goes, at(300) + spinner::DELAY);
    let text = screen_at(&mut app, 16, goes);
    assert!(!text.contains("Reading"), "{text}");
    assert_eq!(app.spin_due(goes), None);
}

#[test]
fn cancelling_before_the_first_byte_closes_the_viewer() {
    let (mut app, read) = view_big();
    let Effect::Read(ReadRequest {
        id, stop, cancel, ..
    }) = read
    else {
        panic!("expected a read");
    };
    screen_of(&mut app, 16);
    // Tab has no other stop to go to.
    app.handle(action(Action::NextField));
    app.handle(action(Action::Confirm));
    assert!(stop.is_cancelled() && !cancel.is_cancelled());
    assert!(app.read_stopped(id).is_empty());
    assert_eq!(app.context(), Context::Panel);
    assert!(cancel.is_cancelled());
}

#[test]
fn cancelling_a_later_part_keeps_the_text_and_ignores_a_late_error() {
    let (mut app, read) = view_big();
    let Effect::Read(first) = read else {
        panic!("expected a read");
    };
    app.read(first.id, Ok(part_of_big(first.want, b"one\ntwo\n")));
    let before = screen_of(&mut app, 16);
    let Effect::Read(next) = one(app.handle(action(Action::PageDown))) else {
        panic!("expected another part");
    };
    assert!(screen_of(&mut app, 16).contains("Reading"));
    keys(&mut app, &["esc"]);
    assert!(
        app.read(next.id, Err("too late".to_owned().into()))
            .is_empty()
    );
    assert_eq!(screen_of(&mut app, 16), before);
    assert_eq!(app.context(), Context::Viewer);
    keys(&mut app, &["esc"]);
    assert_eq!(app.context(), Context::Panel);
}

#[test]
fn the_viewer_reads_the_next_part_at_the_end_and_keeps_its_text_if_it_fails() {
    let (mut app, read) = view_big();
    let Effect::Read(ReadRequest { id, want, .. }) = read else {
        panic!("expected a read");
    };
    assert!(
        app.read(id, Ok(part_of_big(want, b"one\ntwo\n")))
            .is_empty()
    );
    screen_of(&mut app, 16);
    let Effect::Read(ReadRequest { id, want, .. }) = one(app.handle(action(Action::PageDown)))
    else {
        panic!("expected the next part");
    };
    assert_eq!((want.offset, want.new), (8, true));
    assert!(
        app.read(id, Err("broken pipe".to_owned().into()))
            .is_empty()
    );
    let text = screen_of(&mut app, 16);
    assert!(
        shows_problem(
            &text,
            "Cannot read more of",
            Some("/srv/big"),
            "broken pipe"
        ),
        "{text}"
    );
    // Retry reads the same part again.
    let Effect::Read(ReadRequest {
        id, want: again, ..
    }) = one(app.handle(action(Action::Confirm)))
    else {
        panic!("expected the part again");
    };
    assert_eq!(again, want);
    app.read(id, Err("broken pipe".to_owned().into()));
    app.handle(action(Action::Cancel));
    assert_eq!(app.context(), Context::Viewer);
    let text = screen_of(&mut app, 16);
    assert!(text.contains("two"), "{text}");
}

/// Show the end of `forty_lines` before taking the read, as the event loop does.
fn jump_after_more(app: &mut App, now: Instant) -> (String, ReadRequest) {
    let more = screen_at(app, 16, now);
    assert!(
        more.contains("line 40") && more.contains("(MORE)"),
        "{more}"
    );
    assert!(
        !more.contains("(EOF)") && !more.contains("Reading"),
        "{more}"
    );
    let Effect::Read(last) = one(app.read_after_draw(now)) else {
        panic!("expected the last part");
    };
    (more, last)
}

#[test]
fn g_in_a_large_file_reads_its_last_part_alone_and_says_where_it_is_in_bytes() {
    let (mut app, read) = view_big();
    let Effect::Read(ReadRequest { id, want, .. }) = read else {
        panic!("expected a read");
    };
    let stamp = Stamp {
        size: Some(1 << 30),
        modified: None,
    };
    let first = ViewerPart::new(want, forty_lines().as_bytes(), (false, false), stamp);
    assert!(app.read(id, Ok(first)).is_empty());
    let now = Instant::now();
    assert!(!screen_at(&mut app, 16, now).contains("(MORE)"));
    assert!(keys(&mut app, &["shift-g"]).is_empty());
    let (_, ReadRequest { id, want, .. }) = jump_after_more(&mut app, now);
    assert_eq!(
        (want.offset, want.length),
        ((1 << 30) - (1 << 20), 1 << 20),
        "not the parts on the way"
    );
    assert!(want.new && want.after_feed, "from the start of a line");
    let lines = format!("{}\nlast line", forty_lines());
    let last = ViewerPart::new(want, lines.as_bytes(), (true, false), stamp);
    assert!(app.read(id, Ok(last)).is_empty(), "it fills the screen");
    let text = screen_of(&mut app, 16);
    assert!(
        text.contains("last line") && text.contains("(EOF)"),
        "{text}"
    );
    assert!(text.contains("1023M/1.0G (END)"), "{text}");
    assert!(keys(&mut app, &["k", "end"]).is_empty());
    assert_eq!(screen_at(&mut app, 16, now), text);
    assert!(app.read_after_draw(now).is_empty());
}

#[test]
fn end_on_a_host_shows_more_before_the_read_and_keeps_it_on_cancel() {
    let (mut app, _) = on_a_host();
    let Effect::Read(first) = one(keys(&mut app, &["f3"])) else {
        panic!("expected a read");
    };
    let part = part_of_big(first.want, forty_lines().as_bytes());
    app.read(first.id, Ok(part));
    let now = Instant::now();
    screen_at(&mut app, 16, now);
    assert!(keys(&mut app, &["end"]).is_empty());
    let (more, last) = jump_after_more(&mut app, now);
    assert_eq!(last.want.offset, BIG - (256 << 10));
    let due = now + spinner::DELAY;
    assert_eq!(app.spin_due(now), Some(due));
    assert!(keys(&mut app, &["shift-g"]).is_empty());
    assert_eq!(screen_at(&mut app, 16, now), more);
    assert!(app.read_after_draw(now).is_empty());
    assert!(screen_at(&mut app, 16, due).contains("Reading"));
    keys(&mut app, &["esc"]);
    assert!(last.stop.is_cancelled());
    assert!(app.read_stopped(last.id).is_empty());
    assert_eq!(screen_at(&mut app, 16, due), more);
}

#[test]
fn g_before_the_first_part_waits_for_the_first_screen_of_text() {
    for covered in [false, true] {
        let (mut app, mut read) = view_big();
        let now = Instant::now();
        assert!(keys(&mut app, &["shift-g"]).is_empty());
        assert!(!screen_at(&mut app, 16, now).contains("(MORE)"));
        assert!(app.read_after_draw(now).is_empty());
        if covered {
            view_log_over(&mut app);
            read = one(keys(&mut app, &["q"]));
        }
        let Effect::Read(first) = read else {
            panic!("expected a read");
        };
        let part = part_of_big(first.want, forty_lines().as_bytes());
        assert!(app.read(first.id, Ok(part)).is_empty());
        let (_, last) = jump_after_more(&mut app, now);
        assert!(last.want.after_feed);
    }
}

#[test]
fn g_while_a_read_stops_requests_the_jump_again() {
    let (mut app, read) = view_big();
    let Effect::Read(first) = read else {
        panic!("expected a read");
    };
    let part = part_of_big(first.want, forty_lines().as_bytes());
    app.read(first.id, Ok(part));
    let now = Instant::now();
    screen_at(&mut app, 16, now);
    assert!(keys(&mut app, &["shift-g"]).is_empty());
    let (_, last) = jump_after_more(&mut app, now);
    let due = now + spinner::DELAY;
    assert!(screen_at(&mut app, 16, due).contains("Reading"));
    assert!(keys(&mut app, &["esc", "shift-g"]).is_empty());
    assert!(screen_at(&mut app, 16, due).contains("(MORE)"));
    assert!(app.read_after_draw(due).is_empty());
    assert!(app.read_stopped(last.id).is_empty());
    let (_, next) = jump_after_more(&mut app, due);
    assert_eq!(next.want, last.want);
}

#[test]
fn a_small_file_is_read_on_behind_the_screen_without_a_window() {
    let (mut app, read) = view_big();
    let Effect::Read(ReadRequest { id, want, .. }) = read else {
        panic!("expected a read");
    };
    let stamp = Stamp {
        size: Some(1 << 20),
        modified: None,
    };
    let first = ViewerPart::new(want, b"one\ntwo\n", (false, false), stamp);
    let Effect::Read(ReadRequest { id, want, .. }) = one(app.read(id, Ok(first))) else {
        panic!("expected the next part");
    };
    assert!(want.ahead && want.offset == 8, "{want:?}");
    let text = screen_of(&mut app, 16);
    assert!(text.contains("two") && !text.contains("Reading"), "{text}");
    assert_eq!(app.context(), Context::Viewer, "the keys are the viewer's");
    let rest = ViewerPart::new(want, b"three\n", (true, false), stamp);
    assert!(app.read(id, Ok(rest)).is_empty());
    let text = screen_of(&mut app, 16);
    assert!(
        text.contains("1/3 (END)") && text.contains("three"),
        "{text}"
    );
}

#[test]
fn a_file_on_a_host_is_read_only_as_far_as_the_screen_needs() {
    let (mut app, _connection) = on_a_host();
    app.handle(action(Action::Down));
    let Effect::Read(ReadRequest {
        id, want, location, ..
    }) = one(app.handle(action(Action::View)))
    else {
        panic!("expected a read");
    };
    assert_eq!(location, remote("web", "/home/deploy/notes"));
    let stamp = Stamp {
        size: Some(1 << 20),
        modified: None,
    };
    let first = ViewerPart::new(want, b"one\ntwo\n", (false, false), stamp);
    assert!(app.read(id, Ok(first)).is_empty(), "nothing ahead of it");
}

#[test]
fn a_part_of_a_file_on_a_host_has_a_size_of_its_own() {
    let first = |read: Effect| {
        let Effect::Read(ReadRequest { want, .. }) = read else {
            panic!("expected a read");
        };
        (want.offset, want.length)
    };
    let (mut app, _connection) = on_a_host();
    app.handle(action(Action::Down));
    let read = one(app.handle(action(Action::View)));
    assert_eq!(first(read), (0, 256 << 10));
    // The setting takes effect at the next F3.
    app.handle(action(Action::Cancel));
    app.config.viewer.host_part_kib = NonZeroUsize::new(64).unwrap();
    let read = one(app.handle(action(Action::View)));
    assert_eq!(first(read), (0, 64 << 10));

    let (_app, read) = view_big();
    assert_eq!(first(read), (0, 1 << 20), "a local file's");
}

/// Forty lines, `line 1` to `line 40`.
fn forty_lines() -> String {
    (1..=40)
        .map(|n| format!("line {n}"))
        .collect::<Vec<_>>()
        .join("\n")
}

/// An app on `/srv`, which holds the files `names`, viewing the first of them, whose text is
/// `text`.
fn viewing(names: &[&str], text: impl Into<Vec<u8>>) -> App {
    let mut app = with_files(names);
    app.handle(action(Action::Down));
    let Effect::Read(ReadRequest { id, .. }) = one(app.handle(action(Action::View))) else {
        panic!("expected a read");
    };
    app.read(id, Ok(whole(text)));
    screen_of(&mut app, 12);
    app
}

#[test]
fn space_pages_like_ctrl_f_and_neither_b_nor_f_j_scrolls_a_file() {
    let mut app = viewing(&["notes"], forty_lines());
    let first = screen_of(&mut app, 12);
    keys(&mut app, &["space"]);
    let next = screen_of(&mut app, 12);
    assert_ne!(next, first);
    keys(&mut app, &["b", "f", "j"]);
    assert_eq!(screen_of(&mut app, 12), next);
    keys(&mut app, &["ctrl-b"]);
    assert_eq!(screen_of(&mut app, 12), first);
    keys(&mut app, &["ctrl-f"]);
    assert_eq!(screen_of(&mut app, 12), next);
}

#[test]
fn f_j_uses_the_job_attached_to_the_viewer_regardless_of_its_source() {
    let mut app = viewing(&["notes"], forty_lines());
    // Stand in for a source with a job whose dialog also offers Pause.
    let (id, ..) = delete_job(app.start_delete(local("/srv"), &[b"old".to_vec()]));
    app.viewing.as_mut().unwrap().job = Some(id);
    keys(&mut app, &["right", "alt-b"]);
    assert_eq!(app.context(), Context::Viewer);
    keys(&mut app, &["f", "j"]);
    assert_eq!(app.in_front().unwrap().id, id);
    keys(&mut app, &["enter"]);
    assert_eq!(app.context(), Context::Viewer);
    app.job_event(id, JobEvent::Finished { complete: true });
    assert_eq!(app.viewing.as_ref().unwrap().job, None);
}

#[test]
fn a_loaded_viewer_spins_only_for_its_own_job() {
    let mut app = viewing(&["notes"], forty_lines());
    app.config.animations.spinners = true;
    let (id, ..) = delete_job(app.start_delete(local("/srv"), &[b"old".to_vec()]));
    keys(&mut app, &["enter"]);
    let start = Instant::now();
    let idle = screen_at(&mut app, 12, start);
    assert_eq!(app.spin_due(start), None);

    app.viewing.as_mut().unwrap().job = Some(id);
    let shown = start + spinner::DELAY;
    assert_eq!(screen_at(&mut app, 12, start), idle);
    assert_eq!(app.spin_due(start), Some(shown));
    let text = screen_at(&mut app, 12, shown);
    assert!(text.contains(" | /srv/notes"), "{text}");
    assert_eq!(app.spin_due(shown), Some(shown + spinner::DOTS_FRAME));

    app.job_event(id, JobEvent::Finished { complete: true });
    assert_eq!(screen_at(&mut app, 12, shown), idle);
    assert_eq!(app.spin_due(shown), None);
}

#[test]
fn abort_and_closing_the_viewer_stop_only_its_own_job() {
    for confirm in [false, true] {
        let mut app = viewing(&["notes"], forty_lines());
        let (other, _, _, unrelated) =
            delete_job(app.start_delete(local("/srv"), &[b"a".to_vec()]));
        keys(&mut app, &["enter"]);
        let (id, _, _, cancel) = delete_job(app.start_delete(local("/srv"), &[b"b".to_vec()]));
        app.viewing.as_mut().unwrap().job = Some(id);
        keys(&mut app, &["enter"]);
        if confirm {
            keys(&mut app, &["f", "j", "esc"]);
            let question = screen_of(&mut app, 16);
            assert!(question.contains("Abort the job?") && question.contains("{ No }"));
            keys(&mut app, &["enter"]);
            assert!(!cancel.is_cancelled());
            assert_eq!(app.in_front().unwrap().id, id);
            keys(&mut app, &["esc", "left", "enter"]);
        } else {
            keys(&mut app, &["esc"]);
        }
        assert!(cancel.is_cancelled() && !unrelated.is_cancelled());
        if confirm {
            assert_eq!(app.context(), Context::Viewer);
            assert!(screen_of(&mut app, 12).contains("line 1"));
            assert_eq!(app.viewing.as_ref().unwrap().job, None);
        } else {
            assert_eq!(app.context(), Context::Panel);
        }
        assert_matches!(&app.jobs[..], [job] if job.id == other);
    }
}

#[test]
fn cancelling_and_running_a_command_keep_the_file_and_its_position() {
    let mut app = viewing(&["notes"], forty_lines());
    keys(&mut app, &["j", "j", "f2"]);
    let before = screen_of(&mut app, 12);
    keys(&mut app, &[":", "q"]);
    assert_eq!(app.place(), (Mode::Insert, Context::CommandLine));
    assert_eq!(mode_line(&mut app, 160), ":q");
    keys(&mut app, &["esc"]);
    assert!(app.take_run().is_none());
    assert_eq!(screen_of(&mut app, 12), before);

    keys(&mut app, &["!", "p", "w", "d"]);
    assert_eq!(mode_line(&mut app, 160), "/srv $ pwd");
    keys(&mut app, &["enter"]);
    assert_matches!(
        app.take_run(),
        Some(Run { place: Place::Local(dir), command, .. })
            if dir == Path::new("/srv") && command == "pwd"
    );
    app.ran(Ok(()));
    assert_eq!(app.place(), (Mode::Normal, Context::Viewer));
    assert_eq!(screen_of(&mut app, 12), before);
}

#[test]
fn a_second_command_row_covers_the_longest_line_without_losing_the_column() {
    let text = format!(
        "{}{}right edge\nmore\n",
        "short\n".repeat(8),
        "x".repeat(200)
    );
    let mut app = viewing(&["notes"], text);
    keys(&mut app, &["f2", "z", "e"]);
    let before = screen_of(&mut app, 12);
    assert!(before.contains("right edge"), "{before}");
    keys(&mut app, &["!", "l", "s", "ctrl-j"]);
    let typing = screen_of(&mut app, 12);
    assert!(
        typing.contains("/srv $ ls") && !typing.contains("right edge"),
        "{typing}"
    );
    let mut state = KeyState::default();
    key_hints::keys_with_hints(&mut app, &mut state, &["ctrl-/"]);
    let pending = screen_of(&mut app, 12);
    assert!(pending.contains(" Alt"));
    assert_eq!(pending.replace(" Alt", "    "), typing);
    key_hints::keys_with_hints(&mut app, &mut state, &["esc", "esc"]);
    assert_eq!(screen_of(&mut app, 12), before);
}

#[test]
fn colon_bang_in_the_local_log_uses_the_active_panels_host_and_history() {
    let (mut app, _) = on_a_host();
    view_log_over(&mut app);
    keys(&mut app, &[":", "!", "p", "w", "d", "enter"]);
    assert_matches!(
        app.take_run(),
        Some(Run { place: Place::Remote { dir, .. }, command, prompt, .. })
            if dir.as_bytes() == b"/home/deploy" && command == "pwd"
                && prompt == "web:/home/deploy $ "
    );
    app.ran(Ok(()));
    keys(&mut app, &["!", "ctrl-f", "q", ":"]);
    assert_eq!(app.context(), Context::CommandHistory);
    let text = screen_of(&mut app, 20);
    assert!(
        text.contains("Command history") && text.contains("pwd"),
        "{text}"
    );
    keys(&mut app, &["enter"]);
    assert_eq!(mode_line(&mut app, 160), "web:/home/deploy $ pwd");
    assert!(app.take_run().is_none());
    keys(&mut app, &["ctrl-c"]);
    assert!(screen_of(&mut app, 12).contains("the last line"));
}

#[test]
fn a_command_in_the_log_leaves_the_viewers_draft_and_completions_alone() {
    let mut app = viewing(&["notes"], forty_lines());
    keys(&mut app, &["!"]);
    app.paste("cat ");
    let (generation, dir, ..) = names_request(&keys(&mut app, &["tab"]));
    assert_eq!(dir, local("/srv"));
    let entries = names_of(&[("alpha", false), ("beta", false)]);
    app.names(generation, Ok(entries), &[]);
    let (x, y) = find(&mut app, "beta");
    press(&mut app, Press::Click, x, y);
    assert_eq!(mode_line(&mut app, 160), "/srv $ cat beta");

    view_log_over(&mut app);
    keys(&mut app, &[":", "!", "l", "s"]);
    assert_eq!(mode_line(&mut app, 160), ":!ls");
    keys(&mut app, &["esc", "q"]);
    assert_eq!(app.context(), Context::CommandCompletion);
    assert_eq!(mode_line(&mut app, 160), "/srv $ cat beta");
    keys(&mut app, &["esc"]);
    assert_eq!(mode_line(&mut app, 160), "/srv $ cat");
    keys(&mut app, &["esc"]);
    assert_eq!(app.context(), Context::Viewer);
}

#[test]
fn the_log_returns_to_a_completion_even_if_its_reply_came_while_covered() {
    let mut app = viewing(&["notes"], forty_lines());
    let (first, ..) = names_request(&keys(&mut app, &["!", "c", "a", "t", "space", "tab"]));
    view_log_over(&mut app);
    app.names(first, Ok(names_of(&[("old", false)])), &[]);
    let (next, ..) = names_request(&keys(&mut app, &["q"]));
    app.names(next, Ok(names_of(&[("notes", false)])), &[]);
    assert_eq!(mode_line(&mut app, 160), "/srv $ cat notes");
}

#[test]
fn errors_of_commands_in_the_log_show_above_the_dialog_it_covers() {
    let (mut app, connection) = on_a_host();
    keys(&mut app, &["f7", "n"]);
    view_log_over(&mut app);
    keys(&mut app, &[":", "q", "enter"]);
    assert!(screen_of(&mut app, 16).contains("Unknown command: q"));
    keys(&mut app, &["enter"]);
    assert_eq!(mode_line(&mut app, 160), ":q");
    keys(&mut app, &["esc"]);

    app.closed("web", connection, None);
    keys(&mut app, &["!"]);
    assert!(screen_of(&mut app, 16).contains("Not connected to web"));
    keys(&mut app, &["esc", "q"]);
    assert_eq!(app.place(), (Mode::Insert, Context::PathInput));
    assert_eq!(field(&app), "n|");
    assert!(app.take_run().is_none());
}

#[test]
fn connecting_from_the_log_shows_ssh_prompts_in_order_above_a_covered_question() {
    let (mut app, _) = on_a_host();
    app.disconnect("web");
    keys(&mut app, &["!"]);
    assert!(screen_of(&mut app, 16).contains("Not connected to web"));
    view_log_over(&mut app);
    let effects = keys(&mut app, &["!", "enter"]);
    assert_matches!(one(effects), Effect::Connect { host, .. } if host == "web");

    let (prompt, answer) = ask(1, PromptKind::Secret, "Password: ");
    app.ask(prompt);
    app.notice(2, "web", "Touch your key");
    assert!(screen_of(&mut app, 16).contains("Password:"));
    keys(&mut app, &["enter"]);
    assert_eq!(answer.try_recv(), Ok(Some(String::new())));
    assert!(screen_of(&mut app, 16).contains("Touch your key"));
    app.prompt_closed(2);
    assert_eq!(app.context(), Context::Viewer);
    keys(&mut app, &["q"]);
    assert!(screen_of(&mut app, 16).contains("Not connected to web"));
}

/// The file the only effect of `effects` reads for the viewer, and from where.
fn read_of(effects: Vec<Effect>) -> (Location, u64) {
    let Effect::Read(ReadRequest { location, want, .. }) = one(effects) else {
        panic!("expected a read");
    };
    (location, want.offset)
}

#[test]
fn e_and_f4_in_the_viewer_edit_its_file_at_the_line_on_top_which_it_reads_again() {
    let mut app = with_files(&["a1"]);
    app.handle(action(Action::Down));
    let Effect::Read(ReadRequest { id, .. }) = one(app.handle(action(Action::View))) else {
        panic!("expected a read");
    };
    // Not before its start is read.
    assert!(!app.supports(Action::Edit));
    assert!(keys(&mut app, &["e"]).is_empty());
    assert_eq!(app.take_edit(), None);
    app.read(id, Ok(whole(forty_lines())));
    assert!(
        screen_of(&mut app, 12).contains("4Edit"),
        "on the F-key bar"
    );
    keys(&mut app, &["j", "j"]);
    assert!(keys(&mut app, &["e"]).is_empty(), "text, and small");
    assert_matches!(
        app.take_handover(),
        Some(Handover::Edit { file, line: Some(3), .. }) if file == Path::new("/srv/a1"),
    );
    assert_eq!(app.context(), Context::Viewer, "it stays");
    // A file the editor changed is read again, from its start up to the line on top.
    let effects = app.edited(Ok(Some(before_edit())));
    let reads: Vec<u64> = effects
        .iter()
        .filter_map(|effect| match effect {
            Effect::Read(ReadRequest { location, want, .. }) if *location == local("/srv/a1") => {
                Some(want.offset)
            }
            _ => None,
        })
        .collect();
    assert_eq!(reads, [0], "{effects:?}");
    let waiting = screen_at(&mut app, 12, Instant::now());
    assert!(
        waiting.lines().nth(1).unwrap().contains("line 3 "),
        "{waiting}"
    );
    let text: String = forty_lines().replace("line", "row");
    let id = app.viewing.as_ref().unwrap().id;
    app.read(id, Ok(whole(text)));
    let screen = screen_of(&mut app, 12);
    assert!(
        screen.contains("row 3") && !screen.contains("row 2 "),
        "{screen}"
    );
    // One it did not change is not.
    keys(&mut app, &["f4"]);
    assert!(app.take_edit().is_some());
    let effects = app.edited(Ok(None));
    assert!(
        !effects
            .iter()
            .any(|effect| matches!(effect, Effect::Read(_))),
        "{effects:?}"
    );
}

#[test]
fn returning_from_the_editor_at_eof_keeps_the_line_being_edited() {
    let mut app = viewing(&["notes"], forty_lines());
    keys(&mut app, &["shift-g"]);
    let now = Instant::now();
    let before = screen_at(&mut app, 12, now);
    assert!(before.contains("(EOF)"));
    assert!(app.read_after_draw(now).is_empty());
    keys(&mut app, &["f4"]);
    assert!(app.take_edit().is_some());
    app.edited(Ok(Some(before_edit())));
    let id = app.viewing.as_ref().unwrap().id;
    let added = forty_lines().replace("line", "added");
    let grown = format!("{}\n{added}", forty_lines());
    app.read(id, Ok(whole(grown)));
    let after = screen_of(&mut app, 12);
    assert_eq!(after.lines().nth(1), before.lines().nth(1));
    assert!(!after.contains("(EOF)"), "{after}");
}

#[test]
fn a_file_that_looks_binary_or_is_large_is_edited_after_a_question() {
    let mut app = viewing(&["a1"], *b"\x7fELF\x02\x01\x01\0\0\0");
    assert!(keys(&mut app, &["e"]).is_empty());
    let text = screen_of(&mut app, 14);
    assert!(text.contains("looks like a binary file"), "{text}");
    assert!(
        text.contains("[ Edit ] { Cancel }"),
        "Cancel the default: {text}"
    );
    assert!(app.handle(action(Action::Confirm)).is_empty());
    assert_eq!(app.take_edit(), None);
    assert_eq!(app.context(), Context::Viewer);
    keys(&mut app, &["e"]);
    app.handle(action(Action::Left));
    app.handle(action(Action::Confirm));
    assert_eq!(app.take_edit(), Some(PathBuf::from("/srv/a1")));

    // F4 in the panel asks for a file larger than edit.large_mib, as for a binary one.
    let mut app = with_files(&["big"]);
    app.handle(action(Action::Down));
    let large = Sniffed {
        binary: false,
        size: Some(100 << 20),
        real: None,
    };
    let effects = app.handle(action(Action::Edit));
    assert!(answer_sniff(&mut app, effects, large.clone()).is_empty());
    let text = screen_of(&mut app, 14);
    assert!(text.contains("\"big\" is 100M"), "{text}");
    app.handle(action(Action::Cancel));
    assert_eq!(app.take_edit(), None);
    let both = Sniffed {
        binary: true,
        ..large.clone()
    };
    let effects = app.handle(action(Action::Edit));
    answer_sniff(&mut app, effects, both.clone());
    let text = screen_of(&mut app, 14);
    assert!(text.contains("binary file, and is 100M"), "{text}");
    app.handle(action(Action::Cancel));
    // 0 asks for no size.
    app.config.edit.large_mib = 0;
    let effects = app.handle(action(Action::Edit));
    answer_sniff(&mut app, effects, large);
    assert_eq!(app.take_edit(), Some(PathBuf::from("/srv/big")));
    app.edited(Ok(None));
    // A file it cannot look at goes to the editor all the same, which says why.
    let Effect::Sniff { id, .. } = one(app.handle(action(Action::Edit))) else {
        panic!("expected a look at the file");
    };
    app.sniffed(id, Err("permission denied".to_owned().into()));
    assert_eq!(app.take_edit(), Some(PathBuf::from("/srv/big")));

    // On a host, the file is looked at there, before it is copied, which the question says.
    let (mut app, _) = on_a_host();
    let Effect::Sniff { location, host, .. } = one(app.handle(action(Action::Edit))) else {
        panic!("expected a look at the file");
    };
    assert_eq!(
        (location, host.is_some()),
        (remote("web", "/home/deploy/notes"), true)
    );
    let effects = app.handle(action(Action::Edit));
    answer_sniff(&mut app, effects, both);
    let text = screen_of(&mut app, 14);
    assert!(text.contains("It is copied from web first."), "{text}");
    app.handle(action(Action::Left));
    let (_, source, ..) = selected_copy(app.handle(action(Action::Confirm)));
    assert_eq!(source, remote("web", "/home/deploy/notes"));
}

#[test]
fn a_remote_file_edited_from_the_viewer_is_read_again_once_it_went_back() {
    let (mut app, _) = on_a_host();
    let Effect::Read(ReadRequest { id, .. }) = one(app.handle(action(Action::View))) else {
        panic!("expected a read");
    };
    app.read(id, Ok(whole(forty_lines())));
    screen_of(&mut app, 12);
    let effects = keys(&mut app, &["e"]);
    let (id, ..) = selected_copy(answer_sniff(&mut app, effects, TEXT));
    app.job_event(id, JobEvent::Finished { complete: true });
    app.take_edit().unwrap();
    let (id, ..) = sent_copy(app.edited(Ok(Some(before_edit()))));
    let effects = app.job_event(id, JobEvent::Finished { complete: true });
    let read = effects.iter().any(|effect| {
        matches!(effect, Effect::Read(ReadRequest { location, want, .. })
            if *location == remote("web", "/home/deploy/notes") && want.offset == 0)
    });
    assert!(read, "{effects:?}");
}

#[test]
fn a_symlink_on_a_host_edited_from_the_viewer_is_read_again_once_its_file_went_back() {
    let (mut app, _) = on_a_host();
    let Effect::Read(ReadRequest { id, .. }) = one(app.handle(action(Action::View))) else {
        panic!("expected a read");
    };
    app.read(id, Ok(whole(forty_lines())));
    let effects = keys(&mut app, &["e"]);
    let real = remote("web", "/srv/dotfiles/notes.txt");
    let sniffed = Sniffed {
        real: Some(real.clone()),
        ..TEXT
    };
    let (id, source, ..) = selected_copy(answer_sniff(&mut app, effects, sniffed));
    assert_eq!(source, real);
    app.job_event(id, JobEvent::Finished { complete: true });
    app.take_edit().unwrap();
    let (id, ..) = sent_copy(app.edited(Ok(Some(before_edit()))));
    let effects = app.job_event(id, JobEvent::Finished { complete: true });
    let again = effects.iter().any(|effect| {
        matches!(effect, Effect::Read(ReadRequest { location, want, .. })
            if *location == remote("web", "/home/deploy/notes") && want.offset == 0)
    });
    assert!(again, "the viewer on the symlink: {effects:?}");
}

#[test]
fn a_late_upload_confirmation_refreshes_the_symlink_viewer_after_reconnect() {
    let (mut app, connection) = on_a_host();
    let Effect::Read(read) = one(app.handle(action(Action::View))) else {
        panic!("expected a read");
    };
    app.read(read.id, Ok(whole("old")));
    let effects = keys(&mut app, &["e"]);
    let sniffed = Sniffed {
        real: Some(remote("web", "/srv/dotfiles/notes.txt")),
        ..TEXT
    };
    let (id, ..) = selected_copy(answer_sniff(&mut app, effects, sniffed));
    app.job_event(id, JobEvent::Finished { complete: true });
    let copy = app.take_edit().unwrap();
    let (id, ..) = sent_copy(app.edited(Ok(Some(before_edit()))));
    app.closed("web", connection, Some("Broken pipe"));
    let effects = app.job_event(id, JobEvent::Finished { complete: true });
    assert_matches!(one(effects), Effect::Discard(path) if path == copy);
    let Effect::Connect { connection, .. } = one(keys(&mut app, &["enter"])) else {
        panic!("expected Retry");
    };
    let (handle, _requests) = HostHandle::channel();
    let effects = app.connected("web", connection, handle);
    assert_matches!(&effects[..], [Effect::List { .. }, Effect::Read(again)]
        if again.location == read.location && again.host.is_some());
}

#[test]
fn a_remote_file_kept_by_cancel_is_read_again_as_the_host_has_it() {
    let (mut app, _) = on_a_host();
    let Effect::Read(ReadRequest { id, .. }) = one(app.handle(action(Action::View))) else {
        panic!("expected a read");
    };
    app.read(id, Ok(whole(forty_lines())));
    let effects = keys(&mut app, &["e"]);
    let (id, ..) = selected_copy(answer_sniff(&mut app, effects, TEXT));
    app.job_event(id, JobEvent::Finished { complete: true });
    let copy = app.take_edit().unwrap();
    let (id, ..) = sent_copy(app.edited(Ok(Some(before_edit()))));
    let _answer = back_over(&mut app, id, &copy, file("notes", 40).metadata);
    let effects = app.handle(action(Action::Confirm));
    let read = effects.iter().any(|effect| {
        matches!(effect, Effect::Read(ReadRequest { location, want, .. })
            if *location == remote("web", "/home/deploy/notes") && want.offset == 0)
    });
    assert!(read, "{effects:?}");
    assert_eq!(
        app.context(),
        Context::Dialog,
        "the job's window, until it ends"
    );
    app.job_event(id, JobEvent::Finished { complete: false });
    assert_eq!(app.context(), Context::Viewer);
}

#[test]
fn g_x_in_the_viewer_opens_its_file_externally_and_r_reads_it_again() {
    let mut app = viewing(&["a1"], forty_lines());
    let effects = keys(&mut app, &["g", "x"]);
    assert_matches!(
        &effects[..],
        [Effect::Open(paths)] if paths == &[PathBuf::from("/srv/a1")],
        "{effects:?}",
    );
    keys(&mut app, &["j", "j"]);
    assert_eq!(read_of(keys(&mut app, &["shift-r"])), (local("/srv/a1"), 0));
    assert_eq!(app.context(), Context::Viewer);

    // On a host, the line of the mode says that only local files open so.
    let (mut app, _) = on_a_host();
    let Effect::Read(ReadRequest { id, .. }) = one(app.handle(action(Action::View))) else {
        panic!("expected a read");
    };
    app.read(id, Ok(whole("text")));
    assert!(keys(&mut app, &["g", "x"]).is_empty());
    assert!(screen(&mut app).contains("Only local files open externally"));
}

#[test]
fn r_ignores_a_viewer_with_a_running_job_even_when_it_already_shows_text() {
    let mut app = viewing(&["notes"], forty_lines());
    let (id, _, _, cancel) = delete_job(app.start_delete(local("/srv"), &[b"old".to_vec()]));
    app.viewing.as_mut().unwrap().job = Some(id);
    keys(&mut app, &["enter"]);
    assert!(keys(&mut app, &["shift-r"]).is_empty());
    assert!(!cancel.is_cancelled());
    app.job_event(id, JobEvent::Finished { complete: true });
    assert_eq!(
        read_of(keys(&mut app, &["shift-r"])),
        (local("/srv/notes"), 0)
    );
}

#[test]
fn cancelling_a_failed_reload_or_step_keeps_the_file_position_wrap_and_panel_cursor() {
    let mut app = viewing(&["a1", "b2", "c3"], forty_lines());
    screen_of(&mut app, 12);
    keys(&mut app, &["f2", "j", "j"]);
    for command in [&["shift-r"][..], &["]", "f"], &["]", "f", "]", "f"]] {
        let effects = keys(&mut app, command);
        let Some(Effect::Read(request)) = effects.last() else {
            panic!("expected a read, got {effects:?}");
        };
        let waiting = screen_at(&mut app, 12, Instant::now());
        assert!(
            waiting.lines().next().unwrap().contains("/srv/a1"),
            "{waiting}"
        );
        assert!(
            waiting.lines().nth(1).unwrap().contains("line 3 "),
            "{waiting}"
        );
        assert!(!app.supports(Action::Edit));
        app.read(request.id, Err("gone".to_owned().into()));
        assert_eq!(app.context(), Context::Dialog);
        assert!(app.viewing.is_some());
        keys(&mut app, &["esc"]);
        assert_eq!(app.context(), Context::Viewer);
        let viewed = app.viewing.as_ref().unwrap();
        assert_eq!(viewed.name(), "/srv/a1");
        assert_eq!(viewed.viewer.line(), Some(2));
        assert!(!viewed.viewer.wraps());
        assert_eq!(cursor_name(&app, Side::Left), "a1");
    }
}

#[test]
fn stopping_a_reload_or_step_before_the_first_byte_restores_the_file_and_cursor() {
    let mut app = viewing(&["a1", "b2"], forty_lines());
    keys(&mut app, &["f2", "j", "j"]);
    let before = screen_of(&mut app, 12);
    for command in [&["shift-r"][..], &["]", "f"]] {
        let Effect::Read(request) = one(keys(&mut app, command)) else {
            panic!("expected a read");
        };
        assert!(screen_of(&mut app, 12).contains("Reading"));
        keys(&mut app, &["esc"]);
        assert!(request.stop.is_cancelled());
        assert!(app.read_stopped(request.id).is_empty());
        app.read(request.id, Ok(whole("too late")));
        assert_eq!(screen_of(&mut app, 12), before);
        assert_eq!(cursor_name(&app, Side::Left), "a1");
    }
}

#[test]
fn a_step_replaces_the_title_and_the_text_together_only_for_the_last_answer() {
    let mut app = viewing(&["a1", "b2", "c3"], "first file");
    let Effect::Read(second) = one(keys(&mut app, &["]", "f"])) else {
        panic!("expected the second file");
    };
    let Effect::Read(third) = one(keys(&mut app, &["]", "f"])) else {
        panic!("expected the third file");
    };
    assert!(second.cancel.is_cancelled());
    app.read(second.id, Ok(whole("second file")));
    let waiting = screen_at(&mut app, 12, Instant::now());
    assert!(
        waiting.contains("/srv/a1") && waiting.contains("first file"),
        "{waiting}"
    );
    assert!(keys(&mut app, &["g", "x"]).is_empty());
    app.read(third.id, Ok(whole("third file")));
    let after = screen_of(&mut app, 12);
    assert!(
        after.contains("/srv/c3") && after.contains("third file"),
        "{after}"
    );
    assert!(!after.contains("first file"));
}

#[test]
fn r_at_eof_shows_the_new_end_once_without_following() {
    let mut app = viewing(&["notes"], forty_lines());
    assert!(keys(&mut app, &["shift-g"]).is_empty());
    let now = Instant::now();
    assert!(screen_at(&mut app, 12, now).contains("(EOF)"));
    assert!(app.read_after_draw(now).is_empty());
    let Effect::Read(reload) = one(keys(&mut app, &["shift-r"])) else {
        panic!("expected a reload");
    };
    let grown = format!("{}\nline 41", forty_lines());
    assert!(app.read(reload.id, Ok(whole(grown))).is_empty());
    let end = screen_of(&mut app, 12);
    assert!(end.contains("line 41") && end.contains("(EOF)"), "{end}");
    assert!(!app.switched_on(Action::Follow));
}

#[test]
fn a_reload_keeps_its_text_past_the_first_part_on_the_way_to_the_top_line() {
    let mut app = viewing(&["a1"], forty_lines());
    keys(&mut app, &["j"; 20]);
    let before = screen_of(&mut app, 12);
    let Effect::Read(first) = one(keys(&mut app, &["shift-r"])) else {
        panic!("expected a reload");
    };
    let Effect::Read(next) = one(app.read(first.id, Ok(part_of_big(first.want, b"start\n"))))
    else {
        panic!("expected the part with the requested line");
    };
    let waiting = screen_at(&mut app, 12, Instant::now());
    assert_eq!(waiting.lines().nth(1), before.lines().nth(1));
    let rest = forty_lines().replace("line", "new");
    app.read(next.id, Ok(part_of_big(next.want, rest.as_bytes())));
    let after = screen_of(&mut app, 12);
    assert!(after.lines().nth(1).unwrap().contains("new 20 "), "{after}");
}

#[test]
fn cancelling_a_reload_keeps_the_top_line_when_the_fragment_has_it() {
    let mut app = viewing(&["a1"], forty_lines());
    keys(&mut app, &["j"; 4]);
    let Effect::Read(request) = one(keys(&mut app, &["shift-r"])) else {
        panic!("expected a reload");
    };
    assert!(screen_of(&mut app, 12).contains("Reading"));
    keys(&mut app, &["esc"]);
    let mut part = part_of_big(request.want, b"one\ntwo\nthree\nfour\nnew 5\n");
    part.stopped = true;
    assert!(app.read(request.id, Ok(part)).is_empty());
    let after = screen_of(&mut app, 12);
    assert!(after.lines().nth(1).unwrap().contains("new 5 "), "{after}");
}

#[test]
fn opening_the_log_while_a_reload_stops_still_restores_the_previous_view() {
    let mut app = viewing(&["a1"], forty_lines());
    keys(&mut app, &["j"; 20]);
    let before = screen_of(&mut app, 12);
    let Effect::Read(first) = one(keys(&mut app, &["shift-r"])) else {
        panic!("expected a reload");
    };
    let Effect::Read(next) = one(app.read(first.id, Ok(part_of_big(first.want, b"start\n"))))
    else {
        panic!("expected the part with the requested line");
    };
    assert!(screen_of(&mut app, 12).contains("Reading"));
    keys(&mut app, &["esc"]);
    view_log_over(&mut app);
    assert!(app.read_stopped(next.id).is_empty());
    assert!(screen_of(&mut app, 12).contains("the last line"));
    assert!(keys(&mut app, &["q"]).is_empty());
    assert_eq!(screen_of(&mut app, 12), before);
    assert_matches!(one(keys(&mut app, &["shift-r"])), Effect::Read(_));
}

fn viewing_end_of_big() -> App {
    let (mut app, read) = view_big();
    let Effect::Read(first) = read else {
        panic!("expected a read");
    };
    app.read(first.id, Ok(part_of_big(first.want, b"head\n")));
    screen_of(&mut app, 12);
    assert!(keys(&mut app, &["shift-g"]).is_empty());
    let now = Instant::now();
    screen_at(&mut app, 12, now);
    let Effect::Read(last) = one(app.read_after_draw(now)) else {
        panic!("expected a jump");
    };
    let mut end = part_of_big(last.want, forty_lines().as_bytes());
    end.end = true;
    app.read(last.id, Ok(end));
    assert!(screen_of(&mut app, 12).contains("line 40"));
    app
}

#[test]
fn cancelling_a_jump_on_reload_keeps_the_fragment_near_the_end() {
    let mut app = viewing_end_of_big();
    let Effect::Read(reload) = one(keys(&mut app, &["shift-r"])) else {
        panic!("expected a reload");
    };
    let Effect::Read(jump) = one(app.read(reload.id, Ok(part_of_big(reload.want, b"new head\n"))))
    else {
        panic!("expected a jump back to the same position");
    };
    assert!(jump.want.after_feed);
    assert!(screen_of(&mut app, 12).contains("Reading"));
    keys(&mut app, &["esc", "f2"]);
    view_log_over(&mut app);
    let mut part = part_of_big(jump.want, b"fragment near the end\n");
    part.stopped = true;
    assert!(app.read(jump.id, Ok(part)).is_empty());
    assert!(keys(&mut app, &["q"]).is_empty());
    assert!(!app.switched_on(Action::ToggleWrap));
    let text = screen_of(&mut app, 12);
    assert!(
        text.contains("fragment near the end") && text.contains("(MORE)"),
        "{text}"
    );
}

#[test]
fn a_late_listing_after_reconnect_keeps_the_file_restored_by_cancel() {
    let (mut app, connection) = on_a_host();
    let files = Listing::Dir(vec![file("notes", 12), file("other", 1)]);
    let effects = app.handle(action(Action::Reload));
    answer(&mut app, effects, &files);
    let Effect::Read(first) = one(keys(&mut app, &["f3"])) else {
        panic!("expected a read");
    };
    app.read(first.id, Ok(whole("original")));
    let Effect::Read(next) = one(keys(&mut app, &["]", "f"])) else {
        panic!("expected the next file");
    };
    assert_eq!(cursor_name(&app, Side::Left), "other");
    app.closed("web", connection, Some("connection lost"));
    let Effect::Connect { connection, .. } = one(app.handle(action(Action::Confirm))) else {
        panic!("expected a connection");
    };
    let (handle, _requests) = HostHandle::channel();
    let listing = app.connected("web", connection, handle);
    app.read(next.id, Err("closed".to_owned().into()));
    app.handle(action(Action::Cancel));
    assert!(screen_of(&mut app, 12).contains("original"));
    answer(&mut app, listing, &files);
    assert_eq!(cursor_name(&app, Side::Left), "notes");
}

#[test]
fn bracket_f_goes_through_the_files_of_the_panel_with_its_cursor() {
    let (mut app, effects) = App::new(Path::new("/srv"), Path::new("/home/me"), &config());
    let entries = vec![file("a1", 1), dir("sub"), file("b2", 1), file("c3", 1)];
    answer(&mut app, effects, &Listing::Dir(entries));
    app.handle(action(Action::Down));
    app.handle(action(Action::Down));
    assert_eq!(cursor_name(&app, Side::Left), "a1");
    let Effect::Read(ReadRequest { id, .. }) = one(app.handle(action(Action::View))) else {
        panic!("expected a read");
    };
    app.read(id, Ok(whole("a")));
    assert!(keys(&mut app, &["[", "f"]).is_empty(), "the first");
    // Its lines stay cut, past the directory.
    keys(&mut app, &["f2"]);
    assert_eq!(read_of(keys(&mut app, &["]", "f"])), (local("/srv/b2"), 0));
    assert_eq!(cursor_name(&app, Side::Left), "b2");
    assert!(!app.viewing.as_ref().unwrap().viewer.wraps());
    assert_eq!(read_of(keys(&mut app, &["]", "f"])), (local("/srv/c3"), 0));
    assert!(keys(&mut app, &["]", "f"]).is_empty(), "the last");
    // With a count, that many, no further than the first.
    let typed = Typed {
        resolved: action(Action::PrevFile),
        extra: Extra {
            count: Some(5),
            ..Extra::default()
        },
    };
    assert_eq!(read_of(app.typed(typed)), (local("/srv/a1"), 0));
    keys(&mut app, &["q"]);
    assert_eq!(cursor_name(&app, Side::Left), "a1", "where the viewer was");
}

#[test]
fn bracket_f_in_the_log_goes_through_the_logs_of_its_directory() {
    let mut app = with_files(&["a1"]);
    app.about.files = Some(files(Ok(PathBuf::from(LOG))));
    let Effect::Read(ReadRequest { id, .. }) = one(app.handle(action(Action::ViewLog))) else {
        panic!("expected a read");
    };
    app.read(id, Ok(whole("the last line\n")));
    let Effect::ListSiblings {
        id,
        dir: listed,
        host,
    } = one(keys(&mut app, &["]", "f"]))
    else {
        panic!("expected a listing");
    };
    assert_eq!(
        (listed, host.is_none()),
        (local("/home/me/.local/state/noc/logs"), true)
    );
    let logs = vec![
        file("noc-20261106T090000Z-7.log", 1),
        file("noc-20261104T080000Z-3.log", 1),
        file("noc-20261105T120000Z-42.log", 1),
        dir("old"),
    ];
    let next = local("/home/me/.local/state/noc/logs/noc-20261106T090000Z-7.log");
    assert_eq!(read_of(app.siblings(id, Ok(logs.clone()))), (next, 0));
    assert!(app.siblings(id, Ok(logs.clone())).is_empty(), "once");
    let Effect::ListSiblings { id, .. } = one(keys(&mut app, &["[", "f"])) else {
        panic!("expected a listing");
    };
    let before = local("/home/me/.local/state/noc/logs/noc-20261105T120000Z-42.log");
    assert_eq!(read_of(app.siblings(id, Ok(logs))), (before, 0));
    let Effect::ListSiblings { id, .. } = one(keys(&mut app, &["[", "f"])) else {
        panic!("expected a listing");
    };
    app.siblings(id, Err("permission denied".to_owned().into()));
    assert!(screen(&mut app).contains("Cannot list"));
}

#[test]
fn replacing_the_log_under_key_hints_keeps_their_thumb_held() {
    let mut app = with_files(&["a1"]);
    view_log_over(&mut app);
    let Effect::ListSiblings { id, .. } = one(keys(&mut app, &["]", "f"])) else {
        panic!("expected a listing");
    };
    keys(&mut app, &["ctrl-k"]);
    screen_of(&mut app, 16);
    let (target, bar) = app.scroll_bars()[0];
    assert_eq!(target, Scrolled::KeyHints);
    let area = bar.area();
    press(&mut app, Press::Click, area.x, area.y + 1);
    assert!(app.dragging());
    let logs = vec![
        file("noc-20261105T120000Z-42.log", 1),
        file("noc-20261106T090000Z-7.log", 1),
    ];
    assert_matches!(one(app.siblings(id, Ok(logs))), Effect::Read(_));
    assert_eq!(app.context(), Context::KeyHints);
    press(&mut app, Press::Drag, area.x, area.bottom());
    screen_of(&mut app, 16);
    let (_, moved) = app.scroll_bars()[0];
    assert!(moved.position().2 > 0);
}

#[test]
fn f_follows_the_end_of_the_file_as_it_grows_until_it_scrolls_up() {
    let text = format!("{}\n", forty_lines());
    let mut app = viewing(&["a1"], text.clone());
    let stamp = |size: usize| Stamp {
        size: Some(size as u64),
        modified: None,
    };
    let size = text.len();
    let Effect::Poll(PollRequest { id, location, .. }) = one(keys(&mut app, &["shift-f"])) else {
        panic!("expected a look at the file");
    };
    assert_eq!(location, local("/srv/a1"));
    assert!(screen_of(&mut app, 12).contains("(FOLLOW)"));
    let Effect::Poll(PollRequest { id, .. }) = one(app.polled(id, Ok(stamp(size)))) else {
        panic!("expected another look, the file as it was");
    };
    // What was added is read; the next look comes once it is.
    let grown = format!("{text}line 41\n");
    let Effect::Read(ReadRequest { id: read, want, .. }) =
        one(app.polled(id, Ok(stamp(grown.len()))))
    else {
        panic!("expected a read");
    };
    assert_eq!(want.offset, size as u64);
    let part = ViewerPart::new(
        want,
        &grown.as_bytes()[size..],
        (true, false),
        stamp(grown.len()),
    );
    let Effect::Poll(PollRequest { id, .. }) = one(app.read(read, Ok(part))) else {
        panic!("expected another look");
    };
    let text = screen_of(&mut app, 12);
    assert!(
        text.contains("line 41") && text.contains("(FOLLOW)"),
        "{text}"
    );
    // A move up stops it; a look on its way changes nothing.
    keys(&mut app, &["k"]);
    assert!(app.polled(id, Ok(stamp(1 << 20))).is_empty());
    assert!(!screen_of(&mut app, 12).contains("(FOLLOW)"));
    // F again stops it too; a file that cannot be looked at stops it, and says why.
    let Effect::Poll(PollRequest { id, .. }) = one(keys(&mut app, &["shift-f"])) else {
        panic!("expected a look at the file");
    };
    assert!(
        app.polled(id, Err("no such file".to_owned().into()))
            .is_empty()
    );
    assert!(screen(&mut app).contains("Stopped following /srv/a1: no such file"));
    keys(&mut app, &["shift-f"]);
    assert!(keys(&mut app, &["shift-f"]).is_empty(), "stopped");
}

#[test]
fn a_poll_answered_under_the_log_during_cancel_allows_following_again() {
    let mut app = viewing_end_of_big();
    let Effect::Poll(poll) = one(keys(&mut app, &["shift-f"])) else {
        panic!("expected a look at the file");
    };
    let Effect::Read(read) = one(keys(&mut app, &["g", "g"])) else {
        panic!("expected a read of the first part");
    };
    assert!(screen_of(&mut app, 12).contains("Reading"));
    keys(&mut app, &["esc"]);
    view_log_over(&mut app);
    assert!(
        app.polled(poll.id, Err("late".to_owned().into()))
            .is_empty()
    );
    assert!(app.read_stopped(read.id).is_empty());
    assert!(keys(&mut app, &["q"]).is_empty());
    assert_matches!(one(keys(&mut app, &["shift-f"])), Effect::Poll(_));
}

#[test]
fn f_in_the_log_follows_only_the_log_and_stops_before_a_late_reply() {
    let mut app = viewing(&["notes"], forty_lines());
    keys(&mut app, &["j", "j"]);
    let before = screen_of(&mut app, 12);
    view_log_over(&mut app);
    let Effect::Poll(poll) = one(keys(&mut app, &["shift-f"])) else {
        panic!("expected a look at the log");
    };
    assert_eq!(poll.location, local(LOG));
    assert!(app.switched_on(Action::Follow));
    assert!(screen_of(&mut app, 12).contains("(FOLLOW)"));

    assert!(keys(&mut app, &["shift-f"]).is_empty());
    assert!(!app.switched_on(Action::Follow));
    assert!(
        app.polled(poll.id, Err("gone".to_owned().into()))
            .is_empty()
    );
    assert!(app.message.is_none());
    keys(&mut app, &["q"]);
    assert_eq!(screen_of(&mut app, 12), before);
}

#[test]
fn cancelling_a_failed_read_while_following_keeps_the_text_and_stops_polling() {
    for (text, size, offset) in [("old\n", 8, 4), ("old", 8, 0), ("old\n", 1, 0)] {
        let mut app = viewing(&["a1"], text);
        let start = Instant::now();
        screen_at(&mut app, 12, start);
        let Effect::Poll(poll) = one(keys(&mut app, &["shift-f"])) else {
            panic!("expected a look at the file");
        };
        let stamp = Stamp {
            size: Some(size),
            modified: None,
        };
        let Effect::Read(read) = one(app.polled(poll.id, Ok(stamp))) else {
            panic!("expected a read");
        };
        assert_eq!(read.want.offset, offset);
        let waiting = screen_at(&mut app, 12, start + Duration::from_secs(1));
        assert!(
            waiting.starts_with("\"   /srv/a1 ") && waiting.contains("old"),
            "{waiting}"
        );
        app.read(read.id, Err("permission denied".to_owned().into()));
        assert!(app.handle(action(Action::Cancel)).is_empty(), "no poll");
        assert!(!app.viewing.as_ref().unwrap().viewer.following());
        assert!(screen_of(&mut app, 12).contains("old"));
    }
}

#[test]
fn a_file_that_changed_between_parts_is_read_again() {
    let (mut app, read) = view_big();
    let Effect::Read(ReadRequest { id, want, .. }) = read else {
        panic!("expected a read");
    };
    assert!(
        app.read(id, Ok(part_of_big(want, b"one\ntwo\n")))
            .is_empty()
    );
    screen_of(&mut app, 16);
    let Effect::Read(ReadRequest { id, want, .. }) = one(app.handle(action(Action::PageDown)))
    else {
        panic!("expected the next part");
    };
    let mut part = part_of_big(want, b"three\n");
    part.stamp.size = Some(2000);
    let Effect::Read(reload) = one(app.read(id, Ok(part))) else {
        panic!("expected the file again");
    };
    assert_eq!(reload.want.offset, 0);
    let text = screen_of(&mut app, 16);
    assert!(text.contains("/srv/big changed"), "{text}");
    assert!(text.contains("two"), "{text}");
    app.read(reload.id, Err("gone".to_owned().into()));
    assert!(app.handle(action(Action::Cancel)).is_empty());
    assert!(screen_of(&mut app, 16).contains("two"));
}

/// Views the log over what is open, and reads it: one line.
fn view_log_over(app: &mut App) {
    app.about.files = Some(files(Ok(PathBuf::from(LOG))));
    let Effect::Read(ReadRequest { id, location, .. }) = one(app.handle(action(Action::ViewLog)))
    else {
        panic!("expected a read of the log");
    };
    assert_eq!(location, local(LOG));
    app.read(id, Ok(whole("the last line\n")));
}

#[test]
fn each_viewer_keeps_its_own_callout_above_the_scrolling_text() {
    let mut app = viewing(&["notes"], forty_lines());
    app.viewing.as_mut().unwrap().callout = Some((Callout::Warning, "Incomplete".to_owned()));
    keys(&mut app, &["j"]);
    let file = screen(&mut app);
    assert!(
        file.lines().nth(1).unwrap().contains("▌ ! Incomplete"),
        "{file}"
    );
    assert!(file.lines().nth(2).unwrap().contains("line 2 "), "{file}");
    assert_eq!(app.scroll_bars()[0].1.area().y, 2);

    let viewer = Viewer::new("preview".to_owned(), app.viewer_sizes(None));
    let source = Source::Text {
        name: "preview".to_owned(),
        bytes: Vec::new(),
        results: None,
    };
    app.open_viewer(viewer, source, Neighbours::Alone);
    app.read_more();
    assert!(screen(&mut app).contains("(EOF)"));
    app.viewing.as_mut().unwrap().callout = Some((Callout::Info, "Empty preview".to_owned()));
    let text = screen(&mut app);
    assert!(
        text.lines().nth(1).unwrap().contains("▌ i Empty preview"),
        "{text}"
    );
    assert!(!text.contains("(EOF)"), "{text}");
    keys(&mut app, &["q"]);
    assert_eq!(screen(&mut app), file);
}

#[test]
fn a_viewer_opened_over_another_gives_it_back_as_it_was() {
    let mut app = viewing(&["a1"], forty_lines());
    keys(&mut app, &["j", "j"]);
    view_log_over(&mut app);
    assert!(screen_of(&mut app, 12).contains("the last line"));
    // Ctrl+\ in the log views it anew in its place.
    let Effect::Read(request) = one(app.handle(action(Action::ViewLog))) else {
        panic!("expected to read the log again");
    };
    assert!(screen_at(&mut app, 12, Instant::now()).contains("the last line"));
    app.read(request.id, Ok(whole("the new end\n")));
    assert!(screen_of(&mut app, 12).contains("the new end"));
    assert!(keys(&mut app, &["q"]).is_empty(), "all of it is held");
    let text = screen_of(&mut app, 12);
    assert!(
        text.contains("line 3") && !text.contains("line 2 "),
        "{text}"
    );
    assert_eq!(app.context(), Context::Viewer);
    keys(&mut app, &["q"]);
    assert_eq!(app.context(), Context::Panel);
}

#[test]
fn bracket_f_in_a_viewer_over_another_keeps_it_under() {
    let mut app = viewing(&["a1"], forty_lines());
    view_log_over(&mut app);
    let Effect::ListSiblings { id, .. } = one(keys(&mut app, &["]", "f"])) else {
        panic!("expected a listing");
    };
    let logs = vec![
        file("noc-20261105T120000Z-42.log", 1),
        file("noc-20261106T090000Z-7.log", 1),
    ];
    let next = local("/home/me/.local/state/noc/logs/noc-20261106T090000Z-7.log");
    let Effect::Read(ReadRequest { id, location, .. }) = one(app.siblings(id, Ok(logs))) else {
        panic!("expected a read");
    };
    assert_eq!(location, next);
    app.read(id, Ok(whole("another log\n")));
    assert!(app.viewer_over(), "in front of what the log covered");
    keys(&mut app, &["q"]);
    assert!(screen_of(&mut app, 12).contains("line 1"));
}

#[test]
fn what_a_covered_viewer_waited_for_is_asked_for_again_once_it_is_back() {
    let text = format!("{}\n", forty_lines());
    let mut app = with_files(&["a1"]);
    app.handle(action(Action::Down));
    let Effect::Read(ReadRequest { id, cancel, .. }) = one(app.handle(action(Action::View))) else {
        panic!("expected a read");
    };
    view_log_over(&mut app);
    assert!(cancel.is_cancelled(), "its read stops");
    assert!(
        app.read(id, Ok(whole(text.clone()))).is_empty(),
        "and is no longer its own"
    );
    let Effect::Read(ReadRequest {
        id: again,
        location,
        want,
        ..
    }) = one(keys(&mut app, &["q"]))
    else {
        panic!("expected a read");
    };
    assert_ne!(again, id);
    assert_eq!((location, want.offset), (local("/srv/a1"), 0));
    app.read(again, Ok(whole(text.clone())));
    assert!(screen_of(&mut app, 12).contains("line 1"));

    // So does the look at a file it follows.
    let Effect::Poll(PollRequest { id, cancel, .. }) = one(keys(&mut app, &["shift-f"])) else {
        panic!("expected a look at the file");
    };
    view_log_over(&mut app);
    assert!(cancel.is_cancelled());
    let stamp = Stamp {
        size: Some(text.len() as u64),
        modified: None,
    };
    assert!(app.polled(id, Ok(stamp)).is_empty());
    let Effect::Poll(PollRequest { location, .. }) = one(keys(&mut app, &["q"])) else {
        panic!("expected a look at the file");
    };
    assert_eq!(location, local("/srv/a1"));
    assert!(screen_of(&mut app, 12).contains("(FOLLOW)"));
}

#[test]
fn a_file_edited_under_another_viewer_is_read_again_once_it_is_back() {
    let mut app = viewing(&["a1"], forty_lines());
    view_log_over(&mut app);
    assert!(
        app.reread(&local("/srv/a1")).is_empty(),
        "not while covered"
    );
    assert_eq!(read_of(keys(&mut app, &["q"])), (local("/srv/a1"), 0));
}

#[test]
fn a_question_s_line_views_its_file_over_the_viewer_which_comes_back() {
    let (mut app, _) = on_a_host();
    let Effect::Read(ReadRequest { id, .. }) = one(app.handle(action(Action::View))) else {
        panic!("expected a read");
    };
    app.read(id, Ok(whole(forty_lines())));
    keys(&mut app, &["j", "j"]);
    let effects = keys(&mut app, &["e"]);
    let (id, ..) = selected_copy(answer_sniff(&mut app, effects, TEXT));
    app.job_event(id, JobEvent::Finished { complete: true });
    let copy = app.take_edit().unwrap();
    let (job, ..) = sent_copy(app.edited(Ok(Some(before_edit()))));
    let _answer = back_over(&mut app, job, &copy, file("notes", 40).metadata);
    let Effect::Read(ReadRequest { id, location, .. }) = one(app.handle(Resolved::Hotkey('h')))
    else {
        panic!("expected a read");
    };
    assert_eq!(location, remote("web", "/home/deploy/notes"));
    app.read(id, Ok(whole("as the host has it\n")));
    assert!(screen_of(&mut app, 12).contains("as the host has it"));
    assert!(keys(&mut app, &["q"]).is_empty());
    assert!(screen_of(&mut app, 24).contains("It changed while it was edited."));

    // A job that ends takes its question from a viewer under another.
    app.handle(Resolved::Hotkey('h'));
    view_log_over(&mut app);
    app.job_event(job, JobEvent::Finished { complete: false });
    app.handle(action(Action::Cancel));
    keys(&mut app, &["q"]);
    keys(&mut app, &["q"]);
    assert_eq!(app.context(), Context::Viewer);
    let text = screen_of(&mut app, 12);
    assert!(
        text.contains("line 3") && !text.contains("line 2 ") && !text.contains("It changed"),
        "{text}"
    );
}
