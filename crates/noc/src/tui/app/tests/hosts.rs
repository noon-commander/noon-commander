use std::assert_matches;

use super::*;

#[test]
fn replies_reach_their_own_panel() {
    let mut app = loaded();
    app.handle(action(Action::Down));
    let Effect::List {
        panel: PanelId { side, .. },
        request,
        ..
    } = one(app.handle(action(Action::Enter)))
    else {
        panic!("expected a listing");
    };
    let reply = |listing| {
        let location = request.location.clone();
        Ok(Listed {
            location,
            listing,
            this: None,
            space: None,
            owners: Names::default(),
        })
    };
    app.listed(
        app.shown(side.other()),
        request.generation,
        reply(Listing::Dir(Vec::new())),
    );
    app.listed(
        app.shown(side),
        request.generation,
        reply(Listing::Dir(vec![dir("deeper")])),
    );
    let mut terminal = Terminal::new(TestBackend::new(60, 8)).unwrap();
    terminal
        .draw(|frame| app.render(frame, Instant::now(), &TimeZone::UTC))
        .unwrap();
    insta::assert_snapshot!(terminal.backend());
}

#[test]
fn a_host_connects_once_and_then_lists_for_every_panel_that_waits() {
    let mut app = at_slash();
    let Effect::Connect {
        host, connection, ..
    } = one(enter_host(&mut app, Side::Left, 1))
    else {
        panic!("expected a connection");
    };
    assert_eq!(host, "web");
    assert!(
        enter_host(&mut app, Side::Right, 1).is_empty(),
        "already on its way"
    );
    let text = screen(&mut app);
    assert_eq!(text.matches("╔ … web ═").count(), 2, "{text}");

    let (handle, _requests) = HostHandle::channel();
    let effects = app.connected("web", connection, handle);
    let sides: Vec<_> = effects
        .iter()
        .map(|effect| match effect {
            Effect::List {
                panel: PanelId { side, .. },
                request,
                host: Some(_),
            } => {
                assert_eq!(request.location, remote("web", ""));
                *side
            }
            other => panic!("unexpected {other:?}"),
        })
        .collect();
    assert_eq!(sides, Side::BOTH);
    assert!(!screen(&mut app).contains("Connecting"));

    // A connected host lists at once.
    let effects = enter_host(&mut app, Side::Left, 1);
    assert_matches!(&effects[..], [Effect::List { host: Some(_), .. }]);
}

fn with_host(app: &mut App, name: &str, host: SftpHost) {
    let mut hosts = Hosts::default();
    hosts.hosts.insert(name.to_owned(), HostConfig::Sftp(host));
    app.set_hosts(Arc::new(hosts));
}

#[test]
fn opening_a_host_sends_the_other_panel_to_its_other_dir_once() {
    let mut app = at_slash();
    let site = SftpHost {
        other_dir: Some("~/site".to_owned()),
        ..SftpHost::default()
    };
    with_host(&mut app, "web", site);
    let effects = enter_host(&mut app, Side::Left, 1);
    let [
        Effect::Connect { connection, .. },
        Effect::List {
            panel: PanelId {
                side: Side::Right, ..
            },
            request,
            host: None,
        },
    ] = &effects[..]
    else {
        panic!("expected a connection and the other directory, got {effects:?}");
    };
    assert_eq!(request.location, local("/home/me/site"));
    let request = connect_web(&mut app, Side::Left, *connection, "/home/web");
    assert_eq!(request.location, remote("web", ""));
    assert_eq!(
        app.panel(Side::Right).pending_request().map(|r| r.location),
        Some(local("/home/me/site")),
        "connecting did not send it again"
    );

    // Other hosts leave the other panel alone.
    let effects = enter_host(&mut app, Side::Right, 2);
    assert_matches!(&effects[..], [Effect::Connect { .. }], "{effects:?}");
}

#[test]
fn bang_runs_a_command_on_the_host_of_the_panel() {
    let mut app = at_slash();
    let words = |words: &[&str]| {
        noc_config::Run::try_from(
            words
                .iter()
                .map(|&word| word.to_owned())
                .collect::<Vec<_>>(),
        )
        .unwrap()
    };
    let site = SftpHost {
        run: Some(words(&["$SHELL", "-c"])),
        ..SftpHost::default()
    };
    with_host(&mut app, "web", site);
    app.config.shell.run = words(&["/bin/zsh", "-ic"]);
    let Effect::Connect { connection, .. } = one(enter_host(&mut app, Side::Left, 1)) else {
        panic!("expected a connection");
    };
    connect_web(&mut app, Side::Left, connection, "/var/www");
    app.handle(action(Action::Shell));
    type_text(&mut app, "ls");
    let text = screen_of(&mut app, 10);
    assert!(text.contains("web:/var/www $ ls"), "{text}");
    app.handle(action(Action::Confirm));
    let Some(Run {
        place: Place::Remote { dir, .. },
        shell,
        command,
        ..
    }) = app.take_run()
    else {
        panic!("expected a remote command");
    };
    assert_eq!((dir.as_bytes(), command.as_str()), (&b"/var/www"[..], "ls"));
    assert_eq!(shell, words(&["$SHELL", "-c"]), "the host's own");
    let effects = app.ran(Ok(()));
    assert!(
        effects.iter().any(|effect| matches!(
            effect,
            Effect::List { request, host: Some(_), .. } if request.location == remote("web", "/var/www")
        )),
        "{effects:?}"
    );

    // The local panel runs with shell.run.
    app.handle(action(Action::SwitchPanel));
    app.handle(action(Action::Shell));
    type_text(&mut app, "ls");
    app.handle(action(Action::Confirm));
    let Some(Run {
        place: Place::Local(_),
        shell,
        ..
    }) = app.take_run()
    else {
        panic!("expected a local command");
    };
    assert_eq!(shell, words(&["/bin/zsh", "-ic"]));
}

#[test]
fn remember_dir_resumes_the_last_directory_of_the_session() {
    for remember_dir in [true, false] {
        let mut app = at_slash();
        let host = SftpHost {
            remember_dir,
            ..SftpHost::default()
        };
        with_host(&mut app, "web", host);
        let Effect::Connect { connection, .. } = one(enter_host(&mut app, Side::Left, 1)) else {
            panic!("expected a connection");
        };
        let first = connect_web(&mut app, Side::Left, connection, "/var/www");
        assert_eq!(first.resume, None);
        let effects = app.handle(action(Action::Enter));
        let [Effect::List { request, .. }] = &effects[..] else {
            panic!("expected a listing, got {effects:?}");
        };
        let listed = Listed {
            location: remote("web", "/var/www/app"),
            listing: Listing::Dir(Vec::new()),
            this: None,
            space: None,
            owners: Names::default(),
        };
        app.listed(app.shown(Side::Left), request.generation, Ok(listed));

        app.disconnect("web");
        let Effect::Connect { connection, .. } = one(enter_host(&mut app, Side::Right, 1)) else {
            panic!("expected a connection");
        };
        let again = connect_web(&mut app, Side::Right, connection, "/var/www/app");
        let expected = remember_dir.then(|| RemotePath::from("/var/www/app"));
        assert_eq!(again.resume, expected, "remember_dir = {remember_dir}");
    }
}

#[test]
fn a_host_tells_how_it_is_and_why_it_failed() {
    let mut app = at_slash();
    assert_eq!(app.host_state("web").status, HostStatus::Idle);

    let Effect::Connect { connection, .. } = one(enter_host(&mut app, Side::Left, 1)) else {
        panic!("expected a connection");
    };
    let reason = "ssh: connect to host web port 22:\nConnection refused";
    app.closed("web", connection, Some(reason));
    let state = app.host_state("web");
    assert_eq!(state.status, HostStatus::Stalled);
    let one_line = "ssh: connect to host web port 22: Connection refused";
    assert_eq!(state.reason.as_deref(), Some(one_line), "on one line");
    let text = screen_of(&mut app, 16);
    assert!(
        shows_problem(&text, "Cannot connect to web", None, "port 22:")
            && text.contains("║ Connection refused")
            && !text.contains("22:?"),
        "Connection has each line of it: {text}"
    );
    app.connect("web");
    assert_eq!(
        app.host_state("web").reason,
        None,
        "a new attempt forgets it"
    );

    let (app, _) = on_a_host();
    assert_eq!(app.host_state("web").status, HostStatus::Connected);
}

#[test]
fn a_host_tells_who_its_connection_runs_as_once_id_says() {
    use crate::tui::machine::Identity;

    let (mut app, connection) = on_a_host();
    assert_eq!(app.host_state("web").identity, None, "until id says");
    let deploy = Identity::parse(b"1000\n", b"1000 27\n")
        .map(|deploy| deploy.named(Some(b"deploy\n"), Some(b"deploy sudo\n")));
    let deploy = deploy.unwrap();
    app.identified("web", connection + 1, Some(deploy.clone()));
    assert_eq!(
        app.host_state("web").identity,
        None,
        "not of an earlier one"
    );
    app.identified("web", connection, Some(deploy.clone()));
    assert_eq!(app.host_state("web").identity, Some(deploy));
    app.closed("web", connection, None);
    assert_eq!(
        app.host_state("web").identity,
        None,
        "nor once it is closed"
    );
}

/// What the app asks of `ssh -G` now.
#[derive(Debug, PartialEq, Eq)]
enum Asked {
    Nothing,
    /// To run for this host, or for none.
    For(Option<String>),
}

fn asked(app: &mut App) -> Asked {
    match app.take_resolve() {
        Some(Effect::Resolve(host)) => Asked::For(host),
        Some(other) => panic!("expected ssh -G, got {other:?}"),
        None => Asked::Nothing,
    }
}

fn asked_for(host: &str) -> Asked {
    Asked::For(Some(host.to_owned()))
}

#[test]
fn ssh_g_runs_once_a_run_for_the_host_the_cursor_of_the_menu_rests_on() {
    let mut app = at_slash();
    menu_on(&mut app, Side::Left);
    assert_eq!(
        asked(&mut app),
        Asked::Nothing,
        "the home directory is no host"
    );
    app.handle(action(Action::Down));
    assert_eq!(asked(&mut app), asked_for("web"));
    assert_eq!(asked(&mut app), Asked::Nothing, "asked once");
    app.handle(action(Action::Down));
    assert_eq!(asked(&mut app), asked_for("worker"), "in place of web");

    app.resolving("worker".to_owned());
    assert!(app.ssh_g.resolving.contains("worker"));
    let runs = "it runs: nothing waits to start";
    assert_eq!(asked(&mut app), Asked::For(None), "{runs}");
    app.not_resolved("worker".to_owned());
    assert!(!app.ssh_g.resolving.contains("worker"));
    assert!(app.host_state("worker").unresolved);
    assert_eq!(asked(&mut app), Asked::Nothing, "not again in this run");

    app.handle(action(Action::Up));
    assert_eq!(asked(&mut app), asked_for("web"));
    let (address, jump) = ("deploy@10.0.0.5".to_owned(), Some("bastion".to_owned()));
    app.resolved("web".to_owned(), address, "deploy", jump);
    let state = app.host_state("web");
    let reach = (state.address.as_deref(), state.jump.as_deref());
    assert_eq!(reach, (Some("deploy@10.0.0.5"), Some("bastion")));
    assert_eq!(asked(&mut app), Asked::For(None), "resolved in this run");

    app.handle(action(Action::Down));
    assert_eq!(asked(&mut app), Asked::Nothing);
    app.handle(action(Action::Reload));
    assert!(!app.host_state("worker").unresolved);
    assert_eq!(asked(&mut app), asked_for("worker"), "R lets it run again");
    app.handle(action(Action::Cancel));
    assert!(app.menu.is_none());
    let closed = "a closed menu stops the one that waits";
    assert_eq!(asked(&mut app), Asked::For(None), "{closed}");
}

#[test]
fn f3_on_a_host_views_its_ssh_config_in_front_of_the_menu() {
    let mut app = at_slash();
    let Effect::ListPlaces { generation } = one(app.handle(action(Action::LocationMenu))) else {
        panic!("expected the places");
    };
    let mut listed = places();
    listed.hosts[1].file = PathBuf::from("/home/me/.ssh/conf.d/worker");
    listed.hosts[1].line = 3;
    app.places(generation, Ok(listed));
    assert!(!screen_of(&mut app, 14).contains("3View"), "not on Home");
    app.handle(action(Action::Down));
    app.handle(action(Action::Down));
    assert_eq!(app.chosen_host().as_deref(), Some("worker"));
    assert!(screen_of(&mut app, 14).contains("3View"));
    let Effect::Read(ReadRequest {
        id, location, host, ..
    }) = one(app.handle(action(Action::View)))
    else {
        panic!("expected a read");
    };
    assert_eq!(
        (location, host.is_none()),
        (local("/home/me/.ssh/conf.d/worker"), true)
    );
    assert_eq!(app.place(), (Mode::Normal, Context::Viewer));
    let text = (1..=40)
        .map(|n| format!("line {n}"))
        .collect::<Vec<_>>()
        .join("\n");
    app.read(id, Ok(whole(text)));
    let screen = screen_of(&mut app, 12);
    assert!(
        screen.contains("line 3") && !screen.contains("line 2 "),
        "from its Host line: {screen}"
    );
    // It has no files around it to go to; e edits it, at the line on top.
    assert!(keys(&mut app, &["]", "f"]).is_empty());
    assert!(keys(&mut app, &["e"]).is_empty());
    assert_matches!(
        app.take_handover(),
        Some(Handover::Edit { file, line: Some(3), .. })
            if file == Path::new("/home/me/.ssh/conf.d/worker"),
    );
    app.handle(action(Action::Quit));
    assert_eq!(
        app.context(),
        Context::LocationMenu,
        "the menu is there again"
    );
    assert_eq!(app.chosen_host().as_deref(), Some("worker"));
}

/// Opens the dialog of F4 on `web` from the location menu of the left panel.
fn edit_web(app: &mut App) {
    if app.menu.is_none() {
        menu_on(app, Side::Left);
    }
    app.handle(action(Action::Home));
    app.handle(action(Action::Down));
    assert!(app.supports(Action::EditHost));
    assert!(app.handle(action(Action::EditHost)).is_empty());
    assert_eq!(app.context(), Context::DialogInput);
}

#[test]
fn f4_on_a_host_saves_its_settings() {
    let mut app = at_slash();
    menu_on(&mut app, Side::Left);
    assert!(!screen_of(&mut app, 14).contains("4Edit"), "not on Home");
    app.handle(action(Action::Down));
    assert!(screen_of(&mut app, 14).contains("4Edit"));
    edit_web(&mut app);
    assert!(screen_of(&mut app, 20).contains("Host web"));
    typed(&mut app, "/srv");
    let Effect::SaveHost { name, host } = one(app.handle(action(Action::Confirm))) else {
        panic!("expected the settings to be saved");
    };
    let prod = HostConfig::Sftp(SftpHost {
        start_dir: Some("/srv".to_owned()),
        ..SftpHost::default()
    });
    assert_eq!((name.as_str(), host.as_ref()), ("web", Some(&prod)));

    let mut hosts = Hosts::default();
    hosts.hosts.insert("web".to_owned(), prod.clone());
    let effects = app.host_saved("web".to_owned(), None, Ok(Arc::new(hosts)));
    assert_matches!(
        &effects[..],
        [Effect::ListPlaces { .. }],
        "the menu reads the hosts again"
    );

    // The dialog opens with the settings; unchanged, nothing is saved, and emptied, they go.
    edit_web(&mut app);
    assert!(app.handle(action(Action::Confirm)).is_empty());
    edit_web(&mut app);
    app.handle(action(Action::DeleteToStart));
    let Effect::SaveHost { host, .. } = one(app.handle(action(Action::Confirm))) else {
        panic!("expected the settings to be removed");
    };
    assert_eq!(host, None);

    let denied = "cannot write /cfg/hosts.toml: denied".to_owned().into();
    app.host_saved("web".to_owned(), Some(prod.clone()), Err(denied));
    let text = screen_of(&mut app, 20);
    assert!(text.contains("Cannot save the host settings"), "{text}");
    // Retry writes them again.
    let Effect::SaveHost { name, host } = one(app.handle(action(Action::Confirm))) else {
        panic!("expected the settings to be saved again");
    };
    assert_eq!((name.as_str(), host.as_ref()), ("web", Some(&prod)));
}

#[test]
fn f4_on_a_host_rejects_another_kind_of_other_dir() {
    let mut app = at_slash();
    edit_web(&mut app);
    app.handle(action(Action::Down));
    typed(&mut app, "web:/srv");
    assert!(app.handle(action(Action::Confirm)).is_empty());
    assert_eq!(app.dialogs.len(), 2, "the reason shows over the dialog");
    app.handle(action(Action::Confirm));
    app.handle(action(Action::DeleteToStart));
    typed(&mut app, "~/site");
    let Effect::SaveHost { host, .. } = one(app.handle(action(Action::Confirm))) else {
        panic!("expected the settings to be saved");
    };
    assert_eq!(
        host.as_ref().and_then(HostConfig::other_dir),
        Some("~/site")
    );
}

#[test]
fn f4_on_a_host_shows_shell_run_until_it_gets_a_run_of_its_own() {
    let mut app = at_slash();
    edit_web(&mut app);
    let text = screen_of(&mut app, 24);
    assert!(text.contains("$SHELL -i -c"), "the placeholder: {text}");
    for _ in 0..2 {
        app.handle(action(Action::Down));
    }
    typed(&mut app, "${SHELL -c");
    assert!(app.handle(action(Action::Confirm)).is_empty());
    assert_eq!(app.dialogs.len(), 2, "the reason shows over the dialog");
    let text = screen_of(&mut app, 24);
    assert!(text.contains("has no closing }"), "{text}");
    app.handle(action(Action::Confirm));
    app.handle(action(Action::DeleteToStart));
    typed(&mut app, "$SHELL -c");
    let Effect::SaveHost { host, .. } = one(app.handle(action(Action::Confirm))) else {
        panic!("expected the settings to be saved");
    };
    let run = host.as_ref().and_then(HostConfig::run).unwrap();
    assert_eq!(Vec::<String>::from(run.clone()), ["$SHELL", "-c"]);
}

#[test]
fn use_current_stays_visible_but_is_skipped_without_a_directory_on_the_host() {
    let mut app = at_slash();
    edit_web(&mut app);
    let text = screen_of(&mut app, 20);
    assert!(
        text.contains("{ OK } [ Use current dir ] [ Cancel ]"),
        "{text}"
    );
    assert!(!app.dialogs[0].dialog.letters().contains(&'u'));
    // Past the three fields, the check box and OK, straight to Cancel.
    typed(&mut app, "/srv");
    for _ in 0..5 {
        app.handle(action(Action::NextField));
    }
    assert!(app.handle(action(Action::Confirm)).is_empty());
    assert!(app.dialogs.is_empty());
}

#[test]
fn use_current_fills_in_the_directory_open_on_the_host() {
    let mut app = at_slash();
    let Effect::Connect { connection, .. } = one(enter_host(&mut app, Side::Right, 1)) else {
        panic!("expected a connection");
    };
    connect_web(&mut app, Side::Right, connection, "/var/www");
    edit_web(&mut app);
    let text = screen_of(&mut app, 20);
    assert!(
        text.contains("{ OK } [ Use current dir ] [ Cancel ]"),
        "{text}"
    );
    // Past the three fields and the check box, then OK, to Use current dir.
    for _ in 0..5 {
        app.handle(action(Action::NextField));
    }
    assert!(app.handle(action(Action::Confirm)).is_empty());
    assert_eq!(app.dialogs.len(), 1, "the dialog stays");
    let Effect::SaveHost { host, .. } = one(app.handle(action(Action::Confirm))) else {
        panic!("expected the settings to be saved");
    };
    let start_dir = host.as_ref().and_then(HostConfig::start_dir);
    assert_eq!(start_dir, Some("/var/www"));
}

#[test]
fn a_failed_connection_asks_to_retry_while_the_panel_waits() {
    let mut app = at_slash();
    // The dots turn, so that whether they are due says what waits, however long the test
    // takes: without turning, they are due only before they first show.
    app.config.animations.spinners = true;
    let Effect::Connect { connection, .. } = one(enter_host(&mut app, Side::Left, 2)) else {
        panic!("expected a connection");
    };
    let refused = "deploy@worker: Permission denied (publickey).";
    assert!(app.closed("worker", connection, Some(refused)).is_empty());
    assert!(
        app.closed("worker", connection, Some(refused)).is_empty(),
        "reported once"
    );
    assert_eq!(app.host_state("worker").status, HostStatus::Stalled);
    assert_eq!(app.dialogs.len(), 1);
    let text = screen_of(&mut app, 20);
    assert_eq!(
        app.spin_due(Instant::now()),
        None,
        "the panel waits for the answer, not for work: nothing turns"
    );
    assert!(
        shows_problem(
            &text,
            "Cannot connect to worker",
            None,
            "deploy@worker: Permission denied (publickey)."
        ),
        "{text}"
    );
    assert!(text.contains("{ Retry } [ Cancel ]"), "{text}");
    assert!(!text.contains("Retry or Cancel"), "the dialog asks: {text}");

    // Retry, the default, connects again for the panel that still waits.
    let Effect::Connect {
        connection: again, ..
    } = one(app.handle(action(Action::Confirm)))
    else {
        panic!("expected a new connection");
    };
    assert_ne!(again, connection);
    assert_eq!(app.host_state("worker").status, HostStatus::Connecting);
    assert!(
        app.spin_due(Instant::now()).is_some(),
        "the dots turn again"
    );
    let waiting = app.panel(Side::Left).pending_request();
    assert_eq!(
        waiting.map(|request| request.location),
        Some(remote("worker", ""))
    );

    // Cancel: the panel stays where it was; the dialog said why, so no other one does.
    assert!(app.closed("worker", again, Some(refused)).is_empty());
    assert!(app.handle(action(Action::Cancel)).is_empty());
    assert_eq!(app.host_state("worker").status, HostStatus::Failed);
    assert_eq!(app.panel(Side::Left).location(), &local("/"));
    assert_eq!(app.panel(Side::Left).pending_request(), None);
    assert!(app.dialogs.is_empty());
    assert_eq!(app.panel(Side::Left).not_connected(), None);
    let text = screen(&mut app);
    assert!(!text.contains("Cannot open"), "{text}");
    let Effect::Connect { .. } = one(enter_host(&mut app, Side::Left, 2)) else {
        panic!("expected a new connection");
    };
}

#[test]
fn cancel_stops_a_connection_attempt_for_every_panel() {
    let mut app = at_slash();
    let Effect::Connect {
        connection, stop, ..
    } = one(enter_host(&mut app, Side::Left, 1))
    else {
        panic!("expected a connection");
    };
    enter_host(&mut app, Side::Right, 1);
    app.handle(action(Action::Cancel));
    assert!(stop.is_cancelled());
    assert!(!screen(&mut app).contains("Connecting"));
    for side in Side::BOTH {
        assert_eq!(app.panel(side).pending_request(), None);
    }

    // Reports of the stopped attempt change nothing.
    let (handle, _requests) = HostHandle::channel();
    assert!(app.connected("web", connection, handle).is_empty());
    assert!(app.closed("web", connection, None).is_empty());
    assert!(app.hosts.is_empty());
    // Nothing to stop does nothing.
    assert!(app.handle(action(Action::Cancel)).is_empty());
}

#[test]
fn a_lost_connection_tones_down_its_panels_and_asks_to_retry() {
    let mut app = at_slash();
    let Effect::Connect {
        connection, stop, ..
    } = one(enter_host(&mut app, Side::Left, 1))
    else {
        panic!("expected a connection");
    };
    let (handle, _requests) = HostHandle::channel();
    let effects = app.connected("web", connection, handle);
    answer(&mut app, effects, &Listing::Dir(vec![dir("www")]));
    assert!(screen(&mut app).contains("www"));

    assert!(
        app.closed("web", connection, Some("Broken pipe"))
            .is_empty()
    );
    assert!(!stop.is_cancelled(), "it ended on its own");
    let text = screen_of(&mut app, 20);
    assert!(text.contains("www"), "the entries stay: {text}");
    assert!(
        shows_problem(&text, "Lost the connection to web", None, "Broken pipe"),
        "{text}"
    );
    assert!(text.contains("{ Retry } [ Cancel ]"), "{text}");
    assert_eq!(app.dialogs.len(), 1);
    assert_eq!(app.panel(Side::Left).location(), &remote("web", ""));
    assert_eq!(
        app.spin_due(Instant::now()),
        None,
        "the dialog may wait for hours; the screen sleeps"
    );

    // Retry reads the directory again once the host is back.
    let Effect::Connect { connection, .. } = one(app.handle(action(Action::Confirm))) else {
        panic!("expected a new connection");
    };
    let (handle, _requests) = HostHandle::channel();
    let effects = app.connected("web", connection, handle);
    let [Effect::List { request, .. }] = &effects[..] else {
        panic!("expected the directory, got {effects:?}");
    };
    assert_eq!(request.location, remote("web", ""));
    answer(&mut app, effects, &Listing::Dir(vec![dir("www")]));
    assert!(screen(&mut app).contains("www"));

    // Cancel leaves the panel on the host, with its entries toned down, until it reads it
    // again.
    app.closed("web", connection, Some("Broken pipe"));
    app.handle(action(Action::Cancel));
    assert!(app.dialogs.is_empty(), "the dialog said why already");
    assert_eq!(app.panel(Side::Left).not_connected(), Some("web"));
    let text = screen(&mut app);
    assert!(text.contains("www"), "{text}");
    assert!(!text.contains("Cannot open"), "{text}");
    let Effect::Connect { .. } = one(app.handle(action(Action::Reload))) else {
        panic!("expected a new connection");
    };
}

#[test]
fn a_silent_server_asks_whether_to_reconnect_or_wait() {
    let mut app = at_slash();
    let Effect::Connect {
        connection, stop, ..
    } = one(enter_host(&mut app, Side::Left, 1))
    else {
        panic!("expected a connection");
    };
    let (handle, _requests) = HostHandle::channel();
    let effects = app.connected("web", connection, handle);
    answer(&mut app, effects, &Listing::Dir(vec![dir("www")]));

    app.silent("web", connection, 60);
    let text = screen_of(&mut app, 24);
    assert!(
        text.contains("web has not answered for 60 seconds"),
        "{text}"
    );
    assert!(
        text.contains("{ Reconnect } [ Wait ] [ Disconnect ]"),
        "{text}"
    );
    assert!(text.contains("10Disconn"), "{text}");
    app.silent("web", connection, 120);
    assert_eq!(app.dialogs.len(), 1, "one question at a time");

    keys(&mut app, &["ctrl-k"]);
    assert!(screen_of(&mut app, 24).contains("10Cancel"));
    keys(&mut app, &["f10"]);
    assert!(screen_of(&mut app, 24).contains("10Disconn"));

    // Wait keeps the connection; the question comes again after another timeout.
    app.handle(action(Action::NextField));
    assert!(app.handle(action(Action::Confirm)).is_empty());
    assert!(app.dialogs.is_empty());
    assert!(!stop.is_cancelled());
    app.silent("web", connection + 1, 120);
    assert!(app.dialogs.is_empty(), "not of another connection");
    app.silent("web", connection, 120);
    assert!(screen_of(&mut app, 24).contains("for 120 seconds"));
    // The server says something again: the question goes.
    app.heard("web", connection);
    assert!(app.dialogs.is_empty());

    // Reconnect ends the connection and connects again at once, without asking.
    app.silent("web", connection, 60);
    let Effect::Connect {
        connection: next, ..
    } = one(app.handle(action(Action::Confirm)))
    else {
        panic!("expected a new connection");
    };
    assert!(stop.is_cancelled(), "the old connection ends");
    assert!(
        app.dialogs.is_empty(),
        "nothing asks whether to connect again"
    );
    assert!(
        app.closed("web", connection, None).is_empty(),
        "nor when it has ended"
    );
    let (handle, _requests) = HostHandle::channel();
    let effects = app.connected("web", next, handle);
    let [Effect::List { request, .. }] = &effects[..] else {
        panic!("expected the directory, got {effects:?}");
    };
    assert_eq!(request.location, remote("web", ""));
    answer(&mut app, effects, &Listing::Dir(vec![dir("www")]));

    // A connection lost meanwhile takes the question with it.
    app.silent("web", next, 60);
    app.closed("web", next, Some("Broken pipe"));
    assert_eq!(app.dialogs.len(), 1);
    assert_matches!(
        app.dialogs.front().map(|open| &open.purpose),
        Some(Purpose::Reconnect { .. })
    );
    assert!(screen_of(&mut app, 24).contains("10Cancel"));
    let Effect::Connect {
        connection: last, ..
    } = one(app.handle(action(Action::Confirm)))
    else {
        panic!("expected a new connection");
    };
    let (handle, _requests) = HostHandle::channel();
    let effects = app.connected("web", last, handle);
    answer(&mut app, effects, &Listing::Dir(vec![dir("www")]));

    // Esc disconnects the host; its panel stays, toned down.
    app.silent("web", last, 60);
    keys(&mut app, &["alt-d"]);
    assert_eq!(app.dialogs.len(), 1, "Disconnect has no letter");
    keys(&mut app, &["esc"]);
    assert!(app.dialogs.is_empty());
    assert!(!app.hosts.contains_key("web"));
    assert_eq!(app.panel(Side::Left).not_connected(), Some("web"));
}

#[test]
fn f8_in_the_location_menu_disconnects_the_host_under_the_cursor() {
    let mut app = at_slash();
    let Effect::Connect {
        connection, stop, ..
    } = one(enter_host(&mut app, Side::Left, 1))
    else {
        panic!("expected a connection");
    };
    let (handle, _requests) = HostHandle::channel();
    let effects = app.connected("web", connection, handle);
    answer(&mut app, effects, &Listing::Dir(vec![dir("www")]));
    assert_eq!(app.host_state("web").status, HostStatus::Connected);
    assert!(!screen(&mut app).contains("Disconn"), "F8 deletes here");

    // From the other panel's menu.
    menu_on(&mut app, Side::Right);
    assert!(screen_of(&mut app, 14).contains("8Disconn"));
    app.handle(action(Action::Down));
    assert!(app.handle(action(Action::Disconnect)).is_empty());
    assert!(stop.is_cancelled());
    assert_eq!(app.host_state("web").status, HostStatus::Idle);
    assert!(
        app.closed("web", connection, None).is_empty(),
        "already gone"
    );
    app.handle(action(Action::Cancel));
    let text = screen(&mut app);
    assert!(text.contains("www"), "the entries stay: {text}");
    assert_eq!(app.panel(Side::Left).not_connected(), Some("web"));
    assert!(app.dialogs.is_empty(), "asked for, so no dialog");
    assert_eq!(app.panel(Side::Left).location(), &remote("web", ""));
    // Nothing to close, or not a host.
    menu_on(&mut app, Side::Right);
    app.handle(action(Action::Down));
    assert!(app.handle(action(Action::Disconnect)).is_empty());
    app.handle(action(Action::Home));
    assert!(app.handle(action(Action::Disconnect)).is_empty());
}

#[test]
fn disconnecting_a_host_with_jobs_on_it_asks_first() {
    let mut app = at_slash();
    let Effect::Connect {
        connection, stop, ..
    } = one(enter_host(&mut app, Side::Left, 1))
    else {
        panic!("expected a connection");
    };
    let (handle, _requests) = HostHandle::channel();
    let effects = app.connected("web", connection, handle);
    answer(&mut app, effects, &Listing::Dir(vec![dir("www")]));
    app.handle(action(Action::Delete));
    let (_, _, _, cancel) = delete_job(app.handle(action(Action::Confirm)));
    app.handle(action(Action::Confirm));

    // No, the default, keeps the host and its job, and the menu stays.
    menu_on(&mut app, Side::Right);
    app.handle(action(Action::Down));
    assert!(app.handle(action(Action::Disconnect)).is_empty());
    let text = screen_of(&mut app, 16);
    assert!(
        text.contains("1 job is running on web. Disconnect and stop it?"),
        "{text}"
    );
    app.handle(action(Action::Confirm));
    assert!(!stop.is_cancelled() && !cancel.is_cancelled());
    assert!(app.menu.is_some());
    // Yes disconnects it, and the job ends.
    app.handle(action(Action::Disconnect));
    app.handle(Resolved::Hotkey('y'));
    assert!(stop.is_cancelled() && cancel.is_cancelled());
    assert!(app.jobs.is_empty());
}

#[test]
fn prompts_wait_their_turn_and_take_the_keys() {
    let mut app = at_slash();
    let (password, password_answer) = ask(1, PromptKind::Secret, "deploy@web's password: ");
    let (host_key, host_key_answer) = ask(2, PromptKind::HostKey, "Continue (yes/no)? ");
    app.ask(password);
    app.ask(host_key);
    assert_eq!(app.context(), Context::DialogInput);
    let text = screen(&mut app);
    assert!(text.contains("deploy@web's password:"), "{text}");
    assert!(!text.contains("Continue"), "the second waits: {text}");
    assert!(text.contains("10Cancel"), "{text}");

    for c in "s3cret".chars() {
        app.handle(Resolved::Insert(c));
    }
    assert!(screen(&mut app).contains("║ ****** "));
    app.handle(action(Action::Confirm));
    assert_eq!(password_answer.try_recv(), Ok(Some("s3cret".to_owned())));

    assert_eq!(app.context(), Context::Dialog);
    assert!(screen(&mut app).contains("Continue (yes/no)?"));
    // Panel keys do nothing while a dialog is open; F10 closes the dialog, not the app.
    app.handle(action(Action::Down));
    app.handle(action(Action::Cancel));
    assert!(!app.quits());
    assert_eq!(host_key_answer.try_recv(), Ok(None));
    assert_eq!(app.context(), Context::Panel);
}

#[test]
fn declining_a_password_or_a_question_of_the_server_stops_connecting() {
    for kind in [PromptKind::Secret, PromptKind::Question] {
        let mut app = at_slash();
        let Effect::Connect {
            connection, stop, ..
        } = one(enter_host(&mut app, Side::Left, 1))
        else {
            panic!("expected a connection");
        };
        let (prompt, answers) = ask(1, kind, "deploy@web's password: ");
        app.ask(prompt);
        app.handle(action(Action::Cancel));
        assert!(stop.is_cancelled(), "{kind:?}: ssh would ask again");
        assert_eq!(
            answers.try_recv(),
            Err(mpsc::TryRecvError::Empty),
            "{kind:?}: ssh would send an empty answer to the server"
        );
        assert!(app.closed("web", connection, None).is_empty());
        assert_eq!(
            answers.try_recv(),
            Err(mpsc::TryRecvError::Disconnected),
            "{kind:?}: let go once the attempt ends"
        );
        assert!(app.dialogs.is_empty(), "{kind:?}: asked for, so no dialog");
        assert_eq!(app.panel(Side::Left).pending_request(), None, "{kind:?}");
    }
}

#[test]
fn answers_that_are_not_a_refusal_go_to_ssh_and_connecting_goes_on() {
    let mut app = at_slash();
    let Effect::Connect { stop, .. } = one(enter_host(&mut app, Side::Left, 1)) else {
        panic!("expected a connection");
    };
    let (password, password_answer) = ask(1, PromptKind::Secret, "Enter passphrase: ");
    app.ask(password);
    app.handle(action(Action::Confirm));
    assert_eq!(
        password_answer.try_recv(),
        Ok(Some(String::new())),
        "OK on nothing skips a key, as in ssh"
    );
    let (question, question_answer) = ask(2, PromptKind::Question, "Continue (yes/no)? ");
    app.ask(question);
    app.handle(action(Action::Confirm));
    assert_eq!(question_answer.try_recv(), Ok(Some("no".to_owned())));
    let (host_key, host_key_answer) = ask(3, PromptKind::HostKey, "Continue (yes/no)? ");
    app.ask(host_key);
    app.handle(action(Action::Cancel));
    assert_eq!(
        host_key_answer.try_recv(),
        Ok(None),
        "ssh ends on its own after a host key is declined"
    );
    assert!(!stop.is_cancelled());

    // Declined without an attempt to stop, the prompt is answered.
    let mut app = at_slash();
    let (password, password_answer) = ask(1, PromptKind::Secret, "Password: ");
    app.ask(password);
    app.handle(action(Action::Cancel));
    assert_eq!(password_answer.try_recv(), Ok(None));
}

#[test]
fn dialogs_close_when_ssh_stops_waiting() {
    let mut app = at_slash();
    let (first, first_answer) = ask(1, PromptKind::Secret, "first");
    let (second, second_answer) = ask(2, PromptKind::Confirm, "second");
    app.ask(first);
    app.ask(second);
    app.notice(3, "web", "Confirm user presence for key ED25519-SK");
    app.prompt_closed(2);
    app.prompt_closed(1);
    assert!(first_answer.try_recv().is_err(), "nobody to answer");
    assert!(second_answer.try_recv().is_err());
    assert!(screen(&mut app).contains("Confirm user presence"));
    app.handle(action(Action::Confirm));
    assert_eq!(app.context(), Context::Panel, "Cancel closes a notice");

    app.notice(4, "web", "Touch your key");
    app.prompt_closed(4);
    assert_eq!(app.context(), Context::Panel);
}

#[test]
fn cancel_on_a_notice_stops_connecting() {
    for key in [Action::Confirm, Action::Cancel] {
        let mut app = at_slash();
        let Effect::Connect {
            connection, stop, ..
        } = one(enter_host(&mut app, Side::Left, 1))
        else {
            panic!("expected a connection");
        };
        app.notice(1, "web", "Confirm user presence for key ECDSA-SK");
        let text = screen(&mut app);
        assert!(text.contains("{ Cancel }"), "{text}");
        assert!(!text.contains("OK }"), "{text}");
        app.handle(action(key));
        assert!(stop.is_cancelled(), "{key:?}: ssh would wait on");
        assert!(app.dialogs.is_empty(), "{key:?}");
        assert!(app.closed("web", connection, None).is_empty());
        assert_eq!(app.panel(Side::Left).pending_request(), None, "{key:?}");
    }
}

#[test]
fn the_dots_turn_in_the_title_of_a_notice() {
    let mut app = at_slash();
    app.config.animations.spinners = true;
    app.notice(1, "web", "Confirm user presence for key ECDSA-SK");
    let start = Instant::now();
    let first = format!(" {} web ", app.theme.glyphs.dots.frames[0]);
    let title = |text: &str| text.lines().any(|line| line.contains(&first));
    let text = screen_at(&mut app, 9, start);
    assert!(!title(&text), "not at once: {text}");
    assert_eq!(app.spin_due(start), Some(start + spinner::DELAY));
    let shows = start + spinner::DELAY;
    let text = screen_at(&mut app, 9, shows);
    assert!(title(&text), "{text}");
    assert_eq!(app.spin_due(shows), Some(shows + spinner::DOTS_FRAME));
    app.prompt_closed(1);
    assert_eq!(app.spin_due(shows), None, "nothing waits once ssh is done");
}
