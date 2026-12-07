//! The headings over the rows of the lists and over the parts of the help, one look for all.

use ratatui::text::{Line, Span};

use crate::tui::cells::{self, Align, Cut};
use crate::tui::glyphs;
use crate::tui::theme::Theme;

/// What goes in front of a heading `level` deep, as Markdown writes titles: `# `, `## `; nothing
/// 0 deep, as the groups of the location menu.
pub(crate) fn heading_mark(level: usize) -> String {
    match level {
        0 => String::new(),
        level => format!("{} ", glyphs::HEADING.to_string().repeat(level)),
    }
}

/// `heading` `level` deep in `width` cells: after its mark, faint as the brackets of boxes,
/// bold, in the color of titles, cut at its end; no line, so that none but those that join the
/// frame crosses the window.
pub(crate) fn heading_line(
    heading: &str,
    level: usize,
    width: usize,
    theme: &Theme,
) -> Line<'static> {
    let mark = heading_mark(level);
    let room = width.saturating_sub(cells::width(&mark));
    let styles = (theme.dialog_title.bold(), theme.truncated_dialog);
    let fit = (Align::Left, Cut::End);
    let mut line = cells::fitted(heading, room, fit, styles, theme.glyphs.marks);
    line.spans
        .insert(0, Span::styled(mark, theme.dialog_bracket));
    line.style(theme.dialog)
}
