use noc_ops::ModeChange;
use noc_vfs::FileKind::{Dir, File, Symlink};

use super::*;
use crate::tui::glyphs::Glyphs;
use crate::tui::mouse::find;
use crate::tui::symlink::Name;

impl Dialog {
    fn mode_change(&self) -> Option<ModeChange> {
        match self.chmod()? {
            Chmod::Selection(change) => Some(change),
            Chmod::Recursive(_) => panic!("expected Selection"),
        }
    }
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
fn ownership_has_a_middle_column_or_two_rows_under_octal_and_keeps_the_last_column_free() {
    let mut dialog = Dialog::permissions("project", &[(Dir, 0o750)], None);
    dialog.selection_owners([Some("alice (501)".into()), Some("staff (20)".into())]);
    for (tab, hint) in [('e', "alice (501)"), ('r', "keep")] {
        dialog.handle(Resolved::Hotkey(tab));
        let wide = draw(&dialog, 110, 24);
        if tab == 'e' {
            insta::assert_snapshot!("attributes_owners", wide.backend());
        } else {
            insta::assert_snapshot!("attributes_tree_owners", wide.backend());
        }
        let mut reserved = None;
        for width in [110, 80, 106, 107, 110] {
            let terminal = draw(&dialog, width, 24);
            let buffer = terminal.backend().buffer();
            let label = find(buffer, "Owner (UID):");
            let group = find(buffer, "Group (GID):");
            let octal = find(buffer, "Octal:");
            let mut input = label;
            if width < 107 {
                assert!(label.y > octal.y);
                assert_eq!(group.y, label.y + 1);
                input.x += 13;
            } else {
                assert!(label.x > octal.x + 35 && label.y < octal.y);
                input.y += 1;
            }
            assert!(buffer[input].modifier.contains(Modifier::DIM));
            let row = |x| buffer[(x, input.y)].symbol();
            let border = (input.x..width).find(|&x| row(x) == "║").unwrap();
            let divider = (input.x..border).rev().find(|&x| row(x) == "│").unwrap();
            assert!((divider + 1..border).all(|x| row(x) == " "));
            assert_eq!(border - divider, *reserved.get_or_insert(border - divider));
            let text: String = (input.x..divider).map(row).collect();
            assert_eq!(text.trim(), hint);
            dialog.pointer(Pointer {
                press: Press::Click,
                at: input,
            });
            assert_eq!(dialog.focus, Focus::Field(if tab == 'e' { 3 } else { 5 }));
            assert!(!dialog.button_enabled(Button::Ok));
        }
    }
}

#[test]
fn ownership_edits_survive_tabs_and_resizing_without_changing_the_active_mode_table() {
    let mut dialog = Dialog::permissions("project", &[(Dir, 0o750)], None);
    dialog.handle(Resolved::Hotkey('w'));
    typed(&mut dialog, "501");
    assert_eq!(dialog.mode_change(), Some(ModeChange::default()));
    dialog.handle(Resolved::Hotkey('r'));
    assert!(!dialog.button_enabled(Button::Ok));
    dialog.handle(Resolved::Hotkey('d'));
    dialog.handle(Resolved::Hotkey('p'));
    typed(&mut dialog, "staff");
    for (width, height) in [(80, 24), (45, 10), (40, 4), (120, 4), (110, 24)] {
        let mut terminal = draw(&dialog, width, height);
        let pos = find(terminal.backend().buffer(), "staff");
        assert_eq!(
            terminal.get_cursor_position().unwrap(),
            Position::new(pos.x + 5, pos.y)
        );
    }
    dialog.handle(Resolved::Hotkey('8'));
    let Some(Chmod::Recursive(modes)) = dialog.chmod() else {
        panic!("expected a tree edit");
    };
    assert_eq!(modes.files.mask, 0);
    assert_eq!(modes.directories.mask, 0o010);
    assert_eq!(dialog.check_owner().unwrap().0, ["", "staff"]);
    dialog.handle(Resolved::Hotkey('e'));
    assert_eq!(dialog.check_owner().unwrap().0, ["501", ""]);
    dialog.set_text(3, "");
    assert!(!dialog.button_enabled(Button::Ok));
}

#[test]
fn recursive_starts_with_two_unchanged_masks_and_no_tree_counts() {
    let mut dialog = Dialog::permissions("project", &[(Dir, 0o750)], None);
    assert_eq!(dialog.tab(), 0);
    assert_eq!(click(&mut dialog, "Recursive"), DialogEvent::Pending);
    assert_eq!(dialog.tab(), 1);
    let terminal = draw(&dialog, 80, 22);
    insta::assert_snapshot!("attributes_recursive", terminal.backend());
    let buffer = terminal.backend().buffer();
    find(buffer, "Octal: keep");
    for cell in buffer.content().iter().filter(|cell| cell.symbol() == "*") {
        assert!(cell.modifier.contains(Modifier::DIM));
    }
    assert!(!dialog.button_enabled(Button::Ok));
    dialog.handle(Resolved::Hotkey('m'));
    assert_eq!(dialog.handle(action(Action::Confirm)), DialogEvent::Pending);
    assert_eq!(dialog.chmod(), None);
    for expected in [Some(0o400), Some(0), None] {
        dialog.handle(Resolved::Hotkey('1'));
        let actual = dialog.chmod().map(|change| {
            let Chmod::Recursive(modes) = change else {
                panic!("expected Recursive")
            };
            assert!(modes.cross_filesystems);
            assert_eq!(modes.directories.mask, 0);
            assert_eq!(modes.files.mask, 0o400);
            modes.files.value
        });
        assert_eq!(actual, expected);
    }
    assert!(!dialog.button_enabled(Button::Ok));
}

#[test]
fn a_directory_allows_follow_only_on_recursive_and_warns_above_the_tables() {
    let mut dialog = Dialog::permissions("project", &[(Dir, 0o750)], None);
    assert!(!dialog.letters().contains(&'f'));
    dialog.handle(Resolved::Hotkey('r'));
    assert!(dialog.letters().contains(&'f'));
    click(&mut dialog, "[ ] Follow symlinks");
    assert_eq!(dialog.focus, Focus::Check(0));
    assert!(!dialog.button_enabled(Button::Ok));
    let warning = "▌ ! Links can lead outside the selected directories.";
    let terminal = draw(&dialog, 80, 24);
    let buffer = terminal.backend().buffer();
    let row = find(buffer, warning).y;
    assert_eq!(row, find(buffer, "project").y + 1);
    assert_eq!(find(buffer, "Files").y, row + 1);
    find(buffer, "[✓] Follow symlinks  [✓] One file system");

    dialog.handle(action(Action::Toggle));
    assert!(!dialog.checked(0));
    assert!(
        !draw(&dialog, 80, 24)
            .backend()
            .to_string()
            .contains(warning)
    );
    dialog.handle(Resolved::Hotkey('f'));
    dialog.handle(Resolved::Hotkey('e'));
    assert_eq!(dialog.focus, Focus::Check(1));
    assert!(!dialog.letters().contains(&'f'));
    assert!(!dialog.checked(0));
    assert!(
        !draw(&dialog, 80, 24)
            .backend()
            .to_string()
            .contains(warning)
    );
    dialog.handle(Resolved::Hotkey('r'));
    assert_eq!(dialog.focus, Focus::Check(13));
    assert!(dialog.checked(0));
    find(draw(&dialog, 80, 24).backend().buffer(), warning);
}

#[test]
fn recursive_keys_and_clicks_apply_only_to_the_active_table_and_tab() {
    let mut dialog = Dialog::permissions("project", &[(Dir, 0o750)], Some(Links::Group));
    dialog.handle(Resolved::Hotkey('4'));
    let selection = dialog.mode_change().unwrap();
    dialog.handle(Resolved::Hotkey('r'));
    assert_eq!(dialog.chmod(), None);
    assert_eq!(
        dialog.letters(),
        "erid123456789ugscwpfm".chars().collect::<Vec<_>>()
    );
    dialog.handle(Resolved::Hotkey('c'));
    typed(&mut dialog, "640");
    dialog.handle(action(Action::NextField));
    assert_eq!(dialog.focus, Focus::Check(25));
    for c in ['2', 'g', 'm', '7'] {
        dialog.handle(Resolved::Hotkey(c));
    }
    let terminal = draw(&dialog, 80, 24);
    let buffer = terminal.backend().buffer();
    find(buffer, "[ ] One file system");
    assert!(find(buffer, "[✓] 2").y > find(buffer, "Directories").y);
    let at = find(buffer, "Files");
    dialog.pointer(Pointer {
        press: Press::Click,
        at,
    });
    dialog.handle(Resolved::Hotkey('s'));
    let change = dialog.chmod();
    let Some(Chmod::Recursive(modes)) = change else {
        panic!("expected Recursive")
    };
    assert_eq!(modes.files.apply(0o2755), 0o3640);
    assert_eq!(modes.directories.apply(0o600), 0o2740);
    assert!(modes.cross_filesystems);
    assert_eq!(
        dialog.letters(),
        "erid123456789ugscwpfmo".chars().collect::<Vec<_>>()
    );
    dialog.handle(Resolved::Hotkey('e'));
    assert_eq!(dialog.mode_change(), Some(selection));
    dialog.handle(action(Action::PrevTab));
    assert_eq!(dialog.chmod(), change);
    assert_eq!(
        dialog.handle(Resolved::Hotkey('o')),
        DialogEvent::Pressed(Button::Ok)
    );
}

#[test]
fn a_link_lookup_keeps_directory_shortcuts_until_the_selection_loses_its_directories() {
    let mut dialog = Dialog::permissions("tree and link", &[(Dir, 0o755)], Some(Links::Group));
    for c in ['r', 'd', 'm', 'f'] {
        dialog.handle(Resolved::Hotkey(c));
    }
    dialog.reading_permissions();
    assert!(!dialog.letters().contains(&'7'));
    dialog.set_permissions(&[(Dir, 0o755), (File, 0o600)]);
    dialog.handle(Resolved::Hotkey('7'));
    let Some(Chmod::Recursive(modes)) = dialog.chmod() else {
        panic!("expected a directory edit");
    };
    assert_eq!(modes.files.mask, 0);
    assert_eq!(modes.directories.mask, 0o100);
    assert!(modes.cross_filesystems);
    dialog.handle(Resolved::Hotkey('f'));
    dialog.set_permissions(&[(File, 0o600)]);
    assert!(dialog.chmod().is_none());
    dialog.handle(Resolved::Hotkey('8'));
    let Some(Chmod::Recursive(modes)) = dialog.chmod() else {
        panic!("expected a file edit");
    };
    assert_eq!(modes.files.mask, 0o010);
    assert_eq!(modes.directories.mask, 0);
    assert!(!modes.cross_filesystems);
}

#[test]
fn one_row_for_the_inactive_table_keeps_its_heading_clickable() {
    let mut dialog = Dialog::permissions("tree", &[(Dir, 0o755)], None);
    dialog.handle(Resolved::Hotkey('r'));
    for (heading, first) in [("Directories", 25), ("Files", 13)] {
        let terminal = draw(&dialog, 80, 14);
        let at = find(terminal.backend().buffer(), heading);
        dialog.pointer(Pointer {
            press: Press::Click,
            at,
        });
        assert_eq!(dialog.focus, Focus::Check(first));
    }
}

#[test]
fn a_double_click_on_a_heading_does_not_change_the_bit_that_moves_under_it() {
    let mut dialog = Dialog::permissions("tree", &[(Dir, 0o755)], None);
    dialog.handle(Resolved::Hotkey('r'));
    let terminal = draw(&dialog, 80, 21);
    let mut at = find(terminal.backend().buffer(), "Directories");
    at.x += 10;
    dialog.pointer(Pointer {
        press: Press::Click,
        at,
    });
    let expanded = draw(&dialog, 80, 21);
    assert_eq!(find(expanded.backend().buffer(), "[±] 1").y, at.y);
    assert_eq!(dialog.focus, Focus::Check(25));
    dialog.pointer(Pointer {
        press: Press::DoubleClick,
        at,
    });
    assert_eq!(dialog.chmod(), None);
    assert!(!dialog.button_enabled(Button::Ok));

    for press in [Press::Click, Press::DoubleClick] {
        dialog.pointer(Pointer { press, at });
    }
    let Some(Chmod::Recursive(modes)) = dialog.chmod() else {
        panic!("expected two clicks on the same bit");
    };
    assert_eq!(modes.directories.mask, 0o400);
    assert_eq!(modes.directories.value, 0);
}

#[test]
fn recursive_reveals_the_invalid_field_even_from_the_other_table() {
    let mut dialog = Dialog::permissions("tree", &[(Dir, 0o755)], None);
    for c in ['r', 'd', 'c'] {
        dialog.handle(Resolved::Hotkey(c));
    }
    typed(&mut dialog, "77");
    for c in ['e', '1', 'r', 'i', '9'] {
        dialog.handle(Resolved::Hotkey(c));
    }
    assert_eq!(dialog.chmod(), None);
    assert_eq!(dialog.handle(action(Action::Confirm)), DialogEvent::Pending);
    assert_eq!(dialog.focus, Focus::Field(2));
    for press in [Press::Click, Press::DoubleClick] {
        assert_eq!(press_on(&mut dialog, press, "OK"), DialogEvent::Pending);
        assert_eq!(dialog.focus, Focus::Field(2));
    }
    for (width, height) in [(80, 22), (40, 13), (40, 7), (80, 4)] {
        let terminal = draw(&dialog, width, height);
        find(terminal.backend().buffer(), "Octal: 77");
    }
    typed(&mut dialog, "0");
    let Some(Chmod::Recursive(modes)) = dialog.chmod() else {
        panic!("expected Recursive")
    };
    assert!(!modes.cross_filesystems);
    assert_eq!(modes.files.mask, 1);
    assert_eq!(modes.directories.apply(0o2755), 0o2770);
    dialog.handle(Resolved::Hotkey('e'));
    assert_eq!(dialog.mode_change().unwrap().apply(0o755), 0o355);
}

#[test]
fn recursive_does_not_enable_directory_edits_or_crossing_for_files_alone() {
    let mut dialog = Dialog::permissions("file", &[(File, 0o644)], None);
    for c in ['r', 'd', 'm', 'f', '7'] {
        dialog.handle(Resolved::Hotkey(c));
    }
    let focus = dialog.focus;
    click(&mut dialog, "Follow symlinks");
    assert_eq!(dialog.focus, focus);
    let Some(Chmod::Recursive(modes)) = dialog.chmod() else {
        panic!("expected Recursive")
    };
    assert_eq!(modes.files.mask, 0o100);
    assert_eq!(modes.directories.mask, 0);
    assert!(!modes.cross_filesystems);
    assert!(!modes.follow_symlinks);
    assert!(!dialog.letters().contains(&'f'));
    assert!(!dialog.letters().contains(&'m'));
    assert!(!dialog.letters().contains(&'d'));
    let screen = draw(&dialog, 80, 22).backend().to_string();
    assert!(screen.contains("[✓] One file system"));
    assert!(screen.contains(" **x****** "), "{screen}");
    assert!(
        screen
            .lines()
            .any(|line| line.contains("Octal: keep") && line.contains(" ********* "))
    );
}

#[test]
fn recursive_previews_show_execute_when_special_bits_are_left_unchanged() {
    let mut dialog = Dialog::permissions("two directories", &[(Dir, 0o755), (Dir, 0o2755)], None);
    find(draw(&dialog, 80, 24).backend().buffer(), "drwxr-*r-x");

    dialog.handle(Resolved::Hotkey('r'));
    dialog.set_text(1, "644");
    dialog.set_text(2, "755");
    let terminal = draw(&dialog, 80, 24);
    let buffer = terminal.backend().buffer();
    find(buffer, " rw-r--r-- ");
    find(buffer, " rwxr-xr-x ");
    let Some(Chmod::Recursive(modes)) = dialog.chmod() else {
        panic!("expected Recursive");
    };
    assert_eq!(modes.files.apply(0o4755), 0o4644);
    assert_eq!(modes.directories.apply(0o2750), 0o2755);

    dialog.set_text(1, "4755");
    dialog.set_text(2, "644");
    dialog.handle(Resolved::Hotkey('g'));
    dialog.handle(Resolved::Hotkey('s'));
    let terminal = draw(&dialog, 80, 24);
    let buffer = terminal.backend().buffer();
    find(buffer, " rwsr-xr-x ");
    find(buffer, " rw-r-Sr-T ");
}

#[test]
fn attributes_show_a_dash_only_under_the_mixed_column() {
    let modes = [(Dir, 0o2750), (Dir, 0o2740)];
    let dialog = Dialog::permissions("R&D", &modes, None);
    let terminal = draw(&dialog, 64, 17);
    insta::assert_snapshot!(terminal.backend());
    let buffer = terminal.backend().buffer();
    find(buffer, "R&D");
    find(buffer, "drwxr-*---");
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
fn only_selection_shows_the_type_when_files_and_directories_are_selected() {
    let modes = [(File, 0o600), (Dir, 0o755)];
    let mut dialog = Dialog::permissions("file and directory", &modes, None);
    find(draw(&dialog, 64, 17).backend().buffer(), "*rw**-**-* │");

    dialog.set_text(0, "0644");
    find(draw(&dialog, 64, 17).backend().buffer(), "*rw-r--r-- │");

    dialog.handle(Resolved::Hotkey('r'));
    dialog.set_text(1, "0644");
    dialog.set_text(2, "0755");
    let terminal = draw(&dialog, 64, 24);
    let buffer = terminal.backend().buffer();
    find(buffer, " rw-r--r-- │");
    find(buffer, " rwxr-xr-x │");
}

#[test]
fn only_asterisks_are_dim_in_the_mixed_symbolic_mode() {
    for (kind, mode) in [(Dir, "*rw**-**-*"), (File, "-rw**-**-*")] {
        let dialog = Dialog::permissions("selection", &[(File, 0o600), (kind, 0o755)], None);
        let terminal = draw(&dialog, 64, 17);
        let buffer = terminal.backend().buffer();
        let start = find(buffer, mode);
        for (x, ch) in (start.x..).zip(mode.chars()) {
            let dim = buffer[(x, start.y)].modifier.contains(Modifier::DIM);
            assert_eq!(dim, ch == '*', "{mode} at column {x}");
        }
    }
}

#[test]
fn the_table_stays_left_and_an_invalid_mode_keeps_the_field_in_place() {
    let mut dialog = Dialog::permissions("file", &[(File, 0o644)], None);
    click(&mut dialog, "─");
    assert_eq!(dialog.focus, Focus::Check(1));
    assert!(dialog.mode_change().is_none());
    click(&mut dialog, "0644");
    assert_eq!(dialog.focus, Focus::Field(0));
    let mut owner = None;
    for width in [56, 80] {
        dialog.set_text(0, "0644");
        let terminal = draw(&dialog, width, 12);
        let buffer = terminal.backend().buffer();
        let left = find(buffer, "Read").x;
        let column = find(buffer, "Owner").x - left;
        assert_eq!(column, *owner.get_or_insert(column));
        let input = find(buffer, "0644");
        let preview = find(buffer, "-rw-r--r--");
        assert_eq!(find(buffer, "Octal:").x, left);
        assert_eq!(preview.y, input.y);
        assert!(preview.x > input.x);
        dialog.set_text(0, "8");
        let mut terminal = draw(&dialog, width, 12);
        let buffer = terminal.backend().buffer();
        assert_eq!(find(buffer, "Octal: 8").y, input.y);
        let error = find(buffer, &format!("▌ ✗ {}", fl!("permissions-invalid")));
        assert_eq!(error.y, input.y);
        assert_eq!(error.x, dialog.field_area().unwrap().right());
        find(buffer, if width >= 61 { "▐│" } else { "▐║" });
        let cursor = terminal.get_cursor_position().unwrap();
        assert_eq!((cursor.x, cursor.y), (input.x + 1, input.y));
    }
}

#[test]
fn the_octal_error_leaves_the_cursor_and_link_summary_visible_until_corrected() {
    let mut dialog = Dialog::permissions("2 files", &[(File, 0o644)], Some(Links::Group));
    dialog.handle(Resolved::Hotkey('f'));
    dialog.set_permissions(&[(File, 0o644)]);
    dialog.permission_notice(Callout::Info, "Following 1 symlink".to_owned());
    dialog.set_text(0, "0648");
    for width in [40, 29, 61] {
        let mut terminal = draw(&dialog, width, 19);
        let cursor = terminal.get_cursor_position().unwrap();
        let buffer = terminal.backend().buffer();
        let note = find(buffer, "▌ i Following 1");
        assert_eq!(note.y, find(buffer, "2 files").y + 1);
        assert_eq!(find(buffer, "symlink").y, note.y + u16::from(width == 29));
        let input = find(buffer, "0648");
        let error = find(buffer, "▌ ✗ ");
        assert_eq!(error.y, input.y);
        assert_eq!(cursor, Position::new(input.x + 4, input.y));
        assert!(cursor.x < error.x);
        if width == 29 {
            let mark = Theme::terminal().glyphs.marks.after;
            assert_eq!(find(buffer, &format!("{mark}▐║")).y, input.y);
        } else {
            find(buffer, &fl!("permissions-invalid"));
        }
    }
    dialog.handle(action(Action::Backspace));
    let terminal = draw(&dialog, 61, 18);
    let buffer = terminal.backend().buffer();
    find(buffer, "▌ i Following 1 symlink");
    find(buffer, "----rw-r--");
    assert!(!terminal.backend().to_string().contains('✗'));
}

#[test]
fn narrow_octal_rows_keep_the_last_execute_bit_or_mark_the_cut() {
    let mut dialog = Dialog::permissions("file", &[(File, 0o645)], None);
    dialog.handle(Resolved::Hotkey('c'));
    for width in [33, 32, 29, 20, 33] {
        let mut terminal = draw(&dialog, width, 17);
        let buffer = terminal.backend().buffer();
        let input = find(buffer, "0645");
        let mode = find(buffer, "-rw-r--r-x ║");
        assert_eq!(input.y, mode.y);
        assert!(input.x + 4 < mode.x);
        assert_eq!(terminal.get_cursor_position().unwrap().x, input.x + 4);
    }
    let theme = Theme::terminal();
    let terminal = draw_themed(&dialog, 18, 17, &theme);
    let buffer = terminal.backend().buffer();
    let input = find(buffer, "0645");
    assert_eq!(buffer[(15, input.y)].symbol(), theme.glyphs.marks.after);
}

#[test]
fn correcting_an_overlong_mode_reveals_all_the_remaining_digits() {
    let mut dialog = Dialog::permissions("file", &[(File, 0o645)], None);
    dialog.handle(Resolved::Hotkey('c'));
    typed(&mut dialog, "0");
    draw(&dialog, 29, 17);
    assert_eq!(dialog.invalid_octal(), Some(0));
    for mode in ["0645", "064"] {
        dialog.handle(action(Action::Backspace));
        assert_eq!(dialog.text(), mode);
        let terminal = draw(&dialog, 29, 17);
        find(terminal.backend().buffer(), mode);
    }
    assert_eq!(dialog.mode_change().unwrap().apply(0o645), 0o064);
}

#[test]
fn the_rules_span_the_frame_when_only_the_permissions_fit() {
    use noc_config::Borders;

    let dialog = Dialog::permissions("file", &[(File, 0o644)], None);
    let frames = [(Borders::Double, "╟", "╢"), (Borders::Single, "├", "┤")];
    for (borders, start, end) in frames {
        let theme = Theme::terminal().with_borders(borders);
        let terminal = draw_themed(&dialog, 60, 19, &theme);
        let buffer = terminal.backend().buffer();
        let checks = find(buffer, "[ ] setuid");
        assert_eq!(checks.x, find(buffer, "Read").x);
        assert_eq!(checks.y, find(buffer, "Execute").y + 3);
        let octal = find(buffer, "Octal: 0644");
        assert_eq!((octal.x, octal.y), (checks.x, checks.y + 2));
        assert_eq!(find(buffer, "Follow symlinks").y, octal.y + 4);
        let left = checks.x - 2;
        let right = buffer.area.width - left - 1;
        assert_eq!(
            find(buffer, "-rw-r--r--"),
            Position::new(right - 11, octal.y)
        );
        for y in [checks.y - 1, octal.y - 1, octal.y + 3] {
            assert_eq!(buffer[(left, y)].symbol(), start);
            assert!((left + 1..right).all(|x| buffer[(x, y)].symbol() == "─"));
            assert_eq!(buffer[(right, y)].symbol(), end);
        }
    }
}

#[test]
fn the_divider_leaves_the_right_column_empty_and_stops_above_follow() {
    use noc_config::Borders;

    let mut dialog = Dialog::permissions("file", &[(File, 0o644)], Some(Links::Group));
    for borders in [Borders::Double, Borders::Single] {
        let theme = Theme::terminal().with_borders(borders);
        let terminal = draw_themed(&dialog, 61, 19, &theme);
        let buffer = terminal.backend().buffer();
        let head = find(buffer, "┬");
        let foot = find(buffer, "┴");
        assert_eq!(head.y, find(buffer, "file").y + 1);
        assert_eq!(foot.x, head.x);
        assert_eq!(foot.y + 1, find(buffer, "Follow symlinks").y);
        let checks = find(buffer, "setuid");
        let octal = find(buffer, "Octal: 0644");
        assert_eq!(find(buffer, "-rw-r--r-- │").y, octal.y);
        let right = buffer.area.width - find(buffer, "Read").x + 1;
        for y in head.y + 1..foot.y {
            let join = y + 1 == checks.y || y + 1 == octal.y;
            assert_eq!(buffer[(head.x, y)].symbol(), if join { "┤" } else { "│" });
            assert!((head.x + 1..right).all(|x| buffer[(x, y)].symbol() == " "));
        }
        for x in [head.x, head.x + 2] {
            dialog.pointer(Pointer {
                press: Press::Click,
                at: Position::new(x, checks.y),
            });
        }
        assert_eq!(dialog.focus, Focus::Check(1));
        assert_eq!(dialog.text(), "0644");
    }
}

#[test]
fn resizing_does_not_leave_divider_junctions_on_the_summary_or_follow() {
    let name = "a".repeat(45);
    let dialog = Dialog::permissions(&name, &[(File, 0o644)], None);
    let sizes = [(61, 19), (61, 18), (61, 16), (80, 15), (60, 19), (61, 19)];
    for (width, height) in sizes {
        let terminal = draw(&dialog, width, height);
        let buffer = terminal.backend().buffer();
        find(buffer, &name);
        let octal = find(buffer, "Octal: 0644");
        let wide = width >= 61;
        let edge = if wide { "│" } else { "║" };
        assert_eq!(find(buffer, &format!("-rw-r--r-- {edge}")).y, octal.y);
        find(buffer, "Follow symlinks");
        let screen = terminal.backend().to_string();
        let mut body = screen.lines().filter(|line| !line.contains("Attributes"));
        assert_eq!(body.any(|line| line.contains('│')), wide, "{screen}");
        assert_eq!(screen.contains('┬'), wide && height >= 19, "{screen}");
        assert_eq!(screen.contains('┴'), wide && height >= 16, "{screen}");
    }
}

#[test]
fn arrows_cross_the_special_bits_in_one_row_even_after_a_resize() {
    let mut dialog = Dialog::permissions("file", &[(File, 0o644)], None);
    click(&mut dialog, "setgid");
    assert_eq!(dialog.text(), "2644");
    dialog.handle(action(Action::Up));
    assert_eq!(dialog.focus, Focus::Check(8));
    dialog.handle(action(Action::Down));
    assert_eq!(dialog.focus, Focus::Check(11));
    dialog.handle(action(Action::Left));
    assert_eq!(dialog.focus, Focus::Check(10));
    dialog.handle(action(Action::Left));
    assert_eq!(dialog.focus, Focus::Check(12));

    let narrow = draw(&dialog, 60, 10);
    let buffer = narrow.backend().buffer();
    assert_eq!(find(buffer, "setuid").y, find(buffer, "Sticky").y);
    assert_eq!(
        find(buffer, "Octal: 2644").y,
        find(buffer, "[✓] setgid").y + 1
    );
    dialog.handle(action(Action::Up));
    assert_eq!(dialog.focus, Focus::Check(9));
    dialog.handle(action(Action::Down));
    assert_eq!(dialog.focus, Focus::Check(12));

    draw(&dialog, 80, 16);
    dialog.handle(action(Action::Right));
    assert_eq!(dialog.focus, Focus::Check(10));
    dialog.handle(action(Action::Down));
    assert_eq!(dialog.focus, Focus::Field(0));
}

#[test]
fn the_digits_give_way_before_the_special_bits_or_buttons_on_a_short_screen() {
    let dialog = Dialog::permissions("file", &[(File, 0o644)], None);
    for width in [80, 56] {
        let terminal = draw(&dialog, width, 11);
        let buffer = terminal.backend().buffer();
        find(buffer, "Owner");
        assert_eq!(find(buffer, "Sticky").y, find(buffer, "Execute").y + 1);
        find(buffer, "Octal: 0644");
        find(buffer, "Follow symlinks");
        find(buffer, "Cancel");
    }
}

#[test]
fn the_focused_check_stays_visible_beside_follow_on_the_shortest_screens() {
    let mut dialog = Dialog::permissions("file", &[(File, 0o644)], None);
    for height in [17, 5, 4, 17] {
        let terminal = draw(&dialog, 60, height);
        let buffer = terminal.backend().buffer();
        find(buffer, "[✓] 1");
        find(buffer, "Follow symlinks");
    }
    for _ in 0..3 {
        dialog.handle(action(Action::Down));
    }
    dialog.handle(action(Action::Toggle));
    let terminal = draw(&dialog, 60, 4);
    let buffer = terminal.backend().buffer();
    find(buffer, "[✓] setuid");
    find(buffer, "Follow symlinks");
}

#[test]
fn the_focused_octal_field_keeps_its_cursor_when_only_two_rows_fit() {
    let mut dialog = Dialog::permissions("file", &[(File, 0o644)], None);
    dialog.handle(Resolved::Hotkey('c'));
    for height in [17, 4, 5, 17] {
        let mut terminal = draw(&dialog, 60, height);
        let buffer = terminal.backend().buffer();
        let input = find(buffer, "0644");
        find(buffer, "Follow symlinks");
        let cursor = terminal.get_cursor_position().unwrap();
        assert_eq!((cursor.x, cursor.y), (input.x + 4, input.y));
    }
}

#[test]
fn a_focused_ok_stays_visible_as_the_matrix_shrinks() {
    let mut dialog = Dialog::permissions("file", &[(File, 0o644)], None);
    dialog.handle(Resolved::Hotkey('7'));
    dialog.handle(Resolved::Hotkey('c'));
    for _ in 0..3 {
        dialog.handle(action(Action::NextField));
    }
    assert_eq!(dialog.focused_button(), Some(Button::Ok));
    for (width, height) in [(61, 10), (60, 10), (60, 7), (60, 4), (61, 10)] {
        let terminal = draw(&dialog, width, height);
        let buffer = terminal.backend().buffer();
        let ok = find(buffer, "OK");
        assert_eq!(dialog.button_at(ok), Some(Button::Ok));
        find(buffer, "Cancel");
        find(buffer, "Follow symlinks");
        if height >= 6 {
            find(buffer, "Octal: 0744");
        }
    }
    assert_eq!(
        dialog.handle(action(Action::Toggle)),
        DialogEvent::Pressed(Button::Ok)
    );
}

#[test]
fn a_double_click_on_execute_cannot_grant_write_after_the_matrix_scrolls() {
    let mut dialog = Dialog::permissions("file", &[(File, 0o644)], None);
    for _ in 0..3 {
        dialog.handle(action(Action::Down));
    }
    let terminal = draw(&dialog, 60, 10);
    let at = find(terminal.backend().buffer(), "[ ] 9");
    dialog.pointer(Pointer {
        press: Press::Click,
        at,
    });
    assert_eq!(dialog.text(), "0645");
    let redrawn = draw(&dialog, 60, 10);
    assert_eq!(find(redrawn.backend().buffer(), "[ ] 6"), at);
    dialog.pointer(Pointer {
        press: Press::DoubleClick,
        at,
    });
    assert_eq!(dialog.focus, Focus::Check(9));
    assert_eq!(dialog.text(), "0645");
}

#[test]
fn narrow_special_checks_keep_their_distinguishing_letters_and_clicks() {
    let mut dialog = Dialog::permissions("file", &[(File, 0o644)], None);
    let terminal = draw(&dialog, 29, 16);
    let buffer = terminal.backend().buffer();
    for (label, mode) in [
        ("[ ] uid", "4644"),
        ("[ ] gid", "6644"),
        ("[ ] Sti", "7644"),
    ] {
        let at = find(buffer, label);
        assert_ne!(
            buffer[(at.x + 4, at.y)].style(),
            buffer[(at.x + 5, at.y)].style()
        );
        dialog.pointer(Pointer {
            press: Press::Click,
            at,
        });
        assert_eq!(dialog.text(), mode);
    }
}

#[test]
fn a_short_screen_can_page_through_exclusions_without_leaving_the_matrix() {
    let mut dialog = Dialog::permissions("4 files", &[(File, 0o640)], Some(Links::Group));
    dialog.permission_notice(Callout::Warning, "Skipping 1 symlink: Missing".to_owned());
    dialog.permission_notice(
        Callout::Warning,
        "Skipping 2 unsupported entries".to_owned(),
    );
    let two = draw(&dialog, 80, 18);
    let buffer = two.backend().buffer();
    assert_eq!(
        find(buffer, "Skipping 1 symlink").y,
        find(buffer, "4 files").y + 1
    );
    assert_eq!(dialog.bar().unwrap().position(), (3, 2, 0));
    find(
        draw(&dialog, 80, 17).backend().buffer(),
        "▌ ! Skipping 1 symlink",
    );
    let short = draw(&dialog, 80, 14);
    let buffer = short.backend().buffer();
    assert_eq!(find(buffer, "Sticky").y, find(buffer, "Execute").y + 2);
    assert_eq!(find(buffer, "Octal:").y, find(buffer, "Sticky").y + 1);
    find(buffer, "Follow symlinks");
    find(buffer, "Cancel");

    let middle = draw(&dialog, 110, 15);
    let buffer = middle.backend().buffer();
    assert_eq!(find(buffer, "Sticky").y, find(buffer, "Execute").y + 2);
    assert_eq!(find(buffer, "Octal:").y, find(buffer, "Sticky").y + 2);

    let first = draw(&dialog, 110, 16);
    let buffer = first.backend().buffer();
    let skipped = find(buffer, "▌ ! Skipping 1 symlink");
    assert_eq!(find(buffer, "Owner").y, skipped.y + 1);
    assert_eq!(find(buffer, "Sticky").y, find(buffer, "Execute").y + 3);
    find(buffer, "Cancel");

    let taller = draw(&dialog, 110, 17);
    let buffer = taller.backend().buffer();
    let rule = find(buffer, "╟");
    assert_eq!(rule.y, find(buffer, "Skipping 1 symlink").y + 1);
    insta::assert_snapshot!(draw(&dialog, 40, 17).backend());
    dialog.handle(action(Action::PageDown));
    let next = draw(&dialog, 110, 17);
    let buffer = next.backend().buffer();
    find(buffer, "▌ ! Skipping 2 unsupported entries");
    assert_eq!(find(buffer, "╟"), rule);
    dialog.handle(action(Action::PageUp));
    find(
        draw(&dialog, 80, 17).backend().buffer(),
        "▌ ! Skipping 1 symlink",
    );
    dialog.handle(action(Action::PageUp));
    find(draw(&dialog, 80, 17).backend().buffer(), "4 files");
    assert_eq!(dialog.focus, Focus::Check(1));
}

#[test]
fn narrowing_the_window_keeps_the_warning_visible_when_the_name_wraps() {
    let name = "01234567890123456789012345678901pipe-end";
    let mut dialog = Dialog::permissions(name, &[], None);
    dialog.permission_notice(Callout::Warning, "Skipping 1 unsupported entry".to_owned());
    for width in [80, 40] {
        find(
            draw(&dialog, width, 17).backend().buffer(),
            "▌ ! Skipping 1 unsupported entry",
        );
    }
    dialog.handle(action(Action::PageUp));
    find(draw(&dialog, 40, 17).backend().buffer(), "pipe-end");
    dialog.handle(action(Action::PageUp));
    find(draw(&dialog, 40, 17).backend().buffer(), "0123456789");
    dialog.handle(action(Action::PageDown));
    dialog.handle(action(Action::PageDown));
    find(draw(&dialog, 40, 17).backend().buffer(), "▌ ! Skipping");
    find(draw(&dialog, 26, 17).backend().buffer(), "▌ ! Skipping");
}

#[test]
fn a_long_link_uses_the_panel_cuts_and_its_error_scrolls_below_it() {
    let name = Name::linked(
        "long-name-of-a-link",
        "/etc/app/config.toml",
        &Theme::terminal(),
    );
    let mut dialog = Dialog::permissions("", &[], Some(Links::Single(name)));
    dialog.handle(Resolved::Hotkey('f'));
    dialog.set_permissions(&[]);
    let head = "01234567890123456789012345678";
    dialog.permission_notice(Callout::Error, format!("{head}/end"));
    let first = draw(&dialog, 40, 14);
    find(first.backend().buffer(), &format!("▌ ✗ {head}▐"));
    dialog.handle(action(Action::PageDown));
    find(draw(&dialog, 40, 14).backend().buffer(), "/end");
    dialog.handle(action(Action::PageUp));
    dialog.handle(action(Action::PageUp));
    let link = "long-name-of-» -> «p/config.toml";
    find(draw(&dialog, 40, 14).backend().buffer(), link);
    let full = draw(&dialog, 40, 19);
    let buffer = full.backend().buffer();
    assert_eq!(find(buffer, "▌ ✗ ").y, find(buffer, link).y + 1);
    assert_eq!(find(buffer, "/end").y, find(buffer, link).y + 2);
    assert_eq!(dialog.focus, Focus::Check(0));
    dialog.set_permissions(&[(File, 0o640)]);
    find(
        draw(&dialog, 28, 17).backend().buffer(),
        "long-na» -> «ig.toml",
    );
    find(draw(&dialog, 20, 17).backend().buffer(), " Attributes ");
}

#[test]
fn a_slow_target_lookup_keeps_its_dots_beside_the_title_on_narrow_screens() {
    use std::time::Instant;

    use crate::tui::spinner::{DELAY, Spin};

    let theme = Theme::terminal();
    let name = Name::linked("current", "../bin/tool", &theme);
    let mut dialog = Dialog::permissions("", &[], Some(Links::Single(name)));
    dialog.handle(Resolved::Hotkey('f'));
    dialog.reading_permissions();
    let start = Instant::now();
    for (at, title) in [(start, " Attributes "), (start + DELAY, " | Attributes ")] {
        let spin = Spin::new(at, start, true, theme.glyphs.dots);
        let mut terminal = Terminal::new(TestBackend::new(20, 17)).unwrap();
        terminal
            .draw(|frame| dialog.render_spun(frame, frame.area(), &theme, &spin))
            .unwrap();
        find(terminal.backend().buffer(), title);
    }
}

#[test]
fn attributes_emphasize_the_target_or_the_link_without_a_file_icon() {
    for glyphs in [&Glyphs::PLAIN, &Glyphs::NERD] {
        let theme = Theme::mc_classic().with_glyphs(glyphs);
        let name = Name::linked("R&D", "../bin/tool", &theme);
        let mut dialog = Dialog::permissions("", &[(Symlink, 0o751)], Some(Links::Single(name)));
        for follow in [false, true] {
            if follow {
                dialog.handle(Resolved::Hotkey('f'));
                dialog.set_permissions(&[(File, 0o640)]);
            }
            let terminal = draw_themed(&dialog, 40, 19, &theme);
            let buffer = terminal.backend().buffer();
            let pair = find(buffer, &format!("R&D {} ../bin/tool", glyphs.link_arrow));
            if !follow {
                assert_eq!(find(buffer, "Symlink permissions are").y, pair.y + 1);
                assert_eq!(find(buffer, "read-only.").y, pair.y + 2);
            }
            let name = &buffer[find(buffer, "R&D")];
            let target = &buffer[find(buffer, "../bin/tool")];
            assert_ne!(target.fg, target.bg);
            assert_eq!(target.modifier.contains(Modifier::BOLD), follow);
            assert_eq!(name.modifier.contains(Modifier::BOLD), !follow);
            let arrow = &buffer[find(buffer, glyphs.link_arrow)];
            assert!(arrow.modifier.contains(Modifier::DIM));
        }
    }
}

#[test]
fn a_link_shows_its_own_mode_without_applying_or_losing_edits_to_the_target() {
    let name = Name::linked("current", "../bin/tool", &Theme::terminal());
    let mut dialog = Dialog::permissions("", &[(Symlink, 0o751)], Some(Links::Single(name)));
    assert!(!dialog.checked(0));
    dialog.handle(Resolved::Hotkey('f'));
    dialog.set_permissions(&[(File, 0o640)]);
    insta::assert_snapshot!("attributes_target", draw(&dialog, 60, 17).backend());
    dialog.handle(Resolved::Hotkey('7'));
    for text in ["0740", "0648", "0600"] {
        if text != "0740" {
            dialog.set_text(0, text);
        }
        dialog.handle(Resolved::Hotkey('f'));
        dialog.set_permissions(&[(Symlink, 0o751)]);
        assert_eq!(
            dialog.stops(),
            [
                Focus::Field(3),
                Focus::Field(4),
                Focus::Check(0),
                Focus::Button(1)
            ]
        );
        assert_eq!(dialog.letters(), ['e', 'r', 'w', 'p', 'f']);
        assert!(dialog.invalid_octal().is_none());
        assert!(!dialog.button_enabled(Button::Ok));
        assert_eq!(dialog.mode_change(), None);
        assert!(dialog.checked(9));
        assert!(!dialog.checked(3));
        let terminal = draw(&dialog, 80, 18);
        let buffer = terminal.backend().buffer();
        find(buffer, " Attributes ");
        for part in ["Read", "[✓] 9", "0751", "lrwxr-x--x"] {
            assert!(buffer[find(buffer, part)].modifier.contains(Modifier::DIM));
        }
        find(draw(&dialog, 20, 17).backend().buffer(), " Attributes ");
        for part in ["0751", "setuid", "] 7", "OK"] {
            assert_eq!(click(&mut dialog, part), DialogEvent::Pending);
        }
        assert_eq!(dialog.focus, Focus::Check(0));
        if text == "0648" {
            insta::assert_snapshot!("attributes_symlink", terminal.backend());
        }
        dialog.set_text(4, "20");
        assert_eq!(dialog.mode_change(), Some(ModeChange::default()));
        dialog.set_text(4, "");
        dialog.handle(Resolved::Hotkey('f'));
        dialog.reading_permissions();
        assert!(dialog.wait().is_some());
        assert!(dialog.mode_change().is_none());
        dialog.set_permissions(&[(File, 0o640)]);
        assert_eq!(dialog.text(), text);
        assert_eq!(dialog.invalid_octal().is_some(), text == "0648");
        assert_eq!(dialog.mode_change().is_some(), text != "0648");
    }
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
    for _ in 0..3 {
        dialog.handle(action(Action::NextField));
    }
    assert_eq!(dialog.focused_button(), Some(Button::Cancel));
}

#[test]
fn only_follow_and_cancel_are_available_without_targets() {
    let mut dialog = Dialog::permissions("", &[], Some(Links::Group));
    for width in [40, 80] {
        for height in 3..=14 {
            let terminal = draw(&dialog, width, height);
            find(terminal.backend().buffer(), "Follow symlinks");
            if height >= 12 {
                find(terminal.backend().buffer(), "Cancel");
            }
        }
    }
    assert_eq!(dialog.focus, Focus::Check(0));
    assert_eq!(dialog.stops(), [Focus::Check(0), Focus::Button(1)]);
    assert_eq!(dialog.letters(), ['e', 'r', 'f']);
    for c in ['1', 'u', 'c', 'o'] {
        assert_eq!(dialog.handle(Resolved::Hotkey(c)), DialogEvent::Pending);
    }
    click(&mut dialog, "Sticky");
    dialog.paste("755", &mut Registers::default());
    assert_eq!(dialog.handle(action(Action::Confirm)), DialogEvent::Pending);
    assert_eq!(dialog.focus, Focus::Check(0));
    assert!(dialog.mode_change().is_none());
    assert!(!dialog.button_enabled(Button::Ok));
    assert!(!dialog.checked(0));
    dialog.handle(Resolved::Hotkey('f'));
    dialog.set_permissions(&[(Dir, 0o750)]);
    assert!(dialog.checked(0));
    assert_eq!(dialog.focus, Focus::Check(0));
    assert_eq!(dialog.text(), "0750");
    assert!(!dialog.button_enabled(Button::Ok));
    click(&mut dialog, "Follow symlinks");
    assert!(!dialog.checked(0));
}

#[test]
fn resolving_links_preserves_explicit_checks_and_recomputes_untouched_bits() {
    let mut dialog = Dialog::permissions("file and link", &[(File, 0o640)], Some(Links::Group));
    dialog.handle(Resolved::Hotkey('7'));
    assert_eq!(dialog.text(), "0740");
    dialog.handle(Resolved::Hotkey('c'));
    dialog.handle(action(Action::Left));
    dialog.handle(Resolved::Hotkey('f'));
    dialog.reading_permissions();
    assert!(dialog.checked(0));
    assert_eq!(dialog.focus, Focus::Check(0));
    assert_eq!(dialog.mode_change(), None);
    assert!(!dialog.button_enabled(Button::Ok));
    dialog.set_permissions(&[(File, 0o640), (Dir, 0o2755)]);
    assert_eq!(dialog.focus, Focus::Check(0));
    assert!(dialog.checked(0));
    assert_eq!(dialog.text(), "");
    let change = dialog.mode_change().unwrap();
    assert_eq!(change.mask, 0o100);
    assert_eq!(change.apply(0o640), 0o740);
    assert_eq!(change.apply(0o2755), 0o2755);
    dialog.handle(Resolved::Hotkey('f'));
    dialog.set_permissions(&[(File, 0o640)]);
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
    let mut dialog = Dialog::permissions("files", &[(File, 0)], Some(Links::Group));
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
        "er123456789ugscwpfo".chars().collect::<Vec<_>>()
    );
    assert_eq!(dialog.mode_change().unwrap().apply(0), 0o7777);
    find(draw(&dialog, 64, 16).backend().buffer(), "-rwsrwsrwt");
    dialog.handle(action(Action::PrevField));
    assert_eq!(dialog.focus, Focus::Check(12));
}

#[test]
fn undoing_an_octal_edit_leaves_a_newly_followed_target_private() {
    let mut dialog = Dialog::permissions("file and link", &[(File, 0o644)], Some(Links::Group));
    dialog.handle(Resolved::Hotkey('c'));
    for key in [Action::Backspace, Action::NormalMode, Action::Undo] {
        dialog.handle(action(key));
    }
    assert_eq!(dialog.text(), "0644");
    dialog.handle(Resolved::Hotkey('f'));
    dialog.reading_permissions();
    dialog.set_permissions(&[(File, 0o644), (File, 0o600)]);
    assert_eq!(dialog.text(), "");
    dialog.handle(Resolved::Hotkey('p'));
    typed(&mut dialog, "20");
    assert_eq!(dialog.mode_change(), Some(ModeChange::default()));
}

#[test]
fn redo_after_follow_restores_the_explicit_mode_and_undo_returns_to_mixed() {
    let mut dialog = Dialog::permissions("file and link", &[(File, 0o4755)], Some(Links::Group));
    dialog.set_text(4, "20");
    dialog.handle(Resolved::Hotkey('c'));
    for key in [Action::NormalMode, Action::VisualMode, Action::TextStart] {
        dialog.handle(action(key));
    }
    dialog.paste("4755", &mut Registers::default());
    dialog.handle(Resolved::Hotkey('f'));
    dialog.reading_permissions();
    dialog.set_permissions(&[(File, 0o4755), (File, 0o600)]);
    dialog.handle(Resolved::Hotkey('c'));
    dialog.handle(action(Action::NormalMode));
    let explicit = ModeChange {
        mask: 0o7777,
        value: 0o4755,
    };
    for (key, text, change) in [
        (Action::Undo, "", ModeChange::default()),
        (Action::Redo, "4755", explicit),
        (Action::Undo, "", ModeChange::default()),
    ] {
        dialog.handle(action(key));
        assert_eq!(dialog.text(), text, "{key:?}");
        assert_eq!(dialog.mode_change(), Some(change), "{key:?}");
    }
}

#[test]
fn pasting_over_the_selected_mode_sets_only_the_digits_pasted_even_when_they_match() {
    for (text, mask, value) in [("4755", 0o7777, 0o4755), ("755", 0o777, 0o755)] {
        let mut dialog = Dialog::permissions("file", &[(File, 0o4755)], None);
        dialog.handle(Resolved::Hotkey('c'));
        for key in [Action::NormalMode, Action::VisualMode, Action::TextStart] {
            dialog.handle(action(key));
        }
        dialog.paste(text, &mut Registers::default());
        dialog.handle(Resolved::Hotkey('p'));
        typed(&mut dialog, "20");
        assert_eq!(dialog.mode_change(), Some(ModeChange { mask, value }));
        dialog.handle(Resolved::Hotkey('c'));
        dialog.handle(action(Action::NormalMode));
        dialog.handle(action(Action::Undo));
        assert_eq!(dialog.text(), "4755");
        assert_eq!(dialog.mode_change(), Some(ModeChange::default()));
        dialog.handle(action(Action::Redo));
        assert_eq!(dialog.mode_change(), Some(ModeChange { mask, value }));
    }
}

#[test]
fn only_a_successful_replacement_makes_the_displayed_mode_explicit() {
    let mut dialog = Dialog::permissions("file", &[(File, 0o4755)], None);
    dialog.set_text(3, "501");
    dialog.handle(Resolved::Hotkey('c'));
    for key in [Action::NormalMode, Action::VisualMode, Action::TextStart] {
        dialog.handle(action(key));
    }
    dialog.paste("\n", &mut Registers::default());
    for key in [Action::NormalMode, Action::ToggleCase, Action::Undo] {
        dialog.handle(action(key));
        assert_eq!(dialog.mode_change(), Some(ModeChange::default()), "{key:?}");
    }

    let mut replace = Typed::from(action(Action::ReplaceChar));
    replace.extra.char = Some('4');
    replace.extra.count = Some(5);
    dialog.handle_typed(replace, &mut Registers::default());
    assert_eq!(dialog.mode_change(), Some(ModeChange::default()));
    replace.extra.count = None;
    dialog.handle_typed(replace, &mut Registers::default());
    assert_eq!(
        dialog.mode_change(),
        Some(ModeChange {
            mask: 0o7777,
            value: 0o4755,
        })
    );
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
    let checked = dialog.mode_change().unwrap();
    assert_eq!(checked.apply(0o750), 0o4754);
    assert_eq!(checked.mask, 0o7776);
    dialog.handle(Resolved::Hotkey('c'));
    dialog.handle(action(Action::NormalMode));
    dialog.handle(action(Action::Undo));
    assert_eq!(dialog.mode_change(), Some(checked));
    dialog.handle(action(Action::InsertMode));
    dialog.handle(action(Action::TextStart));
    dialog.handle(action(Action::DeleteChar));
    assert_eq!(dialog.text(), "754");
    assert!(!dialog.checked(10));
    assert_eq!(dialog.mode_change().unwrap().apply(0o750), 0o754);
    dialog.handle(action(Action::NormalMode));
    dialog.handle(action(Action::Undo));
    assert_eq!(dialog.mode_change(), Some(checked));
    dialog.handle(action(Action::Redo));
    assert_eq!(dialog.mode_change().unwrap().mask, 0o777);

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
    let mut dialog = Dialog::permissions("files", &modes, Some(Links::Group));
    click(&mut dialog, "mixed");
    dialog.paste("755", &mut Registers::default());
    assert_eq!(dialog.text(), "755");
    dialog.handle(Resolved::Hotkey('f'));
    dialog.reading_permissions();
    dialog.set_permissions(&modes);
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
        for _ in 0..3 {
            dialog.handle(action(Action::NextField));
        }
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
