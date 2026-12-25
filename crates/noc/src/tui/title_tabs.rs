//! Tabs at the right of a window's title, between `╡` and `╞`, faint on the window's body, the
//! one that shows as a cursor without the focus (ADR 0159, ADR 0163). Alt and a tab's number or
//! the letter marked in its label show it. With numbered tabs the title also names the tab that
//! shows (ADR 0156). Attributes uses letters and keeps its title (ADR 0194).

use std::cell::RefCell;

use ratatui::Frame;
use ratatui::layout::{Position, Rect};
use ratatui::style::Style;
use ratatui::text::{Line, Span};
use ratatui::widgets::Clear;

use super::cells;
use super::glyphs;
use super::label::Label;
use super::tabs::tab_spans;
use super::theme::Theme;
use super::window::Colors;

#[derive(Debug)]
enum Tabs {
    /// The name of each, which the title shows after it, and its label, which follows its number
    /// at the end of the line and the name in the title: `Files and dirs` and `fd`.
    Numbered(Vec<(String, String)>),
    Lettered(Vec<Label>),
}

/// The tabs, and the one that shows.
#[derive(Debug)]
pub(crate) struct TitleTabs {
    tabs: Tabs,
    active: usize,
    /// Where each tab was drawn last, by its index, for the mouse.
    spots: RefCell<Vec<(usize, Rect)>>,
}

impl TitleTabs {
    /// Tabs of the names and labels `tabs`, of which `active` shows.
    pub(crate) fn new(tabs: &[(String, String)], active: usize) -> Self {
        let clean = |text: &str| cells::sanitize(text.as_bytes());
        let numbered = (tabs.iter())
            .map(|(name, label)| (clean(name), clean(label)))
            .collect();
        Self {
            tabs: Tabs::Numbered(numbered),
            active: active.min(tabs.len().saturating_sub(1)),
            spots: RefCell::new(Vec::new()),
        }
    }

    /// Tabs with a letter marked by `&` in each label. The window keeps its own title.
    pub(crate) fn lettered(labels: &[String], active: usize) -> Self {
        let tabs = labels
            .iter()
            .map(|text| {
                let mut label = Label::parse(&cells::sanitize(text.as_bytes()));
                label.hotkey = label.hotkey.filter(|(_, c)| !c.is_ascii_digit());
                label
            })
            .collect();
        Self {
            tabs: Tabs::Lettered(tabs),
            active: active.min(labels.len().saturating_sub(1)),
            spots: RefCell::new(Vec::new()),
        }
    }

    /// The index of the tab that shows.
    pub(crate) fn active(&self) -> usize {
        self.active
    }

    /// How many tabs there are.
    pub(crate) fn len(&self) -> usize {
        match &self.tabs {
            Tabs::Numbered(tabs) => tabs.len(),
            Tabs::Lettered(labels) => labels.len(),
        }
    }

    /// Shows the tab at `index`; whether that changed which one shows.
    pub(crate) fn select(&mut self, index: usize) -> bool {
        if index >= self.len() || index == self.active {
            return false;
        }
        self.active = index;
        true
    }

    /// Shows the next tab, or the one before, round; whether that changed which one shows.
    pub(crate) fn step(&mut self, forward: bool) -> bool {
        let count = self.len().max(1);
        let index = if forward {
            (self.active + 1) % count
        } else {
            (self.active + count - 1) % count
        };
        self.select(index)
    }

    /// The tab whose number is the digit `c`, as Alt and it show it.
    pub(crate) fn with_number(&self, c: char) -> Option<usize> {
        let Tabs::Numbered(tabs) = &self.tabs else {
            return None;
        };
        let index = usize::try_from(c.to_digit(10)?).ok()?.checked_sub(1)?;
        (index < tabs.len()).then_some(index)
    }

    /// The tab that Alt and `c` show.
    pub(crate) fn with_letter(&self, c: char) -> Option<usize> {
        match &self.tabs {
            Tabs::Numbered(_) => self.with_number(c),
            Tabs::Lettered(labels) => labels.iter().position(|label| label.has(c)),
        }
    }

    /// The marked letters, or the digits of the first nine numbered tabs.
    #[cfg(test)]
    pub(crate) fn letters(&self) -> impl Iterator<Item = char> {
        (0..self.len()).filter_map(|index| match &self.tabs {
            Tabs::Numbered(_) => char::from_digit(u32::try_from(index + 1).ok()?, 10),
            Tabs::Lettered(labels) => labels[index].letter(),
        })
    }

    /// The tab drawn at `at` at the last render.
    pub(crate) fn at(&self, at: Position) -> Option<usize> {
        (self.spots.borrow().iter())
            .find(|(_, area)| area.contains(at))
            .map(|&(index, _)| index)
    }

    /// The tabs and the lines between them. Only the tabs take clicks.
    fn strip(
        &self,
        room: usize,
        colors: Colors,
        theme: &Theme,
    ) -> Vec<(Option<usize>, Line<'static>)> {
        // The tab that shows as the cursor of a list without the focus, chosen as its row is; with
        // the focus's colors where the body is not the plain dialog's, which has none of that.
        let unfocused = theme.unfocused_cursor(colors.body);
        let (shown, on_focus) = if unfocused == colors.body {
            (colors.focused.bold(), true)
        } else {
            (unfocused.bold(), false)
        };
        let shown = (shown, shown.patch(colors.hotkey_style(on_focus)));
        let faint = colors.faint_style();
        let others = (faint, colors.body.patch(colors.hotkey_style(false)));
        let styles = |index| if index == self.active { shown } else { others };

        // The frame and the padding can give way to the letters on a narrow screen.
        let count = self.len();
        let gaps = count.saturating_sub(1);
        let numbered = matches!(self.tabs, Tabs::Numbered(_));
        let divided = numbered || room >= count + gaps;
        let ends = numbered || room >= count + gaps + 2;
        let cell = |c: char| (None, Line::styled(c.to_string(), colors.body));
        let mut tabs = Vec::new();
        if ends {
            tabs.push(cell(theme.lines().tab_ends.0));
        }
        let mut push = |index, spans: Vec<Span<'static>>| {
            if divided && index > 0 {
                tabs.push(cell(glyphs::COLUMN));
            }
            tabs.push((Some(index), Line::from(spans)));
        };
        match &self.tabs {
            Tabs::Numbered(tabs) => {
                for (index, (_, label)) in tabs.iter().enumerate() {
                    let styles = styles(index);
                    let name = vec![Span::styled(label.clone(), styles.0)];
                    push(index, tab_spans(index, styles, name));
                }
            }
            Tabs::Lettered(labels) => {
                let room = room - 2 * usize::from(ends) - gaps * usize::from(divided);
                let padded = room >= 3 * count;
                let room = room - 2 * count * usize::from(padded);
                let (first, rest) = if let [a, b] = labels.as_slice() {
                    cells::evenly(room, (cells::width(&a.text), cells::width(&b.text)))
                } else {
                    let each = room / count.max(1);
                    (each, each)
                };
                for (index, label) in labels.iter().enumerate() {
                    let (style, hotkey) = styles(index);
                    let space = if index == 0 { first } else { rest };
                    let short;
                    let label = if cells::width(&label.text) > space {
                        short = short_label(label, space, theme.glyphs.marks);
                        &short
                    } else {
                        label
                    };
                    let mut spans = label.spans(style, Some(hotkey), colors.mark);
                    if padded {
                        spans.insert(0, Span::styled(" ", style));
                        spans.push(Span::styled(" ", style));
                    }
                    push(index, spans);
                }
            }
        }
        if ends {
            tabs.push(cell(theme.lines().tab_ends.1));
        }
        tabs
    }

    /// Draws over the title of `window::draw_box`, centered as far as the tabs leave room, with
    /// the `dots` of a wait in front of it. Keeps where each tab is for the mouse.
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
        let lettered = matches!(self.tabs, Tabs::Lettered(_));
        let waiting = lettered && dots.is_some();
        let mut space = room;
        if lettered && !title.is_empty() {
            // Leave a cell of frame on either side of the title, or just after it with dots.
            let head = cells::width(title) + if waiting { 4 } else { 2 };
            if room >= head + self.len() {
                let margin = if waiting { 1 } else { 2 };
                space = (room - head).saturating_sub(margin).max(self.len());
            } else if waiting && room >= head {
                space = 0;
            }
        }
        let tabs = if space == 0 {
            Vec::new()
        } else {
            self.strip(space, colors, theme)
        };
        let width = tabs.iter().map(|(_, tab)| tab.width()).sum::<usize>();
        let rest = room.saturating_sub(width);
        let mut x = line.x + u16::try_from(rest).unwrap_or(0);
        for (index, tab) in tabs {
            let cells = u16::try_from(tab.width()).unwrap_or(u16::MAX);
            let spot = Rect::new(x, line.y, cells, 1).intersection(line);
            if spot.is_empty() {
                break;
            }
            frame.render_widget(tab, spot);
            spots.extend(index.map(|index| (index, spot)));
            x = x.saturating_add(cells);
        }
        let mut parts = vec![title];
        if let Tabs::Numbered(tabs) = &self.tabs {
            let Some((name, label)) = tabs.get(self.active) else {
                return;
            };
            parts.extend([name.as_str(), label.as_str()]);
        }
        parts.retain(|part| !part.is_empty());
        let separator = format!(" {} ", glyphs::MODE_SEPARATOR);
        // With a blank cell on either side.
        let head_width = |shown: &[&str]| {
            let words = shown.iter().map(|part| cells::width(part)).sum::<usize>();
            words + cells::width(&separator) * shown.len().saturating_sub(1) + 2
        };
        let margin = if lettered && !waiting { 0 } else { 2 };
        let Some(shown) = (1..=parts.len())
            .rev()
            .map(|count| &parts[..count])
            .find(|shown| head_width(shown) + margin <= rest)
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
        let before = ((room - width) / 2).min((rest - width).saturating_sub(1));
        let before = if waiting { before.max(2) } else { before };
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

/// Keep the shortcut itself when the cut would take it.
fn short_label(label: &Label, width: usize, marks: cells::Marks) -> Label {
    let fitted = cells::fit_cut(&label.text, width, cells::Align::Left, cells::Cut::End);
    let head = fitted.head.chars().count();
    if let Some((at, letter)) = label.hotkey
        && (at >= head || width < 3)
    {
        return Label {
            text: label.text.chars().skip(at).take(1).collect(),
            hotkey: Some((0, letter)),
            cut: None,
        };
    }
    Label {
        text: fitted.text(marks),
        hotkey: label.hotkey,
        cut: Some(head),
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
    fn lettered_tabs_show_their_shortcuts_and_leave_the_title_alone() {
        let tabs = TitleTabs::lettered(&["S&election".into(), "&Recursive".into()], 0);
        assert_eq!(tabs.letters().collect::<Vec<_>>(), ['e', 'r']);
        assert_eq!(tabs.with_letter('E'), Some(0));
        assert_eq!(tabs.with_letter('r'), Some(1));
        assert_eq!(tabs.with_letter('s'), None);
        assert!(('1'..='9').all(|c| tabs.with_letter(c).is_none()));
        assert_eq!(tabs.with_number('1'), None);

        let (line, terminal) = drawn(&tabs, ("Attributes", None), 41, &Theme::mc_classic());
        assert_eq!(line, "═ Attributes ═╡ Selection │ Recursive ╞");
        let buffer = terminal.backend().buffer();
        let selection = crate::tui::mouse::find(buffer, "Selection");
        let recursive = crate::tui::mouse::find(buffer, "Recursive");
        assert_eq!(
            colors(&terminal, [selection.x + 1, recursive.x]),
            [
                (Color::Blue, Color::White, true),
                (Color::Blue, Color::Gray, false)
            ]
        );
        assert_eq!(tabs.at(selection), Some(0));
        assert_eq!(tabs.at(Position::new(recursive.x - 1, 0)), Some(1));
        assert_eq!(tabs.at(Position::new(recursive.x - 2, 0)), None);
    }

    #[test]
    fn narrow_tabs_share_the_room_and_keep_both_letters_clickable() {
        let tabs = TitleTabs::lettered(&["S&election".into(), "&Recursive".into()], 1);
        let theme = Theme::terminal();
        let render = |width| drawn(&tabs, ("Attributes", None), width, &theme);
        assert_eq!(render(31).0, "═ Attributes ═╡ Sel» │ Rec» ╞");
        assert_eq!(render(25).0, "═ Attributes ═╡ e │ R ╞");
        assert_eq!(render(21).0, "═ Attributes ═╡e│R╞");
        assert_eq!(render(5).0, "e│R");
        for width in 4..=41 {
            let (line, terminal) = render(width);
            let buffer = terminal.backend().buffer();
            let letters: Vec<_> = (1..width - 1)
                .filter(|&x| buffer[(x, 0)].modifier.contains(Modifier::UNDERLINED))
                .map(|x| {
                    let cell = &buffer[(x, 0)];
                    let active = cell.modifier.contains(Modifier::BOLD);
                    (cell.symbol(), tabs.at(Position::new(x, 0)), active)
                })
                .collect();
            assert_eq!(
                letters,
                [("e", Some(0), false), ("R", Some(1), true)],
                "{line}"
            );
        }
    }

    #[test]
    fn a_wait_keeps_the_title_and_dots_even_where_the_letters_must_give_way() {
        let tabs = TitleTabs::lettered(&["S&election".into(), "&Recursive".into()], 0);
        let theme = Theme::terminal();
        let line = |width, dots| drawn(&tabs, ("Attributes", dots), width, &theme).0;
        assert_eq!(line(20, None), "══ Attributes ═e│R");
        assert_eq!(line(20, Some('|')), " | Attributes ═e│R");
        assert_eq!(line(16, None), " Attributes eR");
        assert_eq!(tabs.at(Position::new(14, 0)), Some(1));
        assert_eq!(line(16, Some('|')), " | Attributes ");
        assert_eq!(tabs.at(Position::new(14, 0)), None);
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
        assert_eq!(tabs.letters().collect::<Vec<_>>(), ['1', '2']);
        assert_eq!(tabs.with_letter('2'), Some(1));
        assert_eq!(tabs.with_letter('f'), None);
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
