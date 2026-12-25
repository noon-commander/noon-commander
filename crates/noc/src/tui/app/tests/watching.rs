use super::*;
use crate::tui::panel::{FADE_STEP, HOLD, LIT};
use crate::tui::tasks::Watched;

/// The panels, by side, that `effects` read `dir` again for.
fn reads_of(effects: &[Effect], dir: &Location) -> Vec<Side> {
    listings(effects)
        .into_iter()
        .filter(|(_, location)| location == dir)
        .map(|(side, _)| side)
        .collect()
}

/// The rows of the left panel, with `..`.
fn rows(app: &App) -> usize {
    app.panel(Side::Left).position().1
}

#[test]
fn a_directory_that_changed_is_read_again_without_dots_and_the_cursor_stays() {
    let mut app = loaded();
    let srv = local("/srv");
    app.dir_changed(&srv);
    let effects = app.take_refreshes();
    assert_eq!(reads_of(&effects, &srv), [Side::Left, Side::Right]);
    assert!(app.take_refreshes().is_empty(), "once");
    assert!(app.panel(Side::Left).wait().is_none(), "no dots");
    assert!(!app.panel(Side::Left).veiled(), "its rows take keys");

    // The cursor moves meanwhile, and stays where it went.
    app.handle(action(Action::End));
    let listing = Listing::Dir(vec![dir("left"), dir("new"), dir("right")]);
    answer(&mut app, effects, &listing);
    assert_eq!(
        app.panel(Side::Left).name_under_cursor(),
        Some(&b"right"[..])
    );
    assert_eq!(app.panel(Side::Left).position(), (4, 4), "with `..`");

    // Other directories are not read.
    app.dir_changed(&local("/srv/left"));
    app.dir_changed(&remote("web", "/srv"));
    assert!(app.take_refreshes().is_empty());
}

#[test]
fn a_directory_on_a_host_is_read_again_while_the_host_is_connected() {
    let (mut app, connection) = on_a_host();
    let deploy = remote("web", "/home/deploy");
    app.dir_changed(&deploy);
    let effects = app.take_refreshes();
    let [
        Effect::List {
            request,
            host: Some(_),
            ..
        },
    ] = &effects[..]
    else {
        panic!("expected a listing on the host, got {effects:?}");
    };
    assert_eq!(request.location, deploy);

    // A change told as the connection goes waits for the host, which lists it again anyway.
    app.closed("web", connection, None);
    app.dir_changed(&deploy);
    assert!(app.take_refreshes().is_empty());
}

#[test]
fn a_hidden_tab_on_a_host_given_up_does_not_connect_as_it_shows() {
    let (mut app, connection) = on_a_host();
    app.handle(action(Action::NewTab));
    let deploy = remote("web", "/home/deploy");
    app.dir_changed(&deploy);
    let _read = app.take_refreshes();
    app.closed("web", connection, None);
    app.dir_changed(&deploy);
    assert!(app.take_refreshes().is_empty());
    let effects = app.handle(action(Action::PrevTab));
    assert!(
        !effects
            .iter()
            .any(|effect| matches!(effect, Effect::Connect { .. })),
        "{effects:?}"
    );
}

#[test]
fn a_change_waits_for_the_listing_in_flight_and_for_quick_search() {
    let mut app = loaded();
    let srv = local("/srv");
    let asked = app.handle(action(Action::Reload));
    app.dir_changed(&srv);
    let effects = app.take_refreshes();
    assert_eq!(
        reads_of(&effects, &srv),
        [Side::Right],
        "the left one waits"
    );
    answer(&mut app, effects, &Listing::Dir(vec![dir("left")]));
    // R read it before the change, maybe.
    answer(&mut app, asked, &Listing::Dir(vec![dir("left")]));
    let effects = app.take_refreshes();
    assert_eq!(reads_of(&effects, &srv), [Side::Left]);

    // Quick search goes by rows, which a listing that came during it would move.
    keys(&mut app, &["/", "l"]);
    answer(
        &mut app,
        effects,
        &Listing::Dir(vec![dir("left"), dir("new")]),
    );
    app.dir_changed(&srv);
    assert_eq!(reads_of(&app.take_refreshes(), &srv), [Side::Right]);
    assert_eq!(rows(&app), 2, "the rows before the search");
    keys(&mut app, &["esc"]);
    let effects = app.take_refreshes();
    assert_eq!(reads_of(&effects, &srv), [Side::Left]);
    answer(
        &mut app,
        effects,
        &Listing::Dir(vec![dir("left"), dir("new")]),
    );
    assert_eq!(rows(&app), 3);
}

#[test]
fn cancelling_a_reload_keeps_a_change_reported_while_it_was_reading() {
    let mut app = loaded();
    let srv = local("/srv");
    let reload = app.handle(action(Action::Reload));
    app.dir_changed(&srv);
    assert_eq!(reads_of(&app.take_refreshes(), &srv), [Side::Right]);
    app.handle(action(Action::Cancel));
    answer(&mut app, reload, &Listing::Dir(Vec::new()));
    assert_eq!(reads_of(&app.take_refreshes(), &srv), [Side::Left]);
}

#[test]
fn a_change_where_a_panel_goes_is_read_once_it_got_there() {
    let mut app = loaded();
    app.handle(action(Action::Down));
    let entering = app.handle(action(Action::Enter));
    let left = local("/srv/left");
    app.dir_changed(&left);
    assert!(app.take_refreshes().is_empty(), "it waits");
    answer(&mut app, entering, &Listing::Dir(Vec::new()));
    let effects = app.take_refreshes();
    assert_eq!(reads_of(&effects, &left), [Side::Left]);

    // One that does not get there does not read where it stayed.
    let effects = app.handle(action(Action::Parent));
    app.dir_changed(&local("/srv"));
    assert!(fail(&mut app, effects, ListErrorKind::Denied).is_empty());
    assert_eq!(
        reads_of(&app.take_refreshes(), &local("/srv")),
        [Side::Right]
    );
}

#[test]
fn a_new_tab_reads_quietly_what_its_panel_read_quietly() {
    let mut app = loaded();
    app.handle(action(Action::End));
    app.dir_changed(&local("/srv"));
    let _first = app.take_refreshes();
    assert!(app.handle(action(Action::NewTab)).is_empty());
    let effects = app.take_refreshes();
    assert_eq!(reads_of(&effects, &local("/srv")), [Side::Left]);
    assert!(app.panel(Side::Left).wait().is_none(), "no dots");
    answer(
        &mut app,
        effects,
        &Listing::Dir(vec![dir("left"), dir("right")]),
    );
    assert_eq!(
        app.panel(Side::Left).name_under_cursor(),
        Some(&b"right"[..])
    );
}

#[test]
fn esc_does_not_stop_a_listing_the_user_did_not_ask_for() {
    let mut app = loaded();
    app.dir_changed(&local("/srv"));
    let effects = app.take_refreshes();
    app.handle(action(Action::Cancel));
    answer(
        &mut app,
        effects,
        &Listing::Dir(vec![dir("left"), dir("new"), dir("right")]),
    );
    assert_eq!(rows(&app), 4);
}

#[test]
fn hidden_tabs_read_a_directory_that_changed_once_they_show() {
    let mut app = loaded();
    app.handle(action(Action::NewTab));
    let srv = local("/srv");
    app.dir_changed(&srv);
    let effects = app.take_refreshes();
    let shown: Vec<PanelId> = effects
        .iter()
        .filter_map(|effect| match effect {
            Effect::List { panel, .. } => Some(*panel),
            _ => None,
        })
        .collect();
    assert_eq!(shown, [app.shown(Side::Left), app.shown(Side::Right)]);
    answer(&mut app, effects, &Listing::Dir(vec![dir("new")]));

    let effects = app.handle(action(Action::PrevTab));
    assert_eq!(
        reads_of(&effects, &srv),
        [Side::Left],
        "the hidden one, now"
    );
}

fn right_directory_missing(app: &mut App) {
    app.dir_changed(&local("/srv/right"));
    let effects = app.take_refreshes();
    assert_eq!(listings(&effects), [(Side::Right, local("/srv/right"))]);
    assert!(fail(app, effects, ListErrorKind::NotFound).is_empty());
}

#[test]
fn a_directory_gone_asks_as_r_does() {
    let mut app = two_directories();
    right_directory_missing(&mut app);
    let text = screen_of(&mut app, 12);
    assert!(
        shows_problem(
            &text,
            "Cannot open the directory",
            Some("/srv/right"),
            "no such"
        ),
        "{text}"
    );
    assert!(
        text.contains("{ Go up to parent }"),
        "the panel has nothing to show: {text}"
    );
}

#[test]
fn a_later_look_at_a_missing_directory_neither_reopens_the_dialog_nor_moves_its_focus() {
    let mut app = two_directories();
    right_directory_missing(&mut app);
    keys(&mut app, &["tab"]);
    right_directory_missing(&mut app);
    assert_eq!(
        app.dialogs[0].dialog.focused_button(),
        Some(Button::ChangePath)
    );
    keys(&mut app, &["esc"]);
    right_directory_missing(&mut app);
    assert!(app.dialogs.is_empty());

    // A successful listing in between makes it a new disappearance.
    app.dir_changed(&local("/srv/right"));
    let effects = app.take_refreshes();
    answer(&mut app, effects, &Listing::Dir(vec![file("new", 1)]));
    right_directory_missing(&mut app);
    assert_eq!(app.dialogs[0].dialog.focused_button(), Some(Button::Up));
}

#[test]
fn neither_a_new_tab_nor_the_one_revealed_reopens_the_missing_directory_dialog() {
    let mut app = two_directories();
    app.active = Side::Right;
    right_directory_missing(&mut app);
    keys(&mut app, &["esc"]);
    assert!(app.handle(action(Action::NewTab)).is_empty());
    right_directory_missing(&mut app);
    assert!(app.dialogs.is_empty());

    let effects = app.handle(action(Action::PrevTab));
    assert_eq!(listings(&effects), [(Side::Right, local("/srv/right"))]);
    assert!(fail(&mut app, effects, ListErrorKind::NotFound).is_empty());
    assert!(app.dialogs.is_empty());
}

#[test]
fn a_cancelled_climb_after_a_delete_leaves_the_missing_directory_to_report() {
    let mut app = two_directories();
    app.active = Side::Right;
    let effects = app.take_along(&local("/srv/right"), None);
    let up = fail(&mut app, effects, ListErrorKind::NotFound);
    assert_eq!(listings(&up), [(Side::Right, local("/srv"))]);
    assert!(app.dialogs.is_empty());
    keys(&mut app, &["esc"]);

    right_directory_missing(&mut app);
    assert_eq!(app.dialogs.len(), 1);
}

#[test]
fn reload_and_retry_still_report_a_missing_directory() {
    let mut app = two_directories();
    app.active = Side::Right;
    right_directory_missing(&mut app);
    keys(&mut app, &["esc"]);
    let effects = app.handle(action(Action::Reload));
    assert!(fail(&mut app, effects, ListErrorKind::NotFound).is_empty());
    assert_eq!(app.dialogs[0].dialog.focused_button(), Some(Button::Up));
    let retry = keys(&mut app, &["left", "enter"]);
    assert_eq!(listings(&retry), [(Side::Right, local("/srv/right"))]);
    assert!(fail(&mut app, retry, ListErrorKind::NotFound).is_empty());
    assert_eq!(app.dialogs[0].dialog.focused_button(), Some(Button::Up));
}

#[test]
fn panels_in_what_a_job_deletes_follow_it_rather_than_read_it_again() {
    let mut app = two_directories();
    app.handle(action(Action::Down));
    app.handle(action(Action::Delete));
    let (_, targets, _, _) = delete_job(app.handle(action(Action::Confirm)));
    assert_eq!(targets, [local("/srv/right")]);
    app.dir_changed(&local("/srv/right"));
    assert!(app.take_refreshes().is_empty());
    app.dir_changed(&local("/srv"));
    assert_eq!(
        reads_of(&app.take_refreshes(), &local("/srv")),
        [Side::Left]
    );
}

#[test]
fn a_directory_whose_changes_are_not_seen_is_marked_in_its_title_while_it_shows() {
    let mut app = two_directories();
    let _watched = app.take_watched();
    let right = || PathBuf::from("/srv/right");
    let titled = |app: &mut App, glyph: char| {
        screen_of(app, 12).contains(&format!("╔ {glyph} /srv/right ═"))
    };
    assert!(app.dir_watched(right(), false));
    assert!(!app.dir_watched(right(), false), "no change");
    let (unwatched, folder) = (app.theme.glyphs.unwatched, app.theme.glyphs.kinds.dir);
    assert!(titled(&mut app, unwatched));
    assert!(app.dir_watched(right(), true));
    assert!(titled(&mut app, folder));

    // Out of the panels, it is forgotten: watched again, it is seen until told otherwise.
    app.dir_watched(right(), false);
    app.active = Side::Right;
    let effects = app.handle(action(Action::Parent));
    answer(&mut app, effects, &Listing::Dir(vec![dir("right")]));
    assert!(app.take_watched().is_some());
    assert!(!app.dir_watched(right(), true), "forgotten");
}

#[test]
fn panels_watch_their_directories_local_by_their_volumes_and_on_connected_hosts() {
    let mut app = loaded();
    let srv = |network| Watched::Local {
        dir: PathBuf::from("/srv"),
        network,
    };
    let watched = |app: &mut App| {
        app.take_watched().map(|wanted| {
            wanted
                .into_iter()
                .map(|(watched, _)| watched)
                .collect::<Vec<_>>()
        })
    };
    assert_eq!(
        watched(&mut app),
        Some(vec![srv(false)]),
        "once for both panels"
    );
    assert_eq!(watched(&mut app), None, "unchanged");

    app.volumes = vec![noc_vfs::Volume {
        mount_point: PathBuf::from("/srv"),
        label: None,
        fs_type: Some("nfs".to_owned()),
        source: None,
        kind: noc_vfs::VolumeKind::Network,
        space: None,
    }];
    assert_eq!(watched(&mut app), Some(vec![srv(true)]));

    // Where a panel goes is watched from the start, as what it shows.
    app.handle(action(Action::Down));
    let effects = app.handle(action(Action::Enter));
    assert_eq!(listings(&effects), [(Side::Left, local("/srv/left"))]);
    let left = Watched::Local {
        dir: PathBuf::from("/srv/left"),
        network: true,
    };
    assert_eq!(watched(&mut app), Some(vec![srv(true), left]));

    // A host, while connected, with the handle of its connection.
    let (mut app, connection) = on_a_host();
    let wanted = app.take_watched().unwrap();
    let on_host = Watched::Remote {
        location: remote("web", "/home/deploy"),
        connection,
    };
    assert!(
        wanted
            .iter()
            .any(|(watched, handle)| *watched == on_host && handle.is_some()),
        "{wanted:?}"
    );
    app.closed("web", connection, Some("gone"));
    let watched = watched(&mut app).unwrap();
    assert!(!watched.contains(&on_host), "{watched:?}");
}

#[test]
fn what_changed_shows_until_its_time_is_over_and_goes_as_the_setting_turns_off() {
    let mut app = loaded();
    app.config.ui.highlight_changes = true;
    let srv = local("/srv");
    app.dir_changed(&srv);
    let effects = app.take_refreshes();
    answer(
        &mut app,
        effects,
        &Listing::Dir(vec![dir("left"), dir("new")]),
    );
    let start = Instant::now();
    let text = screen_at(&mut app, 12, start);
    assert!(text.contains("/right"), "in its place: {text}");
    assert_eq!(app.spin_due(start), Some(start + LIT), "as it goes");
    let text = screen_at(&mut app, 12, start + LIT);
    assert!(!text.contains("/right"), "{text}");
    assert_eq!(app.spin_due(start + LIT), None);

    // With animations, each frame of the fade.
    app.config.animations.changes = true;
    app.dir_changed(&srv);
    let effects = app.take_refreshes();
    answer(&mut app, effects, &Listing::Dir(vec![dir("left")]));
    screen_at(&mut app, 12, start);
    assert_eq!(app.spin_due(start), Some(start + HOLD));
    let fading = start + HOLD;
    assert_eq!(app.spin_due(fading), Some(fading + FADE_STEP));

    let old = app.config.clone();
    let mut new = old.clone();
    new.ui.highlight_changes = false;
    app.apply_config(old, new);
    assert_eq!(app.spin_due(fading), None, "forgotten");
    assert!(!screen_at(&mut app, 12, start).contains("/new"));
}
