//! Tabs in the title of a window: on the line of its frame, before its right corner, the number
//! and the label of each tab between `╡` and `╞`, faint on the window's body, the one that shows
//! as a cursor without the focus (ADR 0159, ADR 0163); and the title, the name of the tab that
//! shows, and its label, centered on the window as titles are, as `Find · Files and dirs · fd`
//! (ADR 0156). Alt and the number of a tab show it, its number being its letter, as the digits of
//! the categories of the Configuration dialog are; the tabs take no focus. Whoever holds them draws
//! them over the frame that `window::draw_box` drew, and gives them the keys and the clicks that
//! switch them.

use std::cell::RefCell;

use ratatui::Frame;
use ratatui::layout::{Position, Rect};
use ratatui::style::Style;
use ratatui::text::{Line, Span};
use ratatui::widgets::Clear;

use super::cells;
use super::glyphs;
use super::tabs::tab_spans;
use super::theme::Theme;
use super::window::Colors;

/// The tabs, and the one that shows.
#[derive(Debug)]
pub(crate) struct TitleTabs {
    /// The name of each, which the title shows after it, and its label, which follows its number
    /// at the end of the line and the name in the title: `Files and dirs` and `fd`.
    tabs: Vec<(String, String)>,
    active: usize,
    /// Where each tab was drawn last, by its index, for the mouse.
    spots: RefCell<Vec<(usize, Rect)>>,
}

impl TitleTabs {
    /// Tabs of the names and labels `tabs`, of which `active` shows.
    pub(crate) fn new(tabs: &[(String, String)], active: usize) -> Self {
        let clean = |text: &str| cells::sanitize(text.as_bytes());
        Self {
            tabs: (tabs.iter())
                .map(|(name, label)| (clean(name), clean(label)))
                .collect(),
            active: active.min(tabs.len().saturating_sub(1)),
            spots: RefCell::new(Vec::new()),
        }
    }

    /// The index of the tab that shows.
    pub(crate) fn active(&self) -> usize {
        self.active
    }

    /// How many tabs there are.
    pub(crate) fn len(&self) -> usize {
        self.tabs.len()
    }

    /// Shows the tab at `index`; whether that changed which one shows.
    pub(crate) fn select(&mut self, index: usize) -> bool {
        if index >= self.tabs.len() || index == self.active {
            return false;
        }
        self.active = index;
        true
    }

    /// Shows the next tab, or the one before, round; whether that changed which one shows.
    pub(crate) fn step(&mut self, forward: bool) -> bool {
        let count = self.tabs.len().max(1);
        let index = if forward {
            (self.active + 1) % count
        } else {
            (self.active + count - 1) % count
        };
        self.select(index)
    }

    /// The tab whose number is the digit `c`, as Alt and it show it.
    pub(crate) fn with_number(&self, c: char) -> Option<usize> {
        let index = usize::try_from(c.to_digit(10)?).ok()?.checked_sub(1)?;
        (index < self.tabs.len()).then_some(index)
    }

    /// The digits of the tabs, as their letters, for the first nine.
    #[cfg(test)]
    pub(crate) fn numbers(&self) -> impl Iterator<Item = char> {
        let digit = |number| char::from_digit(u32::try_from(number).ok()?, 10);
        (1..=self.tabs.len().min(9)).filter_map(digit)
    }

    /// The tab drawn at `at` at the last render.
    pub(crate) fn at(&self, at: Position) -> Option<usize> {
        (self.spots.borrow().iter())
            .find(|(_, area)| area.contains(at))
            .map(|&(index, _)| index)
    }

    /// Draws the tabs and `title` on the top line of the frame around `inner`, the room inside a
    /// box that `window::draw_box` drew, in place of the title it drew there: the tabs before the
    /// right corner, `╡ 1 fd │ 2 rg ╞`, faint on the window's body, the one that shows as a cursor
    /// without the focus, each number in the color of letters; the title, the name of that tab, and
    /// its label, as many of them as fit before the tabs with a cell of the frame's line on either
    /// side, centered on the window as a title is, or as near as the tabs leave, and the `dots` of
    /// a wait in front of them, if any. Keeps where each tab is for the mouse.
    pub(crate) fn render(
        &self,
        frame: &mut Frame<'_>,
        inner: Rect,
        title: &str,
        dots: Option<(char, Style)>,
        (colors, theme): (Colors, &Theme),
    ) {
        let mut spots = self.spots.borrow_mut();
        spots.clear();
        if inner.y == 0 {
            return;
        }
        // Between the corners of the frame, a cell of padding and one of border from `inner`.
        let line = Rect::new(inner.x.saturating_sub(1), inner.y - 1, inner.width + 2, 1);
        let line = line.intersection(frame.area());
        let lines = theme.lines();
        let room = usize::from(line.width);
        // The title the frame drew goes whole, its bold too, which a style drawn over it keeps.
        frame.render_widget(Clear, line);
        let frame_line = Line::styled(lines.horizontal.to_string().repeat(room), colors.body);
        frame.render_widget(frame_line, line);
        let bold = colors.title.bold();
        let cell = |c: char, style| (None, vec![Span::styled(c.to_string(), style)]);
        // The tab that shows as the cursor of a list without the focus, chosen as its row is; with
        // the focus's colors where the body is not the plain dialog's, which has none of that.
        // The others faint on the body. Their numbers are letters (ADR 0033).
        let unfocused = theme.unfocused_cursor(colors.body);
        let (shown, on_focus) = if unfocused == colors.body {
            (colors.focused.bold(), true)
        } else {
            (unfocused.bold(), false)
        };
        let shown = (shown, shown.patch(colors.hotkey_style(on_focus)));
        let faint = colors.faint_style();
        let others = (faint, colors.body.patch(colors.hotkey_style(false)));
        let mut tabs = vec![cell(lines.tab_ends.0, colors.body)];
        for (index, (_, label)) in self.tabs.iter().enumerate() {
            if index > 0 {
                tabs.push(cell(glyphs::COLUMN, colors.body));
            }
            let styles = if index == self.active { shown } else { others };
            let name = vec![Span::styled(label.clone(), styles.0)];
            tabs.push((Some(index), tab_spans(index, styles, name)));
        }
        tabs.push(cell(lines.tab_ends.1, colors.body));
        let span_width = |spans: &[Span<'_>]| spans.iter().map(Span::width).sum::<usize>();
        let width = tabs
            .iter()
            .map(|(_, spans)| span_width(spans))
            .sum::<usize>();
        let rest = room.saturating_sub(width);
        let mut x = line.x + u16::try_from(rest).unwrap_or(0);
        for (index, spans) in tabs {
            let cells = u16::try_from(span_width(&spans)).unwrap_or(u16::MAX);
            let spot = Rect::new(x, line.y, cells, 1).intersection(line);
            if spot.is_empty() {
                break;
            }
            frame.render_widget(Line::from(spans), spot);
            spots.extend(index.map(|index| (index, spot)));
            x = x.saturating_add(cells);
        }
        let Some((name, label)) = self.tabs.get(self.active) else {
            return;
        };
        let parts: Vec<&str> = [title, name, label]
            .into_iter()
            .filter(|part| !part.is_empty())
            .collect();
        let separator = format!(" {} ", glyphs::MODE_SEPARATOR);
        // With a blank cell on either side.
        let head_width = |shown: &[&str]| {
            let words = shown.iter().map(|part| cells::width(part)).sum::<usize>();
            words + cells::width(&separator) * shown.len().saturating_sub(1) + 2
        };
        let Some(shown) = (1..=parts.len())
            .rev()
            .map(|count| &parts[..count])
            .find(|shown| head_width(shown) + 2 <= rest)
        else {
            return;
        };
        let mut head = vec![Span::styled(" ", bold)];
        for (position, part) in shown.iter().enumerate() {
            if position > 0 {
                head.push(Span::styled(separator.clone(), colors.body));
            }
            head.push(Span::styled((*part).to_owned(), bold));
        }
        head.push(Span::styled(" ", bold));
        let width = head_width(shown);
        // Centered on the window, as the titles of the others, but short of the tabs.
        let before = ((room - width) / 2).min(rest - width - 1);
        let x = line.x + u16::try_from(before).unwrap_or(0);
        let cells = u16::try_from(width).unwrap_or(u16::MAX);
        frame.render_widget(Line::from(head), Rect::new(x, line.y, cells, 1));
        // A blank cell and the dots, as `window::draw_title_dots` draws them over a frame.
        if let Some((dots, color)) = dots
            && before >= 2
        {
            let dots = Line::from(vec![
                Span::styled(" ", bold),
                Span::styled(dots.to_string(), bold.patch(color)),
            ]);
            frame.render_widget(dots, Rect::new(x - 2, line.y, 2, 1));
        }
    }
}

#[cfg(test)]
mod tests {
    use noc_config::Borders;
    use ratatui::Terminal;
    use ratatui::backend::TestBackend;
    use ratatui::style::{Color, Modifier};

    use super::*;
    use crate::tui::theme::ColorDepth;
    use crate::tui::window::Tone;

    fn tabs() -> TitleTabs {
        let tab = |name: &str, label: &str| (name.to_owned(), label.to_owned());
        TitleTabs::new(&[tab("Files and dirs", "fd"), tab("Text", "rg")], 0)
    }

    /// The top line of a frame `width` cells wide, between its corners, as `tabs` draw it with
    /// `title` and `dots` in a plain window, and the buffer.
    fn drawn(
        tabs: &TitleTabs,
        (title, dots): (&str, Option<char>),
        width: u16,
        theme: &Theme,
    ) -> (String, Terminal<TestBackend>) {
        drawn_in(tabs, (title, dots), width, (Tone::Plain, theme))
    }

    /// As [`drawn`], in a window of `tone`.
    fn drawn_in(
        tabs: &TitleTabs,
        (title, dots): (&str, Option<char>),
        width: u16,
        (tone, theme): (Tone, &Theme),
    ) -> (String, Terminal<TestBackend>) {
        let mut terminal = Terminal::new(TestBackend::new(width, 3)).unwrap();
        let inner = Rect::new(2, 1, width - 4, 1);
        let dots = dots.map(|dots| (dots, theme.busy_dialog));
        let colors = Colors::of(theme, tone);
        terminal
            .draw(|frame| {
                // The bold title the frame draws, centered, in place of which they go.
                let top = Rect::new(1, 0, width - 2, 1);
                let drawn = Line::styled(format!(" {title} "), colors.title.bold()).centered();
                frame.render_widget(drawn, top);
                tabs.render(frame, inner, title, dots, (colors, theme));
            })
            .unwrap();
        let buffer = terminal.backend().buffer();
        let line = (1..width - 1).map(|x| buffer[(x, 0)].symbol()).collect();
        (line, terminal)
    }

    #[test]
    fn the_tabs_end_the_line_and_the_title_names_the_one_that_shows() {
        let theme = Theme::terminal();
        let line = |tabs: &TitleTabs, width| drawn(tabs, ("Find", None), width, &theme).0;
        let mut tabs = tabs();
        assert_eq!(
            line(&tabs, 56),
            "══════════ Find · Files and dirs · fd ═╡ 1 fd │ 2 rg ╞",
            "as near the middle as the tabs leave"
        );
        tabs.select(1);
        assert_eq!(
            line(&tabs, 56),
            "══════════════════ Find · Text · rg ═══╡ 1 fd │ 2 rg ╞",
            "in the middle of the window, as other titles"
        );
        tabs.select(0);
        assert_eq!(
            line(&tabs, 47),
            "═ Find · Files and dirs · fd ═╡ 1 fd │ 2 rg ╞"
        );
        // Where they do not fit, the label goes from the title, then the name, then the title.
        assert_eq!(
            line(&tabs, 46),
            "═════ Find · Files and dirs ═╡ 1 fd │ 2 rg ╞"
        );
        assert_eq!(line(&tabs, 40), "════════════════ Find ═╡ 1 fd │ 2 rg ╞");
        assert_eq!(line(&tabs, 24), "═══════╡ 1 fd │ 2 rg ╞");
        assert_eq!(
            line(&tabs, 16),
            "╡ 1 fd │ 2 rg ",
            "then the tabs lose their end"
        );
        let single = Theme::terminal().with_borders(Borders::Single);
        let (line, _) = drawn(&tabs, ("Find", None), 28, &single);
        assert_eq!(line, "──── Find ─┤ 1 fd │ 2 rg ├");
    }

    /// The colors of the cells `x` of the top line, and whether they are bold.
    fn colors(terminal: &Terminal<TestBackend>, xs: [u16; 2]) -> [(Color, Color, bool); 2] {
        xs.map(|x| {
            let cell = &terminal.backend().buffer()[(x, 0)];
            (cell.fg, cell.bg, cell.modifier.contains(Modifier::BOLD))
        })
    }

    #[test]
    fn the_tab_that_shows_is_as_a_cursor_without_the_focus_the_others_on_the_window() {
        let theme = Theme::by_name("catppuccin-mocha", ColorDepth::TrueColor).unwrap();
        let (_, terminal) = drawn(&tabs(), ("Find", None), 56, &theme);
        let buffer = terminal.backend().buffer();
        let fd = crate::tui::mouse::find(buffer, "1 fd");
        let rg = crate::tui::mouse::find(buffer, "2 rg");
        let (text, mauve) = (Color::Rgb(0xcd, 0xd6, 0xf4), Color::Rgb(0xcb, 0xa6, 0xf7));
        let (dialog, mantle) = (Color::Rgb(0x31, 0x32, 0x44), Color::Rgb(0x18, 0x18, 0x25));
        let overlay1 = Color::Rgb(0x7f, 0x84, 0x9c);
        // On mantle, as the cursor of a list without the focus; the other's name faint, as
        // brackets; the numbers in the color of letters.
        assert_eq!(
            colors(&terminal, [fd.x, fd.x + 2]),
            [(mauve, mantle, true), (text, mantle, true)]
        );
        assert_eq!(
            colors(&terminal, [rg.x, rg.x + 2]),
            [(mauve, dialog, false), (overlay1, dialog, false)]
        );
        assert_eq!(
            colors(&terminal, [rg.x - 2, fd.x - 2]),
            [(text, dialog, false); 2],
            "│ and ╡"
        );
    }

    #[test]
    fn the_tab_that_shows_in_mc_classic_is_on_white_but_in_a_warning_and_a_click_finds_a_tab() {
        let theme = Theme::mc_classic();
        let mut tabs = tabs();
        let (_, terminal) = drawn(&tabs, ("Find", None), 56, &theme);
        let buffer = terminal.backend().buffer();
        let fd = crate::tui::mouse::find(buffer, "1 fd");
        let rg = crate::tui::mouse::find(buffer, "2 rg");
        // `╡ 1 fd │ 2 rg ╞`: the one that shows on the white of a cursor without the focus, apart
        // from the cyan of the focus, the other and what parts them on the gray of dialogs, its
        // name faint, every number in the blue of letters.
        assert_eq!(
            colors(&terminal, [fd.x, fd.x + 2]),
            [
                (Color::Blue, Color::White, true),
                (Color::Black, Color::White, true)
            ]
        );
        assert_eq!(
            colors(&terminal, [rg.x, rg.x + 2]),
            [
                (Color::Blue, Color::Gray, false),
                (Color::DarkGray, Color::Gray, false)
            ]
        );
        assert_eq!(
            colors(&terminal, [rg.x - 2, fd.x - 2]),
            [(Color::Black, Color::Gray, false); 2],
            "│ and ╡"
        );
        // A warning has no such background: the focus's colors, as a button with it.
        let (_, warning) = drawn_in(&tabs, ("Find", None), 56, (Tone::Warning, &theme));
        let focused = theme.warning_button_focused;
        let [(_, bg, bold), (fg, ..)] = colors(&warning, [fd.x, fd.x + 2]);
        assert_eq!(
            (fg, bg, bold),
            (focused.fg.unwrap(), focused.bg.unwrap(), true)
        );
        // A click finds the tab under it, its blanks too; the title and the frame none.
        assert_eq!(tabs.at(Position::new(rg.x - 1, 0)), Some(1));
        assert_eq!(
            tabs.at(Position::new(rg.x - 2, 0)),
            None,
            "the line between"
        );
        assert_eq!(tabs.at(fd), Some(0));
        assert_eq!(tabs.at(crate::tui::mouse::find(buffer, "Find")), None);
        assert_eq!(tabs.numbers().collect::<Vec<_>>(), ['1', '2']);
        assert_eq!(
            (tabs.with_number('2'), tabs.with_number('1')),
            (Some(1), Some(0))
        );
        assert_eq!((tabs.with_number('3'), tabs.with_number('0')), (None, None));
        assert!(tabs.select(1) && !tabs.select(1) && !tabs.select(2));
        assert!(tabs.step(true) && tabs.active() == 0, "round");
        assert!(tabs.step(false) && tabs.active() == 1);
        // The separators alike, the first where the frame drew its bold title.
        let (_, terminal) = drawn(&tabs, ("Find", None), 56, &theme);
        let buffer = terminal.backend().buffer();
        let dots: Vec<Modifier> = (0..56)
            .map(|x| &buffer[(x, 0)])
            .filter(|cell| cell.symbol() == glyphs::MODE_SEPARATOR.to_string())
            .map(|cell| cell.modifier)
            .collect();
        assert_eq!(dots, [Modifier::empty(); 2]);
        assert_eq!(tabs.len(), 2);
    }

    #[test]
    fn the_dots_of_a_wait_go_in_front_of_the_title() {
        let theme = Theme::terminal();
        let (line, _) = drawn(&tabs(), ("Find", Some('|')), 56, &theme);
        assert_eq!(
            line,
            "════════ | Find · Files and dirs · fd ═╡ 1 fd │ 2 rg ╞"
        );
        let (line, _) = drawn(&tabs(), ("Find", Some('|')), 47, &theme);
        assert_eq!(
            line, "═ Find · Files and dirs · fd ═╡ 1 fd │ 2 rg ╞",
            "no room"
        );
    }
}
