//! The file attributes dialog. Check zero follows links; the other checks are in row order.

use noc_ops::ModeChange;
use noc_vfs::FileKind;
use ratatui::Frame;
use ratatui::layout::Rect;
use ratatui::style::Style;
use ratatui::text::Line;

use super::{Button, Check, Dialog, Field, Focus, Label, LabelledField, Part, label_spans};
use crate::format;
use crate::i18n::fl;
use crate::tui::cells;
use crate::tui::glyphs;
use crate::tui::keymap::Action;
use crate::tui::spinner::Wait;
use crate::tui::symlink::Name;
use crate::tui::theme::Theme;
use crate::tui::window::{Callout, Colors, callout_cells, draw_separator, draw_vertical_separator};

const BITS: [u32; 12] = [
    0o400, 0o040, 0o004, 0o200, 0o020, 0o002, 0o100, 0o010, 0o001, 0o4000, 0o2000, 0o1000,
];
const TABLE_ROWS: u16 = 5;
/// The table, the special bits and the octal mode, with lines above both and above Follow.
pub(super) const ROWS: u16 = TABLE_ROWS + 5;
const MIN_RIGHT_WIDTH: u16 = 15;
const MIN_INPUT_WIDTH: u16 = 5;
const INPUT_WIDTH: u16 = 6;
const MODE_WIDTH: u16 = 10;

#[derive(Debug)]
enum Octal {
    Calculated,
    Typed,
    Invalid,
}

#[derive(Debug)]
pub(crate) enum Links {
    Single(Name),
    Group,
}

#[derive(Debug)]
pub(super) struct Permissions {
    pub(super) link: Option<Name>,
    pub(super) notices: Vec<(Callout, String)>,
    columns: [String; 3],
    rows: [String; 3],
    kind: Option<FileKind>,
    /// The intersection and union differ exactly where a check starts mixed.
    all: u32,
    any: u32,
    /// A check overrides just its bit. Deleting the leading digit must still undo the other
    /// special bits assigned by the octal field.
    edits: ModeChange,
    input: ModeChange,
    octal: Octal,
}

impl Permissions {
    fn editable(&self) -> bool {
        !matches!(self.kind, None | Some(FileKind::Symlink))
    }

    fn select(&mut self, modes: &[(FileKind, u32)]) {
        self.kind = modes.first().map(|&(kind, _)| kind);
        self.all = 0o7777;
        self.any = 0;
        for &(kind, bits) in modes {
            if self.kind != Some(kind) {
                self.kind = Some(FileKind::Unknown);
            }
            self.all &= bits;
            self.any |= bits & 0o7777;
        }
    }

    fn change(&self) -> ModeChange {
        ModeChange {
            mask: self.edits.mask | self.input.mask,
            value: self.input.apply(self.edits.value),
        }
    }

    fn shown(&self) -> (u32, u32) {
        if !self.editable() {
            return (self.all, self.any);
        }
        let change = self.change();
        (change.apply(self.all), change.apply(self.any))
    }

    fn calculated(&self) -> String {
        let (all, any) = self.shown();
        if self.kind.is_some() && all == any {
            format::octal(all)
        } else {
            String::new()
        }
    }

    fn edit(&mut self, text: &str) {
        // Moving the cursor over a computed mode must not turn it into an explicit assignment.
        if matches!(self.octal, Octal::Calculated) && text == self.calculated() {
            return;
        }
        self.input.mask = 0;
        self.octal = if text.is_empty() && self.calculated().is_empty() {
            Octal::Calculated
        } else if matches!(text.len(), 3 | 4)
            && text.bytes().all(|digit| matches!(digit, b'0'..=b'7'))
            && let Ok(value) = u32::from_str_radix(text, 8)
        {
            let mask = if text.len() == 3 { 0o777 } else { 0o7777 };
            self.input = ModeChange { mask, value };
            Octal::Typed
        } else {
            Octal::Invalid
        };
    }

    fn toggle(&mut self, bit: u32, current: Option<bool>) {
        let mixed = (self.all ^ self.any) & bit != 0;
        let next = match current {
            None => Some(true),
            Some(false) if mixed => None,
            Some(on) => Some(!on),
        };
        self.input.mask &= !bit;
        self.octal = Octal::Calculated;
        self.edits.mask &= !bit;
        self.edits.value &= !bit;
        if let Some(on) = next
            && (mixed || on != (self.all & bit != 0))
        {
            self.edits.mask |= bit;
            if on {
                self.edits.value |= bit;
            }
        }
    }
}

impl Dialog {
    pub(crate) fn permissions(
        summary: &str,
        modes: &[(FileKind, u32)],
        links: Option<Links>,
    ) -> Self {
        let buttons = vec![Button::Ok, Button::Cancel];
        let mut dialog = Self::new(&fl!("permissions-title"), summary, buttons);
        let has_links = links.is_some();
        dialog.permissions = Some(Box::new(Permissions {
            link: match links {
                Some(Links::Single(name)) => Some(name),
                _ => None,
            },
            notices: Vec::new(),
            columns: [
                fl!("permissions-owner"),
                fl!("permissions-group"),
                fl!("permissions-others"),
            ],
            rows: [
                fl!("permissions-read"),
                fl!("permissions-write"),
                fl!("permissions-execute"),
            ],
            kind: None,
            all: 0,
            any: 0,
            edits: ModeChange { mask: 0, value: 0 },
            input: ModeChange { mask: 0, value: 0 },
            octal: Octal::Calculated,
        }));
        dialog.parts.push(Part::Permissions);
        dialog.fields.push(LabelledField {
            label: Label::parse(&cells::sanitize(fl!("permissions-octal").as_bytes())),
            ..LabelledField::unlabelled(Field::plain(""))
        });
        dialog = dialog.with_check(&fl!("permissions-follow"), false);
        dialog.checks[0].disabled = !has_links;
        let keys = (1..=9).map(|key| fl!("permissions-key", key = key.to_string()));
        let special = [
            fl!("permissions-setuid"),
            fl!("permissions-setgid"),
            fl!("permissions-sticky"),
        ];
        dialog
            .checks
            .extend(keys.chain(special).map(|label| Check::new(&label, false)));
        dialog.set_permissions(modes);
        dialog.focus_first();
        dialog
    }

    pub(crate) fn reading_permissions(&mut self) {
        self.set_permissions(&[]);
        self.wait = Some(Wait::default());
    }

    pub(crate) fn permission_notice(&mut self, kind: Callout, text: String) {
        if let Some(permissions) = &mut self.permissions {
            permissions.notices.push((kind, text));
        }
    }

    /// Recompute untouched bits as the set of targets changes, even across a wait with no targets.
    pub(crate) fn set_permissions(&mut self, modes: &[(FileKind, u32)]) {
        let follow = self.checked(0);
        let Some(permissions) = &mut self.permissions else {
            return;
        };
        if let Some(link) = &mut permissions.link {
            let plain = Style::new();
            if follow {
                link.link_style = plain;
                link.target_style = plain.bold();
            } else {
                link.link_style = plain.bold();
                link.target_style = plain;
            }
        }
        permissions.select(modes);
        permissions.notices.clear();
        if permissions.kind == Some(FileKind::Symlink) {
            self.permission_notice(Callout::Info, fl!("permissions-symlink-read-only"));
        }
        self.wait = None;
        self.offset.set(None);
        self.bar.set(None);
        self.spots.get_mut().clear();
        self.field_area.set(None);
        self.sync_permissions();
        if !self.stops().contains(&self.focus) {
            self.focus_first();
        }
    }

    /// Only a valid edit that changes at least one entry can start the operation.
    pub(crate) fn mode_change(&self) -> Option<ModeChange> {
        let permissions = self.permissions.as_ref()?;
        if !permissions.editable() {
            return None;
        }
        let change = permissions.change();
        let changed = permissions.shown() != (permissions.all, permissions.any);
        (changed && !self.invalid_octal()).then_some(change)
    }

    pub(super) fn invalid_octal(&self) -> bool {
        self.permissions.as_ref().is_some_and(|permissions| {
            permissions.editable() && matches!(permissions.octal, Octal::Invalid)
        })
    }

    pub(super) fn edit_octal(&mut self) {
        if let Some(permissions) = &mut self.permissions {
            permissions.edit(self.fields[0].field.text());
            self.sync_permissions();
        }
    }

    pub(super) fn toggle_permission(&mut self, index: usize) {
        if let Some(permissions) = &mut self.permissions {
            permissions.toggle(BITS[index - 1], self.checks[index].on);
            self.sync_permissions();
        }
    }

    fn sync_permissions(&mut self) {
        let Some(permissions) = &self.permissions else {
            return;
        };
        let active = permissions.editable();
        let known = permissions.kind.is_some();
        let (all, any) = permissions.shown();
        for (check, bit) in self.checks[1..].iter_mut().zip(BITS) {
            check.disabled = !active;
            check.on = (!known || (all ^ any) & bit == 0).then_some(known && all & bit != 0);
        }
        let field = &mut self.fields[0];
        field.disabled = !active;
        let calculated = matches!(permissions.octal, Octal::Calculated);
        if active && calculated {
            let text = permissions.calculated();
            if field.field.text() != text {
                let mode = field.field.mode();
                field.field = Field::plain(&text);
                field.field.set_mode(mode);
            }
        }
        // Keep the user's octal input intact while the disabled field shows the link's mode.
        field.placeholder = if !active && known {
            Some(permissions.calculated())
        } else {
            (active && calculated && all != any).then(|| fl!("permissions-mixed-placeholder"))
        };
        let ok = self.mode_change().is_some() || self.invalid_octal();
        self.enable_buttons(|button| button != Button::Ok || ok);
    }

    pub(super) fn permission_stop(&self, action: Action) -> Option<Focus> {
        self.permissions.as_ref()?;
        let Focus::Check(index @ 1..=12) = self.focus else {
            return None;
        };
        let column = (index - 1) % 3;
        match action {
            Action::Up if index <= 3 => self.stops().last().copied(),
            Action::Up => Some(Focus::Check(index - 3)),
            Action::Down if index >= 10 => Some(Focus::Field(0)),
            Action::Down => Some(Focus::Check(index + 3)),
            Action::Left => Some(Focus::Check(index - column + (column + 2) % 3)),
            Action::Right => Some(Focus::Check(index - column + (column + 1) % 3)),
            _ => None,
        }
    }

    pub(super) fn draw_permissions(
        &self,
        frame: &mut Frame<'_>,
        (inner, index): (Rect, u16),
        style: (Colors, &Theme),
        spots: &mut Vec<(Focus, Rect)>,
    ) -> u16 {
        let Some(permissions) = &self.permissions else {
            return 0;
        };
        // Keep Follow visible. Below three spare rows, give the focused control priority.
        let room = inner.height.saturating_sub(index + 1);
        let buttons = room >= 3 || matches!(self.focus, Focus::Button(_));
        let room = room.saturating_sub(u16::from(buttons));
        if room == 0 {
            return 0;
        }
        let width = permissions.table_width(&self.checks[10..]).min(inner.width);
        let show_octal = room > 1 || !matches!(self.focus, Focus::Check(1..));
        let height = (room - u16::from(show_octal)).min(TABLE_ROWS + 1);
        // Spare rows go to the lines above the buttons, Follow, Octal and the special bits,
        // then to the line under the selection.
        let lines = room - height - u16::from(show_octal);
        let above_follow = lines >= 2;
        let above_octal = lines >= 3;
        let above_special = lines >= 4;
        let under_header = index > 0 && lines >= 5;
        let start = inner.y + index;
        let y = start + u16::from(under_header);
        let table = Rect::new(inner.x, y, width, height + u16::from(above_special));
        let octal = table.bottom() + u16::from(above_octal);
        let bottom = octal + u16::from(show_octal);

        // Leave a cell on each side of the divider. The right column is for other attributes.
        let split = inner.width.saturating_sub(width) >= MIN_RIGHT_WIDTH + 3;
        let mut left = inner;
        if split {
            left.width = width;
            let body = Rect::new(inner.x, y, inner.width, bottom - y);
            draw_vertical_separator(frame, body, width + 1, style.0);
        }
        let mut rule = |area, row, join| {
            draw_separator(frame, area, row, style.0, style.1);
            if split && let Some(cell) = frame.buffer_mut().cell_mut((left.right() + 1, row)) {
                cell.set_char(join);
            }
        };
        if under_header {
            rule(inner, start, glyphs::COLUMN_HEAD);
        }
        if above_special {
            rule(left, y + TABLE_ROWS, glyphs::Lines::SINGLE.tees.1);
        }
        if above_octal {
            rule(left, octal - 1, glyphs::Lines::SINGLE.tees.1);
        }
        if above_follow {
            rule(inner, bottom, glyphs::COLUMN_FOOT);
        }
        self.draw_matrix(frame, table, permissions, style, spots);
        if show_octal {
            let row = Rect::new(left.x, octal, left.width, 1);
            let input = permissions.draw_octal(frame, row, &self.fields[0], style);
            self.draw_input(frame, (input, 0), style, spots);
        }
        bottom - start + u16::from(above_follow)
    }

    fn draw_matrix(
        &self,
        frame: &mut Frame<'_>,
        area: Rect,
        permissions: &Permissions,
        style: (Colors, &Theme),
        spots: &mut Vec<(Focus, Rect)>,
    ) {
        let special = if area.height > TABLE_ROWS {
            TABLE_ROWS
        } else {
            TABLE_ROWS - 1
        };
        let focused = match self.focus {
            Focus::Check(i @ 1..=9) => 1 + u16::try_from((i - 1) / 3).unwrap_or(0),
            Focus::Check(10..=12) => special,
            _ => 0,
        };
        let first = (focused + 1).saturating_sub(area.height);
        let label = u16::try_from(permissions.label_width())
            .unwrap_or(u16::MAX)
            .min(area.width / 4);
        let (colors, theme) = style;
        let body = if permissions.editable() {
            colors.body
        } else {
            colors.body.patch(theme.disabled)
        };
        for line in 0..area.height {
            let y = area.y + line;
            let row = first + line;
            if row == special {
                // The special bits share the last row, with or without a rule above them.
                let mut x = area.x;
                for (column, number) in (1..=3).zip(10..=12) {
                    let end = area.x + (area.width * column).div_ceil(3);
                    let cell = Rect::new(x, area.bottom() - 1, end - x, 1);
                    self.draw_check(frame, (cell, number), style, spots);
                    x = end;
                }
                break;
            }
            if (1..=3).contains(&row) {
                let text = &permissions.rows[usize::from(row - 1)];
                let cell = Rect::new(area.x, y, label, 1);
                frame.render_widget(Line::styled(text.as_str(), body), cell);
            }
            let width = (area.width - label) / 3;
            for column in 0..3 {
                let x = area.right() - (3 - column) * width;
                let cell = Rect::new(x, y, width, 1);
                let col = usize::from(column);
                let text = match row {
                    0 => permissions.columns[col].clone(),
                    4 => permissions.digit(column),
                    _ => {
                        let start = 1 + 3 * usize::from(row - 1);
                        self.draw_check(frame, (cell, start + col), style, spots);
                        continue;
                    }
                };
                frame.render_widget(Line::styled(text, body).centered(), cell);
            }
        }
    }
}

impl Permissions {
    /// Keep the columns close together even when the file name needs a wider dialog.
    fn table_width(&self, special: &[Check]) -> u16 {
        let heading = self
            .columns
            .iter()
            .map(|s| cells::width(s))
            .max()
            .unwrap_or(0);
        let table = self.label_width() + 3 * (heading.max(5) + 3);
        let check = special
            .iter()
            .map(|check| 4 + cells::width(&check.label.text))
            .max()
            .unwrap_or(0);
        u16::try_from(table.max(3 * (check + 1))).unwrap_or(u16::MAX)
    }

    fn label_width(&self) -> usize {
        self.rows.iter().map(|s| cells::width(s)).max().unwrap_or(0) + 1
    }

    fn digit(&self, column: u16) -> String {
        if self.kind.is_none() {
            return String::new();
        }
        let shift = 3 * (2 - column);
        let (all, any) = self.shown();
        if (all ^ any) & (7 << shift) == 0 {
            ((all >> shift) & 7).to_string()
        } else {
            glyphs::MIXED.to_string()
        }
    }

    fn preview(&self, kind: FileKind) -> String {
        let (all, any) = self.shown();
        let mut common = format::mode(kind, Some(all));
        // Here Unknown means a mix of files and directories, even when their permissions agree.
        if kind == FileKind::Unknown {
            common.replace_range(..1, glyphs::MIXED_PERMISSION.encode_utf8(&mut [0; 4]));
        }
        if all == any {
            return common;
        }
        let possible = format::mode(kind, Some(any));
        common
            .chars()
            .zip(possible.chars())
            .map(|(a, b)| if a == b { a } else { glyphs::MIXED_PERMISSION })
            .collect()
    }

    /// Draws the label and preview, leaving the field itself to the regular editor.
    fn draw_octal(
        &self,
        frame: &mut Frame<'_>,
        row: Rect,
        field: &LabelledField,
        (colors, theme): (Colors, &Theme),
    ) -> Rect {
        let label = &field.label;
        let width = u16::try_from(cells::width(&label.text)).unwrap_or(u16::MAX);
        // Reserve all ten mode characters and at least four digits plus the cursor.
        let room = row.width.saturating_sub(MODE_WIDTH);
        let input_width = room
            .saturating_sub(width)
            .clamp(MIN_INPUT_WIDTH, INPUT_WIDTH);
        let spare = room.saturating_sub(input_width);
        let width = width.min(spare);
        let lettered = if field.disabled {
            (colors.disabled(theme), false)
        } else {
            (colors, true)
        };
        let spans = label_spans(label, usize::from(width), lettered, theme);
        frame.render_widget(Line::from(spans), Rect { width, ..row });
        let prefix = (width + 1).min(spare);
        let x = row.x + prefix;
        let mut input = Rect::new(x, row.y, input_width.min(row.right() - x), 1);
        let Some(kind) = self.kind else {
            return input;
        };
        if self.editable() && matches!(self.octal, Octal::Invalid) {
            let text = fl!("permissions-invalid");
            // The left bar takes one cell outside the callout. Keep four digits and the cursor.
            if usize::from(row.right() - input.right()) <= callout_cells(&text) {
                input.width = input.width.min(MIN_INPUT_WIDTH);
            }
            let x = input.right().saturating_add(1);
            if x < row.right() {
                let area = Rect::new(x, row.y, row.right() - x, 1);
                let notice = Callout::Error.single_line(&text);
                notice.draw(frame, area, colors.body_styles(), theme);
            }
            return input;
        }
        let x = input.right();
        if x < row.right() {
            let area = Rect::new(x, row.y, row.right() - x, 1);
            let preview = cells::fitted(
                &self.preview(kind),
                usize::from(area.width),
                (cells::Align::Right, cells::Cut::End),
                lettered.0.body_styles(),
                theme.glyphs.marks,
            );
            frame.render_widget(preview, area);
            let buffer = frame.buffer_mut();
            for pos in area.intersection(buffer.area).positions() {
                let cell = &mut buffer[pos];
                if cell.symbol().starts_with(glyphs::MIXED_PERMISSION) {
                    cell.set_style(Theme::icon(Style::new()));
                }
            }
        }
        input
    }
}
