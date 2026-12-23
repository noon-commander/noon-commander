use super::*;

#[test]
fn clipping_the_first_button_keeps_save_as_from_pressing_upload() {
    let buttons = vec![
        Button::Edit,
        Button::Upload,
        Button::SaveAs,
        Button::ShowInTab(1),
        Button::Keep,
    ];
    let mut dialog = Dialog::question("Review changes", "", buttons, 0, Tone::Error);
    for width in [38, 40, 80] {
        let terminal = draw(&dialog, width, 12);
        assert_eq!(dialog.shows_default(), width == 80, "width: {width}");
        let at = crate::tui::mouse::find(terminal.backend().buffer(), "Save as…");
        let event = dialog.pointer(Pointer {
            press: Press::Click,
            at,
        });
        assert_eq!(
            event,
            DialogEvent::Pressed(Button::SaveAs),
            "width: {width}"
        );
    }
}

#[test]
fn the_mouse_switches_check_boxes_edits_fields_and_presses_buttons() {
    let mut dialog = form();
    assert_eq!(
        press_on(&mut dialog, Press::Click, "Files only"),
        DialogEvent::Pending
    );
    assert!(dialog.checked(0));
    assert_eq!(dialog.focus, Focus::Check(0));
    press_on(&mut dialog, Press::Click, "*");
    assert_eq!(dialog.focus, Focus::Field(0));
    dialog.handle(Resolved::Insert('x'));
    assert_eq!(
        dialog.text(),
        "x*",
        "the text stays and the cursor is where clicked"
    );
    assert_eq!(
        press_on(&mut dialog, Press::DoubleClick, "Cancel"),
        DialogEvent::Pending,
        "the first click pressed it"
    );
    assert_eq!(
        press_on(&mut dialog, Press::Click, "Cancel"),
        DialogEvent::Pressed(Button::Cancel)
    );
    assert_eq!(
        press_on(&mut dialog, Press::Click, "OK"),
        DialogEvent::Pressed(Button::Ok)
    );
}
