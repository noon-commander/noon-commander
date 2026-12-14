//! Callouts: what a window says apart from the rest, such as that a search stopped at its limit
//! or why it cannot run. As a marked row of a panel, bars on either side of it and a background
//! under it that keeps the colors of its text, in a color of its kind; and its icon in front of
//! it.

use ratatui::Frame;
use ratatui::buffer::CellWidth as _;
use ratatui::layout::Rect;
use ratatui::style::Style;
use ratatui::widgets::Clear;
use unicode_segmentation::UnicodeSegmentation as _;

use crate::tui::cells;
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
            noc_text::wrap_with(text, room, prefix)
        };
        WrappedCallout { kind: self, lines }
    }

    /// Keeps the message on one row, cutting its end only when drawn.
    pub(crate) fn single_line(self, text: &str) -> WrappedCallout {
        WrappedCallout {
            kind: self,
            lines: vec![cells::sanitize(text.as_bytes())],
        }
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
const LEAD: u16 = 3;

/// The cells that a callout leaves its text in the room inside a window `width` cells across.
pub(crate) fn callout_width(width: usize) -> usize {
    width.saturating_sub(usize::from(LEAD))
}

/// The cells across the room inside a window that a callout needs to show `text` whole.
pub(crate) fn callout_cells(text: &str) -> usize {
    usize::from(LEAD) + cells::width(text)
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

    /// Draws as many rows as fit, marking text that runs past the right or bottom edge.
    pub(crate) fn draw(
        &self,
        frame: &mut Frame<'_>,
        mut area: Rect,
        (style, mark): (Style, Style),
        theme: &Theme,
    ) {
        area.height = area.height.min(self.height());
        let area = area.intersection(frame.area());
        frame.render_widget(Clear, area);
        let buffer = frame.buffer_mut();
        buffer.set_style(area, style);
        if area.width >= 2 && area.height > 0 {
            let (bar, _) = theme.callout(self.kind);
            buffer[(area.x + 1, area.y)]
                .set_char(self.kind.icon(theme))
                .set_style(bar);
        }
        if area.width > LEAD {
            let room = usize::from(area.width - LEAD);
            for (y, text) in (area.y..area.bottom()).zip(&self.lines) {
                let more = y + 1 == area.bottom() && self.lines.len() > usize::from(area.height);
                let (head, used) = prefix(text, room);
                let cut = more || head.len() < text.len() || used > room;
                let width = room - usize::from(cut);
                buffer.set_stringn(area.x + LEAD, y, text, width, style);
                if cut {
                    buffer[(area.right() - 1, y)]
                        .set_symbol(theme.glyphs.marks.after)
                        .set_style(mark);
                }
            }
        }
        mark_callout(frame, area, self.kind, theme);
    }
}

/// Use the same grapheme widths as `Buffer::set_stringn`; a span's width can differ.
fn prefix(text: &str, room: usize) -> (&str, usize) {
    let mut used = 0;
    for (at, grapheme) in text.grapheme_indices(true) {
        let width = usize::from(grapheme.cell_width());
        if used + width > room && at > 0 {
            return (&text[..at], used);
        }
        used += width;
    }
    (text, used)
}

/// Marks the rows of `area`, a part of the room inside a window as wide as it, as a callout of
/// `kind`: its bars in the margins on either side of them, and its background across them and
/// both margins.
fn mark_callout(frame: &mut Frame<'_>, area: Rect, kind: Callout, theme: &Theme) {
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
    fn whole_graphemes_leave_the_last_cell_for_the_mark() {
        let theme = Theme::terminal();
        let styles = (theme.dialog, theme.truncated_dialog);
        let text = "a#\u{fe0f}b next";
        for (note, last) in [
            (Callout::Info.wrap(text, 8), "b"),
            (Callout::Info.single_line(text), "b"),
            (Callout::Info.single_line("aaｶﾞbc"), " "),
        ] {
            let mut terminal = Terminal::new(TestBackend::new(10, 1)).unwrap();
            terminal
                .draw(|frame| note.draw(frame, Rect::new(1, 0, 8, 1), styles, &theme))
                .unwrap();
            let buffer = terminal.backend().buffer();
            assert_eq!(buffer[(7, 0)].symbol(), last);
            assert_eq!(buffer[(8, 0)].symbol(), theme.glyphs.marks.after);
        }
    }

    #[test]
    fn wrapping_moves_the_whole_remainder_to_the_next_row() {
        let theme = Theme::terminal();
        let styles = (theme.dialog, theme.truncated_dialog);
        let mut terminal = Terminal::new(TestBackend::new(10, 2)).unwrap();
        let note = Callout::Info.wrap("aaｶﾞbc", 8);
        terminal
            .draw(|frame| note.draw(frame, Rect::new(1, 0, 8, 2), styles, &theme))
            .unwrap();
        let buffer = terminal.backend().buffer();
        let text = |y| -> String { (4..9).map(|x| buffer[(x, y)].symbol()).collect() };
        assert_eq!(text(0).trim_end(), "aaｶﾞ");
        assert_eq!(text(1).trim_end(), "bc");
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
