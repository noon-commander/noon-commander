use super::*;

fn with_picker() -> Dialog {
    let mut picker = Picker::new(Input::new(Kind::FILTER, noc_config::SearchMode::Plain));
    let rows = ["alpha", "bravo", "charlie"];
    picker.set_rows(rows.iter().map(|row| vec![(*row).to_owned()]).collect());
    Dialog::question("Pick", "", vec![Button::Ok, Button::Cancel], 0, Tone::Plain)
        .with_width(40)
        .with_picker(picker)
}

fn draw_picker(dialog: &mut Dialog) -> Terminal<TestBackend> {
    let mut terminal = Terminal::new(TestBackend::new(40, 14)).unwrap();
    terminal
        .draw(|frame| {
            let rows = ["alpha", "bravo", "charlie"];
            let shown = dialog.picker().unwrap().shown(rows);
            let lines: Vec<_> = (0..shown.len()).map(MenuLine::Row).collect();
            let body = Body {
                lines: &lines,
                ..Body::default()
            };
            let theme = Theme::terminal();
            dialog.render_picker(frame, frame.area(), &theme, body, &mut |row| {
                Line::raw(shown[row.index])
            });
        })
        .unwrap();
    terminal
}

#[test]
fn the_rows_of_a_picker_are_a_stop_whose_motions_move_its_cursor() {
    let mut dialog = with_picker();
    assert_eq!(dialog.focus, Focus::Picker, "its rows start with the focus");
    assert_eq!(dialog.mode(), Mode::Insert, "typing in its filter");
    assert_eq!(dialog.search_focused(), Some(Kind::FILTER));
    typed(&mut dialog, "r");
    assert_eq!(dialog.picker().unwrap().len(), 2, "bravo and charlie");
    dialog.handle(action(Action::Left));
    assert_eq!(dialog.focus, Focus::Picker, "Left edits the filter");
    // The motions stop at the last row and the first.
    dialog.handle(action(Action::Down));
    dialog.handle(action(Action::Down));
    assert_eq!(
        (dialog.focus, dialog.picker().unwrap().cursor()),
        (Focus::Picker, 1)
    );
    dialog.handle(action(Action::Up));
    dialog.handle(action(Action::Up));
    assert_eq!(
        (dialog.focus, dialog.picker().unwrap().cursor()),
        (Focus::Picker, 0)
    );
    assert_eq!(
        dialog.handle(action(Action::Confirm)),
        DialogEvent::Pressed(Button::Ok),
        "Enter on a row presses the default button"
    );
    // Tab goes from the filter to the rows under it, and the filter takes no more; Shift+Tab
    // goes back to it, and Tab from the rows to the buttons.
    dialog.handle(action(Action::NextField));
    assert_eq!((dialog.focus, dialog.mode()), (Focus::Picker, Mode::Normal));
    assert_eq!(dialog.search_focused(), None);
    dialog.handle(action(Action::PrevField));
    assert_eq!((dialog.focus, dialog.mode()), (Focus::Picker, Mode::Insert));
    dialog.handle(action(Action::NextField));
    dialog.handle(action(Action::NextField));
    assert_eq!(
        (dialog.focus, dialog.mode()),
        (Focus::Button(0), Mode::Normal)
    );
    // Shift+Tab from the buttons goes to the rows, the stop before them.
    dialog.handle(action(Action::PrevField));
    assert_eq!((dialog.focus, dialog.mode()), (Focus::Picker, Mode::Normal));
    dialog.handle(action(Action::NextField));
    dialog.handle(action(Action::Down));
    assert_eq!(
        dialog.handle(action(Action::Toggle)),
        DialogEvent::Pressed(Button::Cancel)
    );
    // On the buttons the motions go through the stops, back to the rows.
    dialog.handle(action(Action::Down));
    assert_eq!(dialog.focus, Focus::Picker);
    dialog.handle(action(Action::Right));
    assert_eq!(
        dialog.focus,
        Focus::Button(0),
        "Right on the rows moves the focus"
    );
    // `/` on a button types in the filter again.
    dialog.handle(action(Action::QuickSearch));
    assert_eq!((dialog.focus, dialog.mode()), (Focus::Picker, Mode::Insert));
    assert_eq!(
        dialog.handle(Resolved::Hotkey('o')),
        DialogEvent::Pressed(Button::Ok)
    );
    dialog.handle(action(Action::NormalMode));
    assert_eq!(
        dialog.handle(action(Action::Cancel)),
        DialogEvent::Cancelled,
        "Esc on the rows closes the dialog"
    );
}

#[test]
fn clicks_on_the_rows_of_a_picker_move_its_cursor_and_press_the_buttons() {
    let mut dialog = with_picker();
    let terminal = draw_picker(&mut dialog);
    let screen = terminal.backend().to_string();
    assert!(
        screen.contains("║ > ") && screen.contains("{ OK }"),
        "{screen}"
    );
    let buffer = terminal.backend().buffer();
    let find = |text| crate::tui::mouse::find(buffer, text);
    let click = |at| Pointer {
        press: Press::Click,
        at,
    };
    assert_eq!(dialog.pointer(click(find("charlie"))), DialogEvent::Pending);
    assert_eq!(dialog.picker().unwrap().cursor(), 2);
    let double = Pointer {
        press: Press::DoubleClick,
        at: find("alpha"),
    };
    assert_eq!(
        dialog.pointer(double),
        DialogEvent::Pressed(Button::Ok),
        "as Enter there"
    );
    assert_eq!(dialog.picker().unwrap().cursor(), 0);
    assert_eq!(
        dialog.pointer(click(find("Cancel"))),
        DialogEvent::Pressed(Button::Cancel)
    );
    assert_eq!(dialog.focus, Focus::Button(1));
    dialog.pointer(click(find("bravo")));
    assert_eq!(
        (dialog.focus, dialog.mode()),
        (Focus::Picker, Mode::Normal),
        "a click on a row gives the rows the focus"
    );
    assert_eq!(dialog.picker().unwrap().cursor(), 1);
    // A click on the filter, from a button too, types in it; one on a row takes the keys from
    // it back to the rows.
    dialog.pointer(click(find("Cancel")));
    dialog.pointer(click(find("> ")));
    assert_eq!((dialog.focus, dialog.mode()), (Focus::Picker, Mode::Insert));
    dialog.pointer(click(find("bravo")));
    assert_eq!((dialog.focus, dialog.mode()), (Focus::Picker, Mode::Normal));
    // On its text, at the character clicked on.
    dialog.pointer(click(find("> ")));
    typed(&mut dialog, "ha");
    let terminal = draw_picker(&mut dialog);
    let at = crate::tui::mouse::find(terminal.backend().buffer(), "> ha");
    dialog.pointer(click(ratatui::layout::Position::new(at.x + 3, at.y)));
    typed(&mut dialog, "r");
    assert_eq!(dialog.picker().unwrap().text(), "hra", "before the `a`");
    // Tab goes past the rows, which show none, and from the last button comes round to the
    // filter, which still shows.
    dialog.handle(action(Action::NextField));
    assert_eq!(
        (dialog.focus, dialog.mode()),
        (Focus::Button(0), Mode::Normal)
    );
    dialog.handle(action(Action::PrevField));
    assert_eq!((dialog.focus, dialog.mode()), (Focus::Picker, Mode::Insert));
    dialog.handle(action(Action::NextField));
    dialog.handle(action(Action::NextField));
    assert_eq!(
        (dialog.focus, dialog.mode()),
        (Focus::Button(1), Mode::Normal)
    );
    dialog.handle(action(Action::NextField));
    assert_eq!((dialog.focus, dialog.mode()), (Focus::Picker, Mode::Insert));
    // As g g does, Home on a button goes to the first stop, past the rows too.
    dialog.handle(action(Action::NextField));
    dialog.handle(action(Action::NextField));
    dialog.handle(action(Action::Home));
    assert_eq!(dialog.focus, Focus::Button(0));
}

#[test]
fn enter_in_a_field_goes_to_the_rows_while_they_show_any() {
    let picker = Picker::new(Input::new(Kind::FILTER, noc_config::SearchMode::Plain)).on_rows();
    let mut dialog = Dialog::fields("Find", &[], &[], vec![Button::Ok, Button::Cancel])
        .with_field("Text:", "")
        .with_picker(picker);
    assert_eq!(
        dialog.handle(action(Action::Confirm)),
        DialogEvent::Pressed(Button::Ok),
        "no rows: the default button"
    );
    if let Some(picker) = dialog.picker_mut() {
        picker.set_rows(vec![vec!["alpha".to_owned()]]);
    }
    assert_eq!(dialog.handle(action(Action::Confirm)), DialogEvent::Pending);
    assert_eq!((dialog.focus, dialog.mode()), (Focus::Picker, Mode::Normal));
    assert_eq!(
        dialog.handle(action(Action::Confirm)),
        DialogEvent::Pressed(Button::Ok),
        "then on the row"
    );
    // Rows that go leave the focus to the field, typing.
    if let Some(picker) = dialog.picker_mut() {
        picker.set_rows(Vec::new());
    }
    dialog.leave_empty_rows();
    assert_eq!(
        (dialog.focus, dialog.mode()),
        (Focus::Field(0), Mode::Insert)
    );
}
