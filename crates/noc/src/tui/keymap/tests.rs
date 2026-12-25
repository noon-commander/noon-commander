use super::*;
use crate::tui::search::Kind;

/// A key press from its `crokey` name, or a single character such as `é`.
fn key(text: &str) -> KeyEvent {
    let mut chars = text.chars();
    if let (Some(c), None) = (chars.next(), chars.next())
        && !c.is_ascii()
    {
        return KeyEvent::new(KeyCode::Char(c), KeyModifiers::NONE);
    }
    let combination = crokey::parse(text).unwrap().normalized();
    KeyEvent::new(*combination.codes.first(), combination.modifiers)
}

/// Feeds `keys` one by one at the same instant, typed where `place` says, and collects what
/// they resolved to.
fn feed(
    keymap: &Keymap,
    state: &mut KeyState,
    place: impl Into<Place>,
    keys: &[&str],
) -> Vec<Typed> {
    let place = place.into();
    let now = Instant::now();
    keys.iter()
        .flat_map(|text| keymap.feed(state, place, key(text), now))
        .collect()
}

/// What `keys` resolve to from a fresh state.
fn typed(place: impl Into<Place>, keys: &[&str]) -> Vec<Typed> {
    feed(&Keymap::default(), &mut KeyState::default(), place, keys)
}

fn actions(actions: &[Action]) -> Vec<Typed> {
    actions
        .iter()
        .map(|action| Typed::from(Resolved::Action(*action)))
        .collect()
}

fn inserts(text: &str) -> Vec<Typed> {
    text.chars()
        .map(|c| Typed::from(Resolved::Insert(c)))
        .collect()
}

fn with(action: Action, extra: Extra) -> Vec<Typed> {
    vec![Typed {
        resolved: Resolved::Action(action),
        extra,
    }]
}

const PANEL: (Mode, Context) = (Mode::Normal, Context::Panel);
const VISUAL_PANEL: (Mode, Context) = (Mode::Visual, Context::Panel);
const FIELD: (Mode, Context) = (Mode::Normal, Context::DialogInput);
const TYPING: (Mode, Context) = (Mode::Insert, Context::DialogInput);
const SELECTING: (Mode, Context) = (Mode::Visual, Context::DialogInput);
const RENAMING: (Mode, Context) = (Mode::Insert, Context::Rename);

#[test]
fn single_keys_resolve_at_once() {
    assert_eq!(typed(PANEL, &["j"]), actions(&[Action::Down]));
    assert_eq!(typed(PANEL, &["f5"]), actions(&[Action::Copy]));
    assert_eq!(typed(PANEL, &["ctrl-o"]), actions(&[Action::JumpBack]));
}

#[test]
fn sequences_wait_for_their_next_key_and_expire() {
    let keymap = Keymap::default();
    let mut state = KeyState::default();
    let start = Instant::now();
    assert_eq!(keymap.feed(&mut state, PANEL, key("g"), start), []);
    assert_eq!(state.deadline(), Some(start + SEQUENCE_TIMEOUT));
    assert_eq!(state.showcmd(), "g");
    assert_eq!(keymap.expire(&mut state, start), [], "not yet");
    assert_eq!(keymap.expire(&mut state, start + SEQUENCE_TIMEOUT), []);
    assert_eq!(state.deadline(), None, "g alone does nothing");
    assert_eq!(
        feed(&keymap, &mut state, PANEL, &["g", "g"]),
        actions(&[Action::Home])
    );
    // A key that cannot go on gives up the sequence and itself, as in vim.
    assert_eq!(feed(&keymap, &mut state, PANEL, &["g", "j"]), []);
    assert!(state.take_dropped());
    assert_eq!(state.showcmd(), "");
}

#[test]
fn esc_acts_at_once_and_gives_up_what_is_typed() {
    assert_eq!(typed(PANEL, &["esc"]), actions(&[Action::Cancel]));
    assert_eq!(typed(PANEL, &["g", "esc"]), [], "g Esc gives g up");
    assert_eq!(typed(PANEL, &["3", "esc", "j"]), actions(&[Action::Down]));
    assert_eq!(
        typed(FIELD, &["f", "esc", "x"]),
        actions(&[Action::DeleteChar])
    );
    // Esc never waits: Esc / cancels, then searches.
    assert_eq!(
        typed(PANEL, &["esc", "/"]),
        actions(&[Action::Cancel, Action::QuickSearch])
    );
}

#[test]
fn a_count_goes_with_the_command_after_it() {
    let count = |count| Extra {
        count: Some(count),
        ..Extra::default()
    };
    assert_eq!(typed(PANEL, &["3", "j"]), with(Action::Down, count(3)));
    assert_eq!(
        typed(PANEL, &["1", "0", "j"]),
        with(Action::Down, count(10))
    );
    assert_eq!(
        typed(PANEL, &["2", "g", "t"]),
        with(Action::NextTab, count(2))
    );
    assert_eq!(
        typed(FIELD, &["0"]),
        actions(&[Action::TextStart]),
        "0 alone"
    );
    assert_eq!(
        typed(FIELD, &["2", "0", "x"]),
        with(Action::DeleteChar, count(20))
    );
    let mut state = KeyState::default();
    let keymap = Keymap::default();
    feed(&keymap, &mut state, PANEL, &["4", "2"]);
    assert_eq!(state.showcmd(), "42");
    assert_eq!(
        typed(TYPING, &["3", "j"]),
        inserts("3j"),
        "digits are text in Insert mode"
    );
}

#[test]
fn a_register_and_a_character_go_with_the_command() {
    assert_eq!(
        typed(FIELD, &["\"", "a", "2", "y", "w"]),
        [
            Typed {
                resolved: Resolved::Action(Action::YankOperator),
                extra: Extra {
                    count: Some(2),
                    register: Some('a'),
                    ..Extra::default()
                }
            },
            Typed::from(Resolved::Action(Action::WordForward))
        ]
    );
    assert_eq!(
        typed(FIELD, &["3", "f", "x"]),
        with(
            Action::FindChar,
            Extra {
                count: Some(3),
                char: Some('x'),
                ..Extra::default()
            }
        )
    );
    // The character is any: f j finds a j, and does not move down.
    assert_eq!(
        typed(FIELD, &["t", "j"]),
        with(
            Action::TillChar,
            Extra {
                char: Some('j'),
                ..Extra::default()
            }
        )
    );
    let keymap = Keymap::default();
    let mut state = KeyState::default();
    feed(&keymap, &mut state, FIELD, &["2", "\"", "b"]);
    assert_eq!(state.showcmd(), "2\"b");
    feed(&keymap, &mut state, FIELD, &["f"]);
    assert_eq!(state.showcmd(), "2\"bf");
    // In Insert mode, Ctrl+r takes the register to put, and Ctrl+v types the next key.
    assert_eq!(
        typed(TYPING, &["ctrl-r", "a"]),
        with(
            Action::PasteRegister,
            Extra {
                char: Some('a'),
                ..Extra::default()
            }
        )
    );
    assert_eq!(typed(TYPING, &["ctrl-v", "tab"]), inserts("\t"));
}

#[test]
fn insert_mode_takes_characters_as_text() {
    // Even those that the fields' Normal mode, the dialog, or the panel bind.
    assert_eq!(typed(TYPING, &["j", "q", "x", " "]), inserts("jqx "));
    assert_eq!(
        typed((Mode::Insert, Context::QuickSearch), &["g", "<", "*"]),
        inserts("g<*")
    );
    assert_eq!(
        typed((Mode::Insert, Context::CommandLine), &["é"]),
        inserts("é")
    );
    assert_eq!(typed(TYPING, &["esc"]), actions(&[Action::NormalMode]));
    assert_eq!(typed(TYPING, &["ctrl-c"]), actions(&[Action::Cancel]));
    assert_eq!(typed(TYPING, &["ctrl-o"]), actions(&[Action::NormalOnce]));
}

#[test]
fn normal_mode_takes_characters_as_commands() {
    assert_eq!(typed(PANEL, &["a"]), [], "nothing binds a in a panel");
    assert_eq!(
        typed(PANEL, &["?"]),
        actions(&[Action::QuickSearchBack]),
        "vim's ?"
    );
    assert_eq!(typed(FIELD, &["i"]), actions(&[Action::InsertMode]));
    assert_eq!(
        typed(PANEL, &["i"]),
        actions(&[Action::Shell]),
        "Insert mode on the command line"
    );
    assert_eq!(
        typed(FIELD, &["j"]),
        actions(&[Action::Down]),
        "the dialog's"
    );
    assert_eq!(typed(FIELD, &["q"]), actions(&[Action::Cancel]));
    assert_eq!(typed(FIELD, &["enter"]), actions(&[Action::Confirm]));
    assert_eq!(
        typed(FIELD, &["d", "d"]),
        actions(&[Action::DeleteOperator; 2])
    );
    assert_eq!(typed(SELECTING, &["d"]), actions(&[Action::DeleteOperator]));
    assert_eq!(typed(SELECTING, &["esc"]), actions(&[Action::NormalMode]));
}

#[test]
fn the_lists_take_their_filter_in_insert_mode() {
    let list = (Mode::Normal, Context::LocationMenu);
    let filter = (Mode::Insert, Context::LocationMenu);
    assert_eq!(
        typed(list, &["j", "/"]),
        actions(&[Action::Down, Action::QuickSearch])
    );
    assert_eq!(
        typed(list, &["h", "w", "1"]),
        [],
        "no motions of text, no hotkeys"
    );
    assert_eq!(typed(list, &["d", "d"]), actions(&[Action::Disconnect]));
    assert_eq!(typed(filter, &["j", "1"]), inserts("j1"));
    assert_eq!(
        typed(filter, &["backspace", "home", "esc", "ctrl-c"]),
        actions(&[
            Action::Backspace,
            Action::TextStart,
            Action::NormalMode,
            Action::Cancel
        ])
    );
    assert_eq!(typed(filter, &["f8"]), actions(&[Action::Disconnect]));
}

#[test]
fn the_help_searches_with_slash_in_a_filter_as_those_of_the_lists() {
    let help = (Mode::Normal, Context::Help);
    let filter = (Mode::Insert, Context::Help);
    assert_eq!(
        typed(help, &["/", "n", "shift-n"]),
        actions(&[Action::QuickSearch, Action::NextMatch, Action::PrevMatch])
    );
    assert_eq!(typed(filter, &["n", "/", "j"]), inserts("n/j"));
    assert_eq!(
        typed(filter, &["down", "backspace", "enter", "esc", "ctrl-c"]),
        actions(&[
            Action::Down,
            Action::Backspace,
            Action::Confirm,
            Action::NormalMode,
            Action::Cancel
        ])
    );
    assert_eq!(
        typed(filter, &["alt-p"]),
        [Typed::from(Resolved::Hotkey('p'))]
    );
}

#[test]
fn e_edits_as_f4_does_where_it_is_no_text() {
    for (place, edit) in [
        (PANEL, Action::Edit),
        ((Mode::Normal, Context::Find), Action::Edit),
        ((Mode::Normal, Context::LocationMenu), Action::EditHost),
    ] {
        assert_eq!(typed(place, &["e"]), actions(&[edit]), "{place:?}");
        assert_eq!(typed(place, &["f4"]), actions(&[edit]), "{place:?}");
    }
    for place in [
        (Mode::Insert, Context::QuickSearch),
        (Mode::Insert, Context::LocationMenu),
        (Mode::Insert, Context::FindInput),
    ] {
        assert_eq!(typed(place, &["e"]), inserts("e"), "{place:?}");
    }
    assert_eq!(
        typed((Mode::Normal, Context::FindInput), &["e"]),
        actions(&[Action::WordEnd])
    );
    assert_eq!(
        typed(VISUAL_PANEL, &["e"]),
        [],
        "its letters act on the rows"
    );
}

#[test]
fn g_f_views_as_f3_does_in_the_search_of_a_tree_off_its_fields() {
    let find = (Mode::Normal, Context::Find);
    assert_eq!(typed(find, &["g", "f"]), actions(&[Action::View]));
    assert_eq!(typed(find, &["f3"]), actions(&[Action::View]));
    assert_eq!(
        typed(find, &["g", "g"]),
        actions(&[Action::Home]),
        "the dialog's g g stays"
    );
    assert_eq!(
        typed((Mode::Insert, Context::FindInput), &["g", "f"]),
        inserts("gf")
    );
}

#[test]
fn shift_r_searches_the_tree_again_off_its_fields() {
    let reload = actions(&[Action::Reload]);
    assert_eq!(typed((Mode::Normal, Context::Find), &["shift-r"]), reload);
    assert_ne!(
        typed((Mode::Normal, Context::FindInput), &["shift-r"]),
        reload,
        "a field's"
    );
    for place in [
        (Mode::Insert, Context::FindInput),
        (Mode::Insert, Context::Find),
    ] {
        assert_eq!(typed(place, &["shift-r"]), inserts("R"), "{place:?}");
    }
}

#[test]
fn slash_types_in_the_filter_of_the_search_of_a_tree_wherever_the_focus_is() {
    for place in [
        (Mode::Normal, Context::Find),
        (Mode::Normal, Context::FindInput),
    ] {
        assert_eq!(
            typed(place, &["/"]),
            actions(&[Action::QuickSearch]),
            "{place:?}"
        );
    }
    assert_eq!(
        typed((Mode::Insert, Context::FindInput), &["/", "ctrl-o"]),
        [
            Typed::from(Resolved::Insert('/')),
            Typed::from(Resolved::Action(Action::NormalOnce))
        ],
        "text in a field in Insert mode, where Ctrl+o / reaches it"
    );
    let filter = (Mode::Insert, Context::Find);
    assert_eq!(typed(filter, &["/", "j", "e"]), inserts("/je"));
    assert_eq!(
        typed(
            filter,
            &[
                "enter", "esc", "ctrl-c", "tab", "backtab", "f3", "f4", "ctrl-u", "down"
            ]
        ),
        actions(&[
            Action::Confirm,
            Action::NormalMode,
            Action::Cancel,
            Action::NextField,
            Action::PrevField,
            Action::View,
            Action::Edit,
            Action::DeleteToStart,
            Action::Down
        ])
    );
}

#[test]
fn g_f_and_f3_view_the_ssh_config_of_a_host_in_the_location_menu() {
    let list = (Mode::Normal, Context::LocationMenu);
    let filter = (Mode::Insert, Context::LocationMenu);
    assert_eq!(typed(list, &["g", "f"]), actions(&[Action::View]));
    assert_eq!(typed(list, &["f3"]), actions(&[Action::View]));
    assert_eq!(
        typed(list, &["g", "g"]),
        actions(&[Action::Home]),
        "the list's g g stays"
    );
    assert_eq!(typed(filter, &["f3"]), actions(&[Action::View]));
    assert_eq!(typed(filter, &["g", "f"]), inserts("gf"));
}

#[test]
fn visual_mode_selects_rows_and_acts_on_them() {
    assert_eq!(
        typed(PANEL, &["shift-v"]),
        actions(&[Action::VisualLineMode])
    );
    assert_eq!(
        typed(VISUAL_PANEL, &["j", "o", "y", "space", "v", "esc"]),
        actions(&[
            Action::Down,
            Action::OtherEnd,
            Action::Copy,
            Action::Mark,
            Action::VisualMode,
            Action::NormalMode
        ])
    );
    assert_eq!(typed(PANEL, &["g", "v"]), actions(&[Action::Reselect]));
}

#[test]
fn tab_and_ctrl_i_go_forward_where_ctrl_o_goes_back() {
    assert_eq!(
        typed(PANEL, &["ctrl-o", "tab", "ctrl-i"]),
        actions(&[Action::JumpBack, Action::JumpForward, Action::JumpForward])
    );
    assert_eq!(
        typed(PANEL, &["ctrl-w", "w"]),
        actions(&[Action::SwitchPanel])
    );
    assert_eq!(
        typed((Mode::Normal, Context::Dialog), &["tab"]),
        actions(&[Action::NextField])
    );
    assert_eq!(
        typed((Mode::Insert, Context::PathInput), &["tab"]),
        actions(&[Action::Complete])
    );
    assert_eq!(
        typed((Mode::Insert, Context::CommandLine), &["tab", "ctrl-i"]),
        actions(&[Action::Complete, Action::Complete])
    );
    assert_eq!(typed((Mode::Normal, Context::CommandLine), &["tab"]), []);
    assert_eq!(typed(VISUAL_PANEL, &["tab"]), []);
}

#[test]
fn with_the_kitty_protocol_tab_switches_the_panels_and_ctrl_i_goes_forward() {
    let keymap = Keymap::new(Keyboard::Kitty);
    let typed = |place, keys: &[&str]| feed(&keymap, &mut KeyState::default(), place, keys);
    assert_eq!(
        typed(PANEL, &["ctrl-o", "tab", "ctrl-i"]),
        actions(&[Action::JumpBack, Action::SwitchPanel, Action::JumpForward])
    );
    assert_eq!(
        typed(VISUAL_PANEL, &["tab"]),
        actions(&[Action::SwitchPanel])
    );
    assert_eq!(
        typed((Mode::Normal, Context::Dialog), &["tab", "ctrl-i"]),
        actions(&[Action::NextField, Action::NextField])
    );
    assert_eq!(
        typed((Mode::Insert, Context::CommandLine), &["tab", "ctrl-i"]),
        actions(&[Action::Complete, Action::Complete])
    );
}

#[test]
fn the_help_shows_tab_where_it_does_what_it_does() {
    let keys = |keyboard, mode, action| {
        Keymap::new(keyboard)
            .help(mode, Context::Panel)
            .into_iter()
            .find(|(bound, _)| *bound == action)
            .map(|(_, keys)| keys)
    };
    let switch = "Ctrl+w w, Ctrl+w Ctrl+w, Ctrl+w p";
    assert_eq!(
        keys(Keyboard::Legacy, Mode::Normal, Action::SwitchPanel).as_deref(),
        Some(switch)
    );
    assert_eq!(
        keys(Keyboard::Legacy, Mode::Visual, Action::SwitchPanel).as_deref(),
        Some(switch)
    );
    assert_eq!(
        keys(Keyboard::Legacy, Mode::Normal, Action::JumpForward).as_deref(),
        Some("Tab, Ctrl+i")
    );
    assert_eq!(
        keys(Keyboard::Kitty, Mode::Normal, Action::SwitchPanel),
        Some(format!("{switch}, Tab"))
    );
    assert_eq!(
        keys(Keyboard::Kitty, Mode::Visual, Action::SwitchPanel),
        Some(format!("{switch}, Tab"))
    );
    assert_eq!(
        keys(Keyboard::Kitty, Mode::Normal, Action::JumpForward).as_deref(),
        Some("Ctrl+i")
    );
    // The pull-down menu shows Ctrl+w w either way.
    for keyboard in [Keyboard::Legacy, Keyboard::Kitty] {
        assert_eq!(
            Keymap::new(keyboard)
                .key(Context::Panel, Action::SwitchPanel)
                .as_deref(),
            Some("Ctrl+w w")
        );
    }
}

#[test]
fn tab_and_shift_tab_go_round_the_list_of_a_combo_box() {
    let list = (Mode::Normal, Context::ComboBox);
    assert_eq!(
        typed(list, &["tab", "ctrl-i", "backtab"]),
        actions(&[Action::NextField, Action::NextField, Action::PrevField])
    );
}

#[test]
fn space_in_the_list_of_a_combo_box_is_apart_from_enter_for_a_box_of_marks() {
    let list = (Mode::Normal, Context::ComboBox);
    assert_eq!(
        typed(list, &["enter", "space"]),
        actions(&[Action::Confirm, Action::Toggle])
    );
}

#[test]
fn the_list_of_completions_is_vims_pop_up_menu_and_passes_other_keys_to_the_field() {
    let list = (Mode::Insert, Context::Completion);
    assert_eq!(
        typed(list, &["tab", "ctrl-i"]),
        actions(&[Action::Complete; 2])
    );
    assert_eq!(
        typed(list, &["ctrl-n", "down"]),
        actions(&[Action::Down; 2])
    );
    assert_eq!(
        typed(list, &["backtab", "ctrl-p", "up"]),
        actions(&[Action::Up; 3])
    );
    assert_eq!(
        typed(list, &["left", "right"]),
        actions(&[Action::CompleteParent, Action::CompleteInto])
    );
    // Enter keeps what is in the field, which the list takes, and Esc puts back what was typed
    // as Ctrl+e does.
    assert_eq!(
        typed(list, &["ctrl-y", "enter", "ctrl-e", "esc"]),
        actions(&[
            Action::AcceptCompletion,
            Action::Confirm,
            Action::CancelCompletion,
            Action::CancelCompletion
        ])
    );
    // The path field's keys, which close the list; Ctrl+d lists the matches again.
    assert_eq!(
        typed(list, &["ctrl-c", "f10", "ctrl-d"]),
        actions(&[Action::Cancel, Action::Cancel, Action::ListCompletions])
    );
    // Over the command line, the list's keys, then the line's.
    let line = (Mode::Insert, Context::CommandCompletion);
    assert_eq!(
        typed(
            line,
            &["tab", "backtab", "ctrl-y", "enter", "ctrl-e", "esc"]
        ),
        actions(&[
            Action::Complete,
            Action::Up,
            Action::AcceptCompletion,
            Action::Confirm,
            Action::CancelCompletion,
            Action::CancelCompletion
        ])
    );
    // Shift+Tab completes as Tab, and Ctrl+d lists the matches, as Ctrl+Space does, in a path
    // field and on the command line.
    for place in [
        (Mode::Insert, Context::PathInput),
        (Mode::Insert, Context::CommandLine),
    ] {
        assert_eq!(
            typed(place, &["backtab", "ctrl-d", "ctrl-space"]),
            actions(&[
                Action::Complete,
                Action::ListCompletions,
                Action::ListCompletions
            ]),
            "{place:?}"
        );
    }
    assert_eq!(
        typed(line, &["ctrl-b", "ctrl-j", "f10"]),
        actions(&[Action::TextStart, Action::NewLine, Action::Abort])
    );
    assert_eq!(typed(line, &["x"]), inserts("x"));
}

#[test]
fn ctrl_slash_adds_alt_to_one_key_and_only_legacy_takes_ctrl_7_too() {
    for keyboard in [Keyboard::Legacy, Keyboard::Kitty] {
        let keymap = Keymap::new(keyboard);
        let mut state = KeyState::default();
        assert_eq!(
            feed(&keymap, &mut state, TYPING, &["ctrl-/", "shift-o", "/"]),
            [
                Typed::from(Resolved::Hotkey('O')),
                Typed::from(Resolved::Insert('/'))
            ]
        );
        assert_eq!(feed(&keymap, &mut state, TYPING, &["ctrl-7"]), []);
        assert_eq!(state.alt_pending(), keyboard == Keyboard::Legacy);
        assert_eq!(feed(&keymap, &mut state, TYPING, &["ctrl-7"]), []);
        let expected = match keyboard {
            Keyboard::Legacy => hotkeys("r"),
            Keyboard::Kitty => inserts("r"),
        };
        assert_eq!(feed(&keymap, &mut state, TYPING, &["r"]), expected);
    }
}

#[test]
fn ctrl_slash_waits_without_hints_or_a_deadline_and_esc_gives_up_the_command() {
    let keymap = Keymap::default();
    let mut state = KeyState::default();
    for cancel in ["esc", "ctrl-["] {
        feed(&keymap, &mut state, PANEL, &["ctrl-x", "2", "g", "ctrl-/"]);
        assert!(state.alt_pending());
        assert_eq!(state.deadline(), None);
        assert_eq!(keymap.hints_due(&state, Duration::ZERO), None);
        assert_eq!(feed(&keymap, &mut state, PANEL, &[cancel]), []);
        assert!(state.take_dropped());
        assert_eq!(
            feed(&keymap, &mut state, PANEL, &["j"]),
            actions(&[Action::Down])
        );
    }
    feed(&keymap, &mut state, PANEL, &["ctrl-/"]);
    assert_eq!(feed(&keymap, &mut state, TYPING, &["x"]), inserts("x"));
    assert!(!state.alt_pending(), "the field has the keys now");
}

#[test]
fn alt_and_a_key_stand_for_esc_and_the_key_in_insert_mode_and_the_panels() {
    let keymap = Keymap::default();
    let state = KeyState::default();
    let alt_j = KeyEvent::new(KeyCode::Char('j'), KeyModifiers::ALT);
    let plain = Some(KeyEvent::new(KeyCode::Char('j'), KeyModifiers::NONE));
    assert_eq!(keymap.alt_as_esc(&state, RENAMING, alt_j), plain);
    assert_eq!(keymap.alt_as_esc(&state, PANEL, alt_j), plain);
    assert_eq!(
        keymap.alt_as_esc(&state, (Mode::Insert, Context::CommandLine), alt_j),
        plain
    );
    assert_eq!(
        keymap.alt_as_esc(&state, (Mode::Insert, Context::QuickSearch), alt_j),
        plain
    );
    // In dialogs Alt and a letter are its hotkey, in every mode.
    for place in [
        (Mode::Normal, Context::Dialog),
        TYPING,
        SELECTING,
        (Mode::Insert, Context::PathInput),
        (Mode::Insert, Context::Completion),
        (Mode::Normal, Context::Find),
        (Mode::Insert, Context::FindInput),
    ] {
        assert_eq!(keymap.alt_as_esc(&state, place, alt_j), None, "{place:?}");
        let left = KeyEvent::new(KeyCode::Left, KeyModifiers::ALT);
        assert_eq!(keymap.alt_as_esc(&state, place, left), None, "{place:?}");
    }
    let alt_f1 = KeyEvent::new(KeyCode::F(1), KeyModifiers::ALT);
    let f1 = Some(KeyEvent::new(KeyCode::F(1), KeyModifiers::NONE));
    assert_eq!(keymap.alt_as_esc(&state, PANEL, alt_f1), f1);
    let bound = Keymap::of(&[(
        Mode::Normal,
        Context::Panel,
        Bound::Keys(&[(Action::Help, &["alt-f1"])]),
    )]);
    assert_eq!(bound.alt_as_esc(&state, PANEL, alt_f1), None, "bound");
    // Any key: an Esc and a quick Enter, Backspace, or arrow arrive with Alt too.
    for code in [
        KeyCode::Enter,
        KeyCode::Backspace,
        KeyCode::Left,
        KeyCode::Tab,
    ] {
        let alt = KeyEvent::new(code, KeyModifiers::ALT);
        let plain = Some(KeyEvent::new(code, KeyModifiers::NONE));
        assert_eq!(keymap.alt_as_esc(&state, RENAMING, alt), plain, "{code:?}");
    }
    let alt_esc = KeyEvent::new(KeyCode::Esc, KeyModifiers::ALT);
    assert_eq!(keymap.alt_as_esc(&state, RENAMING, alt_esc), None);
    let ctrl_alt_w = KeyEvent::new(
        KeyCode::Char('w'),
        KeyModifiers::ALT | KeyModifiers::CONTROL,
    );
    assert_eq!(
        keymap.alt_as_esc(&state, RENAMING, ctrl_alt_w),
        Some(KeyEvent::new(KeyCode::Char('w'), KeyModifiers::CONTROL))
    );
    assert_eq!(
        keymap.alt_as_esc(&state, VISUAL_PANEL, alt_j),
        plain,
        "Esc leaves Visual mode"
    );
    // With a command typed so far, the Esc gives it up, unless the key goes on with it.
    let mut pending = KeyState::default();
    feed(&keymap, &mut pending, PANEL, &["3"]);
    assert_eq!(keymap.alt_as_esc(&pending, PANEL, alt_j), plain);
    let keymap = Keymap::of(&[(
        Mode::Normal,
        Context::Panel,
        Bound::Keys(&[(Action::Home, &["g alt-j"])]),
    )]);
    let mut pending = KeyState::default();
    feed(&keymap, &mut pending, PANEL, &["g"]);
    assert_eq!(keymap.alt_as_esc(&pending, PANEL, alt_j), None);
}

fn hotkeys(text: &str) -> Vec<Typed> {
    text.chars()
        .map(|c| Typed::from(Resolved::Hotkey(c)))
        .collect()
}

#[test]
fn the_pull_down_menu_runs_letters_with_alt_and_moves_with_hjkl() {
    let menu = (Mode::Normal, Context::PullDown);
    assert_eq!(
        typed(menu, &["h", "j", "k", "l"]),
        actions(&[Action::Left, Action::Down, Action::Up, Action::Right])
    );
    assert_eq!(typed(menu, &["alt-c", "alt-2"]), hotkeys("c2"));
    assert_eq!(typed(menu, &["q"]), actions(&[Action::Cancel]));
    // A count goes with the letter, not with the key after it.
    assert_eq!(
        typed(menu, &["3", "alt-z", "j"]),
        [
            Typed::from(Resolved::Hotkey('z')),
            Typed::from(Resolved::Action(Action::Down))
        ]
    );
}

#[test]
fn dialogs_take_alt_and_a_letter_as_their_hotkeys_in_every_mode() {
    for place in [
        (Mode::Normal, Context::Dialog),
        (Mode::Normal, Context::ComboBox),
        (Mode::Normal, Context::Help),
        (Mode::Normal, Context::PullDown),
        FIELD,
        TYPING,
        SELECTING,
        (Mode::Insert, Context::PathInput),
        (Mode::Insert, Context::Completion),
        (Mode::Normal, Context::Find),
        (Mode::Insert, Context::FindInput),
    ] {
        assert_eq!(
            typed(place, &["alt-c", "alt-shift-o", "alt-1"]),
            hotkeys("cO1"),
            "{place:?}"
        );
        assert_eq!(typed(place, &["ctrl-/", "r"]), hotkeys("r"), "{place:?}");
    }
    // In a field, the letter alone is text.
    assert_eq!(typed(TYPING, &["c"]), inserts("c"));
    // The help's sections have letters too; its plain letters stay its keys.
    let help = (Mode::Normal, Context::Help);
    assert_eq!(typed(help, &["alt-v"]), hotkeys("v"));
    assert_eq!(typed(help, &["j"]), actions(&[Action::Down]));
}

#[test]
fn alt_and_a_digit_show_a_tab_in_the_panels_with_the_digit() {
    let digit = |c| Extra {
        char: Some(c),
        ..Extra::default()
    };
    for place in [PANEL, VISUAL_PANEL] {
        assert_eq!(typed(place, &["ctrl-/", "2"]), typed(place, &["alt-2"]));
        assert_eq!(
            typed(place, &["alt-2"]),
            with(Action::GoToTab, digit('2')),
            "{place:?}"
        );
        assert_eq!(typed(place, &["alt-9"]), with(Action::GoToTab, digit('9')));
        assert_eq!(typed(place, &["alt-0"]), actions(&[Action::LastTab]));
        // Bound, they no longer stand for Esc and the digit, nor does an Esc and a quick
        // digit.
        let keymap = Keymap::default();
        assert_eq!(
            keymap.alt_as_esc(&KeyState::default(), place, key("alt-2")),
            None
        );
    }
    assert_eq!(
        typed(PANEL, &["ctrl-x", "alt-3"]),
        with(
            Action::GoToTab,
            Extra {
                other: true,
                ..digit('3')
            }
        )
    );
    let help = Keymap::default().help(Mode::Normal, Context::Panel);
    let keys = |action| help.iter().find(|(bound, _)| *bound == action).cloned();
    assert_eq!(
        keys(Action::GoToTab),
        Some((Action::GoToTab, "Alt+1 … Alt+9".to_owned()))
    );
    assert_eq!(
        keys(Action::LastTab),
        Some((Action::LastTab, "Alt+0".to_owned()))
    );
}

#[test]
fn runs_of_keys_that_differ_by_a_digit_are_written_as_their_ends() {
    assert_eq!(shorten_runs("Alt+1, Alt+2, Alt+3"), "Alt+1 … Alt+3");
    assert_eq!(
        shorten_runs("g t, Alt+1, Alt+2, Alt+3, Alt+4, ] t"),
        "g t, Alt+1 … Alt+4, ] t"
    );
    assert_eq!(shorten_runs("Alt+1, Alt+2"), "Alt+1, Alt+2", "two stay");
    assert_eq!(shorten_runs("F9, F10, F11"), "F9, F10, F11");
    assert_eq!(shorten_runs("Alt+1, Ctrl+2, Alt+3"), "Alt+1, Ctrl+2, Alt+3");
    assert_eq!(shorten_runs("Alt+1, Alt+3, Alt+4"), "Alt+1, Alt+3, Alt+4");
    assert_eq!(shorten_runs("1, 2, 3, é"), "1, 2, 3, é");
}

/// `place` with a field of `kind` that searches in the focus.
fn searching((mode, context): (Mode, Context), kind: Kind) -> Place {
    Place {
        mode,
        context,
        search: Some(kind),
    }
}

#[test]
fn the_keys_after_ctrl_s_switch_the_field_with_the_focus_and_nothing_elsewhere() {
    let fields = [
        (Mode::Insert, Context::QuickSearch),
        (Mode::Insert, Context::LocationMenu),
        (Mode::Insert, Context::KeyHints),
        (Mode::Insert, Context::Help),
        (Mode::Insert, Context::DialogInput),
        (Mode::Normal, Context::DialogInput),
        (Mode::Insert, Context::FindInput),
        (Mode::Normal, Context::FindInput),
        (Mode::Insert, Context::Find),
        (Mode::Insert, Context::Completion),
        (Mode::Insert, Context::CommandCompletion),
    ];
    let keys = [
        (&["ctrl-s", "ctrl-s"][..], Action::SearchMode),
        (&["ctrl-s", "s"], Action::SearchMode),
        (&["ctrl-s", "p"], Action::SearchPlain),
        (&["ctrl-s", "f"], Action::SearchFzf),
        (&["ctrl-s", "r"], Action::SearchRegex),
        (&["ctrl-s", "ctrl-c"], Action::CaseMode),
        (&["ctrl-s", "c"], Action::CaseMode),
        (&["ctrl-s", "a"], Action::CaseSmart),
        (&["ctrl-s", "i"], Action::CaseIgnore),
        (&["ctrl-s", "m"], Action::CaseMatch),
    ];
    for place in fields {
        let field = searching(place, Kind::QUICK_SEARCH);
        for (keys, action) in keys {
            assert_eq!(typed(field, keys), actions(&[action]), "{place:?} {keys:?}");
            let switched = actions(&[action]);
            assert!(
                !typed(place, keys).ends_with(&switched),
                "{place:?}: no such field"
            );
        }
        assert_eq!(
            typed(field, &["ctrl-s"]),
            [],
            "{place:?}: waits for the next key"
        );
    }
    // A way the field has not does nothing, rather than type, and its key shows in no hints.
    let filter = searching(TYPING, Kind::FILTER);
    assert_eq!(
        typed(filter, &["ctrl-s", "g"]),
        actions(&[Action::SearchGlob])
    );
    let tree = searching((Mode::Insert, Context::FindInput), Kind::TREE);
    assert_eq!(
        typed(tree, &["ctrl-s", "r"]),
        actions(&[Action::SearchRegex])
    );
    let keymap = Keymap::default();
    let hints: Vec<Option<Action>> = keymap
        .hints(tree, &[KeyCombination::from(key("ctrl-s"))])
        .into_iter()
        .map(|hint| hint.action)
        .collect();
    assert!(hints.contains(&Some(Action::SearchRegex)), "{hints:?}");
    assert!(!hints.contains(&Some(Action::SearchFzf)), "{hints:?}");
    assert!(!hints.contains(&Some(Action::SearchGlob)), "{hints:?}");
    // The rows of a list, and the rest of the search of a tree, have no field in the focus.
    for place in [
        (Mode::Normal, Context::LocationMenu),
        (Mode::Normal, Context::Jump),
        (Mode::Normal, Context::Find),
    ] {
        assert_eq!(typed(place, &["ctrl-s", "ctrl-s"]), [], "{place:?}");
    }
    // The layer goes before the keys of where the field is, which keep theirs.
    assert_eq!(typed(tree, &["f3"]), actions(&[Action::View]));
    assert_eq!(typed(tree, &["x"]), inserts("x"), "characters are text");
}

#[test]
fn a_register_is_named_wherever_keys_are_commands() {
    // The name is never a command, as in vim: "x moves no files.
    assert_eq!(typed(PANEL, &["\"", "x"]), []);
    assert_eq!(typed(VISUAL_PANEL, &["\"", "d"]), []);
    assert_eq!(
        typed(PANEL, &["\"", "x", "j"]),
        with(
            Action::Down,
            Extra {
                register: Some('x'),
                ..Extra::default()
            }
        )
    );
    assert_eq!(typed((Mode::Normal, Context::Viewer), &["\"", "q"]), []);
    assert_eq!(typed(TYPING, &["\""]), inserts("\""), "text in Insert mode");
    assert_eq!(
        typed((Mode::Insert, Context::CommandLine), &["\""]),
        inserts("\"")
    );
}

#[test]
fn ctrl_k_after_a_sequence_lists_what_can_follow_it() {
    let keymap = Keymap::default();
    let mut state = KeyState::default();
    assert_eq!(
        feed(&keymap, &mut state, PANEL, &["g", "ctrl-k"]),
        actions(&[Action::KeyHints])
    );
    let hints = state.take_listed().expect("the hints of g");
    assert_eq!(hints.typed.as_deref(), Some("g"));
    assert_eq!(hints.prefix, parse_sequence("g").unwrap());
    assert_eq!(state.take_listed(), None, "taken once");
    assert!(!state.take_dropped());
    assert_eq!(state.showcmd(), "", "the list has the keys");
    assert_eq!(keymap.hints_of(&state, PANEL), None);
}

#[test]
fn the_command_line_is_vims() {
    let line = (Mode::Insert, Context::CommandLine);
    assert_eq!(typed(line, &["esc"]), actions(&[Action::Cancel]));
    assert_eq!(typed(line, &["ctrl-f"]), actions(&[Action::NormalMode]));
    assert_eq!(
        typed(line, &["ctrl-b", "ctrl-e", "ctrl-j", "ctrl-u", "ctrl-w"]),
        actions(&[
            Action::TextStart,
            Action::TextEnd,
            Action::NewLine,
            Action::DeleteToStart,
            Action::DeleteWord
        ])
    );
    assert_eq!(
        typed(line, &["ctrl-x", "ctrl-e"]),
        actions(&[Action::TextEnd])
    );
    let normal = (Mode::Normal, Context::CommandLine);
    assert_eq!(
        typed(normal, &["k", "w", "q", ":"]),
        actions(&[Action::Up, Action::WordForward, Action::CommandHistory])
    );
    assert_eq!(typed(normal, &["esc"]), actions(&[Action::Cancel]));
    let visual = (Mode::Visual, Context::CommandLine);
    assert_eq!(
        typed(visual, &["k", "j", "up", "down", "+"]),
        actions(&[
            Action::Up,
            Action::Down,
            Action::Up,
            Action::Down,
            Action::NextLine
        ])
    );
}

#[test]
fn minus_plus_and_underscore_go_to_lines_in_every_text_field() {
    let lines = [Action::PrevLine, Action::NextLine, Action::ThisLine];
    for place in [FIELD, SELECTING, (Mode::Normal, Context::Rename)] {
        assert_eq!(typed(place, &["-", "+", "_"]), actions(&lines), "{place:?}");
    }
    assert_eq!(typed(TYPING, &["-", "+", "_"]), inserts("-+_"));
    let counted = Extra {
        count: Some(3),
        ..Extra::default()
    };
    assert_eq!(typed(FIELD, &["3", "+"]), with(Action::NextLine, counted));
}

#[test]
fn quick_search_is_typed_as_vims_search() {
    let search = (Mode::Insert, Context::QuickSearch);
    assert_eq!(
        typed(search, &["enter", "esc", "ctrl-g", "ctrl-t", "backspace"]),
        actions(&[
            Action::Cancel,
            Action::Abort,
            Action::QuickSearch,
            Action::PrevMatch,
            Action::Backspace
        ])
    );
    assert_eq!(
        typed(search, &["down", "pageup", "j"]),
        [actions(&[Action::Down, Action::PageUp]), inserts("j")].concat(),
        "the arrows and the page keys end it, characters are text"
    );
    assert_eq!(
        typed(search, &["f5", "shift-f9"]),
        actions(&[Action::Copy, Action::PullDownLast]),
        "and its F-keys"
    );
    assert_eq!(
        typed(search, &["ctrl-o"]),
        [],
        "no Normal mode to go to once"
    );
    let filter = (Mode::Insert, Context::Workspaces);
    assert_eq!(typed(filter, &["ctrl-o"]), []);
    assert_eq!(
        typed(TYPING, &["ctrl-o"]),
        actions(&[Action::NormalOnce]),
        "a field has one"
    );
}

#[test]
fn the_f_keys_work_in_visual_mode_too() {
    let keymap = Keymap::default();
    assert_eq!(
        keymap.fkeys(Mode::Visual, Context::Panel),
        keymap.fkeys(Mode::Normal, Context::Panel)
    );
    assert_eq!(
        typed(VISUAL_PANEL, &["shift-f5", "shift-f6", "shift-f9"]),
        actions(&[Action::Duplicate, Action::Rename, Action::PullDownLast])
    );
}

#[test]
fn ctrl_x_goes_with_any_command_after_it_and_the_count_and_register_after_it() {
    let other = |count| Extra {
        count,
        other: true,
        ..Extra::default()
    };
    assert_eq!(
        typed(PANEL, &["ctrl-x", "g", "l"]),
        with(Action::LocationMenu, other(None))
    );
    assert_eq!(
        typed(PANEL, &["ctrl-x", "j"]),
        with(Action::Down, other(None))
    );
    assert_eq!(
        typed(PANEL, &["ctrl-x", "f5"]),
        with(Action::Copy, other(None))
    );
    assert_eq!(
        typed(PANEL, &["ctrl-x", "ctrl-w", "v"]),
        with(Action::OtherPanelSync, other(None))
    );
    assert_eq!(
        typed(PANEL, &["ctrl-x", "3", "g", "t"]),
        with(Action::NextTab, other(Some(3)))
    );
    assert_eq!(
        typed(PANEL, &["ctrl-x", "\"", "a", "o", "s"]),
        with(
            Action::SortBySize,
            Extra {
                register: Some('a'),
                other: true,
                ..Extra::default()
            }
        )
    );
    // Those typed before it go: they belong to the command, which comes after it.
    assert_eq!(
        typed(PANEL, &["2", "ctrl-x", "g", "t"]),
        with(Action::NextTab, other(None))
    );
    assert_eq!(
        typed(PANEL, &["\"", "a", "ctrl-x", "o", "s"]),
        with(Action::SortBySize, other(None))
    );
    let keymap = Keymap::default();
    let mut state = KeyState::default();
    feed(&keymap, &mut state, PANEL, &["2", "ctrl-x", "3", "g"]);
    assert_eq!(
        state.showcmd(),
        "^X3g",
        "as typed, without the count before it"
    );
}

#[test]
fn esc_and_ctrl_x_again_give_ctrl_x_up() {
    let keymap = Keymap::default();
    let mut state = KeyState::default();
    assert_eq!(feed(&keymap, &mut state, PANEL, &["ctrl-x", "esc"]), []);
    assert!(state.take_dropped());
    assert_eq!(state.showcmd(), "");
    assert_eq!(
        feed(&keymap, &mut state, PANEL, &["g", "l"]),
        actions(&[Action::LocationMenu])
    );
    // Again, the keys would come back where they are.
    assert_eq!(feed(&keymap, &mut state, PANEL, &["ctrl-x", "ctrl-x"]), []);
    assert!(state.take_dropped());
    assert_eq!(state.showcmd(), "");
    assert_eq!(
        feed(&keymap, &mut state, PANEL, &["j"]),
        actions(&[Action::Down])
    );
    // Nothing binds it but the panels in Normal mode: elsewhere it does nothing, and the key
    // after it is a key of its own.
    assert_eq!(
        typed(VISUAL_PANEL, &["ctrl-x", "j"]),
        actions(&[Action::Down])
    );
    assert_eq!(
        typed((Mode::Normal, Context::List), &["ctrl-x", "j"]),
        actions(&[Action::Down])
    );
}

#[test]
fn the_hints_after_ctrl_x_show_the_keys_of_the_panel() {
    let keymap = Keymap::default();
    let mut state = KeyState::default();
    let start = Instant::now();
    let delay = Duration::from_millis(500);
    assert_eq!(keymap.feed(&mut state, PANEL, key("ctrl-x"), start), []);
    assert_eq!(
        state.deadline(),
        None,
        "it waits for its command, as a register does"
    );
    assert_eq!(keymap.hints_due(&state, delay), Some(start + delay));
    keymap.show_hints(&mut state, PANEL);
    let hints = keymap.hints_of(&state, PANEL).unwrap();
    assert_eq!(hints.typed.as_deref(), Some("Ctrl+x"));
    assert_eq!(hints.rows, keymap.hints(PANEL, &[]), "every key");
    assert_eq!(keymap.feed(&mut state, PANEL, key("g"), start), []);
    let hints = keymap.hints_of(&state, PANEL).unwrap();
    assert_eq!(hints.typed.as_deref(), Some("Ctrl+x g"));
    assert!(
        hint_keys(&hints.rows).contains(&"g") && hint_keys(&hints.rows).contains(&"x"),
        "g g and g x, which the other panel's cursor takes: {:?}",
        hint_keys(&hints.rows)
    );
    assert_eq!(
        keymap.feed(&mut state, PANEL, key("z"), start),
        with(
            Action::Jump,
            Extra {
                other: true,
                ..Extra::default()
            }
        )
    );
    assert_eq!(keymap.hints_of(&state, PANEL), None, "done");
    assert_eq!(
        keymap
            .short_key(Context::Panel, Action::OtherPanel)
            .as_deref(),
        Some("^X")
    );
}

#[test]
fn a_count_before_a_register_and_one_after_it_multiply() {
    let keymap = Keymap::default();
    let mut state = KeyState::default();
    feed(&keymap, &mut state, FIELD, &["2", "\"", "a", "3"]);
    assert_eq!(state.showcmd(), "2\"a3", "as typed");
    assert_eq!(
        feed(&keymap, &mut state, FIELD, &["x"]),
        with(
            Action::DeleteChar,
            Extra {
                count: Some(6),
                register: Some('a'),
                outer: Some(2),
                ..Extra::default()
            }
        )
    );
}

#[test]
fn a_command_given_up_says_so_for_the_app_to_give_up_its_part() {
    let keymap = Keymap::default();
    let mut state = KeyState::default();
    let give_up = |state: &mut KeyState, keys: &[&str]| {
        let typed = feed(&keymap, state, FIELD, keys);
        (typed, state.take_dropped())
    };
    assert!(!give_up(&mut state, &["d"]).1, "an operator resolves");
    assert_eq!(give_up(&mut state, &["f", "esc"]), (vec![], true));
    assert_eq!(give_up(&mut state, &["2", "esc"]), (vec![], true));
    assert_eq!(
        give_up(&mut state, &["f", "left"]),
        (vec![], true),
        "no character"
    );
    assert_eq!(
        give_up(&mut state, &["z"]),
        (vec![], true),
        "a key that does nothing"
    );
    assert!(!give_up(&mut state, &["esc"]).1, "Esc alone is a key");
    assert!(!state.take_dropped(), "once");
}

#[test]
fn marks_by_pattern_are_under_g_and_mcs_own_keys_are_gone() {
    assert_eq!(typed(PANEL, &["g", "+"]), actions(&[Action::Select]));
    assert_eq!(typed(PANEL, &["g", "-"]), actions(&[Action::Unselect]));
    assert_eq!(typed(PANEL, &["g", "*"]), actions(&[Action::InvertMarks]));
    for key in ["+", "-", "*", "shift-j"] {
        assert_eq!(typed(PANEL, &[key]), [], "{key}");
    }
    // The one exception: Shift+Up and Shift+Down mark, as in mc and Far, so that `K` shows
    // whole names.
    assert_eq!(typed(PANEL, &["shift-down"]), actions(&[Action::Mark]));
    assert_eq!(typed(PANEL, &["shift-up"]), actions(&[Action::MarkUp]));
    assert_eq!(typed(PANEL, &["shift-k"]), actions(&[Action::ShowFull]));
    // As vim's Ctrl+g; in Visual mode vim's switches to Select mode, which there is not.
    assert_eq!(typed(PANEL, &["ctrl-g"]), actions(&[Action::PanelInfo]));
    assert_eq!(typed(VISUAL_PANEL, &["ctrl-g"]), []);
    // The lists always show their row under the cursor whole.
    for context in [
        Context::LocationMenu,
        Context::TabMenu,
        Context::Jump,
        Context::Workspaces,
        Context::CommandHistory,
        Context::KeyHints,
    ] {
        assert_eq!(
            typed((Mode::Normal, context), &["shift-k"]),
            [],
            "{context:?}"
        );
    }
}

#[test]
fn the_workspaces_window_saves_renames_and_deletes_with_its_f_keys_while_filtering_too() {
    let list = (Mode::Normal, Context::Workspaces);
    for (keys, action) in [
        (&["a"][..], Action::SaveWorkspace),
        (&["f7"], Action::SaveWorkspace),
        (&["shift-w"], Action::ReplaceWorkspace),
        (&["f2"], Action::ReplaceWorkspace),
        (&["r"], Action::Move),
        (&["f6"], Action::Move),
        (&["d", "d"], Action::Delete),
        (&["f8"], Action::Delete),
    ] {
        assert_eq!(typed(list, keys), actions(&[action]), "{keys:?}");
    }
    let filter = (Mode::Insert, Context::Workspaces);
    for (key, action) in [
        ("f7", Action::SaveWorkspace),
        ("f2", Action::ReplaceWorkspace),
        ("f6", Action::Move),
        ("f8", Action::Delete),
    ] {
        assert_eq!(typed(filter, &[key]), actions(&[action]), "{key}");
    }
    assert_eq!(typed(filter, &["a", "shift-w"]), inserts("aW"), "text");
}

#[test]
fn z_scrolls_sideways_as_in_vim() {
    for (keys, action) in [
        (&["z", "h"], Action::ScrollLeft),
        (&["z", "left"], Action::ScrollLeft),
        (&["z", "l"], Action::ScrollRight),
        (&["z", "right"], Action::ScrollRight),
        (&["z", "shift-h"], Action::ScrollHalfLeft),
        (&["z", "shift-l"], Action::ScrollHalfRight),
        (&["z", "s"], Action::ScrollStart),
        (&["z", "e"], Action::ScrollEnd),
    ] {
        for place in [PANEL, (Mode::Normal, Context::Viewer)] {
            assert_eq!(typed(place, keys), actions(&[action]), "{keys:?} {place:?}");
        }
    }
}

#[test]
fn the_viewer_edits_opens_reads_again_goes_to_other_files_and_follows() {
    let viewer = (Mode::Normal, Context::Viewer);
    for (keys, action) in [
        (&["g", "shift-s"][..], Action::ToggleRaw),
        (&["f6"], Action::ToggleRaw),
        (&["e"], Action::Edit),
        (&["f4"], Action::Edit),
        (&["g", "x"], Action::SystemOpen),
        (&["shift-r"], Action::Reload),
        (&["]", "f"], Action::NextFile),
        (&["[", "f"], Action::PrevFile),
        (&["shift-f"], Action::Follow),
    ] {
        assert_eq!(typed(viewer, keys), actions(&[action]), "{keys:?}");
    }
    let keymap = Keymap::default();
    let mut fkeys = [None; 10];
    fkeys[0] = Some(Action::Help);
    fkeys[1] = Some(Action::ToggleWrap);
    fkeys[2] = Some(Action::Quit);
    fkeys[3] = Some(Action::Edit);
    fkeys[5] = Some(Action::ToggleRaw);
    fkeys[7] = Some(Action::ToggleSplit);
    fkeys[9] = Some(Action::Quit);
    assert_eq!(keymap.fkeys(Mode::Normal, Context::Viewer), fkeys);
}

#[test]
fn a_key_that_cannot_go_on_with_a_sequence_gives_it_up_in_normal_and_visual_mode() {
    // As vim beeps at `g y` and Ctrl+w and a key that names no window, neither runs.
    for keys in [
        &["g", "y"][..],
        &["ctrl-w", "e"],
        &["ctrl-w", "ctrl-h"],
        &["3", "g", "y"],
    ] {
        assert_eq!(typed(PANEL, keys), [], "{keys:?}");
    }
    assert_eq!(typed(VISUAL_PANEL, &["ctrl-w", "x"]), [], "no Move");
    assert_eq!(typed(FIELD, &["g", "u"]), [], "no undo");
    // The next key is a command of its own, as `j` after vim's `g3`.
    assert_eq!(typed(PANEL, &["g", "y", "j"]), actions(&[Action::Down]));
    assert_eq!(typed(PANEL, &["g", "3", "j"]), actions(&[Action::Down]));
    // A sequence that does something alone does it, and the key goes on as its own, as a
    // mapping of vim's that starts a longer one.
    let keymap = Keymap::of(&[(
        Mode::Normal,
        Context::Panel,
        Bound::Keys(&[(Action::Home, &["g"]), (Action::End, &["g g"])]),
    )]);
    assert_eq!(
        feed(&keymap, &mut KeyState::default(), PANEL, &["g", "j"]),
        actions(&[Action::Home])
    );
    // And in Insert mode, a character that cannot go on with a sequence is text.
    let keymap = Keymap::of(&[(
        Mode::Insert,
        Context::Input,
        Bound::Keys(&[(Action::DeleteWord, &["ctrl-x ctrl-w"])]),
    )]);
    let mut state = KeyState::default();
    assert_eq!(
        feed(&keymap, &mut state, TYPING, &["ctrl-x", "a"]),
        inserts("a")
    );
}

#[test]
fn a_bound_prefix_that_times_out_under_the_hints_closes_them() {
    let keymap = Keymap::of(&[(
        Mode::Normal,
        Context::Panel,
        Bound::Keys(&[(Action::Home, &["g"]), (Action::End, &["g g"])]),
    )]);
    let mut state = KeyState::default();
    let start = Instant::now();
    keymap.show_hints(&mut state, PANEL);
    assert_eq!(keymap.feed(&mut state, PANEL, key("g"), start), []);
    assert_eq!(
        keymap.expire(&mut state, start + SEQUENCE_TIMEOUT),
        actions(&[Action::Home])
    );
    assert_eq!(keymap.hints_of(&state, PANEL), None);
}

#[test]
fn the_user_screen_goes_back_with_g_lt_enter_q_esc_and_ctrl_c() {
    let screen = (Mode::Normal, Context::UserScreen);
    for keys in [&["g", "<"][..], &["enter"], &["q"], &["esc"]] {
        assert_eq!(typed(screen, keys), actions(&[Action::Cancel]), "{keys:?}");
    }
    assert_eq!(typed(screen, &["ctrl-c"]), actions(&[Action::Cancel]));
    assert_eq!(typed(screen, &["ctrl-o"]), []);
    assert_eq!(typed(screen, &["ctrl-l"]), [], "nothing global");
}

#[test]
fn global_keys_work_in_every_mode() {
    let keymap = Keymap::default();
    for &context in Context::ALL {
        if matches!(context, Context::Global | Context::UserScreen) {
            continue;
        }
        for &mode in Mode::ALL {
            let mut state = KeyState::default();
            assert_eq!(
                feed(
                    &keymap,
                    &mut state,
                    (mode, context),
                    &["ctrl-k", "ctrl-l", "ctrl-\\", "ctrl-4"]
                ),
                actions(&[
                    Action::KeyHints,
                    Action::Redraw,
                    Action::ViewLog,
                    Action::ViewLog
                ]),
                "{mode:?} {context:?}"
            );
        }
    }
    assert_eq!(typed(PANEL, &["g", "<"]), actions(&[Action::UserScreen]));
    assert_eq!(typed(TYPING, &["g", "<"]), inserts("g<"));
}

#[test]
fn f_keys_are_mcs() {
    let keymap = Keymap::default();
    let mut panel = [None; 10];
    panel[0] = Some(Action::Help);
    panel[2] = Some(Action::View);
    panel[3] = Some(Action::Edit);
    panel[4] = Some(Action::Copy);
    panel[5] = Some(Action::Move);
    panel[6] = Some(Action::Mkdir);
    panel[7] = Some(Action::Delete);
    panel[8] = Some(Action::PullDown);
    panel[9] = Some(Action::Quit);
    assert_eq!(keymap.fkeys(Mode::Normal, Context::Panel), panel);
    assert_eq!(keymap.fkeys(Mode::Insert, Context::QuickSearch), panel);
    let mut dialog = [None; 10];
    dialog[9] = Some(Action::Cancel);
    assert_eq!(keymap.fkeys(Mode::Normal, Context::Dialog), dialog);
    assert_eq!(keymap.fkeys(Mode::Insert, Context::DialogInput), dialog);
    assert_eq!(
        typed(PANEL, &["shift-f5", "shift-f6", "shift-f9"]),
        actions(&[Action::Duplicate, Action::Rename, Action::PullDownLast])
    );
    let search = (Mode::Insert, Context::QuickSearch);
    assert_eq!(
        typed(search, &["shift-f5", "shift-f6"]),
        actions(&[Action::Duplicate, Action::Rename])
    );
}

#[test]
fn y_p_copies_the_entry_under_the_cursor_beside_it_as_vims_y_y_p() {
    assert_eq!(typed(PANEL, &["y", "p"]), actions(&[Action::Duplicate]));
    assert_eq!(typed(PANEL, &["y", "y"]), actions(&[Action::Copy]));
    assert_eq!(typed(VISUAL_PANEL, &["y"]), actions(&[Action::Copy]));
}

#[test]
fn f_in_a_panel_offers_only_commands_for_the_selection_in_visual_mode() {
    for (key, action) in [
        ("t", Action::FollowSymlink),
        ("g", Action::View),
        ("e", Action::Edit),
        ("p", Action::Duplicate),
        ("r", Action::Rename),
        ("shift-a", Action::Mkdir),
        ("c", Action::Diff),
    ] {
        assert_eq!(typed(PANEL, &["f", key]), actions(&[action]), "f {key}");
        assert_eq!(typed(VISUAL_PANEL, &["f", key]), [], "Visual f {key}");
    }
    for panel in [PANEL, VISUAL_PANEL] {
        for (key, action) in [
            ("o", Action::SystemOpen),
            ("y", Action::Copy),
            ("x", Action::Move),
            ("shift-d", Action::Delete),
            ("shift-e", Action::Attributes),
        ] {
            assert_eq!(
                typed(panel, &["f", key]),
                actions(&[action]),
                "{panel:?} f {key}"
            );
        }
        assert_eq!(typed(panel, &["f", "a"]), []);
        assert_eq!(typed(panel, &["f", "d"]), []);
    }
}

#[test]
fn the_preset_binds_each_key_once_and_every_action() {
    for (mode, context, bound) in preset::PRESET {
        let mut seen: Vec<Sequence> = Vec::new();
        for (_, keys) in bound.keys() {
            for keys in *keys {
                let sequence = parse_sequence(keys).unwrap_or_else(|| panic!("`{keys}`"));
                assert!(
                    !seen.contains(&sequence),
                    "{mode:?} {context:?}: `{keys}` twice"
                );
                seen.push(sequence);
            }
        }
        // A prefix binds nothing itself, or keys would wait for what follows it.
        for sequence in &seen {
            for len in 1..sequence.len() {
                assert!(
                    !seen.contains(&sequence[..len].to_vec()),
                    "{mode:?} {context:?}: {} starts a longer sequence",
                    describe(&sequence[..len])
                );
            }
        }
    }
    let bound: Vec<Action> = preset::PRESET
        .iter()
        .flat_map(|(_, _, bound)| bound.keys().map(|(action, _)| *action))
        .collect();
    for action in Action::ALL {
        assert!(bound.contains(action), "{action:?} is not bound");
    }
}

#[test]
fn the_preset_has_each_mode_and_context_once_and_global_keys_in_normal_mode() {
    let mut seen: Vec<(Mode, Context)> = Vec::new();
    for (mode, context, bound) in preset::PRESET {
        assert!(
            !seen.contains(&(*mode, *context)),
            "{mode:?} {context:?} twice"
        );
        seen.push((*mode, *context));
        if *context == Context::Global {
            assert_eq!(*mode, Mode::Normal, "Global is the same in every mode");
        }
        // In Insert mode a character is text unless the context itself binds it, so a context
        // that others fall back to would bind it in vain.
        if *mode == Mode::Insert && matches!(context, Context::Input | Context::List) {
            for (action, keys) in bound.keys() {
                for keys in *keys {
                    let first = parse_sequence(keys).unwrap()[0];
                    assert!(!is_character(first), "{action:?}: `{keys}` would be text");
                }
            }
        }
    }
}

#[test]
fn a_context_has_each_action_once_and_each_group_once() {
    for (mode, context, bound) in preset::PRESET {
        let mut actions: Vec<Action> = Vec::new();
        for (action, _) in bound.keys() {
            assert!(
                !actions.contains(action),
                "{mode:?} {context:?}: {action:?} twice"
            );
            actions.push(*action);
        }
        let mut groups: Vec<Group> = Vec::new();
        for (group, keys) in bound.parts() {
            let Some(group) = group else { continue };
            assert!(
                !groups.contains(&group),
                "{mode:?} {context:?}: {group:?} twice"
            );
            assert!(!keys.is_empty(), "{mode:?} {context:?}: {group:?} is empty");
            groups.push(group);
        }
    }
}

#[test]
fn the_groups_of_a_context_list_its_actions_in_order() {
    let keymap = Keymap::default();
    assert_eq!(
        keymap.group(Mode::Normal, Context::Panel, Action::Down),
        Some(Group::Navigation)
    );
    assert_eq!(
        keymap.group(Mode::Normal, Context::Panel, Action::InvertMarks),
        Some(Group::Marks)
    );
    assert_eq!(
        keymap.group(Mode::Visual, Context::Panel, Action::Copy),
        Some(Group::Files)
    );
    assert_eq!(
        keymap.group(Mode::Normal, Context::Viewer, Action::Follow),
        Some(Group::Files)
    );
    assert_eq!(
        keymap.group(Mode::Normal, Context::Dialog, Action::Up),
        None
    );
    assert_eq!(
        keymap.group(Mode::Normal, Context::Panel, Action::Confirm),
        None,
        "not bound there"
    );
    // The help lists the actions of a group together, the groups in the order of the preset.
    let groups: Vec<Group> = keymap
        .help(Mode::Normal, Context::Panel)
        .into_iter()
        .filter_map(|(action, _)| keymap.group(Mode::Normal, Context::Panel, action))
        .fold(Vec::new(), |mut groups, group| {
            if groups.last() != Some(&group) {
                groups.push(group);
            }
            groups
        });
    assert_eq!(
        groups,
        [
            Group::Navigation,
            Group::Panels,
            Group::Tabs,
            Group::Workspaces,
            Group::Options,
            Group::Marks,
            Group::Names,
            Group::Search,
            Group::CommandLine,
            Group::GoTo,
            Group::Files,
            Group::Other,
        ]
    );
}

#[test]
fn describes_keys_as_the_docs_write_them() {
    let described = |keys: &str| describe(&parse_sequence(keys).unwrap());
    for (keys, text) in [
        ("ctrl-r", "Ctrl+r"),
        ("alt-shift-w", "Alt+W"),
        ("shift-g", "G"),
        ("shift-z shift-z", "Z Z"),
        ("ctrl-w h", "Ctrl+w h"),
        ("shift-f6", "Shift+F6"),
        ("shift-down", "Shift+Down"),
        ("backtab", "Shift+Tab"),
        ("pageup", "PgUp"),
        ("pagedown", "PgDn"),
        ("space", "Space"),
        ("alt-.", "Alt+."),
        ("alt-+", "Alt++"),
        ("\"", "\""),
        ("ctrl-f3", "Ctrl+F3"),
        ("ctrl-\\", "Ctrl+\\"),
    ] {
        assert_eq!(described(keys), text, "{keys}");
    }
    let typed = KeyCombination::from(KeyEvent::new(KeyCode::Char('*'), KeyModifiers::SHIFT));
    assert_eq!(describe(&[typed]), "*", "a symbol as it is typed");
    let short = |keys: &str| short_key(parse_sequence(keys).unwrap()[0]);
    assert_eq!(short("ctrl-w"), "^W");
    assert_eq!(short("shift-g"), "G");
    assert_eq!(short("\""), "\"");
}

#[test]
fn shifted_letters_match_their_bindings() {
    assert_eq!(
        KeyCombination::from(KeyEvent::new(KeyCode::Char('A'), KeyModifiers::SHIFT)),
        parse_sequence("shift-a").unwrap()[0]
    );
    assert_eq!(
        typed(PANEL, &["shift-g"]),
        actions(&[Action::End]),
        "G as the terminal sends it"
    );
}

#[test]
fn key_names_the_first_sequence_that_does_the_action() {
    let keymap = Keymap::default();
    assert_eq!(
        keymap.key(Context::Panel, Action::FollowSymlink).as_deref(),
        Some("g s")
    );
    assert_eq!(
        keymap.key(Context::Panel, Action::View).as_deref(),
        Some("g f")
    );
    assert_eq!(
        keymap.key(Context::Panel, Action::Shell).as_deref(),
        Some("i")
    );
    assert_eq!(
        keymap.key(Context::Panel, Action::NextTab).as_deref(),
        Some("g t")
    );
    assert_eq!(
        keymap.key(Context::Panel, Action::Redraw).as_deref(),
        Some("Ctrl+l")
    );
    assert_eq!(
        keymap.key(Context::Panel, Action::Reload).as_deref(),
        Some("R")
    );
}

#[test]
fn a_new_mode_or_context_forgets_a_pending_command() {
    let keymap = Keymap::default();
    let mut state = KeyState::default();
    feed(&keymap, &mut state, PANEL, &["3", "g"]);
    assert_eq!(feed(&keymap, &mut state, VISUAL_PANEL, &["g"]), []);
    assert_eq!(
        feed(&keymap, &mut state, VISUAL_PANEL, &["g"]),
        actions(&[Action::Home]),
        "without the count"
    );
}

fn hint_keys(hints: &[Hint]) -> Vec<&str> {
    hints.iter().map(|hint| hint.keys.as_str()).collect()
}

#[test]
fn hints_list_the_keys_that_can_follow_in_the_order_of_the_preset() {
    let keymap = Keymap::default();
    let ctrl_w = parse_sequence("ctrl-w").unwrap();
    assert_eq!(
        hint_keys(&keymap.hints(PANEL, &ctrl_w)),
        ["w, Ctrl+w, p", "h", "l", "x, r", "f", "v"]
    );
    let t = parse_sequence("t").unwrap();
    let hints = keymap.hints(PANEL, &t);
    assert_eq!(hint_keys(&hints), ["n", "c", "t", "T", "/", "w", "W"]);
    assert_eq!(
        hints[0],
        Hint {
            keys: "n".to_owned(),
            action: Some(Action::NewTab),
            more: 0
        }
    );
    let every = keymap.hints(PANEL, &[]);
    let hint = |keys: &str| every.iter().find(|hint| hint.keys == keys).cloned();
    assert_eq!(hint("Ctrl+w").map(|hint| hint.more), Some(9));
    assert_eq!(
        hint("] t"),
        Some(Hint {
            keys: "] t".to_owned(),
            action: Some(Action::NextTab),
            more: 0
        }),
        "a key that starts one sequence alone shows it whole"
    );
    assert_eq!(
        hint("Z Z, F10").map(|hint| hint.action),
        Some(Some(Action::Quit)),
        "with the keys that do the same"
    );
    assert!(hint("Z").is_none());
    assert!(
        every.iter().all(|hint| !hint.keys.contains("Esc")),
        "Esc closes the hints"
    );
    // In Insert mode, characters are text: the hints leave them out.
    let search = keymap.hints((Mode::Insert, Context::QuickSearch), &[]);
    assert!(hint_keys(&search).iter().all(|keys| keys.len() > 1));
    assert!(hint_keys(&search).contains(&"Ctrl+g"));
}

#[test]
fn hints_show_the_one_sequence_of_a_key_whole_unless_the_key_does_something() {
    let keymap = Keymap::of(&[(
        Mode::Normal,
        Context::Panel,
        Bound::Keys(&[
            (Action::Home, &["g"]),
            (Action::End, &["g g"]),
            (Action::Quit, &["z a b", "f10"]),
        ]),
    )]);
    assert_eq!(
        keymap.hints(PANEL, &[]),
        [
            Hint {
                keys: "g".to_owned(),
                action: Some(Action::Home),
                more: 1
            },
            Hint {
                keys: "z a b, F10".to_owned(),
                action: Some(Action::Quit),
                more: 0
            }
        ]
    );
    assert_eq!(
        hint_keys(&keymap.hints(PANEL, &parse_sequence("z").unwrap())),
        ["a b"]
    );
}

#[test]
fn hints_wait_for_the_next_key_which_runs_as_it_would_have() {
    let keymap = Keymap::default();
    let mut state = KeyState::default();
    let start = Instant::now();
    let delay = Duration::from_millis(500);
    assert_eq!(keymap.hints_due(&state, delay), None);
    assert_eq!(keymap.feed(&mut state, PANEL, key("t"), start), []);
    assert_eq!(keymap.hints_due(&state, delay), Some(start + delay));
    assert_eq!(keymap.hints_of(&state, PANEL), None, "not yet");
    keymap.show_hints(&mut state, PANEL);
    assert_eq!(state.deadline(), None, "no timeout while they show");
    assert_eq!(keymap.hints_due(&state, delay), None, "they show");
    let hints = keymap.hints_of(&state, PANEL).unwrap();
    assert_eq!(hints.typed.as_deref(), Some("t"));
    assert_eq!(keymap.hints_of(&state, VISUAL_PANEL), None);
    assert_eq!(
        keymap.feed(&mut state, PANEL, key("n"), start),
        actions(&[Action::NewTab])
    );
    assert_eq!(keymap.hints_of(&state, PANEL), None, "done");
}

#[test]
fn a_sequence_after_which_nothing_works_times_out_without_hints() {
    let keymap = Keymap::default();
    let mut state = KeyState::default();
    let start = Instant::now();
    let fd = searching((Mode::Insert, Context::FindInput), Kind::FILES_FD);
    assert_eq!(keymap.feed(&mut state, fd, key("ctrl-s"), start), []);
    assert_eq!(keymap.hints(fd, &[KeyCombination::from(key("ctrl-s"))]), []);
    assert_eq!(keymap.hints_due(&state, Duration::from_millis(500)), None);
    assert_eq!(state.deadline(), Some(start + SEQUENCE_TIMEOUT));
}

#[test]
fn esc_closes_the_hints_and_backspace_takes_back_a_key() {
    let keymap = Keymap::default();
    let mut state = KeyState::default();
    let now = Instant::now();
    keymap.show_hints(&mut state, PANEL);
    let every_key = keymap.hints_of(&state, PANEL).unwrap();
    assert_eq!(every_key.typed, None);
    assert_eq!(keymap.feed(&mut state, PANEL, key("ctrl-w"), now), []);
    assert_eq!(state.deadline(), None, "the hints show at once");
    assert_eq!(
        keymap.hints_of(&state, PANEL).unwrap().typed,
        Some("Ctrl+w".to_owned())
    );
    assert_eq!(keymap.feed(&mut state, PANEL, key("backspace"), now), []);
    assert_eq!(keymap.hints_of(&state, PANEL), Some(every_key));
    assert_eq!(
        keymap.feed(&mut state, PANEL, key("esc"), now),
        [],
        "no Cancel"
    );
    assert_eq!(keymap.hints_of(&state, PANEL), None);
    // A key that does something closes them too.
    keymap.show_hints(&mut state, PANEL);
    assert_eq!(
        keymap.feed(&mut state, PANEL, key("f10"), now),
        actions(&[Action::Quit])
    );
    assert_eq!(keymap.hints_of(&state, PANEL), None);
    // Backspace with nothing typed closes them, and does nothing in the panel.
    keymap.show_hints(&mut state, PANEL);
    assert_eq!(keymap.feed(&mut state, PANEL, key("backspace"), now), []);
    assert_eq!(keymap.hints_of(&state, PANEL), None);
}

#[test]
fn ctrl_k_lists_the_keys_with_the_count_the_register_and_ctrl_x() {
    let keymap = Keymap::default();
    let mut state = KeyState::default();
    // Every key, with nothing typed.
    assert_eq!(
        feed(&keymap, &mut state, PANEL, &["ctrl-k"]),
        actions(&[Action::KeyHints])
    );
    let every_key = state.take_listed().unwrap();
    assert_eq!(every_key.typed, None);
    assert_eq!(Some(every_key), keymap.every_key(PANEL));
    // After a count, which goes with it, for the command run from the list.
    assert_eq!(
        feed(&keymap, &mut state, PANEL, &["3", "ctrl-k"]),
        with(
            Action::KeyHints,
            Extra {
                count: Some(3),
                ..Extra::default()
            }
        )
    );
    assert_eq!(state.showcmd(), "");
    assert_eq!(state.take_listed(), keymap.every_key(PANEL), "every key");
    assert_eq!(
        feed(&keymap, &mut state, FIELD, &["\"", "a", "ctrl-k"]),
        with(
            Action::KeyHints,
            Extra {
                register: Some('a'),
                ..Extra::default()
            }
        )
    );
    assert_eq!(state.take_listed().unwrap().place, FIELD.into());
    // After Ctrl+x, which the list names.
    assert_eq!(
        feed(&keymap, &mut state, PANEL, &["ctrl-x", "ctrl-k"]),
        with(
            Action::KeyHints,
            Extra {
                other: true,
                ..Extra::default()
            }
        )
    );
    assert_eq!(
        state.take_listed().unwrap().typed.as_deref(),
        Some("Ctrl+x")
    );
    // While the hints show, after the first key of a sequence, which the list keeps.
    assert_eq!(feed(&keymap, &mut state, PANEL, &["ctrl-w"]), []);
    keymap.show_hints(&mut state, PANEL);
    assert_eq!(
        feed(&keymap, &mut state, PANEL, &["ctrl-k"]),
        actions(&[Action::KeyHints])
    );
    assert_eq!(
        state.take_listed().unwrap().prefix,
        parse_sequence("ctrl-w").unwrap()
    );
    assert_eq!(state.showcmd(), "");
    assert_eq!(keymap.hints_of(&state, PANEL), None, "they close");
}

#[test]
fn sequences_list_every_command_whole_after_the_keys_typed() {
    let keymap = Keymap::default();
    let listed_keys =
        |rows: &[Listed]| -> Vec<String> { rows.iter().map(|row| row.keys.clone()).collect() };
    let ctrl_w = parse_sequence("ctrl-w").unwrap();
    let panels = keymap.sequences(PANEL, &ctrl_w);
    assert_eq!(
        listed_keys(&panels),
        [
            "Ctrl+w w, Ctrl+w Ctrl+w, Ctrl+w p",
            "Ctrl+w h",
            "Ctrl+w l",
            "Ctrl+w x, Ctrl+w r",
            "Ctrl+w f",
            "Ctrl+w v",
        ]
    );
    assert!(
        panels
            .iter()
            .all(|row| row.heading == Heading::Group(Group::Panels))
    );
    let every = keymap.sequences(PANEL, &[]);
    let row = |action| every.iter().find(|row| row.action == action);
    assert_eq!(
        row(Action::Home).map(|row| row.keys.as_str()),
        Some("g g, Home")
    );
    assert_eq!(
        row(Action::KeyHints).map(|row| row.heading),
        Some(Heading::Context(Context::Global)),
        "the global keys too, under their context"
    );
    assert!(
        every.iter().all(|row| !row.keys.starts_with("Esc")),
        "Esc closes the list"
    );
    // The rows of a heading come together.
    let mut headings: Vec<Heading> = Vec::new();
    for row in &every {
        if headings.last() != Some(&row.heading) {
            assert!(!headings.contains(&row.heading), "{:?} apart", row.heading);
            headings.push(row.heading);
        }
    }
    assert_eq!(headings.first(), Some(&Heading::Group(Group::Navigation)));
    assert_eq!(headings.last(), Some(&Heading::Context(Context::Global)));
    let search = keymap.sequences((Mode::Insert, Context::QuickSearch), &[]);
    assert!(listed_keys(&search).iter().all(|keys| keys.len() > 1));
    assert!(
        search
            .iter()
            .any(|row| row.heading == Heading::Group(Group::Motions)),
        "the keys of the text field, in their groups"
    );
}

#[test]
fn the_help_lists_the_keys_a_context_binds_in_a_mode() {
    let keymap = Keymap::default();
    let typing = keymap.help(Mode::Insert, Context::Input);
    assert!(typing.contains(&(Action::NormalMode, "Esc, Ctrl+[".to_owned())));
    assert!(typing.contains(&(Action::DeleteWord, "Ctrl+w".to_owned())));
    let normal = keymap.help(Mode::Normal, Context::Rename);
    assert_eq!(
        normal,
        [
            (Action::Confirm, "Enter, Ctrl+m".to_owned()),
            (Action::Cancel, "Esc, Ctrl+[, Ctrl+c".to_owned())
        ]
    );
    let fields = keymap.help(Mode::Normal, Context::Input);
    assert!(fields.contains(&(Action::WordForward, "w, Shift+Right".to_owned())));
    // As vim's Ctrl+Right, a WORD.
    assert!(fields.contains(&(Action::BigWordForward, "W, Ctrl+Right".to_owned())));
    // Keys that a context binds but its chain takes before them are left out.
    let filter = keymap.help(Mode::Insert, Context::List);
    assert!(filter.contains(&(Action::Up, "Up, Ctrl+p".to_owned())));
}

#[test]
fn alt_and_a_shifted_symbol_match_as_the_kitty_protocol_reports_alternate_keys() {
    // With alternate keys reported, crossterm gives the symbol typed and drops the Shift.
    let keymap = Keymap::of(&[(
        Mode::Normal,
        Context::Panel,
        Bound::Keys(&[
            (Action::KeyHints, &["alt-/"]),
            (Action::SaveWorkspace, &["alt-shift-w"]),
        ]),
    )]);
    let mut state = KeyState::default();
    let now = Instant::now();
    let alt = KeyEvent::new(KeyCode::Char('/'), KeyModifiers::ALT);
    assert_eq!(
        keymap.feed(&mut state, PANEL, alt, now),
        actions(&[Action::KeyHints])
    );
    let upper = KeyEvent::new(KeyCode::Char('W'), KeyModifiers::ALT);
    assert_eq!(
        keymap.feed(&mut KeyState::default(), PANEL, upper, now),
        actions(&[Action::SaveWorkspace]),
        "Shift comes back"
    );
}

#[test]
fn rejects_invalid_sequences() {
    assert_eq!(parse_sequence(""), None);
    assert_eq!(parse_sequence("ctrl-"), None);
    assert_eq!(parse_sequence("f10 nosuchkey"), None);
    assert_eq!(parse_sequence("esc 0").map(|keys| keys.len()), Some(2));
}

#[test]
fn a_quote_after_an_operator_gives_it_up_and_names_no_register_as_vim() {
    let keymap = Keymap::default();
    let mut state = KeyState::default();
    state.set_operator(true);
    assert_eq!(feed(&keymap, &mut state, FIELD, &["\""]), []);
    assert!(state.take_dropped(), "the operator goes");
    state.set_operator(false);
    assert_eq!(
        feed(&keymap, &mut state, FIELD, &["a"]),
        actions(&[Action::Append]),
        "the key after it is a command of its own"
    );
    // A count typed after the operator goes with it.
    state.set_operator(true);
    assert_eq!(feed(&keymap, &mut state, FIELD, &["2", "\""]), []);
    assert!(state.take_dropped());
    state.set_operator(false);
    assert_eq!(
        feed(&keymap, &mut state, FIELD, &["x"]),
        actions(&[Action::DeleteChar])
    );
    // Without an operator, it names a register.
    assert_eq!(feed(&keymap, &mut state, FIELD, &["\"", "a"]), []);
    assert!(!state.take_dropped());
}
