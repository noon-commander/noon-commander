//! A combo box: one of a few choices, shown as `[choice ▼]` in the colors of text fields, whose
//! list opens under it to take another, as Far's combo boxes and Qt's `QComboBox` without text
//! of their own (ADR 0057). The dialogs and the Configuration dialog hold them, and draw the list
//! over themselves, in the colors of fields too, so that it stands apart from what it covers;
//! while it is open the list has the keys, as a menu does, in a context of its own,
//! `combo_box`: moving its cursor does not change the choice until Enter takes the row, and Esc
//! keeps the choice it had. A box of marks checks any of its items rather than choosing one, as
//! the check boxes of a dialog do, and shows those checked (ADR 0162).

use std::borrow::Cow;
use std::cell::Cell;

use noc_scroll::scrollbar::Bar;
use ratatui::Frame;
use ratatui::layout::{Position, Rect};
use ratatui::text::Span;

use super::cells::{self, Align, Cut};
use super::glyphs;
use super::keymap::{Action, Extra};
use super::label::Label;
use super::mouse::{Pointer, Press};
use super::pop_up_list::{PAD, PopUpList};
use super::theme::Theme;
use super::window::{Colors, check_box};

/// Cells of the box around the choice: `[`, and a blank, the arrow, and `]` after it.
const BOX_CELLS: usize = 4;
/// Cells of a row of the list between the column of the items and that of their details: a
/// blank, the line between columns, and a blank.
const DETAIL_GAP: usize = 3;

/// What a key or a press did to the list of a combo box.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum ComboEvent {
    /// The list stays as it was, or moved its cursor.
    Pending,
    /// The list closed, the choice as it was.
    Closed,
    /// The list closed, with the choice at this index taken.
    Chosen(usize),
    /// The list of a box of marks closed, with the marks checked in it taken.
    Marked,
}

/// One of its choices, and the list to take another, while it is open.
#[derive(Debug)]
pub(crate) struct ComboBox {
    /// Each with the letter that Alt and it take in the open list.
    items: Vec<Label>,
    /// What each item does, after it in the open list; none where empty.
    details: Vec<String>,
    chosen: usize,
    /// In a box of marks, which items are checked; `None` in one that chooses.
    marks: Option<Marks>,
    list: Option<List>,
    /// Where the box was drawn last, which the list opens from.
    drawn: Cell<Option<Rect>>,
    /// Where a click closed the list last: the second click of a double click there ends with
    /// the list, rather than acting on what is under it.
    closed_at: Option<Position>,
}

/// The items of a box of marks that are checked, by their indexes, and what its box shows when
/// none is.
#[derive(Debug)]
struct Marks {
    on: Vec<bool>,
    none: String,
}

/// The open list: the row under the cursor, and the rows on screen; in a box of marks, the marks
/// as they are being checked, which Enter takes.
#[derive(Debug)]
struct List {
    cursor: usize,
    rows: PopUpList,
    marks: Vec<bool>,
}

impl ComboBox {
    /// A combo box of `items`, each with the letter an `&` marks, of which `chosen` is chosen.
    pub(crate) fn new(items: &[String], chosen: usize) -> Self {
        Self {
            items: items
                .iter()
                .map(|item| Label::parse(&cells::sanitize(item.as_bytes())))
                .collect(),
            details: Vec::new(),
            chosen: chosen.min(items.len().saturating_sub(1)),
            marks: None,
            list: None,
            drawn: Cell::new(None),
            closed_at: None,
        }
    }

    /// A box of marks of `items`, checked as `on` says by their indexes, which shows those checked
    /// apart by blanks, or `none`: Space on a row of its list, Alt and its letter, or a click
    /// checks it or takes its check, and the list stays open; Enter or a click outside takes the
    /// marks, and Esc leaves them as they were.
    pub(crate) fn many(items: &[String], on: &[bool], none: &str) -> Self {
        let mut on = on.to_vec();
        on.resize(items.len(), false);
        Self {
            marks: Some(Marks {
                on,
                none: cells::sanitize(none.as_bytes()),
            }),
            ..Self::new(items, 0)
        }
    }

    /// The same box with `details`, by the indexes of the items, which say what each does: in
    /// the open list, in a column of their own after a line, in the room the box leaves, as wide
    /// as a box of marks is, cut at their end before an item is cut.
    pub(crate) fn with_details(mut self, details: &[String]) -> Self {
        self.details = details
            .iter()
            .map(|detail| cells::sanitize(detail.as_bytes()))
            .collect();
        self
    }

    /// The index of the choice.
    pub(crate) fn chosen(&self) -> usize {
        self.chosen
    }

    /// Which items a box of marks has checked, by their indexes; none in one that chooses.
    pub(crate) fn marks(&self) -> &[bool] {
        self.marks.as_ref().map_or(&[], |marks| &marks.on)
    }

    /// The text of the choice, without its letter; in a box of marks, those of the items checked,
    /// apart by blanks, or the text of none.
    pub(crate) fn text(&self) -> Cow<'_, str> {
        let Some(marks) = &self.marks else {
            let chosen = self.items.get(self.chosen);
            return Cow::Borrowed(chosen.map_or("", |item| item.text.as_str()));
        };
        let on: Vec<&str> = (self.items.iter().zip(&marks.on))
            .filter(|&(_, &on)| on)
            .map(|(item, _)| item.text.as_str())
            .collect();
        if on.is_empty() {
            Cow::Borrowed(&marks.none)
        } else {
            Cow::Owned(on.join(" "))
        }
    }

    /// The letters of the choices, which Alt and they take in the open list.
    #[cfg(test)]
    pub(crate) fn letters(&self) -> Vec<char> {
        self.items.iter().filter_map(Label::letter).collect()
    }

    /// Whether the list is open, and has the keys.
    pub(crate) fn is_open(&self) -> bool {
        self.list.is_some()
    }

    /// Opens the list, with its cursor on the choice.
    pub(crate) fn open(&mut self) {
        if self.items.is_empty() {
            return;
        }
        self.list = Some(List {
            cursor: self.chosen,
            rows: PopUpList::new(self.items.len()),
            marks: self.marks().to_vec(),
        });
    }

    /// Takes the next choice, or the one before, round, without the list.
    pub(crate) fn cycle(&mut self, forward: bool) {
        let count = self.items.len().max(1);
        self.chosen = if forward {
            (self.chosen + 1) % count
        } else {
            (self.chosen + count - 1) % count
        };
    }

    /// Takes a key, typed with `extra`, while the list is open: Up and Down move its cursor as
    /// many rows as the count says, Tab and Shift+Tab too but round, the page keys a page, Home
    /// and End to the first row and the last, or to the row a count gives; Enter and Space take
    /// the row and close the list, and Esc closes it as it was. In a box of marks, Space checks
    /// the row or takes its check, and Enter takes the marks. It is modal: other keys do nothing.
    pub(crate) fn handle(&mut self, action: Action, extra: Extra) -> ComboEvent {
        let (len, many) = (self.items.len(), self.marks.is_some());
        let Some(list) = &mut self.list else {
            return ComboEvent::Pending;
        };
        let bottom = len.saturating_sub(1);
        let times = extra.times();
        // Round the rows: going back `times` rows is going on the rest of a lap.
        let (on, back) = (times % len.max(1), len - times % len.max(1));
        let cursor = &mut list.cursor;
        // The row a count gives, from 1, or `or` without one.
        let counted = |or: usize| {
            extra
                .count
                .map_or(or, |row| row.saturating_sub(1))
                .min(bottom)
        };
        match action {
            Action::Up => *cursor = cursor.saturating_sub(times),
            Action::Down => *cursor = cursor.saturating_add(times).min(bottom),
            Action::NextField => *cursor = (*cursor + on) % len.max(1),
            Action::PrevField => *cursor = (*cursor + back) % len.max(1),
            Action::PageUp | Action::PageDown => {
                list.rows.page(action == Action::PageDown, times, cursor);
            }
            Action::Home => *cursor = counted(0),
            Action::End => *cursor = counted(bottom),
            Action::Toggle if many => {
                let row = *cursor;
                self.check(row);
            }
            Action::Confirm | Action::Toggle => {
                let row = *cursor;
                return self.take(row);
            }
            Action::Cancel => {
                self.list = None;
                return ComboEvent::Closed;
            }
            _ => {}
        }
        ComboEvent::Pending
    }

    /// Alt and `c` while the list is open: takes the row whose letter it is, and closes the
    /// list, or in a box of marks checks the row or takes its check; a letter no row has does
    /// nothing.
    pub(crate) fn hotkey(&mut self, c: char) -> ComboEvent {
        if self.list.is_none() {
            return ComboEvent::Pending;
        }
        match self.items.iter().position(|item| item.has(c)) {
            Some(row) if self.marks.is_some() => {
                self.check(row);
                ComboEvent::Pending
            }
            Some(row) => self.take(row),
            None => ComboEvent::Pending,
        }
    }

    /// Checks `row` of the open list of a box of marks, or takes its check.
    fn check(&mut self, row: usize) {
        if let Some(mark) = (self.list.as_mut()).and_then(|list| list.marks.get_mut(row)) {
            *mark = !*mark;
        }
    }

    /// Takes the choice at `row`, or the marks checked in the list of a box of marks, and closes
    /// the list.
    fn take(&mut self, row: usize) -> ComboEvent {
        let list = self.list.take();
        if let Some(marks) = &mut self.marks {
            if let Some(list) = list {
                marks.on = list.marks;
            }
            return ComboEvent::Marked;
        }
        self.chosen = row.min(self.items.len().saturating_sub(1));
        ComboEvent::Chosen(self.chosen)
    }

    /// Takes a press of the mouse while the list is open: a click on a row takes it, one on the
    /// frame does nothing, and one elsewhere closes the list as it was, as Esc. In a box of
    /// marks, a click on a row checks it or takes its check, and one elsewhere takes the marks,
    /// which a mouse has no other way to do. The second click of the double click that opened
    /// it, and the wheel, which the window gives as keys, do nothing here.
    pub(crate) fn pointer(&mut self, Pointer { press, at }: Pointer) -> ComboEvent {
        let Some(list) = &self.list else {
            return ComboEvent::Pending;
        };
        if press != Press::Click {
            return ComboEvent::Pending;
        }
        let (row, on_frame) = (list.rows.row_at(at), list.rows.contains(at));
        let many = self.marks.is_some();
        let event = match row {
            Some(row) if many => {
                self.check(row);
                return ComboEvent::Pending;
            }
            Some(row) => self.take(row),
            None if on_frame => return ComboEvent::Pending,
            None if many => self.take(0),
            None => {
                self.list = None;
                ComboEvent::Closed
            }
        };
        self.closed_at = Some(at);
        event
    }

    /// Whether `pointer`, the press after the one that closed the list, is the second click of
    /// a double click there, which ends with the list rather than act on what is under it.
    /// Every press after the list closed asks, so that only the next one can be.
    pub(crate) fn spent(&mut self, pointer: Pointer) -> bool {
        let at = self.closed_at.take();
        pointer.press == Press::DoubleClick && at == Some(pointer.at)
    }

    /// The scroll bar of the open list at the last render, for the mouse.
    pub(crate) fn bar(&self) -> Option<Bar> {
        self.list.as_ref()?.rows.bar()
    }

    /// Shows the rows of the open list from `top`, where the thumb of its scroll bar was
    /// dragged, keeping the cursor on screen.
    pub(crate) fn scroll_to(&mut self, top: usize) {
        if let Some(list) = &mut self.list {
            list.rows.scroll_to(top, Some(&mut list.cursor));
        }
    }

    /// Cells of the widest choice.
    fn widest(&self) -> usize {
        self.items
            .iter()
            .map(|item| cells::width(&item.text))
            .max()
            .unwrap_or(0)
    }

    /// Cells of a row of the list before its item: the dot of the choice, or in a box of marks
    /// a check box, `[✓]`, and a blank.
    fn row_cells(&self) -> usize {
        if self.marks.is_some() { 4 } else { 2 }
    }

    /// Cells the box takes where it has room: as wide for every choice, the widest's.
    #[cfg(test)]
    pub(crate) fn width(&self) -> usize {
        self.widest() + BOX_CELLS
    }

    /// The box in `width` cells at most, as `[choice ▼]`: the choice padded to the widest, or
    /// cut in its middle where the room is short; a box of marks takes all of `width`, as a text
    /// field does, its text as long as the items checked make it. In the colors of text fields
    /// of the dialog's `colors`, its brackets faint and its arrow in the color of titles; or,
    /// `focused`, all in the colors of the choice under the cursor of the list (see
    /// [`Colors::selected_style`]).
    pub(crate) fn box_spans(
        &self,
        width: usize,
        focused: bool,
        colors: Colors,
        theme: &Theme,
    ) -> Vec<Span<'static>> {
        let room = width.saturating_sub(BOX_CELLS);
        let room = if self.marks.is_some() {
            room
        } else {
            self.widest().min(room)
        };
        let (style, bracket, arrow) = if focused {
            let style = colors.selected_style();
            (style, style, style)
        } else {
            let (bracket, arrow) = colors.input_marks();
            (colors.input_style(), bracket, arrow)
        };
        let styles = (style, theme.truncated_cursor);
        let marks = theme.glyphs.marks;
        let mut spans = vec![Span::styled("[", bracket)];
        spans.extend(cells::fit(&self.text(), room, Align::Left, styles, marks));
        spans.extend([
            Span::styled(" ", style),
            Span::styled(theme.glyphs.combo_box.to_string(), arrow),
            Span::styled("]", bracket),
        ]);
        spans
    }

    /// Says where the box was drawn, which the list opens from; `None` where it was not.
    pub(crate) fn place(&self, area: Option<Rect>) {
        self.drawn.set(area);
    }

    /// Draws the list, if it is open, from where the box was drawn, within `area`: under the
    /// box, or above it where there is more room there, in a frame in the colors of text fields
    /// of the dialog's `colors`, which a dialog has not, with a scroll bar on its right when the
    /// rows do not all fit. The row under the cursor is as a box with the focus (see
    /// [`Colors::selected_style`]), the choice has the mark of a radio button, or in a box of
    /// marks each item a check box, as a dialog's but in the colors of fields, its mark in the
    /// color of titles but under the cursor, and the letters stand apart. The details follow the
    /// items, past a line between columns that meets the frame.
    pub(crate) fn render_list(
        &self,
        frame: &mut Frame<'_>,
        area: Rect,
        colors: Colors,
        theme: &Theme,
    ) {
        let (Some(list), Some(anchor)) = (&self.list, self.drawn.get()) else {
            return;
        };
        let widest = self.widest();
        let row_cells = self.row_cells();
        // The details widen no list, which is as wide as the box: they take the room it leaves.
        let cells = widest + row_cells + 2 * usize::from(PAD) + 2;
        let width = u16::try_from(cells).unwrap_or(u16::MAX);
        let details = self.details.iter().any(|detail| !detail.is_empty());
        let cursor = list.cursor;
        let place = (anchor, area);
        // In a row, past the mark, the items' column and the line after it, where they fit.
        let column = |width: usize| {
            let room = width.saturating_sub(row_cells);
            (details && room >= widest + DETAIL_GAP).then_some(room)
        };
        let row = |row: usize, width: usize, style| {
            let (hotkey, marks) = if row == cursor {
                (colors.selected_hotkey_style(theme), (style, style))
            } else {
                (colors.input_hotkey_style(), colors.input_marks())
            };
            let mut spans = if self.marks.is_some() {
                check_box(list.marks.get(row) == Some(&true), marks, theme)
            } else {
                let mark = if row == self.chosen {
                    theme.glyphs.choice
                } else {
                    ' '
                };
                vec![Span::styled(mark.to_string(), marks.1)]
            };
            spans.push(Span::styled(" ", style));
            let styles = (style, theme.truncated_cursor);
            let Some(room) = column(width) else {
                if let Some(item) = self.items.get(row) {
                    let room = width.saturating_sub(row_cells);
                    spans.extend(item.fit(room, styles, hotkey, theme.glyphs.marks));
                }
                return spans;
            };
            // The item whole, the detail in what it leaves.
            if let Some(item) = self.items.get(row) {
                spans.extend(item.fit(widest, styles, hotkey, theme.glyphs.marks));
            }
            spans.push(Span::styled(format!(" {} ", glyphs::COLUMN), style));
            let detail = self.details.get(row).map_or("", String::as_str);
            let fitted = cells::fit_cut(detail, room - widest - DETAIL_GAP, Align::Left, Cut::End);
            spans.extend(cells::spans(fitted, styles, theme.glyphs.marks));
            spans
        };
        let shades = (colors, theme);
        list.rows
            .render(frame, place, width, Some(cursor), shades, row);
        // The line between the columns meets the frame above and below.
        let outer = list.rows.frame();
        let inner = usize::from(outer.width.saturating_sub(2 + 2 * PAD));
        if column(inner).is_some() {
            let offset = u16::try_from(row_cells + widest + 1).unwrap_or(u16::MAX);
            let x = outer.x + 1 + PAD + offset;
            let buffer = frame.buffer_mut();
            buffer[(x, outer.y)].set_char(glyphs::COLUMN_HEAD);
            buffer[(x, outer.bottom() - 1)].set_char(glyphs::COLUMN_FOOT);
        }
    }
}

#[cfg(test)]
mod tests {
    use ratatui::Terminal;
    use ratatui::backend::TestBackend;
    use ratatui::style::{Modifier, Style};
    use ratatui::text::Line;

    use super::*;
    use crate::tui::window::Tone;

    fn algorithms() -> ComboBox {
        let items = ["SHA-&256", "SHA-&512", "SHA-&1", "&MD5", "&BLAKE3"].map(str::to_owned);
        ComboBox::new(&items, 0)
    }

    fn key(combo: &mut ComboBox, action: Action) -> ComboEvent {
        combo.handle(action, Extra::default())
    }

    fn counted(combo: &mut ComboBox, action: Action, count: usize) -> ComboEvent {
        let extra = Extra {
            count: Some(count),
            ..Extra::default()
        };
        combo.handle(action, extra)
    }

    /// Draws the box at `at` on a screen of `width` by `height`, a box of marks to the end of
    /// the line, as a text field, and the list over it, in `theme`, as a dialog in `tone` does.
    fn draw_toned(
        combo: &ComboBox,
        (width, height): (u16, u16),
        at: Position,
        (theme, tone): (&Theme, Tone),
    ) -> Terminal<TestBackend> {
        let colors = Colors::of(theme, tone);
        let mut terminal = Terminal::new(TestBackend::new(width, height)).unwrap();
        let boxed = match combo.marks {
            Some(_) => usize::from(width - at.x),
            None => combo.width(),
        };
        terminal
            .draw(|frame| {
                let spans = combo.box_spans(boxed, false, colors, theme);
                let cells = spans.iter().map(Span::width).sum::<usize>();
                let area = Rect::new(at.x, at.y, u16::try_from(cells).unwrap(), 1);
                frame.render_widget(Line::from(spans), area);
                combo.place(Some(area));
                combo.render_list(frame, frame.area(), colors, theme);
            })
            .unwrap();
        terminal
    }

    fn draw_themed(
        combo: &ComboBox,
        size: (u16, u16),
        at: Position,
        theme: &Theme,
    ) -> Terminal<TestBackend> {
        draw_toned(combo, size, at, (theme, Tone::Plain))
    }

    fn draw(combo: &ComboBox, size: (u16, u16), at: Position) -> Terminal<TestBackend> {
        draw_themed(combo, size, at, &Theme::terminal())
    }

    fn click(combo: &mut ComboBox, press: Press, at: Position) -> ComboEvent {
        combo.pointer(Pointer { press, at })
    }

    #[test]
    fn the_list_moves_its_cursor_and_enter_takes_the_row() {
        let mut combo = algorithms();
        assert_eq!(key(&mut combo, Action::Down), ComboEvent::Pending);
        assert_eq!(combo.chosen(), 0, "closed, it takes no keys");
        combo.open();
        assert!(combo.is_open());
        key(&mut combo, Action::Down);
        assert_eq!(combo.chosen(), 0, "the cursor moves, not the choice");
        counted(&mut combo, Action::Down, 9);
        key(&mut combo, Action::Up);
        assert_eq!(key(&mut combo, Action::Confirm), ComboEvent::Chosen(3));
        assert_eq!((combo.chosen(), &*combo.text()), (3, "MD5"));
        assert!(!combo.is_open());
        combo.open();
        key(&mut combo, Action::Home);
        assert_eq!(key(&mut combo, Action::Confirm), ComboEvent::Chosen(0));
        combo.open();
        counted(&mut combo, Action::End, 2);
        assert_eq!(
            key(&mut combo, Action::Confirm),
            ComboEvent::Chosen(1),
            "a count says the row"
        );
        combo.open();
        key(&mut combo, Action::End);
        key(&mut combo, Action::Left);
        assert!(combo.is_open(), "other keys do nothing");
        assert_eq!(key(&mut combo, Action::Cancel), ComboEvent::Closed);
        assert_eq!(combo.chosen(), 1, "Esc keeps the choice");
    }

    #[test]
    fn tab_and_shift_tab_go_round_the_list() {
        let mut combo = algorithms();
        combo.open();
        key(&mut combo, Action::PrevField);
        assert_eq!(key(&mut combo, Action::Confirm), ComboEvent::Chosen(4));
        combo.open();
        key(&mut combo, Action::NextField);
        assert_eq!(key(&mut combo, Action::Confirm), ComboEvent::Chosen(0));
        combo.open();
        counted(&mut combo, Action::NextField, 7);
        assert_eq!(key(&mut combo, Action::Confirm), ComboEvent::Chosen(2));
        combo.open();
        counted(&mut combo, Action::PrevField, 8);
        assert_eq!(key(&mut combo, Action::Confirm), ComboEvent::Chosen(4));
    }

    #[test]
    fn alt_and_a_letter_take_its_row_in_the_open_list() {
        let mut combo = algorithms();
        assert_eq!(combo.letters(), ['2', '5', '1', 'm', 'b']);
        assert_eq!(combo.hotkey('b'), ComboEvent::Pending, "closed");
        combo.open();
        assert_eq!(combo.hotkey('z'), ComboEvent::Pending);
        assert!(combo.is_open());
        assert_eq!(combo.hotkey('B'), ComboEvent::Chosen(4));
        assert!(!combo.is_open());
    }

    #[test]
    fn left_and_right_go_round_the_choices() {
        let mut combo = algorithms();
        combo.cycle(false);
        assert_eq!(combo.text(), "BLAKE3");
        combo.cycle(true);
        combo.cycle(true);
        assert_eq!(combo.text(), "SHA-512");
    }

    fn walks() -> ComboBox {
        let items = ["--&hidden", "--fo&llow", "--&one"].map(str::to_owned);
        let details = ["Dot files too", "Into links", ""].map(str::to_owned);
        ComboBox::many(&items, &[true], "none").with_details(&details)
    }

    #[test]
    fn a_box_of_marks_checks_rows_until_enter_takes_them() {
        let mut combo = walks();
        assert_eq!(combo.marks(), [true, false, false], "as many as the items");
        assert_eq!(combo.text(), "--hidden");
        combo.open();
        key(&mut combo, Action::Down);
        assert_eq!(key(&mut combo, Action::Toggle), ComboEvent::Pending);
        assert_eq!(combo.hotkey('O'), ComboEvent::Pending);
        assert!(combo.is_open(), "Space and the letters keep it open");
        assert_eq!(combo.marks(), [true, false, false], "until Enter");
        assert_eq!(key(&mut combo, Action::Confirm), ComboEvent::Marked);
        assert_eq!(combo.marks(), [true, true, true]);
        assert_eq!(combo.text(), "--hidden --follow --one");
        combo.open();
        key(&mut combo, Action::Toggle);
        assert_eq!(key(&mut combo, Action::Cancel), ComboEvent::Closed);
        assert_eq!(combo.marks(), [true, true, true], "Esc leaves them");
        combo.open();
        for letter in ['h', 'l', 'o'] {
            combo.hotkey(letter);
        }
        key(&mut combo, Action::Confirm);
        assert_eq!(combo.text(), "none");
        let mut one = algorithms();
        one.open();
        key(&mut one, Action::Down);
        assert_eq!(
            key(&mut one, Action::Toggle),
            ComboEvent::Chosen(1),
            "Space takes the row of a box that chooses"
        );
    }

    #[test]
    fn a_click_checks_a_row_of_a_box_of_marks_and_one_outside_takes_them() {
        let mut combo = walks();
        combo.open();
        let terminal = draw(&combo, (24, 9), Position::new(2, 0));
        let at = crate::tui::mouse::find(terminal.backend().buffer(), "--follow");
        assert_eq!(click(&mut combo, Press::Click, at), ComboEvent::Pending);
        assert!(combo.is_open());
        assert_eq!(combo.marks(), [true, false, false], "not yet");
        let outside = Position::new(22, 8);
        assert_eq!(click(&mut combo, Press::Click, outside), ComboEvent::Marked);
        assert_eq!(combo.marks(), [true, true, false]);
    }

    #[test]
    fn draws_a_box_of_marks_and_the_checks_of_its_list() {
        let mut combo = walks();
        combo.open();
        key(&mut combo, Action::Down);
        key(&mut combo, Action::Toggle);
        let terminal = draw(&combo, (26, 7), Position::new(2, 0));
        insta::assert_snapshot!(terminal.backend());
        let buffer = terminal.backend().buffer();
        let dim = |text: &str| {
            let at = super::super::mouse::find(buffer, text);
            buffer[(at.x, at.y)].modifier.contains(Modifier::DIM)
        };
        assert!(!dim("Dot"), "as the item");
        // A check box, as a dialog's, in the colors of fields.
        let theme = Theme::mc_classic();
        let terminal = draw_themed(&combo, (26, 7), Position::new(2, 0), &theme);
        let buffer = terminal.backend().buffer();
        let colors = |x: u16, y: u16| (Some(buffer[(x, y)].fg), Some(buffer[(x, y)].bg));
        let (bracket, check) = Colors::plain(&theme).input_marks();
        let at = super::super::mouse::find(buffer, &format!("[{}] --h", theme.glyphs.check));
        assert_eq!(colors(at.x, at.y), (bracket.fg, bracket.bg));
        assert_eq!(colors(at.x + 1, at.y), (check.fg, check.bg));
        let want = Colors::plain(&theme).selected_style();
        assert_eq!(
            colors(at.x, at.y + 1),
            (want.fg, want.bg),
            "under the cursor, as its row"
        );
        assert!(
            buffer[(at.x, at.y + 1)]
                .modifier
                .contains(want.add_modifier)
        );
        // Without room for the details, the items alone, whole, and no line between columns.
        let terminal = draw(&combo, (18, 7), Position::new(2, 0));
        let screen = terminal.backend().to_string();
        assert!(screen.contains("│ [✓] --follow │"), "{screen}");
        assert!(!screen.contains(glyphs::COLUMN_HEAD) && !screen.contains("Dot"));
    }

    #[test]
    fn draws_the_box_and_the_list_under_it() {
        let mut combo = algorithms();
        combo.cycle(true);
        combo.open();
        key(&mut combo, Action::Down);
        let terminal = draw(&combo, (24, 9), Position::new(2, 0));
        insta::assert_snapshot!(terminal.backend());
    }

    #[test]
    fn the_box_and_its_list_are_in_the_colors_of_fields_the_cursor_apart() {
        use crate::tui::theme::ColorDepth;

        let mut combo = algorithms();
        combo.open();
        key(&mut combo, Action::Down);
        let mocha = Theme::by_name("catppuccin-mocha", ColorDepth::TrueColor).unwrap();
        for theme in [Theme::mc_classic(), mocha] {
            let terminal = draw_themed(&combo, (24, 9), Position::new(2, 0), &theme);
            let buffer = terminal.backend().buffer();
            let cell = |text: &str| {
                let at = super::super::mouse::find(buffer, text);
                buffer[(at.x, at.y)].clone()
            };
            let input = theme.dialog_input.bg.unwrap();
            assert_ne!(theme.dialog.bg, Some(input), "apart from the dialog");
            assert_eq!(cell("SHA-256").bg, input, "the box");
            assert_eq!(cell("BLAKE3").bg, input, "a row");
            assert_eq!(buffer[(2, 1)].bg, input, "the frame");
            let under = cell("SHA-512");
            let want = Colors::plain(&theme).selected_style();
            assert_eq!(
                (Some(under.fg), Some(under.bg)),
                (want.fg, want.bg),
                "the cursor"
            );
            assert!(under.modifier.contains(want.add_modifier));
            assert_ne!(want, theme.dialog_input, "apart from the rows");
            // The mark of the choice, SHA-256, two cells before it in the list, after a blank,
            // in the color of titles; under the cursor, in the cursor's.
            assert_eq!(buffer[(6, 2)].symbol(), "S");
            assert_eq!(buffer[(3, 2)].symbol(), " ");
            assert_eq!(buffer[(3, 2)].bg, input, "the blank");
            let mark = &buffer[(4, 2)];
            assert_eq!(mark.symbol(), theme.glyphs.choice.to_string());
            let symbol = theme.dialog_input.patch(theme.dialog_symbol);
            assert_eq!((Some(mark.fg), Some(mark.bg)), (symbol.fg, symbol.bg));
        }
        combo.handle(Action::Up, Extra::default());
        let theme = Theme::mc_classic();
        let terminal = draw_themed(&combo, (24, 9), Position::new(2, 0), &theme);
        let buffer = terminal.backend().buffer();
        assert!(
            buffer[(4, 2)].modifier.contains(Modifier::REVERSED),
            "under the cursor"
        );
        assert!(
            buffer[(3, 2)].modifier.contains(Modifier::REVERSED),
            "its blanks too"
        );
    }

    #[test]
    fn in_errors_and_warnings_the_box_and_its_list_take_their_colors() {
        use crate::tui::theme::ColorDepth;

        let mut combo = algorithms();
        combo.open();
        key(&mut combo, Action::Down);
        for name in Theme::NAMES {
            let theme = Theme::by_name(name, ColorDepth::TrueColor).unwrap();
            let tones = [
                (
                    Tone::Error,
                    theme.error_input,
                    (theme.error_symbol, theme.error_input_hotkey),
                ),
                (
                    Tone::Warning,
                    theme.warning_input,
                    (theme.warning_symbol, theme.warning_input_hotkey),
                ),
            ];
            for (tone, input, (symbol, letter)) in tones {
                let screen = (&theme, tone);
                let terminal = draw_toned(&combo, (24, 9), Position::new(2, 0), screen);
                let buffer = terminal.backend().buffer();
                let style = |text: &str| {
                    let at = super::super::mouse::find(buffer, text);
                    buffer[(at.x, at.y)].style()
                };
                let colors = |style: Style| (style.fg, style.bg);
                let want = colors(Style::reset().patch(input));
                assert_eq!(colors(style("SHA-256")), want, "{name} {tone:?}: the box");
                // Past its letter.
                assert_eq!(colors(style("LAKE3")), want, "{name} {tone:?}: a row");
                let lettered = Style::reset().patch(input.patch(letter));
                assert_eq!(
                    colors(style("BLAKE3")),
                    colors(lettered),
                    "{name} {tone:?}: its letter"
                );
                let frame = buffer[(2, 1)].style();
                assert_eq!(colors(frame), want, "{name} {tone:?}: the frame");
                let selected = Colors::of(&theme, tone).selected_style();
                let under = Style::reset().patch(selected);
                assert_eq!(colors(style("SHA-512")), colors(under), "{name} {tone:?}");
                assert_ne!(selected, input, "{name} {tone:?}: the cursor apart");
                let mark = buffer[(4, 2)].style();
                let symbol = Style::reset().patch(input.patch(symbol));
                assert_eq!(colors(mark), colors(symbol), "{name} {tone:?}: the mark");
            }
        }
    }

    #[test]
    fn the_list_opens_above_where_there_is_more_room() {
        let mut combo = algorithms();
        combo.open();
        let terminal = draw(&combo, (24, 9), Position::new(2, 7));
        insta::assert_snapshot!(terminal.backend());
    }

    #[test]
    fn a_long_list_scrolls_with_a_bar() {
        let items: Vec<String> = (1..=30).map(|n| format!("item {n}")).collect();
        let mut combo = ComboBox::new(&items, 20);
        combo.open();
        let terminal = draw(&combo, (20, 14), Position::new(0, 0));
        let screen = terminal.backend().to_string();
        assert!(
            screen.contains("item 21") && !screen.contains("item 1 "),
            "{screen}"
        );
        assert!(combo.bar().is_some());
        combo.scroll_to(0);
        let screen = draw(&combo, (20, 14), Position::new(0, 0))
            .backend()
            .to_string();
        assert!(screen.contains("item 1 "), "{screen}");
        assert_eq!(
            key(&mut combo, Action::Confirm),
            ComboEvent::Chosen(4),
            "the cursor stays on screen, with vim's 'scrolloff'"
        );
    }

    #[test]
    fn a_click_takes_a_row_and_one_outside_closes() {
        let mut combo = algorithms();
        combo.open();
        let terminal = draw(&combo, (24, 9), Position::new(2, 0));
        let at = crate::tui::mouse::find(terminal.backend().buffer(), "MD5");
        let box_at = Position::new(3, 0);
        assert_eq!(
            click(&mut combo, Press::DoubleClick, box_at),
            ComboEvent::Pending,
            "the second click of the one that opened it"
        );
        assert_eq!(click(&mut combo, Press::Click, at), ComboEvent::Chosen(3));
        let double = Pointer {
            press: Press::DoubleClick,
            at,
        };
        assert!(combo.spent(double), "its second click ends with the list");
        assert!(!combo.spent(double), "once");
        combo.open();
        draw(&combo, (24, 9), Position::new(2, 0));
        let frame = Position::new(2, 1);
        assert_eq!(click(&mut combo, Press::Click, frame), ComboEvent::Pending);
        let outside = Position::new(22, 8);
        assert_eq!(click(&mut combo, Press::Click, outside), ComboEvent::Closed);
        assert_eq!(combo.chosen(), 3);
        let other = Pointer {
            press: Press::Click,
            at: outside,
        };
        assert!(!combo.spent(other), "a click is no second click");
    }
}
