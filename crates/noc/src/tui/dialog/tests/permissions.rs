use noc_ops::ModeChange;
use noc_vfs::FileKind::{Dir, File};

use super::*;
use crate::tui::mouse::find;

fn skipped_link() -> (Callout, String) {
    (Callout::Info, "Skipping 1 symlink".to_owned())
}

fn click(dialog: &mut Dialog, text: &str) -> DialogEvent {
    let terminal = draw(dialog, 64, 16);
    let at = find(terminal.backend().buffer(), text);
    dialog.pointer(Pointer {
        press: Press::Click,
        at,
    })
}

#[test]
fn attributes_show_a_dash_only_under_the_mixed_column() {
    let modes = [(Dir, 0o2750), (Dir, 0o2740)];
    let dialog = Dialog::permissions("R&D", &modes, None);
    let terminal = draw(&dialog, 64, 16);
    insta::assert_snapshot!(terminal.backend());
    let buffer = terminal.backend().buffer();
    find(buffer, "R&D");
    find(buffer, "drwxr-?---");
    find(buffer, "mixed");
    let y = find(buffer, "Execute").y + 1;
    let row: String = (0..buffer.area.width)
        .map(|x| buffer[(x, y)].symbol())
        .collect();
    let digits: String = row
        .chars()
        .filter(|c| c.is_ascii_digit() || *c == '–')
        .collect();
    assert_eq!(digits, "7–0");
}

#[test]
fn a_short_screen_can_page_through_exclusions_without_leaving_the_matrix() {
    let message = "Skipping 2 unsupported entries\n4 files";
    let mut dialog = Dialog::permissions(message, &[(File, 0o640)], Some(skipped_link()));
    insta::assert_snapshot!(draw(&dialog, 64, 16).backend());
    let first = draw(&dialog, 80, 13);
    find(first.backend().buffer(), "▌ i Skipping 1 symlink");
    dialog.handle(action(Action::PageDown));
    find(
        draw(&dialog, 80, 13).backend().buffer(),
        "Skipping 2 unsupported entries",
    );
    dialog.handle(action(Action::PageDown));
    find(draw(&dialog, 80, 13).backend().buffer(), "4 files");
    dialog.handle(action(Action::PageUp));
    find(
        draw(&dialog, 80, 13).backend().buffer(),
        "Skipping 2 unsupported entries",
    );
    assert_eq!(dialog.focus, Focus::Check(1));
}

#[test]
fn a_long_target_scrolls_without_losing_the_last_cell_of_a_full_row() {
    let head = "/0123456789012345678901234567";
    let notice = (Callout::Info, format!("{head}/end"));
    let mut dialog = Dialog::permissions("", &[], Some(notice));
    find(draw(&dialog, 40, 14).backend().buffer(), head);
    dialog.handle(action(Action::PageDown));
    find(draw(&dialog, 40, 14).backend().buffer(), "/end");
    assert_eq!(dialog.focus, Focus::Check(0));
    dialog.handle(action(Action::PageUp));
    find(draw(&dialog, 40, 14).backend().buffer(), head);
}

#[test]
fn follow_without_links_stays_visible_but_takes_no_click_letter_or_focus() {
    let mut dialog = Dialog::permissions("file", &[(File, 0o644)], None);
    find(draw(&dialog, 40, 3).backend().buffer(), "Follow symlinks");
    let terminal = draw(&dialog, 64, 16);
    let buffer = terminal.backend().buffer();
    let at = find(buffer, "Follow symlinks");
    let dim = buffer[at].style();
    assert!(dim.add_modifier.contains(Modifier::DIM));
    for x in at.x - 4..at.x + 15 {
        assert_eq!(buffer[(x, at.y)].style(), dim);
    }
    assert!(!dialog.letters().contains(&'f'));
    dialog.handle(Resolved::Hotkey('f'));
    click(&mut dialog, "Follow symlinks");
    assert_eq!(dialog.focus, Focus::Check(1));
    assert!(!dialog.checked(0));
    assert_eq!(dialog.handle(action(Action::Confirm)), DialogEvent::Pending);
    assert_eq!(click(&mut dialog, "OK"), DialogEvent::Pending);
    dialog.handle(Resolved::Hotkey('c'));
    dialog.handle(action(Action::NextField));
    assert_eq!(dialog.focused_button(), Some(Button::Cancel));
}

#[test]
fn only_follow_and_cancel_are_available_without_targets() {
    let mut dialog = Dialog::permissions("", &[], Some(skipped_link()));
    for height in 3..=14 {
        let terminal = draw(&dialog, 40, height);
        find(terminal.backend().buffer(), "Follow symlinks");
        if height >= 12 {
            find(terminal.backend().buffer(), "Cancel");
        }
    }
    assert_eq!(dialog.focus, Focus::Check(0));
    assert_eq!(dialog.stops(), [Focus::Check(0), Focus::Button(1)]);
    assert_eq!(dialog.letters(), ['f']);
    for c in ['1', 'u', 'c', 'o'] {
        assert_eq!(dialog.handle(Resolved::Hotkey(c)), DialogEvent::Pending);
    }
    click(&mut dialog, "Sticky");
    dialog.paste("755", &mut Registers::default());
    assert_eq!(dialog.handle(action(Action::Confirm)), DialogEvent::Pending);
    assert_eq!(dialog.focus, Focus::Check(0));
    assert!(dialog.mode_change().is_none());
    assert!(!dialog.button_enabled(Button::Ok));
    dialog.handle(action(Action::Toggle));
    dialog.set_permissions(Some((Callout::Info, "link to R&D".into())), &[(Dir, 0o750)]);
    assert!(dialog.checked(0));
    assert_eq!(dialog.focus, Focus::Check(0));
    assert_eq!(dialog.text(), "0750");
    assert!(!dialog.button_enabled(Button::Ok));
    click(&mut dialog, "Follow symlinks");
    assert!(!dialog.checked(0));
}

#[test]
fn resolving_links_preserves_explicit_checks_and_recomputes_untouched_bits() {
    let mut dialog = Dialog::permissions("file and link", &[(File, 0o640)], Some(skipped_link()));
    dialog.handle(Resolved::Hotkey('7'));
    assert_eq!(dialog.text(), "0740");
    dialog.handle(Resolved::Hotkey('c'));
    dialog.handle(action(Action::Left));
    dialog.handle(Resolved::Hotkey('f'));
    dialog.set_permissions(Some((Callout::Info, "Reading targets".into())), &[]);
    assert!(dialog.checked(0));
    assert_eq!(dialog.focus, Focus::Check(0));
    assert_eq!(dialog.mode_change(), None);
    assert!(!dialog.button_enabled(Button::Ok));
    dialog.set_permissions(None, &[(File, 0o640), (Dir, 0o2755)]);
    assert_eq!(dialog.focus, Focus::Check(0));
    assert!(dialog.checked(0));
    assert_eq!(dialog.text(), "");
    let change = dialog.mode_change().unwrap();
    assert_eq!(change.mask, 0o100);
    assert_eq!(change.apply(0o640), 0o740);
    assert_eq!(change.apply(0o2755), 0o2755);
    dialog.handle(Resolved::Hotkey('f'));
    dialog.set_permissions(Some(skipped_link()), &[(File, 0o640)]);
    assert_eq!(dialog.text(), "0740");
}

#[test]
fn arrows_cross_the_matrix_and_mixed_checks_cycle_through_set_clear_and_leave() {
    let mut dialog = Dialog::permissions("files", &[(File, 0o644), (File, 0o664)], None);
    for key in [Action::Right, Action::Down, Action::Toggle] {
        dialog.handle(action(key));
    }
    assert_eq!(dialog.focus, Focus::Check(5));
    assert_eq!(dialog.text(), "0664");
    assert_eq!(dialog.mode_change().unwrap().apply(0o644), 0o664);
    click(&mut dialog, "] 5");
    assert_eq!(dialog.text(), "0644");
    assert_eq!(dialog.mode_change().unwrap().apply(0o664), 0o644);
    dialog.handle(Resolved::Hotkey('5'));
    assert_eq!(dialog.mode_change(), None);
    assert!(!dialog.button_enabled(Button::Ok));
    assert_eq!(dialog.text(), "");
    for key in [Action::Left, Action::Up, Action::Toggle, Action::Toggle] {
        dialog.handle(action(key));
    }
    assert_eq!(dialog.focus, Focus::Check(1));
    assert!(dialog.checked(1));
    assert_eq!(dialog.mode_change(), None);
}

#[test]
fn each_of_the_twelve_checks_has_a_hotkey_and_a_tab_stop() {
    let mut dialog = Dialog::permissions("files", &[(File, 0)], Some(skipped_link()));
    for (index, c) in "123456789ugs".chars().enumerate() {
        assert_eq!(dialog.focus, Focus::Check(index + 1));
        dialog.handle(Resolved::Hotkey(c));
        assert!(dialog.checked(index + 1));
        dialog.handle(action(Action::NextField));
    }
    assert_eq!(dialog.focus, Focus::Field(0));
    assert_eq!(dialog.mode(), Mode::Insert);
    assert_eq!(dialog.text(), "7777");
    assert_eq!(
        dialog.letters(),
        "123456789ugscfo".chars().collect::<Vec<_>>()
    );
    assert_eq!(dialog.mode_change().unwrap().apply(0), 0o7777);
    find(draw(&dialog, 64, 16).backend().buffer(), "-rwsrwsrwt");
    dialog.handle(action(Action::PrevField));
    assert_eq!(dialog.focus, Focus::Check(12));
}

#[test]
fn three_typed_digits_preserve_special_bits_and_a_leading_zero_clears_them() {
    let mut dialog = Dialog::permissions("file", &[(File, 0o2750)], None);
    dialog.handle(Resolved::Hotkey('c'));
    dialog.handle(action(Action::DeleteToStart));
    typed(&mut dialog, "755");
    let change = dialog.mode_change().unwrap();
    assert_eq!(change.mask, 0o777);
    assert_eq!(change.apply(0o2750), 0o2755);
    assert!(dialog.checked(11));
    find(draw(&dialog, 64, 16).backend().buffer(), "-rwxr-sr-x");
    dialog.handle(action(Action::TextStart));
    typed(&mut dialog, "0");
    assert_eq!(dialog.mode_change().unwrap().apply(0o2750), 0o755);
    assert!(!dialog.checked(11));
    dialog.handle(action(Action::Backspace));
    assert_eq!(dialog.mode_change(), Some(change));
    assert_eq!(
        dialog.handle(Resolved::Hotkey('o')),
        DialogEvent::Pressed(Button::Ok)
    );
}

#[test]
fn removing_the_leading_digit_after_a_check_undoes_only_the_typed_special_bits() {
    let mut dialog = Dialog::permissions("file", &[(File, 0o750)], None);
    dialog.handle(Resolved::Hotkey('c'));
    dialog.handle(action(Action::DeleteToStart));
    typed(&mut dialog, "4755");
    dialog.handle(Resolved::Hotkey('9'));
    assert_eq!(dialog.text(), "4754");
    assert_eq!(dialog.mode_change().unwrap().apply(0o750), 0o4754);
    dialog.handle(Resolved::Hotkey('c'));
    dialog.handle(action(Action::TextStart));
    dialog.handle(action(Action::DeleteChar));
    assert_eq!(dialog.text(), "754");
    assert!(!dialog.checked(10));
    assert_eq!(dialog.mode_change().unwrap().apply(0o750), 0o754);

    dialog.handle(Resolved::Hotkey('g'));
    dialog.handle(Resolved::Hotkey('c'));
    dialog.handle(action(Action::TextStart));
    dialog.handle(action(Action::DeleteChar));
    assert_eq!(dialog.text(), "754");
    assert_eq!(dialog.mode_change().unwrap().apply(0o750), 0o2754);
}

#[test]
fn a_pasted_mode_keeps_each_targets_special_bits_across_a_refresh() {
    let modes = [(File, 0o4750), (Dir, 0o2750)];
    let mut dialog = Dialog::permissions("files", &modes, Some(skipped_link()));
    click(&mut dialog, "mixed");
    dialog.paste("755", &mut Registers::default());
    assert_eq!(dialog.text(), "755");
    dialog.handle(Resolved::Hotkey('f'));
    dialog.set_permissions(Some((Callout::Info, "Reading".into())), &[]);
    dialog.set_permissions(None, &modes);
    let change = dialog.mode_change().unwrap();
    assert_eq!(change.apply(0o4750), 0o4755);
    assert_eq!(change.apply(0o2750), 0o2755);
    click(&mut dialog, "Sticky");
    assert_eq!(dialog.mode_change().unwrap().apply(0o2750), 0o3755);
    assert_eq!(click(&mut dialog, "OK"), DialogEvent::Pressed(Button::Ok));
}

#[test]
fn invalid_octal_keeps_the_dialog_open_for_enter_space_alt_and_clicks() {
    let mut dialog = Dialog::permissions("file", &[(File, 0o600)], None);
    for text in ["", "12", "+77", " 77", "128", "7555x", "00000"] {
        dialog.set_text(0, text);
        assert_eq!(dialog.mode_change(), None, "{text}");
        assert_eq!(dialog.handle(action(Action::Confirm)), DialogEvent::Pending);
        assert_eq!(dialog.handle(Resolved::Hotkey('o')), DialogEvent::Pending);
        dialog.handle(action(Action::NextField));
        assert_eq!(dialog.focused_button(), Some(Button::Ok));
        assert_eq!(dialog.handle(action(Action::Toggle)), DialogEvent::Pending);
        assert_eq!(click(&mut dialog, "OK"), DialogEvent::Pending);
        assert_eq!(dialog.focus, Focus::Field(0));
        find(
            draw(&dialog, 40, 12).backend().buffer(),
            &fl!("permissions-invalid"),
        );
    }
    dialog.set_text(0, "0600");
    assert!(!dialog.button_enabled(Button::Ok));
    assert_eq!(dialog.handle(action(Action::Confirm)), DialogEvent::Pending);
    dialog.set_text(0, "640");
    dialog.paste("9", &mut Registers::default());
    assert_eq!(dialog.mode_change(), None);
    dialog.handle(action(Action::Backspace));
    assert_eq!(
        dialog.mode_change(),
        Some(ModeChange {
            mask: 0o777,
            value: 0o640,
        })
    );
    assert_eq!(
        dialog.handle(action(Action::Confirm)),
        DialogEvent::Pressed(Button::Ok)
    );
}
