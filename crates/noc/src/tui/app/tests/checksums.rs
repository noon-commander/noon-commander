use std::assert_matches;

use super::*;

/// An app with both panels on `/srv`, which holds `sub`, `a`, and `b`, the cursor of the
/// left one on `b`.
fn on_files() -> App {
    let (mut app, effects) = App::new(Path::new("/srv"), Path::new("/home/me"), &config());
    let listing = Listing::Dir(vec![dir("sub"), file("a", 3), file("b", 4)]);
    answer(&mut app, effects, &listing);
    app.handle(action(Action::End));
    app
}

/// The only effect, which must start a checksum job: its id, its groups of targets with
/// whether they are remote, and the algorithm.
fn checksum_job(effects: Vec<Effect>) -> (u64, Vec<(Vec<Location>, bool)>, Algorithm) {
    match one(effects) {
        Effect::Checksum {
            id,
            targets,
            algorithm,
            ..
        } => {
            let targets = targets
                .into_iter()
                .map(|(group, host)| (group, host.is_some()))
                .collect();
            (id, targets, algorithm)
        }
        other => panic!("expected a checksum job, got {other:?}"),
    }
}

fn sum(path: &str, name: &str, digest: Option<u8>) -> Sum<Location> {
    Sum {
        path: local(path),
        name: name.as_bytes().to_vec(),
        size: 4,
        digest: digest.map(|byte| vec![byte; 32]),
    }
}

/// Ends the job `id` with `sums`.
fn hashed(app: &mut App, id: u64, sums: Vec<Sum<Location>>) -> Vec<Effect> {
    app.job_event(id, JobEvent::Sums(sums));
    app.job_event(id, JobEvent::Finished { complete: true })
}

#[test]
fn f_hash_shows_the_checksum_of_a_file_and_copies_it() {
    let mut app = on_files();
    app.handle(action(Action::Checksum));
    let text = screen_of(&mut app, 20);
    assert!(text.contains("Checksum of \"b\""), "{text}");
    assert!(text.contains("Algorithm: [SHA-256"), "{text}");
    assert!(!text.contains("BLAKE3"), "the list is closed: {text}");
    assert!(text.contains("Expected checksum"), "{text}");
    let placeholder = "optional: a hex checksum or a line of a checksum file";
    assert!(text.contains(placeholder), "{text}");
    assert!(!text.contains("Compare with"), "the same file: {text}");
    // Alt and its letter open the list, which shows every algorithm, and Esc closes it.
    app.handle(Resolved::Hotkey('a'));
    assert_eq!(app.place(), (Mode::Normal, Context::ComboBox));
    assert!(screen_of(&mut app, 20).contains("BLAKE3"));
    app.handle(action(Action::Cancel));
    assert_eq!(app.context(), Context::Dialog, "the dialog stays");
    let (id, targets, algorithm) = checksum_job(app.handle(action(Action::Confirm)));
    assert_eq!(targets, [(vec![local("/srv/b")], false)]);
    assert_eq!(algorithm, Algorithm::Sha256);
    assert!(screen(&mut app).contains("Counting"), "the job's window");

    let effects = hashed(&mut app, id, vec![sum("/srv/b", "b", Some(0xab))]);
    assert!(effects.is_empty(), "nothing changed: {effects:?}");
    let text = screen_of(&mut app, 20);
    assert!(text.contains(&"ab".repeat(32)), "{text}");
    assert!(!text.contains("Matches"), "nothing expected: {text}");
    assert_eq!(app.context(), Context::Dialog);
    assert_eq!(app.take_clipboard(), None);
    app.handle(action(Action::Confirm));
    assert_eq!(app.take_clipboard(), Some("ab".repeat(32)));
    assert_eq!(app.take_clipboard(), None, "copied once");
    let text = screen_of(&mut app, 20);
    assert!(text.contains("{ Copy checksum } [ Save… ]"), "{text}");
    assert!(!text.contains("clipboard."), "no status: {text}");
    app.handle(action(Action::Cancel));
    assert_eq!(app.context(), Context::Panel);
}

#[test]
fn the_expected_checksum_picks_its_algorithm_and_gives_the_verdict() {
    let mut app = on_files();
    app.handle(action(Action::Checksum));
    // Pasted as sha256sum prints it, in capitals, while SHA-256 is chosen.
    type_text(&mut app, &format!("{}  b", "CD".repeat(16)));
    let (id, _, algorithm) = checksum_job(app.handle(action(Action::Confirm)));
    assert_eq!(algorithm, Algorithm::Md5);
    let mut md5 = sum("/srv/b", "b", None);
    md5.digest = Some(vec![0xcd; 16]);
    hashed(&mut app, id, vec![md5]);
    let text = screen_of(&mut app, 20);
    assert!(text.contains(" MD5 "), "{text}");
    assert!(text.contains("Matches the expected checksum."), "{text}");
    app.handle(action(Action::Cancel));

    app.handle(action(Action::Checksum));
    let text = screen_of(&mut app, 20);
    assert!(text.contains("Algorithm: [MD5"), "the last choice: {text}");
    type_text(&mut app, &"0".repeat(32));
    let (id, _, _) = checksum_job(app.handle(action(Action::Confirm)));
    let mut md5 = sum("/srv/b", "b", None);
    md5.digest = Some(vec![0xcd; 16]);
    hashed(&mut app, id, vec![md5]);
    let text = screen_of(&mut app, 20);
    assert!(text.contains("Does not match"), "{text}");
    app.handle(action(Action::Cancel));

    app.handle(action(Action::Checksum));
    type_text(&mut app, "not-hex");
    assert!(app.handle(action(Action::Confirm)).is_empty());
    let text = screen_of(&mut app, 20);
    assert!(text.contains("is not a checksum"), "{text}");
    assert!(
        text.contains(" Checksum "),
        "the dialog shows under it: {text}"
    );
    // OK on the error goes back to the dialog, the text as typed, to put it right.
    assert!(app.handle(action(Action::Confirm)).is_empty());
    let text = screen_of(&mut app, 20);
    assert!(text.contains("Checksum of \"b\""), "{text}");
    assert!(text.contains("not-hex"), "{text}");
    assert_eq!(app.place(), (Mode::Insert, Context::DialogInput));
    app.handle(action(Action::DeleteToStart));
    type_text(&mut app, &"0".repeat(32));
    let (_, _, algorithm) = checksum_job(app.handle(action(Action::Confirm)));
    assert_eq!(algorithm, Algorithm::Md5);
}

#[test]
fn the_algorithm_is_taken_in_the_list_of_its_combo_box() {
    let mut app = on_files();
    app.handle(action(Action::Checksum));
    // From the field up to the combo box, whose list Space opens.
    keys(&mut app, &["up", "space"]);
    assert_eq!(app.place(), (Mode::Normal, Context::ComboBox));
    assert!(
        keys(&mut app, &["3", "j", "enter"]).is_empty(),
        "the list closes"
    );
    assert_eq!(app.context(), Context::Dialog);
    let (id, _, algorithm) = checksum_job(keys(&mut app, &["enter"]));
    assert_eq!(algorithm, Algorithm::Md5, "3j, then Enter twice");
    app.job_event(id, JobEvent::Finished { complete: false });
    app.handle(action(Action::Checksum));
    app.handle(Resolved::Hotkey('a'));
    app.handle(Resolved::Hotkey('b'));
    let (_, _, algorithm) = checksum_job(app.handle(action(Action::Confirm)));
    assert_eq!(algorithm, Algorithm::Blake3, "Alt and the letters");
}

#[test]
fn f_hash_compares_with_the_file_in_the_other_panel() {
    let mut app = on_files();
    app.active = Side::Right;
    app.handle(action(Action::Down));
    let effects = app.handle(action(Action::Enter));
    answer(&mut app, effects, &Listing::Dir(vec![file("b", 4)]));
    app.handle(action(Action::End));
    app.active = Side::Left;
    app.handle(action(Action::Checksum));
    let text = screen_of(&mut app, 20);
    let checked = format!("[{}] Compare with /srv/sub/b", app.theme.glyphs.check);
    assert!(text.contains(&checked), "{text}");
    let (id, targets, _) = checksum_job(app.handle(action(Action::Confirm)));
    assert_eq!(
        targets,
        [
            (vec![local("/srv/b")], false),
            (vec![local("/srv/sub/b")], false)
        ]
    );
    let sums = vec![sum("/srv/b", "b", Some(1)), sum("/srv/sub/b", "b", Some(1))];
    hashed(&mut app, id, sums);
    let text = screen_of(&mut app, 24);
    assert!(text.contains("✓ The files are the same."), "{text}");
    assert!(text.contains("/srv/sub/b"), "{text}");
    assert!(
        text.contains("{ Copy first checksum } [ Copy all lines ]"),
        "{text}"
    );
    assert!(!text.contains("Save"), "two places: {text}");
    // A dialog, with both whole: no filter, no View all.
    assert_eq!(app.place(), (Mode::Normal, Context::Dialog));
    assert!(
        !text.contains(&filter("")) && !text.contains("View"),
        "{text}"
    );
    assert_eq!(text.matches(&"01".repeat(32)).count(), 2, "{text}");
    app.handle(action(Action::Confirm));
    assert_eq!(app.take_clipboard(), Some("01".repeat(32)));
    assert!(!screen_of(&mut app, 24).contains("clipboard."), "no status");
    app.handle(action(Action::Cancel));

    app.handle(action(Action::Checksum));
    let (id, _, _) = checksum_job(app.handle(action(Action::Confirm)));
    let sums = vec![sum("/srv/b", "b", Some(1)), sum("/srv/sub/b", "b", Some(2))];
    hashed(&mut app, id, sums);
    assert!(screen_of(&mut app, 24).contains("The files differ."));
    keys(&mut app, &["alt-c"]);
    assert_eq!(app.take_clipboard(), Some("01".repeat(32)));
}

#[test]
fn the_dialog_of_saving_takes_a_path_from_its_directory_and_completes_it_there() {
    let mut app = on_files();
    let save = |name: &str| Save {
        title: "Save notes".to_owned(),
        dir: local("/data"),
        name: name.to_owned(),
        bytes: b"x\n".to_vec(),
    };
    let written = |effects: Vec<Effect>| match one(effects) {
        Effect::WriteFile {
            location,
            bytes,
            replace,
            ..
        } => (location, bytes, replace),
        other => panic!("expected a write, got {other:?}"),
    };
    app.ask_save(save("notes.txt"));
    let text = screen_of(&mut app, 24);
    assert!(
        text.contains("Save notes") && text.contains("File name:"),
        "{text}"
    );
    assert!(text.contains("notes.txt"), "{text}");
    assert_eq!(
        written(app.handle(action(Action::Confirm))),
        (local("/data/notes.txt"), b"x\n".to_vec(), false)
    );
    // Tab lists the directory of the file, not that of the panel, on no other host.
    app.ask_save(save(""));
    type_text(&mut app, "sub/");
    let (_, dir, host, hosts) = names_request(&app.handle(action(Action::Complete)));
    assert_eq!((dir, host, hosts), (local("/data/sub"), false, false));
    type_text(&mut app, "n");
    assert!(
        app.handle(action(Action::Confirm)).is_empty(),
        "the list of the names to come closed"
    );
    let (location, ..) = written(app.handle(action(Action::Confirm)));
    assert_eq!(location, local("/data/sub/n"));
    for (typed, location) in [("~/n", "/home/me/n"), ("/tmp/n", "/tmp/n")] {
        app.ask_save(save(typed));
        let (written, ..) = written(app.handle(action(Action::Confirm)));
        assert_eq!(written, local(location), "{typed}");
    }
    // Enter waits for a name. Spaces are part of the name.
    app.ask_save(save(""));
    assert!(app.handle(action(Action::Confirm)).is_empty());
    assert_eq!(app.context(), Context::PathInput);
    let (location, ..) = written(keys(&mut app, &["space", "enter"]));
    assert_eq!(location, local("/data/ "));
}

#[test]
fn saves_to_one_file_go_one_after_another_each_with_its_bytes() {
    let mut app = on_files();
    let location = local("/srv/SUMS");
    let busy = || Err(Refused::Failed("Busy".to_owned().into()));
    let writes = |effects: Vec<Effect>| -> Vec<(Vec<u8>, bool)> {
        (effects.into_iter())
            .filter_map(|effect| match effect {
                Effect::WriteFile {
                    location: at,
                    bytes,
                    atomic,
                    ..
                } => {
                    assert_eq!(at, local("/srv/SUMS"));
                    Some((bytes, atomic))
                }
                _ => None,
            })
            .collect()
    };
    let first = app.write_file(location.clone(), b"1".to_vec(), false);
    assert_eq!(writes(first), [(b"1".to_vec(), true)]);
    // The second waits for the first, which fails: its error offers Retry, and the second goes.
    assert!(
        app.write_file(location.clone(), b"2".to_vec(), false)
            .is_empty()
    );
    assert_eq!(
        writes(app.written(&location, busy())),
        [(b"2".to_vec(), true)]
    );
    // Retry waits for the second, then writes what the first had, as the settings say then.
    assert!(app.handle(action(Action::Confirm)).is_empty());
    app.copy_choices.atomic = false;
    let second = app.written(&location, Ok(()));
    assert_eq!(
        second.len(),
        3,
        "both panels on /srv read it again: {second:?}"
    );
    assert_eq!(writes(second), [(b"1".to_vec(), false)]);
    let last = app.written(&location, Ok(()));
    assert_eq!(writes(last), Vec::<(Vec<u8>, bool)>::new());
    assert_eq!(app.saving.len(), 0);
}

#[test]
fn quitting_takes_the_saves_that_wait_for_the_one_under_way_in_their_order() {
    let (mut app, _) = on_a_host();
    let (here, there) = (local("/srv/SUMS"), remote("web", "/home/deploy/SUMS"));
    let saves = [
        (&here, b"1", false),
        (&there, b"2", false),
        (&here, b"3", true),
        (&there, b"4", false),
        (&here, b"5", false),
    ];
    for (location, bytes, replace) in saves {
        app.write_file(location.clone(), bytes.to_vec(), replace);
    }
    let mut waiting: Vec<Vec<_>> = (app.waiting_saves().into_iter())
        .map(|file| {
            (file.into_iter())
                .map(|effect| match effect {
                    Effect::WriteFile {
                        location,
                        bytes,
                        replace,
                        atomic,
                        host,
                    } => {
                        assert!(atomic, "as transfer.atomic_upload is by default");
                        (location, bytes, replace, host.is_some())
                    }
                    other => panic!("expected a write, got {other:?}"),
                })
                .collect()
        })
        .collect();
    waiting.sort_by_key(|file| file[0].0 == there);
    assert_eq!(
        waiting,
        [
            vec![
                (here.clone(), b"3".to_vec(), true, false),
                (here, b"5".to_vec(), false, false),
            ],
            vec![(there, b"4".to_vec(), false, true)],
        ]
    );
    assert!(app.saving.is_empty());
}

#[test]
fn saves_that_wait_for_a_host_gone_meanwhile_say_so_and_give_way() {
    let (mut app, _) = on_a_host();
    let location = remote("web", "/home/deploy/SUMS");
    let first = one(app.write_file(location.clone(), b"1".to_vec(), false));
    assert_matches!(first, Effect::WriteFile { host: Some(_), .. });
    for bytes in [b"2", b"3"] {
        assert!(
            app.write_file(location.clone(), bytes.to_vec(), false)
                .is_empty()
        );
    }
    app.disconnect("web");
    let before = app.dialogs.len();
    let closed = Err(Refused::Failed(
        "The connection is closed".to_owned().into(),
    ));
    assert!(app.written(&location, closed).is_empty());
    // The first save failed. Each waiting save also offers to reconnect and retry.
    assert_eq!(app.dialogs.len(), before + 3);
    assert_eq!(app.saving.len(), 0);
    let text = screen_of(&mut app, 24);
    assert!(text.contains("Cannot save the file"), "{text}");
    assert!(text.contains("{ Connect and retry } [ Cancel ]"), "{text}");
}

#[test]
fn checksums_of_many_files_are_saved_as_sha256sum_writes_them() {
    let mut app = on_files();
    app.handle(action(Action::Home));
    app.handle(action(Action::Down));
    app.handle(action(Action::Mark));
    app.handle(action(Action::Mark));
    app.handle(action(Action::Checksum));
    let text = screen_of(&mut app, 20);
    assert!(
        text.contains("Checksums of 1 file and 1 directory"),
        "{text}"
    );
    assert!(
        text.contains("Expected checksum:"),
        "shown, disabled: {text}"
    );
    assert!(text.contains("only for a single file"), "why: {text}");
    assert!(!text.contains("optional:"), "{text}");
    assert_eq!(
        app.place(),
        (Mode::Normal, Context::Dialog),
        "on the combo box"
    );
    // The disabled field takes no focus, neither from the keys that move it nor from its
    // letter: Tab goes from the combo box to the buttons.
    app.handle(action(Action::NextField));
    app.handle(Resolved::Hotkey('e'));
    assert_eq!(app.place(), (Mode::Normal, Context::Dialog));
    let (id, targets, _) = checksum_job(app.handle(action(Action::Confirm)));
    assert_eq!(targets, [(vec![local("/srv/sub"), local("/srv/a")], false)]);
    let sums = vec![
        sum("/srv/sub/x", "sub/x", Some(1)),
        sum("/srv/sub/y", "sub/y", None),
        sum("/srv/a", "a", Some(2)),
    ];
    hashed(&mut app, id, sums);
    let text = screen_of(&mut app, 24);
    assert!(text.contains("skipped"), "{text}");
    assert!(
        text.contains("{ Copy checksum } [ Copy all lines ] [ View all ] [ Save all… ]"),
        "{text}"
    );
    // Two steps from the rows to Copy all lines, then two more to Save all… past View all.
    keys(&mut app, &["right", "right", "enter"]);
    let all = app.take_clipboard().unwrap();
    let line = |byte: &str, name: &str| format!("{}  {name}\n", byte.repeat(32));
    assert_eq!(all, line("01", "sub/x") + &line("02", "a"));
    keys(&mut app, &["right", "right", "enter"]);
    let text = screen_of(&mut app, 24);
    assert!(text.contains("SHA256SUMS"), "{text}");
    let written = |effects: Vec<Effect>| match one(effects) {
        Effect::WriteFile {
            location,
            bytes,
            replace,
            atomic,
            host,
        } => {
            assert!(host.is_none());
            assert!(atomic, "as transfer.atomic_upload is by default");
            (location, String::from_utf8(bytes).unwrap(), replace)
        }
        other => panic!("expected a write, got {other:?}"),
    };
    let (location, text, replace) = written(app.handle(action(Action::Confirm)));
    assert_eq!(
        (&location, &text, replace),
        (&local("/srv/SHA256SUMS"), &all, false)
    );

    // A conflict defaults to Cancel. New previews the checksums, Use another name… suggests a
    // free name, and Overwrite replaces the existing file.
    assert!(
        app.written(&location, taken(None, 5, "SHA256SUMS_2"))
            .is_empty()
    );
    let text = screen_of(&mut app, 24);
    assert!(
        text.contains("File exists") && text.contains("/srv/SHA256SUMS"),
        "{text}"
    );
    assert!(text.contains("New") && text.contains("Existing"), "{text}");
    assert!(text.contains("5 bytes"), "{text}");
    assert!(
        text.contains("[ Overwrite ] [ Use another name… ] { Cancel }"),
        "{text}"
    );
    assert!(!text.contains("The rest"), "one file: {text}");
    app.handle(Resolved::Hotkey('n'));
    assert!(screen_of(&mut app, 24).contains("01010101"), "the new file");
    app.handle(action(Action::Quit));
    assert!(screen_of(&mut app, 24).contains("File exists"), "back");
    app.handle(Resolved::Hotkey('r'));
    let (location, _, replace) = written(app.handle(action(Action::Confirm)));
    assert_eq!((&location, replace), (&local("/srv/SHA256SUMS_2"), false));
    // That name is taken too: the question again.
    assert!(
        app.written(&location, taken(None, 5, "SHA256SUMS_3"))
            .is_empty()
    );
    app.handle(action(Action::Left));
    app.handle(action(Action::Left));
    let (overwritten, _, replace) = written(app.handle(action(Action::Confirm)));
    assert_eq!((&overwritten, replace), (&location, true));
    let effects = app.written(&location, Ok(()));
    assert_eq!(effects.len(), 2, "both panels show /srv, where it is");
    assert!(!screen_of(&mut app, 24).contains("Saved to"), "no status");
}

#[test]
fn the_checksums_filter_finds_a_file_and_f3_views_them_all_then_comes_back() {
    let mut app = on_files();
    let first = app.search_opens(Slot::Checksums).way();
    app.handle(action(Action::Home));
    app.handle(action(Action::Down));
    app.handle(action(Action::Mark));
    app.handle(action(Action::Mark));
    app.handle(action(Action::Checksum));
    let (id, _, _) = checksum_job(app.handle(action(Action::Confirm)));
    let sums = vec![
        sum("/srv/sub/x", "sub/x", Some(1)),
        sum("/srv/sub/y", "sub/y", None),
        sum("/srv/a", "a", Some(2)),
    ];
    hashed(&mut app, id, sums);
    assert_eq!(app.place(), (Mode::Normal, Context::Checksums));
    assert_eq!(mode_of(&mut app), "NORMAL · Dialog");
    let text = screen_of(&mut app, 30);
    assert!(!text.contains(&filter("")), "folded: {text}");
    assert!(text.contains("[ View all ]"), "{text}");
    keys(&mut app, &["/"]);
    assert_eq!(app.place(), (Mode::Insert, Context::Checksums));
    let text = screen_of(&mut app, 30);
    assert!(text.contains(&filter("")), "{text}");
    assert_eq!(app.key_place().search, Some(search::Kind::FILTER));
    keys(&mut app, &["s", "u", "b", "/", "y"]);
    let text = screen_of(&mut app, 30);
    assert!(!text.contains("02020202"), "a is hidden: {text}");
    // Its keys, and the one that switches how it matches, which it keeps.
    keys(&mut app, &["ctrl-s", "ctrl-s"]);
    keys(&mut app, &["esc"]);
    assert_eq!(app.place(), (Mode::Normal, Context::Checksums));
    keys(&mut app, &["enter"]);
    assert_eq!(app.take_clipboard(), None, "sub/y was skipped");
    assert!(app.fkey_actions()[2].is_some(), "F3 still views all sums");
    keys(&mut app, &["/", "ctrl-u", "a", "enter"]);
    assert_eq!(app.take_clipboard(), Some("02".repeat(32)));
    // F3 shows every line in the viewer, in place of the window.
    assert!(keys(&mut app, &["f3"]).is_empty(), "nothing to read");
    assert_eq!(app.place(), (Mode::Normal, Context::Viewer));
    let text = screen_of(&mut app, 30);
    assert!(text.contains("SHA256SUMS"), "{text}");
    assert!(
        text.contains(&format!("{}  sub/x", "01".repeat(32))),
        "{text}"
    );
    assert!(text.contains(&format!("{}  a", "02".repeat(32))), "{text}");
    assert!(!text.contains(&filter("")), "{text}");
    assert!(keys(&mut app, &["shift-r"]).is_empty());
    assert!(keys(&mut app, &["shift-f"]).is_empty());
    assert!(!app.switched_on(Action::Follow));
    assert_eq!(screen_of(&mut app, 30), text);
    // q closes the viewer, and the window comes back as it was, its filter typing.
    keys(&mut app, &["q"]);
    assert_eq!(app.place(), (Mode::Insert, Context::Checksums));
    let text = screen_of(&mut app, 30);
    assert!(text.contains(&filter("a")), "{text}");
    keys(&mut app, &["esc", "esc"]);
    assert_eq!(app.context(), Context::Panel);
    let opens = app.search_opens(Slot::Checksums).way();
    assert_ne!(opens, first, "as Ctrl+s Ctrl+s left it");
}

#[test]
fn all_skipped_results_offer_no_f3_and_leave_the_clipboard_alone() {
    let mut app = on_files();
    app.handle(action(Action::Home));
    app.handle(action(Action::Down));
    app.handle(action(Action::Checksum));
    let (id, _, _) = checksum_job(app.handle(action(Action::Confirm)));
    let sums = vec![sum("/srv/sub/x", "x", None), sum("/srv/sub/y", "y", None)];
    hashed(&mut app, id, sums);
    assert_eq!(app.context(), Context::Checksums);
    assert_eq!(app.fkey_actions()[2], None);
    keys(&mut app, &["alt-a", "alt-s", "f3"]);
    assert_eq!(app.context(), Context::Checksums);
    assert_eq!(app.take_clipboard(), None);
}

#[test]
fn an_aborted_checksum_job_shows_nothing_and_an_empty_one_says_so() {
    let mut app = on_files();
    app.handle(action(Action::Checksum));
    let (id, _, _) = checksum_job(app.handle(action(Action::Confirm)));
    app.job_event(id, JobEvent::Finished { complete: false });
    assert_eq!(app.context(), Context::Panel);
    app.handle(action(Action::Checksum));
    let (id, _, _) = checksum_job(app.handle(action(Action::Confirm)));
    hashed(&mut app, id, Vec::new());
    assert!(screen_of(&mut app, 20).contains("There are no files to hash."));
    assert_eq!(
        app.dialogs.front().map(|open| open.dialog.tone()),
        Some(Tone::Warning),
        "a warning"
    );
}

#[test]
fn expected_checksums_and_files_of_them() {
    assert_eq!(
        parse_expected(&"A".repeat(64), Algorithm::Blake3),
        Some(("a".repeat(64), Algorithm::Blake3)),
        "the choice, where its length fits"
    );
    assert_eq!(
        parse_expected(&"a".repeat(64), Algorithm::Md5),
        Some(("a".repeat(64), Algorithm::Sha256))
    );
    assert_eq!(
        parse_expected(&"a".repeat(128), Algorithm::Sha256).map(|(_, a)| a),
        Some(Algorithm::Sha512)
    );
    assert_eq!(parse_expected(&"a".repeat(63), Algorithm::Sha256), None);
    assert_eq!(parse_expected("sha256:abc", Algorithm::Sha256), None);
    let lines = [
        (b"plain".to_vec(), Some("01".to_owned())),
        (b"gone".to_vec(), None),
        (b"two\nlines\\x".to_vec(), Some("02".to_owned())),
    ];
    assert_eq!(
        sums_file(&lines),
        b"01  plain\n\\02  two\\nlines\\\\x\n".to_vec()
    );
}
