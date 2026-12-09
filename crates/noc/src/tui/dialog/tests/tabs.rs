use super::*;

/// Tabs named `names`, each labelled by its first letter.
fn tabs(names: &[&str]) -> Vec<(String, String)> {
    let tab = |name: &&str| ((*name).to_owned(), name[..1].to_lowercase());
    names.iter().map(tab).collect()
}

fn tabbed() -> Dialog {
    Dialog::form("Pick", "&Name:", "", &[("&Verbose".to_owned(), false)])
        .with_width(50)
        .with_tabs(&tabs(&["Local", "Hosts", "Both"]), 0)
}

fn counted(action: Action, count: usize) -> Typed {
    Typed {
        resolved: Resolved::Action(action),
        extra: Extra {
            count: Some(count),
            ..Extra::default()
        },
    }
}

#[test]
fn alt_and_the_number_of_a_tab_show_it_and_the_focus_stays_where_it_is() {
    let mut dialog = tabbed();
    assert_eq!(
        dialog.letters(),
        ['1', '2', '3', 'n', 'v', 'o'],
        "the numbers are the tabs' letters"
    );
    typed(&mut dialog, "ab");
    assert_eq!(dialog.handle(Resolved::Hotkey('2')), DialogEvent::Pending);
    assert_eq!(dialog.tab(), 1);
    assert_eq!(
        (dialog.focus, dialog.mode()),
        (Focus::Field(0), Mode::Insert)
    );
    typed(&mut dialog, "c");
    assert_eq!(dialog.text(), "abc", "typing on");
    dialog.handle(Resolved::Hotkey('4'));
    assert_eq!(dialog.tab(), 1, "none past the last");
    dialog.handle(Resolved::Hotkey('3'));
    assert_eq!(dialog.tab(), 2);
    dialog.handle(Resolved::Hotkey('v'));
    assert!(dialog.checked(0), "the letters act as before");
    // The number of the tab that shows does nothing: the command waiting in a field still waits.
    let mut dialog = tabbed();
    dialog.handle(action(Action::NormalMode));
    dialog.handle(action(Action::DeleteOperator));
    dialog.handle(Resolved::Hotkey('1'));
    assert_eq!(dialog.pending().as_deref(), Some("d"));
    dialog.handle(Resolved::Hotkey('2'));
    assert_eq!(
        (dialog.tab(), dialog.pending()),
        (1, None),
        "another gives it up"
    );
}

#[test]
fn g_t_and_g_capital_t_go_round_the_tabs_and_a_count_picks_one() {
    let mut dialog = tabbed().with_focus_on_default();
    dialog.handle(action(Action::NextTab));
    assert_eq!(dialog.tab(), 1);
    dialog.handle(action(Action::NextTab));
    dialog.handle(action(Action::NextTab));
    assert_eq!(dialog.tab(), 0, "round");
    dialog.handle(action(Action::PrevTab));
    assert_eq!(dialog.tab(), 2);
    let registers = &mut Registers::default();
    dialog.handle_typed(counted(Action::NextTab, 2), registers);
    assert_eq!(dialog.tab(), 1, "the tab of that number");
    dialog.handle_typed(counted(Action::NextTab, 9), registers);
    assert_eq!(dialog.tab(), 1, "none past the last");
    dialog.handle_typed(counted(Action::PrevTab, 2), registers);
    assert_eq!(dialog.tab(), 2, "as many before, round");
    dialog.handle_typed(counted(Action::PrevTab, 7), registers);
    assert_eq!(dialog.tab(), 1);
    assert_eq!(dialog.focus, Focus::Button(0), "the focus stays");
    // A field in Normal mode gives them to the dialog.
    let mut dialog = tabbed();
    dialog.handle(action(Action::NormalMode));
    dialog.handle(action(Action::NextTab));
    assert_eq!((dialog.tab(), dialog.focus), (1, Focus::Field(0)));
    assert_eq!(
        Dialog::question("Q", "?", vec![Button::Ok], 0, Tone::Plain).tab(),
        0
    );
}

#[test]
fn buttons_that_go_with_a_tab_leave_the_focus_on_the_default_rather_than_on_cancel() {
    let buttons = || vec![Button::GoTo, Button::View, Button::Edit, Button::Cancel];
    for right in [1, 2] {
        let mut dialog = Dialog::question("Find", "?", buttons(), 0, Tone::Plain);
        for _ in 0..right {
            dialog.handle(action(Action::Right));
        }
        dialog.set_buttons(vec![Button::GoTo, Button::Cancel]);
        assert_eq!(dialog.focus, Focus::Button(0), "{right}");
        dialog.set_buttons(buttons());
        assert_eq!(dialog.focus, Focus::Button(0), "Go to stays");
    }
    let mut dialog = Dialog::question(
        "Job",
        "?",
        vec![Button::Pause, Button::Abort],
        0,
        Tone::Plain,
    );
    dialog.set_buttons(vec![Button::Resume, Button::Abort]);
    assert_eq!(
        dialog.focus,
        Focus::Button(0),
        "Resume in the place of Pause"
    );
}

#[test]
fn a_click_on_a_tab_shows_it_and_the_title_names_the_one_that_shows() {
    let mut dialog = tabbed();
    let terminal = draw(&dialog, 50, 12);
    let buffer = terminal.backend().buffer();
    let both = crate::tui::mouse::find(buffer, "3 b");
    let top: String = (0..50).map(|x| buffer[(x, both.y)].symbol()).collect();
    assert!(
        top.contains("╔══════ Pick · Local · l ═╡ 1 l │ 2 h │ 3 b ╞╗"),
        "{top}"
    );
    let click = Pointer {
        press: Press::Click,
        at: both,
    };
    assert_eq!(dialog.pointer(click), DialogEvent::Pending);
    assert_eq!((dialog.tab(), dialog.focus), (2, Focus::Field(0)));
    let title = crate::tui::mouse::find(buffer, "Pick");
    dialog.pointer(Pointer {
        press: Press::Click,
        at: title,
    });
    assert_eq!(dialog.tab(), 2, "the title is no tab");
}

#[test]
fn the_dots_of_a_wait_turn_in_front_of_the_title_and_its_tabs() {
    use std::time::Instant;

    use crate::tui::glyphs::Glyphs;
    use crate::tui::spinner::{DELAY, Spin};

    let notice = Dialog::notice("web", "Touch the key").with_tabs(&tabs(&["One", "Two"]), 1);
    let start = Instant::now();
    let mut terminal = Terminal::new(TestBackend::new(50, 7)).unwrap();
    // Drawn again once the dots show.
    for at in [start, start + DELAY] {
        let spin = Spin::new(at, start, true, Glyphs::PLAIN.dots);
        terminal
            .draw(|frame| notice.render_spun(frame, frame.area(), &Theme::terminal(), &spin))
            .unwrap();
    }
    let buffer = terminal.backend().buffer();
    let top: String = (0..50).map(|x| buffer[(x, 1)].symbol()).collect();
    assert!(top.contains(" | web · Two · t ═"), "{top}");
}
