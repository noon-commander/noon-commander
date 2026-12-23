//! The list of jobs, as mc's Background jobs (`f j`): how far each is, with buttons that
//! bring the selected one to the front or abort it. A dialog with a picker without a filter,
//! which this wraps (ADR 0073).

use noc_scroll::Motion;
use noc_scroll::scrollbar::Bar;
use ratatui::Frame;
use ratatui::layout::Rect;
use ratatui::text::{Line, Span};

use super::cells::{self, Align};
use super::dialog::{Button, ButtonState, Dialog, DialogEvent};
use super::edit::Registers;
use super::keymap::{Action, Resolved, Typed};
use super::mouse::{Pointer, Press, Scroll};
use super::picker::{Body, MenuLine, Picker};
use super::progress::{Shade, speed_room};
use super::theme::Theme;
use super::window::{Callout, Colors, Tone};
use crate::i18n::fl;

/// Columns for what a job does, how far it is, and the time it has left, unless the words in
/// them need more; that of its speed is as wide as the widest.
const TITLE: usize = 8;
const STATE: usize = 9;
const LEFT: usize = 12;

/// A job in the list.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Row {
    pub(crate) id: u64,
    /// What it does, such as `Copy`.
    pub(crate) title: String,
    /// How far it is, such as `37%` or `waiting`.
    pub(crate) state: String,
    /// How `state` stands out.
    pub(crate) shade: Shade,
    /// How fast it goes, such as `2.0M/s`, or empty.
    pub(crate) speed: String,
    /// The time it has left, such as `ETA 1:30`, or empty.
    pub(crate) left: String,
    /// The entry at hand.
    pub(crate) current: String,
    /// Pause or Resume, where either does something.
    pub(crate) pause: Option<Button>,
    pub(crate) abort: ButtonState,
}

/// What a key did in the list.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum JobsEvent {
    Pending,
    /// Bring the job to the front, in its window.
    Show(u64),
    /// Hold the job, if `paused`, or let it go on.
    Pause {
        id: u64,
        paused: bool,
    },
    Abort(u64),
    Closed,
}

/// The state of the list. Its rows come from the app with every key and every draw, as jobs
/// come and go.
#[derive(Debug)]
pub(crate) struct JobsList {
    /// The selected job, while it is there.
    selected: Option<u64>,
    /// Its row, for when it has gone: the row after it is selected then.
    row: usize,
    /// The job whose row took the first click of a double click.
    clicked: Option<u64>,
    /// Show progress is the default while there are jobs, OK while the list is empty.
    dialog: Dialog,
}

impl JobsList {
    /// The list, with its rows in front.
    pub(crate) fn new() -> Self {
        let buttons = vec![Button::Show, Button::Abort, Button::Ok];
        let dialog = Dialog::question(&fl!("jobs-title"), "", buttons, 0, Tone::Plain)
            .with_picker(Picker::without_filter().bare());
        Self {
            selected: None,
            row: 0,
            clicked: None,
            dialog,
        }
    }

    /// The row of the selected job, or the nearest one.
    fn index(&self, rows: &[Row]) -> usize {
        self.selected
            .and_then(|id| rows.iter().position(|row| row.id == id))
            .unwrap_or_else(|| self.row.min(rows.len().saturating_sub(1)))
    }

    fn select(&mut self, rows: &[Row], index: usize) {
        self.row = index;
        self.selected = rows.get(index).map(|row| row.id);
    }

    /// Updates the rows and buttons before drawing or taking input. Returns the selected row.
    fn put_cursor(&mut self, rows: &[Row]) -> usize {
        let index = self.index(rows);
        if let Some(picker) = self.dialog.picker_mut() {
            let first = picker.len() == 0 && !rows.is_empty();
            picker.set_rows(vec![Vec::new(); rows.len()]);
            picker.set_cursor(index);
            if first {
                self.dialog.focus_first();
            }
        }
        if let Some(row) = rows.get(index) {
            let buttons = [
                Some(Button::Show.enabled()),
                row.pause.map(Button::enabled),
                Some(row.abort),
                Some(Button::Ok.enabled()),
            ];
            self.dialog
                .set_button_states(buttons.into_iter().flatten().collect(), 0);
        } else {
            self.select(rows, 0);
            let buttons = vec![
                Button::Show.disabled(),
                Button::Abort.disabled(),
                Button::Ok.enabled(),
            ];
            self.dialog.set_button_states(buttons, 2);
            self.dialog.focus_default();
        }
        index
    }

    /// Selects the job under the cursor of the picker, if the cursor moved from `before`.
    fn take_cursor(&mut self, rows: &[Row], before: usize) {
        let index = self.dialog.picker().map_or(before, Picker::cursor);
        if index != before {
            self.select(rows, index);
        }
    }

    /// Takes a key as its dialog does: on the rows the motions choose a job, as many as a count
    /// says, and Tab, Left, and Right go to the buttons; Enter or Space presses the button with
    /// the focus, or Show progress on the rows, Alt and a letter its button; Esc closes the list.
    pub(crate) fn handle(&mut self, typed: Typed, rows: &[Row]) -> JobsEvent {
        let before = self.put_cursor(rows);
        let event = self.dialog.handle_typed(typed, &mut Registers::default());
        self.take_cursor(rows, before);
        match event {
            DialogEvent::Pressed(button) => self.press(button, rows),
            DialogEvent::Cancelled => JobsEvent::Closed,
            DialogEvent::Pending | DialogEvent::Opened(_) => JobsEvent::Pending,
        }
    }

    /// What `button` does to the selected job.
    fn press(&self, button: Button, rows: &[Row]) -> JobsEvent {
        let id = rows.get(self.index(rows)).map(|row| row.id);
        match (button, id) {
            (Button::Show, Some(id)) => JobsEvent::Show(id),
            (Button::Pause, Some(id)) => JobsEvent::Pause { id, paused: true },
            (Button::Resume, Some(id)) => JobsEvent::Pause { id, paused: false },
            (Button::Abort, Some(id)) => JobsEvent::Abort(id),
            (Button::Ok, _) => JobsEvent::Closed,
            _ => JobsEvent::Pending,
        }
    }

    /// The scroll bar of the last render, for the mouse.
    pub(crate) fn bar(&self) -> Option<Bar> {
        self.dialog.picker().and_then(Picker::bar)
    }

    /// Chooses a job as a press on the scroll bar asks: the next one or the one before, a page
    /// on or back, or the nearest on the screen scrolled to where the thumb was dragged.
    pub(crate) fn scroll(&mut self, scroll: Scroll, rows: &[Row]) {
        let before = self.put_cursor(rows);
        let Some(picker) = self.dialog.picker_mut() else {
            return;
        };
        let action = match scroll {
            Scroll::By(Motion::Up) => Action::Up,
            Scroll::By(Motion::Down) => Action::Down,
            Scroll::By(Motion::PageUp) => Action::PageUp,
            Scroll::By(Motion::PageDown) => Action::PageDown,
            Scroll::By(_) => return,
            Scroll::To(top) => {
                picker.scroll_to(top);
                self.take_cursor(rows, before);
                return;
            }
        };
        picker.handle(Resolved::Action(action));
        self.take_cursor(rows, before);
    }

    /// A step of the wheel, as `action` `count` times: it scrolls the rows, wherever the focus
    /// is, keeping the selected job among them.
    pub(crate) fn wheel(&mut self, (action, count): (Action, usize), rows: &[Row]) {
        let before = self.put_cursor(rows);
        if let Some(picker) = self.dialog.picker_mut() {
            picker.wheel(action, count);
        }
        self.take_cursor(rows, before);
    }

    /// Takes a press of the mouse, where the list was drawn last, as its dialog does: a click
    /// chooses a job, a double click shows it, and one on a button returns Enter, which presses
    /// it. If the job ends before the next draw, its buttons may still look the same.
    pub(crate) fn pointer(&mut self, pointer: Pointer, rows: &[Row]) -> Option<Action> {
        let selected = self.selected;
        let index = self.put_cursor(rows);
        let current = rows.get(index).map(|row| row.id);
        let first = self.clicked.take();
        if pointer.press == Press::DoubleClick && first != current {
            return None;
        }
        if selected != current && self.dialog.button_at(pointer.at) != Some(Button::Ok) {
            return None;
        }
        let event = self.dialog.pointer(pointer);
        if pointer.press == Press::Click
            && let Some(picker) = self.dialog.picker()
            && picker.row_at(pointer.at)
        {
            self.select(rows, picker.cursor());
            self.clicked = self.selected;
        }
        match event {
            DialogEvent::Pressed(_) => Some(Action::Confirm),
            DialogEvent::Pending | DialogEvent::Opened(_) | DialogEvent::Cancelled => None,
        }
    }

    /// Draws the list centered in `area`: a row for each job, scrolled to the selected one, or
    /// that none runs.
    pub(crate) fn render(
        &mut self,
        frame: &mut Frame<'_>,
        area: Rect,
        theme: &Theme,
        rows: &[Row],
    ) {
        let index = self.put_cursor(rows);
        self.select(rows, index);
        let colors = Colors::plain(theme);
        let lines: Vec<MenuLine> = (0..rows.len()).map(MenuLine::Row).collect();
        let body = Body {
            lines: &lines,
            message: (rows.is_empty()).then(|| (Callout::Info, fl!("jobs-none"))),
            ..Body::default()
        };
        let speed = speed_room();
        let widths = rows
            .iter()
            .fold((TITLE, STATE, speed, LEFT), |widths, row| {
                (
                    widths.0.max(cells::width(&row.title)),
                    widths.1.max(cells::width(&row.state)),
                    widths.2.max(cells::width(&row.speed)),
                    widths.3.max(cells::width(&row.left)),
                )
            });
        let marks = theme.glyphs.marks;
        self.dialog
            .render_picker(frame, area, theme, body, &mut |shown| {
                let styles = if shown.selected {
                    (colors.focused_style(), theme.truncated_cursor)
                } else {
                    colors.body_styles()
                };
                let (title, state, speed, left) = widths;
                let row = &rows[shown.index];
                let gap = |cells: usize| Span::styled(" ".repeat(cells), styles.0);
                let mut spans = cells::fit(&row.title, title, Align::Left, styles, marks);
                spans.push(gap(1));
                // Under the cursor, its colors stay, which those of a shade would fight.
                let state_styles = match row.shade {
                    _ if shown.selected => styles,
                    Shade::Plain => styles,
                    Shade::Faint => (styles.0.patch(theme.disabled), styles.1),
                    Shade::Warning => (styles.0.patch(theme.dialog_warning_text).bold(), styles.1),
                };
                spans.extend(cells::fit(
                    &row.state,
                    state,
                    Align::Right,
                    state_styles,
                    marks,
                ));
                spans.push(gap(1));
                spans.extend(cells::fit(&row.speed, speed, Align::Right, styles, marks));
                spans.push(gap(1));
                spans.extend(cells::fit(&row.left, left, Align::Right, styles, marks));
                spans.push(gap(2));
                let room = shown.width.saturating_sub(title + state + speed + left + 5);
                spans.extend(cells::fit(&row.current, room, Align::Left, styles, marks));
                Line::from(cells::fit_spans(spans, shown.width, styles, marks)).style(styles.0)
            });
    }
}

#[cfg(test)]
mod tests {
    use ratatui::Terminal;
    use ratatui::backend::TestBackend;

    use super::*;
    use crate::tui::keymap::Extra;
    use crate::tui::mouse::find;

    fn rows(ids: &[u64]) -> Vec<Row> {
        ids.iter()
            .map(|&id| Row {
                id,
                title: "Copy".to_owned(),
                state: format!("{id}0.0%"),
                shade: Shade::Plain,
                speed: if id == 1 {
                    "2.0M/s".to_owned()
                } else {
                    String::new()
                },
                left: if id == 1 {
                    "ETA 1:30".to_owned()
                } else {
                    String::new()
                },
                current: format!("/srv/file{id}"),
                pause: None,
                abort: Button::Abort.enabled(),
            })
            .collect()
    }

    fn press(list: &mut JobsList, action: Action, rows: &[Row]) -> JobsEvent {
        list.handle(Typed::from(Resolved::Action(action)), rows)
    }

    fn screen(list: &mut JobsList, rows: &[Row], height: u16) -> Terminal<TestBackend> {
        let mut terminal = Terminal::new(TestBackend::new(80, height)).unwrap();
        terminal
            .draw(|frame| list.render(frame, frame.area(), &Theme::terminal(), rows))
            .unwrap();
        terminal
    }

    fn draw(list: &mut JobsList, rows: &[Row], height: u16) -> String {
        screen(list, rows, height).backend().to_string()
    }

    #[test]
    fn shows_each_job_and_the_buttons() {
        let mut list = JobsList::new();
        insta::assert_snapshot!(draw(&mut list, &rows(&[1, 2]), 8));
    }

    #[test]
    fn only_ok_is_active_in_an_empty_list() {
        let mut list = JobsList::new();
        let mut terminal = Terminal::new(TestBackend::new(80, 8)).unwrap();
        let theme = Theme::terminal();
        terminal
            .draw(|frame| list.render(frame, frame.area(), &theme, &[]))
            .unwrap();
        insta::assert_snapshot!(terminal.backend());
        let buffer = terminal.backend().buffer();
        for label in ["[ Show progress ]", "[ Abort ]"] {
            let at = find(buffer, label);
            for x in at.x..at.x + u16::try_from(label.len()).unwrap() {
                assert_eq!(buffer[(x, at.y)].modifier, theme.disabled.add_modifier);
            }
        }
        assert_eq!(list.dialog.letters(), ['o']);
        for letter in ['s', 'a'] {
            let typed = Typed::from(Resolved::Hotkey(letter));
            assert_eq!(list.handle(typed, &[]), JobsEvent::Pending);
        }
        for action in [Action::Confirm, Action::Toggle, Action::Cancel] {
            assert_eq!(press(&mut list, action, &[]), JobsEvent::Closed);
        }
    }

    #[test]
    fn a_double_click_does_not_press_ok_if_the_last_job_ends_between_clicks() {
        let mut list = JobsList::new();
        let jobs = rows(&[1]);
        let mut terminal = Terminal::new(TestBackend::new(80, 8)).unwrap();
        let theme = Theme::terminal();
        terminal
            .draw(|frame| list.render(frame, frame.area(), &theme, &jobs))
            .unwrap();
        let at = find(terminal.backend().buffer(), "Copy");
        let click = |press| Pointer { press, at };
        assert_eq!(list.pointer(click(Press::Click), &jobs), None);
        terminal
            .draw(|frame| list.render(frame, frame.area(), &theme, &[]))
            .unwrap();
        assert_eq!(list.pointer(click(Press::DoubleClick), &[]), None);
    }

    #[test]
    fn a_double_click_can_only_show_the_job_that_took_the_first_click() {
        let jobs = rows(&[1, 2, 3]);
        let twice = |remaining: &[Row], redraw: bool| {
            let mut list = JobsList::new();
            let terminal = screen(&mut list, &jobs, 8);
            let at = find(terminal.backend().buffer(), "file2");
            let click = |press| Pointer { press, at };
            assert_eq!(list.pointer(click(Press::Click), &jobs), None);
            if redraw {
                draw(&mut list, remaining, 8);
            }
            list.pointer(click(Press::DoubleClick), remaining)
                .map(|action| press(&mut list, action, remaining))
        };
        for redraw in [false, true] {
            assert_eq!(twice(&rows(&[1, 3]), redraw), None);
            assert_eq!(twice(&jobs[1..], redraw), Some(JobsEvent::Show(2)));
        }
    }

    #[test]
    fn a_click_before_redraw_cannot_start_a_double_click_on_a_different_job() {
        let jobs = rows(&[1, 2, 3]);
        // Either the selected job or the one under the mouse ends before the first click.
        for remaining in [rows(&[2, 3]), rows(&[1, 3])] {
            let mut list = JobsList::new();
            let terminal = screen(&mut list, &jobs, 9);
            let at = find(terminal.backend().buffer(), "file2");
            let click = |press| Pointer { press, at };
            assert_eq!(list.pointer(click(Press::Click), &remaining), None);
            let terminal = screen(&mut list, &remaining, 9);
            assert_eq!(find(terminal.backend().buffer(), "file3"), at);
            assert_eq!(list.pointer(click(Press::DoubleClick), &remaining), None);
        }
    }

    #[test]
    fn only_ok_still_works_when_the_job_ends_but_the_buttons_stay_the_same() {
        let jobs = rows(&[1, 2]);
        let remaining = &jobs[1..];
        let mut list = JobsList::new();
        let terminal = screen(&mut list, &jobs, 8);
        let click = |label| Pointer {
            press: Press::Click,
            at: find(terminal.backend().buffer(), label),
        };
        assert_eq!(list.pointer(click("Abort"), remaining), None);
        assert_eq!(list.dialog.focused_button(), None);
        assert_eq!(list.pointer(click("OK"), remaining), Some(Action::Confirm));
        assert_eq!(
            press(&mut list, Action::Confirm, remaining),
            JobsEvent::Closed
        );
    }

    #[test]
    fn a_button_click_follows_the_new_selection_when_a_job_above_ends() {
        let mut list = JobsList::new();
        press(&mut list, Action::Down, &rows(&[1, 2, 3, 4]));
        let jobs = rows(&[1, 3, 4]);
        let terminal = screen(&mut list, &jobs, 8);
        let click = Pointer {
            press: Press::Click,
            at: find(terminal.backend().buffer(), "Abort"),
        };
        let remaining = &jobs[1..];
        assert_eq!(list.pointer(click, remaining), Some(Action::Confirm));
        assert_eq!(
            press(&mut list, Action::Confirm, remaining),
            JobsEvent::Abort(3)
        );
    }

    #[test]
    fn the_last_job_leaves_the_focus_on_ok_until_rows_return() {
        let mut list = JobsList::new();
        let jobs = rows(&[1, 2]);
        press(&mut list, Action::Down, &jobs);
        press(&mut list, Action::Left, &jobs);
        let mut terminal = Terminal::new(TestBackend::new(38, 8)).unwrap();
        let theme = Theme::terminal();
        terminal
            .draw(|frame| list.render(frame, frame.area(), &theme, &jobs))
            .unwrap();
        let at = find(terminal.backend().buffer(), "Copy");
        let double = Pointer {
            press: Press::DoubleClick,
            at,
        };
        assert_eq!(list.pointer(double, &[]), None);
        terminal
            .draw(|frame| list.render(frame, frame.area(), &theme, &[]))
            .unwrap();
        let click = |text| Pointer {
            press: Press::Click,
            at: find(terminal.backend().buffer(), text),
        };
        assert_eq!(list.pointer(click("Abort"), &[]), None);
        assert_eq!(list.pointer(click("OK"), &[]), Some(Action::Confirm));
        let jobs = rows(&[3, 4]);
        assert_eq!(list.pointer(click("OK"), &jobs), None);
        assert_eq!(list.dialog.letters(), ['s', 'a', 'o']);
        press(&mut list, Action::Down, &jobs);
        assert_eq!(press(&mut list, Action::Confirm, &jobs), JobsEvent::Show(4));
    }

    #[test]
    fn what_waits_for_the_user_stands_out_and_what_does_nothing_is_faint_but_under_the_cursor() {
        let mut rows = rows(&[1, 2, 3]);
        for (row, (state, shade)) in rows.iter_mut().zip([
            ("no answer", Shade::Warning),
            ("no answer", Shade::Warning),
            ("waiting", Shade::Faint),
        ]) {
            state.clone_into(&mut row.state);
            row.shade = shade;
        }
        let mut list = JobsList::new();
        let mut terminal = Terminal::new(TestBackend::new(80, 9)).unwrap();
        let theme = Theme::by_name("mc-classic", crate::tui::theme::ColorDepth::TrueColor).unwrap();
        terminal
            .draw(|frame| list.render(frame, frame.area(), &theme, &rows))
            .unwrap();
        let buffer = terminal.backend().buffer();
        // The style of the first letter of `state` on the row of `file`.
        let state_of = |file: &str, state: &str| {
            let y = (0..buffer.area.height)
                .find(|&y| {
                    let line: String = (0..buffer.area.width)
                        .map(|x| buffer[(x, y)].symbol())
                        .collect();
                    line.contains(file)
                })
                .unwrap();
            let first = &state[..1];
            let x = (0..buffer.area.width)
                .find(|&x| buffer[(x, y)].symbol() == first)
                .unwrap();
            buffer[(x, y)].style()
        };
        let warning = theme.dialog_warning_text.fg;
        assert_ne!(
            state_of("/srv/file1", "no answer").fg,
            warning,
            "the cursor keeps its colors"
        );
        let style = state_of("/srv/file2", "no answer");
        assert_eq!(style.fg, warning);
        assert!(style.add_modifier.contains(ratatui::style::Modifier::BOLD));
        assert_eq!(state_of("/srv/file3", "waiting").fg, theme.disabled.fg);
    }

    #[test]
    fn the_rows_and_the_buttons_are_stops_as_in_every_dialog() {
        let rows = rows(&[1, 2, 3]);
        let mut list = JobsList::new();
        assert_eq!(press(&mut list, Action::Confirm, &rows), JobsEvent::Show(1));
        for _ in 0..3 {
            press(&mut list, Action::Down, &rows);
        }
        assert_eq!(press(&mut list, Action::Toggle, &rows), JobsEvent::Show(3));
        press(&mut list, Action::Up, &rows);
        // Right leaves the rows for the buttons, where the motions go through the stops.
        press(&mut list, Action::Right, &rows);
        assert_eq!(press(&mut list, Action::Confirm, &rows), JobsEvent::Show(2));
        press(&mut list, Action::Right, &rows);
        assert_eq!(press(&mut list, Action::Toggle, &rows), JobsEvent::Abort(2));
        press(&mut list, Action::Down, &rows);
        assert_eq!(press(&mut list, Action::Confirm, &rows), JobsEvent::Closed);
        // Past the last button, back to the rows, which keep their cursor.
        press(&mut list, Action::NextField, &rows);
        assert_eq!(press(&mut list, Action::Confirm, &rows), JobsEvent::Show(2));
        let twice = Typed {
            resolved: Resolved::Action(Action::Up),
            extra: Extra {
                count: Some(2),
                ..Extra::default()
            },
        };
        list.handle(twice, &rows);
        assert_eq!(press(&mut list, Action::Confirm, &rows), JobsEvent::Show(1));
        press(&mut list, Action::End, &rows);
        assert_eq!(press(&mut list, Action::Confirm, &rows), JobsEvent::Show(3));
        assert_eq!(press(&mut list, Action::Cancel, &rows), JobsEvent::Closed);
        assert_eq!(press(&mut list, Action::Confirm, &[]), JobsEvent::Closed);
    }

    #[test]
    fn alt_and_a_letter_press_its_button() {
        let rows = rows(&[1, 2]);
        let mut list = JobsList::new();
        let hotkey = |list: &mut JobsList, c, rows: &[Row]| {
            list.handle(Typed::from(Resolved::Hotkey(c)), rows)
        };
        press(&mut list, Action::Down, &rows);
        assert_eq!(hotkey(&mut list, 's', &rows), JobsEvent::Show(2));
        assert_eq!(hotkey(&mut list, 'a', &rows), JobsEvent::Abort(2));
        assert_eq!(hotkey(&mut list, 'o', &rows), JobsEvent::Closed);
        assert_eq!(hotkey(&mut list, 'x', &rows), JobsEvent::Pending);
        assert_eq!(hotkey(&mut list, 's', &[]), JobsEvent::Pending);
    }

    #[test]
    fn pause_or_resume_is_that_of_the_selected_job() {
        let mut rows = rows(&[1, 2, 3]);
        rows[0].pause = Some(Button::Pause);
        rows[1].pause = Some(Button::Resume);
        rows[2].abort = Button::Abort.disabled();
        let mut list = JobsList::new();
        let hotkey = |list: &mut JobsList, c, rows: &[Row]| {
            list.handle(Typed::from(Resolved::Hotkey(c)), rows)
        };
        assert!(draw(&mut list, &rows, 9).contains("{ Show progress } [ Pause ] [ Abort ] [ OK ]"));
        let pause = JobsEvent::Pause {
            id: 1,
            paused: true,
        };
        assert_eq!(hotkey(&mut list, 'p', &rows), pause);
        assert_eq!(hotkey(&mut list, 'r', &rows), JobsEvent::Pending);
        press(&mut list, Action::Down, &rows);
        let text = draw(&mut list, &rows, 9);
        assert!(
            text.contains("{ Show progress } [ Resume ] [ Abort ] [ OK ]"),
            "{text}"
        );
        let resume = JobsEvent::Pause {
            id: 2,
            paused: false,
        };
        assert_eq!(hotkey(&mut list, 'r', &rows), resume);
        assert_eq!(hotkey(&mut list, 'a', &rows), JobsEvent::Abort(2));
        // A job that aborts has neither Pause nor Resume, and Abort is disabled.
        press(&mut list, Action::Down, &rows);
        assert!(draw(&mut list, &rows, 9).contains("{ Show progress } [ Abort ] [ OK ]"));
        assert_eq!(hotkey(&mut list, 'p', &rows), JobsEvent::Pending);
        assert_eq!(hotkey(&mut list, 'a', &rows), JobsEvent::Pending);
        assert_eq!(hotkey(&mut list, 's', &rows), JobsEvent::Show(3));
    }

    #[test]
    fn the_selection_follows_its_job_and_then_its_row() {
        let mut list = JobsList::new();
        press(&mut list, Action::Down, &rows(&[1, 2, 3]));
        // A job above ends: the selection stays on its job.
        assert_eq!(
            press(&mut list, Action::Confirm, &rows(&[2, 3])),
            JobsEvent::Show(2)
        );
        // The job itself ends: the row after it takes its place.
        assert_eq!(
            press(&mut list, Action::Confirm, &rows(&[1, 3])),
            JobsEvent::Show(3)
        );
        assert_eq!(
            press(&mut list, Action::Confirm, &rows(&[1])),
            JobsEvent::Show(1)
        );
    }

    #[test]
    fn a_long_list_scrolls_to_the_selection() {
        let rows = rows(&[1, 2, 3, 4, 5, 6]);
        let mut list = JobsList::new();
        press(&mut list, Action::End, &rows);
        let text = draw(&mut list, &rows, 7);
        assert!(text.contains("/srv/file6"), "{text}");
        assert!(!text.contains("/srv/file1"), "{text}");
    }

    #[test]
    fn the_scroll_bar_and_the_wheel_choose_a_job_on_the_screen() {
        let rows = rows(&[1, 2, 3, 4, 5, 6, 7, 8, 9]);
        let mut list = JobsList::new();
        let top = draw(&mut list, &rows, 9);
        assert!(top.contains('▲') && top.contains('█'), "{top}");
        let bar = list.bar().unwrap();
        list.scroll(Scroll::By(Motion::Down), &rows);
        assert_eq!(press(&mut list, Action::Confirm, &rows), JobsEvent::Show(2));
        list.scroll(Scroll::To(bar.dragged(0, u16::MAX)), &rows);
        let end = draw(&mut list, &rows, 9);
        assert!(
            end.contains("/srv/file9") && !end.contains("/srv/file1"),
            "{end}"
        );
        assert_eq!(
            press(&mut list, Action::Confirm, &rows),
            JobsEvent::Show(7),
            "a job on the screen"
        );
        // On a button too, the wheel scrolls the rows.
        press(&mut list, Action::NextField, &rows);
        list.wheel((Action::Up, 3), &rows);
        let up = draw(&mut list, &rows, 9);
        assert!(
            up.contains("/srv/file2") && !up.contains("/srv/file7"),
            "{up}"
        );
        press(&mut list, Action::PrevField, &rows);
        assert_eq!(press(&mut list, Action::Confirm, &rows), JobsEvent::Show(4));
    }
}
