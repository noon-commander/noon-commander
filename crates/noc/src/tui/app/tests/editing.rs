use std::assert_matches;
use std::os::unix::process::ExitStatusExt as _;
use std::process::ExitStatus;

use super::*;
use crate::tui::edited_copy;

#[test]
fn a_file_edited_at_a_line_hands_the_line_to_the_editor() {
    let mut app = with_files(&["a1"]);
    app.edit_file(app.shown(app.active), local("/srv"), b"a1", Some(7), None);
    assert_matches!(
        app.take_handover(),
        Some(Handover::Edit { file, line: Some(7), copy: false }) if file == Path::new("/srv/a1"),
    );
}

#[test]
fn f4_edits_local_files_where_they_are() {
    let (mut app, effects) = App::new(Path::new("/srv"), Path::new("/home/me"), &config());
    answer(
        &mut app,
        effects,
        &Listing::Dir(vec![dir("sub"), file("notes", 12)]),
    );
    app.handle(action(Action::Down));
    assert!(
        app.handle(action(Action::Edit)).is_empty(),
        "not a directory"
    );
    assert_eq!(app.take_edit(), None);
    app.handle(action(Action::End));
    let Effect::Sniff { location, host, .. } = one(app.handle(action(Action::Edit))) else {
        panic!("expected a look at the file first");
    };
    assert_eq!((location, host.is_none()), (local("/srv/notes"), true));
    assert_eq!(app.take_edit(), None, "not before");
    assert!(f4(&mut app).is_empty());
    assert_eq!(app.take_edit(), Some(PathBuf::from("/srv/notes")));
    assert_eq!(app.take_edit(), None, "once");
    assert_eq!(
        app.edited(Ok(Some(before_edit()))).len(),
        2,
        "both panels read /srv again"
    );

    f4(&mut app);
    app.take_edit();
    app.edited(Err("cannot run nano: not found".to_owned().into()));
    let text = screen_of(&mut app, 12);
    assert!(
        shows_problem(
            &text,
            "Cannot edit",
            Some("/srv/notes"),
            "cannot run nano: not found"
        ),
        "{text}"
    );
    // Retry runs the editor again; Cancel ends the edit, and the panels read /srv again.
    assert!(text.contains("{ Retry } [ Cancel ]"), "{text}");
    assert!(app.handle(action(Action::Confirm)).is_empty());
    assert_eq!(app.take_edit(), Some(PathBuf::from("/srv/notes")));
    app.edited(Err("cannot run nano: not found".to_owned().into()));
    assert_eq!(app.handle(action(Action::Cancel)).len(), 2);
    assert_eq!(app.take_edit(), None);
}

#[test]
fn g_x_opens_the_marked_entries_or_the_one_under_the_cursor_externally() {
    let mut app = with_files(&["a b", "c", "d"]);
    assert!(keys(&mut app, &["g", "x"]).is_empty(), "nothing on ..");
    let effects = keys(&mut app, &["j", "g", "x"]);
    let [Effect::Open(paths)] = &effects[..] else {
        panic!("expected an open, got {effects:?}");
    };
    assert_eq!(paths, &[PathBuf::from("/srv/a b")]);
    // In Visual mode, the rows selected, which become the marks.
    let effects = keys(&mut app, &["j", "shift-v", "j", "g", "x"]);
    let [Effect::Open(paths)] = &effects[..] else {
        panic!("expected an open, got {effects:?}");
    };
    assert_eq!(paths, &[PathBuf::from("/srv/c"), PathBuf::from("/srv/d")]);
    assert_eq!(app.mode(), Mode::Normal);
    assert_eq!(chosen_names(&app, Side::Left), ["c", "d"]);

    app.open_failed(
        Path::new("/srv/c"),
        "xdg-open exited with exit status: 3".to_owned().into(),
    );
    let text = screen_of(&mut app, 12);
    assert!(
        shows_problem(
            &text,
            "Cannot open",
            Some("/srv/c"),
            "xdg-open exited with exit status: 3"
        ),
        "{text}"
    );
}

#[test]
fn g_x_counts_in_zoxide() {
    let mut app = recording();
    let effects = keys(&mut app, &["shift-g", "g", "x"]);
    assert_eq!(zoxide_adds(&effects), [PathBuf::from("/srv")]);
}

#[test]
fn g_x_on_a_host_says_that_only_local_files_open_externally() {
    let (mut app, _) = on_a_host();
    assert!(keys(&mut app, &["g", "x"]).is_empty());
    let text = screen(&mut app);
    assert!(text.contains("Only local files open externally"), "{text}");
}

#[test]
fn f4_edits_a_copy_of_a_remote_file_and_sends_it_back() {
    let (mut app, _) = on_a_host();
    let (id, source, copy) = selected_copy(f4(&mut app));
    assert_eq!(source, remote("web", "/home/deploy/notes"));
    let own = format!("/run/noc/edit-{}-{id}-web/notes", std::process::id());
    assert_eq!(
        copy,
        Path::new(&own),
        "its own name, in a directory for the host"
    );
    assert_eq!(app.take_edit(), None, "not before the copy is there");
    let text = screen_of(&mut app, 12);
    assert!(
        !text.contains("Send to background"),
        "the editor would open later: {text}"
    );

    app.job_event(id, JobEvent::Finished { complete: true });
    assert_matches!(
        app.take_handover(),
        Some(Handover::Edit { file, copy: true, .. }) if file == copy
    );
    let (id, source, target) = sent_copy(app.edited(Ok(Some(before_edit()))));
    assert_eq!(source, copy);
    assert_eq!(target, remote("web", "/home/deploy/notes"));
    // It is as the copy came: the copy goes over it without a question.
    let mut answer = back_over(&mut app, id, &copy, file("notes", 12).metadata);
    assert_eq!(answer.try_recv(), Ok(Conflict::once(Choice::Overwrite)));
    assert!(app.dialogs.is_empty());
    let effects = app.job_event(id, JobEvent::Finished { complete: true });
    assert!(
        effects
            .iter()
            .any(|effect| matches!(effect, Effect::Discard(path) if *path == copy)),
        "{effects:?}"
    );
}

/// An app that sends the edited copy of `web:/home/deploy/notes` back: the copy, and the job.
fn sending_back() -> (App, PathBuf, u64) {
    let (mut app, _) = on_a_host();
    let (id, ..) = selected_copy(f4(&mut app));
    app.job_event(id, JobEvent::Finished { complete: true });
    let copy = app.take_edit().unwrap();
    let (id, ..) = sent_copy(app.edited(Ok(Some(before_edit()))));
    (app, copy, id)
}

fn assert_copy_section(text: &str, after: &str, copy: &Path) {
    let mut lines = text.lines();
    assert!(
        lines.any(|line| line.contains(after)),
        "missing {after}: {text}"
    );
    let rule = lines.next().unwrap();
    assert!(rule.contains("╟──") && rule.contains("──╢"), "{text}");
    for line in [
        "Keep leaves a temporary copy the system may remove:",
        &copy.to_string_lossy(),
    ] {
        assert!(lines.next().unwrap().contains(line), "{text}");
    }
}

fn quit_check(effects: Vec<Effect>) -> (u64, Vec<PathBuf>) {
    let Effect::CheckEdits { id, paths } = one(effects) else {
        panic!("expected a check of the temporary copies");
    };
    (id, paths)
}

fn quit_with_copy(app: &mut App, copy: &Path) {
    let (id, paths) = quit_check(keys(app, &["f10"]));
    assert_eq!(paths, [copy]);
    app.edits_checked(id, Vec::new());
}

#[test]
fn a_failed_upload_reports_the_cause_once_and_keeps_the_path_available_until_quit() {
    let (mut app, copy, id) = sending_back();
    let (reply, mut decision) = oneshot::channel();
    let failure = JobEvent::Failed {
        at: Instant::now(),
        path: remote("web", "/home/deploy/notes"),
        step: Step::Write,
        reason: Reason {
            text: "Permission denied".to_owned(),
            code: Some(Code::Sftp(3)),
        },
        retry: true,
        reply,
    };
    app.job_event(id, failure);
    assert_eq!(decision.try_recv(), Ok(Resolution::once(Decision::Abort)));
    assert!(app.dialogs.is_empty(), "wait for the job to finish");
    app.job_event(id, JobEvent::Finished { complete: false });
    let text = screen_of(&mut app, 20);
    for line in [
        "Upload failed",
        "web:/home/deploy/notes",
        "{ Retry upload } [ Edit ] [ Save as… ] [ Show in tab ] [ Keep ]",
    ] {
        assert!(text.contains(line), "missing {line}: {text}");
    }
    assert_copy_section(&text, "Permission denied (SFTP 3)", &copy);
    assert!(!text.contains("Copy path"), "{text}");
    assert!(keys(&mut app, &["alt-p"]).is_empty());
    assert!(app.take_clipboard().is_none());
    assert_eq!(app.dialogs.len(), 1);
    let effects = keys(&mut app, &["alt-k"]);
    assert_matches!(&effects[..], [Effect::Keep(path)] if *path == copy);
    assert!(app.dialogs.is_empty());
    quit_with_copy(&mut app, &copy);
    let text = screen_of(&mut app, 18);
    assert!(
        text.contains("1 edited file was left in temporary storage."),
        "{text}"
    );
    assert!(text.contains("Quit Noon Commander?"), "{text}");
    assert!(text.contains("[ Yes ] [ Show in tab ] { No }"), "{text}");
    keys(&mut app, &["enter"]);
    assert!(!app.quits());
    quit_with_copy(&mut app, &copy);
    keys(&mut app, &["alt-y"]);
    assert!(app.quits());
}

#[test]
fn recovery_scrolls_long_paths_and_saves_a_literal_tilde_as_a_file() {
    let copy = format!("/home/me/.cache/noc/edit-42-1-{}/~", "a".repeat(240));
    let (mut app, _) = on_a_host();
    let edit = Edited {
        origin: app.shown(Side::Left),
        copy: PathBuf::from(&copy),
        remote: remote("web", "/home/deploy/~"),
        dir: remote("web", "/home/deploy"),
        was: before_edit().was,
        line: None,
        aside: None,
    };
    let recovery = EditRecovery::UploadFailed("Permission denied".to_owned().into());
    app.recover_edit(edit, recovery, None);
    let mut terminal = Terminal::new(TestBackend::new(80, 12)).unwrap();
    terminal
        .draw(|frame| app.render(frame, Instant::now(), &TimeZone::UTC))
        .unwrap();
    insta::assert_snapshot!(terminal.backend());
    assert!(app.dialogs[0].dialog.shows_default());
    assert!(app.dialogs[0].dialog.bar().is_some());
    press(&mut app, Press::WheelDown, 40, 5);
    terminal
        .draw(|frame| app.render(frame, Instant::now(), &TimeZone::UTC))
        .unwrap();
    let end = terminal.backend().to_string();
    assert!(end.lines().nth(1).unwrap().contains("╟──"), "{end}");
    assert!(end.contains("aaaa/~") && end.contains("[ Keep ]"), "{end}");
    let (_, source, target) = sent_copy(keys(&mut app, &["alt-s", "enter"]));
    assert_eq!(source, Path::new(&copy));
    assert_eq!(target, local("/~"));
}

#[test]
fn quitting_counts_each_kept_path_once_and_still_warns_about_running_jobs() {
    let mut app = with_files(&["notes"]);
    for path in [
        "/tmp/b/notes",
        "/tmp/a/notes",
        "/tmp/b/notes",
        "/tmp/c/gone",
    ] {
        app.keep_edit(PathBuf::from(path));
    }
    app.handle(action(Action::Down));
    app.handle(action(Action::Delete));
    let (_, _, _, stop) = delete_job(app.handle(action(Action::Confirm)));
    app.handle(action(Action::Confirm));
    let (id, paths) = quit_check(keys(&mut app, &["shift-z", "shift-z"]));
    assert_eq!(
        paths,
        ["/tmp/a/notes", "/tmp/b/notes", "/tmp/c/gone"].map(PathBuf::from)
    );
    app.edits_checked(id, vec![PathBuf::from("/tmp/c/gone")]);
    let text = screen_of(&mut app, 16);
    assert!(
        text.contains("2 edited files were left in temporary storage."),
        "{text}"
    );
    assert!(
        text.contains("1 job is still running. Quit and stop it?"),
        "{text}"
    );
    assert!(text.contains("[ Yes ] [ Show in tabs ] { No }"), "{text}");
    let (x, y) = find(&mut app, "Show in tabs");
    let effects = press(&mut app, Press::Click, x, y);
    assert!(!app.quits() && !stop.is_cancelled());
    assert_eq!(app.active, Side::Right);
    assert_eq!(tab_numbers(&app, Side::Left), (vec![1], 1));
    assert_eq!(tab_numbers(&app, Side::Right), (vec![2, 3, 4], 4));
    answer(&mut app, effects, &Listing::Dir(vec![file("notes", 12)]));
    for dir in ["/tmp/b", "/tmp/a"] {
        assert_eq!(app.panel(app.active).location(), &local(dir));
        assert_eq!(cursor_name(&app, app.active), "notes");
        keys(&mut app, &["g", "shift-t"]);
    }
    let (_, paths) = quit_check(keys(&mut app, &["f10"]));
    assert_eq!(paths.len(), 2);
}

#[test]
fn quitting_after_the_last_copy_moved_ignores_a_cancelled_check_and_asks_as_usual() {
    let mut app = loaded();
    let path = PathBuf::from("/run/noc/edit-7-web/notes");
    app.keep_edit(path.clone());
    let (old, _) = quit_check(keys(&mut app, &["f10"]));
    assert!(screen_of(&mut app, 12).contains("Checking temporary files…"));
    let (new, _) = quit_check(keys(&mut app, &["esc", "f10"]));
    app.edits_checked(old, vec![path.clone()]);
    assert!(app.edits.kept.contains(&path));
    app.edits_checked(new, vec![path]);
    keys(&mut app, &["enter"]);
    assert!(
        !app.quits(),
        "Enter on Cancel must not confirm an unseen Yes"
    );
    let text = screen_of(&mut app, 12);
    assert!(
        !text.contains("temporary storage") && !text.contains("Show in tab"),
        "{text}"
    );
    assert!(text.contains("{ Yes } [ No ]"), "{text}");
    keys(&mut app, &["enter"]);
    assert!(app.quits() && app.edits.kept.is_empty());
}

#[test]
fn the_quit_check_stays_under_the_log_and_shows_a_hidden_copy_in_its_own_tab() {
    let mut app = loaded();
    app.handle(action(Action::ToggleHidden));
    let copy = PathBuf::from("/run/noc/edit-7-web/.env");
    app.keep_edit(copy.clone());
    let (id, _) = quit_check(keys(&mut app, &["f10"]));
    app.about.files = Some(viewer::files(Ok(PathBuf::from("/run/noc/log"))));
    let Effect::Read(log) = one(keys(&mut app, &["ctrl-\\"])) else {
        panic!("expected the log");
    };
    app.read(log.id, Ok(whole("log\n")));
    app.edits_checked(id, Vec::new());
    assert_eq!(app.context(), Context::Viewer);
    keys(&mut app, &["esc"]);
    let mut terminal = Terminal::new(TestBackend::new(80, 12)).unwrap();
    terminal
        .draw(|frame| app.render(frame, Instant::now(), &TimeZone::UTC))
        .unwrap();
    insta::assert_snapshot!(terminal.backend());
    let effects = keys(&mut app, &["alt-h"]);
    answer(&mut app, effects, &Listing::Dir(vec![file(".env", 12)]));
    assert!(!app.quits() && !app.config.ui.show_hidden);
    assert_eq!(app.active, Side::Right);
    assert_eq!(cursor_name(&app, app.active), ".env");
    quit_with_copy(&mut app, &copy);
    keys(&mut app, &["esc"]);
    assert_eq!(app.context(), Context::Panel);
}

#[test]
fn saving_locally_uses_the_guarded_copy_and_only_refreshes_the_destination() {
    let (mut app, copy, id) = sending_back();
    app.job_event(id, JobEvent::EditFailed("Upload refused".to_owned().into()));
    keys(&mut app, &["alt-s"]);
    assert_eq!(app.dialogs[0].dialog.text(), "notes");
    retype(&mut app, "sub/");
    let (_, dir, host, hosts) = names_request(&app.handle(action(Action::Complete)));
    assert_eq!((dir, host, hosts), (local("/sub"), false, false));
    app.handle(action(Action::Confirm));
    app.handle(action(Action::Cancel));
    assert!(screen_of(&mut app, 20).contains("Upload refused"));
    keys(&mut app, &["alt-s"]);
    retype(&mut app, "");
    assert!(app.handle(action(Action::Confirm)).is_empty());
    assert_eq!(app.context(), Context::PathInput);
    assert!(keys(&mut app, &["ctrl-c"]).is_empty());
    assert!(screen_of(&mut app, 20).contains("Upload refused"));

    let effects = keys(&mut app, &["alt-s", "enter"]);
    let Effect::SendBack {
        id,
        copy: source,
        target,
        host: None,
        ..
    } = one(effects)
    else {
        panic!("expected a local save");
    };
    assert_eq!(source, copy);
    assert_eq!(target, local("/notes"));
    assert_eq!(app.jobs[0].hosts, [] as [String; 0]);
    assert_eq!(app.jobs[0].changes, [local("/")]);
    app.disconnect("web");
    assert!(!app.jobs[0].cancel.is_cancelled());
    app.abort_job(id);
    let effects = app.job_event(id, JobEvent::Finished { complete: true });
    assert_matches!(
        &effects[..],
        [Effect::Discard(path), Effect::List { host: None, .. }] if *path == copy
    );
    assert!(app.dialogs.is_empty());
    assert!(app.edits.kept.is_empty());
}

#[test]
fn a_local_overwrite_always_asks_and_abort_or_failure_returns_to_the_original_upload() {
    let (mut app, copy, id) = sending_back();
    app.job_event(id, JobEvent::EditFailed("Upload refused".to_owned().into()));
    keys(&mut app, &["alt-s"]);
    retype(&mut app, "~/notes");
    let (id, _, target) = sent_copy(app.handle(action(Action::Confirm)));
    assert_eq!(target, local("/home/me/notes"));
    let mut decision = back_to(&mut app, id, &copy, target, file("notes", 12).metadata);
    assert!(decision.try_recv().is_err(), "even with the original stamp");
    let text = screen_of(&mut app, 24);
    assert!(
        text.contains("File exists") && text.contains("Overwrite"),
        "{text}"
    );
    assert!(app.handle(action(Action::Cancel)).is_empty());
    assert_eq!(decision.try_recv(), Ok(Conflict::once(Choice::Abort)));
    assert!(
        app.job_event(id, JobEvent::Finished { complete: false })
            .is_empty()
    );
    assert!(screen_of(&mut app, 20).contains("Upload refused"));

    keys(&mut app, &["alt-s"]);
    retype(&mut app, "/out/notes");
    let (id, _, target) = sent_copy(app.handle(action(Action::Confirm)));
    assert_eq!(target, local("/out/notes"));
    let (reply, mut decision) = oneshot::channel();
    app.job_event(id, failed(target, "Disk full".to_owned(), reply));
    assert_eq!(decision.try_recv(), Ok(Resolution::once(Decision::Abort)));
    app.job_event(id, JobEvent::Finished { complete: false });
    let text = screen_of(&mut app, 24);
    for line in [
        "Upload failed",
        "Upload refused",
        "Could not save a local copy:",
        "Disk full",
    ] {
        assert!(text.contains(line), "{text}");
    }
    let (_, source, target) = sent_copy(keys(&mut app, &["alt-r"]));
    assert_eq!(
        (source, target),
        (copy, remote("web", "/home/deploy/notes"))
    );
    assert!(app.edits.kept.is_empty());
}

fn recovery_over_log() -> (App, PathBuf) {
    let (mut app, copy, id) = sending_back();
    app.show_error("Under the log");
    app.about.files = Some(viewer::files(Ok(PathBuf::from("/run/noc/log"))));
    let Effect::Read(read) = one(app.view_log()) else {
        panic!("expected the log");
    };
    app.read(read.id, Ok(whole("log\n")));
    app.job_event(id, JobEvent::EditFailed("Upload refused".to_owned().into()));
    (app, copy)
}

#[test]
fn both_recovery_overwrite_questions_stay_above_the_log_and_its_covered_dialog() {
    let (mut app, copy) = recovery_over_log();
    let (id, _, target) = sent_copy(keys(&mut app, &["alt-s", "enter"]));
    let mut decision = back_to(&mut app, id, &copy, target, file("notes", 12).metadata);
    assert!(screen_of(&mut app, 24).contains("File exists"));
    let Effect::Read(read) = one(keys(&mut app, &["alt-n"])) else {
        panic!("expected a preview of the edited copy");
    };
    assert_eq!(read.location, Location::Local(copy.clone()));
    app.read(read.id, Ok(whole("unsent changes\n")));
    assert_eq!(app.context(), Context::Viewer);
    let text = screen_of(&mut app, 24);
    assert!(
        text.contains("unsent changes") && !text.contains("Under the log"),
        "{text}"
    );
    keys(&mut app, &["esc"]);
    assert!(screen_of(&mut app, 24).contains("File exists"));
    keys(&mut app, &["esc"]);
    assert_eq!(decision.try_recv(), Ok(Conflict::once(Choice::Abort)));
    app.job_event(id, JobEvent::Finished { complete: false });
    let (id, ..) = sent_copy(keys(&mut app, &["alt-r"]));
    let mut decision = back_over(&mut app, id, &copy, file("notes", 40).metadata);
    assert!(screen_of(&mut app, 24).contains("It changed while it was edited."));
    assert_matches!(one(keys(&mut app, &["esc"])), Effect::Keep(path) if path == copy);
    assert_eq!(decision.try_recv(), Ok(Conflict::once(Choice::Abort)));
    app.job_event(id, JobEvent::Finished { complete: false });
    assert_eq!(app.context(), Context::Viewer);
    keys(&mut app, &["esc"]);
    assert!(screen_of(&mut app, 24).contains("Under the log"));
}

#[test]
fn editing_an_existing_file_in_a_preview_keeps_the_warning_and_editor_error_above_the_log() {
    let (mut app, copy) = recovery_over_log();
    let (id, _, target) = sent_copy(keys(&mut app, &["alt-s", "enter"]));
    let _decision = back_to(
        &mut app,
        id,
        &copy,
        target.clone(),
        file("notes", 12).metadata,
    );
    let Effect::Read(read) = one(keys(&mut app, &["alt-x"])) else {
        panic!("expected a preview of the existing file");
    };
    assert_eq!(read.location, target);
    app.read(read.id, Ok(whole("a\0b")));
    keys(&mut app, &["f4"]);
    assert!(screen_of(&mut app, 24).contains("looks like a binary file"));
    keys(&mut app, &["alt-e"]);
    assert_eq!(Location::Local(app.take_edit().unwrap()), target);
    app.edited(Err("Editor failed".to_owned().into()));
    assert!(screen_of(&mut app, 24).contains("Editor failed"));
    keys(&mut app, &["esc"]);
    assert_eq!(app.context(), Context::Viewer);
    keys(&mut app, &["esc"]);
    assert!(screen_of(&mut app, 24).contains("File exists"));
}

fn host_preview_over_log() -> (App, PathBuf, u64) {
    let (mut app, copy) = recovery_over_log();
    let (id, ..) = sent_copy(keys(&mut app, &["alt-r"]));
    let _decision = back_over(&mut app, id, &copy, file("notes", 40).metadata);
    let Effect::Read(read) = one(keys(&mut app, &["alt-h"])) else {
        panic!("expected a preview of the host file");
    };
    app.read(read.id, Ok(whole("notes")));
    (app, copy, id)
}

#[test]
fn editing_the_host_file_in_a_preview_keeps_inspection_and_download_errors_above_the_log() {
    let (mut app, copy, upload) = host_preview_over_log();
    let Effect::Sniff { id, .. } = one(keys(&mut app, &["f4"])) else {
        panic!("expected an inspection of the host file");
    };
    app.sniffed(id, Err("Inspection failed".to_owned().into()));
    assert!(screen_of(&mut app, 24).contains("Inspection failed"));
    let retry = keys(&mut app, &["enter"]);
    let (id, source, _) = selected_copy(answer_sniff(&mut app, retry, TEXT));
    let (reply, _answer) = oneshot::channel();
    app.job_event(
        id,
        JobEvent::Failed {
            at: Instant::now(),
            path: source,
            step: Step::Read,
            reason: "Download failed".to_owned().into(),
            retry: false,
            reply,
        },
    );
    assert!(screen_of(&mut app, 24).contains("Download failed"));
    app.closed("web", app.hosts["web"].connection(), Some("Broken pipe"));
    app.job_event(upload, JobEvent::Finished { complete: false });
    assert_matches!(one(keys(&mut app, &["alt-k"])), Effect::Keep(path) if path == copy);
    let Effect::Connect { connection, .. } = one(keys(&mut app, &["enter"])) else {
        panic!("expected a connection");
    };
    let (handle, _requests) = HostHandle::channel();
    app.connected("web", connection, handle);
    assert!(screen_of(&mut app, 24).contains("Download failed"));
}

#[test]
fn a_second_download_finishing_during_an_edit_cannot_take_its_result() {
    let (mut app, ..) = host_preview_over_log();
    let (first, _, a) = selected_copy(f4(&mut app));
    let (second, _, b) = selected_copy(f4(&mut app));
    app.job_event(first, JobEvent::Finished { complete: true });
    assert_eq!(app.take_edit(), Some(a.clone()));
    app.job_event(second, JobEvent::Finished { complete: true });
    let (upload, source, _) = sent_copy(app.edited(Ok(Some(before_edit()))));
    assert_eq!(source, a);
    assert!(
        app.take_handover().is_none(),
        "the first upload has the keys"
    );
    let Effect::Read(log) = one(keys(&mut app, &["ctrl-\\"])) else {
        panic!("expected the log");
    };
    assert!(app.take_handover().is_none(), "opening the log");
    app.read(log.id, Ok(whole("log\n")));
    keys(&mut app, &["esc"]);
    let mut decision = back_over(&mut app, upload, &a, file("notes", 40).metadata);
    let Effect::Read(preview) = one(keys(&mut app, &["alt-h"])) else {
        panic!("expected the host file");
    };
    assert!(app.take_handover().is_none(), "previewing the changed file");
    app.read(preview.id, Ok(whole("changed\n")));
    keys(&mut app, &["esc", "alt-o"]);
    assert_eq!(decision.try_recv(), Ok(Conflict::once(Choice::Overwrite)));
    app.job_event(upload, JobEvent::Finished { complete: true });
    assert_eq!(app.take_edit(), Some(b.clone()));
    assert_matches!(one(app.edited(Ok(None))), Effect::Discard(path) if path == b);
}

#[test]
fn edit_in_recovery_opens_now_even_while_another_copy_waits_for_a_connection() {
    let (mut app, first, upload) = host_preview_over_log();
    let (id, _, second) = selected_copy(f4(&mut app));
    app.job_event(id, JobEvent::Finished { complete: true });
    assert_eq!(app.take_edit(), Some(second.clone()));
    app.closed("web", app.hosts["web"].connection(), Some("Broken pipe"));
    app.job_event(upload, JobEvent::UploadFailed { aside: None });
    assert!(app.edited(Ok(Some(before_edit()))).is_empty());
    assert!(screen_of(&mut app, 24).contains(&*first.to_string_lossy()));
    let Effect::Connect { connection, .. } = one(keys(&mut app, &["alt-c"])) else {
        panic!("expected Connect for the first copy");
    };
    assert!(screen_of(&mut app, 24).contains(&*second.to_string_lossy()));
    assert!(keys(&mut app, &["alt-e"]).is_empty());
    assert_eq!(app.take_edit(), Some(second.clone()));
    assert!(app.edited(Ok(Some(before_edit()))).is_empty());
    assert!(screen_of(&mut app, 24).contains("{ Edit } [ Upload ]"));
    assert_matches!(one(keys(&mut app, &["esc"])), Effect::Keep(path) if path == second);
    let (handle, _requests) = HostHandle::channel();
    let effects = app.connected("web", connection, handle);
    assert_matches!(
        &effects[..],
        [Effect::List { .. }, Effect::SendBack { copy, .. }] if *copy == first
    );
}

#[test]
fn a_command_resuming_in_the_same_batch_as_a_download_keeps_both_terminal_requests() {
    let (mut app, web) = on_a_host();
    let (id, _, copy) = selected_copy(f4(&mut app));
    let dir = remote("db", "/srv");
    assert!(app.run_in(&dir, "pwd".to_owned(), String::new()).is_empty());
    assert!(screen_of(&mut app, 20).contains("{ Connect and run command } [ Cancel ]"));
    let Effect::Connect { connection, .. } = one(keys(&mut app, &["enter"])) else {
        panic!("expected a connection");
    };
    app.job_event(id, JobEvent::Finished { complete: true });
    let (handle, _requests) = HostHandle::channel();
    app.connected("db", connection, handle);
    assert_eq!(app.take_edit(), Some(copy.clone()));
    app.closed("web", web, Some("Broken pipe"));
    assert!(app.edited(Ok(Some(before_edit()))).is_empty());
    assert!(app.take_handover().is_none(), "recovery first");
    assert!(screen_of(&mut app, 20).contains("Upload not started"));
    keys(&mut app, &["g", "<"]);
    assert_matches!(app.take_handover(), Some(Handover::UserScreen));
    let Effect::Connect { connection, .. } = one(keys(&mut app, &["alt-c"])) else {
        panic!("expected Connect");
    };
    assert!(
        app.take_handover().is_none(),
        "the edit is waiting for Connect"
    );
    app.closed("web", connection, Some("Connection refused"));
    assert!(app.take_handover().is_none(), "Connect failed");
    keys(&mut app, &["alt-s"]);
    assert!(
        app.take_handover().is_none(),
        "the save form stays in front"
    );
    let (save, source, _) = sent_copy(keys(&mut app, &["enter"]));
    assert_eq!(source, copy);
    assert!(
        app.take_handover().is_none(),
        "the copy is still being saved"
    );
    app.job_event(save, JobEvent::Finished { complete: true });
    assert_eq!(app.take_run().unwrap().command, "pwd");
    assert!(app.take_handover().is_none());
}

#[test]
fn a_quit_question_opened_during_inspection_cannot_hide_a_lost_edit() {
    let (mut app, connection) = on_a_host();
    let sniff = keys(&mut app, &["f4"]);
    keys(&mut app, &["f10"]);
    assert!(screen_of(&mut app, 16).contains("{ Yes }"));
    let (id, _, copy) = selected_copy(answer_sniff(&mut app, sniff, TEXT));
    app.job_event(id, JobEvent::Finished { complete: true });
    assert_eq!(app.take_edit(), Some(copy.clone()));
    app.closed("web", connection, Some("Broken pipe"));
    assert!(app.edited(Ok(Some(before_edit()))).is_empty());
    assert!(screen_of(&mut app, 20).contains("Upload not started"));
    assert_matches!(one(keys(&mut app, &["esc"])), Effect::Keep(path) if path == copy);
    assert!(app.dialogs.is_empty() && !app.quits());
}

#[test]
fn a_quiet_upload_from_a_preview_can_stop_without_answering_the_older_question() {
    let (mut app, _, older) = host_preview_over_log();
    let (id, _, copy) = selected_copy(f4(&mut app));
    let inspection = keys(&mut app, &["f4"]);
    app.job_event(id, JobEvent::Finished { complete: true });
    assert_eq!(app.take_edit(), Some(copy.clone()));
    let (upload, ..) = sent_copy(app.edited(Ok(Some(before_edit()))));
    let (later, ..) = selected_copy(answer_sniff(&mut app, inspection, TEXT));
    app.quiet("web", app.hosts["web"].connection(), Instant::now());
    assert!(screen_of(&mut app, 24).contains("{ Stop and recover… }"));
    assert_eq!(app.front(), Front::Job);
    assert_eq!(app.context(), Context::Dialog);
    let (x, y) = find(&mut app, "Stop and recover");
    press(&mut app, Press::Click, x, y);
    assert!(screen_of(&mut app, 20).contains("Stop sending the changes"));
    keys(&mut app, &["alt-y"]);
    assert!(app.in_front().unwrap().cancel.is_cancelled());
    assert_eq!(app.in_front().unwrap().id, upload);
    app.job_event(upload, JobEvent::Finished { complete: false });
    assert_matches!(one(keys(&mut app, &["esc"])), Effect::Keep(path) if path == copy);
    app.job_event(later, JobEvent::Finished { complete: false });
    assert_eq!(app.context(), Context::Viewer);
    assert_eq!(app.in_front().unwrap().id, older);
    assert!(!app.in_front().unwrap().cancel.is_cancelled());
    keys(&mut app, &["esc"]);
    assert!(screen_of(&mut app, 24).contains("It changed while it was edited."));
}

#[test]
fn closing_a_preview_while_the_disconnected_upload_stops_cannot_restore_overwrite() {
    let (mut app, copy, id) = host_preview_over_log();
    app.closed("web", app.hosts["web"].connection(), Some("Broken pipe"));
    keys(&mut app, &["esc"]);
    assert!(
        app.dialog_in_front().is_none(),
        "the overwrite question expired"
    );
    app.job_event(id, JobEvent::Finished { complete: false });
    assert_matches!(one(keys(&mut app, &["alt-k"])), Effect::Keep(path) if path == copy);
    assert!(!app.hosts.contains_key("web"));
}

#[test]
fn a_preview_that_outlives_the_upload_still_shows_connect_above_the_log() {
    let (mut app, copy, id) = host_preview_over_log();
    app.closed("web", app.hosts["web"].connection(), Some("Broken pipe"));
    app.job_event(id, JobEvent::Finished { complete: false });
    assert_matches!(one(keys(&mut app, &["alt-k"])), Effect::Keep(path) if path == copy);
    assert_eq!(app.context(), Context::Viewer);
    keys(&mut app, &["f4"]);
    let text = screen_of(&mut app, 24);
    assert!(
        text.contains("Cannot edit") && text.contains("{ Connect and retry }"),
        "{text}"
    );
    keys(&mut app, &["esc"]);
    assert_eq!(app.context(), Context::Viewer);
    assert!(screen_of(&mut app, 24).contains("notes"));
    keys(&mut app, &["esc"]);
    assert_eq!(app.context(), Context::Viewer);
    assert!(!screen_of(&mut app, 24).contains("Under the log"));
    keys(&mut app, &["esc"]);
    assert!(screen_of(&mut app, 24).contains("Under the log"));
}

#[test]
fn show_in_tab_after_ctrl_x_f4_opens_the_copy_opposite_the_original_file() {
    let (mut app, _) = on_a_host();
    app.active = Side::Right;
    let effects = on_other(&mut app, Action::Edit);
    assert_eq!(app.active, Side::Right);
    let (id, _, copy) = selected_copy(answer_sniff(&mut app, effects, TEXT));
    app.job_event(id, JobEvent::Finished { complete: true });
    app.take_edit().unwrap();
    let (id, ..) = sent_copy(app.edited(Ok(Some(before_edit()))));
    app.job_event(id, JobEvent::Finished { complete: false });
    let mut effects = keys(&mut app, &["alt-h"]);
    assert_matches!(effects.remove(0), Effect::Keep(path) if path == copy);
    answer(&mut app, effects, &Listing::Dir(vec![file("notes", 20)]));
    assert_eq!(app.active, Side::Right);
    assert_eq!(tab_numbers(&app, Side::Right), (vec![2, 3], 3));
    assert_eq!(cursor_name(&app, Side::Right), "notes");
    assert!(app.edits.kept.contains(&copy));
    assert!(app.dialogs.is_empty());
}

#[test]
fn recovery_waits_for_the_upload_and_shows_why_ssh_ended_in_any_order() {
    for closed in 0..=2 {
        let (mut app, copy, id) = sending_back();
        let connection = app.hosts["web"].connection();
        let lost = |app: &mut App| {
            assert!(app.closed("web", connection, Some("signal 15")).is_empty());
        };
        if closed == 0 {
            lost(&mut app);
        }
        let (reply, mut decision) = oneshot::channel();
        let path = remote("web", "/home/deploy/notes");
        app.job_event(id, failed(path, "not connected".to_owned(), reply));
        if closed == 0 {
            assert_matches!(
                decision.try_recv(),
                Err(oneshot::error::TryRecvError::Closed)
            );
        } else {
            assert_eq!(decision.try_recv(), Ok(Resolution::once(Decision::Abort)));
        }
        if closed == 1 {
            lost(&mut app);
        }
        assert!(app.dialogs.is_empty(), "the worker still owns the copy");
        app.job_event(id, JobEvent::Finished { complete: false });
        if closed == 2 {
            lost(&mut app);
        }
        let text = screen_of(&mut app, 22);
        assert_eq!(text.matches("signal 15").count(), 1, "{text}");
        assert_copy_section(&text, "signal 15", &copy);
        assert!(
            text.contains("Upload failed") && text.contains("{ Connect and upload } [ Edit ]"),
            "{text}"
        );
        assert_matches!(one(keys(&mut app, &["esc"])), Effect::Keep(path) if path == copy);
        assert!(app.dialogs.is_empty() && app.jobs.is_empty());
        assert_eq!(app.panel(Side::Left).not_connected(), Some("web"));
    }
}

#[test]
fn a_quiet_upload_can_be_recovered_before_the_connection_timeout() {
    let (mut app, copy, id) = sending_back();
    let connection = app.hosts["web"].connection();
    let since = Instant::now().checked_sub(Duration::from_secs(5)).unwrap();
    app.quiet("web", connection, since);
    let text = screen_of(&mut app, 20);
    assert!(text.contains("{ Stop and recover… }"), "{text}");
    assert!(text.contains("10Cancel"), "{text}");
    keys(&mut app, &["alt-a"]);
    let text = screen_of(&mut app, 20);
    assert!(text.contains("Stop sending the changes"), "{text}");
    assert!(text.contains("10Cancel"), "{text}");
    keys(&mut app, &["enter"]);
    assert!(!app.jobs[0].cancel.is_cancelled(), "No by default");
    app.heard("web", connection);
    assert!(screen_of(&mut app, 20).contains("{ Abort }"));
    app.quiet("web", connection, since);
    let short = screen_of(&mut app, 12);
    assert!(short.contains("{ Stop and recover… }"), "{short}");
    let (x, y) = find(&mut app, "Stop and recover");
    press(&mut app, Press::Click, x, y);
    keys(&mut app, &["alt-y"]);
    assert!(app.jobs[0].cancel.is_cancelled() && app.dialogs.is_empty());
    let text = screen_of(&mut app, 5);
    assert!(text.contains("Aborting…"), "{text}");
    assert!(!text.contains("[ Abort ]"), "{text}");
    let text = screen_of(&mut app, 12);
    assert!(text.contains("Aborting…"), "{text}");
    let (x, y) = find(&mut app, "[ Abort ]");
    assert_eq!(app.fkey_actions()[9], None);
    assert!(press(&mut app, Press::Click, x, y).is_empty());
    assert_eq!(app.front(), Front::Job);
    assert!(keys(&mut app, &["f10"]).is_empty());
    assert_eq!(app.front(), Front::Job);
    app.job_event(id, JobEvent::Finished { complete: false });
    let text = screen_of(&mut app, 20);
    assert!(text.contains("10Cancel"), "{text}");
    assert!(
        text.contains("No answer for") && text.contains("{ Retry upload }"),
        "{text}"
    );
    assert_matches!(app.hosts["web"], Host::Connected { .. });
    let (_, source, target) = sent_copy(keys(&mut app, &["alt-s", "enter"]));
    assert_eq!((source, target), (copy, local("/notes")));
}

#[test]
fn stopping_an_upload_dismisses_a_conflict_that_arrived_during_confirmation() {
    let (mut app, copy, id) = sending_back();
    keys(&mut app, &["esc"]);
    let mut answer = back_over(&mut app, id, &copy, file("notes", 40).metadata);
    keys(&mut app, &["alt-y"]);
    assert!(app.jobs[0].cancel.is_cancelled() && app.dialogs.is_empty());
    assert_matches!(answer.try_recv(), Err(oneshot::error::TryRecvError::Closed));
    app.job_event(id, JobEvent::Finished { complete: false });
    assert!(screen_of(&mut app, 20).contains("Upload failed"));
}

#[test]
fn a_timeout_during_stop_confirmation_leaves_the_copy_accessible() {
    let (mut app, copy, id) = sending_back();
    let connection = app.hosts["web"].connection();
    app.quiet("web", connection, Instant::now());
    keys(&mut app, &["esc"]);
    app.silent("web", connection, 60);
    keys(&mut app, &["alt-y"]);
    assert!(app.jobs[0].cancel.is_cancelled());
    app.job_event(id, JobEvent::Finished { complete: false });
    assert!(screen_of(&mut app, 20).contains("Upload failed"));
    let (save, _, target) = sent_copy(keys(&mut app, &["alt-s", "enter"]));
    let mut overwrite = back_to(&mut app, save, &copy, target, file("notes", 12).metadata);
    assert!(screen_of(&mut app, 24).contains("File exists"));
    keys(&mut app, &["alt-o"]);
    assert_eq!(overwrite.try_recv(), Ok(Conflict::once(Choice::Overwrite)));
    app.job_event(save, JobEvent::Finished { complete: true });
    assert!(screen_of(&mut app, 24).contains("Reconnect"));
}

#[test]
fn waiting_and_explicitly_reconnecting_a_silent_upload_can_still_resume_it() {
    let (mut app, copy, id) = sending_back();
    let connection = app.hosts["web"].connection();
    app.quiet("web", connection, Instant::now());
    app.silent("web", connection, 60);
    keys(&mut app, &["alt-w"]);
    assert!(screen_of(&mut app, 20).contains("{ Stop and recover… }"));
    app.silent("web", connection, 120);
    let Effect::Connect { connection, .. } = one(keys(&mut app, &["enter"])) else {
        panic!("expected Reconnect");
    };
    let (reply, mut decision) = oneshot::channel();
    let path = remote("web", "/home/deploy/notes");
    app.job_event(id, failed(path, "Connection closed".to_owned(), reply));
    assert!(app.dialogs.is_empty() && !app.jobs[0].cancel.is_cancelled());
    let (handle, _requests) = HostHandle::channel();
    app.connected("web", connection, handle);
    assert_eq!(decision.try_recv(), Ok(Resolution::once(Decision::Retry)));
    let effects = app.job_event(id, JobEvent::Finished { complete: true });
    assert_matches!(&effects[..], [Effect::Discard(path), ..] if *path == copy);
}

#[test]
fn a_failed_reconnect_during_an_upload_still_reports_an_upload_failure() {
    let (mut app, _, id) = sending_back();
    let connection = app.hosts["web"].connection();
    app.quiet("web", connection, Instant::now());
    app.silent("web", connection, 60);
    let Effect::Connect { connection, .. } = one(keys(&mut app, &["enter"])) else {
        panic!("expected Reconnect");
    };
    app.closed("web", connection, Some("Connection refused"));
    app.job_event(id, JobEvent::Finished { complete: false });
    let text = screen_of(&mut app, 20);
    assert!(text.contains("Upload failed"), "{text}");
    assert!(text.contains("Connection refused"), "{text}");
}

#[test]
fn losing_the_connection_after_publication_never_offers_a_second_upload() {
    let (mut app, copy, id) = sending_back();
    app.closed("web", app.hosts["web"].connection(), Some("Broken pipe"));
    assert!(app.jobs[0].cancel.is_cancelled() && app.dialogs.is_empty());
    let effects = app.job_event(id, JobEvent::Finished { complete: true });
    assert_matches!(&effects[..], [Effect::Discard(path)] if *path == copy);
    let text = screen_of(&mut app, 20);
    assert!(
        text.contains("Lost the connection") && !text.contains("Upload failed"),
        "{text}"
    );
    let Effect::Connect { connection, .. } = one(keys(&mut app, &["enter"])) else {
        panic!("expected Retry");
    };
    let (handle, _requests) = HostHandle::channel();
    let effects = app.connected("web", connection, handle);
    assert_matches!(&effects[..], [Effect::List { .. }]);
}

#[test]
fn edit_after_a_failed_upload_reopens_the_same_line_and_waits_for_explicit_upload() {
    let (mut app, connection) = on_a_host();
    let dir = remote("web", "/home/deploy");
    let effects = app.edit_file(app.shown(Side::Left), dir, b"notes", Some(7), None);
    let (id, original, copy) = selected_copy(effects);
    app.job_event(id, JobEvent::Finished { complete: true });
    assert_eq!(app.take_edit(), Some(copy.clone()));
    let (id, ..) = sent_copy(app.edited(Ok(Some(before_edit()))));
    app.job_event(id, JobEvent::Finished { complete: false });

    let review = |app: &mut App| {
        assert!(keys(app, &["alt-e"]).is_empty());
        assert_matches!(
            app.take_handover(),
            Some(Handover::Edit { file, line: Some(7), copy: true }) if file == copy
        );
        assert!(app.edited(Ok(Some(before_edit()))).is_empty());
        assert!(app.jobs.is_empty() && app.pending.is_empty());
        assert!(screen_of(app, 20).contains("{ Edit } [ Upload ]"));
        keys(app, &["alt-u"])
    };
    assert!(screen_of(&mut app, 20).contains("{ Retry upload } [ Edit ]"));
    let (id, from, to) = sent_copy(review(&mut app));
    assert_eq!(from, copy);
    assert_eq!(to, original);
    app.closed("web", connection, Some("Broken pipe"));
    app.job_event(id, JobEvent::Finished { complete: false });
    assert!(screen_of(&mut app, 20).contains("{ Connect and upload } [ Edit ]"));
    assert_matches!(one(review(&mut app)), Effect::Connect { .. });
}

#[test]
fn a_successful_review_separates_the_copy_from_the_remote_path_with_one_line() {
    let (mut app, copy, id) = sending_back();
    app.job_event(id, JobEvent::UploadFailed { aside: None });
    keys(&mut app, &["alt-e"]);
    assert_eq!(app.take_edit(), Some(copy.clone()));
    assert!(app.edited(Ok(Some(before_edit()))).is_empty());

    let text = screen_of(&mut app, 20);
    assert!(text.contains("Review changes"), "{text}");
    assert_copy_section(&text, "web:/home/deploy/notes", &copy);
    assert!(text.contains("{ Edit } [ Upload ]"), "{text}");
    keys(&mut app, &["alt-s"]);
    app.handle(action(Action::Cancel));
    assert_eq!(screen_of(&mut app, 20), text);

    let (save, ..) = sent_copy(keys(&mut app, &["alt-s", "enter"]));
    app.job_event(save, JobEvent::EditFailed("Disk full".to_owned().into()));
    let text = screen_of(&mut app, 20);
    assert!(text.contains("Review changes"), "{text}");
    assert!(text.contains("Could not save a local copy:"), "{text}");
    assert_copy_section(&text, "Disk full", &copy);
    assert!(text.contains("{ Edit } [ Upload ]"), "{text}");
}

#[test]
fn a_missing_editor_leaves_a_verified_upload_available_to_save() {
    let (mut app, copy, id) = sending_back();
    app.job_event(id, JobEvent::UploadFailed { aside: None });
    keys(&mut app, &["alt-e"]);
    assert_eq!(app.take_edit(), Some(copy.clone()));
    let failed = Reason {
        text: "Cannot run nvim".to_owned(),
        code: Some(Code::Os(2)),
    };
    let result = edited_copy(Ok(Some(before_edit().was)), Err(failed));
    assert!(app.edited(result).is_empty());
    let text = screen_of(&mut app, 24);
    for line in [
        "Review changes",
        "Cannot run nvim (errno 2)",
        "{ Edit } [ Upload ] [ Save as… ]",
    ] {
        assert!(text.contains(line), "missing {line}: {text}");
    }
    let (_, source, target) = sent_copy(keys(&mut app, &["alt-s", "enter"]));
    assert_eq!((source, target), (copy, local("/notes")));
}

#[test]
fn recovery_names_the_original_left_aside_across_failed_connect_edit_and_save() {
    let (mut app, copy, id) = sending_back();
    app.closed("web", app.hosts["web"].connection(), Some("Broken pipe"));
    let name = "/srv/renamed.noc-1-2";
    let aside = Some(RemotePath::from(name));
    app.job_event(id, JobEvent::UploadFailed { aside });
    assert!(screen_of(&mut app, 24).contains(name));
    let Effect::Connect { connection, .. } = one(keys(&mut app, &["alt-c"])) else {
        panic!("expected Connect");
    };
    app.closed("web", connection, Some("Connection refused"));
    assert!(screen_of(&mut app, 24).contains(name));
    assert!(keys(&mut app, &["alt-e"]).is_empty());
    assert_eq!(app.take_edit(), Some(copy.clone()));
    let error = Reason {
        text: "Cannot check the edited file".to_owned(),
        code: Some(Code::Os(13)),
    };
    app.edited(Err(EditFailure::Unverified(error)));
    let text = screen_of(&mut app, 24);
    assert!(
        text.contains("Cannot edit") && text.contains(name),
        "{text}"
    );
    assert!(
        text.contains("Cannot check the edited file (errno 13)"),
        "{text}"
    );
    keys(&mut app, &["enter"]);
    assert_eq!(app.take_edit(), Some(copy.clone()));
    assert!(app.edited(Ok(Some(before_edit()))).is_empty());
    let text = screen_of(&mut app, 24);
    assert!(
        text.contains("{ Edit } [ Upload ]") && text.contains(name),
        "{text}"
    );
    let (save, ..) = sent_copy(keys(&mut app, &["alt-s", "enter"]));
    app.job_event(save, JobEvent::Finished { complete: false });
    assert!(screen_of(&mut app, 24).contains(name));
    assert_matches!(one(keys(&mut app, &["esc"])), Effect::Keep(path) if path == copy);
    assert_matches!(app.message, Some(Message::Warning(text)) if text.contains(name));
}

#[test]
fn cancelling_a_failed_review_keeps_the_copy_and_warns_about_the_original_left_aside() {
    let (mut app, copy, id) = sending_back();
    let name = "/srv/notes.noc-1-2";
    let aside = Some(RemotePath::from(name));
    app.job_event(id, JobEvent::UploadFailed { aside });
    keys(&mut app, &["alt-e"]);
    assert_eq!(app.take_edit(), Some(copy.clone()));
    app.edited(Err(EditFailure::Unverified(fl!("error-changed").into())));
    assert_matches!(one(keys(&mut app, &["esc"])), Effect::Keep(path) if path == copy);
    assert!(app.edits.kept.contains(&copy));
    assert_matches!(app.message, Some(Message::Warning(text)) if text.contains(name));
}

#[test]
fn a_failed_connect_returns_directly_to_the_edit_with_the_latest_reason() {
    let (mut app, copy, id) = sending_back();
    let connection = app.hosts["web"].connection();
    app.closed("web", connection, Some("Broken pipe"));
    app.job_event(id, JobEvent::Finished { complete: false });
    let text = screen_of(&mut app, 20);
    assert!(text.contains("Upload failed"), "{text}");
    assert!(text.contains("{ Connect and upload }"), "{text}");
    let Effect::Connect { connection, .. } = one(app.handle(action(Action::Confirm))) else {
        panic!("expected another connection");
    };
    assert!(
        app.dialogs.is_empty(),
        "no second question about connecting"
    );
    app.closed("web", connection, Some("Connection refused"));
    assert!(app.pending.is_empty());
    let text = screen_of(&mut app, 20);
    assert!(text.contains("Upload not started"), "{text}");
    assert!(
        text.contains("Connection refused") && text.contains("{ Connect and upload }"),
        "{text}"
    );
    let effects = keys(&mut app, &["esc"]);
    assert_matches!(&effects[..], [Effect::Keep(path)] if *path == copy);
    assert!(app.edits.kept.contains(&copy));
    assert!(app.dialogs.is_empty());
}

#[test]
fn keeping_an_edit_after_connect_fails_preserves_a_pending_change_of_directory() {
    let (mut app, _, id) = sending_back();
    app.closed("web", app.hosts["web"].connection(), Some("Broken pipe"));
    app.job_event(id, JobEvent::Finished { complete: false });
    let Effect::Connect { connection, .. } = one(keys(&mut app, &["alt-c"])) else {
        panic!("expected Connect");
    };
    let target = remote("web", "/srv");
    let panel = app.shown(Side::Left);
    assert!(app.go(panel, Destination::to(target.clone())).is_empty());
    app.closed("web", connection, Some("Connection refused"));
    assert_matches!(one(keys(&mut app, &["alt-k"])), Effect::Keep(_));
    let Effect::Connect { connection, .. } = one(keys(&mut app, &["enter"])) else {
        panic!("expected Retry for the pending directory");
    };
    let (handle, _requests) = HostHandle::channel();
    let listed = one(app.connected("web", connection, handle));
    assert_matches!(listed, Effect::List { request, .. } if request.location == target);
}

#[test]
fn losing_the_new_connection_before_the_listing_keeps_the_requested_directory() {
    let (mut app, _, id) = sending_back();
    app.closed("web", app.hosts["web"].connection(), Some("Broken pipe"));
    app.job_event(id, JobEvent::Finished { complete: false });
    let Effect::Connect { connection, .. } = one(keys(&mut app, &["alt-c"])) else {
        panic!("expected Connect");
    };
    let target = remote("web", "/srv");
    let panel = app.shown(Side::Left);
    assert!(app.go(panel, Destination::to(target.clone())).is_empty());
    let (handle, _requests) = HostHandle::channel();
    let effects = app.connected("web", connection, handle);
    let [Effect::List { request, .. }, Effect::SendBack { id, .. }] = &effects[..] else {
        panic!("expected a listing and an upload: {effects:?}");
    };
    app.closed("web", connection, Some("Broken pipe"));
    app.job_event(*id, JobEvent::Finished { complete: false });
    assert_matches!(one(keys(&mut app, &["alt-k"])), Effect::Keep(_));
    let Effect::Connect { connection, .. } = one(keys(&mut app, &["enter"])) else {
        panic!("expected Retry for the pending directory");
    };
    let (handle, _requests) = HostHandle::channel();
    let Effect::List { request: next, .. } = one(app.connected("web", connection, handle)) else {
        panic!("expected a new listing");
    };
    assert_eq!(next.location, target);
    assert_ne!(next.generation, request.generation);
}

#[test]
fn cancelling_connect_in_a_panel_does_not_send_the_edit_on_a_later_connection() {
    let (mut app, copy, id) = sending_back();
    app.disconnect("web");
    app.job_event(id, JobEvent::Finished { complete: false });
    let Effect::Connect {
        connection, stop, ..
    } = one(keys(&mut app, &["alt-c"]))
    else {
        panic!("expected Connect");
    };
    assert!(app.panel(app.active).waits_for_listing());
    assert!(keys(&mut app, &["esc"]).is_empty());
    assert!(stop.is_cancelled() && app.pending.is_empty());
    let (handle, _requests) = HostHandle::channel();
    assert!(app.connected("web", connection, handle).is_empty());
    let text = screen_of(&mut app, 20);
    assert!(text.contains("Upload not started"), "{text}");
    assert!(text.contains("{ Connect and upload }"), "{text}");
    let effects = keys(&mut app, &["esc"]);
    assert_matches!(&effects[..], [Effect::Keep(path)] if *path == copy);
    let Effect::Connect { connection, .. } = one(keys(&mut app, &["shift-r"])) else {
        panic!("expected Reload to connect");
    };
    let (handle, _requests) = HostHandle::channel();
    let effects = app.connected("web", connection, handle);
    assert_matches!(&effects[..], [Effect::List { .. }]);
    assert!(app.jobs.is_empty());
}

#[test]
fn an_edit_waiting_for_connect_warns_on_quit_and_can_be_cancelled_from_the_other_panel() {
    let (mut app, copy, id) = sending_back();
    app.active = Side::Right;
    app.disconnect("web");
    app.job_event(id, JobEvent::Finished { complete: false });
    let Effect::Connect { stop, .. } = one(keys(&mut app, &["alt-c"])) else {
        panic!("expected Connect");
    };
    assert!(app.jobs.is_empty());
    assert!(!app.panel(app.active).waits_for_listing());
    quit_with_copy(&mut app, &copy);
    let text = screen_of(&mut app, 16);
    assert!(
        text.contains("1 edited file was left in temporary storage."),
        "{text}"
    );
    keys(&mut app, &["enter"]);
    assert!(!app.quits() && !stop.is_cancelled());
    quit_with_copy(&mut app, &copy);
    let effects = keys(&mut app, &["alt-h"]);
    answer(&mut app, effects, &Listing::Dir(vec![file("notes", 3)]));
    assert_eq!(cursor_name(&app, app.active), "notes");
    assert!(!stop.is_cancelled() && app.edits.kept.is_empty());
    keys(&mut app, &["esc"]);
    assert!(stop.is_cancelled() && app.pending.is_empty());
    assert_matches!(one(keys(&mut app, &["esc"])), Effect::Keep(path) if path == copy);
}

#[test]
fn a_resumed_upload_dismisses_quit_but_a_failed_connection_waits_for_its_answer() {
    for success in [true, false] {
        let (mut app, copy, id) = sending_back();
        app.disconnect("web");
        app.job_event(id, JobEvent::Finished { complete: false });
        let Effect::Connect { connection, .. } = one(keys(&mut app, &["alt-c"])) else {
            panic!("expected Connect");
        };
        let (check, _) = quit_check(keys(&mut app, &["f10"]));
        if success {
            let (handle, _requests) = HostHandle::channel();
            let effects = app.connected("web", connection, handle);
            assert_matches!(
                effects.last(),
                Some(Effect::SendBack { copy: path, .. }) if *path == copy
            );
            app.edits_checked(check, Vec::new());
            assert_eq!(app.front(), Front::Job);
        } else {
            app.edits_checked(check, Vec::new());
            app.closed("web", connection, Some("Connection refused"));
            assert_eq!(app.front(), Front::Dialog(check));
            assert!(keys(&mut app, &["esc"]).is_empty());
            assert!(screen_of(&mut app, 18).contains("Upload not started"));
            assert_matches!(one(keys(&mut app, &["esc"])), Effect::Keep(path) if path == copy);
        }
        assert!(app.dialogs.is_empty() && !app.quits());
    }
}

fn copy_shown_while_connecting() -> (App, PathBuf, u64) {
    let (mut app, copy, id) = sending_back();
    app.disconnect("web");
    app.job_event(id, JobEvent::Finished { complete: false });
    let Effect::Connect { connection, .. } = one(keys(&mut app, &["alt-c"])) else {
        panic!("expected Connect");
    };
    quit_with_copy(&mut app, &copy);
    let effects = keys(&mut app, &["alt-h"]);
    answer(&mut app, effects, &Listing::Dir(vec![file("notes", 3)]));
    (app, copy, connection)
}

#[test]
fn save_as_starts_at_home_when_the_other_panel_shows_the_temporary_copy() {
    let (mut app, copy, connection) = copy_shown_while_connecting();
    app.closed("web", connection, Some("Connection refused"));
    let (_, source, target) = sent_copy(keys(&mut app, &["alt-s", "enter"]));
    assert_eq!(source, copy);
    assert_eq!(target, local("/home/me/notes"));
}

#[test]
fn a_tab_opened_while_connecting_goes_up_when_the_upload_removes_its_directory() {
    let (mut app, copy, connection) = copy_shown_while_connecting();
    let tab = app.shown(Side::Right);
    let (handle, _requests) = HostHandle::channel();
    let effects = app.connected("web", connection, handle);
    let Some(Effect::SendBack { id, .. }) = effects.last() else {
        panic!("expected the upload to resume");
    };
    let effects = app.job_event(*id, JobEvent::Finished { complete: true });
    assert_matches!(&effects[..], [Effect::Discard(path), ..] if *path == copy);
    let dir = Location::Local(copy.parent().unwrap().to_owned());
    app.dir_changed(&dir);
    let refresh = app.take_refreshes();
    assert_eq!(listings(&refresh), [(Side::Right, dir.clone())]);
    let effects = app.take_along(&dir, None);
    assert!(fail(&mut app, refresh, ListErrorKind::NotFound).is_empty());
    let up = fail(&mut app, effects, ListErrorKind::NotFound);
    assert_eq!(listings(&up), [(Side::Right, local("/run/noc"))]);
    answer(&mut app, up, &Listing::Dir(Vec::new()));
    assert_eq!(app.shown(Side::Right), tab);
    assert!(app.dialogs.is_empty());
}

/// Recovery on a lost host where a background delete waits for the connection too.
fn recovery_with_delete() -> (
    App,
    PathBuf,
    CancellationToken,
    oneshot::Receiver<Resolution>,
) {
    let (mut app, connection) = on_a_host();
    let dir = remote("web", "/home/deploy");
    let (delete, _, _, cancel) = delete_job(app.start_delete(dir, &[b"old".to_vec()]));
    app.handle(action(Action::Confirm));
    let (id, _, copy) = selected_copy(f4(&mut app));
    app.job_event(id, JobEvent::Finished { complete: true });
    app.take_edit().unwrap();
    let (job, ..) = sent_copy(app.edited(Ok(Some(before_edit()))));
    app.closed("web", connection, Some("Broken pipe"));
    app.job_event(job, JobEvent::Finished { complete: false });
    let (reply, decision) = oneshot::channel();
    let path = remote("web", "/home/deploy/old");
    app.job_event(delete, failed(path, "Broken pipe".to_owned(), reply));
    (app, copy, cancel, decision)
}

#[test]
fn saving_after_a_failed_connect_leaves_other_jobs_waiting_for_their_own_retry() {
    let (mut app, copy, cancel, mut decision) = recovery_with_delete();
    let Effect::Connect { connection, .. } = one(keys(&mut app, &["alt-c"])) else {
        panic!("expected Connect");
    };
    app.closed("web", connection, Some("Connection refused"));
    let text = screen_of(&mut app, 20);
    assert!(text.contains("Upload not started"), "{text}");
    keys(&mut app, &["alt-s"]);
    app.handle(action(Action::Cancel));
    assert_eq!(screen_of(&mut app, 20), text);
    let (save, _, target) = sent_copy(keys(&mut app, &["alt-s", "enter"]));
    let mut overwrite = back_to(&mut app, save, &copy, target, file("notes", 12).metadata);
    assert!(screen_of(&mut app, 24).contains("File exists"));
    keys(&mut app, &["alt-o"]);
    assert_eq!(overwrite.try_recv(), Ok(Conflict::once(Choice::Overwrite)));
    assert!(!cancel.is_cancelled());
    assert_matches!(
        decision.try_recv(),
        Err(oneshot::error::TryRecvError::Empty)
    );
    let saved = app.job_event(save, JobEvent::Finished { complete: true });
    assert_matches!(&saved[..], [Effect::Discard(path), ..] if *path == copy);
    let text = screen_of(&mut app, 20);
    assert!(
        text.contains("Connection refused") && text.contains("{ Retry }"),
        "{text}"
    );
    let Effect::Connect { connection, .. } = one(keys(&mut app, &["enter"])) else {
        panic!("expected Retry");
    };
    let (handle, _requests) = HostHandle::channel();
    let effects = app.connected("web", connection, handle);
    assert_matches!(&effects[..], [Effect::List { .. }]);
    assert_eq!(decision.try_recv(), Ok(Resolution::once(Decision::Retry)));
    assert_eq!(app.jobs.len(), 1, "only the delete resumes");
}

#[test]
fn cancelling_connect_asks_before_stopping_other_jobs_and_never_resumes_them_later() {
    let (mut app, copy, cancel, mut decision) = recovery_with_delete();
    let Effect::Connect { stop, .. } = one(keys(&mut app, &["alt-c"])) else {
        panic!("expected Connect");
    };
    keys(&mut app, &["esc"]);
    assert!(screen_of(&mut app, 16).contains("Disconnect and stop it?"));
    keys(&mut app, &["enter"]);
    assert!(!stop.is_cancelled() && !cancel.is_cancelled());
    keys(&mut app, &["esc", "alt-y"]);
    assert!(stop.is_cancelled() && cancel.is_cancelled());
    assert!(app.pending.is_empty() && app.jobs.is_empty());
    assert_matches!(one(keys(&mut app, &["esc"])), Effect::Keep(path) if path == copy);
    let Effect::Connect { connection, .. } = one(keys(&mut app, &["shift-r"])) else {
        panic!("expected Reload to connect");
    };
    let (handle, _requests) = HostHandle::channel();
    let effects = app.connected("web", connection, handle);
    assert_matches!(&effects[..], [Effect::List { .. }]);
    assert_matches!(
        decision.try_recv(),
        Err(oneshot::error::TryRecvError::Closed)
    );
}

#[test]
fn cancelling_a_prompt_during_connect_asks_before_stopping_jobs_and_ignores_a_late_connection() {
    let (mut app, copy, cancel, mut decision) = recovery_with_delete();
    let Effect::Connect {
        connection, stop, ..
    } = one(keys(&mut app, &["alt-c"]))
    else {
        panic!("expected Connect");
    };
    app.notice(1, "web", "Touch your key");
    keys(&mut app, &["esc"]);
    assert!(screen_of(&mut app, 16).contains("Disconnect and stop it?"));
    app.prompt_closed(1);
    assert!(app.dialogs.is_empty() && !stop.is_cancelled());

    let (prompt, answers) = ask(2, PromptKind::Secret, "Password: ");
    app.ask(prompt);
    keys(&mut app, &["esc"]);
    assert!(screen_of(&mut app, 16).contains("Disconnect and stop it?"));
    keys(&mut app, &["enter"]);
    assert!(screen_of(&mut app, 16).contains("Password:"));
    assert!(!stop.is_cancelled() && !cancel.is_cancelled());
    keys(&mut app, &["esc", "alt-y"]);
    assert!(stop.is_cancelled());
    assert_eq!(answers.try_recv(), Err(mpsc::TryRecvError::Empty));
    let (handle, _requests) = HostHandle::channel();
    assert!(app.connected("web", connection, handle).is_empty());
    assert_matches!(
        decision.try_recv(),
        Err(oneshot::error::TryRecvError::Empty)
    );
    app.closed("web", connection, Some("Connection timed out"));
    assert!(cancel.is_cancelled() && app.pending.is_empty());
    assert!(!app.hosts.contains_key("web"));
    assert_matches!(
        decision.try_recv(),
        Err(oneshot::error::TryRecvError::Closed)
    );
    assert_eq!(answers.try_recv(), Err(mpsc::TryRecvError::Disconnected));
    assert_matches!(one(keys(&mut app, &["esc"])), Effect::Keep(path) if path == copy);
}

#[test]
fn aborting_f4_never_opens_a_download_whose_success_was_already_queued() {
    let (mut app, _) = on_a_host();
    let (id, _, copy) = selected_copy(f4(&mut app));
    app.abort_job(id);
    assert_eq!(app.fkey_actions()[9], None);
    let effects = app.job_event(id, JobEvent::Finished { complete: true });
    assert_matches!(&effects[..], [Effect::Discard(path)] if *path == copy);
    assert_eq!(app.take_edit(), None);
    assert!(app.jobs.is_empty());
}

#[test]
fn abort_after_a_committed_upload_does_not_offer_to_send_the_copy_again() {
    let (mut app, copy, id) = sending_back();
    app.abort_job(id);
    let effects = app.job_event(id, JobEvent::Finished { complete: true });
    assert_matches!(&effects[..], [Effect::Discard(path), ..] if *path == copy);
    assert!(app.jobs.is_empty());
    assert!(app.dialogs.is_empty());
    app.ask_quit();
    let (check, _) = quit_check(app.copy_kept(&copy, Some(fl!("edit-copy-unchecked").into())));
    app.edits_checked(check, Vec::new());
    let text = screen_of(&mut app, 16);
    assert!(text.contains(&*copy.to_string_lossy()), "{text}");
    assert!(!text.contains("Retry"), "{text}");
    assert!(app.handle(action(Action::Confirm)).is_empty());
    let text = screen_of(&mut app, 16);
    assert!(
        text.contains("1 edited file was left in temporary storage."),
        "{text}"
    );
    assert!(text.contains("[ Yes ] [ Show in tab ] { No }"), "{text}");
    keys(&mut app, &["enter"]);
    assert!(!app.quits() && app.dialogs.is_empty());
}

#[test]
fn a_changed_copy_left_after_an_editor_error_counts_at_quit_without_another_error() {
    let (mut app, _) = on_a_host();
    let (id, _, copy) = selected_copy(f4(&mut app));
    app.job_event(id, JobEvent::Finished { complete: true });
    app.take_edit().unwrap();
    app.edited(Err("Editor failed".to_owned().into()));
    assert_matches!(one(keys(&mut app, &["esc"])), Effect::Discard(path) if path == copy);
    app.copy_kept(&copy, None);
    assert!(app.dialogs.is_empty());
    quit_with_copy(&mut app, &copy);
    let text = screen_of(&mut app, 16);
    assert!(
        text.contains("1 edited file was left in temporary storage."),
        "{text}"
    );
    keys(&mut app, &["enter"]);
    assert!(!app.quits());
}

#[test]
fn only_the_edited_copy_is_read_only_in_the_upload_question() {
    let (mut app, copy, id) = sending_back();
    let mut answer = back_over(&mut app, id, &copy, file("notes", 40).metadata);
    for (key, editable) in [('e', false), ('h', true)] {
        let Effect::Read(read) = one(app.handle(Resolved::Hotkey(key))) else {
            panic!("expected a preview");
        };
        assert_eq!(read.location == Location::Local(copy.clone()), !editable);
        app.read(read.id, Ok(whole("text")));
        assert_eq!(app.supports(Action::Edit), editable);
        assert_eq!(app.supports(Action::SystemOpen), editable);
        if !editable {
            assert!(keys(&mut app, &["f4", "e"]).is_empty());
            assert!(keys(&mut app, &["g", "x"]).is_empty());
            assert!(app.take_handover().is_none());
        }
        app.handle(action(Action::Cancel));
    }
    app.handle(Resolved::Hotkey('o'));
    assert_eq!(answer.try_recv(), Ok(Conflict::once(Choice::Overwrite)));
}

fn notes_taken(app: &mut App, job: u64, source: &Location) -> oneshot::Receiver<Conflict> {
    let (reply, decision) = oneshot::channel();
    let taken = TakenName {
        source: source.clone(),
        target: local("/notes"),
        source_metadata: file("notes", 12).metadata,
        target_metadata: file("notes", 20).metadata,
        free: b"notes_2".to_vec(),
        reply,
    };
    app.job_event(
        job,
        JobEvent::Exists {
            at: Instant::now(),
            taken: Box::new(taken),
        },
    );
    decision
}

#[test]
fn closing_the_preview_during_upload_reconnect_keeps_the_copy_question_waiting() {
    let (mut app, connection) = on_a_host();
    let (job, sources, ..) = copy_job(keys(&mut app, &["f5", "enter"]));
    app.handle(action(Action::Confirm));
    let mut decision = notes_taken(&mut app, job, &sources[0]);
    let Effect::Read(read) = one(keys(&mut app, &["alt-n"])) else {
        panic!("expected the source preview");
    };
    app.read(read.id, Ok(whole("notes\n")));
    let (id, _, copy) = selected_copy(f4(&mut app));
    app.job_event(id, JobEvent::Finished { complete: true });
    assert_eq!(app.take_edit(), Some(copy.clone()));
    app.closed("web", connection, Some("Broken pipe"));
    let failed = ExitStatus::from_raw(1 << 8);
    app.edited(edited_copy(Ok(Some(before_edit().was)), Ok(failed)));
    let Effect::Connect { connection, .. } = one(keys(&mut app, &["alt-u"])) else {
        panic!("expected Upload to connect");
    };
    keys(&mut app, &["esc"]);
    assert_eq!(app.context(), Context::Panel);
    assert_matches!(
        decision.try_recv(),
        Err(oneshot::error::TryRecvError::Empty)
    );

    let (handle, _requests) = HostHandle::channel();
    let effects = app.connected("web", connection, handle);
    assert_matches!(
        &effects[..],
        [Effect::List { .. }, Effect::SendBack { copy: from, .. }] if *from == copy
    );
    assert!(screen_of(&mut app, 20).contains("File exists"));
    assert_matches!(
        one(keys(&mut app, &["enter"])),
        Effect::Read(read) if read.location == sources[0]
    );
    keys(&mut app, &["esc", "alt-o"]);
    assert_eq!(decision.try_recv(), Ok(Conflict::once(Choice::Overwrite)));
}

#[test]
fn cancelling_rename_while_offline_returns_to_the_copy_question_only_on_reconnect() {
    let (mut app, connection) = on_a_host();
    let (job, sources, ..) = copy_job(keys(&mut app, &["f5", "enter"]));
    let mut decision = notes_taken(&mut app, job, &sources[0]);
    keys(&mut app, &["alt-r"]);
    assert_eq!(app.context(), Context::DialogInput);
    app.closed("web", connection, Some("Broken pipe"));
    app.handle(action(Action::Cancel));
    assert!(screen_of(&mut app, 20).contains("Broken pipe"));
    assert_matches!(
        decision.try_recv(),
        Err(oneshot::error::TryRecvError::Empty)
    );
    let Effect::Connect { connection, .. } = one(keys(&mut app, &["enter"])) else {
        panic!("expected Retry to connect");
    };
    let (handle, _requests) = HostHandle::channel();
    app.connected("web", connection, handle);
    assert!(screen_of(&mut app, 20).contains("File exists"));
    keys(&mut app, &["alt-o"]);
    assert_eq!(decision.try_recv(), Ok(Conflict::once(Choice::Overwrite)));
}

#[test]
fn abort_drops_the_held_overwrite_question_even_if_the_host_returns_while_confirming() {
    for connected_first in [false, true] {
        let (mut app, connection) = on_a_host();
        let (job, sources, ..) = copy_job(keys(&mut app, &["f5", "enter"]));
        let mut decision = notes_taken(&mut app, job, &sources[0]);
        app.closed("web", connection, Some("Broken pipe"));
        let Effect::Connect { connection, .. } = one(keys(&mut app, &["enter"])) else {
            panic!("expected Retry to connect");
        };
        keys(&mut app, &["esc"]);
        assert!(screen_of(&mut app, 20).contains("Abort the job?"));
        if !connected_first {
            keys(&mut app, &["alt-y"]);
        }
        let (handle, _requests) = HostHandle::channel();
        app.connected("web", connection, handle);
        if connected_first {
            keys(&mut app, &["alt-y"]);
        }
        assert!(app.in_front().unwrap().cancel.is_cancelled());
        assert!(app.dialogs.is_empty(), "connected first: {connected_first}");
        assert_matches!(
            decision.try_recv(),
            Err(oneshot::error::TryRecvError::Closed)
        );
    }
}

#[test]
fn recovery_precedes_a_background_overwrite_question_held_during_the_edit() {
    for lost in [None, Some("before"), Some("after")] {
        let (mut app, connection) = on_a_host();
        let (job, sources, ..) = copy_job(keys(&mut app, &["f5", "enter"]));
        app.handle(action(Action::Confirm));
        let (id, _, copy) = selected_copy(f4(&mut app));
        app.job_event(id, JobEvent::Finished { complete: true });
        assert_eq!(app.take_edit(), Some(copy.clone()));

        if lost == Some("before") {
            app.closed("web", connection, Some("Broken pipe"));
        }
        let mut decision = notes_taken(&mut app, job, &sources[0]);
        if lost == Some("after") {
            app.closed("web", connection, Some("Broken pipe"));
        }
        let status = ExitStatus::from_raw(1 << 8);
        app.edited(edited_copy(Ok(Some(before_edit().was)), Ok(status)));
        let text = screen_of(&mut app, 20);
        assert!(text.contains("{ Edit } [ Upload ]"), "{text}");
        keys(&mut app, &["enter"]);
        assert_eq!(app.take_edit(), Some(copy.clone()));
        assert!(app.edited(Ok(Some(before_edit()))).is_empty());
        assert_matches!(one(keys(&mut app, &["alt-k"])), Effect::Keep(path) if path == copy);
        assert_matches!(
            decision.try_recv(),
            Err(oneshot::error::TryRecvError::Empty)
        );
        if lost.is_some() {
            let Effect::Connect { connection, .. } = one(keys(&mut app, &["enter"])) else {
                panic!("expected Retry for the waiting copy");
            };
            let (handle, _requests) = HostHandle::channel();
            app.connected("web", connection, handle);
        }
        assert!(screen_of(&mut app, 20).contains("File exists"));
        keys(&mut app, &["alt-o"]);
        assert_eq!(decision.try_recv(), Ok(Conflict::once(Choice::Overwrite)));
    }
}

#[test]
fn a_save_before_an_editor_error_recovers_before_connection_in_either_order() {
    let failed = ExitStatus::from_raw(1 << 8);
    for lost_first in [true, false] {
        let (mut app, connection) = on_a_host();
        let (id, remote, copy) = selected_copy(f4(&mut app));
        app.job_event(id, JobEvent::Finished { complete: true });
        assert_eq!(app.take_edit(), Some(copy.clone()));
        if lost_first {
            app.closed("web", connection, Some("Broken pipe"));
        }
        let saved = || edited_copy(Ok(Some(before_edit().was)), Ok(failed));
        assert!(app.edited(saved()).is_empty());
        if !lost_first {
            app.closed("web", connection, Some("Broken pipe"));
        }
        let text = screen_of(&mut app, 20);
        for line in [
            "Review changes",
            "The editor exited with exit status: 1",
            "Broken pipe",
            &copy.to_string_lossy(),
            "{ Edit } [ Upload ] [ Save as… ] [ Show in tab ] [ Keep ]",
        ] {
            assert!(text.contains(line), "missing {line}: {text}");
        }
        assert!(app.jobs.is_empty() && app.pending.is_empty());
        assert_eq!(app.dialogs.len(), 1);
        assert!(keys(&mut app, &["enter"]).is_empty());
        assert_eq!(app.take_edit(), Some(copy.clone()));
        assert!(app.edited(saved()).is_empty());
        assert!(screen_of(&mut app, 20).contains("{ Edit } [ Upload ]"));
        let Effect::Connect { connection, .. } = one(keys(&mut app, &["alt-u"])) else {
            panic!("expected Upload to connect");
        };
        let (handle, _requests) = HostHandle::channel();
        let effects = app.connected("web", connection, handle);
        assert_matches!(
            &effects[..],
            [Effect::List { .. }, Effect::SendBack { copy: from, target, .. }]
                if *from == copy && *target == remote
        );
    }
}

#[test]
fn reviewing_a_saved_change_precedes_queued_editors_and_still_requires_upload() {
    let (mut app, _) = on_a_host();
    let pending = keys(&mut app, &["f4"]);
    let dir = remote("web", "/home/deploy");
    let effects = app.edit_file(app.shown(Side::Left), dir, b"notes", Some(7), None);
    let (first, original, copy) = selected_copy(effects);
    let (second, _, other) = selected_copy(answer_sniff(&mut app, pending, TEXT));
    app.job_event(first, JobEvent::Finished { complete: true });
    assert_eq!(app.take_edit(), Some(copy.clone()));
    app.job_event(second, JobEvent::Finished { complete: true });
    let error = ExitStatus::from_raw(1 << 8);
    assert!(
        app.edited(edited_copy(Ok(Some(before_edit().was)), Ok(error)))
            .is_empty()
    );
    assert!(app.take_handover().is_none());
    let (save, source, target) = sent_copy(keys(&mut app, &["alt-s", "enter"]));
    assert_eq!((source, target), (copy.clone(), local("/notes")));
    app.job_event(save, JobEvent::EditFailed("Disk full".to_owned().into()));
    let text = screen_of(&mut app, 20);
    for line in ["exit status: 1", "Disk full", "{ Edit } [ Upload ]"] {
        assert!(text.contains(line), "missing {line}: {text}");
    }
    keys(&mut app, &["alt-e"]);
    assert_matches!(
        app.take_handover(),
        Some(Handover::Edit { file, line: Some(7), copy: true }) if file == copy
    );
    app.edited(Err("Verification failed".to_owned().into()));
    assert!(app.take_handover().is_none());
    let text = screen_of(&mut app, 20);
    assert!(
        text.contains("Cannot edit") && !text.contains("Upload"),
        "{text}"
    );
    keys(&mut app, &["enter"]);
    assert_eq!(app.take_edit(), Some(copy.clone()));
    assert!(app.edited(Ok(Some(before_edit()))).is_empty());
    assert!(app.take_handover().is_none());
    let (id, from, to) = sent_copy(keys(&mut app, &["alt-u"]));
    assert_eq!((from, to), (copy, original));
    assert!(app.take_handover().is_none());
    app.job_event(id, JobEvent::Finished { complete: true });
    assert_eq!(app.take_edit(), Some(other));
}

#[test]
fn reverting_an_edit_in_recovery_leaves_another_job_waiting_for_its_host() {
    let (mut app, connection) = on_a_host();
    let dir = remote("web", "/home/deploy");
    let (_, _, _, cancel) = delete_job(app.start_delete(dir, &[b"old".to_vec()]));
    app.handle(action(Action::Confirm));
    let (id, _, copy) = selected_copy(f4(&mut app));
    app.job_event(id, JobEvent::Finished { complete: true });
    app.take_edit().unwrap();
    app.closed("web", connection, Some("Broken pipe"));
    app.edited(edited_copy(
        Ok(Some(before_edit().was)),
        Ok(ExitStatus::from_raw(1 << 8)),
    ));
    assert!(keys(&mut app, &["enter"]).is_empty());
    assert_eq!(app.take_edit(), Some(copy.clone()));
    assert_matches!(one(app.edited(Ok(None))), Effect::Discard(path) if path == copy);
    assert!(!cancel.is_cancelled());
    assert_eq!(app.dialogs.len(), 1);
    assert!(screen_of(&mut app, 20).contains("Lost the connection"));
    assert_matches!(one(keys(&mut app, &["enter"])), Effect::Connect { .. });
}

#[test]
fn retry_after_a_failed_check_needs_permission_to_send_a_previous_write() {
    let (mut app, _) = on_a_host();
    let (id, remote, copy) = selected_copy(f4(&mut app));
    app.job_event(id, JobEvent::Finished { complete: true });
    assert_eq!(app.take_edit(), Some(copy.clone()));
    let failed = ExitStatus::from_raw(1 << 8);
    let unchecked = Err("Verification failed".to_owned().into());
    assert!(app.edited(edited_copy(unchecked, Ok(failed))).is_empty());
    let text = screen_of(&mut app, 20);
    for line in [
        "Cannot edit",
        "exit status: 1",
        "Verification failed",
        "{ Retry }",
    ] {
        assert!(text.contains(line), "missing {line}: {text}");
    }
    assert!(!text.contains("Upload"), "{text}");
    keys(&mut app, &["enter"]);
    assert_eq!(app.take_edit(), Some(copy.clone()));
    assert!(app.edited(Ok(Some(before_edit()))).is_empty());
    assert!(screen_of(&mut app, 20).contains("{ Edit } [ Upload ]"));
    let (_, source, target) = sent_copy(keys(&mut app, &["alt-u"]));
    assert_eq!((source, target), (copy, remote));
}

#[test]
fn an_editor_failure_names_the_copy_and_retry_reopens_it_under_the_same_guard() {
    let (mut app, _) = on_a_host();
    let (id, _, copy) = selected_copy(f4(&mut app));
    app.job_event(id, JobEvent::Finished { complete: true });
    app.take_edit().unwrap();
    app.edited(edited_copy(Ok(None), Ok(ExitStatus::from_raw(1 << 8))));
    let text = screen_of(&mut app, 20);
    assert!(text.contains(&*copy.to_string_lossy()), "{text}");
    assert!(app.handle(action(Action::Confirm)).is_empty());
    assert_matches!(
        app.take_handover(),
        Some(Handover::Edit { file, copy: true, .. }) if file == copy
    );
    let (job, ..) = sent_copy(app.edited(Ok(Some(before_edit()))));
    let reason = fl!("error-changed");
    app.job_event(job, JobEvent::EditFailed(reason.clone().into()));
    let text = screen_of(&mut app, 20);
    assert!(text.contains(&reason), "{text}");
    let effects = app.handle(action(Action::Cancel));
    assert_matches!(&effects[..], [Effect::Keep(path)] if *path == copy);
}

#[test]
fn retrying_the_editor_uses_the_local_copy_and_only_needs_a_connection_to_send_it_back() {
    let (mut app, _) = on_a_host();
    let (id, _, copy) = selected_copy(f4(&mut app));
    app.job_event(id, JobEvent::Finished { complete: true });
    app.take_edit().unwrap();
    app.disconnect("web");
    app.edited(Err("editor failed".to_owned().into()));
    assert!(screen_of(&mut app, 20).contains("{ Retry }"));
    assert!(keys(&mut app, &["enter"]).is_empty());
    assert_matches!(
        app.take_handover(),
        Some(Handover::Edit { file, copy: true, .. }) if file == copy
    );
    assert!(app.pending.is_empty());
    assert!(app.edited(Ok(Some(before_edit()))).is_empty());
    let text = screen_of(&mut app, 20);
    assert!(
        text.contains("Upload not started") && text.contains("{ Connect and upload }"),
        "{text}"
    );
    assert_matches!(one(keys(&mut app, &["esc"])), Effect::Keep(path) if path == copy);
}

#[test]
fn an_edited_copy_asks_before_it_goes_over_a_file_changed_meanwhile() {
    for time in [false, true] {
        let (mut app, copy, id) = sending_back();
        let mut there = file("notes", 12).metadata;
        if time {
            there.modified = there.modified.map(|time| time + Duration::from_secs(1));
        } else {
            there.size = Some(40);
        }
        let mut answer = back_over(&mut app, id, &copy, there);
        assert!(answer.try_recv().is_err(), "it waits");
        let text = screen_of(&mut app, 24);
        let lines = [
            "Edit",
            "web:/home/deploy/notes",
            "It changed while it was edited.",
            "Edited",
            "On the host",
            "Cancel keeps the changes in",
            &copy.to_string_lossy(),
            "[ Overwrite ] [ Use another name… ] { Cancel }",
        ];
        let mut rows = text.lines();
        for line in lines {
            assert!(rows.any(|row| row.contains(line)), "{line}: {text}");
        }
        // Times a second apart tell apart.
        let host = if time { "19:26:41" } else { "19:26:40" };
        let shows = |label: &str, time: &str| {
            text.lines()
                .any(|row| row.contains(label) && row.contains(time))
        };
        assert!(
            shows("Edited", "19:26:40") && shows("On the host", host),
            "{text}"
        );

        // Cancel leaves the copy where the question said, with no other word of it.
        let kept = app.handle(action(Action::Confirm));
        assert_matches!(&kept[..], [Effect::Keep(path)] if *path == copy);
        assert_eq!(answer.try_recv(), Ok(Conflict::once(Choice::Abort)));
        let effects = app.job_event(id, JobEvent::Finished { complete: false });
        assert!(
            !effects
                .iter()
                .any(|effect| matches!(effect, Effect::Discard(_))),
            "{effects:?}"
        );
        assert!(app.dialogs.is_empty(), "time: {time}");
    }
}

#[test]
fn an_edited_copy_goes_beside_a_file_changed_meanwhile_or_over_it() {
    let (mut app, copy, id) = sending_back();
    let mut answer = back_over(&mut app, id, &copy, file("notes", 40).metadata);
    app.handle(Resolved::Hotkey('r'));
    assert!(screen(&mut app).contains("notes_2"));
    app.handle(action(Action::Confirm));
    let beside = Conflict::once(Choice::Rename(b"/home/deploy/notes_2".to_vec()));
    assert_eq!(answer.try_recv(), Ok(beside));
    let effects = app.job_event(id, JobEvent::Finished { complete: true });
    assert!(
        effects
            .iter()
            .any(|effect| matches!(effect, Effect::Discard(path) if *path == copy)),
        "{effects:?}"
    );

    let (mut app, copy, id) = sending_back();
    let mut answer = back_over(&mut app, id, &copy, file("notes", 40).metadata);
    app.handle(Resolved::Hotkey('o'));
    assert_eq!(answer.try_recv(), Ok(Conflict::once(Choice::Overwrite)));
}

#[test]
fn the_question_shows_where_the_copy_stays_whole_in_a_long_runtime_directory() {
    let (mut app, _) = on_a_host();
    let runtime = "/var/folders/z6/pv5bztbx7mgc767y8yrs55940000gn/T/noc-501";
    app.set_runtime_dir(PathBuf::from(runtime));
    let (id, ..) = selected_copy(f4(&mut app));
    app.job_event(id, JobEvent::Finished { complete: true });
    let copy = app.take_edit().unwrap();
    let (job, ..) = sent_copy(app.edited(Ok(Some(before_edit()))));
    let _answer = back_over(&mut app, job, &copy, file("notes", 40).metadata);
    let text = screen_of(&mut app, 30);
    // What the dialog's rows say, one after another.
    let rows: String = text
        .lines()
        .filter_map(|line| line.split('║').nth(2))
        .map(str::trim)
        .collect();
    assert!(rows.contains(&*copy.to_string_lossy()), "{text}");
}

#[test]
fn a_name_rename_gives_the_copy_that_is_taken_too_is_asked_about_as_any() {
    let (mut app, copy, id) = sending_back();
    let mut answer = back_over(&mut app, id, &copy, file("notes", 40).metadata);
    app.handle(Resolved::Hotkey('r'));
    app.dialogs[0].dialog.set_text(0, "notes.orig");
    app.handle(action(Action::Confirm));
    let beside = Conflict::once(Choice::Rename(b"/home/deploy/notes.orig".to_vec()));
    assert_eq!(answer.try_recv(), Ok(beside));
    // A backup as the original came is no reason to go over it without a question.
    let orig = remote("web", "/home/deploy/notes.orig");
    let mut answer = back_to(&mut app, id, &copy, orig, file("notes", 12).metadata);
    assert!(answer.try_recv().is_err());
    let text = screen_of(&mut app, 24);
    assert!(
        text.contains("File exists") && !text.contains("It changed"),
        "{text}"
    );
    // Abort ends the job; the copy stays, and the user hears where.
    app.handle(Resolved::Hotkey('a'));
    assert_eq!(answer.try_recv(), Ok(Conflict::once(Choice::Abort)));
    let effects = app.job_event(id, JobEvent::Finished { complete: false });
    assert!(
        !effects
            .iter()
            .any(|effect| matches!(effect, Effect::Discard(_))),
        "{effects:?}"
    );
    assert!(screen_of(&mut app, 24).contains("Upload failed"));
}

#[test]
fn f4_on_a_symlink_on_a_host_edits_the_file_it_leads_to() {
    let (mut app, _) = on_a_host();
    let real = remote("web", "/srv/dotfiles/notes.txt");
    let sniffed = Sniffed {
        real: Some(real.clone()),
        ..TEXT
    };
    let effects = app.handle(action(Action::Edit));
    let (id, source, copy) = selected_copy(answer_sniff(&mut app, effects, sniffed));
    assert_eq!(source, real, "what it leads to");
    assert_eq!(copy.file_name().unwrap(), "notes", "by the symlink's name");
    app.job_event(id, JobEvent::Finished { complete: true });
    app.take_edit().unwrap();
    let (id, _, target) = sent_copy(app.edited(Ok(Some(before_edit()))));
    assert_eq!(target, real, "back to it, and the symlink stays");
    let mut answer = back_to(&mut app, id, &copy, target, file("notes", 12).metadata);
    assert_eq!(answer.try_recv(), Ok(Conflict::once(Choice::Overwrite)));
    let job = app.jobs.iter().find(|job| job.id == id).unwrap();
    let dirs = [
        remote("web", "/home/deploy"),
        remote("web", "/srv/dotfiles"),
    ];
    assert_eq!(job.changes, dirs, "both read again once it is back");
}

#[test]
fn a_file_on_a_host_that_cannot_be_looked_at_is_not_copied() {
    let (mut app, _) = on_a_host();
    let Effect::Sniff { id, .. } = one(app.handle(action(Action::Edit))) else {
        panic!("expected a look at the file");
    };
    let why = "The host does not tell where the symlink leads.";
    assert!(app.sniffed(id, Err(why.to_owned().into())).is_empty());
    let text = screen_of(&mut app, 14);
    assert!(
        shows_problem(&text, "Cannot edit", Some("web:/home/deploy/notes"), why),
        "{text}"
    );
    assert!(text.contains("{ Retry } [ Cancel ]"), "{text}");
    assert_matches!(
        one(app.handle(action(Action::Confirm))),
        Effect::Sniff { .. },
        "Retry looks again"
    );
}

#[test]
fn a_host_that_tells_no_time_is_asked_about() {
    for size in [true, false] {
        let (mut app, copy, id) = sending_back();
        let mut there = file("notes", 12).metadata;
        there.modified = None;
        if !size {
            there.size = None;
        }
        let mut answer = back_over(&mut app, id, &copy, there);
        assert!(answer.try_recv().is_err());
        let text = screen_of(&mut app, 24);
        assert!(text.contains("It changed while it was edited."), "{text}");
        // Dashes in place of what is unknown, the time where the other time is.
        let column = |label: &str, part: &str| {
            let row = text.lines().find(|row| row.contains(label));
            row.and_then(|row| row.find(part))
        };
        let there = if size { "12 bytes  -" } else { " -  -" };
        let unknown = column("On the host", &format!("{there}--------- --:--:--"));
        assert!(unknown.is_some(), "{text}");
        let unknown = unknown.map(|at| at + there.len() - 1);
        assert_eq!(unknown, column("Edited", "2023-11-14"), "{text}");
    }
}

#[test]
fn a_copy_s_directory_names_its_host_within_the_longest_name() {
    use crate::tui::app::editing::copy_path;

    let pid = std::process::id();
    let path = copy_path(Path::new("/run/noc"), ("edit", 3), "a/b", b".bashrc");
    let own = format!("/run/noc/edit-{pid}-3-a_b/.bashrc");
    assert_eq!(path, Path::new(&own));
    let escaped = copy_path(Path::new("/run/noc"), ("edit", 3), "a/b", b"/etc/.bashrc");
    assert_eq!(escaped, path);

    let host = "é".repeat(200);
    let path = copy_path(Path::new("/run/noc"), ("edit", 3), &host, b"notes");
    let dir = path.parent().and_then(Path::file_name).unwrap();
    assert!(dir.len() <= 255, "{}", dir.len());
    assert!(
        dir.len() > 250,
        "as much of the host as fits: {}",
        dir.len()
    );
    assert!(dir.to_str().is_some(), "cut between characters");
    assert_eq!(path.file_name().unwrap(), "notes");
}

#[test]
fn an_unchanged_copy_goes_and_one_that_cannot_go_back_stays() {
    let (mut app, connection) = on_a_host();
    let (id, _, target) = selected_copy(f4(&mut app));
    app.job_event(id, JobEvent::Finished { complete: true });
    let copy = app.take_edit().unwrap();
    assert_eq!(copy, target);
    let effects = app.edited(Ok(None));
    assert_matches!(&effects[..], [Effect::Discard(path)] if *path == copy);

    // The upload fails: the copy stays, and the user hears where it is.
    let (id, ..) = selected_copy(f4(&mut app));
    app.job_event(id, JobEvent::Finished { complete: true });
    let copy = app.take_edit().unwrap();
    let (id, ..) = sent_copy(app.edited(Ok(Some(before_edit()))));
    let effects = app.job_event(id, JobEvent::Finished { complete: false });
    assert!(
        !effects
            .iter()
            .any(|effect| matches!(effect, Effect::Discard(_)))
    );
    let text = screen_of(&mut app, 16);
    assert!(text.contains("Upload failed"), "{text}");
    assert!(text.contains("web:/home/deploy/notes"), "{text}");
    assert!(text.contains("The upload did not finish."), "{text}");
    assert!(text.contains(&*copy.to_string_lossy()), "{text}");
    assert!(
        text.contains("{ Retry upload } [ Edit ] [ Save as… ] [ Show in tab ] [ Keep ]"),
        "{text}"
    );
    // Retry upload removes the temporary copy once the upload succeeds.
    let (id, source, target) = sent_copy(app.handle(action(Action::Confirm)));
    assert_eq!(source, copy);
    assert_eq!(target, remote("web", "/home/deploy/notes"));
    let effects = app.job_event(id, JobEvent::Finished { complete: true });
    assert!(
        effects
            .iter()
            .any(|effect| matches!(effect, Effect::Discard(path) if *path == copy)),
        "{effects:?}"
    );

    // So does one whose host is gone by then.
    let (id, ..) = selected_copy(f4(&mut app));
    app.job_event(id, JobEvent::Finished { complete: true });
    app.take_edit().unwrap();
    app.closed("web", connection, Some("Broken pipe"));
    assert!(app.edited(Ok(Some(before_edit()))).is_empty());
    assert!(
        app.jobs.is_empty(),
        "no upload through the closed connection"
    );
    let text = screen_of(&mut app, 16);
    assert!(text.contains("Upload not started"), "{text}");
    assert!(text.contains("Broken pipe"), "{text}");
    // Connect and upload sends the copy back as soon as the connection succeeds.
    assert!(
        text.contains("{ Connect and upload } [ Edit ] [ Save as… ] [ Show in tab ] [ Keep ]"),
        "{text}"
    );
    let Effect::Connect { connection, .. } = one(app.handle(action(Action::Confirm))) else {
        panic!("expected a connection");
    };
    assert!(app.dialogs.is_empty(), "nothing asks");
    let (handle, _requests) = HostHandle::channel();
    let effects = app.connected("web", connection, handle);
    let Some(Effect::SendBack { id, target, .. }) = effects.last() else {
        panic!("expected an upload, got {effects:?}");
    };
    assert_eq!(*target, remote("web", "/home/deploy/notes"));
    app.job_event(*id, JobEvent::Finished { complete: false });
    assert!(screen_of(&mut app, 20).contains("Upload failed"));
}

#[test]
fn a_host_given_up_ends_the_jobs_of_f4() {
    // While the copy comes: the partial copy goes, and there is nothing to edit.
    let (mut app, connection) = on_a_host();
    let (_, _, copy) = selected_copy(f4(&mut app));
    assert!(
        app.closed("web", connection, Some("Broken pipe"))
            .is_empty()
    );
    app.handle(action(Action::Cancel));
    let effects = app.handle(Resolved::Hotkey('y'));
    assert!(
        effects
            .iter()
            .any(|effect| matches!(effect, Effect::Discard(path) if *path == copy)),
        "{effects:?}"
    );
    assert!(app.jobs.is_empty());
    assert_eq!(app.take_edit(), None);

    // While the edited copy goes back: it stays, and the user hears where.
    let (mut app, connection) = on_a_host();
    let (id, ..) = selected_copy(f4(&mut app));
    app.job_event(id, JobEvent::Finished { complete: true });
    let copy = app.take_edit().unwrap();
    let (id, ..) = sent_copy(app.edited(Ok(Some(before_edit()))));
    assert!(
        app.closed("web", connection, Some("Broken pipe"))
            .is_empty()
    );
    assert!(app.jobs[0].cancel.is_cancelled());
    let mut late = back_over(&mut app, id, &copy, file("notes", 40).metadata);
    assert_matches!(late.try_recv(), Err(oneshot::error::TryRecvError::Closed));
    assert!(app.dialogs.is_empty());
    assert!(
        app.job_event(id, JobEvent::Finished { complete: false })
            .is_empty()
    );
    assert!(app.jobs.is_empty());
    let text = screen_of(&mut app, 16);
    assert!(text.contains("Upload failed"), "{text}");
    assert!(text.contains("Broken pipe"), "{text}");
    assert!(text.contains(&*copy.to_string_lossy()), "{text}");
}

#[test]
fn disconnect_waits_for_a_confirmed_upload_without_retrying_or_reconnecting() {
    let (mut app, copy, id) = sending_back();
    assert!(app.disconnect("web").is_empty());
    assert!(app.jobs[0].cancel.is_cancelled());
    assert!(app.dialogs.is_empty());
    let effects = app.job_event(id, JobEvent::Finished { complete: true });
    assert_matches!(&effects[..], [Effect::Discard(path)] if *path == copy);
    assert!(app.jobs.is_empty());
    assert!(app.dialogs.is_empty());
    assert!(!app.hosts.contains_key("web"));
}
