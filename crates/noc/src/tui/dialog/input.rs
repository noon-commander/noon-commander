//! Keys and the mouse in a dialog: answers, focus, and letters.

use noc_scroll::Motion;
use ratatui::layout::{Position, Rect};

use crate::tui::combo_box::ComboEvent;
use crate::tui::edit::Registers;
use crate::tui::keymap::{Action, Extra, Mode, Resolved, Typed};
use crate::tui::mouse::{Pointer, Press, Scroll};
use crate::tui::picker::{Pick, Picker};
use crate::tui::search::Switch;
#[cfg(test)]
use crate::tui::title_tabs::TitleTabs;

use super::{Button, Dialog, DialogEvent, Focus, LabelledField, Part};

impl Dialog {
    /// Handles an action or a typed character, as typed without a count or a register.
    #[cfg(test)]
    pub(crate) fn handle(&mut self, input: Resolved) -> DialogEvent {
        self.handle_typed(Typed::from(input), &mut Registers::default())
    }

    /// Handles an action or a typed character: the focused field takes what it edits with,
    /// in its mode. Tab brings the focus to a field in Insert mode; the other keys that move it
    /// bring it there in Normal mode, but from a field in Insert mode. Enter in a field or on a
    /// combo box goes to the rows of the picker while they show any, and else presses the
    /// default button. The open list of a combo box takes every key, Alt and a letter too, until
    /// it closes.
    pub(crate) fn handle_typed(&mut self, typed: Typed, registers: &mut Registers) -> DialogEvent {
        let Typed { resolved, extra } = typed;
        if let Some(combo) = self.open_combo_box_mut() {
            match resolved {
                Resolved::Action(action) => combo.handle(action, extra),
                Resolved::Hotkey(c) => combo.hotkey(c),
                Resolved::Insert(_) => ComboEvent::Pending,
            };
            return DialogEvent::Pending;
        }
        if let Resolved::Hotkey(c) = resolved {
            return self.hotkey(c);
        }
        if let Some(event) = self.handle_picker(resolved, extra) {
            return event;
        }
        let action = match (resolved, self.focused_field_mut()) {
            (Resolved::Insert(c), Some(field)) => {
                field.insert(c);
                self.update_ok();
                return DialogEvent::Pending;
            }
            (Resolved::Hotkey(_), _) | (Resolved::Insert(_), None) => {
                return DialogEvent::Pending;
            }
            (Resolved::Action(action), Some(field)) => {
                if field.handle(action, extra, registers) {
                    self.update_ok();
                    return DialogEvent::Pending;
                }
                // A secret has no Normal mode: Esc closes its dialog.
                if action == Action::NormalMode {
                    return DialogEvent::Cancelled;
                }
                // A key of the dialog's is the one command after Ctrl+o, which leaves the field
                // in Insert mode, so that one that moves the focus moves it there in Insert mode.
                field.give_up();
                action
            }
            (Resolved::Action(action), None) => action,
        };
        if let Some(switch) = Switch::of(action) {
            if let Focus::Field(index) = self.focus {
                self.switch_search(index, switch);
            }
            return DialogEvent::Pending;
        }
        match action {
            Action::Confirm => match self.focus {
                Focus::Button(index) => self.press_button(index),
                Focus::Item(index) => DialogEvent::Opened(index),
                // As mc's and Far's Find File show what they found after Enter.
                Focus::ComboBox(_) | Focus::Field(_)
                    if self
                        .picker
                        .as_deref()
                        .is_some_and(|picker| picker.len() > 0) =>
                {
                    self.focus_on(Focus::Picker, Mode::Normal);
                    DialogEvent::Pending
                }
                Focus::ComboBox(_) | Focus::Field(_) | Focus::Check(_) | Focus::Picker => {
                    self.press_button(self.default)
                }
            },
            Action::Toggle => match self.focus {
                Focus::ComboBox(index) => {
                    self.combo_boxes[index].combo.open();
                    DialogEvent::Pending
                }
                Focus::Check(index) => {
                    self.toggle_check(index);
                    DialogEvent::Pending
                }
                Focus::Button(index) => self.press_button(index),
                Focus::Item(index) => DialogEvent::Opened(index),
                Focus::Field(_) => DialogEvent::Pending,
                // Space on a row takes it, as Enter does.
                Focus::Picker => self.press_button(self.default),
            },
            Action::Cancel => DialogEvent::Cancelled,
            Action::NextTab | Action::PrevTab => {
                self.switch_tab(action, extra.count);
                DialogEvent::Pending
            }
            Action::NextField | Action::PrevField => {
                self.move_focus(action == Action::NextField, Mode::Insert);
                DialogEvent::Pending
            }
            // A count moves as many stops, past the fields too, as vim's `3j` moves three lines.
            Action::Right | Action::Down | Action::Left | Action::Up => {
                self.move_stops(action, extra.times());
                DialogEvent::Pending
            }
            // As vim's `g g` and `G` go to the first and the last line.
            Action::Home | Action::End | Action::PageUp | Action::PageDown => {
                if self.permissions.is_some()
                    && self.bar().is_some()
                    && let Some(motion @ (Motion::PageUp | Motion::PageDown)) = action.motion()
                {
                    self.scroll(Scroll::By(motion));
                } else {
                    self.focus_end(matches!(action, Action::End | Action::PageDown));
                }
                DialogEvent::Pending
            }
            _ => DialogEvent::Pending,
        }
    }

    fn press_button(&mut self, index: usize) -> DialogEvent {
        let Some(button) = self.buttons.get(index).filter(|button| !button.disabled) else {
            return DialogEvent::Pending;
        };
        if button.action == Button::Ok
            && let Some(i) = self.invalid_octal()
        {
            self.focus_on(Focus::Field(i), Mode::Insert);
            return DialogEvent::Pending;
        }
        DialogEvent::Pressed(button.action)
    }

    fn toggle_check(&mut self, index: usize) {
        if self.checks[index].disabled {
            return;
        }
        if self.permissions.is_some() {
            self.toggle_permission(index);
        } else {
            self.checks[index].on = Some(!self.checked(index));
        }
    }

    /// Gives a key to the picker, if there is one. `/` brings the focus to its rows, typing in
    /// its filter, if it has one, from a field too where the keymap makes it no text, which
    /// gives up the command the field has waiting, such as the one after Ctrl+o. While they
    /// have the focus they take every key but Enter, Space, Tab, and Shift+Tab, which leave
    /// them, and the keys that switch the tabs of the title, its filter taking text on: the
    /// motions move the cursor, as many rows as a count says, and stop at the first row and the
    /// last, Left and Right go to the stop before or after while the filter takes nothing, and
    /// Esc on the rows closes the dialog. `None` for a key the dialog takes.
    fn handle_picker(&mut self, resolved: Resolved, extra: Extra) -> Option<DialogEvent> {
        let filters = self.picker.as_ref()?.has_filter();
        if self.focus != Focus::Picker {
            if resolved != Resolved::Action(Action::QuickSearch) || !filters {
                return None;
            }
            self.give_up();
            self.focus_on(Focus::Picker, Mode::Normal);
        }
        let picker = self.picker.as_mut()?;
        let times = match resolved {
            Resolved::Action(
                Action::Confirm
                | Action::Toggle
                | Action::NextField
                | Action::PrevField
                | Action::NextTab
                | Action::PrevTab,
            ) => return None,
            // A count moves as many rows, or pages, as vim's `3j` moves three lines.
            Resolved::Action(Action::Up | Action::Down) => extra.times(),
            Resolved::Action(Action::PageUp | Action::PageDown) => {
                picker.count_pages(extra.times());
                1
            }
            _ => 1,
        };
        let mut pick = Pick::Pending;
        for _ in 0..times {
            pick = picker.handle(resolved);
        }
        match pick {
            Pick::Closed => Some(DialogEvent::Cancelled),
            Pick::Other(Action::Left | Action::Right) => None,
            Pick::Pending | Pick::Filtered | Pick::Chosen(_) | Pick::Other(_) => {
                Some(DialogEvent::Pending)
            }
        }
    }

    /// Alt and `c`, as mc and Far take them: a button with the letter is pressed, a check box
    /// switched, the list of a combo box opened, and an item opened, each with the focus; a
    /// field with it, or under a prompt with it, gets the focus in Insert mode. Alt and the letter
    /// or number of a tab show it. The key of the current tab does nothing.
    fn hotkey(&mut self, c: char) -> DialogEvent {
        if let Some(tabs) = &self.tabs
            && let Some(index) = tabs.with_letter(c)
        {
            if index != tabs.active() {
                self.give_up();
                self.switch_tab(Action::NextTab, Some(index + 1));
            }
            return DialogEvent::Pending;
        }
        if let Some(stop) = self.permission_heading(|heading, _| heading.has(c)) {
            self.give_up();
            self.focus_on(stop, Mode::Normal);
            return DialogEvent::Pending;
        }
        let usable = self.fields.first().is_some_and(|field| !field.disabled);
        let found = if self.message.has(c) && usable {
            Some(Focus::Field(0))
        } else {
            self.stops()
                .into_iter()
                .filter(|&stop| self.active_key(stop))
                .find(|&stop| match stop {
                    Focus::ComboBox(index) => self.combo_boxes[index].label.has(c),
                    Focus::Field(index) => self.fields[index].label.has(c),
                    Focus::Check(index) => self.checks[index].label.has(c),
                    Focus::Item(index) => self.items[index].label.has(c),
                    Focus::Picker => false,
                    Focus::Button(index) => self.buttons[index].action.label().has(c),
                })
        };
        let Some(stop) = found else {
            return DialogEvent::Pending;
        };
        if let Focus::Button(index) = stop {
            return self.press_button(index);
        }
        self.give_up();
        self.focus_on(stop, Mode::Insert);
        match stop {
            Focus::ComboBox(index) => self.combo_boxes[index].combo.open(),
            Focus::Check(index) => self.toggle_check(index),
            Focus::Item(index) => return DialogEvent::Opened(index),
            Focus::Field(_) | Focus::Picker | Focus::Button(_) => {}
        }
        DialogEvent::Pending
    }

    /// The letters of everything Alt and a letter act on, the numbers of the tabs and the prompt
    /// of a lone field first, in the order of the stops; one for each that has a letter.
    #[cfg(test)]
    pub(crate) fn letters(&self) -> Vec<char> {
        let tabs = self
            .tabs
            .iter()
            .flat_map(TitleTabs::letters)
            .chain(self.heading_keys())
            .map(Some);
        let prompt = (!self.fields.is_empty()).then(|| self.message.letter());
        let stops = self
            .stops()
            .into_iter()
            .filter(|&stop| self.active_key(stop))
            .map(|stop| match stop {
                Focus::ComboBox(index) => self.combo_boxes[index].label.letter(),
                Focus::Field(index) => self.fields[index].label.letter(),
                Focus::Check(index) => self.checks[index].label.letter(),
                Focus::Item(index) => self.items[index].label.letter(),
                Focus::Picker => None,
                Focus::Button(index) => self.buttons[index].action.label().letter(),
            });
        tabs.chain(prompt).chain(stops).flatten().collect()
    }

    fn spot_at(&self, at: Position) -> Option<(Focus, Rect)> {
        self.spots
            .borrow()
            .iter()
            .find(|(_, area)| area.contains(at))
            .copied()
    }

    /// The enabled button drawn at `at`, until the buttons change.
    pub(crate) fn button_at(&self, at: Position) -> Option<Button> {
        let (Focus::Button(index), _) = self.spot_at(at)? else {
            return None;
        };
        self.buttons.get(index).map(|button| button.action)
    }

    /// Takes a press of the mouse, where the dialog was drawn last: a click opens the list of a
    /// combo box, puts the cursor in a field or on a row of the list, switches a check box,
    /// opens an item, or presses a button. A click on a row of the picker puts its cursor there,
    /// and a double click presses the default button too, as Enter does there. A click on a
    /// glyph at the end of a field that searches gives it the focus and switches whether case
    /// counts, or how it matches, as the keys after Ctrl+s do there. A click on a tab of the title
    /// shows it. The open list of a combo box takes every press, and the second click of a double
    /// click that closed it does nothing.
    pub(crate) fn pointer(&mut self, pointer: Pointer) -> DialogEvent {
        let mut spent = false;
        for labelled in &mut self.combo_boxes {
            spent |= labelled.combo.spent(pointer);
        }
        if let Some(combo) = self.open_combo_box_mut() {
            combo.pointer(pointer);
            return DialogEvent::Pending;
        }
        if spent {
            return DialogEvent::Pending;
        }
        let Pointer { press, at } = pointer;
        let first = self.permissions.as_mut().and_then(|p| p.clicked.take());
        if let Some(tabs) = &self.tabs
            && let Some(index) = tabs.at(at)
        {
            if matches!(press, Press::Click | Press::DoubleClick) {
                self.switch_tab(Action::NextTab, Some(index + 1));
            }
            return DialogEvent::Pending;
        }
        if press == Press::Click
            && let Some(stop) = self.permission_heading(|_, area| area.contains(at))
        {
            self.focus_on(stop, Mode::Normal);
            return DialogEvent::Pending;
        }
        let glyph = self
            .glyphs
            .borrow()
            .iter()
            .find_map(|(index, drawn)| Some((*index, drawn.action_at(at)?)));
        if let Some((index, action)) = glyph {
            if press == Press::Click {
                if self.focus != Focus::Field(index) {
                    self.focus_on(Focus::Field(index), Mode::Insert);
                }
                if let Some(switch) = Switch::of(action) {
                    self.switch_search(index, switch);
                }
            }
            return DialogEvent::Pending;
        }
        if self.picker_area.get().is_some_and(|area| area.contains(at)) {
            return self.press_picker(pointer);
        }
        let Some((focus, area)) = self.spot_at(at) else {
            return DialogEvent::Pending;
        };
        if !matches!(press, Press::Click | Press::DoubleClick) {
            return DialogEvent::Pending;
        }
        if let Some(permissions) = &mut self.permissions {
            // A heading can move a check under the pointer; OK can focus an invalid octal field.
            if press == Press::DoubleClick && (first != Some(focus) || self.focus != focus) {
                return DialogEvent::Pending;
            }
            permissions.clicked = (press == Press::Click).then_some(focus);
        }
        if focus != self.focus {
            self.leave_field();
        }
        self.set_focus(focus);
        match focus {
            Focus::ComboBox(index) => self.combo_boxes[index].combo.open(),
            Focus::Field(index) => {
                if let Some(LabelledField { field, .. }) = self.fields.get_mut(index) {
                    let column = usize::from(at.x - area.x);
                    field.click(column, usize::from(area.width));
                }
            }
            Focus::Check(index) => self.toggle_check(index),
            Focus::Picker => {}
            // The first click pressed it, or opened it.
            Focus::Button(_) | Focus::Item(_) if press == Press::DoubleClick => {}
            Focus::Button(index) => return self.press_button(index),
            Focus::Item(index) => return DialogEvent::Opened(index),
        }
        DialogEvent::Pending
    }

    /// A press of the mouse on the picker: a click on a row puts the cursor there, and a double
    /// click presses the default button too, as Enter does there; a click on its filter types
    /// in it, at the character clicked on, and one on a glyph of how it matches switches it.
    /// Each gives what it is on the focus: the rows, from the filter too, or the filter.
    fn press_picker(&mut self, pointer: Pointer) -> DialogEvent {
        if !matches!(pointer.press, Press::Click | Press::DoubleClick) {
            return DialogEvent::Pending;
        }
        let Some(picker) = &mut self.picker else {
            return DialogEvent::Pending;
        };
        let (row, filter) = (picker.row_at(pointer.at), picker.filter_at(pointer.at));
        // A double click takes the row of its first click, under the cursor, which its owner
        // keeps there as rows come, though leaving a folded filter with no text moved the rows
        // up its lines under it.
        let first = (self.clicked.take() == Some(pointer.at)
            && pointer.press == Press::DoubleClick)
            .then(|| picker.cursor());
        let action = picker.pointer(pointer);
        if row && pointer.press == Press::Click {
            self.clicked = Some(pointer.at);
        }
        let row = row || first.is_some();
        let switch = action.and_then(Switch::of);
        if !row && !filter && switch.is_none() {
            return DialogEvent::Pending;
        }
        if row || self.focus != Focus::Picker {
            self.leave_field();
            self.focus = Focus::Picker;
        }
        if let (Some(action), Some(_), Some(picker)) = (action, switch, &mut self.picker) {
            picker.handle(Resolved::Action(action));
        }
        if row && pointer.press == Press::DoubleClick {
            if let (Some(first), Some(picker)) = (first, &mut self.picker) {
                picker.set_cursor(first);
            }
            return self.press_button(self.default);
        }
        DialogEvent::Pending
    }

    /// Where the focus can be, top to bottom, then along the buttons, skipping disabled controls.
    pub(super) fn stops(&self) -> Vec<Focus> {
        let mut stops = Vec::new();
        for &part in &self.parts {
            match part {
                Part::ComboBox(index) => stops.push(Focus::ComboBox(index)),
                Part::Field(index) if !self.fields[index].disabled => {
                    stops.push(Focus::Field(index));
                }
                Part::Check(index) if !self.checks[index].disabled => {
                    stops.push(Focus::Check(index));
                }
                Part::Permissions => self.permission_stops(&mut stops),
                Part::Item(index) => stops.push(Focus::Item(index)),
                Part::Picker if self.picker.is_some() => stops.push(Focus::Picker),
                _ => {}
            }
        }
        stops.extend(
            self.buttons
                .iter()
                .enumerate()
                .filter(|(_, button)| !button.disabled)
                .map(|(index, _)| Focus::Button(index)),
        );
        stops
    }

    fn move_stops(&mut self, action: Action, count: usize) {
        let mode = self.mode();
        for _ in 0..count {
            if let Some(stop) = self.permission_stop(action) {
                self.focus_on(stop, mode);
            } else {
                self.move_focus(matches!(action, Action::Right | Action::Down), mode);
            }
        }
    }

    /// Moves the focus through the stops, round; a field it comes to is in `mode`, Insert or
    /// Normal. The picker is two stops, as it is drawn: its filter, while it shows, in Insert
    /// mode, which it alone has, then its rows, while it shows any.
    fn move_focus(&mut self, forward: bool, mode: Mode) {
        let (filter, rows) = self.picker.as_deref().map_or((false, false), |picker| {
            (
                mode == Mode::Insert && picker.filter_shows(),
                picker.len() > 0,
            )
        });
        let typing = self.picker.as_deref().map(Picker::mode) == Some(Mode::Insert);
        // Each stop, and whether it is the filter of the picker.
        let places: Vec<(Focus, bool)> = (self.stops().into_iter())
            .flat_map(|stop| {
                let filter = (stop == Focus::Picker).then_some((stop, true));
                filter.into_iter().chain([(stop, false)])
            })
            .collect();
        let open = |&(stop, on_filter): &(Focus, bool)| {
            stop != Focus::Picker || if on_filter { filter } else { rows }
        };
        let here = (self.focus, self.focus == Focus::Picker && typing);
        let current = places.iter().position(|&place| place == here).unwrap_or(0);
        let count = places.len();
        let next = (1..=count)
            .map(|step| {
                let index = if forward {
                    current + step
                } else {
                    current + count - step
                };
                places[index % count]
            })
            .find(open);
        let Some((stop, on_filter)) = next else {
            return;
        };
        if stop != self.focus {
            self.focus_on(stop, mode);
        }
        if stop == Focus::Picker
            && let Some(picker) = &mut self.picker
            && (picker.mode() == Mode::Insert) != on_filter
        {
            let to = if on_filter {
                Action::QuickSearch
            } else {
                Action::NormalMode
            };
            picker.handle(Resolved::Action(to));
        }
    }

    /// Gives the focus to the first stop, a field there in Insert mode, if the rows of the picker
    /// have it and show none, its filter not taking the keys, as when the rows they showed went:
    /// rows that show none are no stop.
    pub(crate) fn leave_empty_rows(&mut self) {
        let empty = (self.picker.as_deref())
            .is_some_and(|picker| picker.len() == 0 && picker.mode() != Mode::Insert);
        if self.focus == Focus::Picker
            && empty
            && let Some(&stop) = self.stops().first()
            && stop != Focus::Picker
        {
            self.focus_on(stop, Mode::Insert);
        }
    }

    pub(crate) fn focus_first(&mut self) {
        self.focus_end(false);
    }

    /// Moves the focus to the first stop, or the last, past rows that show none; a field it
    /// comes to is in Normal mode.
    fn focus_end(&mut self, last: bool) {
        let rows = self
            .picker
            .as_deref()
            .is_some_and(|picker| picker.len() > 0);
        let stops: Vec<Focus> = (self.stops().into_iter())
            .filter(|&stop| stop != Focus::Picker || rows)
            .collect();
        let stop = if last { stops.last() } else { stops.first() };
        if let Some(&stop) = stop
            && stop != self.focus
        {
            self.focus_on(stop, Mode::Normal);
        }
    }

    /// Moves the focus to `stop`; a field there is in `mode`, Insert or Normal.
    pub(super) fn focus_on(&mut self, stop: Focus, mode: Mode) {
        self.leave_field();
        self.set_focus(stop);
        let mode = if mode == Mode::Insert {
            Mode::Insert
        } else {
            Mode::Normal
        };
        if let Some(field) = self.focused_field_mut() {
            field.set_mode(mode);
        }
    }
}
