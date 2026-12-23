use super::*;

/// A dialog with a field, a check box, `len` rows without a filter, and OK and Cancel.
fn with_rows(len: usize) -> Dialog {
    let fields = [("Text:".to_owned(), String::new())];
    let checks = [("Case".to_owned(), false)];
    let mut picker = Picker::without_filter();
    picker.set_rows(vec![Vec::new(); len]);
    Dialog::fields("Find", &fields, &checks, vec![Button::Ok, Button::Cancel])
        .with_width(40)
        .with_picker(picker)
}

fn draw_rows(dialog: &mut Dialog, message: Option<&str>) -> Terminal<TestBackend> {
    let mut terminal = Terminal::new(TestBackend::new(40, 16)).unwrap();
    terminal
        .draw(|frame| {
            let len = dialog.picker().unwrap().len();
            let lines: Vec<_> = (0..len).map(MenuLine::Row).collect();
            let body = Body {
                lines: &lines,
                message: message.map(|message| (Callout::Info, message.to_owned())),
                footer: vec![Line::raw("30 rows")],
                fill: true,
                ..Body::default()
            };
            let theme = Theme::terminal();
            dialog.render_picker(frame, frame.area(), &theme, body, &mut |row| {
                Line::raw(format!("row {}", row.index))
            });
        })
        .unwrap();
    terminal
}

#[test]
fn rows_without_a_filter_are_a_stop_whose_motions_move_their_cursor() {
    let mut dialog = with_rows(30);
    let screen = draw_rows(&mut dialog, None).backend().to_string();
    assert!(
        screen.contains("row 0") && screen.contains("30 rows"),
        "{screen}"
    );
    assert!(!screen.contains("║ > "), "no filter: {screen}");
    let cursor = |dialog: &Dialog| dialog.picker().unwrap().cursor();
    dialog.handle(action(Action::NextField));
    dialog.handle(action(Action::NextField));
    assert_eq!(dialog.context(), Context::Dialog);
    assert_eq!(dialog.mode(), Mode::Normal);
    dialog.handle(action(Action::Down));
    assert_eq!(cursor(&dialog), 1, "Down moves the cursor, not the focus");
    let three = Extra {
        count: Some(3),
        ..Extra::default()
    };
    let down = Typed {
        resolved: action(Action::Down),
        extra: three,
    };
    dialog.handle_typed(down, &mut Registers::default());
    assert_eq!(cursor(&dialog), 4);
    // Nothing to type in, nor a filter to bring the focus to.
    dialog.handle(Resolved::Insert('x'));
    dialog.handle(action(Action::QuickSearch));
    assert_eq!((dialog.focus, dialog.mode()), (Focus::Picker, Mode::Normal));
    dialog.handle(action(Action::End));
    dialog.handle(action(Action::Down));
    assert_eq!(cursor(&dialog), 29, "the motions stop at the last row");
    let screen = draw_rows(&mut dialog, None).backend().to_string();
    assert!(
        screen.contains("row 29") && !screen.contains("row 0 "),
        "{screen}"
    );
    dialog.handle(action(Action::Home));
    assert_eq!(cursor(&dialog), 0);
    assert_eq!(
        dialog.handle(action(Action::Confirm)),
        DialogEvent::Pressed(Button::Ok),
        "Enter presses the default button"
    );
    // Tab goes on to the buttons, and `/` there does not come back.
    dialog.handle(action(Action::NextField));
    dialog.handle(action(Action::QuickSearch));
    assert_eq!(dialog.focus, Focus::Button(0));
    assert_eq!(
        dialog.handle(action(Action::Toggle)),
        DialogEvent::Pressed(Button::Ok)
    );
}

#[test]
fn a_disabled_default_does_nothing_on_a_row() {
    let mut dialog = with_rows(1);
    dialog.set_button_states(vec![Button::Ok.disabled(), Button::Cancel.enabled()], 0);
    dialog.handle(action(Action::Confirm));
    assert_eq!(dialog.focus, Focus::Picker);
    for key in [Action::Confirm, Action::Toggle] {
        assert_eq!(dialog.handle(action(key)), DialogEvent::Pending);
    }
    let terminal = draw_rows(&mut dialog, None);
    let at = crate::tui::mouse::find(terminal.backend().buffer(), "row 0");
    let press = Press::DoubleClick;
    assert_eq!(dialog.pointer(Pointer { press, at }), DialogEvent::Pending);
    assert!(!dialog.shows_default());
}

#[test]
fn the_cursors_row_without_the_focus_keeps_its_colors_on_a_background_of_its_own() {
    let theme = Theme::mc_classic();
    let draw = |dialog: &mut Dialog| {
        let mut terminal = Terminal::new(TestBackend::new(40, 16)).unwrap();
        terminal
            .draw(|frame| {
                let lines: Vec<_> = (0..3).map(MenuLine::Row).collect();
                let body = Body {
                    lines: &lines,
                    ..Body::default()
                };
                dialog.render_picker(frame, frame.area(), &theme, body, &mut |row| {
                    let style = if row.selected {
                        theme.dialog_button_focused
                    } else {
                        theme.dialog
                    };
                    Line::from(vec![
                        ratatui::text::Span::styled(format!("row {} ", row.index), style),
                        ratatui::text::Span::styled("found", style.patch(theme.find_match)),
                    ])
                    .style(style)
                });
            })
            .unwrap();
        terminal
    };
    let mut dialog = with_rows(3);
    assert_ne!(dialog.focus, Focus::Picker);
    let terminal = draw(&mut dialog);
    let buffer = terminal.backend().buffer();
    let colors = |text: &str| {
        let at = crate::tui::mouse::find(buffer, text);
        (Some(buffer[at].fg), Some(buffer[at].bg))
    };
    let idle = theme.unfocused_cursor(theme.dialog);
    assert_eq!(
        colors("row 0"),
        (idle.fg, idle.bg),
        "the row's colors on its own"
    );
    assert_eq!(colors("row 1"), (theme.dialog.fg, theme.dialog.bg));
    let found = theme.dialog.patch(theme.find_match);
    assert_eq!(
        colors("found"),
        (found.fg, found.bg),
        "what was found keeps its"
    );

    dialog.handle(action(Action::NextField));
    dialog.handle(action(Action::NextField));
    assert_eq!(dialog.focus, Focus::Picker);
    let terminal = draw(&mut dialog);
    let buffer = terminal.backend().buffer();
    let at = crate::tui::mouse::find(buffer, "row 0");
    let focused = theme.dialog_button_focused;
    assert_eq!(
        (Some(buffer[at].fg), Some(buffer[at].bg)),
        (focused.fg, focused.bg)
    );
}

#[test]
fn a_message_in_place_of_the_rows_takes_the_lines_it_wraps_into() {
    let mut dialog = with_rows(0);
    let message = "No row is here yet: the search finds them as it goes.";
    let mut terminal = Terminal::new(TestBackend::new(40, 16)).unwrap();
    terminal
        .draw(|frame| {
            let body = Body {
                message: Some((Callout::Info, message.to_owned())),
                ..Body::default()
            };
            let theme = Theme::terminal();
            dialog.render_picker(frame, frame.area(), &theme, body, &mut |_| Line::default());
        })
        .unwrap();
    let screen = terminal.backend().to_string();
    let width = dialog.text_width(Rect::new(0, 0, 40, 16));
    let lines = cells::wrap(message, crate::tui::window::callout_width(width));
    assert!(lines.len() > 1, "{lines:?}");
    for line in lines {
        assert!(screen.contains(&line), "{line:?}: {screen}");
    }
}

#[test]
fn the_mouse_and_the_wheel_move_over_the_rows() {
    let mut dialog = with_rows(30);
    let terminal = draw_rows(&mut dialog, None);
    let at = crate::tui::mouse::find(terminal.backend().buffer(), "row 2");
    let click = Pointer {
        press: Press::Click,
        at,
    };
    assert_eq!(dialog.pointer(click), DialogEvent::Pending);
    assert_eq!(
        (dialog.picker().unwrap().cursor(), dialog.focus),
        (2, Focus::Picker)
    );
    let double = Pointer {
        press: Press::DoubleClick,
        at,
    };
    assert_eq!(dialog.pointer(double), DialogEvent::Pressed(Button::Ok));
    dialog.picker_mut().unwrap().wheel(Action::Down, 10);
    assert!(
        dialog.picker().unwrap().cursor() > 2,
        "kept inside what shows"
    );
    draw_rows(&mut dialog, None);
    assert!(dialog.picker().unwrap().bar().is_some());
    // A message shows in place of the rows.
    let screen = draw_rows(&mut dialog, Some("Nothing found."))
        .backend()
        .to_string();
    assert!(
        screen.contains("Nothing found.") && !screen.contains("row "),
        "{screen}"
    );
}
