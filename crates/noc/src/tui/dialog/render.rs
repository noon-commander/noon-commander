//! Drawing a dialog and its parts.

use noc_scroll::scrollbar;
use ratatui::Frame;
use ratatui::layout::{Position, Rect};
use ratatui::text::{Line, Span};

use crate::tui::cells;
use crate::tui::label;
use crate::tui::picker::{Body, ShownRow, draw_label};
use crate::tui::spinner::{Shine, Spin};
use crate::tui::symlink::Name;
use crate::tui::theme::Theme;
use crate::tui::window::{
    self, Colors, Tone, WrappedCallout, button_line, button_spots, draw_box, draw_separator,
    draw_title_dots, gauge, ratio, right_frame, still_gauge, unknown_gauge,
};

use super::{
    Button, Dialog, Focus, Part, PickerDraw, Text, draw_field, even_lines, label_spans,
    placeholder_line,
};

struct Message<'a> {
    link: Option<&'a Name>,
    notices: Vec<WrappedCallout>,
    lines: Vec<String>,
    letter: Option<(usize, usize)>,
    separator: Option<usize>,
}

impl Message<'_> {
    fn text_rows(&self) -> usize {
        self.lines.len() + usize::from(self.link.is_some())
    }

    fn len(&self) -> usize {
        self.notices.iter().fold(self.text_rows(), |rows, notice| {
            rows + usize::from(notice.height())
        })
    }
}

impl Dialog {
    fn wrap_message(&self, width: usize) -> Message<'_> {
        if let Some(permissions) = &self.permissions {
            let notices = permissions
                .notices
                .iter()
                .map(|(kind, text)| kind.wrap(text, width))
                .collect();
            return Message {
                link: permissions.link.as_ref(),
                notices,
                lines: cells::wrap(&self.message.text, width),
                letter: None,
                separator: None,
            };
        }
        let (mut lines, letter) = if self.fields.is_empty() {
            (cells::wrap(&self.message.text, width), None)
        } else {
            self.message.wrap(width)
        };
        let separator = self.message_below_line.as_ref().map(|text| {
            let index = lines.len();
            lines.push(String::new());
            lines.extend(cells::wrap(text, width));
            index
        });
        Message {
            link: None,
            notices: Vec::new(),
            lines,
            letter,
            separator,
        }
    }

    /// Draws the lines of the message at the top of `inner`, as many as the `rest` of the
    /// dialog leaves room for, scrolled, with a scroll bar on the right of the frame in `style`
    /// when they do not all fit. Returns how many rows they took.
    fn render_message(
        &self,
        frame: &mut Frame<'_>,
        inner: Rect,
        message: Message<'_>,
        rest: u16,
        colors: Colors,
        theme: &Theme,
    ) -> u16 {
        let style = colors.body;
        // Keep Follow symlinks and the focused control ahead of the selection summary.
        let room = if self.permissions.is_some()
            && inner.height
                <= self.option_rows(usize::from(inner.width))
                    + u16::from(self.focus != Focus::Check(0))
        {
            0
        } else {
            usize::from(inner.height.saturating_sub(rest)).max(1)
        };
        let total = message.len();
        let page = total.min(room);
        // Keep the first notice in view as the name wraps, unless the user scrolled elsewhere.
        let text_rows = message.text_rows();
        let initial = if page > 0 && text_rows < total {
            (text_rows + 1).saturating_sub(page)
        } else {
            0
        };
        let offset = self.offset.get().unwrap_or(initial).min(total - page);
        self.offset.set((offset != initial).then_some(offset));
        let rows = u16::try_from(page).unwrap_or(u16::MAX).min(inner.height);
        let mut index = 0;
        for number in (offset..text_rows).take(usize::from(rows)) {
            let row = Rect::new(inner.x, inner.y + index, inner.width, 1);
            index += 1;
            let Some(text) = message.lines.get(number) else {
                if let Some(link) = message.link {
                    let width = usize::from(row.width);
                    let spans = link.fit(width, colors.body_styles(), theme.glyphs.marks);
                    frame.render_widget(Line::from(spans), row);
                }
                break;
            };
            if message.separator == Some(number) {
                draw_separator(frame, inner, row.y, colors, theme);
                continue;
            }
            let over = message
                .letter
                .filter(|&(at, _)| at == number)
                .map(|(_, column)| (column, colors.hotkey_style(false)));
            let spans = label::spans_over(text, style, over.into_iter().collect());
            frame.render_widget(Line::from(spans), row);
        }
        let mut skip = offset.saturating_sub(text_rows);
        for notice in message.notices {
            if index == rows {
                break;
            }
            let height = usize::from(notice.height());
            if skip >= height {
                skip -= height;
                continue;
            }
            let visible = notice.page(skip, rows - index);
            let area = Rect::new(inner.x, inner.y + index, inner.width, visible.height());
            visible.draw(frame, area, colors.body_styles(), theme);
            index += visible.height();
            skip = 0;
        }
        // The scroll bar takes the right edge even where the separator meets the frame.
        let bar = right_frame(inner, inner.y, rows);
        let position = (total, page, offset);
        let arrows = theme.glyphs.scroll_bar;
        self.bar
            .set(scrollbar::render(frame, bar, position, style, arrows));
        rows
    }

    /// Draws the dialog centered in `area`, with the terminal cursor in the focused field.
    pub(crate) fn render(&self, frame: &mut Frame<'_>, area: Rect, theme: &Theme) {
        self.render_with(frame, area, theme, None, (None, None));
    }

    /// Draws the dialog as [`render`](Self::render) does, with the dots of what it waits for
    /// in front of its title, as `spin` draws them.
    pub(crate) fn render_spun(
        &self,
        frame: &mut Frame<'_>,
        area: Rect,
        theme: &Theme,
        spin: &Spin,
    ) {
        self.render_with(frame, area, theme, None, (Some(spin), None));
    }

    /// Draws the dialog as [`render`](Self::render) does, with `shine` over its gauges that do
    /// not know yet how far they are.
    pub(crate) fn render_shining(
        &self,
        frame: &mut Frame<'_>,
        area: Rect,
        theme: &Theme,
        shine: Option<Shine<'_>>,
    ) {
        self.render_with(frame, area, theme, None, (None, shine));
    }

    /// Draws the dialog as [`render`](Self::render) does, but under another, which has the
    /// keys: without the terminal cursor and the open list of a combo box.
    pub(crate) fn render_under(&self, frame: &mut Frame<'_>, area: Rect, theme: &Theme) {
        self.draw_parts(frame, area, theme, None, (None, None));
    }

    /// Draws the dialog as [`render`](Self::render) does, with the lines of its picker and
    /// what goes under them as `body` says, but its title, its width, and its buttons, which
    /// are the dialog's; `row` draws a row.
    pub(crate) fn render_picker(
        &mut self,
        frame: &mut Frame<'_>,
        area: Rect,
        theme: &Theme,
        body: Body<'_>,
        row: &mut dyn FnMut(ShownRow) -> Line<'static>,
    ) {
        let Some(mut picker) = self.picker.take() else {
            self.render(frame, area, theme);
            return;
        };
        let draw = PickerDraw {
            picker: &mut picker,
            body: Some(body),
            row,
        };
        self.render_with(frame, area, theme, Some(draw), (None, None));
        self.picker = Some(picker);
    }

    /// Draws the dialog, then over it the open list of a combo box, which may go past its
    /// frame, within `area`.
    fn render_with(
        &self,
        frame: &mut Frame<'_>,
        area: Rect,
        theme: &Theme,
        picker: Option<PickerDraw<'_, '_>>,
        moving: (Option<&Spin>, Option<Shine<'_>>),
    ) {
        self.draw_parts(frame, area, theme, picker, moving);
        if let Some(cursor) = self.cursor.get() {
            frame.set_cursor_position(cursor);
        }
        if let Some(combo) = self.open_combo_box() {
            combo.render_list(frame, area, Colors::of(theme, self.tone), theme);
        }
    }

    fn draw_parts(
        &self,
        frame: &mut Frame<'_>,
        area: Rect,
        theme: &Theme,
        mut picker: Option<PickerDraw<'_, '_>>,
        (spin, shine): (Option<&Spin>, Option<Shine<'_>>),
    ) {
        let width = self.box_width(area);
        let text_width = usize::from(width.saturating_sub(4));
        let message = self.wrap_message(text_width);
        let rows = u16::try_from(message.len()).unwrap_or(u16::MAX);
        let body = picker
            .as_ref()
            .and_then(|draw| Some((&*draw.picker, draw.body.as_ref()?)));
        let picker_rows = body.map_or(0, |(picker, body)| picker.height(body, text_width));
        let fill = body.is_some_and(|(_, body)| body.fill);
        let dots = body.and_then(|(_, body)| body.dots()).or_else(|| {
            let (wait, spin) = (self.wait.as_ref()?, spin?);
            spin.wait_dots(wait)
        });
        let header = rows.saturating_add(u16::from(
            self.permissions.is_some() && self.tab() == 0 && rows > 0,
        ));
        let height = self.parts.iter().fold(header, |height, &part| {
            height.saturating_add(self.part_rows(part, text_width, picker_rows))
        });
        let colors = Colors::of(theme, self.tone);
        let buttons_label =
            (picker.as_mut()).and_then(|draw| draw.body.as_mut()?.buttons_label.take());
        // A large dialog keeps its size; rows that fill the room make another as tall as the
        // screen.
        let size = if self.large {
            (width, window::large(area).1)
        } else if fill {
            (width, u16::MAX)
        } else {
            // On shorter screens, take space for ownership from the tables before the notices.
            let extra = self.owner_rows(width.saturating_sub(4));
            (width, height.saturating_add(4 + extra))
        };
        let inner = draw_box(frame, area, size, &self.title, colors, theme);
        let dots = dots.map(|dots| (dots, theme.busy_dialog));
        if let Some(tabs) = &self.tabs {
            tabs.render(frame, inner, &self.title, dots, (colors, theme));
        } else if let Some(dots) = dots {
            draw_title_dots(frame, inner, &self.title, dots, colors);
        }
        let row = |index: u16| Rect::new(inner.x, inner.y + index, inner.width, 1);
        let mut spots = self.spots.borrow_mut();
        spots.clear();
        self.glyphs.borrow_mut().clear();
        self.cursor.set(None);
        self.picker_area.set(None);
        // The line and the buttons below the rest.
        let rest = height.saturating_sub(rows).saturating_add(2);
        let index = self.render_message(frame, inner, message, rest, colors, theme);
        let style = (colors, theme);
        let drawn = (&mut *spots, &mut picker);
        let Some(mut index) = self.draw_body(frame, (inner, index), style, drawn, shine) else {
            return;
        };
        if index + 1 < inner.height {
            draw_separator(frame, inner, inner.y + index, colors, theme);
            if let Some(label) = buttons_label {
                draw_label(frame, inner, inner.y + index, label, cells::Align::Left);
            }
            index += 1;
        }
        if index < inner.height {
            let labels: Vec<_> = self
                .buttons
                .iter()
                .map(|button| (button.action.label(), button.disabled))
                .collect();
            let focus = match self.focus {
                Focus::Button(index) => Some(index),
                Focus::ComboBox(_)
                | Focus::Field(_)
                | Focus::Check(_)
                | Focus::Item(_)
                | Focus::Picker => None,
            };
            let line = button_line(&labels, self.default, focus, style);
            let buttons = button_spots(&labels, self.default, row(index));
            for (index, area) in buttons.into_iter().enumerate() {
                if !self.buttons[index].disabled {
                    spots.push((Focus::Button(index), area));
                }
            }
            frame.render_widget(line, row(index));
        }
    }
}

impl Dialog {
    /// The rows `part` takes, in lines `width` cells across: a field's label takes one of its
    /// own, and the picker `picker` rows.
    fn part_rows(&self, part: Part, width: usize, picker: u16) -> u16 {
        match part {
            Part::Permissions => self.permission_rows(width),
            Part::Field(index) if !self.fields[index].label.text.is_empty() => 2,
            Part::ComboBox(index) if self.combo_boxes[index].above => 2,
            Part::Text(index) => match &self.texts[index] {
                Text::Even(text) => {
                    u16::try_from(even_lines(text, width).len()).unwrap_or(u16::MAX)
                }
                Text::Wrap(text) => {
                    u16::try_from(cells::wrap(text, width).len()).unwrap_or(u16::MAX)
                }
                Text::Callout(kind, text) => kind.wrap(text, width).height(),
                Text::Line(_) | Text::Faint(_) | Text::Spans { .. } | Text::Gauge { .. } => 1,
            },
            Part::Picker => picker,
            Part::ComboBox(_)
            | Part::Field(_)
            | Part::Check(_)
            | Part::Item(_)
            | Part::Separator
            | Part::Line => 1,
        }
    }

    /// Draws text `index` and returns the number of rows it took. `shine` crosses an unknown gauge.
    fn draw_text(
        &self,
        frame: &mut Frame<'_>,
        index: usize,
        area: Rect,
        (colors, theme): (Colors, &Theme),
        shine: Option<Shine<'_>>,
    ) -> u16 {
        let width = usize::from(area.width);
        let (body, mark) = colors.body_styles();
        let line = |text: &str, body| {
            let marks = theme.glyphs.marks;
            let cut = cells::fit(text, width, cells::Align::Left, (body, mark), marks);
            vec![Line::from(cut)]
        };
        let lines = match &self.texts[index] {
            Text::Line(text) => line(text, body),
            Text::Callout(kind, text) => {
                let note = kind.wrap(text, width);
                note.draw(frame, area, (body, mark), theme);
                return note.height().min(area.height);
            }
            Text::Faint(text) => line(text, body.patch(theme.disabled)),
            Text::Spans {
                parts,
                right,
                faint,
            } => {
                let body = if *faint {
                    body.patch(theme.disabled)
                } else {
                    body
                };
                let spans = parts.iter().map(|(text, tone)| {
                    let style = match tone {
                        Tone::Plain => body,
                        Tone::Warning => body.patch(theme.dialog_warning_text).bold(),
                        Tone::Error => body.patch(theme.dialog_error_text).bold(),
                    };
                    Span::styled(text.clone(), style)
                });
                let marks = theme.glyphs.marks;
                // A blank at least before the right part.
                let room = width.saturating_sub(cells::width(right) + 1);
                let mut spans = cells::fit_spans(spans.collect(), room, (body, mark), marks);
                let align = cells::Align::Right;
                spans.extend(cells::fit(right, width - room, align, (body, mark), marks));
                vec![Line::from(spans)]
            }
            Text::Wrap(text) => cells::wrap(text, width)
                .into_iter()
                .map(|line| Line::styled(line, colors.body))
                .collect(),
            Text::Even(text) => even_lines(text, width).into_iter().map(Line::raw).collect(),
            Text::Gauge { fill, still } => vec![match *fill {
                Some((done, total)) if *still => still_gauge(ratio(done, total), width, theme),
                Some((done, total)) => gauge(ratio(done, total), width, theme),
                None => unknown_gauge(width, *still, shine, theme),
            }],
        };
        let mut drawn = 0;
        for (y, line) in (area.y..area.bottom()).zip(lines) {
            frame.render_widget(line, Rect::new(area.x, y, area.width, 1));
            drawn += 1;
        }
        drawn
    }

    /// The boxes line up a blank after the widest label.
    fn combo_label_width(&self, room: usize) -> usize {
        let widest = self
            .combo_boxes
            .iter()
            .filter(|labelled| !labelled.above)
            .map(|labelled| cells::width(&labelled.label.text))
            .max()
            .unwrap_or(0);
        (widest + 1).min(room / 2)
    }

    /// Draws the parts under the message from row `index` of `inner`, the room inside the
    /// frame, top to bottom, a separator as a blank row, the picker as `picker` says; and keeps
    /// where each that takes the focus is for the mouse in `spots`; `shine` crosses a gauge not
    /// known yet. Returns the row after them, or `None` without room.
    fn draw_body(
        &self,
        frame: &mut Frame<'_>,
        (inner, mut index): (Rect, u16),
        style: (Colors, &Theme),
        (spots, picker): (&mut Vec<(Focus, Rect)>, &mut Option<PickerDraw<'_, '_>>),
        shine: Option<Shine<'_>>,
    ) -> Option<u16> {
        let room = usize::from(inner.width);
        let label_width = self.combo_label_width(room);
        for labelled in &self.combo_boxes {
            labelled.combo.place(None);
        }
        for (at, &part) in self.parts.iter().enumerate() {
            if index >= inner.height {
                return None;
            }
            // Keep recovery within mouse reach on a short terminal. Once stopping, leave room
            // for its disabled replacement after the status line.
            if index + 1 == inner.height
                && (self.buttons == [Button::StopAndRecover.enabled()]
                    || index > 0 && self.buttons == [Button::Abort.disabled()])
            {
                break;
            }
            let row = Rect::new(inner.x, inner.y + index, inner.width, 1);
            match part {
                Part::Permissions => {
                    index += self.draw_permissions(frame, (inner, index), style, spots);
                }
                Part::ComboBox(number) => {
                    let at = (inner, index, label_width);
                    index = self.draw_combo_box(frame, at, number, style, spots)?;
                }
                Part::Field(number) => {
                    index =
                        self.draw_labelled_field(frame, (inner, index), number, style, spots)?;
                }
                Part::Check(number) => {
                    self.draw_check(frame, (row, number), style, spots);
                    index += 1;
                }
                Part::Item(number) => {
                    self.draw_item(frame, (row, number), style, spots);
                    index += 1;
                }
                Part::Text(number) => {
                    let mut limit = inner.height - index;
                    if matches!(self.texts[number], Text::Callout(..)) {
                        // Keep the controls below the callout, including the separator and buttons.
                        let rest = self.parts[at + 1..].iter().fold(2u16, |rows, &part| {
                            rows.saturating_add(self.part_rows(part, room, 1))
                        });
                        limit = limit.saturating_sub(rest).max(1);
                    }
                    let area = Rect {
                        height: limit,
                        ..row
                    };
                    index += self.draw_text(frame, number, area, style, shine);
                }
                Part::Picker => {
                    let Some(draw) = picker.as_mut() else {
                        continue;
                    };
                    let Some(body) = draw.body.take() else {
                        continue;
                    };
                    // Its rows give way to the line and the buttons under it, or take all the
                    // room they leave.
                    let room = inner.height.saturating_sub(index + 2);
                    let height = if body.fill {
                        room
                    } else {
                        draw.picker
                            .height(&body, usize::from(inner.width))
                            .min(room)
                    };
                    let area = Rect::new(inner.x, inner.y + index, inner.width, height);
                    self.picker_area.set(Some(area));
                    // While the focus is elsewhere, the cursor's row is drawn as any other, on a
                    // background of its own, as the inactive panel's.
                    let focused = self.focus == Focus::Picker;
                    let row = &mut *draw.row;
                    let mut row = |shown: ShownRow| {
                        if focused || !shown.selected {
                            return row(shown);
                        }
                        let mut line = row(ShownRow {
                            selected: false,
                            ..shown
                        });
                        for span in &mut line.spans {
                            span.style = style.1.unfocused_cursor(span.style);
                        }
                        line.style = style.1.unfocused_cursor(line.style);
                        line
                    };
                    draw.picker.render_in(frame, area, style.1, body, &mut row);
                    index += height;
                }
                Part::Separator => index += 1,
                Part::Line => {
                    draw_separator(frame, inner, row.y, style.0, style.1);
                    index += 1;
                }
            }
        }
        Some(index)
    }

    /// Draws field `number` under its label from row `index` of `inner`, with the terminal
    /// cursor in it if it has the focus, and keeps where for the mouse in `spots`, and where
    /// the glyph that switches how it searches is. A disabled one is faint, label and field
    /// with its placeholder, and takes no clicks. Returns the row after it, or `None` without
    /// room.
    fn draw_labelled_field(
        &self,
        frame: &mut Frame<'_>,
        (inner, mut index): (Rect, u16),
        number: usize,
        (colors, theme): (Colors, &Theme),
        spots: &mut Vec<(Focus, Rect)>,
    ) -> Option<u16> {
        let row = |index: u16| Rect::new(inner.x, inner.y + index, inner.width, 1);
        let labelled = &self.fields[number];
        let label = &labelled.label;
        if !label.text.is_empty() {
            // Faint, its letter as the rest, as nothing takes it.
            let lettered = if labelled.disabled {
                (colors.disabled(theme), false)
            } else {
                (colors, true)
            };
            let room = usize::from(inner.width).max(1);
            frame.render_widget(
                Line::from(label_spans(label, room, lettered, theme)),
                row(index),
            );
            index += 1;
        }
        if index >= inner.height {
            return None;
        }
        self.draw_input(frame, (row(index), number), (colors, theme), spots);
        Some(index + 1)
    }

    pub(super) fn draw_input(
        &self,
        frame: &mut Frame<'_>,
        (row, number): (Rect, usize),
        (colors, theme): (Colors, &Theme),
        spots: &mut Vec<(Focus, Rect)>,
    ) {
        let labelled = &self.fields[number];
        if labelled.disabled {
            if let Some(placeholder) = &labelled.placeholder {
                let room = usize::from(row.width);
                let line = placeholder_line(placeholder, room, colors.input, theme);
                frame.render_widget(line, row);
            }
            let style = colors.input.patch(theme.disabled);
            frame.buffer_mut().set_style(row, style);
            return;
        }
        let (column, area, glyph) = draw_field(frame, row, labelled, (colors, theme));
        self.glyphs
            .borrow_mut()
            .extend(glyph.map(|glyph| (number, glyph)));
        spots.push((Focus::Field(number), area));
        if number == 0 {
            self.field_area.set(Some(row));
        }
        if self.focus == Focus::Field(number) {
            let column = u16::try_from(column).unwrap_or(0);
            self.cursor.set(Some(Position::new(row.x + column, row.y)));
        }
    }

    /// Draws check box `number` on `row`, and keeps where for the mouse in `spots`.
    pub(super) fn draw_check(
        &self,
        frame: &mut Frame<'_>,
        (row, number): (Rect, usize),
        (colors, theme): (Colors, &Theme),
        spots: &mut Vec<(Focus, Rect)>,
    ) {
        let check = &self.checks[number];
        let focused = self.focus == Focus::Check(number);
        let style = if check.disabled {
            colors.body.patch(theme.disabled)
        } else if focused {
            colors.focused
        } else {
            colors.body
        };
        let mut spans = if check.disabled {
            window::check_box(check.on, (style, style), theme)
        } else {
            spots.push((Focus::Check(number), row));
            colors.check_box(check.on, focused, theme)
        };
        let bit = self.permission_bit(number);
        let special = matches!(bit, Some(9..));
        if !special || row.width > 4 {
            spans.push(Span::styled(" ", style));
        }
        // Start at the hot letter when clipping would leave both setuid and setgid as "set".
        let short;
        let label = if special
            && let Some((at, letter)) = check.label.hotkey
            && cells::width(&check.label.text) + 4 > usize::from(row.width)
        {
            short = label::Label {
                text: check.label.text.chars().skip(at).collect(),
                hotkey: Some((0, letter)),
                cut: None,
            };
            &short
        } else {
            &check.label
        };
        let active = self.active_key(Focus::Check(number));
        let hotkey = (!check.disabled && active).then(|| colors.hotkey_style(focused));
        if active || special {
            spans.extend(label.spans(style, hotkey, colors.mark));
        } else {
            spans.push(Span::raw(" "));
        }
        let mut line = Line::from(spans);
        if matches!(bit, Some(0..=8)) && line.width() <= usize::from(row.width) {
            line = line.centered();
        }
        frame.render_widget(line, row);
    }

    /// Draws item `number` on `row`, its detail on the right, cut at its end where it does not
    /// fit; the whole row in the colors of the focus while it has it. Keeps where for the mouse
    /// in `spots`.
    fn draw_item(
        &self,
        frame: &mut Frame<'_>,
        (row, number): (Rect, usize),
        (colors, theme): (Colors, &Theme),
        spots: &mut Vec<(Focus, Rect)>,
    ) {
        let item = &self.items[number];
        let focused = self.focus == Focus::Item(number);
        let style = if focused { colors.focused } else { colors.body };
        let hotkey = colors.hotkey_style(focused);
        let mut spans = item.label.spans(style, Some(hotkey), colors.mark);
        let used: usize = spans.iter().map(Span::width).sum();
        let room = usize::from(row.width).saturating_sub(used + 1);
        let cut = (cells::Align::Right, cells::Cut::End);
        let detail = cells::fitted(
            &item.detail,
            room,
            cut,
            (style, colors.mark),
            theme.glyphs.marks,
        );
        spans.push(Span::styled(" ", style));
        spans.extend(detail.spans);
        frame.render_widget(Line::from(spans).style(style), row);
        spots.push((Focus::Item(number), row));
    }

    /// Draws combo box `number` from row `index` of `inner` after its label, the box
    /// `label_width` cells in, or under its label, the box across the line, in the colors of
    /// fields, apart with the focus; and keeps where for the mouse in `spots`, the whole line of
    /// the box. Returns the row after it, or `None` without room.
    fn draw_combo_box(
        &self,
        frame: &mut Frame<'_>,
        (inner, mut index, label_width): (Rect, u16, usize),
        number: usize,
        (colors, theme): (Colors, &Theme),
        spots: &mut Vec<(Focus, Rect)>,
    ) -> Option<u16> {
        let line = |index: u16| Rect::new(inner.x, inner.y + index, inner.width, 1);
        let labelled = &self.combo_boxes[number];
        let room = usize::from(inner.width);
        let (mut spans, label_width) = if labelled.above {
            let label = label_spans(&labelled.label, room.max(1), (colors, true), theme);
            frame.render_widget(Line::from(label), line(index));
            index += 1;
            if index >= inner.height {
                return None;
            }
            (Vec::new(), 0)
        } else {
            let hotkey = colors.hotkey_style(false);
            let styles = colors.body_styles();
            let label = labelled
                .label
                .fit(label_width, styles, hotkey, theme.glyphs.marks);
            (label, label_width)
        };
        let row = line(index);
        let focused = self.focus == Focus::ComboBox(number);
        let boxed = labelled
            .combo
            .box_spans(room - label_width, focused, colors, theme);
        let cells = boxed.iter().map(Span::width).sum::<usize>();
        let x = row.x + u16::try_from(label_width).unwrap_or(0);
        let width = u16::try_from(cells).unwrap_or(u16::MAX);
        let area = Rect::new(x, row.y, width, 1).intersection(row);
        labelled.combo.place(Some(area));
        spans.extend(boxed);
        frame.render_widget(Line::from(spans).style(colors.body), row);
        spots.push((Focus::ComboBox(number), row));
        Some(index + 1)
    }
}
