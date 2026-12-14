//! Callouts: what a window says apart from the rest, such as that a search stopped at its limit
//! or why it cannot run. As a marked row of a panel, bars on either side of it and a background
//! under it that keeps the colors of its text, in a color of its kind; and its icon in front of
//! it.

use ratatui::Frame;
use ratatui::layout::Rect;
use ratatui::style::Style;
use ratatui::text::{Line, Span};
use unicode_segmentation::UnicodeSegmentation as _;

use crate::tui::cells::{self, Align, Cut};
use crate::tui::glyphs;
use crate::tui::theme::Theme;

/// What a callout says, which its colors and its icon show.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Callout {
    /// Something to know, such as that nothing matches.
    Info,
    /// Good news, such as that a checksum matches.
    Success,
    /// Something to heed, such as that a search stopped at its limit.
    Warning,
    /// Something went wrong, such as why a search cannot run.
    Error,
}

impl Callout {
    /// Wraps the message in the room inside the margins, leaving the icon on the first row.
    pub(crate) fn wrap(self, text: &str, width: usize) -> WrappedCallout {
        let room = callout_width(width);
        let lines = if room == 0 {
            vec![String::new()]
        } else {
            cells::wrap(text, room)
        };
        WrappedCallout { kind: self, lines }
    }

    /// The icon in front of its text.
    fn icon(self, theme: &Theme) -> char {
        let icons = theme.glyphs.callouts;
        match self {
            Self::Info => icons.info,
            Self::Success => icons.success,
            Self::Warning => icons.warning,
            Self::Error => icons.error,
        }
    }
}

/// Cells in front of the text of a callout, after the margin where its bar is: a blank, its
/// icon, and a blank.
const LEAD: usize = 3;

/// The cells that a callout leaves its text in the room inside a window `width` cells across.
pub(crate) fn callout_width(width: usize) -> usize {
    width.saturating_sub(LEAD)
}

/// The cells across the room inside a window that a callout needs to show `text` whole.
pub(crate) fn callout_cells(text: &str) -> usize {
    LEAD + cells::width(text)
}

/// The same lines determine how much space to reserve and where the next widget starts.
pub(crate) struct WrappedCallout {
    kind: Callout,
    lines: Vec<String>,
}

impl WrappedCallout {
    pub(crate) fn height(&self) -> u16 {
        u16::try_from(self.lines.len()).unwrap_or(u16::MAX)
    }

    /// The lines that fit, with a cut mark where further rows would be hidden.
    pub(crate) fn lines(
        &self,
        (width, height): (usize, u16),
        (style, mark): (Style, Style),
        theme: &Theme,
    ) -> Vec<Line<'static>> {
        let (bar, _) = theme.callout(self.kind);
        let room = callout_width(width);
        let fit = (Align::Left, Cut::End);
        let limit = usize::from(height);
        self.lines
            .iter()
            .take(limit)
            .enumerate()
            .map(|(index, text)| {
                let icon = if index == 0 {
                    self.kind.icon(theme)
                } else {
                    ' '
                };
                let mut spans = vec![
                    Span::styled(" ", style),
                    Span::styled(icon.to_string(), style.patch(bar)),
                    Span::styled(" ", style),
                ];
                let marks = theme.glyphs.marks;
                if index + 1 == limit && self.lines.len() > limit && room > 0 {
                    spans.push(Span::styled(before_mark(text, room - 1), style));
                    spans.push(Span::styled(marks.after, style.patch(mark)));
                } else {
                    spans.extend(cells::fitted(text, room, fit, (style, mark), marks).spans);
                }
                Line::from(spans).style(style)
            })
            .collect()
    }

    /// Draws as many rows as fit in `area`, with bars in the margins on either side.
    pub(crate) fn draw(
        &self,
        frame: &mut Frame<'_>,
        mut area: Rect,
        styles: (Style, Style),
        theme: &Theme,
    ) {
        area.height = area.height.min(self.height());
        let lines = self.lines((usize::from(area.width), area.height), styles, theme);
        for (y, line) in (area.y..).zip(lines) {
            let row = Rect {
                y,
                height: 1,
                ..area
            };
            frame.render_widget(line, row);
        }
        mark_callout(frame, area, self.kind, theme);
    }
}

/// Ratatui draws whole graphemes. Counting their code points separately can hide the cut mark.
fn before_mark(text: &str, mut room: usize) -> String {
    let mut head = String::new();
    for grapheme in text.graphemes(true) {
        let Some(left) = room.checked_sub(cells::width(grapheme)) else {
            break;
        };
        head.push_str(grapheme);
        room = left;
    }
    head.push_str(&" ".repeat(room));
    head
}

/// Marks the rows of `area`, a part of the room inside a window as wide as it, as a callout of
/// `kind`: its bars in the margins on either side of them, and its background across them and
/// both margins.
pub(crate) fn mark_callout(frame: &mut Frame<'_>, area: Rect, kind: Callout, theme: &Theme) {
    let (bar, tint) = theme.callout(kind);
    let across = Rect {
        x: area.x.saturating_sub(1),
        width: area.width.saturating_add(2),
        ..area
    }
    .intersection(frame.area());
    let (start, end) = (
        glyphs::MARKED_ROW.to_string(),
        glyphs::CALLOUT_END.to_string(),
    );
    let buffer = frame.buffer_mut();
    for y in across.top()..across.bottom() {
        buffer.set_string(across.x, y, &start, bar);
        if across.width > 1 {
            buffer.set_string(across.right() - 1, y, &end, bar);
        }
    }
    buffer.set_style(across, tint);
}

#[cfg(test)]
mod tests {
    use ratatui::Terminal;
    use ratatui::backend::TestBackend;

    use super::*;
    use crate::tui::theme::ColorDepth;
    use crate::tui::window::{Colors, draw_box};

    #[test]
    fn an_emoji_before_the_cut_leaves_the_last_cell_for_the_mark() {
        let theme = Theme::terminal();
        let styles = (theme.dialog, theme.truncated_dialog);
        let mut terminal = Terminal::new(TestBackend::new(10, 1)).unwrap();
        let note = Callout::Info.wrap("a#\u{fe0f}b next", 8);
        terminal
            .draw(|frame| note.draw(frame, Rect::new(1, 0, 8, 1), styles, &theme))
            .unwrap();
        let buffer = terminal.backend().buffer();
        assert_eq!(buffer[(7, 0)].symbol(), "b");
        assert_eq!(buffer[(8, 0)].symbol(), theme.glyphs.marks.after);
    }

    #[test]
    fn a_callout_keeps_the_colors_of_its_text_between_its_bars_after_its_icon_on_its_background() {
        let theme = Theme::by_name("noon-dark", ColorDepth::TrueColor).unwrap();
        let mut terminal = Terminal::new(TestBackend::new(30, 6)).unwrap();
        let warning = Callout::Warning.wrap("a warning far too long goes on", 20);
        let mut inner = Rect::default();
        terminal
            .draw(|frame| {
                let colors = Colors::plain(&theme);
                inner = draw_box(frame, frame.area(), (24, 4), "Box", colors, &theme);
                let styles = (theme.dialog, theme.truncated_dialog);
                warning.draw(frame, inner, styles, &theme);
            })
            .unwrap();
        let buffer = terminal.backend().buffer();
        let (bar, tint) = theme.callout(Callout::Warning);
        let row = |y: u16| -> String {
            (inner.x - 2..inner.right() + 2)
                .map(|x| buffer[(x, y)].symbol())
                .collect()
        };
        assert_eq!(row(inner.y), "║▌ ! a warning far too▐║");
        assert_eq!(row(inner.y + 1), "║▌   long goes on     ▐║");
        let (left, right) = (inner.x - 1, inner.right());
        for y in [inner.y, inner.y + 1] {
            for x in [left, right] {
                let cell = &buffer[(x, y)];
                assert_eq!(
                    (cell.fg, cell.bg),
                    (bar.fg.unwrap(), tint.bg.unwrap()),
                    "bars"
                );
            }
            assert_eq!(
                buffer[(inner.x + 3, y)].fg,
                theme.dialog.fg.unwrap(),
                "the text's colors"
            );
            assert_eq!(
                buffer[(right + 1, y)].bg,
                theme.dialog.bg.unwrap(),
                "not the frame"
            );
        }
        assert_eq!(
            buffer[(inner.x + 1, inner.y)].fg,
            bar.fg.unwrap(),
            "the icon"
        );
    }
}
