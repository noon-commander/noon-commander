//! Callouts: what a window says apart from the rest, such as that a search stopped at its limit
//! or why it cannot run. As a marked row of a panel, bars on either side of it and a background
//! under it that keeps the colors of its text, in a color of its kind; and its icon in front of
//! it.

use ratatui::Frame;
use ratatui::layout::Rect;
use ratatui::style::Style;
use ratatui::text::{Line, Span};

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

/// The lines of a callout of `kind` in `width` cells of the room inside a window, one for each of
/// `lines`, which are cut at their end where too long: its icon in front of the first, in the
/// color of its kind, and blanks in front of the others, which line up under it. The text in
/// `style`, and the marks of text cut short in `mark` over it.
pub(crate) fn callout_lines(
    kind: Callout,
    lines: &[String],
    width: usize,
    (style, mark): (Style, Style),
    theme: &Theme,
) -> Vec<Line<'static>> {
    let (bar, _) = theme.callout(kind);
    let room = callout_width(width);
    let fit = (Align::Left, Cut::End);
    (lines.iter().enumerate())
        .map(|(index, text)| {
            let icon = if index == 0 { kind.icon(theme) } else { ' ' };
            let mut spans = vec![
                Span::styled(" ", style),
                Span::styled(icon.to_string(), style.patch(bar)),
                Span::styled(" ", style),
            ];
            let text = cells::fitted(text, room, fit, (style, mark), theme.glyphs.marks);
            spans.extend(text.spans);
            Line::from(spans).style(style)
        })
        .collect()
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

/// Draws a callout of `kind` on the rows of `area`, a part of the room inside a window as wide
/// as it: as many of `lines` as it has rows, as [`callout_lines`] has them, then its bar and its
/// background, as [`mark_callout`] puts them.
pub(crate) fn draw_callout(
    frame: &mut Frame<'_>,
    area: Rect,
    kind: Callout,
    lines: &[String],
    styles: (Style, Style),
    theme: &Theme,
) {
    let shown = &lines[..lines.len().min(usize::from(area.height))];
    let width = usize::from(area.width);
    for (y, line) in (area.y..).zip(callout_lines(kind, shown, width, styles, theme)) {
        let row = Rect {
            y,
            height: 1,
            ..area
        };
        frame.render_widget(line, row);
    }
    let rows = u16::try_from(shown.len()).unwrap_or(u16::MAX);
    mark_callout(
        frame,
        Rect {
            height: rows,
            ..area
        },
        kind,
        theme,
    );
}

#[cfg(test)]
mod tests {
    use ratatui::Terminal;
    use ratatui::backend::TestBackend;

    use super::*;
    use crate::tui::theme::ColorDepth;
    use crate::tui::window::{Colors, draw_box};

    #[test]
    fn a_callout_keeps_the_colors_of_its_text_between_its_bars_after_its_icon_on_its_background() {
        let theme = Theme::by_name("noon-dark", ColorDepth::TrueColor).unwrap();
        let mut terminal = Terminal::new(TestBackend::new(30, 6)).unwrap();
        let lines = ["a warning far too long".to_owned(), "goes on".to_owned()];
        let mut inner = Rect::default();
        terminal
            .draw(|frame| {
                let colors = Colors::plain(&theme);
                inner = draw_box(frame, frame.area(), (24, 4), "Box", colors, &theme);
                let styles = (theme.dialog, theme.truncated_dialog);
                draw_callout(frame, inner, Callout::Warning, &lines, styles, &theme);
            })
            .unwrap();
        let buffer = terminal.backend().buffer();
        let (bar, tint) = theme.callout(Callout::Warning);
        let row = |y: u16| -> String {
            (inner.x - 2..inner.right() + 2)
                .map(|x| buffer[(x, y)].symbol())
                .collect()
        };
        assert_eq!(row(inner.y), "║▌ ! a warning far to»▐║");
        assert_eq!(row(inner.y + 1), "║▌   goes on          ▐║");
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
