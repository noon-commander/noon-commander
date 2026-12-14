//! The list that pops up from a box or a field, as vim's pop-up menu: the list of a combo box
//! and the list of completions (ADR 0126). It goes under what it pops up from, or above it where
//! there is more room, at most ten rows in a frame, in the colors of text fields, the cursor's
//! row in those of the focus, with a scroll bar where the rows do not all fit; its rows scroll as
//! vim's window shows lines. What a row says and what the keys do are its owner's.

use std::cell::{Cell, RefCell};

use noc_scroll::scrollbar::{self, Bar};
use ratatui::Frame;
use ratatui::layout::{Position, Rect};
use ratatui::style::Style;
use ratatui::text::{Line, Span};
use ratatui::widgets::{Block, BorderType, Borders, Clear};

use super::mouse::Drawn;
use super::scroll::Window;
use super::spinner::Shine;
use super::theme::Theme;
use super::window::{self, Callout, Colors, pop_up};

/// Rows the list shows at most.
const MAX_ROWS: usize = 10;
/// Blank cells on either side of a row, inside the frame, as vim's pop-up menu leaves.
pub(crate) const PAD: u16 = 1;

/// The rows on screen, as vim's window shows lines, and where the last render drew them.
#[derive(Debug)]
pub(crate) struct PopUpList {
    rows: usize,
    window: Cell<Window>,
    /// Rows the last render showed; before one, as many as show at most.
    page: Cell<usize>,
    /// The rows scroll to the cursor, until the thumb of the scroll bar or a click holds them.
    follow: bool,
    drawn: RefCell<Drawn>,
    bar: Cell<Option<Bar>>,
}

impl PopUpList {
    /// A list of `rows` rows, from the first.
    pub(crate) fn new(rows: usize) -> Self {
        Self {
            rows,
            window: Cell::default(),
            page: Cell::new(rows.clamp(1, MAX_ROWS)),
            follow: true,
            drawn: RefCell::default(),
            bar: Cell::default(),
        }
    }

    /// Rows the list shows, as far as the page keys go.
    pub(crate) fn shown(&self) -> usize {
        self.page.get()
    }

    /// Ctrl+f (`down`) and Ctrl+b, `pages` times: scrolls and moves `cursor` as vim's window
    /// does (see [`Window::page`]).
    pub(crate) fn page(&mut self, down: bool, pages: usize, cursor: &mut usize) {
        let page = self.page.get();
        self.window
            .get_mut()
            .page(down, pages, cursor, self.rows, page);
    }

    /// Shows the rows from `top`, where the thumb of the scroll bar was dragged: `cursor` moves
    /// to stay on screen, as in vim's window; with none, the rows stay there until the next
    /// [`follow`](Self::follow).
    pub(crate) fn scroll_to(&mut self, top: usize, cursor: Option<&mut usize>) {
        let page = self.page.get();
        let mut free = top;
        let held = cursor.is_none();
        let cursor = cursor.unwrap_or(&mut free);
        self.window
            .get_mut()
            .scroll_to(top, cursor, self.rows, page);
        self.follow = !held;
    }

    /// Scrolls to the cursor again at the next render, after the thumb or a click held the rows.
    pub(crate) fn follow(&mut self) {
        self.follow = true;
    }

    /// Keeps the rows where they are until the next [`follow`](Self::follow): a click put the
    /// cursor on a row on screen, and the second click of a double click must find it there.
    pub(crate) fn hold(&mut self) {
        self.follow = false;
    }

    /// The scroll bar of the last render, for the mouse.
    pub(crate) fn bar(&self) -> Option<Bar> {
        self.bar.get()
    }

    /// Whether the last render drew the list over `at`, its frame too.
    pub(crate) fn contains(&self, at: Position) -> bool {
        self.drawn.borrow().frame.contains(at)
    }

    /// Where the last render drew the list, its frame too; empty where it did not fit.
    pub(crate) fn frame(&self) -> Rect {
        self.drawn.borrow().frame
    }

    /// The row the last render drew at `at`.
    pub(crate) fn row_at(&self, at: Position) -> Option<usize> {
        self.drawn.borrow().row_at(at)
    }

    /// Draws the list from `anchor` within `area`, at least `width` cells wide with its frame
    /// and its [`PAD`], and as wide as `anchor`, on its column where it fits: in the colors of
    /// text fields of `colors`, `cursor`'s row in those of the choice under the cursor (see
    /// [`Colors::selected_style`]), its blanks too. `row` gives the text of a row, in as many
    /// cells as it says, in the style it gives.
    pub(crate) fn render(
        &self,
        frame: &mut Frame<'_>,
        (anchor, area): (Rect, Rect),
        width: u16,
        cursor: Option<usize>,
        (colors, theme): (Colors, &Theme),
        mut row: impl FnMut(usize, usize, Style) -> Vec<Span<'static>>,
    ) {
        let Some(inner) = self.draw_frame(frame, (anchor, area), width, self.rows, colors) else {
            return;
        };
        let outer = self.frame();
        let body = colors.input_style();
        let mut drawn = self.drawn.borrow_mut();
        let page = usize::from(inner.height).max(1);
        self.page.set(page);
        let mut window = self.window.get();
        match cursor.filter(|_| self.follow) {
            Some(mut cursor) => window.follow(&mut cursor, self.rows, page),
            None => window.clamp(self.rows, page),
        }
        self.window.set(window);
        let top = window.top();
        let bar = Rect::new(outer.right() - 1, inner.y, 1, inner.height);
        let position = (self.rows, page, top);
        let glyphs = theme.glyphs.scroll_bar;
        self.bar
            .set(scrollbar::render(frame, bar, position, body, glyphs));
        for (offset, index) in (top..self.rows).take(page).enumerate() {
            let style = if Some(index) == cursor {
                colors.selected_style()
            } else {
                body
            };
            let y = inner.y + u16::try_from(offset).unwrap_or(0);
            let line = Rect::new(inner.x, y, inner.width, 1);
            let room = usize::from(inner.width.saturating_sub(2 * PAD));
            let mut spans = vec![Span::styled(" ".repeat(usize::from(PAD)), style)];
            spans.extend(row(index, room, style));
            frame.render_widget(Line::from(spans).style(style), line);
            drawn.rows.push((index, line));
        }
    }

    /// Draws the list as [`render`](Self::render) places it, with a skeleton in place of its rows,
    /// which are still to come, and no scroll bar: a faint bar on each row where a name will
    /// start, which `shine`, if any, crosses (ADR 0037).
    pub(crate) fn render_skeleton(
        &self,
        frame: &mut Frame<'_>,
        place: (Rect, Rect),
        width: u16,
        (colors, theme): (Colors, &Theme),
        shine: Option<Shine<'_>>,
    ) {
        let Some(inner) = self.draw_frame(frame, place, width, self.rows, colors) else {
            return;
        };
        let looks = (theme, colors.input_style());
        window::draw_skeleton(frame, padded(inner), looks, shine, false);
    }

    /// Draws the list as [`render`](Self::render) places it, with a callout of `kind` that says
    /// `text` in place of its rows, its bars in the blanks on either side (ADR 0148).
    pub(crate) fn render_callout(
        &self,
        frame: &mut Frame<'_>,
        place: (Rect, Rect),
        width: u16,
        (kind, text): (Callout, String),
        (colors, theme): (Colors, &Theme),
    ) {
        let (anchor, area) = place;
        let outer = width.max(anchor.width).min(area.width);
        let room = outer.saturating_sub(2 + 2 * PAD);
        let callout = kind.wrap(&text, usize::from(room));
        let rows = usize::from(callout.height());
        let Some(inner) = self.draw_frame(frame, place, width, rows, colors) else {
            return;
        };
        let styles = (colors.input_style(), colors.mark);
        callout.draw(frame, padded(inner), styles, theme);
    }

    /// Draws the frame of the list from `anchor` within `area`, as [`render`](Self::render) says,
    /// and forgets where the last render drew its rows and its scroll bar. Returns the room inside
    /// it, if it fits.
    fn draw_frame(
        &self,
        frame: &mut Frame<'_>,
        (anchor, area): (Rect, Rect),
        width: u16,
        rows: usize,
        colors: Colors,
    ) -> Option<Rect> {
        let mut drawn = self.drawn.borrow_mut();
        *drawn = Drawn::default();
        self.bar.set(None);
        let height = u16::try_from(rows.min(MAX_ROWS)).unwrap_or(0) + 2;
        let width = width.max(anchor.width);
        let x = anchor.x.min(area.right().saturating_sub(width)).max(area.x);
        let outer = pop_up(anchor, area, x, (width, height));
        if !window::fits(outer) {
            return None;
        }
        drawn.frame = outer;
        frame.render_widget(Clear, outer);
        let block = Block::new()
            .borders(Borders::ALL)
            .border_type(BorderType::Plain)
            .style(colors.input_style());
        let inner = block.inner(outer);
        frame.render_widget(block, outer);
        Some(inner)
    }
}

/// The room of the rows inside the frame, without the blank on either side.
fn padded(inner: Rect) -> Rect {
    Rect {
        x: inner.x + PAD,
        width: inner.width.saturating_sub(2 * PAD),
        ..inner
    }
}
