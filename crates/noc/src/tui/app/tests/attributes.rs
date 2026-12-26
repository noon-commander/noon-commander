use super::*;
use crate::tui::machine::Account;
use noc_ops::Ownership;

const LINK_NOTICE: &str = "▌ i Symlink permissions are read-only.";
const LINK_OWNERS: &str = "▌ i 1 symlink: owner and group only";
const OUTSIDE_WARNING: &str = "▌ ! Links can lead outside the selected directories.";

fn entry(name: &str, mode: u32, inode: u64) -> DirEntry {
    let mut entry = file(name, 5);
    entry.metadata.permissions = Some(mode);
    entry.metadata.inode = Some((1, inode));
    entry
}

fn node(kind: FileKind) -> DirEntry {
    let mut node = entry("node", 0o600, 7);
    node.metadata.kind = kind;
    node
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

fn assert_mode(screen: &str, octal: &str, symbolic: &str) {
    let row = screen.lines().find(|row| row.contains("Octal:")).unwrap();
    assert!(row.contains(octal) && row.contains(symbolic), "{row}");
}

#[test]
fn selection_previews_and_edits_permissions_and_ownership_of_special_files() {
    for (kind, symbolic) in [
        (FileKind::BlockDevice, "brw-------"),
        (FileKind::CharDevice, "crw-------"),
        (FileKind::Socket, "srw-------"),
        (FileKind::Fifo, "prw-------"),
    ] {
        let mut app = listed_entries(vec![node(kind)]);
        keys(&mut app, &["j", "f", "shift-e"]);
        let text = screen_of(&mut app, 24);
        assert_mode(&text, "0600", symbolic);
        assert!(!text.contains("Skipping"), "{text}");
        let edit = ["alt-7", "alt-w", "1", "alt-p", "2", "enter"];
        let Effect::CheckOwner { id, input, cancel } = one(keys(&mut app, &edit)) else {
            panic!("expected an owner and group check for {kind:?}");
        };
        assert_eq!(input, ["1", "2"]);
        let expected = Ownership {
            uid: Some(1),
            gid: Some(2),
        };
        let Effect::Chmod {
            targets,
            change: Chmod::Selection(mode),
            owner,
            ..
        } = one(app.owner_checked(id, Ok(expected), &cancel))
        else {
            panic!("expected chmod for {kind:?}");
        };
        assert_eq!(targets.len(), 1);
        assert_eq!(targets[0].metadata.kind, kind);
        assert_eq!(mode.apply(0o600), 0o700);
        assert_eq!(owner, expected);
    }
}

#[test]
fn recursive_uses_the_files_mask_for_a_mixed_selection_and_a_followed_socket() {
    let mut app = listed_entries(vec![
        dir("sub"),
        entry("file", 0o644, 1),
        node(FileKind::Fifo),
        link(),
    ]);
    keys(&mut app, &["j", "v", "j", "j", "j", "f", "shift-e"]);
    let text = screen_of(&mut app, 24);
    assert_mode(&text, "mixed", "*rw**-**-*");
    assert!(text.contains(LINK_OWNERS), "{text}");
    assert!(!text.contains("Skipping"), "{text}");
    let Effect::ReadPermissions { id, links, cancel } = one(keys(&mut app, &["alt-r", "alt-f"]))
    else {
        panic!("expected a target lookup");
    };
    let [(path, link)] = <[_; 1]>::try_from(links).unwrap();
    let mut metadata = entry("target", 0o640, 4).metadata;
    metadata.kind = FileKind::Socket;
    let target = ChmodTarget {
        path,
        metadata,
        link: Some(link),
        resolved: Some("/home/me/target".into()),
    };
    app.permissions_read(id, vec![Ok(target)], &cancel);
    let Effect::Chmod {
        targets,
        change: Chmod::Recursive(modes),
        ..
    } = one(keys(&mut app, &["alt-7", "enter"]))
    else {
        panic!("expected recursive chmod");
    };
    assert_eq!(targets.len(), 4);
    assert_eq!(targets[0].metadata.kind, FileKind::Dir);
    assert_eq!(targets[1].metadata.kind, FileKind::File);
    assert_eq!(targets[2].metadata.kind, FileKind::Fifo);
    assert_eq!(targets[3].metadata.kind, FileKind::Socket);
    assert!(targets[3].link.is_some());
    assert_eq!(modes.files.mask, 0o100);
    assert_eq!(modes.directories.mask, 0);
    assert!(modes.follow_symlinks && !modes.cross_filesystems);
}

#[test]
fn owner_and_group_hints_include_links_and_only_the_typed_attribute_is_applied() {
    let mut file = entry("a", 0o600, 1);
    file.metadata.uid = Some(501);
    file.metadata.gid = Some(20);
    let mut shortcut = link();
    shortcut.metadata.uid = Some(502);
    shortcut.metadata.gid = Some(20);
    let mut app = listed_entries(vec![file, shortcut]);
    app.panel_mut(app.active)
        .owners
        .groups
        .insert(20, "staff".to_owned());
    keys(&mut app, &["j", "space", "space", "f", "shift-e"]);
    let text = screen_of(&mut app, 24);
    assert!(
        text.contains("mixed") && text.contains("staff (20)"),
        "{text}"
    );
    assert_mode(&text, "0600", "-rw-------");
    let Effect::CheckOwner { id, input, cancel } =
        one(keys(&mut app, &["alt-7", "alt-w", "0", "enter"]))
    else {
        panic!("expected an owner check");
    };
    assert_eq!(input, ["0", ""]);
    assert!(app.jobs.is_empty());
    assert!(!app.dialogs[0].dialog.button_enabled(Button::Ok));
    assert!(keys(&mut app, &["alt-o", "enter"]).is_empty());
    let expected = Ownership {
        uid: Some(0),
        gid: None,
    };
    let Effect::Chmod {
        targets,
        change: Chmod::Selection(mode),
        owner,
        ..
    } = one(app.owner_checked(id, Ok(expected), &cancel))
    else {
        panic!("expected one job for the selection");
    };
    assert_eq!(owner, expected);
    assert_eq!(mode.mask, 0o100);
    assert_eq!(targets.len(), 2);
    assert_eq!(targets[1].metadata.kind, FileKind::Symlink);
    assert!(targets[1].link.is_none() && targets[1].resolved.is_none());
}

#[test]
fn an_owner_check_is_cancelled_by_an_edit_a_tab_switch_or_closing_the_dialog() {
    let mut app = listed_entries(vec![dir("tree")]);
    keys(&mut app, &["j", "f", "shift-e", "alt-p", "a"]);
    for edit in ["paste", "alt-1", "alt-r", "alt-m", "alt-f", "esc"] {
        let Effect::CheckOwner { id, cancel, .. } = one(keys(&mut app, &["enter"])) else {
            panic!("expected owner check before {edit}");
        };
        match edit {
            "paste" => assert!(app.paste("bc").is_empty()),
            "alt-r" => {
                keys(&mut app, &[edit]);
                assert!(!app.dialogs[0].dialog.button_enabled(Button::Ok));
                keys(&mut app, &["alt-w", "1", "alt-d"]);
            }
            _ => assert!(keys(&mut app, &[edit]).is_empty()),
        }
        assert!(cancel.is_cancelled(), "{edit}");
        let owner = Ownership {
            uid: None,
            gid: Some(20),
        };
        assert!(app.owner_checked(id, Ok(owner), &cancel).is_empty());
        assert!(app.jobs.is_empty());
    }
    assert!(app.dialogs.is_empty());
}

#[test]
fn a_failed_lookup_keeps_the_recursive_edits_and_focuses_the_unknown_group() {
    let mut app = listed_entries(vec![dir("tree")]);
    let open = [
        "j", "f", "shift-e", "alt-w", "5", "alt-r", "alt-p", "a", "alt-1",
    ];
    assert!(keys(&mut app, &open).is_empty());
    let Effect::CheckOwner { id, input, cancel } = one(keys(&mut app, &["enter"])) else {
        panic!("expected group check");
    };
    assert_eq!(input, ["", "a"]);
    let error = (Account::Group, fl!("permissions-unknown-group"));
    assert!(app.owner_checked(id, Err(error), &cancel).is_empty());
    assert!(app.jobs.is_empty());
    assert!(screen_of(&mut app, 24).contains("Unknown group"));
    let Effect::CheckOwner { id, input, cancel } = one(keys(&mut app, &["b", "enter"])) else {
        panic!("expected the corrected group");
    };
    assert_eq!(input, ["", "ab"]);
    let expected = Ownership {
        uid: None,
        gid: Some(20),
    };
    let Effect::Chmod {
        change: Chmod::Recursive(modes),
        owner,
        ..
    } = one(app.owner_checked(id, Ok(expected), &cancel))
    else {
        panic!("expected recursive ownership and file permissions");
    };
    assert_eq!(owner, expected);
    assert_eq!(modes.files.mask, 0o400);
    assert_eq!(modes.directories.mask, 0);
    assert!(!modes.follow_symlinks && !modes.cross_filesystems);
}

#[test]
fn ownership_without_a_mode_change_can_target_the_link_or_only_its_destination() {
    for follow in [false, true] {
        let mut shortcut = link();
        shortcut.metadata.uid = Some(50001);
        let mut app = listed_entries(vec![shortcut]);
        keys(&mut app, &["j", "f", "shift-e"]);
        assert!(screen_of(&mut app, 24).contains("50001"));
        keys(&mut app, &["alt-p", "2", "0"]);
        if follow {
            let Effect::ReadPermissions { id, links, cancel } = one(keys(&mut app, &["alt-f"]))
            else {
                panic!("expected a target lookup");
            };
            assert!(!app.dialogs[0].dialog.button_enabled(Button::Ok));
            let [(path, link)] = <[_; 1]>::try_from(links).unwrap();
            let mut metadata = entry("dest", 0o600, 42).metadata;
            metadata.uid = Some(50002);
            let target = ChmodTarget {
                path,
                metadata,
                link: Some(link),
                resolved: Some("/home/me/target".into()),
            };
            app.permissions_read(id, vec![Ok(target)], &cancel);
            assert!(screen_of(&mut app, 24).contains("50002"));
        }
        let Effect::CheckOwner { id, input, cancel } = one(keys(&mut app, &["enter"])) else {
            panic!("expected a group check");
        };
        assert_eq!(input, ["", "20"]);
        let owner = Ownership {
            uid: None,
            gid: Some(20),
        };
        let Effect::Chmod {
            targets,
            change: Chmod::Selection(mode),
            ..
        } = one(app.owner_checked(id, Ok(owner), &cancel))
        else {
            panic!("expected group only");
        };
        assert_eq!(mode.mask, 0);
        assert_eq!(targets.len(), 1);
        assert_eq!(targets[0].link.is_some(), follow);
        assert_eq!(targets[0].metadata.kind == FileKind::Symlink, !follow);
    }
}

#[test]
fn recursive_starts_only_after_ok_and_refreshes_descendant_aliases_even_on_abort() {
    let mut app = listed_entries(vec![dir("sub"), entry("alias", 0o600, 42)]);
    let open = ["j", "f", "shift-e", "alt-1", "g", "t", "enter"];
    assert!(keys(&mut app, &open).is_empty());
    assert!(app.jobs.is_empty());
    let text = screen_of(&mut app, 24);
    for part in ["Files", "Directories", "keep", "[✓] One file system"] {
        assert!(text.contains(part), "{text}");
    }
    assert_eq!(text.matches(" ********* ").count(), 2, "{text}");
    let edit = [
        "alt-c",
        "6",
        "4",
        "4",
        "ctrl-pageup",
        "ctrl-pagedown",
        "alt-d",
        "alt-8",
    ];
    assert!(keys(&mut app, &edit).is_empty());
    let Effect::Chmod {
        id,
        targets,
        change: Chmod::Recursive(modes),
        ..
    } = one(keys(&mut app, &["enter"]))
    else {
        panic!("expected recursive chmod")
    };
    assert_eq!(targets.len(), 1);
    assert_eq!(targets[0].path, Path::new("/srv/sub"));
    assert_eq!(modes.files.apply(0o2755), 0o2644);
    assert_eq!(modes.directories.mask, 0o010);
    assert!(!modes.cross_filesystems);
    assert!(!modes.follow_symlinks);
    assert!(keys(&mut app, &["enter"]).is_empty());
    let text = screen_of(&mut app, 24);
    assert!(
        text.contains(" 1 job ") && !text.contains("1 job 0.0%"),
        "{text}"
    );
    let effects = keys(&mut app, &["ctrl-x", "j", "ctrl-x", "enter"]);
    answer_in(
        &mut app,
        effects,
        &Listing::Dir(vec![entry("nested", 0o600, 42)]),
    );
    app.job_event(id, JobEvent::Permissions([(1, 42)].into()));
    app.job_event(id, JobEvent::Finished { complete: false });
    assert_eq!(
        listings(&app.take_refreshes()),
        [
            (Side::Left, local("/srv")),
            (Side::Right, local("/srv/sub")),
        ]
    );
}

#[test]
fn following_links_in_a_directory_does_no_work_before_an_edit_and_ok() {
    let mut app = listed_entries(vec![dir("sub")]);
    let open = ["j", "f", "shift-e", "alt-r", "alt-f", "enter"];
    assert!(keys(&mut app, &open).is_empty());
    assert!(app.dialogs[0].dialog.wait().is_none());
    assert!(screen_of(&mut app, 24).contains(OUTSIDE_WARNING));
    let edit = ["alt-d", "alt-7", "alt-m", "alt-f", "alt-f"];
    assert!(keys(&mut app, &edit).is_empty());
    assert!(keys(&mut app, &["alt-e", "alt-r"]).is_empty());
    assert!(app.jobs.is_empty());
    let Effect::Chmod {
        targets,
        change: Chmod::Recursive(modes),
        ..
    } = one(keys(&mut app, &["enter"]))
    else {
        panic!("expected recursive chmod")
    };
    assert_eq!(targets.len(), 1);
    assert_eq!(targets[0].path, Path::new("/srv/sub"));
    assert_eq!(modes.directories.mask, 0o100);
    assert_eq!(modes.files.mask, 0);
    assert!(modes.follow_symlinks);
    assert!(modes.cross_filesystems);
}

#[test]
fn follow_is_opt_in_on_each_tab_and_a_late_target_cannot_enable_recursion() {
    let mut app = listed_entries(vec![link()]);
    let Effect::ReadPermissions { cancel, .. } =
        one(keys(&mut app, &["j", "f", "shift-e", "alt-f"]))
    else {
        panic!("read link")
    };
    assert!(keys(&mut app, &["alt-r", "alt-7", "enter"]).is_empty());
    assert!(cancel.is_cancelled());
    assert!(!app.dialogs[0].dialog.checked(0));
    let Effect::ReadPermissions { id, links, cancel } = one(keys(&mut app, &["alt-f"])) else {
        panic!("expected opt-in lookup");
    };
    let [(path, link)] = <[_; 1]>::try_from(links).unwrap();
    let target = ChmodTarget {
        path,
        metadata: dir("target").metadata,
        link: Some(link),
        resolved: Some("/home/me/target".into()),
    };
    assert!(keys(&mut app, &["alt-7", "enter"]).is_empty());
    assert!(!screen_of(&mut app, 24).contains(OUTSIDE_WARNING));
    app.permissions_read(id, vec![Ok(target)], &cancel);
    assert!(screen_of(&mut app, 24).contains(OUTSIDE_WARNING));
    assert!(!app.dialogs[0].dialog.button_enabled(Button::Ok));
    let Effect::Chmod {
        targets,
        change: Chmod::Recursive(modes),
        ..
    } = one(keys(&mut app, &["alt-d", "alt-g", "enter"]))
    else {
        panic!("expected chmod")
    };
    assert!(targets[0].link.is_some());
    assert!(modes.follow_symlinks);
    assert!(!modes.cross_filesystems);
    assert_eq!(modes.files.mask, 0);
    assert_eq!(modes.directories.mask, 0o2000);
}

#[test]
fn both_tabs_share_a_link_lookup_and_its_error_but_only_recursive_warns_about_the_tree() {
    let mut app = listed_entries(vec![dir("sub"), link()]);
    let open = ["j", "v", "j", "f", "shift-e", "alt-7", "alt-f"];
    let Effect::ReadPermissions { cancel: old, .. } = one(keys(&mut app, &open)) else {
        panic!("expected a look at the selected link")
    };
    let Effect::ReadPermissions { id, links, cancel } =
        one(keys(&mut app, &["alt-r", "alt-d", "alt-4", "alt-f"]))
    else {
        panic!("expected a fresh lookup on Recursive")
    };
    assert!(old.is_cancelled());
    assert_eq!(links.len(), 1);
    assert_eq!(links[0].0, Path::new("/srv/shortcut"));
    assert!(screen_of(&mut app, 24).contains(OUTSIDE_WARNING));
    assert!(keys(&mut app, &["alt-e", "enter"]).is_empty());
    assert!(!cancel.is_cancelled());
    assert!(app.dialogs[0].dialog.wait().is_some());
    assert!(!screen_of(&mut app, 24).contains(OUTSIDE_WARNING));

    app.permissions_read(id, vec![Err("Missing".to_owned().into())], &cancel);
    assert_eq!(app.dialogs[0].dialog.text(), "0655");
    for tab in ["alt-r", "alt-e", "alt-r"] {
        assert!(keys(&mut app, &[tab]).is_empty());
        let text = screen_of(&mut app, 30);
        assert!(text.contains("▌ ! Skipping 1 symlink: Missing"), "{text}");
        assert_eq!(text.contains(OUTSIDE_WARNING), tab == "alt-r", "{text}");
    }
    let Some(Chmod::Recursive(modes)) = app.dialogs[0].dialog.chmod() else {
        panic!("expected the directory edit")
    };
    assert_eq!(modes.directories.mask, 0o200);
    assert!(modes.follow_symlinks);
}

#[test]
fn switching_away_from_a_pending_lookup_focuses_the_first_editable_permission() {
    let mut app = listed_entries(vec![entry("file", 0o600, 1), link()]);
    let Effect::ReadPermissions { cancel, .. } =
        one(keys(&mut app, &["j", "v", "j", "f", "shift-e", "alt-f"]))
    else {
        panic!("expected a look at the target");
    };
    assert!(keys(&mut app, &["alt-r", "space"]).is_empty());
    assert!(cancel.is_cancelled());
    let Effect::Chmod {
        targets,
        change: Chmod::Recursive(modes),
        ..
    } = one(keys(&mut app, &["enter"]))
    else {
        panic!("expected chmod of the file");
    };
    assert_eq!(targets.len(), 1);
    assert_eq!(targets[0].path, Path::new("/srv/file"));
    assert_eq!(modes.files.mask, 0o400);
    assert!(!modes.follow_symlinks);
}

#[test]
fn a_recursive_failure_on_the_only_file_offers_no_skip_or_later_decision() {
    let mut app = listed_entries(vec![entry("file", 0o600, 1)]);
    let Effect::Chmod { id, .. } = one(keys(
        &mut app,
        &["j", "f", "shift-e", "alt-r", "alt-7", "enter"],
    )) else {
        panic!("expected chmod of the file");
    };
    let path = local("/srv/file");
    app.job_event(
        id,
        report(
            path.clone(),
            Counts {
                total: 1,
                ..Counts::default()
            },
        ),
    );
    let (reply, _answer) = oneshot::channel();
    app.job_event(
        id,
        JobEvent::Failed {
            at: Instant::now(),
            path,
            step: Step::SetAttributes,
            reason: fl!("error-changed").into(),
            retry: false,
            reply,
        },
    );
    let text = screen_of(&mut app, 24);
    assert!(text.contains("Abort job"), "{text}");
    assert!(
        !text.contains("Skip") && !text.contains("The rest:"),
        "{text}"
    );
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
            change: Chmod::Selection(change),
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
    assert!(!app.dialogs[0].dialog.checked(0));
    assert!(app.dialogs[0].dialog.wait().is_none());
    let text = screen_of(&mut app, 24);
    let name = "║ shortcut -> ~/target";
    assert!(text.contains(" Attributes "), "{text}");
    assert!(text.contains(name), "{text}");
    assert_mode(&text, "0777", "lrwxrwxrwx");
    assert!(text.contains(LINK_NOTICE), "{text}");
    assert!(keys(&mut app, &["alt-7", "alt-c", "alt-o", "enter"]).is_empty());
    assert!(app.jobs.is_empty());
    let Effect::ReadPermissions { cancel: old, .. } = one(keys(&mut app, &["alt-f"])) else {
        panic!("expected a look at the target on checking Follow");
    };
    assert!(app.dialogs[0].dialog.checked(0));
    assert!(app.dialogs[0].dialog.wait().is_some());
    let text = screen_of(&mut app, 24);
    assert!(text.contains(" Attributes "), "{text}");
    assert!(text.contains(name) && !text.contains("▌ i"), "{text}");
    assert!(keys(&mut app, &["alt-f"]).is_empty());
    assert!(old.is_cancelled());
    assert!(app.dialogs[0].dialog.wait().is_none());
    let text = screen_of(&mut app, 24);
    assert!(text.contains(LINK_NOTICE), "{text}");
    assert_mode(&text, "0777", "lrwxrwxrwx");
    let Effect::ReadPermissions { id, links, cancel } = one(keys(&mut app, &["alt-f"])) else {
        panic!("expected a fresh look at the target");
    };
    let [(path, original)] = <[_; 1]>::try_from(links).unwrap();
    assert_eq!(path, Path::new("/srv/shortcut"));
    let target = ChmodTarget {
        path,
        metadata: entry("target", 0o640, 4).metadata,
        link: Some(original),
        resolved: Some("/home/me/target".into()),
    };
    app.permissions_read(id, vec![Ok(target.clone())], &old);
    assert!(app.dialogs[0].dialog.wait().is_some());
    assert!(keys(&mut app, &["alt-7", "enter"]).is_empty());
    assert_eq!(app.jobs.len(), 0);
    app.permissions_read(id, vec![Ok(target)], &cancel);
    assert!(app.dialogs[0].dialog.wait().is_none());
    let text = screen_of(&mut app, 24);
    assert!(text.contains("0640") && text.contains(name), "{text}");
    assert!(
        text.contains(" Attributes ") && !text.contains("▌ i"),
        "{text}"
    );
    let Effect::Chmod {
        targets,
        change: Chmod::Selection(change),
        ..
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
fn unavailable_link_permissions_warn_without_reading_the_target() {
    let mut unknown = link();
    unknown.metadata.permissions = None;
    unknown.metadata.inode = None;
    let mut app = listed_entries(vec![unknown]);
    assert!(keys(&mut app, &["j", "f", "shift-e"]).is_empty());
    let text = screen_of(&mut app, 24);
    let (_, below) = text.split_once("║ shortcut -> ~/target").unwrap();
    let warning = "▌ ! Cannot read the symlink's permissions";
    assert!(below.contains(warning), "{text}");
    assert!(!text.contains(LINK_NOTICE), "{text}");
    assert!(!app.dialogs[0].dialog.button_enabled(Button::Ok));
    let Effect::ReadPermissions { cancel, .. } = one(keys(&mut app, &["alt-f"])) else {
        panic!("expected a look at the target");
    };
    assert!(!screen_of(&mut app, 24).contains(warning));
    assert!(keys(&mut app, &["alt-f"]).is_empty());
    assert!(cancel.is_cancelled());
    assert!(screen_of(&mut app, 24).contains(warning));
}

#[test]
fn a_mixed_selection_warns_about_unreadable_links_and_only_counts_editable_ones() {
    let mut unknown = link();
    unknown.name = b"unreadable".to_vec();
    unknown.metadata.permissions = None;
    unknown.metadata.inode = None;
    let mut app = listed_entries(vec![entry("file", 0o600, 1), link(), unknown]);
    keys(&mut app, &["j", "v", "j", "j", "f", "shift-e"]);
    let text = screen_of(&mut app, 24);
    assert!(text.contains("Skipping 1 symlink: Cannot read"), "{text}");
    assert!(text.contains(LINK_OWNERS), "{text}");
    let Effect::CheckOwner { id, cancel, .. } = one(keys(&mut app, &["alt-p", "2", "0", "enter"]))
    else {
        panic!("expected a group check");
    };
    let owner = Ownership {
        uid: None,
        gid: Some(20),
    };
    let Effect::Chmod { targets, .. } = one(app.owner_checked(id, Ok(owner), &cancel)) else {
        panic!("expected a group change");
    };
    assert_eq!(targets.len(), 2);
    assert_eq!(targets[1].path, Path::new("/srv/shortcut"));
}

#[test]
fn a_missing_target_leaves_the_link_itself_available_for_inspection() {
    let mut broken = link();
    broken.link_target = Some(b"../missing".to_vec());
    broken.metadata.permissions = Some(0o654);
    let mut app = listed_entries(vec![broken]);
    assert!(keys(&mut app, &["j", "f", "shift-e"]).is_empty());
    let text = screen_of(&mut app, 24);
    assert_mode(&text, "0654", "lrw-r-xr--");
    assert!(text.contains(LINK_NOTICE) && !text.contains('✗'), "{text}");
    let Effect::ReadPermissions { id, cancel, .. } = one(keys(&mut app, &["alt-f"])) else {
        panic!("expected a look at the target");
    };
    app.permissions_read(id, vec![Err("Missing".to_owned().into())], &cancel);
    let text = screen_of(&mut app, 24);
    let (_, below) = text.split_once("║ shortcut -> ../missing").unwrap();
    assert!(below.contains("▌ ✗ Missing"), "{text}");
    assert!(
        !text.contains("0654") && !text.contains(LINK_NOTICE),
        "{text}"
    );
    assert!(keys(&mut app, &["alt-1", "enter", "alt-f"]).is_empty());
    let text = screen_of(&mut app, 24);
    assert_mode(&text, "0654", "lrw-r-xr--");
    assert!(
        text.contains(LINK_NOTICE) && !text.contains("Missing"),
        "{text}"
    );
    assert!(!app.dialogs[0].dialog.button_enabled(Button::Ok));
}

#[test]
fn turning_follow_off_keeps_explicit_edits_but_excludes_the_target() {
    let mut app = listed_entries(vec![entry("file", 0o600, 1), link()]);
    assert!(keys(&mut app, &["j", "v", "j", "f", "shift-e"]).is_empty());
    let text = screen_of(&mut app, 24);
    assert!(
        text.contains("0600") && text.contains(LINK_OWNERS),
        "{text}"
    );
    let Effect::ReadPermissions { id, links, cancel } = one(keys(&mut app, &["alt-f"])) else {
        panic!("expected a look at the target");
    };
    assert!(keys(&mut app, &["alt-7", "enter"]).is_empty());
    assert!(
        app.jobs.is_empty(),
        "wait for the target before applying edits"
    );
    let [(path, original)] = <[_; 1]>::try_from(links).unwrap();
    let target = ChmodTarget {
        path,
        metadata: entry("target", 0o644, 4).metadata,
        link: Some(original),
        resolved: Some("/home/me/target".into()),
    };
    app.permissions_read(id, vec![Ok(target)], &cancel);
    let text = screen_of(&mut app, 24);
    assert!(text.contains("mixed"), "{text}");
    assert!(text.contains("▌ i Following 1 symlink"), "{text}");
    keys(&mut app, &["alt-7", "alt-f"]);
    let text = screen_of(&mut app, 24);
    assert!(
        text.contains("0700") && text.contains(LINK_OWNERS),
        "{text}"
    );
    let Effect::Chmod {
        targets,
        change: Chmod::Selection(change),
        ..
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
    assert!(keys(&mut app, &["j", "f", "shift-e"]).is_empty());
    let mut terminal = Terminal::new(TestBackend::new(80, 24)).unwrap();
    terminal
        .draw(|frame| app.render(frame, Instant::now(), &TimeZone::UTC))
        .unwrap();
    let buffer = terminal.backend().buffer();
    let hint = crate::tui::mouse::find(buffer, "Symlink permissions");
    assert!(press(&mut app, Press::Click, hint.x, hint.y).is_empty());
    assert!(!app.dialogs[0].dialog.checked(0));
    let at = crate::tui::mouse::find(buffer, "[ ] Follow symlinks");
    let Effect::ReadPermissions { cancel, .. } = one(press(&mut app, Press::Click, at.x, at.y))
    else {
        panic!("expected a look at the target");
    };
    keys(&mut app, &["esc"]);
    assert!(cancel.is_cancelled());
    assert!(app.jobs.is_empty());
    assert!(keys(&mut app, &["f", "shift-e"]).is_empty());
    assert!(!app.dialogs[0].dialog.checked(0));
}

#[test]
fn a_mode_change_alone_skips_unchecked_and_unresolved_links() {
    for follow in [false, true] {
        let mut app = listed_entries(vec![entry("a", 0o600, 1), link()]);
        assert!(keys(&mut app, &["j", "space", "space", "f", "shift-e"]).is_empty());
        if follow {
            let Effect::ReadPermissions { id, cancel, .. } = one(keys(&mut app, &["alt-f"])) else {
                panic!("expected the link to be checked");
            };
            app.permissions_read(id, vec![Err("Missing".to_owned().into())], &cancel);
        }
        let notice = if follow {
            "▌ ! Skipping 1 symlink: Missing"
        } else {
            LINK_OWNERS
        };
        let text = screen_of(&mut app, 24);
        let (_, below) = text.split_once("║ 2 files").unwrap();
        assert!(below.contains(notice), "{text}");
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
fn a_group_counts_links_followed_and_skipped_apart_from_the_selection() {
    let mut second = link();
    second.name = b"second".to_vec();
    let mut app = listed_entries(vec![link(), second]);
    assert!(keys(&mut app, &["j", "v", "j", "f", "shift-e"]).is_empty());
    assert!(screen_of(&mut app, 24).contains("▌ i 2 symlinks: owner and group only"));
    assert!(!app.dialogs[0].dialog.button_enabled(Button::Ok));
    let Effect::ReadPermissions { id, links, cancel } = one(keys(&mut app, &["alt-f"])) else {
        panic!("expected both links to be checked");
    };
    assert_eq!(links.len(), 2);
    let target = ChmodTarget {
        path: links[0].0.clone(),
        metadata: entry("target", 0o640, 4).metadata,
        link: Some(links[0].1.clone()),
        resolved: Some("/home/me/target".into()),
    };
    app.permissions_read(
        id,
        vec![Ok(target), Err("Missing".to_owned().into())],
        &cancel,
    );
    let text = screen_of(&mut app, 24);
    assert!(text.contains("▌ ! Skipping 1 symlink: Missing"), "{text}");
    assert!(text.contains("▌ i Following 1 symlink"), "{text}");
    assert!(text.contains("0640"), "{text}");
    keys(&mut app, &["alt-7", "alt-f"]);
    let text = screen_of(&mut app, 24);
    assert!(
        text.contains("▌ i 2 symlinks: owner and group only"),
        "{text}"
    );
    assert!(text.contains("║ 2 files"), "{text}");
    assert!(
        !text.contains("Missing") && !text.contains("0740"),
        "{text}"
    );
    assert!(!app.dialogs[0].dialog.button_enabled(Button::Ok));
    assert!(keys(&mut app, &["enter"]).is_empty());
}

#[test]
fn the_wheel_reaches_every_exclusion_when_only_one_line_fits_above_permissions() {
    let mut app = listed_entries(vec![
        entry("file", 0o644, 1),
        node(FileKind::Unknown),
        link(),
    ]);
    keys(&mut app, &["j", "v", "j", "j", "f", "shift-e"]);
    let top = screen_of(&mut app, 14);
    assert!(top.contains(LINK_OWNERS), "{top}");
    assert_eq!(app.dialogs[0].dialog.bar().unwrap().position(), (3, 1, 1));
    for (wheel, expected) in [
        (Press::WheelUp, "║ 3 files"),
        (Press::WheelDown, LINK_OWNERS),
        (Press::WheelDown, "▌ ! Skipping 1 unsupported entry"),
        (Press::WheelUp, LINK_OWNERS),
    ] {
        press(&mut app, wheel, 80, 2);
        let text = screen_of(&mut app, 14);
        assert!(text.contains(expected), "{text}");
    }
}

#[test]
fn an_unsupported_entry_has_a_warning_below_its_name_even_without_links() {
    let mut unreadable = node(FileKind::Socket);
    unreadable.metadata.permissions = None;
    for unsupported in [node(FileKind::Unknown), unreadable] {
        let mut app = listed_entries(vec![unsupported]);
        assert!(keys(&mut app, &["j", "f", "shift-e"]).is_empty());
        let text = screen_of(&mut app, 24);
        let (_, below) = text.split_once("║ node ").unwrap();
        assert!(below.contains("▌ ! Skipping 1 unsupported entry"), "{text}");
        assert!(!app.dialogs[0].dialog.button_enabled(Button::Ok));
        assert!(keys(&mut app, &["alt-f"]).is_empty());
        assert!(!app.dialogs[0].dialog.checked(0));
    }
}

#[test]
fn a_symlink_and_an_unknown_entry_explain_which_attributes_are_editable() {
    let mut app = listed_entries(vec![node(FileKind::Unknown), link()]);
    keys(&mut app, &["j", "v", "j", "f", "shift-e"]);
    let text = screen_of(&mut app, 24);
    assert!(text.contains(LINK_OWNERS), "{text}");
    assert!(text.contains("▌ ! Skipping 1 unsupported entry"), "{text}");
    assert!(!text.contains(LINK_NOTICE), "{text}");
    assert!(!app.dialogs[0].dialog.button_enabled(Button::Ok));
    let Effect::ReadPermissions { id, cancel, .. } = one(keys(&mut app, &["alt-f"])) else {
        panic!("expected a look at the target");
    };
    assert!(screen_of(&mut app, 24).contains("▌ ! Skipping 1 unsupported entry"));
    app.permissions_read(id, vec![Err("Missing".to_owned().into())], &cancel);
    let text = screen_of(&mut app, 24);
    assert!(text.contains("▌ ! Skipping 1 symlink: Missing"), "{text}");
    assert!(text.contains("▌ ! Skipping 1 unsupported entry"), "{text}");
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
        assert!(screen(&mut app).contains("only be changed on local entries"));
    }
}
