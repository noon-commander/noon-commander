use super::*;

fn entry(name: &str, mode: u32, inode: u64) -> DirEntry {
    let mut entry = file(name, 5);
    entry.metadata.permissions = Some(mode);
    entry.metadata.inode = Some((1, inode));
    entry
}

fn link() -> DirEntry {
    let mut link = entry("shortcut", 0o777, 3);
    link.metadata.kind = FileKind::Symlink;
    link.link_target = Some(b"/home/me/target".to_vec());
    link
}

fn listed_entries(entries: Vec<DirEntry>) -> App {
    let (mut app, effects) = App::new(Path::new("/srv"), Path::new("/home/me"), &config());
    answer_in(&mut app, effects, &Listing::Dir(entries));
    app
}

#[test]
fn attributes_of_the_cursor_in_the_other_panel_and_of_the_directory_on_dotdot() {
    let mut app = listed_entries(vec![entry("file", 0o644, 1)]);
    keys(&mut app, &["ctrl-x", "j", "ctrl-x", "f", "shift-e"]);
    assert_eq!(app.active, Side::Right);
    let text = screen_of(&mut app, 24);
    assert!(
        text.contains(" Attributes ") && text.contains("0644"),
        "{text}"
    );
    assert!(text.contains("Follow symlinks"), "{text}");
    assert!(keys(&mut app, &["alt-f", "enter"]).is_empty());
    assert!(!app.dialogs[0].dialog.checked(0));
    keys(&mut app, &["esc"]);
    assert_eq!(app.active, Side::Left);
    assert!(app.command_status(Action::Attributes).enabled);
    keys(&mut app, &["f9", "alt-f", "alt-t"]);
    let text = screen_of(&mut app, 24);
    assert!(
        text.contains(" Attributes ") && text.contains("0755"),
        "{text}"
    );
    let Effect::Chmod { targets, .. } = one(keys(&mut app, &["space", "enter"])) else {
        panic!("expected chmod");
    };
    assert_eq!(targets.len(), 1);
    assert_eq!(targets[0].path, Path::new("/srv"));
    assert_eq!(targets[0].metadata.kind, FileKind::Dir);
}

#[test]
fn chmod_keeps_the_selection_and_each_mixed_bit_while_the_panel_refreshes() {
    for select in [&["j", "space", "space"], &["j", "v", "j"]] {
        let mut app = listed_entries(vec![
            entry("a", 0o644, 1),
            entry("b", 0o600, 2),
            entry("c", 0o755, 3),
        ]);
        keys(&mut app, select);
        keys(&mut app, &["f", "shift-e"]);
        let text = screen_of(&mut app, 24);
        assert!(text.contains("2 files") && text.contains("mixed"), "{text}");
        let effects = app.reload(&local("/srv"));
        answer(
            &mut app,
            effects,
            &Listing::Dir(vec![entry("other", 0o777, 4)]),
        );
        let Effect::Chmod {
            id,
            targets,
            change,
            ..
        } = one(keys(&mut app, &["j", "j", "space", "enter"]))
        else {
            panic!("expected chmod");
        };
        assert_eq!(targets.len(), 2);
        assert_eq!(targets[0].path, Path::new("/srv/a"));
        assert_eq!(targets[1].path, Path::new("/srv/b"));
        assert_eq!(change.apply(0o644), 0o744);
        assert_eq!(change.apply(0o600), 0o700);
        app.job_event(id, JobEvent::Finished { complete: false });
        assert_eq!(
            listings(&app.take_refreshes()).len(),
            2,
            "refresh even on partial success"
        );
    }
}

fn background_chmod_while_entering_sub() -> (App, u64, Vec<Effect>) {
    let mut app = listed_entries(vec![dir("sub"), entry("a", 0o640, 1)]);
    let Effect::Chmod { id, .. } = one(keys(&mut app, &["end", "f", "shift-e", "space", "enter"]))
    else {
        panic!("expected chmod");
    };
    let effects = keys(&mut app, &["enter", "ctrl-x", "j", "ctrl-x", "enter"]);
    (app, id, effects)
}

#[test]
fn chmod_refreshes_a_second_name_shown_while_the_job_runs_in_the_background() {
    let (mut app, id, effects) = background_chmod_while_entering_sub();
    answer_in(&mut app, effects, &Listing::Dir(vec![entry("b", 0o640, 1)]));
    app.job_event(id, JobEvent::Finished { complete: true });
    assert_eq!(
        listings(&app.take_refreshes()),
        [
            (Side::Left, local("/srv")),
            (Side::Right, local("/srv/sub"))
        ]
    );
}

#[test]
fn background_chmod_waits_for_quick_search_and_an_incoming_listing_of_an_alias() {
    let (mut app, id, entering) = background_chmod_while_entering_sub();
    keys(&mut app, &["/", "a"]);
    assert!(app.panel(Side::Left).searching());
    assert!(
        app.job_event(id, JobEvent::Finished { complete: true })
            .is_empty()
    );
    assert!(app.take_refreshes().is_empty());
    assert!(app.panel(Side::Left).searching());
    answer_in(
        &mut app,
        entering,
        &Listing::Dir(vec![entry("b", 0o640, 1)]),
    );
    assert_eq!(
        listings(&app.take_refreshes()),
        [(Side::Right, local("/srv/sub"))]
    );
    keys(&mut app, &["esc"]);
    assert_eq!(
        listings(&app.take_refreshes()),
        [(Side::Left, local("/srv"))]
    );
}

#[test]
fn failed_navigation_keeps_the_refresh_of_an_alias_in_the_directory_still_shown() {
    for finish_first in [false, true] {
        let (mut app, id, entering) = background_chmod_while_entering_sub();
        let listing = Listing::Dir(vec![dir("locked"), entry("b", 0o640, 1)]);
        answer_in(&mut app, entering, &listing);
        if finish_first {
            app.job_event(id, JobEvent::Finished { complete: true });
            assert_eq!(listings(&app.take_refreshes()).len(), 2);
        }
        let leaving = keys(&mut app, &["ctrl-x", "j", "ctrl-x", "enter"]);
        assert_eq!(
            listings(&leaving),
            [(Side::Right, local("/srv/sub/locked"))]
        );
        if !finish_first {
            app.job_event(id, JobEvent::Finished { complete: true });
            assert_eq!(
                listings(&app.take_refreshes()),
                [(Side::Left, local("/srv"))]
            );
        }
        fail(&mut app, leaving, ListErrorKind::Denied);
        assert_eq!(
            listings(&app.take_refreshes()),
            [(Side::Right, local("/srv/sub"))]
        );
    }
}

#[test]
fn only_the_current_follow_request_can_include_a_target_in_chmod() {
    let mut app = listed_entries(vec![link()]);
    assert!(keys(&mut app, &["j", "f", "shift-e"]).is_empty());
    let text = screen_of(&mut app, 24);
    let target_notice = "▌ i \"shortcut\" points to \"~/target\"";
    assert!(
        text.contains(target_notice) && text.contains("press f t"),
        "{text}"
    );
    let Effect::ReadPermissions { cancel: old, .. } = one(keys(&mut app, &["alt-f"])) else {
        panic!("expected a look at the target");
    };
    let text = screen_of(&mut app, 24);
    assert!(text.contains("▌ i Reading symlink targets"), "{text}");
    assert!(
        text.contains("~/target") && !text.contains("press f t"),
        "{text}"
    );
    assert!(keys(&mut app, &["alt-f"]).is_empty());
    assert!(old.is_cancelled());
    assert!(screen_of(&mut app, 24).contains("Symlink skipped"));
    let Effect::ReadPermissions { id, links, cancel } = one(keys(&mut app, &["alt-f"])) else {
        panic!("expected a fresh look at the target");
    };
    let [(path, original)] = <[_; 1]>::try_from(links).unwrap();
    assert_eq!(path, Path::new("/srv/shortcut"));
    let target = ChmodTarget {
        path,
        metadata: entry("target", 0o640, 4).metadata,
        link: Some(original),
    };
    app.permissions_read(id, vec![Ok(target.clone())], &old);
    assert!(keys(&mut app, &["alt-7", "enter"]).is_empty());
    assert_eq!(app.jobs.len(), 0);
    app.permissions_read(id, vec![Ok(target)], &cancel);
    let text = screen_of(&mut app, 24);
    assert!(
        text.contains("0640") && text.contains(target_notice),
        "{text}"
    );
    assert!(!text.contains("Symlink skipped"), "{text}");
    let Effect::Chmod {
        targets, change, ..
    } = one(keys(&mut app, &["alt-7", "enter"]))
    else {
        panic!("expected chmod of the target");
    };
    assert_eq!(targets.len(), 1);
    assert_eq!(targets[0].link.as_ref(), Some(&link().metadata));
    assert_eq!(targets[0].metadata.inode, Some((1, 4)));
    assert_eq!(change.apply(0o640), 0o740);
}

#[test]
fn turning_follow_off_keeps_explicit_edits_but_excludes_the_target() {
    let mut app = listed_entries(vec![entry("file", 0o600, 1), link()]);
    let effects = keys(&mut app, &["j", "v", "j", "f", "shift-e", "alt-7", "alt-f"]);
    let Effect::ReadPermissions { id, links, cancel } = one(effects) else {
        panic!("expected a look at the target");
    };
    assert!(keys(&mut app, &["enter"]).is_empty());
    assert!(
        app.jobs.is_empty(),
        "wait for the target before applying edits"
    );
    let [(path, original)] = <[_; 1]>::try_from(links).unwrap();
    let target = ChmodTarget {
        path,
        metadata: entry("target", 0o644, 4).metadata,
        link: Some(original),
    };
    app.permissions_read(id, vec![Ok(target)], &cancel);
    let text = screen_of(&mut app, 24);
    assert!(text.contains("mixed"), "{text}");
    assert!(
        !text.contains("Skipping") && !text.contains("Reading symlink"),
        "{text}"
    );
    keys(&mut app, &["alt-f"]);
    let text = screen_of(&mut app, 24);
    assert!(
        text.contains("0700") && text.contains("▌ i Skipping 1 symlink"),
        "{text}"
    );
    let Effect::Chmod {
        targets, change, ..
    } = one(keys(&mut app, &["enter"]))
    else {
        panic!("expected chmod of the file");
    };
    assert_eq!(targets.len(), 1);
    assert_eq!(targets[0].path, Path::new("/srv/file"));
    assert_eq!(change.apply(0o600), 0o700);
}

#[test]
fn clicking_follow_then_closing_the_dialog_cancels_the_lookup() {
    let mut app = listed_entries(vec![link()]);
    keys(&mut app, &["j", "f", "shift-e"]);
    let mut terminal = Terminal::new(TestBackend::new(80, 24)).unwrap();
    terminal
        .draw(|frame| app.render(frame, Instant::now(), &TimeZone::UTC))
        .unwrap();
    let at = crate::tui::mouse::find(terminal.backend().buffer(), "Follow symlinks");
    let Effect::ReadPermissions { cancel, .. } = one(press(&mut app, Press::Click, at.x, at.y))
    else {
        panic!("expected a look at the target");
    };
    keys(&mut app, &["esc"]);
    assert!(cancel.is_cancelled());
    assert!(app.jobs.is_empty());
}

#[test]
fn links_are_left_out_by_default_and_a_failed_lookup_counts_as_skipped() {
    for follow in [false, true] {
        let mut app = listed_entries(vec![entry("a", 0o600, 1), link()]);
        keys(&mut app, &["j", "v", "j", "f", "shift-e"]);
        if follow {
            let Effect::ReadPermissions { id, cancel, .. } = one(keys(&mut app, &["alt-f"])) else {
                panic!("expected the link to be checked");
            };
            app.permissions_read(id, vec![Err("Missing".to_owned().into())], &cancel);
        }
        let text = screen_of(&mut app, 24);
        let notice = if follow {
            "▌ ! Skipping 1 symlink"
        } else {
            "▌ i Skipping 1 symlink"
        };
        assert!(text.contains(notice), "{text}");
        assert_eq!(text.contains("Missing"), follow);
        let text = screen_of(&mut app, 14);
        assert!(text.contains(notice), "{text}");
        let Effect::Chmod { targets, .. } = one(keys(&mut app, &["alt-7", "enter"])) else {
            panic!("expected chmod of the file");
        };
        assert_eq!(targets.len(), 1);
        assert_eq!(targets[0].path, Path::new("/srv/a"));
        assert!(targets[0].link.is_none());
    }
}

#[test]
fn a_notice_counts_skipped_links_apart_from_the_selection() {
    let mut second = link();
    second.name = b"second".to_vec();
    let mut app = listed_entries(vec![link(), second]);
    keys(&mut app, &["j", "v", "j", "f", "shift-e"]);
    let text = screen_of(&mut app, 24);
    assert!(text.contains("▌ i Skipping 2 symlinks"), "{text}");
    assert!(text.contains("║ 2 files"), "{text}");
    assert!(!text.contains("press f t"), "{text}");
}

#[test]
fn the_wheel_reaches_every_exclusion_when_only_one_line_fits_above_permissions() {
    let mut fifo = entry("fifo", 0o600, 7);
    fifo.metadata.kind = FileKind::Fifo;
    let mut app = listed_entries(vec![entry("file", 0o644, 1), fifo, link()]);
    keys(&mut app, &["j", "v", "j", "j", "f", "shift-e"]);
    let top = screen_of(&mut app, 16);
    assert!(top.contains("▌ i Skipping 1 symlink"), "{top}");
    assert_eq!(app.dialogs[0].dialog.bar().unwrap().position(), (3, 1, 0));
    for (wheel, expected) in [
        (Press::WheelDown, "Skipping 1 unsupported entry"),
        (Press::WheelDown, "║ 3 files"),
        (Press::WheelUp, "Skipping 1 unsupported entry"),
        (Press::WheelUp, "▌ i Skipping 1 symlink"),
    ] {
        press(&mut app, wheel, 80, 2);
        let text = screen_of(&mut app, 16);
        assert!(text.contains(expected), "{text}");
    }
}

#[test]
fn a_symlink_and_a_fifo_show_both_exclusion_counts_without_the_single_link_hint() {
    let mut fifo = entry("fifo", 0o600, 7);
    fifo.metadata.kind = FileKind::Fifo;
    let mut app = listed_entries(vec![fifo, link()]);
    keys(&mut app, &["j", "v", "j", "f", "shift-e"]);
    let text = screen_of(&mut app, 24);
    assert!(text.contains("Skipping 1 symlink"), "{text}");
    assert!(text.contains("Skipping 1 unsupported entry"), "{text}");
    assert!(!text.contains("press f t"), "{text}");
    assert!(!app.dialogs[0].dialog.button_enabled(Button::Ok));
}

#[test]
fn f_shift_e_never_connects_to_a_host() {
    let (mut app, connection) = on_a_host();
    for offline in [false, true] {
        if offline {
            app.closed("web", connection, Some("Broken pipe"));
            app.handle(action(Action::Cancel));
        }
        assert!(!app.command_status(Action::Attributes).enabled);
        assert!(keys(&mut app, &["f", "shift-e"]).is_empty());
        assert!(app.dialogs.is_empty());
        assert!(screen(&mut app).contains("only be changed on local files"));
    }
}
