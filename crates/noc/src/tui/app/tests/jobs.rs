use std::assert_matches;

use noc_ops::Tally;

use super::*;
use crate::tui::progress::{Found, Shade};

#[test]
fn f8_asks_deletes_and_reads_the_directory_again() {
    let mut app = loaded();
    app.handle(action(Action::Down));
    app.handle(action(Action::Delete));
    assert_eq!(app.context(), Context::Dialog);
    let text = screen(&mut app);
    assert!(
        text.contains("Delete directory \"left\" and everything in it?"),
        "{text}"
    );
    assert!(
        text.contains("{ Yes }"),
        "Yes is the default, as in mc: {text}"
    );
    let (id, targets, remote, _) = delete_job(app.handle(action(Action::Confirm)));
    assert_eq!((targets, remote), (vec![local("/srv/left")], false));

    assert_eq!(
        app.context(),
        Context::Dialog,
        "the job's window takes the keys"
    );
    let counting = JobEvent::Scanning {
        at: Instant::now(),
        found: Found {
            items: 3,
            dirs: 1,
            bytes: 2048,
            ..Found::default()
        },
    };
    app.job_event(id, counting);
    assert!(screen_of(&mut app, 12).contains("F: 2   D: 1 "));
    assert!(screen_of(&mut app, 12).contains("║ 2.0K "));
    let current = local("/srv/left/a");
    let progress = report(
        current,
        Counts {
            done: 1,
            total: 3,
            dirs: Some(Tally { done: 0, total: 1 }),
            bytes_done: 1024,
            bytes_total: 2048,
            ..Counts::default()
        },
    );
    app.job_event(id, progress);
    let text = screen_of(&mut app, 12);
    assert!(
        text.contains("/srv/left/a")
            && text.contains("║ F: 1/2   D: 0/1 ")
            && text.contains("║ 1.0K/2.0K "),
        "{text}"
    );
    // Its gauge follows the entries, with no time left: removing takes no longer for bytes.
    assert!(text.contains(" 33.3%") && !text.contains("ETA"), "{text}");

    // A failure waits for an answer: what failed, the path, and why, each on a line of its
    // own, with the code of the system; what to do about the failures after it; and Retry
    // first, the default, then Skip and Abort job.
    let (reply, mut decision) = oneshot::channel();
    let failed = JobEvent::Failed {
        at: Instant::now(),
        path: local("/srv/left/b"),
        step: Step::Remove,
        reason: Reason {
            text: "Permission denied".to_owned(),
            code: Some(Code::Os(13)),
        },
        retry: true,
        reply,
    };
    app.job_event(id, failed);
    let text = screen_of(&mut app, 20);
    assert!(
        shows_problem(
            &text,
            "Cannot delete",
            Some("/srv/left/b"),
            "Permission denied (errno 13)"
        ),
        "{text}"
    );
    assert!(text.contains("The rest: "), "{text}");
    assert!(text.contains("{ Retry } [ Skip ] [ Abort job ]"), "{text}");
    // Alt+t opens the list of the rest, where j goes down and Enter chooses.
    app.handle(Resolved::Hotkey('t'));
    assert!(
        screen_of(&mut app, 20).contains("Skip failures with the same code"),
        "a code to skip by"
    );
    app.handle(action(Action::Down));
    app.handle(action(Action::Down));
    app.handle(action(Action::Confirm));
    app.handle(Resolved::Hotkey('s'));
    let skip_same = Resolution {
        this: Decision::Skip,
        rest: Later::SkipSame,
    };
    assert_eq!(decision.try_recv(), Ok(skip_same));

    // Reports of other jobs change nothing; the end reads /srv again in both panels.
    assert!(
        app.job_event(id + 1, JobEvent::Finished { complete: true })
            .is_empty()
    );
    let effects = app.job_event(id, JobEvent::Finished { complete: true });
    assert_eq!(effects.len(), 2);
    assert_eq!(app.context(), Context::Panel);
}

#[test]
fn f8_names_what_it_deletes_and_no_keeps_it() {
    let (mut app, effects) = App::new(Path::new("/srv"), Path::new("/home/me"), &config());
    let entries = vec![file("a.txt", 1), file("b.txt", 2), dir("c")];
    answer(&mut app, effects, &Listing::Dir(entries));
    app.handle(action(Action::Delete));
    assert!(
        app.dialogs.is_empty(),
        "nothing on `..` where its directory is not known"
    );

    app.handle(action(Action::End));
    app.handle(action(Action::Delete));
    assert!(screen(&mut app).contains("Delete file \"b.txt\"?"));
    app.handle(action(Action::Right));
    assert!(app.handle(action(Action::Confirm)).is_empty(), "No");

    app.handle(action(Action::InvertMarks));
    app.handle(action(Action::Delete));
    assert!(screen(&mut app).contains("Delete 2 files?"));
    let (_, targets, _, _) = delete_job(app.handle(action(Action::Confirm)));
    assert_eq!(targets, [local("/srv/a.txt"), local("/srv/b.txt")]);
}

#[test]
fn f8_on_the_parent_row_deletes_the_directory_shown_and_its_panels_go_up() {
    let (mut app, effects) = App::new(Path::new("/srv/app"), Path::new("/home/me"), &config());
    answer_in(&mut app, effects, &Listing::Dir(vec![file("a", 1)]));
    app.handle(action(Action::Delete));
    let text = screen(&mut app);
    assert!(text.contains("Delete directory \"app\" and everything in it?"));
    // The cursor is on `..` in every directory it enters: Enter keeps it.
    assert!(text.contains("[ Yes ] { No }"), "{text}");
    assert!(app.handle(action(Action::Confirm)).is_empty(), "No");
    app.handle(action(Action::Delete));
    let (id, targets, _, _) = delete_job(app.handle(Resolved::Hotkey('y')));
    assert_eq!(targets, [local("/srv/app")]);
    // Both panels read it again, and go up once they find it gone, without a dialog.
    let effects = app.job_event(id, JobEvent::Finished { complete: true });
    let gone = local("/srv/app");
    assert_eq!(
        listings(&effects),
        [(Side::Left, gone.clone()), (Side::Right, gone)]
    );
    let effects = fail(&mut app, effects, ListErrorKind::NotFound);
    let up = local("/srv");
    assert_eq!(
        listings(&effects),
        [(Side::Left, up.clone()), (Side::Right, up)]
    );
    answer(&mut app, effects, &Listing::Dir(Vec::new()));
    assert_eq!(app.panel(Side::Left).location(), &local("/srv"));
    assert!(app.dialogs.is_empty());
}

#[test]
fn f8_takes_the_panels_in_the_directory_up_past_it() {
    let (mut app, effects) = App::new(Path::new("/srv/app/deep"), Path::new("/home/me"), &config());
    answer_in(&mut app, effects, &Listing::Dir(vec![file("a", 1)]));
    for listing in [vec![dir("deep")], vec![dir("app")]] {
        let effects = app.handle(action(Action::Parent));
        answer_in(&mut app, effects, &Listing::Dir(listing));
    }
    app.handle(action(Action::Delete));
    let (id, targets, _, _) = delete_job(app.handle(action(Action::Confirm)));
    assert_eq!(targets, [local("/srv/app")]);
    let effects = app.job_event(id, JobEvent::Finished { complete: true });
    assert_eq!(
        listings(&effects),
        [
            (Side::Right, local("/srv/app/deep")),
            (Side::Left, local("/srv")),
        ]
    );
    let (right, left): (Vec<Effect>, _) = effects.into_iter().partition(
        |effect| matches!(effect, Effect::List { panel, .. } if panel.side == Side::Right),
    );
    answer(&mut app, left, &Listing::Dir(Vec::new()));
    let effects = fail(&mut app, right, ListErrorKind::NotFound);
    assert_eq!(listings(&effects), [(Side::Right, local("/srv/app"))]);
    let effects = fail(&mut app, effects, ListErrorKind::NotFound);
    assert_eq!(listings(&effects), [(Side::Right, local("/srv"))]);
    answer(&mut app, effects, &Listing::Dir(Vec::new()));
    assert_eq!(app.panel(Side::Right).location(), &local("/srv"));
    assert!(app.dialogs.is_empty());
}

#[test]
fn a_job_that_ends_does_not_cancel_a_later_change_of_directory() {
    let (mut app, effects) = App::new(Path::new("/srv"), Path::new("/home/me"), &config());
    answer(&mut app, effects, &Listing::Dir(vec![file("a", 1)]));
    app.handle(action(Action::Down));
    app.handle(action(Action::Delete));
    let (id, ..) = delete_job(app.handle(action(Action::Confirm)));
    app.handle(Resolved::Hotkey('b'));
    app.handle(action(Action::GoToDir));
    type_text(&mut app, "/tmp");
    app.handle(action(Action::Confirm));

    // Only the other panel on the directory reads it again.
    let effects = app.job_event(id, JobEvent::Finished { complete: true });
    assert_eq!(listings(&effects), [(Side::Right, local("/srv"))]);
    assert_eq!(
        app.panel(Side::Left)
            .pending_request()
            .map(|request| request.location),
        Some(local("/tmp"))
    );
}

#[test]
fn pause_holds_a_job_and_resume_lets_it_go_on() {
    let mut app = loaded();
    app.handle(action(Action::Down));
    app.handle(action(Action::Delete));
    let Effect::Delete { pause, .. } = one(app.handle(action(Action::Confirm))) else {
        panic!("expected a delete job");
    };
    assert!(!*pause.borrow());
    app.handle(Resolved::Hotkey('p'));
    assert!(*pause.borrow());
    let text = screen_of(&mut app, 12);
    assert!(
        text.contains("Paused") && text.contains("[ Resume ]"),
        "{text}"
    );
    app.handle(Resolved::Hotkey('r'));
    assert!(!*pause.borrow());
    assert!(screen_of(&mut app, 12).contains("[ Pause ]"));

    // Behind the panels, the corner says so, and stands out.
    app.handle(Resolved::Hotkey('p'));
    app.handle(Resolved::Hotkey('b'));
    assert_eq!(app.context(), Context::Panel);
    assert!(screen(&mut app).contains(" 1 job 0.0%, 1 paused "));
    let colors = |style: ratatui::style::Style| (style.fg, style.bg);
    let style = style_of(&mut app, "1 job 0.0%, 1 paused");
    assert_eq!(colors(style), colors(app.theme.warning_title));
    assert!(style.add_modifier.contains(ratatui::style::Modifier::BOLD));
    app.handle(action(Action::Jobs));
    app.handle(Resolved::Hotkey('s'));
    app.handle(Resolved::Hotkey('r'));
    app.handle(Resolved::Hotkey('b'));
    assert!(screen(&mut app).contains(" 1 job 0.0% "));
    let style = style_of(&mut app, "1 job 0.0%");
    assert_eq!(colors(style), colors(app.theme.panel_title_active));
}

/// The style of the first cell of `text` on the screen drawn now.
fn style_of(app: &mut App, text: &str) -> ratatui::style::Style {
    let mut terminal = Terminal::new(TestBackend::new(160, 9)).unwrap();
    terminal
        .draw(|frame| app.render(frame, Instant::now(), &TimeZone::UTC))
        .unwrap();
    let buffer = terminal.backend().buffer();
    for y in 0..buffer.area.height {
        let cells: Vec<&str> = (0..buffer.area.width)
            .map(|x| buffer[(x, y)].symbol())
            .collect();
        let line = cells.concat();
        if let Some(at) = line.find(text) {
            let x = u16::try_from(line[..at].chars().count()).unwrap();
            return buffer[(x, y)].style();
        }
    }
    panic!("{text:?} not drawn");
}

#[test]
fn a_job_behind_the_panels_that_asks_says_so_in_the_list() {
    let mut app = loaded();
    app.handle(action(Action::Down));
    app.handle(action(Action::Delete));
    let (id, _, _, _) = delete_job(app.handle(action(Action::Confirm)));
    app.handle(action(Action::Confirm));
    let counts = Counts {
        done: 1,
        total: 2,
        ..Counts::default()
    };
    app.job_event(id, report(local("/srv/left/a"), counts));
    let state = |app: &App| {
        let rows = app.job_rows();
        (rows[0].state.clone(), rows[0].shade)
    };
    assert_eq!(state(&app), ("50.0%".to_owned(), Shade::Plain));
    let (reply, _decision) = oneshot::channel();
    app.job_event(id, failed(local("/srv/left/b"), "busy".to_owned(), reply));
    assert_eq!(state(&app), ("asking".to_owned(), Shade::Warning));
    assert!(screen(&mut app).contains(" 1 job 50.0%, 1 asking "));
    app.handle(Resolved::Hotkey('s'));
    assert_eq!(state(&app), ("50.0%".to_owned(), Shade::Plain), "answered");
    assert!(screen(&mut app).contains(" 1 job 50.0% "));
}

#[test]
fn esc_aborts_a_job_once_asked_and_its_questions_go_with_it() {
    let mut app = loaded();
    app.handle(action(Action::Down));
    app.handle(action(Action::Delete));
    let (id, _, _, cancel) = delete_job(app.handle(action(Action::Confirm)));
    // Esc asks first, with No as the default, which lets the job go on; so does Esc there.
    app.handle(action(Action::Cancel));
    let text = screen_of(&mut app, 12);
    assert!(text.contains("Abort the job?"), "{text}");
    assert!(text.contains("[ Yes ] { No }"), "{text}");
    app.handle(action(Action::Confirm));
    app.handle(action(Action::Cancel));
    app.handle(action(Action::Cancel));
    assert!(!cancel.is_cancelled());
    assert!(app.in_front().is_some(), "its window is back");
    app.handle(action(Action::Cancel));
    app.handle(Resolved::Hotkey('y'));
    assert!(cancel.is_cancelled());
    assert!(screen(&mut app).contains("Aborting"));
    app.handle(action(Action::Cancel));
    assert!(app.dialogs.is_empty(), "no question while it aborts");

    let (reply, mut decision) = oneshot::channel();
    let path = local("/srv/left/x");
    let error = "busy".to_owned();
    app.job_event(id, failed(path, error, reply));
    assert!(
        app.dialogs.is_empty(),
        "a late failure cannot ask after Abort"
    );
    app.job_event(id, JobEvent::Finished { complete: true });
    assert_eq!(
        app.context(),
        Context::Panel,
        "the question went with the job"
    );
    assert!(decision.try_recv().is_err());

    // Esc in a failure answers Abort job.
    app.handle(action(Action::Delete));
    let (id, _, _, _) = delete_job(app.handle(action(Action::Confirm)));
    let (reply, mut decision) = oneshot::channel();
    let path = local("/srv/left/y");
    let error = "busy".to_owned();
    app.job_event(id, failed(path, error, reply));
    app.handle(action(Action::Cancel));
    assert_eq!(decision.try_recv(), Ok(Resolution::once(Decision::Abort)));
    app.job_event(id, JobEvent::Finished { complete: false });

    // A job that ends while Abort asks takes the question with it.
    app.handle(action(Action::Delete));
    let (id, _, _, _) = delete_job(app.handle(action(Action::Confirm)));
    app.handle(action(Action::Cancel));
    assert_eq!(app.dialogs.len(), 1);
    app.job_event(id, JobEvent::Finished { complete: true });
    assert_eq!(app.context(), Context::Panel);
}

#[test]
fn an_unanswered_ownership_change_stays_visible_after_abort_and_job_cleanup() {
    let mut app = loaded();
    let Effect::CheckOwner { id, cancel, .. } = one(keys(
        &mut app,
        &["j", "f", "shift-e", "alt-w", "1", "enter"],
    )) else {
        panic!("expected an owner check");
    };
    let owner = noc_ops::Ownership {
        uid: Some(1),
        gid: None,
    };
    let Effect::Chmod { id, cancel, .. } = one(app.owner_checked(id, Ok(owner), &cancel)) else {
        panic!("expected an attributes job");
    };
    let path = local("/srv/left");
    let cause = noc_vfs::VfsError::PermissionDenied("left".to_owned(), Some(Code::Os(13)));
    let error = noc_vfs::VfsError::OwnershipChanged(Box::new(cause));
    let reason = crate::tui::describe::vfs_reason(&error);
    let (reply, mut answer) = oneshot::channel();
    keys(&mut app, &["esc"]);
    app.job_event(
        id,
        JobEvent::Failed {
            at: Instant::now(),
            path: path.clone(),
            step: Step::SetAttributes,
            reason: reason.clone(),
            retry: false,
            reply,
        },
    );
    assert!(screen_of(&mut app, 16).contains("Abort the job?"));
    keys(&mut app, &["alt-y"]);
    assert!(cancel.is_cancelled());
    assert_matches!(answer.try_recv(), Err(oneshot::error::TryRecvError::Closed));
    app.job_event(id, JobEvent::OwnershipChanged { path, reason });
    app.job_event(id, JobEvent::Finished { complete: false });
    let text = screen_of(&mut app, 16);
    assert!(
        shows_problem(
            &text,
            "Cannot set the attributes of",
            Some("/srv/left"),
            "Ownership changed"
        ),
        "{text}"
    );
    assert!(text.contains("Permission denied"), "{text}");
    assert!(text.contains("(errno 13)"), "{text}");
    assert!(text.contains("{ OK }") && !text.contains("Retry") && !text.contains("Abort job"));
    keys(&mut app, &["enter"]);
    assert_eq!(app.context(), Context::Panel);
}

#[test]
fn f10_still_closes_a_dialog_over_a_stopping_job() {
    let mut app = loaded();
    let (id, ..) = delete_job(keys(&mut app, &["j", "f8", "enter"]));
    let (x, y) = find(&mut app, "10Cancel");
    press(&mut app, Press::Click, x, y);
    assert!(screen_of(&mut app, 12).contains("Abort the job?"));
    keys(&mut app, &["alt-y"]);
    assert!(!screen_of(&mut app, 12).contains("10Cancel"));
    assert!(press(&mut app, Press::Click, x, y).is_empty());
    assert_eq!(app.front(), Front::Job);

    app.show_error("Disk full");
    let (x, y) = find(&mut app, "10Cancel");
    press(&mut app, Press::Click, x, y);
    assert_eq!(app.front(), Front::Job);
    assert_eq!(app.fkey_actions()[9], None);
    app.job_event(id, JobEvent::Finished { complete: false });
    assert!(screen(&mut app).contains("10Quit"));
}

#[test]
fn enter_sends_a_job_to_the_background_where_others_join_it() {
    let mut app = loaded();
    app.handle(action(Action::Down));
    app.handle(action(Action::Delete));
    let (first, _, _, cancel) = delete_job(app.handle(action(Action::Confirm)));
    app.handle(action(Action::Confirm));
    assert!(!cancel.is_cancelled());
    assert_eq!(app.context(), Context::Panel, "the panels take the keys");
    let progress = report(
        local("/srv/left/a"),
        Counts {
            done: 1,
            total: 4,
            ..Counts::default()
        },
    );
    app.job_event(first, progress);
    let text = screen(&mut app);
    assert!(text.contains(" 1 job 25.0% ╗"), "{text}");

    // Another job starts in front, and goes behind too.
    app.handle(action(Action::Down));
    app.handle(action(Action::Delete));
    let (second, _, _, _) = delete_job(app.handle(action(Action::Confirm)));
    assert_eq!(app.context(), Context::Dialog);
    app.handle(action(Action::Confirm));
    assert!(screen(&mut app).contains(" 2 jobs 12.5% "));

    // A question from behind shows over the panels.
    let (reply, mut decision) = oneshot::channel();
    let path = local("/srv/right/x");
    let error = "busy".to_owned();
    app.job_event(second, failed(path, error, reply));
    assert_eq!(app.context(), Context::Dialog);
    app.handle(action(Action::Confirm));
    assert_eq!(decision.try_recv(), Ok(Resolution::once(Decision::Retry)));

    // F10 asks while jobs run; No, the default, goes on.
    app.handle(action(Action::Quit));
    let text = screen_of(&mut app, 12);
    assert!(
        text.contains("2 jobs are still running. Quit and stop them?"),
        "{text}"
    );
    app.handle(action(Action::Confirm));
    assert!(!app.quits());

    // A job that ends reads its directory again.
    let effects = app.job_event(first, JobEvent::Finished { complete: true });
    assert_eq!(effects.len(), 2, "both panels show /srv");
    assert!(screen(&mut app).contains(" 1 job 0.0% "));
    app.job_event(second, JobEvent::Finished { complete: true });
    assert!(!screen(&mut app).contains(" job"));
    app.handle(action(Action::Quit));
    let text = screen_of(&mut app, 12);
    assert!(text.contains("Quit Noon Commander?"), "{text}");
    app.handle(action(Action::Confirm));
    assert!(app.quits(), "Yes, the default, quits");
}

#[test]
fn a_job_in_the_background_draws_when_its_percentage_changes() {
    let mut app = loaded();
    app.handle(action(Action::Down));
    app.handle(action(Action::Delete));
    let (id, _, _, _) = delete_job(app.handle(action(Action::Confirm)));
    let changes = |app: &mut App, done| {
        let progress = report(
            local("/srv/left/a"),
            Counts {
                done,
                total: 10_000,
                ..Counts::default()
            },
        );
        let (effects, changes) = app.job_report(id, progress);
        assert!(effects.is_empty());
        changes
    };
    assert!(changes(&mut app, 1), "its window shows every report");
    assert!(changes(&mut app, 2));

    app.handle(action(Action::Confirm));
    assert!(screen(&mut app).contains(" 1 job 0.0% "));
    assert!(!changes(&mut app, 3), "still 0.0%");
    assert!(changes(&mut app, 10));
    assert!(screen(&mut app).contains(" 1 job 0.1% "));
    assert!(!changes(&mut app, 11));

    app.handle(action(Action::Jobs));
    assert!(
        !changes(&mut app, 12),
        "its row shows 0.1%, as the corner does"
    );
    app.handle(action(Action::Cancel));
    assert!(app.jobs_list.is_none());
    assert!(!changes(&mut app, 13));

    let (_, changes) = app.job_report(id, JobEvent::Finished { complete: true });
    assert!(changes, "its end shows");
}

#[test]
fn the_list_of_jobs_draws_for_a_job_behind_only_when_its_row_changes() {
    let mut app = two_directories();
    app.handle(action(Action::Copy));
    let (id, ..) = copy_job(app.handle(action(Action::Confirm)));
    app.handle(action(Action::Confirm));
    app.handle(action(Action::Jobs));
    let changes = |app: &mut App, current: &str, done, bytes_total| {
        let progress = report(
            local(current),
            Counts {
                done,
                total: 10_000,
                bytes_total,
                ..Counts::default()
            },
        );
        app.job_report(id, progress).1
    };
    assert!(changes(&mut app, "/srv/left/a", 1, 0), "counted, it works");
    assert!(
        !changes(&mut app, "/srv/left/a", 2, 0),
        "its row shows no count"
    );
    assert!(changes(&mut app, "/srv/left/b", 3, 0), "the entry at hand");
    assert_eq!(app.spin_due(Instant::now()), None, "its row shows no time");
    changes(&mut app, "/srv/left/b", 3, 1024);
    assert!(
        app.spin_due(Instant::now()).is_some(),
        "the time left shows"
    );
}

#[test]
fn a_job_in_front_draws_only_when_its_window_changes() {
    const MIB: u64 = 1024 * 1024;
    let mut app = two_directories();
    app.handle(action(Action::Copy));
    let (id, ..) = copy_job(app.handle(action(Action::Confirm)));
    let mut changes = |done, bytes_done| {
        let progress = report(
            local("/srv/left/a"),
            Counts {
                done,
                total: 2,
                bytes_done,
                bytes_total: 100 * MIB,
                bytes_copied: bytes_done,
                ..Counts::default()
            },
        );
        app.job_report(id, progress).1
    };
    assert!(changes(0, 20 * MIB), "how far it is shows");
    assert!(!changes(0, 20 * MIB + 1_000), "still 20.0M/100M, 20.0%");
    assert!(changes(0, 20 * MIB + 200 * 1024), "20.2M");
    assert!(changes(1, 20 * MIB + 200 * 1024), "1/2");
}

#[test]
fn the_clock_of_a_job_stands_while_its_question_is_open() {
    let mut app = loaded();
    app.handle(action(Action::Down));
    app.handle(action(Action::Delete));
    let (first, _, _, _) = delete_job(app.handle(action(Action::Confirm)));
    // The first goes behind the panels, and the second stays in front.
    app.handle(action(Action::Confirm));
    app.handle(action(Action::Down));
    app.handle(action(Action::Delete));
    let (second, _, _, _) = delete_job(app.handle(action(Action::Confirm)));
    let ticking = |app: &App, id| {
        let job = app.jobs.iter().find(|job| job.id == id).unwrap();
        job.view.ticking()
    };
    for id in [first, second] {
        let progress = report(
            local("/srv/left/a"),
            Counts {
                done: 1,
                total: 4,
                ..Counts::default()
            },
        );
        app.job_event(id, progress);
    }
    assert!(ticking(&app, first) && ticking(&app, second));
    let now = Instant::now();
    let due = app.spin_due(now).unwrap();
    assert!(
        due > now && due <= now + Duration::from_millis(500),
        "the time in front shows 0:01 from half a second on"
    );

    // Both ask; the question of the second waits behind that of the first.
    let mut decisions = Vec::new();
    for id in [first, second] {
        let (reply, decision) = oneshot::channel();
        let path = local("/srv/left/b");
        let error = "busy".to_owned();
        app.job_event(id, failed(path, error, reply));
        decisions.push(decision);
    }
    assert!(!ticking(&app, first) && !ticking(&app, second));
    assert!(app.spin_due(now).is_none(), "nothing moves while they wait");

    app.handle(action(Action::Confirm));
    assert_eq!(
        decisions[0].try_recv(),
        Ok(Resolution::once(Decision::Retry))
    );
    assert!(ticking(&app, first), "the first goes on");
    assert!(
        !ticking(&app, second),
        "the second still waits for its answer"
    );
    app.handle(action(Action::Confirm));
    assert!(ticking(&app, second));

    // A taken name stops it as well.
    let (reply, _conflict) = oneshot::channel();
    let mut metadata = dir("a").metadata;
    metadata.kind = FileKind::File;
    let taken = TakenName {
        source: local("/srv/left/a"),
        target: local("/srv/right/a"),
        source_metadata: metadata.clone(),
        target_metadata: metadata,
        free: b"a_2".to_vec(),
        reply,
    };
    let exists = JobEvent::Exists {
        at: Instant::now(),
        taken: Box::new(taken),
    };
    app.job_event(second, exists);
    assert!(!ticking(&app, second));
    app.handle(action(Action::Cancel));
    assert!(ticking(&app, second));
}

#[test]
fn a_job_counts_its_reports_and_questions_at_the_times_it_made_them() {
    const MIB: u64 = 1024 * 1024;
    let mut app = two_directories();
    app.handle(action(Action::Copy));
    let (id, ..) = copy_job(app.handle(action(Action::Confirm)));
    // Twenty seconds of work at a mebibyte a second that began half a minute ago, taken
    // only now, as by an event loop held up, in batches of eight reports: no stall, and
    // 20 MiB left.
    let start = Instant::now().checked_sub(Duration::from_secs(30)).unwrap();
    let at = |millis| start + Duration::from_millis(millis);
    let reports: Vec<(Instant, Counts)> = (0..=80)
        .map(|tick| {
            let bytes = tick * MIB / 4;
            let counts = Counts {
                total: 1,
                bytes_done: bytes,
                bytes_total: 40 * MIB,
                bytes_copied: bytes,
                ..Counts::default()
            };
            (at(250 * tick), counts)
        })
        .collect();
    for batch in reports.chunks(8) {
        let current = local("/srv/left/a");
        let reports = batch.to_vec();
        let event = JobEvent::Progress {
            current,
            target: None,
            reports,
        };
        app.job_event(id, event);
    }
    let text = screen_at(&mut app, 14, at(20_000));
    assert!(text.contains(" Time: 0:20 ║"), "{text}");
    assert!(text.contains(" ETA: 0:20 ║"), "{text}");

    // A question it asked at 25 seconds, answered at once at 30, stopped its clock at 25.
    let (reply, _decision) = oneshot::channel();
    let failed = JobEvent::Failed {
        at: at(25_000),
        path: local("/srv/left/a"),
        step: Step::Read,
        reason: "busy".to_owned().into(),
        retry: true,
        reply,
    };
    app.job_event(id, failed);
    app.handle(action(Action::Confirm));
    let text = screen_at(&mut app, 14, at(30_000));
    assert!(text.contains("Time: 0:25"), "{text}");
}

#[test]
fn jobs_wait_their_turn() {
    let mut app = loaded();
    app.parallel_jobs = 1;
    app.handle(action(Action::Down));
    app.handle(action(Action::Delete));
    let (first, _, _, _) = delete_job(app.handle(action(Action::Confirm)));
    app.handle(action(Action::Confirm));
    app.handle(action(Action::Down));
    app.handle(action(Action::Delete));
    assert!(app.handle(action(Action::Confirm)).is_empty(), "it waits");
    let text = screen_of(&mut app, 12);
    assert!(text.contains("Waiting for other jobs to finish"), "{text}");
    app.handle(action(Action::Confirm));
    assert!(screen(&mut app).contains(" 2 jobs 0.0% "));

    // A third waits too; Abort asks first, as it does of one that runs: No lets it wait, and Yes
    // takes it away.
    app.handle(action(Action::Delete));
    assert!(app.handle(action(Action::Confirm)).is_empty());
    app.handle(action(Action::Cancel));
    let text = screen_of(&mut app, 12);
    assert!(text.contains("It has not started yet."), "{text}");
    assert!(text.contains("[ Yes ] { No }"), "{text}");
    app.handle(action(Action::Confirm));
    assert_eq!(app.jobs.len(), 3);
    assert!(app.in_front().is_some(), "its window is back");
    app.handle(action(Action::Cancel));
    app.handle(Resolved::Hotkey('y'));
    assert_eq!(app.context(), Context::Panel);
    assert_eq!(app.jobs.len(), 2);

    // Abort of the second, which waits, asks again once it starts, about one that runs, with
    // No as the default again.
    app.handle(action(Action::Jobs));
    app.handle(action(Action::Down));
    app.handle(Resolved::Hotkey('a'));
    assert!(screen_of(&mut app, 12).contains("It has not started yet."));
    app.handle(action(Action::Left));

    // When the first ends, the second starts.
    let effects = app.job_event(first, JobEvent::Finished { complete: true });
    let started = deletes(&effects);
    assert_eq!(started.len(), 1, "{effects:?}");
    let (second, targets) = &started[0];
    assert_eq!(targets, &[local("/srv/right")]);
    let text = screen_of(&mut app, 12);
    assert!(text.contains("What it has done is not undone."), "{text}");
    assert!(text.contains("[ Yes ] { No }"), "{text}");
    app.handle(action(Action::Confirm));
    assert!(!app.jobs[0].cancel.is_cancelled(), "No lets it go on");
    let effects = app.job_event(*second, JobEvent::Finished { complete: true });
    assert_eq!(deletes(&effects), [] as [(u64, Vec<Location>); 0]);
    assert!(app.jobs.is_empty());
}

#[test]
fn f_j_with_no_jobs_accepts_only_ok() {
    let mut app = loaded();
    assert!(keys(&mut app, &["f", "j", "enter"]).is_empty());
    assert_eq!(app.context(), Context::Panel);

    keys(&mut app, &["f", "j"]);
    for button in ["Show progress", "Abort"] {
        let (x, y) = find(&mut app, button);
        assert!(press(&mut app, Press::Click, x, y).is_empty());
    }
    let (x, y) = find(&mut app, "{ OK }");
    press(&mut app, Press::Click, x, y);
    assert_eq!(app.context(), Context::Panel);
}

#[test]
fn a_click_before_redraw_is_ignored_when_the_last_job_finishes() {
    // Without Pause, OK takes the old index of Abort and its own old index is out of bounds.
    for button in ["Abort", "OK"] {
        let mut app = loaded();
        let (id, ..) = delete_job(keys(&mut app, &["j", "f8", "enter"]));
        keys(&mut app, &["enter", "f", "j"]);
        let (x, y) = find(&mut app, button);
        app.job_event(id, JobEvent::Finished { complete: true });
        assert!(press(&mut app, Press::Click, x, y).is_empty());
        let text = screen_of(&mut app, 12);
        assert!(
            text.contains("[ Show progress ] [ Abort ] { OK }"),
            "{button}: {text}"
        );
        keys(&mut app, &["enter"]);
        assert_eq!(app.context(), Context::Panel);
    }
}

#[test]
fn a_click_before_redraw_cannot_pause_the_next_job() {
    let mut app = loaded();
    let (first, ..) = delete_job(keys(&mut app, &["j", "f8", "enter"]));
    let (second, ..) = delete_job(keys(&mut app, &["enter", "j", "f8", "enter"]));
    keys(&mut app, &["enter", "f", "j"]);
    let (x, y) = find(&mut app, "Pause");
    app.job_event(first, JobEvent::Finished { complete: true });
    press(&mut app, Press::Click, x, y);
    assert_eq!(app.jobs[0].id, second);
    assert!(!*app.jobs[0].pause.borrow());

    let (x, y) = find(&mut app, "Pause");
    press(&mut app, Press::Click, x, y);
    assert!(*app.jobs[0].pause.borrow());
}

#[test]
fn ctrl_x_j_lists_the_jobs_to_show_or_abort() {
    let mut app = loaded();
    app.parallel_jobs = 1;
    app.handle(action(Action::Jobs));
    assert!(screen_of(&mut app, 12).contains("No jobs are running."));
    app.handle(action(Action::Cancel));
    assert_eq!(app.context(), Context::Panel);

    // Two jobs behind the panels, the second waiting.
    app.handle(action(Action::Down));
    app.handle(action(Action::Delete));
    let (first, _, _, cancel) = delete_job(app.handle(action(Action::Confirm)));
    app.handle(action(Action::Confirm));
    app.handle(action(Action::Down));
    app.handle(action(Action::Delete));
    app.handle(action(Action::Confirm));
    app.handle(action(Action::Confirm));
    let progress = report(
        local("/srv/left/a"),
        Counts {
            done: 1,
            total: 2,
            ..Counts::default()
        },
    );
    app.job_event(first, progress);
    app.handle(action(Action::Jobs));
    assert_eq!(app.context(), Context::Dialog);
    let text = screen_of(&mut app, 12);
    assert!(
        text.contains("Delete") && text.contains("50.0%") && text.contains("/srv/left/a"),
        "{text}"
    );
    assert!(text.contains("waiting"), "{text}");
    assert!(
        text.contains("{ Show progress } [ Pause ] [ Abort ] [ OK ]"),
        "{text}"
    );

    // Pause holds the selected job, and Resume, in its place, lets it go on; the list stays.
    app.handle(Resolved::Hotkey('p'));
    let text = screen_of(&mut app, 12);
    assert!(
        text.contains("paused") && text.contains("[ Resume ]"),
        "{text}"
    );
    let held = |app: &App, id| {
        app.jobs
            .iter()
            .any(|job| job.id == id && *job.pause.borrow())
    };
    assert!(held(&app, first));
    app.handle(Resolved::Hotkey('r'));
    assert!(!held(&app, first));
    assert!(screen_of(&mut app, 12).contains("[ Pause ]"));

    // Abort asks before it takes the waiting one away, as before it stops the running one.
    // Right leaves the rows for Show progress, then goes to Pause and Abort. `3l` reaches Abort.
    keys(&mut app, &["j", "3", "l", "enter"]);
    assert!(screen_of(&mut app, 12).contains("It has not started yet."));
    app.handle(Resolved::Hotkey('y'));
    assert_eq!(app.jobs.len(), 1);
    app.handle(action(Action::Confirm));
    assert!(screen_of(&mut app, 12).contains("What it has done is not undone."));
    app.handle(Resolved::Hotkey('y'));
    assert!(cancel.is_cancelled());
    // Pause disappears and disabling Abort returns the focus to Show progress.
    let text = screen_of(&mut app, 12);
    assert!(text.contains("aborting"), "{text}");
    assert!(
        text.contains("{ Show progress } [ Abort ] [ OK ]"),
        "{text}"
    );
    app.handle(Resolved::Hotkey('p'));
    assert!(!held(&app, first), "nothing to pause");

    // Show progress brings it to the front, in place of the list.
    app.handle(action(Action::Confirm));
    assert!(app.jobs_list.is_none());
    assert!(app.in_front().is_some());
    assert!(screen_of(&mut app, 12).contains("Aborting…"));
    app.handle(action(Action::Confirm));
    assert_eq!(app.context(), Context::Panel);
}

#[test]
fn a_host_given_up_makes_room_and_f4_never_waits() {
    let (mut app, connection) = on_a_host();
    app.parallel_jobs = 1;
    app.handle(action(Action::Delete));
    delete_job(app.handle(action(Action::Confirm)));
    app.handle(action(Action::Confirm));
    let (id, ..) = selected_copy(f4(&mut app));
    app.job_event(id, JobEvent::Finished { complete: false });

    // A local job waits behind the one on the host, and starts when the host goes.
    let effects = enter_host(&mut app, Side::Right, 0);
    answer(&mut app, effects, &Listing::Dir(vec![file("a", 1)]));
    app.handle(action(Action::FocusRight));
    app.handle(action(Action::Down));
    app.handle(action(Action::Delete));
    assert!(app.handle(action(Action::Confirm)).is_empty());
    app.handle(action(Action::Confirm));
    // A lost host keeps its job, which waits for it.
    assert!(
        app.closed("web", connection, Some("Broken pipe"))
            .is_empty()
    );
    assert_eq!(app.jobs.len(), 2);
    // Cancel in Connection gives it up, and the job with it, once asked.
    app.handle(action(Action::Cancel));
    let effects = app.handle(Resolved::Hotkey('y'));
    assert_eq!(deletes(&effects).len(), 1, "{effects:?}");
    assert_eq!(app.jobs.len(), 1);
}

#[test]
fn quitting_stops_the_jobs_and_yes_quits() {
    let mut app = loaded();
    app.handle(action(Action::Down));
    app.handle(action(Action::Delete));
    let (_, _, _, cancel) = delete_job(app.handle(action(Action::Confirm)));
    app.handle(action(Action::Confirm));
    app.handle(action(Action::Quit));
    assert!(screen_of(&mut app, 12).contains("1 job is still running. Quit and stop it?"));
    app.handle(action(Action::Left));
    app.handle(action(Action::Confirm));
    assert!(app.quits());
    assert!(!cancel.is_cancelled(), "not before the loop stops them");
    app.stop_jobs();
    assert!(cancel.is_cancelled());
}

#[test]
fn a_job_on_a_lost_host_waits_for_it_and_goes_on() {
    let mut app = at_slash();
    let Effect::Connect { connection, .. } = one(enter_host(&mut app, Side::Left, 1)) else {
        panic!("expected a connection");
    };
    let (handle, _requests) = HostHandle::channel();
    let effects = app.connected("web", connection, handle);
    answer(
        &mut app,
        effects,
        &Listing::Dir(vec![dir("www"), dir("old")]),
    );
    app.handle(action(Action::Down));
    app.handle(action(Action::Delete));
    let (id, targets, through_host, cancel) = delete_job(app.handle(action(Action::Confirm)));
    assert_eq!(targets, [remote("web", "www")]);
    assert!(through_host, "through a link to the host");
    let www = remote("web", "www");

    // A failure that came as the connection went asks, until the host is known to be lost.
    let (reply, mut first) = oneshot::channel();
    app.job_event(id, failed(www.clone(), "Broken pipe".to_owned(), reply));
    assert_matches!(
        app.dialogs.front().map(|open| &open.purpose),
        Some(Purpose::Failure { .. })
    );
    let effects = app.closed("web", connection, Some("Broken pipe"));
    assert!(effects.is_empty(), "the panel waits for an answer");
    assert_eq!(app.jobs.len(), 1, "the job waits");
    assert_eq!(app.dialogs.len(), 1, "no question about the job");
    assert_matches!(
        app.dialogs.front().map(|open| &open.purpose),
        Some(Purpose::Reconnect { .. })
    );
    let text = screen_of(&mut app, 16);
    assert!(text.contains("Lost the connection to web"), "{text}");
    // One that comes while it is lost waits too, without asking.
    let (reply, mut second) = oneshot::channel();
    app.job_event(id, failed(www.clone(), "Broken pipe".to_owned(), reply));
    assert_eq!(app.dialogs.len(), 1);
    assert!(first.try_recv().is_err(), "dropped for the later one");

    // Retry connects; once connected, the job tries again.
    let Effect::Connect { connection, .. } = one(app.handle(action(Action::Confirm))) else {
        panic!("expected a connection");
    };
    assert!(second.try_recv().is_err(), "not before the host is back");
    assert!(screen_of(&mut app, 16).contains("Waiting for web to connect…"));
    assert_eq!(app.jobs[0].view.summary(Instant::now()).state, "offline");
    let (handle, _requests) = HostHandle::channel();
    app.connected("web", connection, handle);
    assert_eq!(second.try_recv(), Ok(Resolution::once(Decision::Retry)));
    assert!(app.dialogs.is_empty());
    assert!(!cancel.is_cancelled());

    // Given up, a host takes its jobs with it, once asked; No, the default, gives Connection
    // back.
    app.closed("web", connection, Some("Broken pipe"));
    app.handle(action(Action::Cancel));
    let text = screen_of(&mut app, 16);
    assert!(
        text.contains("1 job is running on web. Disconnect and stop it?"),
        "{text}"
    );
    app.handle(action(Action::Confirm));
    assert_matches!(
        app.dialogs.front().map(|open| &open.purpose),
        Some(Purpose::Reconnect { .. })
    );
    assert_eq!(app.jobs.len(), 1);
    app.handle(action(Action::Cancel));
    app.handle(Resolved::Hotkey('y'));
    assert!(app.jobs.is_empty());
    assert!(cancel.is_cancelled());
    assert!(app.dialogs.is_empty());
}

#[test]
fn reconnect_never_retries_removing_a_changed_source() {
    for offline in [false, true] {
        let (mut app, connection) = on_a_host();
        app.handle(action(Action::Move));
        let (id, sources, ..) = copy_job(app.handle(action(Action::Confirm)));
        let path = sources[0].clone();
        let counts = Counts {
            total: 1,
            ..Counts::default()
        };
        app.job_event(id, report(path.clone(), counts));
        if offline {
            app.closed("web", connection, Some("Broken pipe"));
        }
        let (reply, mut decision) = oneshot::channel();
        let changed = JobEvent::Failed {
            at: Instant::now(),
            path,
            step: Step::Remove,
            reason: "Changed".to_owned().into(),
            retry: false,
            reply,
        };
        app.job_event(id, changed);
        if !offline {
            app.closed("web", connection, Some("Broken pipe"));
        }
        let Effect::Connect { connection, .. } = one(app.handle(action(Action::Confirm))) else {
            panic!("expected a connection");
        };
        let (handle, _requests) = HostHandle::channel();
        app.connected("web", connection, handle);
        let text = screen_of(&mut app, 16);
        assert!(
            text.contains("Changed") && !text.contains("Retry"),
            "{text}"
        );
        app.handle(action(Action::Confirm));
        assert_eq!(decision.try_recv(), Ok(Resolution::once(Decision::Abort)));
    }
}

#[test]
fn a_job_on_a_silent_host_goes_on_through_the_next_connection_after_reconnect() {
    let mut app = at_slash();
    let Effect::Connect { connection, .. } = one(enter_host(&mut app, Side::Left, 1)) else {
        panic!("expected a connection");
    };
    let (handle, _requests) = HostHandle::channel();
    let effects = app.connected("web", connection, handle);
    answer(&mut app, effects, &Listing::Dir(vec![dir("www")]));
    app.handle(action(Action::Delete));
    let (id, _, _, cancel) = delete_job(app.handle(action(Action::Confirm)));

    // Its window says that the host does not answer, and for how long, until it does.
    let since = Instant::now();
    let later = since + Duration::from_secs(25);
    app.quiet("web", connection, since);
    let text = screen_at(&mut app, 16, later);
    assert!(text.contains("web has not answered for 0:25"), "{text}");
    app.heard("web", connection);
    assert!(!screen_at(&mut app, 16, later).contains("has not answered"));

    app.quiet("web", connection, since);
    app.silent("web", connection, 60);
    let Effect::Connect { connection, .. } = one(app.handle(action(Action::Confirm))) else {
        panic!("expected a new connection");
    };
    // What waited on the old connection fails as it ends; the job waits, without asking.
    let (reply, mut held) = oneshot::channel();
    let www = remote("web", "www");
    app.job_event(id, failed(www, "Connection closed".to_owned(), reply));
    assert!(app.dialogs.is_empty());
    assert!(screen_of(&mut app, 16).contains("Waiting for web to connect…"));
    let (handle, _requests) = HostHandle::channel();
    app.connected("web", connection, handle);
    assert_eq!(held.try_recv(), Ok(Resolution::once(Decision::Retry)));
    assert!(!cancel.is_cancelled());
    let text = screen_at(&mut app, 16, later);
    assert!(
        !text.contains("has not answered"),
        "the next connection is new: {text}"
    );

    // F10 asks before disconnecting and stopping the job. A reply dismisses both questions.
    app.silent("web", connection, 60);
    keys(&mut app, &["f10"]);
    assert!(screen_of(&mut app, 16).contains("1 job is running on web."));
    let (x, y) = find(&mut app, "10Cancel");
    press(&mut app, Press::Click, x, y);
    let (x, y) = find(&mut app, "10Disconn");
    press(&mut app, Press::Click, x, y);
    assert!(screen_of(&mut app, 16).contains("1 job is running on web."));
    app.silent("web", connection, 120);
    assert_eq!(app.dialogs.len(), 1, "asked already");
    app.heard("web", connection);
    assert!(app.dialogs.is_empty());
    // Disconnect also waits for Yes before stopping the job.
    app.silent("web", connection, 180);
    keys(&mut app, &["right", "right", "enter"]);
    assert!(!cancel.is_cancelled());
    app.handle(Resolved::Hotkey('y'));
    assert!(cancel.is_cancelled());
    assert!(app.jobs.is_empty());
    assert!(!app.hosts.contains_key("web"));
}
