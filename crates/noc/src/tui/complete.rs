//! Tab completion, as vim's command line completes with `wildmenu` and
//! `wildmode=longest:full,full`: the last part of a path is completed from what its directory
//! holds. One match goes in with `/` after a directory and `:` after a host; of several, the start
//! they share goes in, and a list of them shows by the field, where Tab and the arrows put them
//! in, round through what was typed (ADR 0129); edits of the field filter the list (ADR 0125). The
//! fields of Go to directory, F5, F6, and F7 complete paths; the command line completes the word
//! before the cursor, escaped for sh, as vim's `:!` does, and puts in the entry under the panel's
//! cursor first where it is one of several (ADR 0124). The list matches names by their start, or
//! as fzf ranks them, as the keys after Ctrl+s in it switch, and its case (ADR 0128).

use std::cell::Cell;
use std::cmp::Reverse;

use noc_scroll::scrollbar::Bar;
use noc_vfs::DirEntry;
use ratatui::Frame;
use ratatui::layout::{Position, Rect};
use ratatui::style::Style;
use ratatui::text::{Line, Span};

use super::cells::{self, Align};
use super::decor::Decor;
use super::keymap::Action;
use super::mouse::{Pointer, Press};
use super::pop_up_list::PopUpList;
use super::search::{self, GlyphSpots, Input, Way};
use super::spinner::Shine;
use super::theme::Theme;
use super::window::{Callout, Colors, callout_cells};
use crate::i18n::fl;

/// What sh reads as more than a character of a name, which a backslash goes before.
const SHELL_SPECIAL: &str = " \t\\'\"$`&;|<>()*?[]#!{}";
/// Cells of an icon and the blank after it, in front of a name in the list.
const ICON_CELLS: usize = 2;
/// Cells of the rows of the list at least, as vim's 'pumwidth' has it.
const MIN_WIDTH: usize = 15;

/// What a field takes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Offer {
    /// Directories, as `cd` and F7 take them.
    Dirs,
    /// Directories and files, as the target of F5 and F6 and the command line.
    Any,
}

/// How a name goes in the text.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Quote {
    /// As it is, in a path field.
    Plain,
    /// With a backslash before what sh would read otherwise, on the command line.
    Shell,
}

impl Quote {
    /// `name`, or a part of it, as it goes in the text.
    pub(crate) fn quoted(self, name: &str) -> String {
        match self {
            Self::Plain => name.to_owned(),
            Self::Shell => escape(name),
        }
    }
}

/// A name that completes the text, what goes after it, and as the panels have them, the icon in
/// front of it in the list with `ui.icons`, and the color of its kind over fields.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Candidate {
    pub(crate) name: String,
    pub(crate) kind: Kind,
    pub(crate) icon: Option<char>,
    pub(crate) style: Style,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Kind {
    File,
    Dir,
    Host,
}

impl Candidate {
    /// The name as the list shows it: `/` after a directory, `:` after a host.
    fn text(&self) -> String {
        self.typed(Quote::Plain)
    }

    /// The name as it goes in the text, quoted as `quote` says, with its mark after it.
    pub(crate) fn typed(&self, quote: Quote) -> String {
        let name = quote.quoted(&self.name);
        match self.kind {
            Kind::File => name,
            Kind::Dir => format!("{name}/"),
            Kind::Host => format!("{name}:"),
        }
    }
}

/// `name` escaped for sh as vim's `:!` completion does: a backslash before blanks and the
/// characters sh reads otherwise, and before a `~` at its start.
pub(crate) fn escape(name: &str) -> String {
    let mut escaped = String::with_capacity(name.len());
    for (index, c) in name.chars().enumerate() {
        if SHELL_SPECIAL.contains(c) || (index == 0 && c == '~') {
            escaped.push('\\');
        }
        escaped.push(c);
    }
    escaped
}

/// `text` with its backslash escapes taken out, as sh reads a word: `\x` is `x`; a backslash
/// at the end escapes nothing yet, and goes.
fn unescape(text: &str) -> String {
    let mut plain = String::with_capacity(text.len());
    let mut chars = text.chars();
    while let Some(c) = chars.next() {
        if c == '\\' {
            plain.extend(chars.next());
        } else {
            plain.push(c);
        }
    }
    plain
}

/// The text before the cursor in a path field, cut where completion starts: the directory to
/// read as typed, `dir`, which stays, and `prefix`, the part of a name to complete.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Split {
    pub(crate) dir: String,
    pub(crate) prefix: String,
    /// The prefix may be a host's alias too: nothing marks it as a path yet.
    pub(crate) hosts: bool,
}

/// Cuts `before`, the text before the cursor: after its last `/`; else after `host:` where
/// `is_host` takes the text before the first `:`, or after a `:` at its start where `local`
/// says that it starts a local path; else at its start, where hosts may be meant.
pub(crate) fn split(before: &str, local: bool, is_host: impl Fn(&str) -> bool) -> Split {
    if let Some(slash) = before.rfind('/') {
        return Split {
            dir: before[..=slash].to_owned(),
            prefix: before[slash + 1..].to_owned(),
            hosts: false,
        };
    }
    if let Some((host, rest)) = before.split_once(':')
        && (host.is_empty() && local || !host.is_empty() && is_host(host))
    {
        return Split {
            dir: format!("{host}:"),
            prefix: rest.to_owned(),
            hosts: false,
        };
    }
    Split {
        dir: String::new(),
        prefix: before.to_owned(),
        hosts: true,
    }
}

/// The word before the cursor on the command line, cut where completion starts.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Word {
    /// What stays, as typed: the words before, and the directory of this one.
    pub(crate) keep: String,
    /// The directory the word names, without escapes, up to its last `/`; empty for none.
    pub(crate) dir: String,
    /// The part of a name to complete, without escapes.
    pub(crate) prefix: String,
    /// It is the first word of the command, which names the command.
    pub(crate) first: bool,
    /// Where the word starts in the text.
    pub(crate) start: usize,
}

/// Cuts `before`, a shell command before the cursor, as sh reads its words: the word starts
/// after the last blank or line break that no backslash escapes, and its name after its last
/// `/`.
pub(crate) fn word(before: &str) -> Word {
    let parts = |c: char| matches!(c, ' ' | '\t' | '\n');
    let mut start = 0;
    let mut escaped = false;
    for (offset, c) in before.char_indices() {
        if escaped {
            escaped = false;
        } else if c == '\\' {
            escaped = true;
        } else if parts(c) {
            start = offset + c.len_utf8();
        }
    }
    let typed = &before[start..];
    let cut = typed.rfind('/').map_or(0, |slash| slash + 1);
    Word {
        keep: before[..start + cut].to_owned(),
        dir: unescape(&typed[..cut]),
        prefix: unescape(&typed[cut..]),
        first: before[..start].chars().all(parts),
        start,
    }
}

/// What vim's Left does in the list of a path completed, `word`, in its 'wildoptions' pum:
/// the parent of the directory it lists, to complete in, as `wildmenu_process_key_filenames`
/// works it out: `../` for the current directory, one more `../` after one.
pub(crate) fn up_dir(word: &str) -> String {
    let b = word.as_bytes();
    let at = |k: usize, s: &[u8]| b.get(k..).is_some_and(|rest| rest.starts_with(s));
    // The last `/` before the last character, and the one before it, if any.
    let mut seps = b[..b.len().saturating_sub(1)]
        .iter()
        .enumerate()
        .rev()
        .filter(|&(k, &c)| k > 0 && c == b'/')
        .map(|(k, _)| k);
    let (first, second) = (seps.next(), seps.next());
    let (start, j) = match (first, second) {
        (None, _) => return "../".to_owned(),
        (Some(_), Some(second)) => (second + 1, second),
        (Some(_), None) => (0, 0),
    };
    if at(j, b"/../") {
        format!("{}../", &word[..j + 4])
    } else if j == start && at(j, b"../") {
        format!("{}../", &word[..j + 3])
    } else {
        word[..start].to_owned()
    }
}

/// What vim's Right does in the list of a path completed, `word`, in its 'wildoptions' pum:
/// the directory to complete in, if `word` names one, or one `../` less after `../`; `None`
/// leaves the key to the field.
pub(crate) fn down_dir(word: &str) -> Option<String> {
    if word.ends_with('/') && !word.ends_with("../") {
        return Some(word.to_owned());
    }
    if !word.starts_with("../") {
        return None;
    }
    let b = word.as_bytes();
    let j = (1..b.len()).rev().find(|&k| b[k] == b'/')?;
    let parent = j >= 2 && b[j - 1] == b'.' && b[j - 2] == b'.';
    (parent && (j == 2 || b[j - 3] == b'/')).then(|| word[..j - 2].to_owned())
}

/// What a Tab finds for a prefix.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Outcome {
    /// Nothing matches.
    Nothing,
    /// One match, which goes in, with no list.
    One(Candidate),
    /// Several, in the order of the list: one goes in, and the list shows them all.
    List(Vec<Candidate>),
}

/// The candidates that complete `prefix`, in the order of the list, as `input` matches them: in
/// its plain way those whose names start with it, by their names; as fzf, those it matches, best
/// first, then by their names. Case counts as `input` says; the Unicode form, which macOS keeps
/// names in, never does. Names that start with a dot count where the panels show them, `hidden`,
/// and else only if the prefix does, as in bash.
pub(crate) fn complete(
    prefix: &str,
    candidates: &[Candidate],
    hidden: bool,
    input: Input,
) -> Outcome {
    let shown = candidates
        .iter()
        .filter(|candidate| hidden || !candidate.name.starts_with('.') || prefix.starts_with('.'));
    let mut scored: Vec<(Reverse<u32>, &Candidate)> = if input.way() == Way::Fzf {
        // nucleo takes the first character of each grapheme, the base letter alone in NFD.
        let mut matcher = input.matcher(&noc_pattern::nfc(prefix));
        shown
            .filter_map(|candidate| {
                let score = matcher.score(&noc_pattern::nfc(&candidate.name))?;
                Some((Reverse(score), candidate))
            })
            .collect()
    } else {
        let fold = !input.case().counts(prefix, false);
        let typed = search::form(prefix, fold);
        shown
            .filter(|candidate| search::form(&candidate.name, fold).starts_with(&typed))
            .map(|candidate| (Reverse(0), candidate))
            .collect()
    };
    // Folded once per name: an edit sorts them again with each key typed.
    scored.sort_by_cached_key(|&(score, candidate)| {
        let folded = noc_pattern::fold(&candidate.name).into_owned();
        (score, folded, candidate.name.clone(), candidate.kind as u8)
    });
    let mut matches: Vec<Candidate> = scored
        .into_iter()
        .map(|(_, candidate)| candidate.clone())
        .collect();
    matches.dedup();
    match matches.len() {
        0 => Outcome::Nothing,
        1 => matches.pop().map_or(Outcome::Nothing, Outcome::One),
        _ => Outcome::List(matches),
    }
}

/// The start that all of `matches` share, as vim's `wildmode=longest` puts it in, where it
/// starts with `prefix`, as `input` takes its case, and is longer: as the names have it, case
/// too, and cut where it would split a character of one of them in NFC, which matching reads.
/// As fzf matches, the names need not start with what was typed, and then none is shared.
pub(crate) fn common(prefix: &str, matches: &[Candidate], input: Input) -> Option<String> {
    let (first, others) = matches.split_first()?;
    let mut common = first.name.as_str();
    for other in others {
        let same = common
            .chars()
            .zip(other.name.chars())
            .take_while(|(a, b)| a == b)
            .map(|(a, _)| a.len_utf8())
            .sum();
        common = &common[..same];
    }
    while !matches
        .iter()
        .all(|item| noc_pattern::nfc(&item.name).starts_with(&*noc_pattern::nfc(common)))
    {
        let last = common.chars().next_back()?;
        common = &common[..common.len() - last.len_utf8()];
    }
    let fold = !input.case().counts(prefix, false);
    let (typed, shared) = (search::form(prefix, fold), search::form(common, fold));
    (shared.len() > typed.len() && shared.starts_with(&typed)).then(|| common.to_owned())
}

/// Entries of a directory listing, as candidates: those that a field can hold, of what it
/// takes, with the icons of `decor`'s, where it has icons, and the colors of `theme`'s. Names
/// that are not UTF-8 or hold control characters cannot be typed, so they are left out.
pub(crate) fn from_names(
    entries: impl IntoIterator<Item = DirEntry>,
    offer: Offer,
    (decor, theme): (Decor, &Theme),
) -> Vec<Candidate> {
    entries
        .into_iter()
        .filter(|entry| offer == Offer::Any || entry.is_dir_like())
        .filter_map(|entry| {
            let kind = if entry.is_dir_like() {
                Kind::Dir
            } else {
                Kind::File
            };
            let icon = decor.icons().then(|| decor.kind(&entry));
            let style = theme.field_entry(&entry);
            let name = String::from_utf8(entry.name).ok()?;
            if name.chars().any(char::is_control) || name == "." || name == ".." {
                return None;
            }
            Some(Candidate {
                name,
                kind,
                icon,
                style,
            })
        })
        .collect()
}

/// The list of matches by a field, after a Tab that found several, as vim's `wildmenu`, or
/// after Ctrl+d or an edit, with no row chosen until a move: the match on the row chosen is in
/// the field; with none, what was typed is.
#[derive(Debug)]
pub(crate) struct Choices {
    items: Vec<Candidate>,
    quote: Quote,
    /// The row whose match is in the field; `None` while what was typed is.
    chosen: Option<usize>,
    /// The row the first move on goes to from what was typed; the first after that.
    first: usize,
    rows: PopUpList,
    /// Where the last render drew the glyphs of how it matches, for the mouse.
    glyphs: Cell<Option<GlyphSpots>>,
    /// Nothing matches since a switch of how it matches, and it says so in place of its rows.
    nothing: bool,
}

/// What a key or a press did to the list.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum ChoicesEvent {
    /// Put this in place of the part completed: a match, or for `None` what was typed; and
    /// with `close`, close the list.
    Show { text: Option<String>, close: bool },
    /// Close the list and leave the field as it is: the match chosen, or what was typed with
    /// the start the matches share that a Tab put in.
    Closed,
    /// The key is not for the list: it goes to the field, whose edits filter the list, and
    /// any other key closes it, the text staying as it is.
    Passed,
}

impl Choices {
    /// The list of `items`, quoted as `quote` says, with none chosen; the first move on goes to
    /// the row `first`, on the command line the entry under the panel's cursor.
    pub(crate) fn new(items: Vec<Candidate>, quote: Quote, first: usize) -> Self {
        Self {
            rows: PopUpList::new(items.len()),
            items,
            quote,
            chosen: None,
            first,
            glyphs: Cell::default(),
            nothing: false,
        }
    }

    /// A list whose names are still to come, of none yet: nothing shows until the skeleton of
    /// its `rows` rows does.
    pub(crate) fn to_come(rows: usize) -> Self {
        Self {
            rows: PopUpList::new(rows),
            ..Self::new(Vec::new(), Quote::Plain, 0)
        }
    }

    /// The list that nothing matches after a switch of how it matches: it stays, and says so in
    /// place of its rows, so that the keys after Ctrl+s still reach it (ADR 0161).
    pub(crate) fn nothing() -> Self {
        Self {
            rows: PopUpList::new(1),
            nothing: true,
            ..Self::new(Vec::new(), Quote::Plain, 0)
        }
    }

    /// How many matches it has: none while its names are to come, or where nothing matches.
    pub(crate) fn matches(&self) -> usize {
        self.items.len()
    }

    /// The text of the match in the field; `None` while none is chosen.
    pub(crate) fn current(&self) -> Option<String> {
        let item = self.items.get(self.chosen?)?;
        Some(item.typed(self.quote))
    }

    /// Down and Up put the next match in and the one before, and the page keys as many on as
    /// the list shows, round through what was typed; Tab as Down, but it keeps the only match;
    /// Ctrl+y keeps the match, or where none is chosen the one Tab would put in, Enter what is
    /// in the field, and Ctrl+e puts back what was typed, without the start the matches share
    /// that a Tab put in, as vim does; Ctrl+d puts it back too, but the list stays, for it to
    /// be listed again.
    pub(crate) fn handle(&mut self, action: Action) -> ChoicesEvent {
        self.rows.follow();
        let page = self.rows.shown();
        let chosen = match action {
            Action::Complete if self.items.len() == 1 => {
                self.chosen = Some(0);
                return self.show(true);
            }
            Action::Down | Action::Complete => self.moved(true, 1),
            Action::Up => self.moved(false, 1),
            Action::PageDown => self.moved(true, page),
            Action::PageUp => self.moved(false, page),
            Action::ListCompletions => None,
            Action::AcceptCompletion => {
                self.chosen = self.chosen.or(Some(self.first));
                return self.show(true);
            }
            Action::Confirm => return ChoicesEvent::Closed,
            Action::CancelCompletion => {
                return ChoicesEvent::Show {
                    text: None,
                    close: true,
                };
            }
            _ => return ChoicesEvent::Passed,
        };
        self.choose(chosen);
        self.show(false)
    }

    /// Puts the match of the row `chosen` in, or with `None` what was typed; from there on,
    /// the list goes round from its first row.
    fn choose(&mut self, chosen: Option<usize>) {
        self.chosen = chosen;
        self.first = 0;
    }

    fn show(&self, close: bool) -> ChoicesEvent {
        ChoicesEvent::Show {
            text: self.current(),
            close,
        }
    }

    /// The row `by` rows on, or back, as vim goes: from the last row, or the first going back,
    /// to what was typed; from there, to the first row, or the row `first` at first, or the
    /// last going back.
    fn moved(&self, forward: bool, by: usize) -> Option<usize> {
        let last = self.items.len().checked_sub(1)?;
        match (self.chosen, forward) {
            (None, true) => Some(self.first.min(last)),
            (None, false) => Some(last),
            (Some(row), true) if row >= last => None,
            (Some(row), true) => Some((row + by).min(last)),
            (Some(0), false) => None,
            (Some(row), false) => Some(row.saturating_sub(by)),
        }
    }

    /// The scroll bar of the last render, for the mouse.
    pub(crate) fn bar(&self) -> Option<Bar> {
        self.rows.bar()
    }

    /// Shows the rows from `top`, where the thumb of the scroll bar was dragged, and leaves the
    /// match in the field as it is.
    pub(crate) fn scroll_to(&mut self, top: usize) {
        self.rows.scroll_to(top, None);
    }

    /// Whether the list was drawn over `at`.
    pub(crate) fn contains(&self, at: Position) -> bool {
        self.rows.contains(at)
    }

    /// What a click at `at` on a glyph of how it matches stands for: the keys after Ctrl+s that
    /// go to the next case, or the next way.
    pub(crate) fn glyph_at(&self, at: Position) -> Option<Action> {
        self.glyphs.get()?.action_at(at)
    }

    /// Takes a press of the mouse on the list: a click puts the match of its row in, as a move
    /// does, and a double click also closes the list, as Ctrl+y.
    pub(crate) fn pointer(&mut self, pointer: Pointer) -> Option<ChoicesEvent> {
        let close = match pointer.press {
            Press::Click => false,
            Press::DoubleClick => true,
            Press::RightClick | Press::WheelUp | Press::WheelDown | Press::Drag => return None,
        };
        let row = self.rows.row_at(pointer.at)?;
        self.choose(Some(row));
        self.rows.hold();
        Some(self.show(close))
    }

    /// The widest row, in cells, its icon too, or what it says where nothing matches, and at
    /// least [`MIN_WIDTH`].
    pub(crate) fn width(&self) -> u16 {
        let least = if self.nothing {
            callout_cells(&fl!("picker-nothing")).max(MIN_WIDTH)
        } else {
            MIN_WIDTH
        };
        let widest = self
            .items
            .iter()
            .map(|item| icon_cells(item) + row_text(item).1)
            .fold(least, usize::max);
        u16::try_from(widest).unwrap_or(u16::MAX)
    }

    /// The cells in front of the names: their icons and a blank, or none.
    pub(crate) fn lead(&self) -> u16 {
        let lead = self.items.iter().map(icon_cells).max().unwrap_or(0);
        u16::try_from(lead).unwrap_or(0)
    }

    /// Draws the list in a frame around `field`'s columns, under it, or above it where there is
    /// more room there, within `area`, in the colors of text fields of `colors`, as the list of
    /// a combo box, each name in the color of its kind but under the cursor, whose colors
    /// replace it, as in the panels; and the glyphs of how `input` matches at the right end of
    /// its bottom line, where they fit.
    pub(crate) fn render(
        &self,
        frame: &mut Frame<'_>,
        (field, area): (Rect, Rect),
        input: Input,
        colors: Colors,
        theme: &Theme,
    ) {
        let around = around(field);
        if self.nothing {
            let says = (Callout::Info, fl!("picker-nothing"));
            let looks = (colors, theme);
            self.rows
                .render_callout(frame, (around, area), around.width, says, looks);
            self.render_mark(frame, input, colors, theme);
            return;
        }
        // Its names still to come, before its skeleton shows.
        if self.items.is_empty() {
            return;
        }
        let row = |row: usize, width: usize, style: Style| {
            let Some(item) = self.items.get(row) else {
                return Vec::new();
            };
            let style = if self.chosen == Some(row) {
                style
            } else {
                style.patch(item.style)
            };
            // The icon toned down, as in the panels.
            let mut spans: Vec<Span<'static>> = item
                .icon
                .map(|icon| Span::styled(format!("{icon} "), Theme::icon(style)))
                .into_iter()
                .collect();
            let styles = (style, theme.truncated_cursor);
            spans.extend(cells::fit(
                &row_text(item).0,
                width.saturating_sub(icon_cells(item)),
                Align::Left,
                styles,
                theme.glyphs.marks,
            ));
            spans
        };
        let place = (around, area);
        self.rows.render(
            frame,
            place,
            around.width,
            self.chosen,
            (colors, theme),
            row,
        );
        self.render_mark(frame, input, colors, theme);
    }

    /// Draws the list as [`render`](Self::render) places it, with the skeleton of its rows in
    /// place of them, which `shine`, if any, crosses, while its names are on their way: as many
    /// rows as it has, or as its names to come had the last time.
    pub(crate) fn render_skeleton(
        &self,
        frame: &mut Frame<'_>,
        (field, area): (Rect, Rect),
        input: Input,
        (colors, theme): (Colors, &Theme),
        shine: Option<Shine<'_>>,
    ) {
        let around = around(field);
        let looks = (colors, theme);
        self.rows
            .render_skeleton(frame, (around, area), around.width, looks, shine);
        self.render_mark(frame, input, colors, theme);
    }

    /// Draws the glyphs of how `input` matches at the right end of the bottom line of the frame
    /// last drawn, where they fit.
    fn render_mark(&self, frame: &mut Frame<'_>, input: Input, colors: Colors, theme: &Theme) {
        self.glyphs.set(None);
        let outer = self.rows.frame();
        let mark = input.mark(false, colors.input_style(), theme);
        let width = u16::try_from(mark.width()).unwrap_or(u16::MAX);
        // Inside the corners of the frame.
        if outer.height > 0 && width.saturating_add(2) <= outer.width {
            let at = Rect::new(outer.right() - 1 - width, outer.bottom() - 1, width, 1);
            frame.render_widget(Line::from(mark.spans()), at);
            self.glyphs.set(Some(mark.drawn_at(at.x, at.y)));
        }
    }
}

/// The columns of `field` with the frame of the list on either side.
fn around(field: Rect) -> Rect {
    Rect {
        x: field.x.saturating_sub(1),
        width: field.width.saturating_add(2),
        ..field
    }
}

fn icon_cells(item: &Candidate) -> usize {
    item.icon.map_or(0, |_| ICON_CELLS)
}

/// The row of `item` as the list shows it, safe for the terminal, and its width in cells.
fn row_text(item: &Candidate) -> (String, usize) {
    let text = cells::sanitize(item.text().as_bytes());
    let width = cells::width(&text);
    (text, width)
}

#[cfg(test)]
mod tests {
    use noc_vfs::{FileKind, Metadata};
    use ratatui::Terminal;
    use ratatui::backend::TestBackend;
    use ratatui::style::Modifier;

    use super::*;
    use crate::tui::search::Case;
    use crate::tui::theme::ColorDepth;

    fn dir(name: &str) -> Candidate {
        Candidate {
            name: name.to_owned(),
            kind: Kind::Dir,
            icon: None,
            style: Style::new(),
        }
    }

    fn file(name: &str) -> Candidate {
        Candidate {
            name: name.to_owned(),
            kind: Kind::File,
            icon: None,
            style: Style::new(),
        }
    }

    fn host(name: &str) -> Candidate {
        Candidate {
            name: name.to_owned(),
            kind: Kind::Host,
            icon: None,
            style: Style::new(),
        }
    }

    fn entry(name: &[u8], kind: FileKind, mode: u32, target_kind: Option<FileKind>) -> DirEntry {
        DirEntry {
            name: name.to_vec(),
            metadata: Metadata {
                kind,
                size: None,
                permissions: Some(mode),
                modified: None,
                uid: None,
                gid: None,
                inode: None,
            },
            target_kind,
            link_target: None,
        }
    }

    fn show(text: Option<&str>, close: bool) -> ChoicesEvent {
        ChoicesEvent::Show {
            text: text.map(str::to_owned),
            close,
        }
    }

    /// The list of `items` with its first row chosen, as after a Tab in it.
    fn chosen(items: Vec<Candidate>, quote: Quote) -> Choices {
        let mut choices = Choices::new(items, quote, 0);
        choices.handle(Action::Down);
        choices
    }

    #[test]
    fn left_and_right_go_up_and_down_the_directories_as_vims_pop_up_menu() {
        // Checked against vim 9.1 with 'wildoptions' pum.
        assert_eq!(up_dir("alpha/one"), "");
        assert_eq!(up_dir("alpha/sub/f1"), "alpha/");
        assert_eq!(up_dir("alpha/sub/"), "");
        assert_eq!(up_dir("a b"), "../");
        assert_eq!(up_dir(""), "../");
        assert_eq!(up_dir("../bin/"), "../../");
        assert_eq!(up_dir("../bin/mycmd"), "../");
        assert_eq!(up_dir("x/../y"), "x/../../");
        assert_eq!(down_dir("alpha/"), Some("alpha/".to_owned()));
        assert_eq!(down_dir("alpine.txt"), None);
        assert_eq!(down_dir("../"), Some(String::new()));
        assert_eq!(down_dir("../../A.patch"), Some("../".to_owned()));
        assert_eq!(down_dir("../x"), Some(String::new()));
        assert_eq!(down_dir("../bin/mycmd"), None);
    }

    #[test]
    fn splits_after_the_last_slash_or_a_host() {
        let hosts = |host: &str| host == "web";
        let cut = |before: &str| split(before, false, hosts);
        assert_eq!(
            cut("/srv/www/lo"),
            Split {
                dir: "/srv/www/".to_owned(),
                prefix: "lo".to_owned(),
                hosts: false,
            }
        );
        assert_eq!(cut("web:/var/").dir, "web:/var/");
        assert_eq!(
            cut("web:ap"),
            Split {
                dir: "web:".to_owned(),
                prefix: "ap".to_owned(),
                hosts: false,
            }
        );
        assert_eq!(
            cut("we"),
            Split {
                dir: String::new(),
                prefix: "we".to_owned(),
                hosts: true,
            }
        );
        // Not a host this field takes: a name with a colon.
        assert_eq!(cut("db:x").dir, "");
        assert_eq!(cut("db:x").prefix, "db:x");
        assert_eq!(cut("").prefix, "");
        // A colon at the start is a name, unless the field takes it as the local side.
        assert_eq!(cut(":sr").dir, "");
        assert_eq!(
            split(":sr", true, hosts),
            Split {
                dir: ":".to_owned(),
                prefix: "sr".to_owned(),
                hosts: false,
            }
        );
        assert_eq!(split(":/srv/w", true, hosts).dir, ":/srv/");
    }

    #[test]
    fn the_word_before_the_cursor_starts_after_a_blank_no_backslash_escapes() {
        assert_eq!(
            word("ls -l src/ma"),
            Word {
                keep: "ls -l src/".to_owned(),
                dir: "src/".to_owned(),
                prefix: "ma".to_owned(),
                first: false,
                start: 6,
            }
        );
        assert_eq!(
            word("  gi"),
            Word {
                keep: "  ".to_owned(),
                dir: String::new(),
                prefix: "gi".to_owned(),
                first: true,
                start: 2,
            }
        );
        let escaped = word("cat my\\ dir/a\\ \\$b");
        assert_eq!(escaped.keep, "cat my\\ dir/");
        assert_eq!(escaped.dir, "my dir/");
        assert_eq!(escaped.prefix, "a $b");
        assert!(!escaped.first);
        // An escaped backslash escapes no blank after it.
        assert_eq!(word("echo a\\\\ b").prefix, "b");
        // A line break parts words too, and a backslash at the cursor waits for what it
        // escapes.
        assert_eq!(word("make \\\n  ins\\").prefix, "ins");
        assert_eq!(word("make \\\n  ins\\").keep, "make \\\n  ");
        assert_eq!(word("./run").keep, "./");
        assert!(word("./run").first);
        assert_eq!(word("").prefix, "");
        assert!(word("").first);
        assert!(word("ls ").prefix.is_empty() && !word("ls ").first);
    }

    #[test]
    fn names_are_escaped_for_sh_as_vims_bang_completion_does() {
        assert_eq!(escape("plain-name_1.txt"), "plain-name_1.txt");
        assert_eq!(escape("my file"), "my\\ file");
        assert_eq!(
            escape("a\tb\\c'd\"e$f`g&h;i|j<k>l(m)n*o?p[q]r#s!t{u}"),
            "a\\\tb\\\\c\\'d\\\"e\\$f\\`g\\&h\\;i\\|j\\<k\\>l\\(m\\)n\\*o\\?p\\[q\\]r\\#s\\!t\\{u\\}"
        );
        assert_eq!(escape("~notes~"), "\\~notes~", "a tilde only at the start");
        assert_eq!(unescape(&escape("a b$~")), "a b$~");
        assert_eq!(
            dir("my dir").typed(Quote::Shell),
            "my\\ dir/",
            "the slash as it is"
        );
        assert_eq!(dir("my dir").typed(Quote::Plain), "my dir/");
    }

    /// The list's way `way`, with smart case.
    fn input(way: Way) -> Input {
        Input::new(search::Kind::COMPLETION, way)
    }

    /// What completes `prefix` by the start of the names, with smart case.
    fn plain(prefix: &str, candidates: &[Candidate], hidden: bool) -> Outcome {
        complete(prefix, candidates, hidden, input(Way::Plain))
    }

    /// What completes `prefix` as fzf matches, with smart case.
    fn fzf(prefix: &str, candidates: &[Candidate], hidden: bool) -> Outcome {
        complete(prefix, candidates, hidden, input(Way::Fzf))
    }

    #[test]
    fn one_match_goes_in_with_its_mark() {
        assert_eq!(
            plain("lo", &[dir("logs"), file("x")], false),
            Outcome::One(dir("logs"))
        );
        assert_eq!(dir("logs").typed(Quote::Plain), "logs/");
        assert_eq!(host("web").typed(Quote::Plain), "web:");
        assert_eq!(file("notes.txt").typed(Quote::Plain), "notes.txt");
        assert_eq!(
            plain("we", &[host("web"), dir("x")], false),
            Outcome::One(host("web"))
        );
        assert_eq!(plain("zz", &[dir("logs")], false), Outcome::Nothing);
        assert_eq!(
            plain("og", &[dir("logs")], false),
            Outcome::Nothing,
            "the start"
        );
    }

    #[test]
    fn several_go_in_a_list_in_its_order_with_no_common_part_first() {
        let candidates = vec![dir("project-b"), dir("project-a"), file("other")];
        for by in [plain, fzf] {
            assert_eq!(
                by("pr", &candidates, false),
                Outcome::List(vec![dir("project-a"), dir("project-b")])
            );
            assert_eq!(
                by("", &[dir("b"), dir("a"), dir("a")], false),
                Outcome::List(vec![dir("a"), dir("b")]),
                "each once"
            );
        }
    }

    #[test]
    fn dot_names_show_as_the_panels_show_them_or_for_a_dot() {
        let candidates = vec![dir(".git"), dir("src"), dir("Docs")];
        for by in [plain, fzf] {
            assert_eq!(
                by("", &candidates, false),
                Outcome::List(vec![dir("Docs"), dir("src")])
            );
            assert_eq!(by(".", &candidates, false), Outcome::One(dir(".git")));
            assert_eq!(
                by("", &candidates, true),
                Outcome::List(vec![dir(".git"), dir("Docs"), dir("src")]),
                "as the panels show them"
            );
        }
        assert_eq!(fzf("gt", &candidates, false), Outcome::Nothing);
    }

    #[test]
    fn case_counts_as_the_list_says_smart_case_first_and_the_unicode_form_never() {
        let candidates = [dir("Desktop"), dir("dev")];
        assert_eq!(
            plain("d", &candidates, false),
            Outcome::List(vec![dir("Desktop"), dir("dev")])
        );
        assert_eq!(
            plain("D", &candidates, false),
            Outcome::One(dir("Desktop")),
            "a capital counts"
        );
        let ignore = input(Way::Plain).with_case(Case::Ignore);
        assert_eq!(
            complete("D", &candidates, false, ignore),
            Outcome::List(vec![dir("Desktop"), dir("dev")])
        );
        let exact = input(Way::Plain).with_case(Case::Match);
        assert_eq!(
            complete("d", &candidates, false, exact),
            Outcome::One(dir("dev"))
        );
        assert_eq!(
            fzf("D", &candidates, false),
            Outcome::One(dir("Desktop")),
            "fzf too"
        );
        // macOS keeps names decomposed.
        let cafe = dir("cafe\u{301}");
        let short = dir("\u{43c}\u{43e}\u{438}\u{306}");
        for way in [Way::Plain, Way::Fzf] {
            for case in [Case::Smart, Case::Match] {
                let input = input(way).with_case(case);
                let typed = complete("caf\u{e9}", std::slice::from_ref(&cafe), false, input);
                assert_eq!(typed, Outcome::One(cafe.clone()), "{way:?} {case:?}");
                let typed = complete(
                    "\u{43c}\u{43e}\u{439}",
                    std::slice::from_ref(&short),
                    false,
                    input,
                );
                assert_eq!(typed, Outcome::One(short.clone()), "{way:?} {case:?}");
            }
        }
    }

    #[test]
    fn fzf_puts_the_best_first_then_the_names_in_their_order() {
        let candidates = vec![
            file("heatmap.rs"),
            file("my-app.rs"),
            file("map.rs"),
            file("other"),
        ];
        assert_eq!(
            fzf("map", &candidates, false),
            Outcome::List(vec![file("map.rs"), file("my-app.rs"), file("heatmap.rs")])
        );
        assert_eq!(
            plain("map", &candidates, false),
            Outcome::One(file("map.rs"))
        );
    }

    #[test]
    fn listings_become_candidates_that_can_be_typed() {
        let entries = vec![
            entry(b"src", FileKind::Dir, 0o755, None),
            entry(b"notes", FileKind::File, 0o644, None),
            entry(b"\xff", FileKind::Dir, 0o755, None),
            entry(b"a\nb", FileKind::Dir, 0o755, None),
        ];
        let plain = (Decor::new(false), &Theme::mc_classic());
        assert_eq!(
            from_names(entries.clone(), Offer::Dirs, plain),
            vec![dir("src")]
        );
        assert_eq!(
            from_names(entries, Offer::Any, plain),
            vec![dir("src"), file("notes")],
            "no icons without them, and no colors on the cyan of mc-classic"
        );
    }

    #[test]
    fn candidates_have_the_icons_and_the_colors_of_the_panels() {
        let decor = Decor::new(true);
        let theme = Theme::by_name("noon-dark", ColorDepth::TrueColor).unwrap();
        let entries = vec![
            entry(b"src", FileKind::Dir, 0o755, None),
            entry(b"opt", FileKind::Symlink, 0o777, Some(FileKind::Dir)),
            entry(b"conf", FileKind::Symlink, 0o777, Some(FileKind::File)),
            entry(b"gone", FileKind::Symlink, 0o777, None),
            entry(b"run", FileKind::File, 0o755, None),
            entry(b"main.rs", FileKind::File, 0o644, None),
        ];
        let candidates = from_names(entries.clone(), Offer::Any, (decor, &theme));
        for (candidate, entry) in candidates.iter().zip(&entries) {
            let name = &candidate.name;
            assert_eq!(candidate.icon, Some(decor.kind(entry)), "{name}");
            assert_eq!(candidate.style, theme.entry(entry), "{name}");
        }
        let kinds: Vec<Kind> = candidates.iter().map(|candidate| candidate.kind).collect();
        let (dir, file) = (Kind::Dir, Kind::File);
        assert_eq!(
            kinds,
            [dir, dir, file, file, file, file],
            "a link as what it leads to"
        );
    }

    #[test]
    fn an_icon_goes_toned_down_in_front_of_its_name() {
        let theme = Theme::mc_classic();
        let icon = |name: &str| Candidate {
            icon: Some('I'),
            ..dir(name)
        };
        let choices = chosen(vec![icon("alpha"), icon("beta")], Quote::Plain);
        assert_eq!(choices.lead(), 2);
        let long = Choices::new(vec![icon("a-long-directory")], Quote::Plain, 0);
        assert_eq!(
            long.width(),
            2 + 17,
            "the icon, then the name and its slash"
        );
        assert_eq!(Choices::new(vec![dir("alpha")], Quote::Plain, 0).lead(), 0);
        let terminal = draw_themed(&choices, Rect::new(2, 1, 10, 1), &theme);
        let buffer = terminal.backend().buffer();
        let alpha = crate::tui::mouse::find(buffer, "I alpha/");
        assert_eq!(alpha.x, 3, "after the frame and a blank");
        let plain = Colors::plain(&theme);
        for (y, row) in [
            (alpha.y, plain.selected_style()),
            (alpha.y + 1, plain.input_style()),
        ] {
            let mark = buffer[(alpha.x, y)].style();
            let want = Theme::icon(Style::reset().patch(row));
            assert_eq!((mark.fg, mark.bg), (want.fg, want.bg), "the row's colors");
            assert!(mark.add_modifier.contains(Modifier::DIM), "dim");
            assert!(!buffer[(alpha.x + 2, y)].modifier.contains(Modifier::DIM));
        }
    }

    #[test]
    fn names_are_in_the_colors_of_their_kinds_but_under_the_cursor() {
        let theme = Theme::by_name("noon-dark", ColorDepth::TrueColor).unwrap();
        let of = |name: &str, style| Candidate {
            icon: Some('I'),
            style,
            ..file(name)
        };
        let items = vec![of("alpha", theme.directory), of("beta", theme.executable)];
        let choices = chosen(items, Quote::Plain);
        let terminal = draw_themed(&choices, Rect::new(2, 1, 10, 1), &theme);
        let buffer = terminal.backend().buffer();
        let at = |text: &str| crate::tui::mouse::find(buffer, text);
        let colors = |at: Position| (buffer[at].fg, buffer[at].bg);
        let plain = Colors::plain(&theme);
        let field = plain.input_style().bg.unwrap();
        let beta = at("beta");
        let executable = theme.executable.fg.unwrap();
        assert_eq!(colors(beta), (executable, field), "over the field");
        let icon = Position::new(beta.x - 2, beta.y);
        assert_eq!(colors(icon), (executable, field), "the icon too");
        assert!(buffer[icon].modifier.contains(Modifier::DIM), "toned down");
        let cursor = Style::reset().patch(plain.selected_style());
        let alpha = at("alpha");
        assert_eq!(
            colors(alpha),
            (cursor.fg.unwrap(), cursor.bg.unwrap()),
            "the cursor's colors in place of the kind's"
        );
        assert!(!buffer[alpha].modifier.contains(Modifier::BOLD));
    }

    #[test]
    fn moves_go_round_through_what_was_typed() {
        let mut choices = chosen(vec![dir("a"), dir("b"), host("c")], Quote::Plain);
        assert_eq!(choices.current().as_deref(), Some("a/"), "the first is in");
        assert_eq!(choices.handle(Action::Down), show(Some("b/"), false));
        assert_eq!(choices.handle(Action::Down), show(Some("c:"), false));
        assert_eq!(
            choices.handle(Action::Down),
            show(None, false),
            "after the last, what was typed"
        );
        assert_eq!(choices.handle(Action::Down), show(Some("a/"), false));
        assert_eq!(
            choices.handle(Action::Up),
            show(None, false),
            "before the first, what was typed"
        );
        assert_eq!(choices.handle(Action::Up), show(Some("c:"), false));
        assert_eq!(choices.handle(Action::Up), show(Some("b/"), false));
    }

    #[test]
    fn pages_stop_at_the_ends_then_go_round_through_what_was_typed() {
        let items = (0..25).map(|n| file(&format!("f{n:02}"))).collect();
        let mut choices = chosen(items, Quote::Plain);
        assert_eq!(choices.handle(Action::PageDown), show(Some("f10"), false));
        assert_eq!(choices.handle(Action::PageDown), show(Some("f20"), false));
        assert_eq!(choices.handle(Action::PageDown), show(Some("f24"), false));
        assert_eq!(choices.handle(Action::PageDown), show(None, false));
        assert_eq!(choices.handle(Action::PageDown), show(Some("f00"), false));
        assert_eq!(choices.handle(Action::PageUp), show(None, false));
        assert_eq!(choices.handle(Action::PageUp), show(Some("f24"), false));
        assert_eq!(choices.handle(Action::PageUp), show(Some("f14"), false));
        // Where fewer rows fit, as many as show.
        let items = (0..25).map(|n| file(&format!("f{n:02}"))).collect();
        let mut choices = chosen(items, Quote::Plain);
        let text = draw(&mut choices, Rect::new(2, 1, 10, 1));
        assert_eq!(choices.rows.shown(), 4, "{text}");
        assert_eq!(choices.handle(Action::PageDown), show(Some("f04"), false));
        assert_eq!(choices.handle(Action::PageUp), show(Some("f00"), false));
    }

    #[test]
    fn ctrl_y_keeps_the_match_ctrl_e_puts_back_what_was_typed_and_other_keys_pass() {
        let mut choices = chosen(vec![dir("my dir"), file("x")], Quote::Shell);
        assert_eq!(
            choices.handle(Action::AcceptCompletion),
            show(Some("my\\ dir/"), true)
        );
        choices.handle(Action::Down);
        assert_eq!(choices.handle(Action::CancelCompletion), show(None, true));
        assert_eq!(choices.handle(Action::Backspace), ChoicesEvent::Passed);
        assert_eq!(choices.handle(Action::NormalMode), ChoicesEvent::Passed);
        // Enter keeps what is in the field, chosen or not.
        assert_eq!(choices.handle(Action::Confirm), ChoicesEvent::Closed);
        // With none chosen, Ctrl+y keeps the first.
        let mut choices = Choices::new(vec![dir("a"), dir("b")], Quote::Plain, 0);
        assert_eq!(choices.current(), None, "what was typed is in");
        assert_eq!(choices.handle(Action::Confirm), ChoicesEvent::Closed);
        assert_eq!(
            choices.handle(Action::AcceptCompletion),
            show(Some("a/"), true)
        );
    }

    #[test]
    fn the_start_the_matches_share_goes_in_as_the_names_have_it() {
        let plain = input(Way::Plain);
        let docs = [dir("Documents"), dir("Documentation")];
        assert_eq!(common("Doc", &docs, plain).as_deref(), Some("Document"));
        assert_eq!(
            common("doc", &docs, plain).as_deref(),
            Some("Document"),
            "their case, as smart case matched them"
        );
        assert_eq!(common("Document", &docs, plain), None, "nothing more");
        assert_eq!(common("doc", &[dir("Docs"), dir("docs")], plain), None);
        assert_eq!(common("", &[dir("a"), dir("b")], plain), None);
        let fzf = input(Way::Fzf);
        assert_eq!(common("doc", &docs, fzf).as_deref(), Some("Document"));
        let maps = [file("map.rs"), file("heatmap.rs")];
        assert_eq!(common("map", &maps, fzf), None, "not their start");
        // macOS keeps names decomposed: never half a character.
        let accents = [dir("cafe\u{301}-a"), dir("cafe\u{300}-b")];
        assert_eq!(common("ca", &accents, plain).as_deref(), Some("caf"));
        let same = [dir("cafe\u{301}-a"), dir("cafe\u{301}-b")];
        assert_eq!(
            common("caf\u{e9}", &same, plain).as_deref(),
            Some("cafe\u{301}-"),
            "as the names have it"
        );
    }

    #[test]
    fn the_first_move_goes_to_the_row_it_was_given_then_round_from_the_first() {
        let three = || vec![dir("a"), dir("b"), dir("c")];
        let mut choices = Choices::new(three(), Quote::Plain, 1);
        assert_eq!(choices.current(), None, "what was typed");
        assert_eq!(choices.handle(Action::Complete), show(Some("b/"), false));
        assert_eq!(choices.handle(Action::Down), show(Some("c/"), false));
        assert_eq!(choices.handle(Action::Down), show(None, false));
        assert_eq!(choices.handle(Action::Down), show(Some("a/"), false));
        let mut choices = Choices::new(three(), Quote::Plain, 1);
        assert_eq!(choices.handle(Action::Up), show(Some("c/"), false));
        let mut choices = Choices::new(three(), Quote::Plain, 1);
        assert_eq!(
            choices.handle(Action::AcceptCompletion),
            show(Some("b/"), true),
            "Ctrl+y keeps the one Tab would put in"
        );
    }

    #[test]
    fn tab_goes_on_as_down_but_keeps_the_only_match() {
        let mut choices = Choices::new(vec![dir("a"), dir("b")], Quote::Plain, 0);
        assert_eq!(choices.handle(Action::Complete), show(Some("a/"), false));
        assert_eq!(choices.handle(Action::Complete), show(Some("b/"), false));
        let mut one = Choices::new(vec![file("x")], Quote::Plain, 0);
        assert_eq!(one.handle(Action::Complete), show(Some("x"), true));
    }

    fn draw_matching(
        choices: &Choices,
        field: Rect,
        theme: &Theme,
        input: Input,
    ) -> Terminal<TestBackend> {
        let mut terminal = Terminal::new(TestBackend::new(20, 8)).unwrap();
        let colors = Colors::plain(theme);
        terminal
            .draw(|frame| choices.render(frame, (field, frame.area()), input, colors, theme))
            .unwrap();
        terminal
    }

    fn draw_themed(choices: &Choices, field: Rect, theme: &Theme) -> Terminal<TestBackend> {
        draw_matching(choices, field, theme, input(Way::Plain))
    }

    fn draw(choices: &mut Choices, field: Rect) -> String {
        let terminal = draw_themed(choices, field, &Theme::terminal());
        terminal.backend().to_string()
    }

    #[test]
    fn the_glyphs_of_how_it_matches_end_its_bottom_line_and_a_click_on_one_switches_it() {
        let choices = Choices::new(vec![dir("alpha"), dir("beta")], Quote::Plain, 0);
        let theme = Theme::terminal();
        let field = Rect::new(2, 1, 10, 1);
        let terminal = draw_matching(&choices, field, &theme, input(Way::Fzf));
        let text = terminal.backend().to_string();
        let lines: Vec<&str> = text.lines().collect();
        assert!(lines[5].contains("└──── Aa ~ ┘"), "{text}");
        let buffer = terminal.backend().buffer();
        let case = crate::tui::mouse::find(buffer, "Aa");
        let way = crate::tui::mouse::find(buffer, "~");
        assert_eq!(choices.glyph_at(case), Some(Action::CaseMode));
        assert_eq!(choices.glyph_at(way), Some(Action::SearchMode));
        assert_eq!(choices.glyph_at(Position::new(way.x + 2, way.y)), None);
        let style = buffer[case].style();
        let want = Style::reset().patch(Colors::plain(&theme).input_style());
        assert_eq!((style.fg, style.bg), (want.fg, want.bg), "the frame's");
        // Where they do not fit, the frame is left whole.
        let narrow = draw_matching(&choices, Rect::new(2, 1, 4, 1), &theme, input(Way::Plain));
        assert!(!narrow.backend().to_string().contains("Aa"));
        assert_eq!(choices.glyph_at(case), None);
    }

    #[test]
    fn a_list_that_nothing_matches_says_so_in_a_callout_over_its_glyphs() {
        let choices = Choices::nothing();
        let nothing = fl!("picker-nothing");
        let width = usize::from(choices.width());
        assert_eq!(width, callout_cells(&nothing), "the text whole");
        let theme = Theme::terminal();
        let pad = crate::tui::pop_up_list::PAD;
        let field = Rect::new(2, 1, choices.width() + 2 * pad, 1);
        let mut terminal = Terminal::new(TestBackend::new(30, 6)).unwrap();
        let colors = Colors::plain(&theme);
        let input = input(Way::Fzf);
        terminal
            .draw(|frame| choices.render(frame, (field, frame.area()), input, colors, &theme))
            .unwrap();
        let text = terminal.backend().to_string();
        let lines: Vec<&str> = text.lines().collect();
        assert!(
            lines[3].contains('▌') && lines[3].contains(&format!(" {nothing}▐│")),
            "{text}"
        );
        assert!(lines[4].contains("Aa ~ ┘"), "{text}");
        let case = crate::tui::mouse::find(terminal.backend().buffer(), "Aa");
        assert_eq!(choices.glyph_at(case), Some(Action::CaseMode));
        assert_eq!(choices.matches(), 0);
    }

    #[test]
    fn a_narrow_completion_list_wraps_its_message_above_the_glyphs() {
        let choices = Choices::nothing();
        let field = Rect::new(2, 1, 14, 1);
        let screen = draw_themed(&choices, field, &Theme::terminal())
            .backend()
            .to_string();
        assert!(screen.contains("▌ i Nothing"), "{screen}");
        assert!(screen.contains("▌   matches."), "{screen}");
        assert!(screen.contains("Aa = ┘"), "{screen}");
    }

    #[test]
    fn the_list_is_in_the_colors_of_fields_as_the_list_of_a_combo_box() {
        let choices = chosen(vec![dir("alpha"), dir("beta")], Quote::Plain);
        let theme = Theme::mc_classic();
        let terminal = draw_themed(&choices, Rect::new(2, 1, 10, 1), &theme);
        let buffer = terminal.backend().buffer();
        let style = |text: &str| {
            let at = crate::tui::mouse::find(buffer, text);
            buffer[(at.x, at.y)].style()
        };
        let colors = |style: Style| (style.fg, style.bg);
        let plain = Colors::plain(&theme);
        let want = |style| colors(Style::reset().patch(style));
        assert_eq!(colors(style("beta/")), want(plain.input_style()));
        assert_eq!(colors(style("alpha/")), want(plain.selected_style()));
        assert_eq!(colors(buffer[(1, 2)].style()), want(plain.input_style()));
        // A blank on either side of a row, inside the frame, in the colors of the row.
        let alpha = crate::tui::mouse::find(buffer, "alpha/");
        assert_eq!(alpha.x, 3, "after the frame and a blank");
        let blank = &buffer[(2, alpha.y)];
        assert_eq!(blank.symbol(), " ");
        assert_eq!(colors(blank.style()), want(plain.selected_style()));
    }

    #[test]
    fn the_list_goes_under_the_field_or_above_it() {
        let mut choices = chosen(vec![dir("alpha"), dir("beta")], Quote::Plain);
        let below = draw(&mut choices, Rect::new(2, 1, 10, 1));
        let lines: Vec<&str> = below.lines().collect();
        assert!(
            lines[3].contains("alpha/") && lines[4].contains("beta/"),
            "{below}"
        );
        let above = draw(&mut choices, Rect::new(2, 6, 10, 1));
        let lines: Vec<&str> = above.lines().collect();
        assert!(lines[3].contains("alpha/"), "{above}");
    }

    #[test]
    fn the_list_is_as_wide_as_its_widest_row_but_never_narrower_than_vims_pop_up_menu() {
        let short = Choices::new(vec![dir("alpha"), dir("beta")], Quote::Plain, 0);
        assert_eq!(short.width(), 15, "as vim's 'pumwidth'");
        let long = Choices::new(vec![dir("alpha"), dir("a-long-directory")], Quote::Plain, 0);
        assert_eq!(long.width(), 17);
    }

    #[test]
    fn a_click_puts_a_match_in_and_a_double_click_keeps_it() {
        let mut choices = chosen(vec![dir("alpha"), dir("beta")], Quote::Plain);
        draw(&mut choices, Rect::new(2, 1, 10, 1));
        let press = |press, y| Pointer {
            press,
            at: Position::new(4, y),
        };
        assert_eq!(
            choices.pointer(press(Press::Click, 4)),
            Some(show(Some("beta/"), false))
        );
        assert_eq!(
            choices.pointer(press(Press::DoubleClick, 3)),
            Some(show(Some("alpha/"), true))
        );
        assert_eq!(choices.pointer(press(Press::Click, 2)), None, "the frame");
        assert_eq!(choices.pointer(press(Press::RightClick, 3)), None);
        // The rows stay, so that the second click of a double click finds the row clicked.
        let items = (0..25).map(|n| file(&format!("f{n:02}"))).collect();
        let mut choices = Choices::new(items, Quote::Plain, 0);
        draw(&mut choices, Rect::new(2, 1, 10, 1));
        assert_eq!(
            choices.pointer(press(Press::Click, 6)),
            Some(show(Some("f03"), false))
        );
        draw(&mut choices, Rect::new(2, 1, 10, 1));
        assert_eq!(
            choices.pointer(press(Press::DoubleClick, 6)),
            Some(show(Some("f03"), true))
        );
    }

    #[test]
    fn its_thumb_scrolls_the_list_and_leaves_the_match_until_the_next_move() {
        let names = ["a0", "a1", "a2", "a3", "a4", "a5", "a6", "a7", "a8", "a9"];
        let mut choices = chosen(names.iter().map(|name| dir(name)).collect(), Quote::Plain);
        let field = Rect::new(2, 1, 10, 1);
        let top = draw(&mut choices, field);
        assert!(top.contains('▲') && top.contains('█'), "{top}");
        choices.scroll_to(99);
        let end = draw(&mut choices, field);
        assert!(end.contains("a9/") && !end.contains("a0/"), "{end}");
        assert_eq!(choices.current().as_deref(), Some("a0/"), "the match stays");
        choices.handle(Action::Down);
        assert!(
            draw(&mut choices, field).contains("a1/"),
            "back to the match"
        );
    }
}
