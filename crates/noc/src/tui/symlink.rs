//! A name with the path stored in a symlink, shared by the panel status and Attributes.

use ratatui::style::Style;
use ratatui::text::Span;

use super::cells::{self, Align, Cut, MIN_CUT, Marks};
use super::theme::Theme;
use crate::i18n::fl;

#[derive(Debug, Default)]
pub(crate) struct Name {
    text: String,
    /// Byte offsets of the arrow, including the spaces around it.
    arrow: Option<(usize, usize)>,
    pub(crate) icon: String,
    pub(crate) marker: String,
    pub(crate) link_style: Style,
    pub(crate) target_style: Style,
}

impl Name {
    pub(crate) fn plain(text: String) -> Self {
        Self {
            text,
            ..Self::default()
        }
    }

    pub(crate) fn linked(name: &str, target: &str, theme: &Theme) -> Self {
        let text = fl!(
            "symlink-name",
            name = name,
            arrow = theme.glyphs.link_arrow,
            target = target
        );
        // Only style the parts where the translation keeps the name first and the target last.
        let start = text.len().saturating_sub(target.len());
        let arrow = (text.starts_with(name) && text.ends_with(target) && name.len() <= start)
            .then_some((name.len(), start));
        Self {
            text,
            arrow,
            ..Self::default()
        }
    }

    pub(crate) fn text(&self) -> &str {
        &self.text
    }

    /// Share the room between the name and the path, keeping the start of the name and the end
    /// of the path. With too little room for both, show just the name.
    pub(crate) fn fit(
        &self,
        width: usize,
        (style, mark): (Style, Style),
        marks: Marks,
    ) -> Vec<Span<'static>> {
        let end = (Align::Left, Cut::End);
        let name_style = style.patch(self.link_style);
        let fit_name = |name, room| cells::fitted(name, room, end, (name_style, mark), marks).spans;
        let Some((from, to)) = self.arrow else {
            return fit_name(&self.text, width);
        };
        let name = &self.text[..from];
        let arrow = &self.text[from..to];
        let target = &self.text[to..];
        let (name_width, target_width) = (cells::width(name), cells::width(target));
        let fixed = cells::width(arrow) + cells::width(&self.icon) + cells::width(&self.marker);
        let room = width.saturating_sub(fixed);
        if MIN_CUT.min(name_width) + MIN_CUT.min(target_width) > room {
            return fit_name(name, width);
        }
        let (name_room, target_room) = cells::evenly(room, (name_width, target_width));
        let target_style = style.patch(self.target_style);
        let mut spans = fit_name(name, name_room);
        spans.push(Span::styled(arrow.to_owned(), Theme::icon(style)));
        spans.push(Span::styled(self.icon.clone(), Theme::icon(target_style)));
        let fitted = cells::fit_cut(target, target_room, Align::Left, Cut::Start);
        spans.extend(cells::spans(fitted, (target_style, mark), marks));
        spans.push(Span::styled(self.marker.clone(), target_style));
        cells::fit_spans(spans, width, (style, mark), marks)
    }
}
