//! File attributes. Each table has one octal field and twelve checks in row order.

use std::cell::Cell;
use std::ops::Range;

use noc_ops::{ModeChange, RecursiveChmod};
use noc_vfs::FileKind;
use ratatui::Frame;
use ratatui::layout::Rect;
use ratatui::style::Style;
use ratatui::text::Line;
use tokio_util::sync::{CancellationToken, DropGuard};

use super::{
    Button, Check, Dialog, Field, Focus, Label, LabelledField, Part, TitleTabs, label_spans,
};
use crate::format;
use crate::i18n::fl;
use crate::tui::cells;
use crate::tui::glyphs;
use crate::tui::keymap::{Action, Mode};
use crate::tui::machine::Account;
use crate::tui::picker::draw_label;
use crate::tui::spinner::Wait;
use crate::tui::symlink::Name;
use crate::tui::theme::Theme;
use crate::tui::window::{
    self, Callout, Colors, callout_cells, draw_separator, draw_vertical_separator,
};

const BITS: [u32; 12] = [
    0o400, 0o040, 0o004, 0o200, 0o020, 0o002, 0o100, 0o010, 0o001, 0o4000, 0o2000, 0o1000,
];
const SELECTION: usize = 0;
const FILES: usize = 1;
const DIRS: usize = 2;
const KEEP: ModeChange = ModeChange { mask: 0, value: 0 };
// Check zero is Follow symlinks. One file system comes after the three tables.
const ONE_FILE_SYSTEM: usize = 1 + 3 * BITS.len();

fn checks(table: usize) -> Range<usize> {
    let start = 1 + table * BITS.len();
    start..start + BITS.len()
}

fn table_of(focus: Focus) -> Option<usize> {
    match focus {
        Focus::Check(i) if (1..ONE_FILE_SYSTEM).contains(&i) => Some((i - 1) / BITS.len()),
        Focus::Field(i) if i <= DIRS => Some(i),
        _ => None,
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Chmod {
    Selection(ModeChange),
    Recursive(RecursiveChmod),
}

const TABLE_ROWS: u16 = 5;
const RECURSIVE_ROWS: u16 = TABLE_ROWS + 3;
const MIN_RIGHT_WIDTH: u16 = 15;
const OWNER_WIDTH: u16 = 24;
const MIN_INPUT_WIDTH: u16 = 5;
const INPUT_WIDTH: u16 = 6;

/// Expand by a whole column or leave the original two columns at their usual widths.
pub(super) fn box_width(area: Rect) -> u16 {
    let wide = window::WIDTH + OWNER_WIDTH + 3;
    if window::box_width(wide, area) == wide {
        wide
    } else {
        window::WIDTH
    }
}

/// The last column stays empty, including when ownership goes below the mode tables.
struct Columns {
    body: Rect,
    left: Rect,
    owners: Rect,
}

impl Columns {
    fn draw(frame: &mut Frame<'_>, body: Rect, width: u16, below: u16, colors: Colors) -> Self {
        let mut left = body;
        if body.width - width >= MIN_RIGHT_WIDTH + 3 {
            left.width = width;
            draw_vertical_separator(frame, body, width + 1, colors);
        }
        let owners = if body.width > window::WIDTH - 4 {
            let x = left.right() + 3;
            draw_vertical_separator(frame, body, width + OWNER_WIDTH + 4, colors);
            Rect::new(x, body.y, OWNER_WIDTH, body.height)
        } else {
            Rect::new(left.x, left.bottom() - below, left.width, below)
        };
        Self { body, left, owners }
    }

    fn rule(&self, frame: &mut Frame<'_>, y: u16, join: char, (colors, theme): (Colors, &Theme)) {
        let full = matches!(join, glyphs::COLUMN_HEAD | glyphs::COLUMN_FOOT);
        let area = if full { self.body } else { self.left };
        draw_separator(frame, area, y, colors, theme);
        if self.left.width < self.body.width {
            let buffer = frame.buffer_mut();
            buffer[(self.left.right() + 1, y)].set_char(join);
            if full && self.owners.x != self.left.x {
                buffer[(self.owners.right() + 1, y)].set_char(join);
            }
        }
    }
}

#[derive(Debug)]
enum Octal {
    Calculated,
    Typed,
    Invalid,
}

fn calculated_field(text: &str) -> Field {
    let mut field = Field::plain(text);
    field.editor.marked = true;
    field
}

#[derive(Debug)]
pub(crate) enum Links {
    Single(Name),
    Group,
}

// Both tabs can share a link lookup, but only Recursive warns about leaving the tree.
#[derive(Debug, Default)]
pub(super) struct Notices {
    owner: Option<(Callout, String)>,
    outside: Option<(Callout, String)>,
    targets: Vec<(Callout, String)>,
}

impl Notices {
    pub(super) fn iter(&self) -> impl Iterator<Item = &(Callout, String)> {
        self.owner.iter().chain(&self.outside).chain(&self.targets)
    }
}

#[derive(Debug)]
pub(super) struct Permissions {
    pub(super) link: Option<Name>,
    pub(super) notices: Notices,
    pub(super) clicked: Option<Focus>,
    columns: [String; 3],
    rows: [String; 3],
    tables: [Table; 3],
    active: usize,
    checking: Option<DropGuard>,
    other_follow: Option<bool>,
    has_links: bool,
    has_dirs: bool,
}

#[derive(Debug)]
struct Table {
    heading: Label,
    area: Cell<Rect>,
    kind: Option<FileKind>,
    /// The intersection and union differ exactly where a check starts mixed.
    all: u32,
    any: u32,
    /// A check overrides just its bit. Deleting the leading digit must still undo the other
    /// special bits assigned by the octal field.
    edits: ModeChange,
    input: ModeChange,
    /// A check can leave only some bits from the previous octal input. Undo restores that mask.
    before_edit: ModeChange,
    octal: Octal,
}

impl Table {
    /// With no tree scan, every descendant bit can be either set or clear.
    fn new(heading: &str, kind: Option<FileKind>) -> Self {
        Self {
            heading: Label::parse(heading),
            area: Cell::default(),
            kind,
            all: 0,
            any: 0o7777,
            edits: KEEP,
            input: KEEP,
            before_edit: KEEP,
            octal: Octal::Calculated,
        }
    }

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

    fn edit(&mut self, field: &mut Field) {
        if field.editor.marked {
            self.input = self.before_edit;
            self.octal = Octal::Calculated;
            field.editor.refresh_marked(&self.calculated());
            return;
        }
        let text = field.text();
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
        let tabs = [fl!("permissions-selection"), fl!("permissions-recursive")];
        dialog.tabs = Some(TitleTabs::lettered(&tabs, 0));
        let has_links = links.is_some();
        dialog.permissions = Some(Box::new(Permissions {
            link: match links {
                Some(Links::Single(name)) => Some(name),
                _ => None,
            },
            notices: Notices::default(),
            clicked: None,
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
            tables: [
                Table::new("", None),
                Table::new(&fl!("permissions-files"), Some(FileKind::File)),
                Table::new(&fl!("permissions-directories"), Some(FileKind::Dir)),
            ],
            active: SELECTION,
            checking: None,
            other_follow: Some(false),
            has_links,
            has_dirs: false,
        }));
        dialog.parts.push(Part::Permissions);
        dialog
            .checks
            .push(Check::new(&fl!("permissions-follow"), false));
        let keys = (1..=9).map(|key| fl!("permissions-key", key = key.to_string()));
        let special = [
            fl!("permissions-setuid"),
            fl!("permissions-setgid"),
            fl!("permissions-sticky"),
        ];
        let labels: Vec<_> = keys.chain(special).collect();
        for _ in SELECTION..=DIRS {
            dialog.fields.push(LabelledField {
                label: Label::parse(&cells::sanitize(fl!("permissions-octal").as_bytes())),
                ..LabelledField::unlabelled(calculated_field(""))
            });
            dialog
                .checks
                .extend(labels.iter().map(|label| Check::new(label, false)));
        }
        for _ in &tabs {
            for label in [fl!("permissions-uid"), fl!("permissions-gid")] {
                dialog.fields.push(LabelledField {
                    label: Label::parse(&label),
                    placeholder: Some(fl!("permissions-keep-placeholder")),
                    ..LabelledField::unlabelled(Field::plain(""))
                });
            }
        }
        dialog
            .checks
            .push(Check::new(&fl!("permissions-one-file-system"), true));
        dialog.set_permissions(modes);
        dialog.focus_first();
        dialog
    }

    pub(crate) fn reading_permissions(&mut self) {
        self.show_permissions(&[], Some(Wait::default()));
    }

    pub(crate) fn permission_notice(&mut self, kind: Callout, text: String) {
        if let Some(permissions) = &mut self.permissions {
            permissions.notices.targets.push((kind, text));
        }
    }

    /// Recompute untouched bits as the set of targets changes, even across a wait with no targets.
    pub(crate) fn set_permissions(&mut self, modes: &[(FileKind, u32)]) {
        self.show_permissions(modes, None);
    }

    fn show_permissions(&mut self, modes: &[(FileKind, u32)], wait: Option<Wait>) {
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
        permissions.tables[SELECTION].select(modes);
        // A pending lookup leaves the explicitly selected directories in scope.
        if wait.is_none() {
            permissions.has_dirs = modes.iter().any(|&(kind, _)| kind == FileKind::Dir);
        }
        permissions.notices.targets.clear();
        if permissions.link.is_some()
            && permissions.tables[SELECTION].kind == Some(FileKind::Symlink)
        {
            self.permission_notice(Callout::Info, fl!("permissions-symlink-read-only"));
        }
        self.wait = wait;
        self.refresh_permissions();
    }

    pub(super) fn switched_permissions(&mut self) {
        let Some(permissions) = &mut self.permissions else {
            return;
        };
        permissions.clicked = None;
        std::mem::swap(&mut permissions.other_follow, &mut self.checks[0].on);
        self.leave_field();
        self.refresh_permissions();
        self.focus_first();
    }

    fn refresh_permissions(&mut self) {
        self.offset.set(None);
        self.bar.set(None);
        self.spots.get_mut().clear();
        self.field_area.set(None);
        let recursive = self.tab() != 0;
        let follow = self.checked(0);
        if let Some(permissions) = &mut self.permissions {
            let tree = recursive && permissions.has_dirs;
            self.checks[0].disabled = !permissions.has_links && !tree;
            permissions.notices.outside =
                (tree && follow).then(|| (Callout::Warning, fl!("permissions-follow-outside")));
            for table in &permissions.tables {
                table.area.set(Rect::default());
            }
        }
        self.sync_permissions();
        if !self.stops().contains(&self.focus) {
            self.focus_first();
        }
    }

    fn tables(&self) -> Range<usize> {
        if self.tab() == 0 {
            SELECTION..FILES
        } else {
            FILES..DIRS + 1
        }
    }

    fn owner_fields(&self) -> [usize; 2] {
        let first = DIRS + 1 + self.tab() * 2;
        [first, first + 1]
    }

    /// Current names are hints only. In particular a sanitized name must never be looked up.
    pub(crate) fn selection_owners(&mut self, owners: [Option<String>; 2]) {
        for (field, hint) in self.fields[DIRS + 1..].iter_mut().zip(owners) {
            field.placeholder = hint;
        }
    }

    fn owner_input(&self) -> [&str; 2] {
        self.owner_fields().map(|i| self.text_of(i))
    }

    pub(crate) fn check_owner(&mut self) -> Option<([String; 2], CancellationToken)> {
        let input = self.owner_input();
        if input == ["", ""] {
            return None;
        }
        let input = input.map(str::to_owned);
        let permissions = self.permissions.as_mut()?;
        let cancel = CancellationToken::new();
        permissions.checking = Some(cancel.clone().drop_guard());
        permissions.notices.owner = Some((Callout::Info, fl!("permissions-checking-owner")));
        self.offset.set(None);
        self.enable_buttons(|button| button != Button::Ok);
        Some((input, cancel))
    }

    pub(crate) fn owner_error(&mut self, field: Account, message: String) {
        self.sync_permissions();
        if let Some(permissions) = &mut self.permissions {
            permissions.notices.owner = Some((Callout::Error, message));
            self.offset.set(None);
            self.focus_on(
                Focus::Field(self.owner_fields()[field as usize]),
                Mode::Insert,
            );
        }
    }

    /// Only Selection knows all modes in advance. Ownership is checked against each entry.
    pub(crate) fn chmod(&self) -> Option<Chmod> {
        let tables = &self.permissions.as_ref()?.tables;
        let selection = &tables[SELECTION];
        if self.invalid_octal().is_some() || selection.kind.is_none() {
            return None;
        }
        let owner = self.owner_input() != ["", ""];
        if self.tab() == 0 {
            let changed = selection.shown() != (selection.all, selection.any);
            return (owner || changed).then(|| Chmod::Selection(self.mode_edit(SELECTION)));
        }
        let files = self.mode_edit(FILES);
        let directories = self.mode_edit(DIRS);
        (owner || files.mask != 0 || directories.mask != 0).then(|| {
            let limit = &self.checks[ONE_FILE_SYSTEM];
            Chmod::Recursive(RecursiveChmod {
                files,
                directories,
                follow_symlinks: self.checked(0),
                cross_filesystems: !limit.disabled && limit.on == Some(false),
            })
        })
    }

    fn mode_edit(&self, i: usize) -> ModeChange {
        match &self.permissions {
            Some(p) if !self.fields[i].disabled => p.tables[i].change(),
            _ => KEEP,
        }
    }

    pub(super) fn invalid_octal(&self) -> Option<usize> {
        let permissions = self.permissions.as_ref()?;
        self.tables().find(|&i| {
            !self.fields[i].disabled && matches!(permissions.tables[i].octal, Octal::Invalid)
        })
    }

    pub(super) fn edit_attribute(&mut self) {
        if let (Some(permissions), Focus::Field(i)) = (&mut self.permissions, self.focus) {
            if let Some(table) = permissions.tables.get_mut(i) {
                table.edit(&mut self.fields[i].field);
            }
            self.sync_permissions();
        }
    }

    pub(super) fn toggle_permission(&mut self, index: usize) {
        if let Some(permissions) = &mut self.permissions
            && let Some(i) = table_of(Focus::Check(index))
        {
            let bit = BITS[index - checks(i).start];
            permissions.tables[i].toggle(bit, self.checks[index].on);
            self.sync_permissions();
        } else {
            self.checks[index].on = Some(!self.checked(index));
            if index == 0 {
                self.refresh_permissions();
            } else {
                self.sync_permissions();
            }
        }
    }

    fn sync_permissions(&mut self) {
        let visible = self.tables();
        let owners = self.owner_fields();
        let Some(permissions) = &mut self.permissions else {
            return;
        };
        // Any edit, including a paste or a tab switch, invalidates the pending confirmation.
        permissions.checking = None;
        permissions.notices.owner = None;
        if !visible.contains(&permissions.active)
            || (permissions.active == DIRS && !permissions.has_dirs && self.wait.is_none())
        {
            permissions.active = visible.start;
        }
        let editable = permissions.tables[SELECTION].editable();
        for i in owners {
            self.fields[i].disabled = permissions.tables[SELECTION].kind.is_none();
        }
        self.checks[ONE_FILE_SYSTEM].disabled = !permissions.has_dirs || self.wait.is_some();
        for i in visible {
            let table = &mut permissions.tables[i];
            let field = &mut self.fields[i];
            field.disabled = !editable || (i == DIRS && !permissions.has_dirs);
            let known = table.kind.is_some();
            let (all, any) = table.shown();
            for (check, bit) in self.checks[checks(i)].iter_mut().zip(BITS) {
                check.disabled = field.disabled;
                check.on = (!known || (all ^ any) & bit == 0).then_some(known && all & bit != 0);
            }
            table.sync_field(field, i != SELECTION);
        }
        let ok = self.chmod().is_some() || self.invalid_octal().is_some();
        self.enable_buttons(|button| button != Button::Ok || ok);
    }
}

impl Table {
    fn sync_field(&mut self, field: &mut LabelledField, recursive: bool) {
        let calculated = matches!(self.octal, Octal::Calculated);
        if !field.disabled && calculated {
            let text = self.calculated();
            if field.field.text() != text {
                let mode = field.field.mode();
                field.field = calculated_field(&text);
                field.field.set_mode(mode);
            }
            if field.field.editor.marked {
                self.before_edit = self.input;
            }
        }
        // Keep the user's octal input intact while the disabled field shows the link's mode.
        field.placeholder = if recursive && calculated && self.change().mask == 0 {
            Some(fl!("permissions-keep-placeholder"))
        } else if field.disabled && self.kind.is_some() {
            Some(self.calculated())
        } else if !field.disabled && calculated && field.field.text().is_empty() {
            Some(fl!("permissions-mixed-placeholder"))
        } else {
            None
        };
    }
}

impl Dialog {
    pub(super) fn permission_bit(&self, index: usize) -> Option<usize> {
        self.permissions.as_ref()?;
        let i = table_of(Focus::Check(index))?;
        Some(index - checks(i).start)
    }

    pub(super) fn permission_stops(&self, stops: &mut Vec<Focus>) {
        for i in self.tables() {
            if !self.fields[i].disabled {
                stops.extend(checks(i).map(Focus::Check));
                stops.push(Focus::Field(i));
            }
        }
        for i in self.owner_fields() {
            if !self.fields[i].disabled {
                stops.push(Focus::Field(i));
            }
        }
        if !self.checks[0].disabled {
            stops.push(Focus::Check(0));
        }
        if self.tab() != 0 && !self.checks[ONE_FILE_SYSTEM].disabled {
            stops.push(Focus::Check(ONE_FILE_SYSTEM));
        }
    }

    pub(super) fn set_focus(&mut self, focus: Focus) {
        if let Some(permissions) = &mut self.permissions
            && let Some(i) = table_of(focus)
        {
            permissions.active = i;
        }
        self.focus = focus;
    }

    pub(super) fn active_key(&self, focus: Focus) -> bool {
        self.permissions
            .as_ref()
            .is_none_or(|p| table_of(focus).is_none_or(|i| p.active == i))
    }

    pub(super) fn permission_heading(&self, hit: impl Fn(&Label, Rect) -> bool) -> Option<Focus> {
        let permissions = self.permissions.as_ref()?;
        self.tables().find_map(|i| {
            let table = &permissions.tables[i];
            (i != SELECTION && !self.fields[i].disabled && hit(&table.heading, table.area.get()))
                .then(|| Focus::Check(checks(i).start))
        })
    }

    #[cfg(test)]
    pub(super) fn heading_keys(&self) -> impl Iterator<Item = char> {
        self.tables().filter_map(|i| {
            let p = self.permissions.as_ref()?;
            p.tables[i]
                .heading
                .letter()
                .filter(|_| !self.fields[i].disabled)
        })
    }

    pub(super) fn permission_stop(&self, action: Action) -> Option<Focus> {
        self.permissions.as_ref()?;
        let Focus::Check(index) = self.focus else {
            return None;
        };
        let table = table_of(self.focus)?;
        let bit = index - checks(table).start;
        let column = bit % 3;
        match action {
            Action::Up if bit < 3 && table == DIRS => Some(Focus::Field(FILES)),
            Action::Up if bit < 3 => self.stops().last().copied(),
            Action::Up => Some(Focus::Check(index - 3)),
            Action::Down if bit >= 9 => Some(Focus::Field(table)),
            Action::Down => Some(Focus::Check(index + 3)),
            Action::Left => Some(Focus::Check(index - column + (column + 2) % 3)),
            Action::Right => Some(Focus::Check(index - column + (column + 1) % 3)),
            _ => None,
        }
    }

    pub(super) fn option_rows(&self, width: usize) -> u16 {
        let width_of = |i: usize| 4 + cells::width(&self.checks[i].label.text);
        1 + u16::from(self.tab() != 0 && width_of(0) + 2 + width_of(ONE_FILE_SYSTEM) > width)
    }

    pub(super) fn permission_rows(&self, width: usize) -> u16 {
        if self.tab() == 0 {
            TABLE_ROWS + 6
        } else {
            2 * RECURSIVE_ROWS + 1 + self.option_rows(width)
        }
    }

    pub(super) fn owner_rows(&self, width: u16) -> u16 {
        if self.permissions.is_some() && width <= window::WIDTH - 4 {
            2
        } else {
            0
        }
    }

    fn rows_below(&self, width: u16, room: u16) -> u16 {
        let focused = matches!(self.focus, Focus::Field(i) if i > DIRS);
        // Keep the inactive heading clickable, and the focused row visible on a short screen.
        let minimum = if self.tab() == 0 {
            TABLE_ROWS + 2
        } else {
            RECURSIVE_ROWS + 1
        };
        if !focused && room < minimum + 2 {
            0
        } else {
            room.min(self.owner_rows(width))
        }
    }

    pub(super) fn draw_permissions(
        &self,
        frame: &mut Frame<'_>,
        (inner, index): (Rect, u16),
        style: (Colors, &Theme),
        spots: &mut Vec<(Focus, Rect)>,
    ) -> u16 {
        let remaining = inner.height.saturating_sub(index);
        let preferred = self.option_rows(usize::from(inner.width));
        let focused_option = matches!(self.focus, Focus::Check(0 | ONE_FILE_SYSTEM));
        let options = preferred
            .min(remaining.saturating_sub(u16::from(!focused_option)))
            .max(1);
        let top = Rect::new(inner.x, inner.y + index, inner.width, remaining);
        let used = if self.tab() == 0 {
            self.draw_selection(frame, (inner, index), style, spots)
        } else {
            let room = remaining - options;
            let buttons = room >= 2 || matches!(self.focus, Focus::Button(_));
            let height = room.saturating_sub(u16::from(buttons));
            self.draw_recursive(frame, Rect { height, ..top }, style, spots)
        };
        let mut row = Rect::new(inner.x, top.y + used, inner.width, 1);
        if self.tab() == 0 {
            self.draw_check(frame, (row, 0), style, spots);
        } else if preferred == 2 && options == 1 {
            let number = if self.focus == Focus::Check(ONE_FILE_SYSTEM) {
                ONE_FILE_SYSTEM
            } else {
                0
            };
            self.draw_check(frame, (row, number), style, spots);
        } else if options == 2 {
            self.draw_check(frame, (row, 0), style, spots);
            row.y += 1;
            self.draw_check(frame, (row, ONE_FILE_SYSTEM), style, spots);
        } else {
            let width = u16::try_from(cells::width(&self.checks[0].label.text) + 4)
                .unwrap_or(u16::MAX)
                .min(row.width);
            self.draw_check(frame, (Rect { width, ..row }, 0), style, spots);
            let offset = (width + 2).min(row.width);
            row.x += offset;
            row.width -= offset;
            self.draw_check(frame, (row, ONE_FILE_SYSTEM), style, spots);
        }
        used + options
    }

    fn draw_selection(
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
        let width = permissions
            .table_width(&self.checks[10..13])
            .min(inner.width);
        let below = self.rows_below(inner.width, room);
        let room = room - below;
        let show_octal = room > 1 || (room == 1 && !matches!(self.focus, Focus::Check(1..)));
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
        let bottom = octal + u16::from(show_octal) + below;
        let body = Rect::new(inner.x, y, inner.width, bottom - y);
        let columns = Columns::draw(frame, body, width, below, style.0);
        if under_header {
            columns.rule(frame, start, glyphs::COLUMN_HEAD, style);
        }
        if above_special {
            columns.rule(frame, y + TABLE_ROWS, glyphs::Lines::SINGLE.tees.1, style);
        }
        if above_octal {
            columns.rule(frame, octal - 1, glyphs::Lines::SINGLE.tees.1, style);
        }
        if above_follow {
            columns.rule(frame, bottom, glyphs::COLUMN_FOOT, style);
        }
        self.draw_matrix(frame, table, SELECTION, style, spots);
        if show_octal {
            let row = Rect::new(inner.x, octal, columns.left.width, 1);
            self.draw_mode(frame, row, SELECTION, style, spots);
        }
        self.draw_owners(frame, columns.owners, style, spots);
        bottom - start + u16::from(above_follow)
    }

    fn draw_recursive(
        &self,
        frame: &mut Frame<'_>,
        area: Rect,
        style: (Colors, &Theme),
        spots: &mut Vec<(Focus, Rect)>,
    ) -> u16 {
        let Some(permissions) = &self.permissions else {
            return 0;
        };
        let (colors, theme) = style;
        let width = permissions
            .table_width(&self.checks[10..13])
            .min(area.width);
        let below = self.rows_below(area.width, area.height);
        let height = (area.height - below).min(2 * RECURSIVE_ROWS);
        let body = Rect {
            height: height + below,
            ..area
        };
        let columns = Columns::draw(frame, body, width, below, colors);
        let left = columns.left;
        let mut y = area.y;
        for i in FILES..=DIRS {
            let table = &permissions.tables[i];
            table.area.set(Rect::default());
            // On a short screen the active table gets its rows first, then its neighbour.
            let rows = if permissions.active == i {
                height.min(RECURSIVE_ROWS)
            } else {
                height.saturating_sub(RECURSIVE_ROWS)
            };
            if rows == 0 {
                continue;
            }
            let end = y + rows;
            if rows > 1 || i != permissions.active {
                let first = y == area.y;
                let join = if first {
                    glyphs::COLUMN_HEAD
                } else {
                    glyphs::Lines::SINGLE.tees.1
                };
                columns.rule(frame, y, join, style);
                let enabled = !self.fields[i].disabled;
                let ink = if enabled {
                    colors
                } else {
                    colors.disabled(theme)
                };
                let spans = label_spans(
                    &table.heading,
                    usize::from(left.width),
                    (ink, enabled),
                    theme,
                );
                let label = Line::from(spans).style(ink.body);
                draw_label(frame, left, y, label, cells::Align::Left);
                table.area.set(Rect::new(left.x, y, left.width, 1));
                y += 1;
            }
            let octal = y + 1 < end || self.focus == Focus::Field(i);
            let matrix = Rect::new(left.x, y, width, end - y - u16::from(octal));
            self.draw_matrix(frame, matrix, i, style, spots);
            if octal {
                self.draw_mode(
                    frame,
                    Rect::new(left.x, end - 1, left.width, 1),
                    i,
                    style,
                    spots,
                );
            }
            y = end;
        }
        let mut owners = columns.owners;
        if owners.x != left.x && height > 1 {
            owners.y += 1;
            owners.height -= 1;
        }
        self.draw_owners(frame, owners, style, spots);
        y += below;
        if body.height + 1 < area.height {
            columns.rule(frame, y, glyphs::COLUMN_FOOT, style);
            y += 1;
        }
        y - area.y
    }

    fn draw_owners(
        &self,
        frame: &mut Frame<'_>,
        area: Rect,
        (colors, theme): (Colors, &Theme),
        spots: &mut Vec<(Focus, Rect)>,
    ) {
        let fields = self.owner_fields();
        let group = self.focus == Focus::Field(fields[1]);
        let skip = usize::from(area.height == 1 && group);
        let mut row = Rect { height: 1, ..area };
        for i in fields.into_iter().skip(skip) {
            if row.y >= area.bottom() {
                break;
            }
            let field = &self.fields[i];
            let ink = if field.disabled {
                colors.disabled(theme)
            } else {
                colors
            };
            let stacked = area.height >= 4;
            let width = if stacked {
                area.width
            } else {
                u16::try_from(cells::width(&field.label.text))
                    .unwrap_or(u16::MAX)
                    .min(area.width.saturating_sub(MIN_INPUT_WIDTH + 1))
            };
            let spans = label_spans(
                &field.label,
                usize::from(width),
                (ink, !field.disabled),
                theme,
            );
            frame.render_widget(Line::from(spans), Rect { width, ..row });
            let mut input = row;
            if stacked {
                input.y += 1;
            } else {
                let offset = (width + 1).min(input.width);
                input.x += offset;
                input.width -= offset;
            }
            self.draw_input(frame, (input, i), (colors, theme), spots);
            row.y = input.y + 1 + u16::from(stacked && area.height > 4);
        }
    }

    fn draw_mode(
        &self,
        frame: &mut Frame<'_>,
        row: Rect,
        i: usize,
        style: (Colors, &Theme),
        spots: &mut Vec<(Focus, Rect)>,
    ) {
        if let Some(permissions) = &self.permissions {
            let mode = &permissions.tables[i];
            let input = mode.draw_octal(
                frame,
                row,
                (&self.fields[i], i == permissions.active),
                i != SELECTION,
                style,
            );
            self.draw_input(frame, (input, i), style, spots);
        }
    }

    fn draw_matrix(
        &self,
        frame: &mut Frame<'_>,
        area: Rect,
        i: usize,
        style: (Colors, &Theme),
        spots: &mut Vec<(Focus, Rect)>,
    ) {
        let Some(permissions) = &self.permissions else {
            return;
        };
        let start = checks(i).start;
        let special = if area.height > TABLE_ROWS {
            TABLE_ROWS
        } else {
            TABLE_ROWS - 1
        };
        let focused = match self.focus {
            Focus::Check(index) if checks(i).contains(&index) => {
                let bit = index - start;
                if bit < 9 {
                    1 + u16::try_from(bit / 3).unwrap_or(0)
                } else {
                    special
                }
            }
            _ => 0,
        };
        let first = (focused + 1).saturating_sub(area.height);
        let label = u16::try_from(permissions.label_width())
            .unwrap_or(u16::MAX)
            .min(area.width / 4);
        let (colors, theme) = style;
        let body = if self.fields[i].disabled {
            colors.body.patch(theme.disabled)
        } else {
            colors.body
        };
        for line in 0..area.height {
            let y = area.y + line;
            let row = first + line;
            if row == special {
                // The special bits share the last row, with or without a rule above them.
                let mut x = area.x;
                for (column, number) in (1..=3).zip(start + 9..) {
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
                    4 => permissions.tables[i].digit(column),
                    _ => {
                        let bit = 3 * usize::from(row - 1) + col;
                        self.draw_check(frame, (cell, start + bit), style, spots);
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
}

impl Table {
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

    fn preview(&self, kind: FileKind, recursive: bool) -> String {
        let (all, mut any) = self.shown();
        if recursive {
            // Unchanged special bits share the execute positions and would hide explicit x or -.
            any = (any & 0o777) | (all & 0o7000);
        }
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
        (field, active): (&LabelledField, bool),
        recursive: bool,
        (colors, theme): (Colors, &Theme),
    ) -> Rect {
        let label = &field.label;
        let width = u16::try_from(cells::width(&label.text)).unwrap_or(u16::MAX);
        // The recursive table headings already identify the file type.
        let room = row.width.saturating_sub(if recursive { 9 } else { 10 });
        let input_width = room
            .saturating_sub(width)
            .clamp(MIN_INPUT_WIDTH, INPUT_WIDTH);
        let spare = room.saturating_sub(input_width);
        let width = width.min(spare);
        let lettered = if field.disabled {
            (colors.disabled(theme), false)
        } else {
            (colors, active)
        };
        let spans = label_spans(label, usize::from(width), lettered, theme);
        frame.render_widget(Line::from(spans), Rect { width, ..row });
        let prefix = (width + 1).min(spare);
        let x = row.x + prefix;
        let mut input = Rect::new(x, row.y, input_width.min(row.right() - x), 1);
        let Some(kind) = self.kind else {
            return input;
        };
        if !field.disabled && matches!(self.octal, Octal::Invalid) {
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
            let mode = self.preview(kind, recursive);
            let preview = cells::fitted(
                if recursive { &mode[1..] } else { &mode },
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
