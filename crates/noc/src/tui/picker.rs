//! What the windows that list rows to choose one from share: the location menu, the tab menu,
//! the zoxide window, the window of the saved workspaces, the window of the command history,
//! and the list of the key hints, each centered over both panels; and a dialog, of which it is a
//! part (`Dialog::with_picker`), such as the window of checksums. They open in Insert mode,
//! typing in the filter, a text field; Esc goes to the rows with the filter kept, in Normal
//! mode, where keys move and act and `/` types in the filter again (ADR 0036). In the fzf mode
//! the filter ranks the rows, best first (ADR 0040).

use std::cmp::Reverse;

use noc_scroll::scrollbar::{self, Bar};
use ratatui::Frame;
use ratatui::layout::{Position, Rect};
use ratatui::text::{Line, Span};

use super::cells;
use super::dialog::Field;
use super::glyphs;
use super::keymap::{Action, Mode, Resolved};
use super::loading::Loading;
use super::mouse::{Drawn, Pointer, Press};
use super::scroll::Window;
use super::search::{Case, GlyphSpots, Input, Kind, Prompt, Switch, Way};
use super::spinner::{Shine, Spin};
use super::theme::Theme;
use super::window::{
    self, Callout, Colors, WrappedCallout, draw_box, draw_separator, draw_skeleton,
    draw_title_dots, frame_around, heading_line, inner_width, right_frame,
};
use crate::i18n::fl;

/// The lines the whole text of the row under the cursor takes, under the rows, and the whole
/// name under the cursor of the panels, under them: always as many, so that nothing moves as
/// the cursor goes from one to the next.
pub(crate) const FULL_ROWS: u16 = 2;

/// What a key did in a window.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Pick {
    /// Nothing for the window to do: the cursor moved, say.
    Pending,
    /// The filter changed, or how it matches: a window whose program picks the rows asks it
    /// again.
    Filtered,
    /// Enter chose the row at this index among those the filter shows.
    Chosen(usize),
    Closed,
    /// A key that the picker does not take, for the window.
    Other(Action),
}

/// When a row shows, if the filter finds it.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(crate) enum Shows {
    #[default]
    Always,
    /// Only while the filter has text, such as a row past the first ones of its group.
    Filtered,
    /// Only while the filter is empty: a row that shows more rows.
    Unfiltered,
}

/// A line of a window, under its filter.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum MenuLine {
    /// A row, by its index among those the filter shows.
    Row(usize),
    /// A heading above the rows after it, which shows with the first of them, as many `#` deep
    /// as `level` says.
    Heading { text: String, level: usize },
    /// The line over a heading, from [`push_heading`].
    Blank,
}

/// Puts the heading `text` `level` deep at the end of `lines`, as the help puts its titles: after
/// a blank line unless it is the first. 0 deep, as the groups of the location menu, it has
/// neither the blank line nor a `#`.
pub(crate) fn push_heading(lines: &mut Vec<MenuLine>, text: String, level: usize) {
    if level > 0 && !lines.is_empty() {
        lines.push(MenuLine::Blank);
    }
    lines.push(MenuLine::Heading { text, level });
}

/// What a window draws in its box.
#[derive(Debug, Default)]
pub(crate) struct Body<'a> {
    pub(crate) title: &'a str,
    /// Widest the box gets, in cells, borders included.
    pub(crate) width: u16,
    /// The box is a large window, of a size that its lines do not change, and `width` goes
    /// unused.
    pub(crate) large: bool,
    /// The rows the filter shows, with their headings.
    pub(crate) lines: &'a [MenuLine],
    /// Lines the box shows at most; as many as fit without.
    pub(crate) max_lines: Option<u16>,
    /// Right of the filter, in half the line at most, such as which hosts the history shows.
    pub(crate) note: Option<Line<'static>>,
    /// Shown in place of the lines, a callout of its kind, such as why the rows did not load.
    pub(crate) message: Option<(Callout, String)>,
    /// Shown once no row shows, unless the filter is no regular expression; `picker-nothing`
    /// without.
    pub(crate) nothing: Option<String>,
    /// Rows that come from a task, and the frame of the spinner: until they come, a skeleton
    /// stands in their place, and dots turn in front of the title while the window waits for
    /// them; while it waits for those of what was typed, a skeleton stands for the last ones.
    pub(crate) loading: Option<(&'a Loading, &'a Spin)>,
    /// Callouts below the rows, one line each while the filter shows any rows.
    pub(crate) callouts: Vec<(Callout, String)>,
    /// Lines under the rows, apart from them, such as where the command under the cursor ran.
    pub(crate) footer: Vec<Line<'static>>,
    /// Where a line parts the footer in two columns, in cells from the left of the room inside
    /// the box; it joins the line over the footer and the bottom of the frame.
    pub(crate) footer_column: Option<u16>,
    /// On the line over the footer, at its right end, as a title on the frame: such as when the
    /// command under the cursor ran.
    pub(crate) footer_label: Option<Line<'static>>,
    /// In a dialog, on the line over its buttons, at its left end, as a title on the frame:
    /// such as how many the search of a tree found.
    pub(crate) buttons_label: Option<Line<'static>>,
    /// On the line over the rows, at its left end, as a title on the frame: such as where the
    /// search of a tree searches, which the paths of its rows start from.
    pub(crate) header_label: Option<Line<'static>>,
    /// The whole text of the row under the cursor, which always shows under the rows, broken
    /// between words, while there are rows, unless the window has a footer.
    pub(crate) full: Option<String>,
    /// The window shows `full`, or a footer of as many lines, once its rows come from
    /// `loading`: until then the skeleton takes those lines too.
    pub(crate) has_full: bool,
    /// The rows take all the room the window leaves them, rather than as many lines as they
    /// are, as the rows of the search of a tree do.
    pub(crate) fill: bool,
    /// Rows still to come, for a window that waits for them without `loading`.
    pub(crate) waiting: Option<Waiting<'a>>,
}

/// What a window that waits for its rows without [`Loading`] shows meanwhile: what its fields
/// find, so that its title stays still.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Waiting<'a> {
    /// The lines of the skeleton in place of the rows, if they are still to come.
    pub(crate) skeleton: Option<u16>,
    /// The shine that crosses the skeleton.
    pub(crate) shine: Option<Shine<'a>>,
    /// The rows of the skeleton have a bar on the right too, for what the rows show there.
    pub(crate) right_bar: bool,
}

impl<'a> Body<'a> {
    /// Lines the box has for the rows: those of the skeleton while they are still to come, else
    /// the `message` lines that show in their place, if any.
    fn shown(&self, message: Option<u16>) -> u16 {
        let lines = self
            .skeleton()
            .or(message)
            .unwrap_or_else(|| u16::try_from(self.lines.len()).unwrap_or(u16::MAX));
        lines.max(1).min(self.max_lines.unwrap_or(u16::MAX))
    }

    /// Lines of the skeleton, while rows are still to come.
    fn skeleton(&self) -> Option<u16> {
        match (self.loading, self.waiting) {
            (Some((loading, _)), _) => loading.skeleton(),
            (None, Some(waiting)) => waiting.skeleton,
            (None, None) => None,
        }
    }

    /// Whether the rows of the skeleton have a bar on the right.
    fn right_bar(&self) -> bool {
        self.loading.is_some() || self.waiting.is_none_or(|waiting| waiting.right_bar)
    }

    /// The dots that turn in front of the title while the window waits for its list.
    pub(crate) fn dots(&self) -> Option<char> {
        let (loading, spin) = self.loading?;
        spin.wait_dots(loading.title_wait()?)
    }

    /// Whether a skeleton stands for the rows of the last answer, once the wait for those of
    /// what was typed shows.
    fn veiled(&self) -> bool {
        self.loading.is_some_and(|(loading, spin)| {
            (loading.typed()).is_some_and(|wait| spin.wait_dots(wait).is_some())
        })
    }

    /// The shine that crosses the skeleton.
    fn shine(&self) -> Option<Shine<'a>> {
        match (self.loading, self.waiting) {
            (Some((loading, spin)), _) => spin.shine(loading.wait()?),
            (None, Some(waiting)) => waiting.shine,
            (None, None) => None,
        }
    }

    /// Lines the skeleton takes past the rows of the last list, where the whole row under the
    /// cursor will show under them in a window that has it, so that the box does not grow when
    /// they come.
    fn waiting_full(&self) -> u16 {
        let known = (self.loading)
            .is_some_and(|(loading, _)| loading.skeleton().is_some() && loading.rows_known());
        if known && self.has_full && self.footer.is_empty() {
            FULL_ROWS + 1
        } else {
            0
        }
    }

    /// The whole text of the row under the cursor, while it shows under the rows.
    fn full(&self) -> Option<&str> {
        (self.full.as_deref()).filter(|_| {
            self.skeleton().is_none() && self.footer.is_empty() && !self.lines.is_empty()
        })
    }

    /// Lines under the rows: the callouts, then a line and the footer or the whole row under
    /// the cursor.
    fn below(&self, width: usize) -> (u16, Vec<WrappedCallout>) {
        let footer = match (self.footer.len(), self.full()) {
            (0, Some(_)) => usize::from(FULL_ROWS) + 1,
            (0, None) => 0,
            (footer, _) => footer + 1,
        };
        let callouts: Vec<_> = self
            .callouts
            .iter()
            .map(|(kind, text)| {
                if self.lines.is_empty() {
                    kind.wrap(text, width)
                } else {
                    kind.single_line(text)
                }
            })
            .collect();
        let height = callouts
            .iter()
            .fold(u16::try_from(footer).unwrap_or(u16::MAX), |rows, note| {
                rows.saturating_add(note.height())
            });
        (height, callouts)
    }
}

/// A row to draw.
#[derive(Debug, Clone, Copy)]
pub(crate) struct ShownRow {
    /// Its index among the rows the filter shows.
    pub(crate) index: usize,
    /// Whether the cursor is on it.
    pub(crate) selected: bool,
    /// Cells of the line.
    pub(crate) width: usize,
}

/// What a picker has over its rows.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Over {
    /// The filter, and a line under it.
    Filter,
    /// A line, without a filter.
    Line,
    /// Nothing, without a filter: the rows start right under what is over them.
    Nothing,
}

/// The filter, the cursor, and the scrolling of a window, whose rows the window holds.
#[derive(Debug)]
pub(crate) struct Picker {
    /// What the filter finds each row by, shown or not.
    texts: Vec<Vec<String>>,
    /// When each row shows.
    shows: Vec<Shows>,
    /// The filter, a text field.
    filter: Field,
    /// What is over the rows: a filter, or without one, which shows every row, a line in its
    /// place, or nothing.
    over: Over,
    /// What shows in place of the filter while it takes nothing typed and has no text, if it
    /// folds, as the help's search: a line, or nothing.
    folded: Option<Over>,
    /// A line over the filter too, which sets it apart from the fields over it in a dialog.
    lined: bool,
    /// How the filter matches, and whether case counts, as they were last until the keys after
    /// Ctrl+s switch them.
    input: Input,
    /// In the plain mode the filter is keywords that a program, such as zoxide, picks the rows
    /// by: the window asks it, and the picker shows every row it gets.
    plain_keywords: bool,
    /// Why the filter is not a regular expression, in the regex mode.
    error: Option<String>,
    /// The filter takes what is typed, in Insert mode.
    filtering: bool,
    /// The rows the filter shows, by their indexes among all: best first while it ranks them,
    /// those as good in their order; else in their order.
    order: Vec<usize>,
    /// The row under the cursor, among those the filter shows.
    cursor: usize,
    /// The lines on screen, as vim's window scrolls them, and how many at the last render.
    window: Window,
    page: usize,
    /// The row each line of the last render showed, if any: headings show none.
    rows_drawn: Vec<Option<usize>>,
    /// The count before the next Ctrl+f or Ctrl+b, which scroll that many pages at once.
    pages: usize,
    /// Where the last render drew the window, for the mouse.
    drawn: Drawn,
    /// The scroll bar of the lines at the last render, on the right of the frame.
    bar: Option<Bar>,
    /// Where the last render drew the glyphs of how the filter matches, for the mouse.
    glyphs: Option<GlyphSpots>,
    /// Where the last render drew the filter, its prompt with it, and the text in it, for the
    /// mouse; no text where it cut the two as one.
    filter_drawn: Option<(Rect, Option<Rect>)>,
}

impl Picker {
    /// A picker without rows, whose filter matches as `input` says, as it was last. It opens
    /// with the filter taking what is typed, in Insert mode, as the zoxide window does
    /// (ADR 0036).
    pub(crate) fn new(input: Input) -> Self {
        Self {
            texts: Vec::new(),
            shows: Vec::new(),
            filter: Field::plain(""),
            over: Over::Filter,
            folded: None,
            lined: false,
            input,
            plain_keywords: false,
            error: None,
            filtering: true,
            order: Vec::new(),
            cursor: 0,
            window: Window::default(),
            page: 1,
            rows_drawn: Vec::new(),
            pages: 1,
            drawn: Drawn::default(),
            bar: None,
            glyphs: None,
            filter_drawn: None,
        }
    }

    /// A picker without rows and without a filter, as the list of jobs, whose rows whoever
    /// holds it gives it: it shows every row, and its rows take the keys, in Normal mode.
    pub(crate) fn without_filter() -> Self {
        Self {
            over: Over::Line,
            filtering: false,
            ..Self::new(Input::new(Kind::FILTER, Way::Plain))
        }
    }

    /// The same picker with no line over its rows in place of a filter, which it has not or
    /// which is folded, as the list of jobs and the window of checksums, whose rows start right
    /// under the title of their dialog.
    pub(crate) fn bare(mut self) -> Self {
        if self.over == Over::Line {
            self.over = Over::Nothing;
        }
        if self.folded == Some(Over::Line) {
            self.folded = Some(Over::Nothing);
        }
        self
    }

    /// The same picker, whose filter in the plain mode is keywords that a program picks the
    /// rows by: the window asks it again on [`Pick::Filtered`], and the picker shows every row.
    pub(crate) fn plain_keywords(mut self) -> Self {
        self.plain_keywords = true;
        self.refilter();
        self
    }

    /// The same picker, which opens on its rows, in Normal mode, rather than typing in the
    /// filter; `/` types in it.
    pub(crate) fn on_rows(mut self) -> Self {
        self.filtering = false;
        self
    }

    /// The same picker, whose filter shows only while it takes what is typed or has text, as
    /// the help's search; a line stands in its place otherwise, as without a filter, or nothing
    /// once [`bare`](Self::bare).
    pub(crate) fn folded(mut self) -> Self {
        self.folded = Some(Over::Line);
        self
    }

    /// The same picker, whose filter, while it shows, has a line over it too, as the line in
    /// its place sets the rows apart from the fields over them in the search of a tree.
    pub(crate) fn lined(mut self) -> Self {
        self.lined = true;
        self
    }

    /// Whether it has a filter, shown or folded.
    pub(crate) fn has_filter(&self) -> bool {
        self.over == Over::Filter
    }

    /// Whether the filter shows over the rows: it has one, unless folded with no text while it
    /// takes no keys.
    pub(crate) fn filter_shows(&self) -> bool {
        self.over() == Over::Filter
    }

    /// What is over the rows now: what stands in place of a folded filter that takes no keys
    /// and has no text.
    fn over(&self) -> Over {
        match self.folded {
            Some(over) if !self.filtering && self.filter.text().is_empty() => over,
            _ => self.over,
        }
    }

    /// Whether the picker picks the rows by the filter itself, rather than a program by the
    /// keywords typed.
    pub(crate) fn filters(&self) -> bool {
        !(self.plain_keywords && self.input.way() == Way::Plain)
    }

    /// What is typed in the filter.
    pub(crate) fn text(&self) -> &str {
        self.filter.text()
    }

    /// Whether the rows show best first, as fzf ranks them, rather than in their order: in the
    /// fzf mode, while the filter has text. Their groups then do not hold.
    pub(crate) fn ranked(&self) -> bool {
        self.filters() && self.input.way() == Way::Fzf && !self.filter.text().is_empty()
    }

    /// The kind of the filter while it takes the keys, whose keys after Ctrl+s go in front of
    /// those of the window (ADR 0045).
    pub(crate) fn search(&self) -> Option<Kind> {
        self.filtering.then_some(self.input.kind())
    }

    /// The mode keys are typed in: Insert while the filter takes them.
    pub(crate) fn mode(&self) -> Mode {
        if self.filtering {
            Mode::Insert
        } else {
            Mode::Normal
        }
    }

    /// Matches as `input` says from now on.
    pub(crate) fn set_input(&mut self, input: Input) {
        self.input = input;
        self.refilter();
    }

    /// How the filter matches now, and whether case counts.
    pub(crate) fn input(&self) -> Input {
        self.input
    }

    /// Takes the rows again, each by the texts the filter finds it by. The cursor stays on its
    /// index; the window puts it where it belongs.
    pub(crate) fn set_rows(&mut self, texts: Vec<Vec<String>>) {
        self.shows = vec![Shows::Always; texts.len()];
        self.texts = texts;
        self.refilter();
    }

    /// Takes the rows again, each by the texts the filter finds it by and when it shows.
    pub(crate) fn set_rows_showing(&mut self, rows: Vec<(Vec<String>, Shows)>) {
        (self.texts, self.shows) = rows.into_iter().unzip();
        self.refilter();
    }

    /// Those of `rows`, every row in its order, that the filter shows, in the order it shows
    /// them.
    pub(crate) fn shown<T>(&self, rows: impl IntoIterator<Item = T>) -> Vec<T> {
        let mut rows: Vec<Option<T>> = rows.into_iter().map(Some).collect();
        self.order
            .iter()
            .filter_map(|&index| rows.get_mut(index)?.take())
            .collect()
    }

    /// How many rows the filter shows.
    pub(crate) fn len(&self) -> usize {
        self.order.len()
    }

    /// The row under the cursor, by its index among those the filter shows.
    pub(crate) fn cursor(&self) -> usize {
        self.cursor
    }

    /// The row under the cursor, by its index before filtering and ranking.
    pub(crate) fn selected_index(&self) -> Option<usize> {
        self.order.get(self.cursor).copied()
    }

    pub(crate) fn set_cursor(&mut self, row: usize) {
        self.cursor = row;
    }

    /// Puts the cursor on the best match: the first row, as the rows are best first while the
    /// filter ranks them and as good otherwise.
    pub(crate) fn focus_best(&mut self) {
        self.cursor = 0;
    }

    /// Matches the rows against the filter again. Rows for an empty filter, or for one with
    /// text, show as `shows` says; an empty filter hides no other. With text, a row shows if one
    /// of its texts matches the filter; as fzf, if they match it as one line, best first. A
    /// program that picks the rows by keywords picked them all; where case counts, which such
    /// a program may ignore, a row shows if it has each keyword in its case.
    fn refilter(&mut self) {
        let text = self.filter.text();
        let empty = text.is_empty();
        let mut matcher = self.input.matcher(text);
        let mut keywords: Option<Vec<_>> =
            (!self.filters() && self.input.case().counts(text, false)).then(|| {
                let exact = Input::new(Kind::FILTER, Way::Plain).with_case(Case::Match);
                text.split_whitespace()
                    .map(|word| exact.matcher(word))
                    .collect()
            });
        let filters = self.filters() && !empty;
        self.error = matcher.error().filter(|_| filters).map(ToString::to_string);
        let ranks = self.ranked();
        let mut scored: Vec<(usize, u32)> = (self.texts.iter().zip(&self.shows).enumerate())
            .filter_map(|(index, (texts, shows))| {
                let score = match shows {
                    Shows::Unfiltered => empty.then_some(0),
                    Shows::Filtered if empty => None,
                    Shows::Always | Shows::Filtered if !filters => match &mut keywords {
                        Some(words) => {
                            let line = texts.join(" ");
                            words
                                .iter_mut()
                                .all(|word| word.score(&line).is_some())
                                .then_some(0)
                        }
                        None => Some(0),
                    },
                    Shows::Always | Shows::Filtered if ranks => matcher.score(&texts.join(" ")),
                    Shows::Always | Shows::Filtered => texts
                        .iter()
                        .any(|text| matcher.score(text).is_some())
                        .then_some(0),
                };
                Some((index, score?))
            })
            .collect();
        scored.sort_by_key(|&(_, score)| Reverse(score));
        if scored.len() < self.order.len() {
            self.forget_rows();
        }
        self.order = scored.into_iter().map(|(index, _)| index).collect();
    }

    /// Takes a key: Up, Down, the page keys, Home, and End move, Enter chooses, and Esc closes
    /// the window. The filter takes what is typed, as it does when the window opens: characters
    /// filter, and the keys of text fields edit it, until Esc goes back to the rows; `/` types
    /// in it again. Other keys are the window's.
    pub(crate) fn handle(&mut self, input: Resolved) -> Pick {
        if !self.has_filter()
            && let Resolved::Action(action) = input
            && (action == Action::QuickSearch || Switch::of(action).is_some())
        {
            return Pick::Pending;
        }
        if let Resolved::Action(action) = input
            && let Some(switch) = Switch::of(action)
        {
            if !self.input.switch(switch) {
                return Pick::Pending;
            }
            return self.filtered();
        }
        let rows = self.len();
        let last = rows.saturating_sub(1);
        match input {
            Resolved::Insert(c) if self.filtering => {
                self.filter.insert(c);
                return self.filtered();
            }
            Resolved::Insert(_) | Resolved::Hotkey(_) => {}
            Resolved::Action(action) => match action {
                Action::Up => self.cursor = self.cursor.saturating_sub(1),
                Action::Down => self.cursor = (self.cursor + 1).min(last),
                Action::PageUp | Action::PageDown | Action::HalfPageUp | Action::HalfPageDown => {
                    self.scroll(action);
                }
                Action::Home => self.cursor = 0,
                Action::End => self.cursor = last,
                Action::QuickSearch => self.filtering = true,
                Action::NormalMode => self.filtering = false,
                Action::Left
                | Action::Right
                | Action::TextStart
                | Action::TextEnd
                | Action::WordForward
                | Action::WordBackward
                | Action::Backspace
                | Action::DeleteChar
                | Action::DeleteToStart
                | Action::DeleteToEnd
                | Action::DeleteWord
                    if self.filtering =>
                {
                    let before = self.filter.text().to_owned();
                    self.filter.edit(action);
                    if self.filter.text() != before {
                        return self.filtered();
                    }
                }
                Action::Confirm if self.cursor < rows => return Pick::Chosen(self.cursor),
                Action::Confirm => {}
                Action::Cancel => return Pick::Closed,
                other => return Pick::Other(other),
            },
        }
        Pick::Pending
    }

    /// The filter changed, or how it matches: the rows the filter shows again, with the cursor
    /// on the best.
    fn filtered(&mut self) -> Pick {
        self.refilter();
        self.focus_best();
        Pick::Filtered
    }

    /// Takes the count before Ctrl+f or Ctrl+b, which scroll that many pages at once, as vim's.
    pub(crate) fn count_pages(&mut self, pages: usize) {
        self.pages = pages.max(1);
    }

    /// Ctrl+b, Ctrl+f, Ctrl+u, or Ctrl+d: scrolls the lines as vim's window, headings among
    /// them, and puts the cursor on the row where vim's goes, or the next one the way it went.
    fn scroll(&mut self, action: Action) {
        let rows = self.len();
        let lines = if self.rows_drawn.is_empty() {
            rows
        } else {
            self.rows_drawn.len()
        };
        let mut line = self
            .rows_drawn
            .iter()
            .position(|&row| row == Some(self.cursor))
            .unwrap_or(self.cursor);
        let down = matches!(action, Action::PageDown | Action::HalfPageDown);
        let page = self.page.max(1);
        if matches!(action, Action::PageUp | Action::PageDown) {
            let pages = std::mem::replace(&mut self.pages, 1);
            self.window.page(down, pages, &mut line, lines, page);
        } else {
            self.window.half_page(down, &mut line, lines, page);
        }
        if self.rows_drawn.is_empty() {
            self.cursor = line.min(rows.saturating_sub(1));
            return;
        }
        let row = |line: &usize| self.rows_drawn.get(*line).copied().flatten();
        let after = (line..self.rows_drawn.len()).find_map(|line| row(&line));
        let before = (0..=line).rev().find_map(|line| row(&line));
        let found = if down {
            after.or(before)
        } else {
            before.or(after)
        };
        self.cursor = found.unwrap_or(0);
    }

    /// The scroll bar of the last render, for the mouse.
    pub(crate) fn bar(&self) -> Option<Bar> {
        self.bar
    }

    /// Shows the lines from `top`, where the thumb of the scroll bar was dragged, and puts the
    /// cursor on the row nearest to where the window left it, the way the lines went.
    pub(crate) fn scroll_to(&mut self, top: usize) {
        let down = top > self.window.top();
        self.shift(down, |window, line, lines, page| {
            window.scroll_to(top, line, lines, page);
        });
    }

    /// A step of the wheel, as `action` `count` times: Up and Down scroll the lines `count`
    /// lines, keeping the cursor among them, and the page keys move them a page.
    pub(crate) fn wheel(&mut self, action: Action, count: usize) {
        let down = matches!(action, Action::Down | Action::PageDown);
        match action {
            Action::Up | Action::Down => self.shift(down, |window, line, lines, page| {
                window.scroll(down, count, line, lines, page);
            }),
            Action::PageUp | Action::PageDown => self.shift(down, |window, line, lines, page| {
                window.page(down, count, line, lines, page);
            }),
            _ => {}
        }
    }

    /// Shows the lines from the cursor again at the next render, as for a new listing.
    pub(crate) fn unsettle(&mut self) {
        self.forget_rows();
        self.window.unsettle();
    }

    /// A scroll or click before the next draw must not select a row that disappeared.
    pub(crate) fn forget_rows(&mut self) {
        self.rows_drawn.clear();
        self.drawn.rows.clear();
        self.bar = None;
    }

    /// Moves the lines of the last render as `shift` moves the window, with the line of the
    /// cursor, and puts the cursor on the row nearest to that line, the way they went.
    fn shift(&mut self, down: bool, shift: impl FnOnce(&mut Window, &mut usize, usize, usize)) {
        let lines = self.rows_drawn.len();
        if lines == 0 {
            return;
        }
        let mut line = self
            .rows_drawn
            .iter()
            .position(|&row| row == Some(self.cursor))
            .unwrap_or(0);
        shift(&mut self.window, &mut line, lines, self.page.max(1));
        let row = |line: usize| self.rows_drawn.get(line).copied().flatten();
        let after = (line..lines).find_map(row);
        let before = (0..=line).rev().find_map(row);
        let found = if down {
            after.or(before)
        } else {
            before.or(after)
        };
        self.cursor = found.unwrap_or(self.cursor);
    }

    /// Whether a row of the last render is at `at`.
    pub(crate) fn row_at(&self, at: Position) -> bool {
        self.drawn.row_at(at).is_some()
    }

    /// Whether the filter of the last render is at `at`, its prompt too.
    pub(crate) fn filter_at(&self, at: Position) -> bool {
        self.filter_drawn.is_some_and(|(area, _)| area.contains(at))
    }

    /// Takes a press of the mouse, where the window was drawn last: a click puts the cursor on
    /// a row, and returns the key that a double click on one, or a click outside the window,
    /// stands for: Enter or Esc. A click on the filter gives it the keys, and one on its text
    /// puts its cursor there, as in a field; one on a glyph of how it matches stands for the
    /// keys after Ctrl+s that switch it.
    pub(crate) fn pointer(&mut self, pointer: Pointer) -> Option<Action> {
        if let Some(action) = self.glyphs.and_then(|glyphs| glyphs.action_at(pointer.at)) {
            if pointer.press != Press::Click {
                return None;
            }
            self.filtering = true;
            return Some(action);
        }
        if let Some((area, text)) = self.filter_drawn
            && area.contains(pointer.at)
        {
            if matches!(pointer.press, Press::Click | Press::DoubleClick) {
                self.filtering = true;
                if let Some(text) = text.filter(|text| text.contains(pointer.at)) {
                    let column = usize::from(pointer.at.x - text.x);
                    self.filter.click(column, usize::from(text.width));
                }
            }
            return None;
        }
        self.drawn.menu_press(pointer, &mut self.cursor)
    }

    /// Draws the window centered over `area`: the filter, then the lines of `body`, scrolled
    /// to the cursor, or its message, or a note that nothing matches, then its footer. `row`
    /// draws a row.
    pub(crate) fn render(
        &mut self,
        frame: &mut Frame<'_>,
        area: Rect,
        theme: &Theme,
        body: Body<'_>,
        row: &mut dyn FnMut(ShownRow) -> Line<'static>,
    ) {
        let colors = Colors::plain(theme);
        let size = if body.large {
            window::large(area)
        } else {
            // Borders, and what is inside them.
            let width = inner_width(body.width, area);
            (body.width, self.height(&body, width).saturating_add(2))
        };
        let boxed = draw_box(frame, area, size, body.title, colors, theme);
        if let Some(dots) = body.dots() {
            draw_title_dots(frame, boxed, body.title, (dots, theme.busy_dialog), colors);
        }
        self.drawn = Drawn {
            frame: frame_around(boxed),
            ..Drawn::default()
        };
        self.bar = None;
        self.glyphs = None;
        self.filter_drawn = None;
        if !self.has_room(boxed) {
            return;
        }
        self.draw_inside(frame, boxed, theme, body, row);
    }

    /// Lines it takes inside a frame `width` cells across for `body`: the filter and the line
    /// under it, and over it if lined, or a line alone without a filter; the rows, or the lines of the message in
    /// their place, and what is under them; or the skeleton, in place of the rows and of the
    /// whole row under them.
    pub(crate) fn height(&self, body: &Body<'_>, width: usize) -> u16 {
        let message = self
            .message_lines(body, width)
            .map(|message| message.height());
        (body.shown(message).saturating_add(self.top()))
            .saturating_add(body.below(width).0)
            .saturating_add(body.waiting_full())
    }

    /// The kind and the lines of the callout, `width` cells across, of what shows in place of
    /// the rows: the message of `body`, or what [`nothing`](Self::nothing) says, or none once no
    /// row shows; `None` while rows show.
    fn message_lines(&self, body: &Body<'_>, width: usize) -> Option<WrappedCallout> {
        let message = (body.message.clone()).or_else(|| self.nothing(body.nothing.clone()));
        message.map(|(kind, text)| kind.wrap(&text, width))
    }

    /// Lines over the rows: the filter and the line under it, and over it if lined, or the line
    /// alone, or none.
    fn top(&self) -> u16 {
        match self.over() {
            Over::Filter => 2 + u16::from(self.lined),
            Over::Line => 1,
            Over::Nothing => 0,
        }
    }

    /// Draws the picker as a part of a dialog, in `area`, as many lines as
    /// [`height`](Self::height) says or, if its rows fill the room, as the dialog leaves it, as
    /// [`render`](Self::render) draws it inside its frame; the dialog draws the frame, its
    /// title, and its buttons, and the title and the width of `body` go unused.
    pub(crate) fn render_in(
        &mut self,
        frame: &mut Frame<'_>,
        area: Rect,
        theme: &Theme,
        body: Body<'_>,
        row: &mut dyn FnMut(ShownRow) -> Line<'static>,
    ) {
        self.drawn = Drawn {
            frame: area,
            ..Drawn::default()
        };
        self.bar = None;
        self.glyphs = None;
        self.filter_drawn = None;
        if !self.has_room(area) {
            return;
        }
        self.draw_inside(frame, area, theme, body, row);
    }

    /// Whether `inner`, the room inside a frame, holds the lines over the rows and a row, four
    /// cells across.
    fn has_room(&self, inner: Rect) -> bool {
        inner.height > self.top() && inner.width >= 4
    }

    /// Draws the filter at the top of `inner`, under a line if lined, or a line without one,
    /// then the lines of `body`, or the skeleton, its message, or a note that nothing matches,
    /// then what goes under them.
    fn draw_inside(
        &mut self,
        frame: &mut Frame<'_>,
        inner: Rect,
        theme: &Theme,
        body: Body<'_>,
        row: &mut dyn FnMut(ShownRow) -> Line<'static>,
    ) {
        let width = usize::from(inner.width);
        let message = self.message_lines(&body, width);
        let lines = body.lines;
        let skeleton = body.skeleton();
        let veiled = body.veiled();
        let shine = body.shine();
        let right_bar = body.right_bar();
        let top = self.top();
        let (below, callouts) = body.below(width);
        let below = below.min(inner.height - top - 1);
        let full = (body.full.as_deref())
            .filter(|_| skeleton.is_none() && body.footer.is_empty() && !lines.is_empty());
        let parts = Below {
            full,
            callouts,
            footer: body.footer,
            column: body.footer_column,
            label: body.footer_label,
        };
        let line = |index: u16| Rect::new(inner.x, inner.y + index, inner.width, 1);
        match self.over() {
            Over::Filter if self.lined => {
                draw_separator(frame, inner, inner.y, Colors::plain(theme), theme);
                let under = Rect::new(inner.x, inner.y + 1, inner.width, inner.height - 1);
                self.draw_filter(frame, under, theme, body.note);
            }
            Over::Filter => self.draw_filter(frame, inner, theme, body.note),
            Over::Line => draw_separator(frame, inner, inner.y, Colors::plain(theme), theme),
            Over::Nothing => {}
        }
        if let Some(label) = body.header_label
            && top > 0
        {
            draw_label(frame, inner, inner.y + top - 1, label, cells::Align::Left);
        }
        let room = inner.height.saturating_sub(top + below);
        self.page = usize::from(room).max(1);
        let rows = self.len();
        if let Some(skeleton) = skeleton {
            let mut area = Rect::new(inner.x, inner.y + top, inner.width, room);
            // Rows that fill the room stand for as many as there will be with the skeleton's.
            if body.fill {
                area.height = area.height.min(skeleton);
            }
            draw_skeleton(frame, area, (theme, theme.dialog), shine, right_bar);
            if body.fill {
                draw_below(frame, inner, below, parts, theme);
            }
            return;
        }
        if veiled {
            // In place of all that the last answer showed under the filter, so the box keeps its
            // size.
            let area = Rect::new(inner.x, inner.y + top, inner.width, inner.height - top);
            draw_skeleton(frame, area, (theme, theme.dialog), shine, right_bar);
            return;
        }
        if message.is_some() || rows == 0 {
            if let Some(message) = message {
                let area = Rect::new(inner.x, inner.y + top, inner.width, room);
                let styles = (theme.dialog, theme.truncated_dialog);
                message.draw(frame, area, styles, theme);
            }
            draw_below(frame, inner, below, parts, theme);
            return;
        }
        let cursor = self.cursor.min(rows - 1);
        let mut at = lines
            .iter()
            .position(|shown| *shown == MenuLine::Row(cursor))
            .unwrap_or(0);
        self.rows_drawn = lines
            .iter()
            .map(|shown| match shown {
                MenuLine::Row(row) => Some(*row),
                MenuLine::Heading { .. } | MenuLine::Blank => None,
            })
            .collect();
        // Five lines around the cursor show the heading of its rows with them too.
        self.window.follow(&mut at, lines.len(), self.page);
        let offset = self.window.top();
        let height = u16::try_from(self.page).unwrap_or(u16::MAX);
        let bar = right_frame(inner, inner.y + top, height);
        let position = (lines.len(), self.page, offset);
        self.bar = scrollbar::render(frame, bar, position, theme.dialog, theme.glyphs.scroll_bar);
        for (index, shown) in lines.iter().skip(offset).take(self.page).enumerate() {
            let y = u16::try_from(index).unwrap_or(u16::MAX).saturating_add(top);
            let text = match shown {
                MenuLine::Heading { text, level } => heading_line(text, *level, width, theme),
                MenuLine::Blank => Line::default(),
                MenuLine::Row(index) => {
                    self.drawn.rows.push((*index, line(y)));
                    row(ShownRow {
                        index: *index,
                        selected: *index == cursor,
                        width,
                    })
                }
            };
            frame.render_widget(text, line(y));
        }
        draw_below(frame, inner, below, parts, theme);
        self.cursor = cursor;
    }

    /// What shows in place of the rows once none shows: why the filter is no regular
    /// expression, or `nothing`, that nothing matches.
    fn nothing(&self, nothing: Option<String>) -> Option<(Callout, String)> {
        (self.has_filter() && self.len() == 0).then(|| match &self.error {
            Some(reason) => (
                Callout::Error,
                fl!(
                    "picker-not-regex",
                    reason = cells::sanitize(reason.as_bytes())
                ),
            ),
            None => (
                Callout::Info,
                nothing.unwrap_or_else(|| fl!("picker-nothing")),
            ),
        })
    }

    /// The filter, a text field in the colors of those of dialogs after its prompt, which ends
    /// with the glyphs of how it matches, with its cursor while it takes text, and the note at
    /// the right, on the first line of `inner`; a line under them. The line joins the frame, as
    /// the one over the buttons of a dialog does. Keeps where the filter and the glyphs are.
    fn draw_filter(
        &mut self,
        frame: &mut Frame<'_>,
        inner: Rect,
        theme: &Theme,
        note: Option<Line<'static>>,
    ) {
        let width = usize::from(inner.width);
        let line = |index: u16| Rect::new(inner.x, inner.y + index, inner.width, 1);
        let note = note.map(|note| {
            let spans: Vec<Span<'static>> = note
                .spans
                .into_iter()
                .map(|span| {
                    Span::styled(
                        cells::sanitize(span.content.as_bytes()),
                        note.style.patch(span.style),
                    )
                })
                .collect();
            let most = width / 2;
            if spans.iter().map(Span::width).sum::<usize>() > most {
                let styles = (theme.dialog, theme.truncated_dialog);
                cells::fit_spans(spans, most, styles, theme.glyphs.marks)
            } else {
                spans
            }
        });
        let room = match &note {
            Some(note) => width.saturating_sub(note.iter().map(Span::width).sum::<usize>() + 1),
            None => width,
        };
        let mark = self
            .input
            .mark(self.error.is_some(), theme.dialog_input, theme);
        let prompt = Prompt::filter(theme.glyphs, self.filter.text());
        if let Some(mut note) = note {
            note.insert(0, Span::raw(" "));
            frame.render_widget(
                Line::from(note).style(theme.dialog).right_aligned(),
                line(0),
            );
        }
        let area = Rect::new(inner.x, inner.y, u16::try_from(room).unwrap_or(u16::MAX), 1);
        let field = (&prompt, &self.filter);
        let (column, glyphs) = mark.render_field(frame, area, field, theme.dialog, theme);
        if self.filtering {
            frame.set_cursor_position(Position::new(
                inner.x.saturating_add(column).min(inner.right() - 1),
                inner.y,
            ));
        }
        draw_separator(frame, inner, inner.y + 1, Colors::plain(theme), theme);
        // The text goes from the prompt to the glyphs; without them the two are cut as one.
        let before = u16::try_from(cells::width(&prompt.before)).unwrap_or(u16::MAX);
        let start = area.x.saturating_add(before);
        let text =
            glyphs.map(|glyphs| Rect::new(start, area.y, glyphs.left().saturating_sub(start), 1));
        self.filter_drawn = Some((area, text));
        self.glyphs = glyphs;
    }
}

/// What goes under the rows of a window.
struct Below<'a> {
    /// The whole text of the row under the cursor, which shows in place of the rest.
    full: Option<&'a str>,
    /// Over the rest.
    callouts: Vec<WrappedCallout>,
    footer: Vec<Line<'static>>,
    /// Where a line parts the footer in two columns.
    column: Option<u16>,
    /// On the line over the footer, at its right end.
    label: Option<Line<'static>>,
}

/// What goes in the last `below` lines of `inner`, if any: the callouts, then the whole text of
/// the row under the cursor, if there is one, else the footer, in two columns if it says, and its
/// label.
fn draw_below(frame: &mut Frame<'_>, inner: Rect, mut below: u16, parts: Below<'_>, theme: &Theme) {
    let styles = (theme.dialog, theme.truncated_dialog);
    let mut callouts = parts.callouts.into_iter();
    while let Some(note) = callouts.next() {
        // Leave a row for each later message, especially the error after a search limit.
        let later = u16::try_from(callouts.len()).unwrap_or(u16::MAX);
        let height = note.height().min(below.saturating_sub(later));
        let area = Rect::new(inner.x, inner.bottom() - below, inner.width, height);
        note.draw(frame, area, styles, theme);
        below -= height;
    }
    if below == 0 {
        return;
    }
    let (footer, label) = match parts.full {
        Some(full) => {
            let lines = cells::whole(
                full,
                (usize::from(inner.width), usize::from(FULL_ROWS)),
                Some(' '),
                (theme.dialog, theme.truncated_dialog),
                theme.glyphs.marks,
            );
            (lines, None)
        }
        None => (parts.footer, parts.label),
    };
    draw_footer(frame, inner, (below, footer, parts.column), theme);
    if let Some(label) = label {
        let top = inner.height.saturating_sub(below);
        draw_label(frame, inner, inner.y + top, label, cells::Align::Right);
    }
}

/// `label` on the line across `inner` on its row `y`, as a title on the frame: a blank cell on
/// either side, against the end of the room inside that `align` says, where the text under it
/// starts or ends.
pub(crate) fn draw_label(
    frame: &mut Frame<'_>,
    inner: Rect,
    y: u16,
    label: Line<'static>,
    align: cells::Align,
) {
    let style = label.style;
    let mut spans = vec![Span::raw(" ")];
    spans.extend(label.spans);
    spans.push(Span::raw(" "));
    let label = Line::from(spans).style(style);
    let width = u16::try_from(label.width()).unwrap_or(u16::MAX);
    let x = match align {
        cells::Align::Left => inner.x,
        cells::Align::Center => inner.x + inner.width.saturating_sub(width) / 2,
        cells::Align::Right => inner.right().saturating_sub(width).max(inner.x),
    };
    // No wider than the label: a line styles its whole area, which would color the line after it.
    let row = Rect::new(x, y, width.min(inner.right() - x), 1).intersection(frame.area());
    frame.render_widget(label, row);
}

/// The `footer`, in the last `below` lines of `inner` but the first, a line across it that joins
/// the frame; down the cells of `column`, if any, a line that joins that line and the bottom of
/// the frame.
fn draw_footer(
    frame: &mut Frame<'_>,
    inner: Rect,
    (below, footer, column): (u16, Vec<Line<'static>>, Option<u16>),
    theme: &Theme,
) {
    let top = inner.height.saturating_sub(below);
    draw_separator(frame, inner, inner.y + top, Colors::plain(theme), theme);
    for (index, text) in (top + 1..inner.height).zip(footer) {
        frame.render_widget(text, Rect::new(inner.x, inner.y + index, inner.width, 1));
    }
    let Some(column) = column.filter(|column| *column < inner.width) else {
        return;
    };
    let x = inner.x + column;
    let mut glyph = |y: u16, glyph: char| {
        let cell = Rect::new(x, inner.y + y, 1, 1).intersection(frame.area());
        frame.render_widget(Line::styled(glyph.to_string(), theme.dialog), cell);
    };
    glyph(top, glyphs::COLUMN_HEAD);
    for y in top + 1..inner.height {
        glyph(y, glyphs::COLUMN);
    }
    glyph(inner.height, theme.lines().bottom_tee);
}

#[cfg(test)]
mod tests {
    use super::*;
    use noc_config::SearchMode;
    use ratatui::Terminal;
    use ratatui::backend::TestBackend;

    fn picker(rows: &[&str], mode: SearchMode) -> Picker {
        let mut picker = Picker::new(Input::new(Kind::FILTER, mode));
        picker.set_rows(rows.iter().map(|row| vec![(*row).to_owned()]).collect());
        picker
    }

    /// Types `text` in the filter.
    fn typed(picker: &mut Picker, text: &str) {
        picker.handle(Resolved::Action(Action::QuickSearch));
        for c in text.chars() {
            assert_eq!(picker.handle(Resolved::Insert(c)), Pick::Filtered);
        }
    }

    fn press(picker: &mut Picker, action: Action) -> Pick {
        picker.handle(Resolved::Action(action))
    }

    /// Draws `picker` with `body` centered on a screen 40 cells across.
    fn drawn(picker: &mut Picker, body: Body<'_>) -> String {
        let mut terminal = Terminal::new(TestBackend::new(40, 12)).unwrap();
        terminal
            .draw(|frame| {
                let theme = Theme::terminal();
                picker.render(frame, frame.area(), &theme, body, &mut |_| Line::default());
            })
            .unwrap();
        terminal.backend().to_string()
    }

    #[test]
    fn a_message_in_place_of_the_rows_takes_the_lines_it_wraps_into() {
        let message = "No row is here yet: the search finds them as it goes.";
        let nothing = "Nothing matches. Esc goes back to the rows, with the filter.";
        let bodies = [
            (
                message,
                Body {
                    message: Some((Callout::Info, message.to_owned())),
                    ..Body::default()
                },
            ),
            (
                nothing,
                Body {
                    nothing: Some(nothing.to_owned()),
                    ..Body::default()
                },
            ),
        ];
        for (text, body) in bodies {
            // 30 cells across, the frame included, leave 26 inside.
            let body = Body {
                title: "List",
                width: 30,
                ..body
            };
            let screen = drawn(&mut picker(&[], SearchMode::Plain), body);
            let lines = cells::wrap(text, window::callout_width(26));
            assert!(lines.len() > 1, "{lines:?}");
            for line in lines {
                assert!(screen.contains(&line), "{line:?}: {screen}");
            }
        }
    }

    #[test]
    fn notes_under_results_take_one_row_each() {
        let mut picker = picker(&["result"], SearchMode::Plain);
        let body = Body {
            width: 30,
            lines: &[MenuLine::Row(0)],
            callouts: vec![
                (
                    Callout::Warning,
                    "Stopped at the configured limit.".to_owned(),
                ),
                (Callout::Error, "Permission denied. ".repeat(20)),
            ],
            ..Body::default()
        };
        let text = drawn(&mut picker, body);
        assert!(text.contains("▌ ! Stopped at the configu»▐"), "{text}");
        assert!(text.contains("▌ ✗ Permission denied."), "{text}");
        assert_eq!(text.matches("»▐").count(), 2, "{text}");
        assert_eq!(picker.drawn.frame.height, 7, "{text}");
        assert_eq!(picker.drawn.rows.len(), 1);
    }

    #[test]
    fn page_keys_scroll_as_vims_and_skip_the_headings() {
        let names: Vec<String> = (0..30).map(|n| format!("row{n}")).collect();
        let names: Vec<&str> = names.iter().map(String::as_str).collect();
        let mut plain = picker(&names, SearchMode::Plain);
        plain.page = 10;
        press(&mut plain, Action::PageDown);
        assert_eq!(plain.cursor(), 12, "as vim's Ctrl+f in ten lines");
        press(&mut plain, Action::HalfPageDown);
        assert_eq!(plain.cursor(), 17, "as vim's Ctrl+d");
        // A heading where the cursor would go: the row after it, the way the keys went.
        let mut headed = picker(&names, SearchMode::Plain);
        headed.page = 10;
        headed.rows_drawn = (0..30).map(Some).collect();
        headed.rows_drawn.insert(12, None);
        press(&mut headed, Action::PageDown);
        assert_eq!(headed.cursor(), 12, "on the line after the heading");
        // A count scrolls that many pages at once, as vim's 2 Ctrl+f.
        let mut counted = picker(&names, SearchMode::Plain);
        counted.page = 10;
        counted.count_pages(2);
        press(&mut counted, Action::PageDown);
        assert_eq!(counted.cursor(), 20);
        press(&mut counted, Action::PageDown);
        assert_eq!(
            counted.cursor(),
            24,
            "one page, the count used up, until the last row shows"
        );
        press(&mut counted, Action::PageDown);
        assert_eq!(counted.cursor(), 29, "then the last row");
    }

    #[test]
    fn a_dragged_thumb_scrolls_the_lines_and_the_cursor_stays_on_screen() {
        let names: Vec<String> = (0..30).map(|n| format!("row{n}")).collect();
        let names: Vec<&str> = names.iter().map(String::as_str).collect();
        let mut picker = picker(&names, SearchMode::Plain);
        picker.page = 10;
        picker.rows_drawn = (0..30).map(Some).collect();
        picker.scroll_to(15);
        assert_eq!(picker.window.top(), 15);
        assert_eq!(
            picker.cursor(),
            19,
            "four lines from the top, as vim's scrolloff in ten"
        );
        picker.scroll_to(0);
        assert_eq!((picker.window.top(), picker.cursor()), (0, 4));
        // A heading where the cursor would go: the row after it, the way the lines went.
        picker.rows_drawn.insert(19, None);
        picker.scroll_to(15);
        assert_eq!(picker.cursor(), 19, "the row on the line after the heading");
    }

    #[test]
    fn the_filter_takes_the_keys_as_it_opens_until_esc_goes_back_to_the_rows() {
        let mut picker = picker(&["one", "two", "three"], SearchMode::Plain);
        assert_eq!(picker.mode(), Mode::Insert);
        assert_eq!(picker.handle(Resolved::Insert('t')), Pick::Filtered);
        assert_eq!(picker.shown(0..3), [1, 2]);
        assert_eq!(picker.handle(Resolved::Insert('2')), Pick::Filtered);
        assert!(picker.shown(0..3).is_empty(), "a digit is text");
        press(&mut picker, Action::Backspace);
        press(&mut picker, Action::NormalMode);
        assert_eq!(picker.mode(), Mode::Normal);
        assert_eq!(picker.shown(0..3), [1, 2], "the filter stays");
        assert_eq!(picker.handle(Resolved::Insert('o')), Pick::Pending);
        assert_eq!(
            picker.shown(0..3),
            [1, 2],
            "characters are no text in Normal mode"
        );
        press(&mut picker, Action::Backspace);
        assert_eq!(
            picker.shown(0..3),
            [1, 2],
            "Backspace is no edit in Normal mode"
        );
        typed(&mut picker, "w");
        assert_eq!(picker.mode(), Mode::Insert, "/ types in the filter again");
        assert_eq!(picker.shown(0..3), [1]);
        press(&mut picker, Action::Backspace);
        press(&mut picker, Action::NormalMode);
        press(&mut picker, Action::HalfPageDown);
        assert_eq!(press(&mut picker, Action::Confirm), Pick::Chosen(1));
    }

    #[test]
    fn a_click_on_the_filter_types_in_it_at_the_character_clicked_on() {
        let mut picker = picker(&["one", "two"], SearchMode::Plain);
        typed(&mut picker, "tw");
        press(&mut picker, Action::NormalMode);
        let lines = [MenuLine::Row(0)];
        let mut terminal = Terminal::new(TestBackend::new(40, 12)).unwrap();
        terminal
            .draw(|frame| {
                let body = Body {
                    title: "List",
                    width: 30,
                    lines: &lines,
                    ..Body::default()
                };
                let theme = Theme::terminal();
                picker.render(frame, frame.area(), &theme, body, &mut |_| Line::default());
            })
            .unwrap();
        let at = crate::tui::mouse::find(terminal.backend().buffer(), "> tw");
        let click = |x| Pointer {
            press: Press::Click,
            at: Position::new(x, at.y),
        };
        assert_eq!(picker.pointer(click(at.x)), None, "on the prompt");
        assert_eq!(picker.mode(), Mode::Insert);
        press(&mut picker, Action::NormalMode);
        picker.pointer(click(at.x + 3));
        assert_eq!(picker.mode(), Mode::Insert);
        assert_eq!(picker.handle(Resolved::Insert('o')), Pick::Filtered);
        assert_eq!(picker.text(), "tow", "before the `w`");
    }

    #[test]
    fn a_folded_filter_shows_while_it_takes_the_keys_or_has_text() {
        let mut picker = picker(&["one", "two"], SearchMode::Plain)
            .on_rows()
            .folded();
        let lines = [MenuLine::Row(0), MenuLine::Row(1)];
        let screen = |picker: &mut Picker| {
            let body = Body {
                title: "List",
                width: 30,
                lines: &lines,
                ..Body::default()
            };
            drawn(picker, body)
        };
        assert!(picker.has_filter());
        assert!(!screen(&mut picker).contains("║ > "));
        typed(&mut picker, "o");
        assert!(screen(&mut picker).contains("║ > o"));
        press(&mut picker, Action::NormalMode);
        assert!(screen(&mut picker).contains("║ > o"), "it has text");
        press(&mut picker, Action::QuickSearch);
        press(&mut picker, Action::Backspace);
        assert!(screen(&mut picker).contains("║ > "), "it takes the keys");
        press(&mut picker, Action::NormalMode);
        assert!(!screen(&mut picker).contains("║ > "));
    }

    #[test]
    fn a_heading_is_its_text_after_a_faint_mark_bold_in_the_color_of_titles_without_a_line() {
        let theme = Theme::mc_classic();
        let line = heading_line("Mounts", 1, 12, &theme);
        let text: String = line
            .spans
            .iter()
            .map(|span| span.content.as_ref())
            .collect();
        assert_eq!(text.trim_end(), "# Mounts");
        assert!(!text.contains('─'), "{text}");
        assert_eq!(line.spans[0].style, theme.dialog_bracket);
        assert_eq!(line.spans[1].style, theme.dialog_title.bold());
        assert_ne!(theme.dialog_bracket.fg, theme.dialog_title.fg);
        assert_eq!(window::heading_mark(2), "## ");
        let cut = heading_line("Mounts", 1, 4, &theme);
        assert_eq!(cut.width(), 4, "cut to the width");
        let plain = heading_line("Mounts", 0, 12, &theme);
        assert_eq!(plain.to_string().trim_end(), "Mounts", "0 deep: no mark");
    }

    #[test]
    fn a_heading_comes_after_a_blank_line_but_the_first_and_those_0_deep() {
        let heading = |text: &str, level| MenuLine::Heading {
            text: text.to_owned(),
            level,
        };
        let mut lines = Vec::new();
        push_heading(&mut lines, "Navigation".to_owned(), 1);
        lines.push(MenuLine::Row(0));
        push_heading(&mut lines, "Long lines".to_owned(), 1);
        push_heading(&mut lines, "Mounts".to_owned(), 0);
        assert_eq!(
            lines,
            [
                heading("Navigation", 1),
                MenuLine::Row(0),
                MenuLine::Blank,
                heading("Long lines", 1),
                heading("Mounts", 0),
            ]
        );
    }

    #[test]
    fn rows_show_while_the_filter_is_empty_or_has_text_as_they_say() {
        let mut picker = Picker::new(Input::new(Kind::FILTER, SearchMode::Plain));
        let row = |text: &str, shows| (vec![text.to_owned()], shows);
        picker.set_rows_showing(vec![
            row("web", Shows::Always),
            row("db", Shows::Filtered),
            row("", Shows::Unfiltered),
            row("dns", Shows::Always),
        ]);
        assert_eq!(picker.shown(0..4), [0, 2, 3]);
        typed(&mut picker, "d");
        assert_eq!(picker.shown(0..4), [1, 3]);
        press(&mut picker, Action::Backspace);
        assert_eq!(picker.shown(0..4), [0, 2, 3]);
    }

    #[test]
    fn keys_move_filter_and_pass_on_what_they_do_not_take() {
        let mut picker = picker(&["src", "docs", "target"], SearchMode::Plain);
        press(&mut picker, Action::End);
        assert_eq!(press(&mut picker, Action::Confirm), Pick::Chosen(2));
        press(&mut picker, Action::Down);
        assert_eq!(picker.cursor(), 2, "stops at the last");
        typed(&mut picker, "S");
        assert_eq!(
            picker.shown(0..3),
            [] as [usize; 0],
            "smart case: a capital counts"
        );
        press(&mut picker, Action::CaseIgnore);
        assert_eq!(picker.shown(0..3), [0, 1], "ignoring case");
        assert_eq!(picker.cursor(), 0);
        press(&mut picker, Action::Backspace);
        assert_eq!(picker.shown(0..3), [0, 1, 2]);
        assert_eq!(
            press(&mut picker, Action::Reload),
            Pick::Other(Action::Reload)
        );
        assert_eq!(press(&mut picker, Action::Cancel), Pick::Closed);
    }

    #[test]
    fn the_filter_is_a_text_field_and_delete_is_the_windows() {
        let mut picker = picker(&["src", "docs", "target"], SearchMode::Plain);
        typed(&mut picker, "sc");
        assert!(picker.shown(0..3).is_empty(), "no name contains sc");
        press(&mut picker, Action::Left);
        typed(&mut picker, "r");
        assert_eq!(picker.shown(0..3), [0], "typed in the middle: src");
        press(&mut picker, Action::DeleteChar);
        assert_eq!(picker.shown(0..3), [0], "sr");
        press(&mut picker, Action::Left);
        press(&mut picker, Action::Backspace);
        assert_eq!(picker.shown(0..3), [0, 2], "r");
        press(&mut picker, Action::TextEnd);
        press(&mut picker, Action::DeleteToStart);
        assert_eq!(picker.shown(0..3), [0, 1, 2]);
        // Home is the list's; the filter has TextStart and TextEnd.
        typed(&mut picker, "t");
        press(&mut picker, Action::TextStart);
        typed(&mut picker, "s");
        assert!(picker.shown(0..3).is_empty(), "st");
        press(&mut picker, Action::DeleteToEnd);
        assert_eq!(picker.shown(0..3), [0, 1], "s");
        press(&mut picker, Action::End);
        assert_eq!(picker.cursor(), 1, "the last row shown");
        // Delete is the window's, for the row under the cursor: the workspaces, the history.
        assert_eq!(
            press(&mut picker, Action::Delete),
            Pick::Other(Action::Delete)
        );
        assert_eq!(picker.shown(0..3), [0, 1], "the filter stays");
    }

    #[test]
    fn a_fuzzy_filter_ranks_the_rows_best_first() {
        let mut picker = picker(&["Macintosh HD", "share", "Shop"], SearchMode::Fzf);
        assert!(!picker.ranked(), "in their order while the filter is empty");
        typed(&mut picker, "sh");
        assert!(picker.ranked());
        assert_eq!(
            picker.shown(0..3),
            [1, 2, 0],
            "the start of a word beats the end of one; those as good in their order"
        );
        assert_eq!(picker.cursor(), 0, "on the best");
        assert_eq!(press(&mut picker, Action::SearchMode), Pick::Filtered);
        assert!(!picker.ranked());
        assert_eq!(picker.shown(0..3), [0, 1, 2], "as a regular expression");
        picker.set_input(Input::new(Kind::FILTER, SearchMode::Plain));
        assert_eq!(picker.shown(0..3), [0, 1, 2], "all contain sh");
    }

    #[test]
    fn paths_rank_whole_directories_first() {
        let rows = ["~/srv/scripts/c", "~/work/src"];
        let mut picker = Picker::new(Input::new(Kind::FILTER_PATHS, SearchMode::Fzf));
        picker.set_rows(rows.iter().map(|row| vec![(*row).to_owned()]).collect());
        typed(&mut picker, "src");
        assert_eq!(picker.shown(0..2), [1, 0]);
    }

    #[test]
    fn a_program_picks_the_rows_by_keywords_in_the_plain_mode() {
        let mut picker = picker(&["src", "docs"], SearchMode::Plain).plain_keywords();
        assert!(!picker.filters());
        typed(&mut picker, "zz(");
        assert_eq!(picker.shown(0..2), [0, 1], "every row the program gave");
        assert_eq!(press(&mut picker, Action::SearchMode), Pick::Filtered);
        assert!(picker.filters());
        assert!(picker.shown(0..2).is_empty(), "fzf");
        press(&mut picker, Action::SearchMode);
        assert!(picker.error.is_some(), "no regular expression");
        press(&mut picker, Action::SearchMode);
        assert_eq!(
            (picker.shown(0..2), picker.error.as_deref()),
            (vec![0, 1], None),
            "keywords again"
        );
    }

    #[test]
    fn keywords_keep_their_case_where_it_counts_as_the_program_may_not() {
        let mut picker =
            picker(&["~/Src/noc", "~/src/web", "~/docs"], SearchMode::Plain).plain_keywords();
        typed(&mut picker, "src");
        assert_eq!(picker.shown(0..3), [0, 1, 2], "every row the program gave");
        press(&mut picker, Action::DeleteToStart);
        typed(&mut picker, "Src noc");
        assert_eq!(
            picker.shown(0..3),
            [0],
            "smart case: each keyword in its case"
        );
        assert_eq!(press(&mut picker, Action::CaseIgnore), Pick::Filtered);
        assert_eq!(picker.shown(0..3), [0, 1, 2]);
        press(&mut picker, Action::DeleteToStart);
        typed(&mut picker, "web");
        press(&mut picker, Action::CaseMatch);
        assert_eq!(picker.shown(0..3), [1]);
    }

    #[test]
    fn the_keys_after_ctrl_s_switch_how_the_filter_matches() {
        let mut picker = picker(&["main.rs", "Cargo.toml", "rs.md"], SearchMode::Plain);
        typed(&mut picker, "ms");
        assert_eq!(picker.len(), 0, "as it is");
        press(&mut picker, Action::SearchMode);
        assert_eq!(picker.input.way(), Way::Fzf);
        assert_eq!(picker.shown(0..3), [0], "m, then s");
        press(&mut picker, Action::SearchMode);
        assert_eq!(picker.input.way(), Way::Regex);
        assert_eq!(picker.len(), 0);
        press(&mut picker, Action::DeleteToStart);
        typed(&mut picker, "^r|toml$");
        assert_eq!(picker.shown(0..3), [1, 2]);
        assert_eq!(picker.error, None);
        typed(&mut picker, "(");
        assert_eq!(picker.len(), 0);
        assert_eq!(picker.error.as_deref(), Some("error: unclosed group"));
        press(&mut picker, Action::SearchMode);
        assert_eq!(
            (picker.input.way(), picker.error.as_deref()),
            (Way::Plain, None)
        );
        assert_eq!(press(&mut picker, Action::SearchRegex), Pick::Filtered);
        assert_eq!(picker.input.way(), Way::Regex, "a way by its key");
        assert_eq!(
            press(&mut picker, Action::SearchGlob),
            Pick::Pending,
            "one it has not"
        );
        assert_eq!(picker.input.way(), Way::Regex);
    }
}
