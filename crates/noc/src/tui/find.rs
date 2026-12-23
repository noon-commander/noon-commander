//! The search of a whole tree: `f /` in a panel, or F9 → Search → Find text…. ripgrep searches
//! the files under the panel's directory, local or on a host, for the text of the first field,
//! among the files that the globs of the second let through, again as either changes, or the
//! keys after Ctrl+s in the text switch whether case counts or take it as it is or as a regular
//! expression, or in the globs whether case counts. The dialog lists each file it found, in the
//! order of their paths, with the lines that match under it, the matches highlighted; with no
//! text it lists the files. Its buttons go to the file in the panel, and view and edit it at the
//! line, as in the results of mc's Find File, or search again. Its other mode, Files and dirs,
//! the first tab of its title, finds files and directories whose names match the text with fd,
//! as it is, as a regular expression, or as a glob, leaving out what the globs of its second
//! field match, and goes to them; `f f` and F9 → Search → Find files and dirs… open the dialog
//! in it. The tabs share the text, but each has its own globs, and its own way and case. A box of
//! marks under the fields, Options, checks the arguments of fd or ripgrep that walk the tree past
//! what they leave out, as `--hidden` and `--no-ignore`, and in the Text tab those that change how
//! ripgrep reads the files, as `--text`, each tab its own. A line found shows as the viewer shows
//! it, a binary file's too. `/` filters what it found, as the help's search filters the help: a
//! line shows with its file, and a file whose path matches with all its lines.

use std::ops::Range;
use std::time::Duration;

use noc_scroll::scrollbar::Bar;
use noc_tools::fd;
use noc_tools::ripgrep::{self, Hit};
use noc_tools::walk::Walk;
use noc_vfs::{DirEntry, FileKind, Location, Metadata};
use ratatui::Frame;
use ratatui::layout::Rect;
use ratatui::style::{Modifier, Style};
use ratatui::text::{Line, Span};
use tokio_util::sync::CancellationToken;

use super::cells::{self, Align};
use super::combo_box::ComboBox;
use super::decor::Decor;
use super::dialog::{Button, Dialog, DialogEvent, Field};
use super::edit::Registers;
use super::keymap::{Action, Context, Mode, Resolved, Typed};
use super::mouse::{Pointer, Press};
use super::panel::child;
use super::picker::{Body, MenuLine, Picker, Waiting};
use super::search::{Case, Input, Kind, Way};
use super::spinner::{Spin, Wait};
use super::theme::Theme;
use super::window::{Callout, Colors};
use crate::i18n::fl;

/// Cells of text kept before the first match of a line that is too long to show whole.
const BEFORE_MATCH: usize = 8;
/// The fields of the dialog, and its box of marks.
const TEXT: usize = 0;
const FILES: usize = 1;
const OPTIONS: usize = 0;
/// The modes, as the tabs of its title: files and directories by name, or text in the files.
const NAMES_MODE: usize = 0;
const TEXT_MODE: usize = 1;

/// An item of the Options box: an argument of fd or ripgrep.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Flag {
    Hidden,
    NoIgnore,
    Follow,
    FullPath,
    OneFileSystem,
    SearchZip,
    Crlf,
    NoUnicode,
    NullData,
    Text,
}

impl Flag {
    /// The argument, with its letter.
    fn label(self) -> String {
        match self {
            Self::Hidden => fl!("find-flag-hidden"),
            Self::NoIgnore => fl!("find-flag-no-ignore"),
            Self::Follow => fl!("find-flag-follow"),
            Self::FullPath => fl!("find-flag-full-path"),
            Self::OneFileSystem => fl!("find-flag-one-file-system"),
            Self::SearchZip => fl!("find-flag-search-zip"),
            Self::Crlf => fl!("find-flag-crlf"),
            Self::NoUnicode => fl!("find-flag-no-unicode"),
            Self::NullData => fl!("find-flag-null-data"),
            Self::Text => fl!("find-flag-text"),
        }
    }

    /// What the argument does, after it in the open list.
    fn detail(self) -> String {
        match self {
            Self::Hidden => fl!("find-flag-hidden-detail"),
            Self::NoIgnore => fl!("find-flag-no-ignore-detail"),
            Self::Follow => fl!("find-flag-follow-detail"),
            Self::FullPath => fl!("find-flag-full-path-detail"),
            Self::OneFileSystem => fl!("find-flag-one-file-system-detail"),
            Self::SearchZip => fl!("find-flag-search-zip-detail"),
            Self::Crlf => fl!("find-flag-crlf-detail"),
            Self::NoUnicode => fl!("find-flag-no-unicode-detail"),
            Self::NullData => fl!("find-flag-null-data-detail"),
            Self::Text => fl!("find-flag-text-detail"),
        }
    }
}

/// The items of the Options box in each mode, by its index: fd's, and ripgrep's, which has no
/// `--full-path` but those of how it reads the files after those of the walk.
const FLAGS: [&[Flag]; 2] = [
    &[
        Flag::Hidden,
        Flag::NoIgnore,
        Flag::Follow,
        Flag::OneFileSystem,
        Flag::FullPath,
    ],
    &[
        Flag::Hidden,
        Flag::NoIgnore,
        Flag::Follow,
        Flag::OneFileSystem,
        Flag::SearchZip,
        Flag::Crlf,
        Flag::NoUnicode,
        Flag::NullData,
        Flag::Text,
    ],
];

/// The items checked in the Options box of each mode, by its index and theirs, which the dialog
/// opens with again (ADR 0162).
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct FindFlags([Vec<bool>; 2]);

impl FindFlags {
    /// Those of the first search: hidden files too if `hidden`, as the panels show them, and
    /// else fd's and ripgrep's defaults.
    pub(crate) fn new(hidden: bool) -> Self {
        Self(FLAGS.map(|flags| {
            (flags.iter())
                .map(|&flag| hidden && flag == Flag::Hidden)
                .collect()
        }))
    }
}

/// The Options box of `mode`, with the items `on` checked.
fn options(mode: usize, on: &[bool]) -> ComboBox {
    let items: Vec<String> = FLAGS[mode].iter().map(|flag| flag.label()).collect();
    let details: Vec<String> = FLAGS[mode].iter().map(|flag| flag.detail()).collect();
    ComboBox::many(&items, on, &fl!("find-options-none")).with_details(&details)
}

/// The mode the dialog opens in: text in the files, or files and directories by name.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum FindMode {
    Text,
    Names,
}

impl FindMode {
    /// Its tab.
    fn choice(self) -> usize {
        match self {
            Self::Text => TEXT_MODE,
            Self::Names => NAMES_MODE,
        }
    }
}

/// What a search looks for: lines with ripgrep, or names with fd.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum FindQuery {
    Lines(ripgrep::Query),
    Names(fd::Query),
}

#[cfg(test)]
impl FindQuery {
    /// The query of a search of lines.
    pub(crate) fn lines(&self) -> &ripgrep::Query {
        match self {
            Self::Lines(query) => query,
            Self::Names(query) => panic!("expected lines, got {query:?}"),
        }
    }
}

/// What a search found: a file or a line of it, as ripgrep reports them, or a file or a
/// directory whose name fd matched at `matches`, byte ranges in its path.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Finding {
    Hit(Hit),
    Entry {
        path: Vec<u8>,
        dir: bool,
        matches: Vec<Range<usize>>,
    },
}

/// What a key did in the dialog.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum FindEvent {
    Pending,
    Closed,
    /// The text, the files, or how the text matches changed, or Refresh asks for it again: the
    /// search starts again.
    Search,
    /// Go to the file `name` in the directory at `location`.
    Go {
        location: Location,
        name: Vec<u8>,
    },
    /// Open the directory at `location`, found by its name.
    Open {
        location: Location,
    },
    /// View the file `name` in the directory at `location`, from `line` (1-based), the line
    /// under the cursor or the first that matched.
    View {
        location: Location,
        name: Vec<u8>,
        line: Option<u64>,
    },
    /// Edit the file `name` in the directory at `location`, at `line`, likewise.
    Edit {
        location: Location,
        name: Vec<u8>,
        line: Option<u64>,
    },
}

/// How a search ended: whether it stopped at `[search] max_results`, and how many errors
/// ripgrep told of, such as files it could not read, with the last of them.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(crate) struct FindSummary {
    pub(crate) limit: bool,
    pub(crate) errors: usize,
    pub(crate) last_error: Option<String>,
}

/// A line that matched.
#[derive(Debug)]
struct LineRow {
    number: u64,
    /// Its text, terminal-safe, without the blanks it starts with, in parts that match or not.
    parts: Vec<(String, bool)>,
}

impl LineRow {
    /// Its text whole, as it shows.
    fn text(&self) -> String {
        self.parts.iter().map(|(part, _)| part.as_str()).collect()
    }
}

/// A file found, with the lines of it that matched; or a file or a directory found by name.
#[derive(Debug)]
struct FileRow {
    /// Relative to where the search started, its names joined by `/`.
    path: Vec<u8>,
    /// Its icon, or its marker, and its path, terminal-safe.
    shown: String,
    lines: Vec<LineRow>,
    /// Found by name: whether it is a directory, its icon or its marker, and its path in parts
    /// that match or not.
    entry: Option<EntryRow>,
}

impl FileRow {
    /// Whether it is a directory found by name.
    fn dir(&self) -> bool {
        self.entry.as_ref().is_some_and(|entry| entry.dir)
    }
}

/// A file or a directory that fd found.
#[derive(Debug)]
struct EntryRow {
    dir: bool,
    prefix: String,
    parts: Vec<(String, bool)>,
}

/// A row: a file, or one of its lines, by their indexes.
type Item = (usize, Option<usize>);

/// How the search goes.
#[derive(Debug, Clone, PartialEq, Eq)]
enum State {
    Searching,
    Over(FindSummary),
    /// It could not search, for this reason.
    Failed(String),
}

/// What the search depends on in the dialog: the mode, the fields, how the text matches and
/// whether case counts in it, whether case counts in the globs, and the items of the Options box
/// checked.
type Settings = (usize, String, String, Way, Case, Case, Vec<bool>);

/// A result by path and line within its matches, stable as more results come in.
pub(crate) type FindCursor = (Vec<u8>, Option<usize>);

/// The dialog, with what the last search found.
#[derive(Debug)]
pub(crate) struct FindWindow {
    /// Where it searches, and as the panel's title shows it, which the line over the rows
    /// shows.
    root: Location,
    shown_root: String,
    /// The text and the globs of the tab that shows in its fields, its flags in the Options box,
    /// the rows in its picker, and its buttons.
    dialog: Dialog,
    /// How much it finds: in all, and in a file.
    max_results: usize,
    max_per_file: usize,
    /// The search whose results it takes; those of others are dropped.
    generation: u64,
    /// The search whose results the rows show: the last one's until the next one finds
    /// something or ends.
    shown: u64,
    /// The search whose row took the first click of a double click.
    clicked: Option<u64>,
    rows: Vec<FileRow>,
    /// The active picker's rows in display order, so moving the cursor needs no new list.
    visible: Vec<Item>,
    /// The file whose lines come next, by its index in `rows`.
    current: Option<usize>,
    /// How the search that the rows show goes.
    state: State,
    /// The row under the cursor, by its path and line, which stays on it as files come in
    /// before it; `None` is the first row.
    cursor: Option<FindCursor>,
    decor: Decor,
    /// Stops the search, which the dialog does when it goes or a new one starts.
    cancel: CancellationToken,
    /// The wait for the end of the search, which turns the dots in front of the count.
    wait: Wait,
    /// What the search `generation` looks for, so that a tab shown again keeps what it found
    /// while the fields ask for the same.
    searched: Option<FindQuery>,
    /// What the other tab found, as it was left.
    other: OtherTab,
}

/// What the tab that does not show found: the fields of [`FindWindow`] that the tab that shows
/// has, and the picker, with its filter, its cursor, and its scrolling. Its search stopped as
/// it was left.
#[derive(Debug)]
struct OtherTab {
    generation: u64,
    shown: u64,
    rows: Vec<FileRow>,
    current: Option<usize>,
    state: State,
    cursor: Option<FindCursor>,
    wait: Wait,
    searched: Option<FindQuery>,
    picker: Picker,
    /// How its fields match, by their indexes, the field of its globs, and its Options box: the
    /// text is the same in both tabs.
    inputs: [Input; 2],
    files: Field,
    options: ComboBox,
}

impl Drop for FindWindow {
    fn drop(&mut self) {
        self.cancel.cancel();
    }
}

impl FindWindow {
    /// The dialog of the search in `root`, shown as `shown_root`, in `find` mode, typing in its
    /// text, which takes as many results as `[search]` says, in all and in a file, with the
    /// items of the Options box of each tab that `flags` checks. The text as ripgrep and as fd
    /// take it, ripgrep's globs, and the filter of what it found match as `text`, `pattern`,
    /// `files`, and `filter` say, as they were last; fd tells case apart in the globs it leaves
    /// out.
    pub(crate) fn new(
        (root, shown_root): (Location, String),
        find: FindMode,
        (max_results, max_per_file): (usize, usize),
        FindFlags(flags): FindFlags,
        (text, pattern, files, filter): (Input, Input, Input, Input),
        decor: Decor,
    ) -> Self {
        let title = fl!("find-title");
        let modes = [
            (fl!("find-mode-names"), fl!("find-tool-names")),
            (fl!("find-mode-text"), fl!("find-tool-text")),
        ];
        let chosen = find.choice();
        let picker = || Picker::new(filter).on_rows().folded().lined();
        let names = [pattern, Input::new(Kind::FILES_FD, Way::Glob)];
        let (shown, other) = match find {
            FindMode::Names => (names, [text, files]),
            FindMode::Text => ([text, files], names),
        };
        let left = if chosen == NAMES_MODE {
            TEXT_MODE
        } else {
            NAMES_MODE
        };
        // Labelled by `relabel`, as the tab and the way of its text say.
        let dialog = Dialog::fields(&title, &[], &[], buttons())
            .with_tabs(&modes, chosen)
            .with_field("", "")
            .with_field("", "")
            .with_placeholder(FILES, &fl!("find-globs-placeholder"))
            .with_combo(&fl!("find-options"), options(chosen, &flags[chosen]))
            .with_picker(picker())
            .large()
            .with_search(TEXT, shown[TEXT])
            .with_search(FILES, shown[FILES]);
        let mut window = Self {
            root,
            shown_root,
            dialog,
            max_results,
            max_per_file,
            generation: 0,
            shown: 0,
            clicked: None,
            rows: Vec::new(),
            visible: Vec::new(),
            current: None,
            state: State::Searching,
            cursor: None,
            decor,
            cancel: CancellationToken::new(),
            wait: Wait::default(),
            searched: None,
            other: OtherTab {
                generation: 0,
                shown: 0,
                rows: Vec::new(),
                current: None,
                state: State::Searching,
                cursor: None,
                wait: Wait::default(),
                searched: None,
                picker: picker(),
                inputs: other,
                files: Field::plain(""),
                options: options(left, &flags[left]),
            },
        };
        window.relabel();
        window.update_buttons();
        window
    }

    /// Where it searches.
    pub(crate) fn root(&self) -> &Location {
        &self.root
    }

    /// What it searches for, by its mode: lines with ripgrep, or names with fd; the text, how
    /// it matches, and the globs, split at blanks: of the files, or of what fd leaves out.
    pub(crate) fn query(&self) -> FindQuery {
        let pattern = self.dialog.text_of(TEXT).to_owned();
        let globs = self
            .dialog
            .text_of(FILES)
            .split_whitespace()
            .map(str::to_owned)
            .collect();
        let input = self.shown_input(TEXT);
        let case = input.case();
        let mode = self.dialog.tab();
        let on = |flag| {
            (FLAGS[mode].iter().zip(self.dialog.marks(OPTIONS)))
                .any(|(&item, &on)| on && item == flag)
        };
        let walk = Walk {
            hidden: on(Flag::Hidden),
            no_ignore: on(Flag::NoIgnore),
            follow: on(Flag::Follow),
            one_file_system: on(Flag::OneFileSystem),
        };
        if mode == NAMES_MODE {
            let syntax = match input.way() {
                Way::Regex => fd::Syntax::Regex,
                Way::Glob => fd::Syntax::Glob,
                Way::Plain | Way::Fzf => fd::Syntax::Fixed,
            };
            return FindQuery::Names(fd::Query {
                pattern,
                syntax,
                exclude: globs,
                case,
                walk,
                full_path: on(Flag::FullPath),
            });
        }
        FindQuery::Lines(ripgrep::Query {
            pattern,
            globs,
            globs_case: self.files_input().case(),
            regex: input.way() == Way::Regex,
            case,
            walk,
            reading: ripgrep::Reading {
                search_zip: on(Flag::SearchZip),
                crlf: on(Flag::Crlf),
                no_unicode: on(Flag::NoUnicode),
                null_data: on(Flag::NullData),
                text: on(Flag::Text),
            },
            max_per_file: self.max_per_file,
        })
    }

    /// The items checked in the Options box of each tab, which the dialog opens with again.
    pub(crate) fn flags(&self) -> FindFlags {
        let (shown, left) = (self.dialog.marks(OPTIONS), self.other.options.marks());
        let [names, text] = if self.dialog.tab() == NAMES_MODE {
            [shown, left]
        } else {
            [left, shown]
        };
        FindFlags([names.to_vec(), text.to_vec()])
    }

    /// The most results a search takes.
    pub(crate) fn max_results(&self) -> usize {
        self.max_results
    }

    /// Takes the results of the search `generation` from now on, which `cancel` stops and which
    /// starts after `delay`, as late as its spinner then shows; the search before it stops. What
    /// the last one found shows until it finds something or ends.
    pub(crate) fn restart(&mut self, generation: u64, cancel: CancellationToken, delay: Duration) {
        self.cancel.cancel();
        self.cancel = cancel;
        // Rows already stale stay as old: a new wait on each key would show them again between
        // skeletons.
        if !self.stale() {
            self.wait = Wait::later(delay);
        }
        self.generation = generation;
        self.searched = Some(self.query());
        self.update_buttons();
    }

    /// The wait for the end of the search, while it searches.
    pub(crate) fn wait(&self) -> Option<&Wait> {
        self.searching().then_some(&self.wait)
    }

    fn searching(&self) -> bool {
        self.stale() || self.state == State::Searching
    }

    /// Whether the rows are those of a search before the last, which take no keys: what was
    /// typed since asks for others.
    fn stale(&self) -> bool {
        self.shown != self.generation
    }

    /// Shows the results of the search `generation` from now on, if they are not yet.
    fn show(&mut self, generation: u64) -> bool {
        if generation != self.generation {
            return false;
        }
        if self.stale() {
            self.shown = generation;
            self.rows.clear();
            self.current = None;
            self.state = State::Searching;
            if let Some(picker) = self.dialog.picker_mut() {
                picker.unsettle();
            }
        }
        true
    }

    /// Takes what the search `generation` found.
    pub(crate) fn found(&mut self, generation: u64, found: Vec<Finding>) {
        if !self.show(generation) {
            return;
        }
        for finding in found {
            let hit = match finding {
                Finding::Hit(hit) => hit,
                Finding::Entry { path, dir, matches } => {
                    let parts = parts_of(&path, 0, &matches, cells::sanitize);
                    self.add_file(path, Some((dir, parts)));
                    continue;
                }
            };
            match hit {
                Hit::File(path) => self.add_file(path, None),
                Hit::Line {
                    number,
                    text,
                    matches,
                } => {
                    let Some(file) = self.current else {
                        continue;
                    };
                    self.rows[file].lines.push(LineRow {
                        number,
                        parts: parts(&text, &matches),
                    });
                }
            }
        }
        self.put_cursor();
    }

    /// Puts the file at `path` among the rows, in the order of the paths; one found by name
    /// with whether it is a directory and its path in parts that match or not.
    fn add_file(&mut self, path: Vec<u8>, entry: Option<(bool, Vec<(String, bool)>)>) {
        let at = match self.rows.binary_search_by(|row| row.path.cmp(&path)) {
            Ok(at) => at,
            Err(at) => {
                let dir = entry.as_ref().is_some_and(|&(dir, _)| dir);
                let name = path.rsplit(|&byte| byte == b'/').next().unwrap_or(&path);
                let entry_of = DirEntry {
                    name: name.to_vec(),
                    metadata: Metadata {
                        kind: if dir { FileKind::Dir } else { FileKind::File },
                        size: None,
                        permissions: None,
                        modified: None,
                        uid: None,
                        gid: None,
                        inode: None,
                    },
                    target_kind: None,
                    link_target: None,
                };
                let prefix = self.decor.entry(&entry_of);
                let shown = format!("{prefix}{}", cells::sanitize(&path));
                let entry = entry.map(|(dir, parts)| EntryRow { dir, prefix, parts });
                self.rows.insert(
                    at,
                    FileRow {
                        path,
                        shown,
                        lines: Vec::new(),
                        entry,
                    },
                );
                at
            }
        };
        self.current = Some(at);
    }

    /// Takes how the search `generation` ended, or why it could not search. Rows that had the
    /// focus and show none now leave it to the text, typing, as those of the last search do once
    /// the next one finds nothing.
    pub(crate) fn finished(&mut self, generation: u64, result: Result<FindSummary, String>) {
        if !self.show(generation) {
            return;
        }
        self.state = match result {
            Ok(summary) => State::Over(summary),
            Err(reason) => {
                // Why shows in their place: no key may reach rows it hides.
                self.rows.clear();
                self.current = None;
                State::Failed(reason)
            }
        };
        self.put_cursor();
        self.dialog.leave_empty_rows();
    }

    /// How field `index` matches in the tab `mode`, and whether case counts: as the field does
    /// where the tab shows, else as the tab was left.
    fn input(&self, mode: usize, index: usize) -> Input {
        let input = if self.dialog.tab() == mode {
            self.dialog.search(index)
        } else {
            self.other.inputs.get(index).copied()
        };
        input.unwrap_or_else(|| Input::new(Kind::TREE, Way::Plain))
    }

    /// How field `index` matches in the tab that shows.
    fn shown_input(&self, index: usize) -> Input {
        self.input(self.dialog.tab(), index)
    }

    /// How the text matches as ripgrep takes it: as a regular expression or as it is, and
    /// whether case counts, as they were last until the keys after Ctrl+s in its field switch
    /// them.
    pub(crate) fn text_input(&self) -> Input {
        self.input(TEXT_MODE, TEXT)
    }

    /// How the text matches as fd takes it, which may be a glob too, likewise.
    pub(crate) fn pattern_input(&self) -> Input {
        self.input(NAMES_MODE, TEXT)
    }

    /// Whether case counts in the globs as ripgrep takes them, which the field shows in the
    /// text mode.
    pub(crate) fn files_input(&self) -> Input {
        self.input(TEXT_MODE, FILES)
    }

    /// How the filter of what it found matches, and whether case counts.
    pub(crate) fn filter_input(&self) -> Option<Input> {
        self.dialog.picker().map(Picker::input)
    }

    /// F3 and F4 both need a file from the current search.
    pub(crate) fn has_file(&self) -> bool {
        self.dialog.button_enabled(Button::View)
    }

    /// The kind of the field with the focus, if it searches: the text's, the globs', or the
    /// filter's while it takes the keys.
    pub(crate) fn search_focused(&self) -> Option<Kind> {
        self.dialog.search_focused()
    }

    /// The keymap context for the next key: `FindInput` while a field has the focus, and
    /// `ComboBox` while the list of the Options box is open.
    pub(crate) fn context(&self) -> Context {
        if self.dialog.combo_box_open() {
            Context::ComboBox
        } else if self.dialog.focused_field().is_some() {
            Context::FindInput
        } else {
            Context::Find
        }
    }

    /// The mode keys are typed in: the focused field's, or Normal mode elsewhere.
    pub(crate) fn mode(&self) -> Mode {
        self.dialog.mode()
    }

    /// The field with the focus, if a field has it.
    pub(crate) fn focused_field(&self) -> Option<&Field> {
        self.dialog.focused_field()
    }

    /// The operator that the focused field has waiting for its motion.
    pub(crate) fn pending(&self) -> Option<String> {
        self.dialog.pending()
    }

    /// Gives up the command of Normal mode that the focused field has waiting.
    pub(crate) fn give_up(&mut self) {
        self.dialog.give_up();
    }

    /// What the search depends on now.
    fn settings(&self) -> Settings {
        (
            self.dialog.tab(),
            self.dialog.text_of(TEXT).to_owned(),
            self.dialog.text_of(FILES).to_owned(),
            self.shown_input(TEXT).way(),
            self.shown_input(TEXT).case(),
            self.shown_input(FILES).case(),
            self.dialog.marks(OPTIONS).to_vec(),
        )
    }

    /// Puts pasted `text` in the focused field, as one change.
    pub(crate) fn paste(&mut self, text: &str, registers: &mut Registers) -> FindEvent {
        let before = self.settings();
        self.dialog.paste(text, registers);
        self.relabel();
        self.changed(&before)
    }

    /// `Search` if the fields or the check boxes changed since `before`.
    fn changed(&self, before: &Settings) -> FindEvent {
        if self.settings() == *before {
            FindEvent::Pending
        } else {
            FindEvent::Search
        }
    }

    /// Every row, in their order.
    fn items(&self) -> Vec<Item> {
        let mut items = Vec::new();
        for (file, row) in self.rows.iter().enumerate() {
            items.push((file, None));
            items.extend((0..row.lines.len()).map(|line| (file, Some(line))));
        }
        items
    }

    /// What the filter of the rows has, and how it matches.
    fn filter(&self) -> Option<(String, Input)> {
        let picker = self.dialog.picker()?;
        Some((picker.text().to_owned(), picker.input()))
    }

    /// What the filter finds each of `items` by while it has text, so that it keeps a line with
    /// its file, and a file whose path matches with all its lines, as the help keeps what is
    /// under a title: a file by its path and its lines, a line by its text and the path of its
    /// file. Nothing while it has no text, which shows every row.
    // shortcut: built again for each batch of what the search finds while the filter has text,
    // and as it gets its first character; keep them with the rows if that grows slow.
    fn texts(&self, items: &[Item]) -> Vec<Vec<String>> {
        if (self.dialog.picker()).is_none_or(|picker| picker.text().is_empty()) {
            return vec![Vec::new(); items.len()];
        }
        let paths: Vec<String> = (self.rows.iter())
            .map(|row| cells::sanitize(&row.path))
            .collect();
        (items.iter())
            .map(|&(file, line)| {
                let row = &self.rows[file];
                let path = paths[file].clone();
                match line {
                    Some(line) => vec![path, row.lines[line].text()],
                    None => std::iter::once(path)
                        .chain(row.lines.iter().map(LineRow::text))
                        .collect(),
                }
            })
            .collect()
    }

    /// Where the saved cursor falls among the rows the filter shows.
    fn visible_cursor(&self) -> usize {
        let Some((path, line)) = &self.cursor else {
            return 0;
        };
        let Ok(file) = self.rows.binary_search_by(|row| row.path.cmp(path)) else {
            return 0;
        };
        let line = line.filter(|&line| line < self.rows[file].lines.len());
        self.visible
            .iter()
            .position(|&item| item == (file, line))
            .unwrap_or(0)
    }

    /// The row under the cursor of the rows, among them all.
    fn rows_cursor(&self) -> usize {
        self.dialog.picker().map_or(0, Picker::cursor)
    }

    /// Gives the picker of the dialog its rows, which its filter matches, with the cursor on the
    /// row it was on, or on the first it shows if it hides that one.
    fn put_cursor(&mut self) {
        let items = self.items();
        let texts = self.texts(&items);
        if let Some(picker) = self.dialog.picker_mut() {
            picker.set_rows(texts);
        }
        self.update_visible(items);
    }

    fn update_visible(&mut self, items: Vec<Item>) {
        self.visible = match self.dialog.picker() {
            Some(picker) if !picker.text().is_empty() => picker.shown(items),
            _ => items,
        };
        let cursor = self.visible_cursor();
        if let Some(picker) = self.dialog.picker_mut() {
            picker.set_cursor(cursor);
        }
        self.update_buttons();
    }

    /// Keep the chosen row as more results arrive. Focusing a result button chooses its target
    /// too: a directory arriving before a file must not turn View into Go to result.
    fn take_cursor(&mut self, before: Option<usize>) {
        let on_result = matches!(
            self.dialog.focused_button(),
            Some(Button::GoTo | Button::View | Button::Edit)
        );
        if before == Some(self.rows_cursor()) && !on_result {
            return;
        }
        self.cursor = self.file_cursor();
        self.update_buttons();
    }

    /// A change to the filter puts the cursor on the first match. The picker matched the rows
    /// already, but with no texts if the filter had none.
    fn follow(&mut self, filter: Option<&(String, Input)>, before: Option<usize>) {
        let now = self.filter();
        if now.as_ref() == filter {
            self.take_cursor(before);
            return;
        }
        self.cursor = None;
        let empty =
            |filter: Option<&(String, Input)>| filter.is_none_or(|(text, _)| text.is_empty());
        if empty(now.as_ref()) != empty(filter) {
            self.put_cursor();
        } else if empty(filter) {
            self.update_buttons();
        } else {
            self.update_visible(self.items());
        }
    }

    /// The file and line of the row under the cursor, unless the rows are stale; no line where
    /// `--null-data` numbered what lies between NULs.
    fn chosen(&self) -> Option<(&FileRow, Option<u64>)> {
        if self.stale() {
            return None;
        }
        let &(file, line) = self.visible.get(self.rows_cursor())?;
        let row = &self.rows[file];
        let line = match line {
            Some(line) => Some(row.lines[line].number),
            None => row.lines.first().map(|line| line.number),
        };
        let lines =
            !matches!(&self.searched, Some(FindQuery::Lines(query)) if query.reading.null_data);
        Some((row, line.filter(|_| lines)))
    }

    fn update_buttons(&mut self) {
        let chosen = self.chosen();
        let go_to = chosen.is_some();
        let file = chosen.is_some_and(|(row, _)| !row.dir());
        self.dialog.enable_buttons(|button| match button {
            Button::GoTo => go_to,
            Button::View | Button::Edit => file,
            _ => true,
        });
    }

    /// The directory of the file at `path`, and its name.
    fn place(&self, path: &[u8]) -> (Location, Vec<u8>) {
        let (dir, name) = match path.iter().rposition(|&byte| byte == b'/') {
            Some(slash) => (&path[..slash], &path[slash + 1..]),
            None => (&[][..], path),
        };
        let location = dir
            .split(|&byte| byte == b'/')
            .filter(|name| !name.is_empty())
            .fold(self.root.clone(), |location, name| child(&location, name));
        (location, name.to_vec())
    }

    /// What `button` does to the row under the cursor: go to its file, or into a directory
    /// found by name, view it, or edit it.
    fn press(&self, button: Button) -> FindEvent {
        if !self.dialog.button_enabled(button) {
            return FindEvent::Pending;
        }
        let Some((row, line)) = self.chosen() else {
            return FindEvent::Pending;
        };
        let (location, name) = self.place(&row.path);
        match button {
            Button::GoTo if row.dir() => FindEvent::Open {
                location: child(&location, &name),
            },
            Button::GoTo => FindEvent::Go { location, name },
            Button::View => FindEvent::View {
                location,
                name,
                line,
            },
            Button::Edit => FindEvent::Edit {
                location,
                name,
                line,
            },
            _ => FindEvent::Closed,
        }
    }

    /// Keeps the exact match for Cancel if the viewer cannot open the next file.
    pub(crate) fn file_cursor(&self) -> Option<FindCursor> {
        let &(file, line) = self.visible.get(self.rows_cursor())?;
        Some((self.rows[file].path.clone(), line))
    }

    pub(crate) fn restore_cursor(&mut self, cursor: FindCursor) {
        self.cursor = Some(cursor);
        self.put_cursor();
    }

    /// Puts the cursor on the file found `count` files after the one of the row under it, or
    /// before it, of those the filter shows, passing over directories found by name, and views
    /// it from its first line that matched, as F3 on its row does: `] f` and `[ f` in the
    /// viewer. No further than the last file or the first; `None` from there.
    pub(crate) fn step_file(&mut self, forward: bool, count: usize) -> Option<FindEvent> {
        let &(file, _) = self.visible.get(self.rows_cursor())?;
        let files = (self.visible.iter())
            .filter(|&&(index, line)| line.is_none() && !self.rows[index].dir())
            .map(|&(index, _)| index);
        let to = if forward {
            files.filter(|&index| index > file).take(count).last()
        } else {
            let before: Vec<usize> = files.filter(|&index| index < file).collect();
            before.get(before.len().saturating_sub(count)).copied()
        }?;
        self.restore_cursor((self.rows[to].path.clone(), None));
        Some(self.press(Button::View))
    }

    /// Takes a key as a dialog does: the fields edit, Tab and the motions move the focus, and
    /// over the rows they move their cursor; Enter in a field or on Options goes to the rows
    /// while they show any. Elsewhere Enter presses Go to result, the default. Alt and a
    /// letter act on what has it. F3 and F4 view and edit the file of the row, and `R` searches
    /// again, as Refresh does; in the field of the text, the keys after Ctrl+s switch how it
    /// matches and whether case counts. `/` types in the filter of the rows, from a field in
    /// Normal mode too, whose Enter presses Go to result.
    pub(crate) fn handle(&mut self, typed: Typed, registers: &mut Registers) -> FindEvent {
        let before = self.settings();
        let (filter, cursor) = (self.filter(), self.rows_cursor());
        let event = match typed.resolved {
            Resolved::Action(Action::View) => return self.press(Button::View),
            Resolved::Action(Action::Edit) => return self.press(Button::Edit),
            Resolved::Action(Action::Reload) => return FindEvent::Search,
            _ => self.dialog.handle_typed(typed, registers),
        };
        self.follow(filter.as_ref(), Some(cursor));
        self.event(event, &before)
    }

    /// The fields of the mode chosen now, as its tab left them: how they match, and the globs
    /// and the Options box, which each tab keeps apart; and what its tab found. Whether that
    /// still answers the fields, which then need no search.
    fn follow_mode(&mut self, before: &Settings) -> bool {
        let mode = self.dialog.tab();
        if mode == before.0 {
            return false;
        }
        for index in [TEXT, FILES] {
            let left = self.dialog.search(index);
            self.dialog.set_search(index, self.other.inputs[index]);
            if let Some(left) = left {
                self.other.inputs[index] = left;
            }
        }
        self.dialog.swap_field(FILES, &mut self.other.files);
        self.dialog.swap_combo_box(OPTIONS, &mut self.other.options);
        self.swap_tabs()
    }

    /// Labels the fields of the tab that shows: the pattern, with the arguments that say how fd
    /// or ripgrep takes it, then the globs fd leaves out, or those of ripgrep's files, with the
    /// argument ripgrep takes them with.
    fn relabel(&mut self) {
        let labels = match self.query() {
            FindQuery::Names(query) => [pattern_label(query.pattern_flags()), fl!("find-exclude")],
            FindQuery::Lines(query) => [
                pattern_label(query.pattern_flags()),
                fl!("find-glob", flag = query.glob_flag()),
            ],
        };
        for (index, label) in labels.iter().enumerate() {
            self.dialog.set_label(index, label);
        }
    }

    /// Stops the search of the tab left and keeps what it found, and shows what the other found
    /// as it was left, its filter taking the keys if the one left took them and matching as it
    /// did. Whether that still answers the fields: its search ended, and asked for the same.
    fn swap_tabs(&mut self) -> bool {
        self.cancel.cancel();
        let other = &mut self.other;
        std::mem::swap(&mut self.generation, &mut other.generation);
        std::mem::swap(&mut self.shown, &mut other.shown);
        std::mem::swap(&mut self.rows, &mut other.rows);
        std::mem::swap(&mut self.current, &mut other.current);
        std::mem::swap(&mut self.state, &mut other.state);
        std::mem::swap(&mut self.cursor, &mut other.cursor);
        std::mem::swap(&mut self.wait, &mut other.wait);
        std::mem::swap(&mut self.searched, &mut other.searched);
        if let Some(picker) = self.dialog.picker_mut() {
            std::mem::swap(picker, &mut other.picker);
            picker.forget_rows();
            let left = &other.picker;
            picker.set_input(left.input());
            if picker.mode() != left.mode() {
                let to = match left.mode() {
                    Mode::Insert => Action::QuickSearch,
                    _ => Action::NormalMode,
                };
                picker.handle(Resolved::Action(to));
            }
        }
        self.put_cursor();
        !self.stale()
            && matches!(self.state, State::Over(_))
            && self.searched.as_ref() == Some(&self.query())
    }

    /// What `event` of the dialog does, its settings `before` it.
    fn event(&mut self, event: DialogEvent, before: &Settings) -> FindEvent {
        let kept = self.follow_mode(before);
        // A tab whose search ended takes no other, which would leave its empty rows.
        if kept {
            self.dialog.leave_empty_rows();
        }
        self.relabel();
        match event {
            // It has no items.
            DialogEvent::Pending | DialogEvent::Opened(_) if kept => FindEvent::Pending,
            DialogEvent::Pending | DialogEvent::Opened(_) => self.changed(before),
            DialogEvent::Cancelled | DialogEvent::Pressed(Button::Cancel) => FindEvent::Closed,
            // With the same fields too, as the files may have changed since.
            DialogEvent::Pressed(Button::Refresh) => FindEvent::Search,
            DialogEvent::Pressed(button) => self.press(button),
        }
    }

    /// The scroll bar of the rows at the last render, for the mouse.
    pub(crate) fn bar(&self) -> Option<Bar> {
        self.dialog.picker().and_then(Picker::bar)
    }

    /// Shows the rows from `top`, where the thumb of the scroll bar was dragged.
    pub(crate) fn scroll_to(&mut self, top: usize) {
        let cursor = self.rows_cursor();
        if let Some(picker) = self.dialog.picker_mut() {
            picker.scroll_to(top);
        }
        self.take_cursor(Some(cursor));
    }

    /// A step of the wheel, as `action` `count` times: it scrolls the rows, or moves the cursor
    /// of the open list of the Options box, as Up and Down do.
    pub(crate) fn wheel(&mut self, action: Action, count: usize) {
        if self.dialog.combo_box_open() {
            for _ in 0..count {
                let typed = Typed::from(Resolved::Action(action));
                self.dialog.handle_typed(typed, &mut Registers::default());
            }
            return;
        }
        let cursor = self.rows_cursor();
        if let Some(picker) = self.dialog.picker_mut() {
            picker.wheel(action, count);
        }
        self.take_cursor(Some(cursor));
    }

    /// Takes a press of the mouse, as a dialog does: a double click on a row goes to its file. A
    /// click on a row chooses it, the one under the cursor too, whose cursor then stays on it as
    /// more rows come before it.
    pub(crate) fn pointer(&mut self, pointer: Pointer) -> FindEvent {
        if pointer.press == Press::DoubleClick && self.clicked != Some(self.shown) {
            return FindEvent::Pending;
        }
        let before = self.settings();
        let row = (self.dialog.picker()).is_some_and(|picker| picker.row_at(pointer.at));
        self.clicked = (row && pointer.press == Press::Click).then_some(self.shown);
        let (filter, cursor) = (self.filter(), self.rows_cursor());
        let event = self.dialog.pointer(pointer);
        self.follow(filter.as_ref(), (!row).then_some(cursor));
        self.event(event, &before)
    }

    /// The callouts at the bottom of the rows once it ends: that it stopped at the limit, and what
    /// went wrong.
    fn notes(&self) -> Vec<(Callout, String)> {
        let State::Over(summary) = &self.state else {
            return Vec::new();
        };
        let mut notes = Vec::new();
        if summary.limit {
            notes.push((
                Callout::Warning,
                fl!("find-limit", count = self.max_results),
            ));
        }
        if summary.errors > 0 && !self.rows.is_empty() {
            let last = summary.last_error.clone().unwrap_or_default();
            let text = fl!(
                "find-errors",
                count = summary.errors,
                last = cells::sanitize(last.as_bytes())
            );
            notes.push((Callout::Error, text));
        }
        notes
    }

    /// What shows in place of the rows: that nothing was found, or why.
    fn message(&self) -> Option<(Callout, String)> {
        match &self.state {
            State::Failed(reason) => Some((
                Callout::Error,
                fl!("find-failed", reason = cells::sanitize_lines(reason)),
            )),
            // The skeleton stands in their place.
            State::Searching => None,
            _ if !self.rows.is_empty() => None,
            State::Over(FindSummary {
                last_error: Some(error),
                ..
            }) => Some((Callout::Error, cells::sanitize(error.as_bytes()))),
            State::Over(_) => Some((Callout::Info, fl!("find-none"))),
        }
    }

    /// How many the rows show, as they come: lines in files, files, or files and directories by
    /// name; zero, in the words of the fields, without rows. While the filter has text, how many
    /// of each it shows, `shown`, of all.
    fn count(&self, shown: &[Item]) -> String {
        let rows = &self.rows;
        let tally = |items: &[Item]| -> (usize, usize, usize) {
            let (mut lines, mut files, mut dirs) = (0, 0, 0);
            for &(file, line) in items {
                match line {
                    Some(_) => lines += 1,
                    None if rows[file].dir() => dirs += 1,
                    None => files += 1,
                }
            }
            (lines, files, dirs)
        };
        let (lines, files, dirs) = tally(&self.items());
        // Without rows, the fields say what it counts.
        let (names, no_lines) = match rows.first() {
            Some(first) => (first.entry.is_some(), lines == 0),
            None => (
                self.dialog.tab() == NAMES_MODE,
                self.dialog.text_of(TEXT).is_empty(),
            ),
        };
        // Without rows, nothing is filtered: "0 of 0" would say no more than 0.
        let filtered = !rows.is_empty()
            && (self.dialog.picker()).is_some_and(|picker| !picker.text().is_empty());
        if !filtered {
            return if names {
                fl!("find-count-entries", files = files, dirs = dirs)
            } else if no_lines {
                fl!("find-count-files", files = files)
            } else {
                fl!("find-count", lines = lines, files = files)
            };
        }
        let (lines_shown, files_shown, dirs_shown) = tally(shown);
        if names {
            fl!(
                "find-count-entries-filtered",
                files_shown = files_shown,
                files = files,
                dirs_shown = dirs_shown,
                dirs = dirs
            )
        } else if no_lines {
            fl!(
                "find-count-files-filtered",
                files_shown = files_shown,
                files = files
            )
        } else {
            fl!(
                "find-count-filtered",
                lines_shown = lines_shown,
                lines = lines,
                files_shown = files_shown,
                files = files
            )
        }
    }

    /// Where it searches, for the line over the rows `width` cells across: after the icon of a
    /// directory, as the panel's title has it, the path, which loses its start where it does not
    /// fit beside the blanks around it.
    fn root_label(&self, width: usize, colors: Colors, theme: &Theme) -> Line<'static> {
        let icon = format!("{} ", self.decor.directory());
        let room =
            (width.saturating_sub(2 + cells::width(&icon))).min(cells::width(&self.shown_root));
        let cut = (Align::Left, cells::Cut::Start);
        let styles = (colors.title, theme.truncated_dialog);
        let path = cells::fitted(&self.shown_root, room, cut, styles, theme.glyphs.marks);
        let mut spans = vec![Span::raw(icon)];
        spans.extend(path.spans);
        Line::from(spans).style(colors.title)
    }

    /// Draws the dialog centered over `area`, the panels, as tall as they are: the rows that its
    /// filter shows in its picker, scrolled to the cursor, under the filter while it shows and
    /// the line that says where it searches, with a skeleton crossed by the shine of `spin` until
    /// the first come, or in place of those of the last search once the wait for the next shows;
    /// at their bottom what kept it from finding all, in callouts; and how many they are on the
    /// line over the buttons, or that it searches while the skeleton stands for them, after an
    /// icon, in whose place the dots turn while it searches on. Its title stays still: what it
    /// waits for answers its fields.
    pub(crate) fn render(&mut self, frame: &mut Frame<'_>, area: Rect, theme: &Theme, spin: &Spin) {
        let shown = &self.visible;
        let colors = Colors::plain(theme);
        let outdated = self.stale();
        // The field, not `wait()`, which would hold all of `self` while the dialog draws.
        let wait = self.searching().then_some(&self.wait);
        let shine = wait.and_then(|wait| spin.shine(wait));
        let dots = wait.and_then(|wait| spin.wait_dots(wait));
        let veiled = outdated && dots.is_some();
        let width = self.dialog.text_width(area);
        let cut = (Align::Left, cells::Cut::End);
        let skeleton = if veiled {
            // As many lines as the rows it stands for took.
            Some(u16::try_from(shown.len()).unwrap_or(u16::MAX).max(1))
        } else {
            (self.rows.is_empty() && self.state == State::Searching).then_some(1)
        };
        // Zero would say it found nothing before it knows.
        let count = match skeleton {
            Some(_) => fl!("find-searching"),
            None => self.count(shown),
        };
        // The blanks around a label on the frame, and the icon with a blank after it.
        let room = width.saturating_sub(4).min(cells::width(&count));
        let styles = (colors.title, theme.truncated_dialog);
        let mut count = cells::fitted(&count, room, cut, styles, theme.glyphs.marks);
        // The dots in place of the icon, as in the title of a panel, so that the count stays
        // put. Not veiled, rows of a search before the last show no dots: their wait is young.
        let icon = match dots {
            Some(dots) => Span::styled(dots.to_string(), theme.busy_dialog),
            None => Span::raw(theme.glyphs.found.to_string()),
        };
        count.spans.splice(0..0, [icon, Span::raw(" ")]);
        let waiting = wait.map(|_| Waiting {
            skeleton,
            shine,
            // By name, or listing the files with no text, a row has nothing on the right.
            right_bar: self.dialog.tab() == TEXT_MODE && !self.dialog.text_of(TEXT).is_empty(),
        });
        let lines: Vec<MenuLine> = (0..shown.len()).map(MenuLine::Row).collect();
        let body = Body {
            lines: &lines,
            message: self.message(),
            callouts: if veiled { Vec::new() } else { self.notes() },
            buttons_label: Some(count.style(colors.title)),
            header_label: Some(self.root_label(width, colors, theme)),
            fill: true,
            waiting,
            ..Body::default()
        };
        let (rows, max_per_file) = (&self.rows, self.max_per_file);
        self.dialog
            .render_picker(frame, area, theme, body, &mut |drawn| {
                let Some(&(file, number)) = shown.get(drawn.index) else {
                    return Line::default();
                };
                let style = if drawn.selected {
                    colors.focused_style()
                } else {
                    colors.body_styles().0
                };
                let row = &rows[file];
                let width = drawn.width;
                let spans = match (number, &row.entry) {
                    (None, Some(entry)) => entry_spans(entry, width, style, theme),
                    (None, None) => file_spans(row, (width, max_per_file), style, theme),
                    (Some(number), _) => line_spans(row, number, width, style, theme),
                };
                Line::from(spans).style(style)
            });
    }
}

/// The label of the pattern, which names `flags`, the arguments its program takes it with.
fn pattern_label<'a>(flags: impl Iterator<Item = &'a str>) -> String {
    fl!("find-pattern", flags = flags.collect::<Vec<_>>().join(" "))
}

/// The same buttons in either mode, so a switch keeps the focus on an action still available.
fn buttons() -> Vec<Button> {
    vec![
        Button::GoTo,
        Button::View,
        Button::Edit,
        Button::Refresh,
        Button::Cancel,
    ]
}

/// The text of a line that matched, without the blanks it starts with, in parts that are a
/// match of `matches`, byte ranges in `text`, or not; as the viewer shows it, tabs going to
/// their stops across the parts.
fn parts(text: &[u8], matches: &[Range<usize>]) -> Vec<(String, bool)> {
    let start = text
        .iter()
        .position(|byte| !byte.is_ascii_whitespace())
        .unwrap_or(text.len());
    // Tabs go to the stops of the whole line, as in the viewer.
    let mut column = 0;
    cells::file_text(&text[..start], &mut column);
    parts_of(text, start, matches, |bytes| {
        cells::file_text(bytes, &mut column)
    })
}

/// `text` from byte `start` on, in parts that are a match of `matches`, byte ranges in `text`,
/// or not; each made terminal-safe by `show`, in their order.
fn parts_of(
    text: &[u8],
    start: usize,
    matches: &[Range<usize>],
    mut show: impl FnMut(&[u8]) -> String,
) -> Vec<(String, bool)> {
    let mut parts = Vec::new();
    let mut at = start;
    for range in matches {
        let (from, to) = (range.start.max(at), range.end.min(text.len()));
        if from >= to {
            continue;
        }
        if at < from {
            parts.push((show(&text[at..from]), false));
        }
        parts.push((show(&text[from..to]), true));
        at = to;
    }
    if at < text.len() {
        parts.push((show(&text[at..]), false));
    }
    parts
}

/// The row of a file or a directory found by name in `width` cells: its icon or marker, then
/// its path with what matched highlighted, losing its start where it is too long, as its name
/// is at the end.
fn entry_spans(entry: &EntryRow, width: usize, style: Style, theme: &Theme) -> Vec<Span<'static>> {
    let room = width.saturating_sub(2 + cells::width(&entry.prefix));
    let path = entry.parts.iter().map(|(part, matched)| {
        let style = if *matched {
            style.patch(theme.find_match)
        } else {
            style
        };
        Span::styled(part.clone(), style)
    });
    let mut spans = vec![
        Span::styled(" ", style),
        Span::styled(entry.prefix.clone(), style),
    ];
    let marks = theme.glyphs.marks;
    let fitted = cells::fit_spans_end(path.collect(), room, (style, theme.truncated_dialog), marks);
    spans.extend(fitted);
    spans.push(Span::styled(" ", style));
    spans
}

/// The row of a file in `width` cells: its path, cut in its middle where it is too long, and
/// how many of its lines matched at the right, with a mark once they are `max_per_file`, after
/// which the search takes no more of them.
fn file_spans(
    row: &FileRow,
    (width, max_per_file): (usize, usize),
    style: Style,
    theme: &Theme,
) -> Vec<Span<'static>> {
    let room = width.saturating_sub(2);
    let lines = row.lines.len();
    let count = match lines {
        0 => String::new(),
        _ if lines >= max_per_file => format!(" {}", fl!("find-file-count-more", count = lines)),
        _ => format!(" {}", integer(lines)),
    };
    let count_width = cells::width(&count);
    let mut spans = vec![Span::styled(" ", style)];
    spans.extend(cells::fit(
        &row.shown,
        room.saturating_sub(count_width),
        Align::Left,
        (style.add_modifier(Modifier::BOLD), theme.truncated_dialog),
        theme.glyphs.marks,
    ));
    spans.push(Span::styled(count, style.add_modifier(Modifier::DIM)));
    spans.push(Span::styled(" ", style));
    spans
}

/// `count` as the region writes numbers.
fn integer(count: impl TryInto<u64>) -> String {
    count.try_into().map_or_else(
        |_| String::new(),
        |count| noc_locale::current().integer(count),
    )
}

/// The row of line `index` of `row` in `width` cells: its number, right-aligned under those of
/// the file, then its text with the matches highlighted; a text too long to show whole starts
/// a little before its first match, if that would not show, and is cut at its end.
fn line_spans(
    row: &FileRow,
    index: usize,
    width: usize,
    style: Style,
    theme: &Theme,
) -> Vec<Span<'static>> {
    let line = &row.lines[index];
    let number_of = |line: &LineRow| integer(line.number);
    let digits = row
        .lines
        .iter()
        .map(|line| cells::width(&number_of(line)))
        .max()
        .unwrap_or(1);
    let number = number_of(line);
    let number = format!(
        "   {}{number}  ",
        " ".repeat(digits - cells::width(&number))
    );
    let room = width.saturating_sub(cells::width(&number) + 1);
    let marks = theme.glyphs.marks;
    let mut parts: Vec<(String, bool)> = line.parts.clone();
    let first_match_end: usize = parts
        .iter()
        .scan(0, |at, (text, matched)| {
            *at += cells::width(text);
            Some((*at, *matched))
        })
        .find(|(_, matched)| *matched)
        .map_or(0, |(end, _)| end);
    let mut text = Vec::new();
    if first_match_end > room {
        // Drop what comes before, but a few cells, and say so with the mark.
        let mut skip = first_match_end - room + BEFORE_MATCH.min(room / 2) + 1;
        while skip > 0 && !parts.is_empty() {
            let cells_of = cells::width(&parts[0].0);
            if cells_of <= skip {
                skip -= cells_of;
                parts.remove(0);
            } else {
                let (_, rest) = cells::split(&parts[0].0, skip);
                parts[0].0 = rest;
                skip = 0;
            }
        }
        text.push(Span::styled(
            marks.before,
            style.patch(theme.truncated_dialog),
        ));
    }
    text.extend(parts.into_iter().map(|(part, matched)| {
        if matched {
            Span::styled(part, style.patch(theme.find_match))
        } else {
            Span::styled(part, style)
        }
    }));
    let mut spans = vec![Span::styled(number, style.add_modifier(Modifier::DIM))];
    spans.extend(cells::fit_spans(
        text,
        room,
        (style, theme.truncated_dialog),
        marks,
    ));
    spans.push(Span::styled(" ", style));
    spans
}

#[cfg(test)]
#[expect(
    clippy::single_range_in_vec_init,
    reason = "matches are ranges; one is common"
)]
mod tests {
    use std::assert_matches;
    use std::time::Instant;

    use noc_config::SearchMode;
    use ratatui::Terminal;
    use ratatui::backend::TestBackend;
    use ratatui::layout::Position;

    use super::*;
    use crate::tui::glyphs::Glyphs;
    use crate::tui::keymap::Extra;
    use crate::tui::label::Label;
    use crate::tui::spinner;

    /// The text for ripgrep and for fd, the globs, and the filter as they open the first time,
    /// the texts and the filter in `mode`.
    fn opens(mode: SearchMode) -> (Input, Input, Input, Input) {
        (
            Input::new(Kind::TREE, mode),
            Input::new(Kind::PATTERN_FD, mode),
            Input::new(Kind::FILES, Way::Glob),
            Input::new(Kind::FOUND, mode),
        )
    }

    fn window() -> FindWindow {
        window_with(FindMode::Text, Decor::new(false))
    }

    fn window_with(find: FindMode, decor: Decor) -> FindWindow {
        flagged(find, FindFlags::new(true), decor)
    }

    fn flagged(find: FindMode, flags: FindFlags, decor: Decor) -> FindWindow {
        FindWindow::new(
            (Location::Local("/src/noc".into()), "~/src/noc".to_owned()),
            find,
            (50, 2),
            flags,
            opens(SearchMode::Fzf),
            decor,
        )
    }

    fn line(number: u64, text: &str, matches: &[Range<usize>]) -> Finding {
        Finding::Hit(Hit::Line {
            number,
            text: text.as_bytes().to_vec(),
            matches: matches.to_vec(),
        })
    }

    fn file(path: &str) -> Finding {
        Finding::Hit(Hit::File(path.as_bytes().to_vec()))
    }

    fn entry(path: &str, dir: bool, matches: &[Range<usize>]) -> Finding {
        Finding::Entry {
            path: path.as_bytes().to_vec(),
            dir,
            matches: matches.to_vec(),
        }
    }

    fn hits() -> Vec<Finding> {
        vec![
            file("crates/noc/src/tui/app.rs"),
            line(
                2599,
                "    fn handle(&mut self, input: Resolved) {",
                &[7..13],
            ),
            line(3700, "    fn handle_find(&mut self) {", &[7..13]),
            file("Cargo.toml"),
            line(4, "handle = 1", &[0..6]),
        ]
    }

    fn press(window: &mut FindWindow, action: Action) -> FindEvent {
        let typed = Typed::from(Resolved::Action(action));
        window.handle(typed, &mut Registers::default())
    }

    fn enabled(window: &FindWindow) -> Vec<Button> {
        buttons()
            .into_iter()
            .filter(|&button| window.dialog.button_enabled(button))
            .collect()
    }

    fn typed(window: &mut FindWindow, text: &str) {
        for c in text.chars() {
            let typed = Typed::from(Resolved::Insert(c));
            let event = window.handle(typed, &mut Registers::default());
            assert_eq!(event, FindEvent::Search);
        }
    }

    /// Tab from the text to the rows: past the files and the Options box.
    fn to_rows(window: &mut FindWindow) {
        for _ in 0..3 {
            press(window, Action::NextField);
        }
        assert_eq!(window.context(), Context::Find);
    }

    /// Whether the Options box has the focus: Space opens its list, which Esc closes.
    fn on_options(window: &mut FindWindow) -> bool {
        press(window, Action::Toggle);
        let open = window.context() == Context::ComboBox;
        if open {
            assert_eq!(press(window, Action::Cancel), FindEvent::Pending);
        }
        open
    }

    fn draw(window: &mut FindWindow, width: u16) -> String {
        let mut terminal = Terminal::new(TestBackend::new(width, 24)).unwrap();
        // Drawn again once what it waits for shows, with a still spinner.
        let start = Instant::now();
        for at in [start, start + spinner::DELAY] {
            let spin = Spin::new(at, start, false, Glyphs::PLAIN.dots);
            terminal
                .draw(|frame| window.render(frame, frame.area(), &Theme::terminal(), &spin))
                .unwrap();
        }
        terminal.backend().to_string()
    }

    /// Where `text` starts, as `window` draws it 80 cells across, if it shows.
    fn text_at(window: &mut FindWindow, text: &str) -> Option<Position> {
        let screen = draw(window, 80);
        screen.lines().enumerate().find_map(|(y, line)| {
            let at = line.find(text)?;
            // The test backend quotes each line.
            let x = line[..at].chars().count() - 1;
            Some(Position::new(
                u16::try_from(x).ok()?,
                u16::try_from(y).ok()?,
            ))
        })
    }

    /// Where `glyph` ends the field of the text, as `window` draws it, if it does.
    fn glyph_at(window: &mut FindWindow, glyph: &str) -> Option<Position> {
        let at = text_at(window, &format!(" {glyph}  ║"))?;
        Some(Position::new(at.x + 1, at.y))
    }

    #[test]
    fn the_search_mode_says_how_the_text_matches_and_ctrl_s_switches_it() {
        let mut window = window();
        let glyphs = Glyphs::of(window.decor.icons()).search_modes;
        assert!(
            window.query().lines().regex,
            "fzf has no meaning here: regex"
        );
        assert!(draw(&mut window, 80).contains("Pattern (--smart-case):"));
        assert!(
            glyph_at(&mut window, glyphs.regex).is_some(),
            "at the end of its field"
        );
        assert_eq!(press(&mut window, Action::SearchMode), FindEvent::Search);
        assert!(!window.query().lines().regex);
        assert!(glyph_at(&mut window, glyphs.plain).is_some());
        press(&mut window, Action::SearchMode);
        assert!(window.query().lines().regex, "and back");
        // In the other field, it does nothing: the field with the focus switches alone.
        press(&mut window, Action::Down);
        assert_ne!(press(&mut window, Action::SearchMode), FindEvent::Search);
        assert!(window.query().lines().regex);
        // A click on the glyph switches it, from anywhere, and gives the text the focus.
        let at = glyph_at(&mut window, glyphs.regex).unwrap();
        let click = Pointer {
            press: Press::Click,
            at,
        };
        assert_eq!(window.pointer(click), FindEvent::Search);
        assert!(!window.query().lines().regex);
        assert_eq!(window.search_focused(), Some(Kind::TREE));
        // The glyph of the case, before it, switches the case.
        let way = glyph_at(&mut window, glyphs.plain).unwrap();
        let click = Pointer {
            press: Press::Click,
            at: Position::new(way.x - 3, way.y),
        };
        assert_eq!(window.pointer(click), FindEvent::Search);
        assert_eq!(window.query().lines().case, Case::Ignore);
        assert!(!window.query().lines().regex, "the way stays");
        let plain = FindWindow::new(
            (Location::Local("/src/noc".into()), "~/src/noc".to_owned()),
            FindMode::Text,
            (50, 2),
            FindFlags::new(true),
            opens(SearchMode::Plain),
            Decor::new(false),
        );
        assert!(!plain.query().lines().regex);
        assert!(
            !draw(&mut window, 80).contains("Regular expression"),
            "no check box"
        );
    }

    #[test]
    fn the_globs_keep_their_case_as_ripgrep_takes_them_and_fd_tells_case_apart() {
        let mut window = window();
        let glob = Glyphs::of(window.decor.icons()).search_modes.glob;
        let at = glyph_at(&mut window, glob).expect("the glyph of globs ends Glob");
        let click = |at| Pointer {
            press: Press::Click,
            at,
        };
        let case = Position::new(at.x - 3, at.y);
        assert_eq!(window.pointer(click(at)), FindEvent::Pending, "one way");
        assert_eq!(window.pointer(click(case)), FindEvent::Search);
        assert_eq!(window.query().lines().globs_case, Case::Ignore);
        assert_eq!(window.search_focused(), Some(Kind::FILES));
        // By name, fd tells case apart in the globs, which have no other case there.
        let hotkey = |window: &mut FindWindow, c| {
            window.handle(Typed::from(Resolved::Hotkey(c)), &mut Registers::default())
        };
        hotkey(&mut window, '1');
        assert_eq!(window.search_focused(), Some(Kind::FILES_FD));
        assert_eq!(press(&mut window, Action::CaseIgnore), FindEvent::Pending);
        assert_eq!(window.pointer(click(case)), FindEvent::Pending);
        assert_eq!(
            window.files_input().case(),
            Case::Ignore,
            "ripgrep's is kept"
        );
        hotkey(&mut window, '2');
        assert_eq!(window.query().lines().globs_case, Case::Ignore, "and back");
    }

    #[test]
    fn by_name_the_fields_are_fds_and_each_tab_keeps_its_globs() {
        let mut window = window();
        let hotkey = |window: &mut FindWindow, c| {
            window.handle(Typed::from(Resolved::Hotkey(c)), &mut Registers::default())
        };
        typed(&mut window, "main");
        press(&mut window, Action::Down);
        typed(&mut window, "*.rs");
        assert_eq!(hotkey(&mut window, '1'), FindEvent::Search);
        let screen = draw(&mut window, 80);
        assert!(
            screen.contains("Pattern (--regex):")
                && screen.contains("║ Exclude glob (--exclude): "),
            "{screen}"
        );
        assert!(!screen.contains("Glob"), "{screen}");
        assert!(screen.contains("║ separated by spaces "), "{screen}");
        assert_eq!(window.dialog.text_of(FILES), "", "globs of its own");
        assert_eq!(window.mode(), Mode::Insert, "typing still");
        typed(&mut window, "target  !x");
        let names = |window: &FindWindow| match window.query() {
            FindQuery::Names(query) => query,
            FindQuery::Lines(query) => panic!("expected names, got {query:?}"),
        };
        assert_eq!(names(&window).pattern, "main", "the same text");
        assert_eq!(names(&window).exclude, ["target", "!x"]);
        // Ctrl+s g takes the pattern as a glob, which ripgrep has not.
        hotkey(&mut window, 'p');
        assert_eq!(press(&mut window, Action::SearchGlob), FindEvent::Search);
        assert_eq!(names(&window).syntax, fd::Syntax::Glob);
        assert_eq!(window.text_input().way(), Way::Regex, "ripgrep's way stays");
        // Back to the text: its globs, and its way.
        assert_eq!(hotkey(&mut window, '2'), FindEvent::Search);
        let query = window.query();
        let query = query.lines();
        assert_eq!((query.pattern.as_str(), query.regex), ("main", true));
        assert_eq!(query.globs, ["*.rs"]);
        let screen = draw(&mut window, 80);
        assert!(screen.contains("║ Glob (--iglob): "), "{screen}");
        assert!(!screen.contains("separated by spaces"), "{screen}");
        assert_eq!(window.pattern_input().way(), Way::Glob, "fd's is kept");
        hotkey(&mut window, '1');
        assert_eq!(window.dialog.text_of(FILES), "target  !x", "and its globs");
    }

    #[test]
    fn the_labels_say_the_arguments_fd_and_ripgrep_take_the_fields_with() {
        let mut window = window_with(FindMode::Names, Decor::new(false));
        let shows = |window: &mut FindWindow, label: &str| {
            let screen = draw(window, 80);
            assert!(screen.contains(&format!("║ {label} ")), "{label}: {screen}");
        };
        shows(&mut window, "Pattern (--regex):");
        assert_eq!(press(&mut window, Action::SearchGlob), FindEvent::Search);
        assert_eq!(press(&mut window, Action::CaseIgnore), FindEvent::Search);
        shows(&mut window, "Pattern (--glob --ignore-case):");
        press(&mut window, Action::SearchPlain);
        press(&mut window, Action::CaseMatch);
        shows(&mut window, "Pattern (--fixed-strings --case-sensitive):");
        let hotkey = |window: &mut FindWindow, c| {
            window.handle(Typed::from(Resolved::Hotkey(c)), &mut Registers::default())
        };
        hotkey(&mut window, '2');
        shows(&mut window, "Pattern (--smart-case):");
        shows(&mut window, "Glob (--iglob):");
        press(&mut window, Action::CaseMatch);
        shows(&mut window, "Pattern (--case-sensitive):");
        // A capital letter in one glob tells case apart in all, with smart case.
        hotkey(&mut window, 'l');
        typed(&mut window, "*.rs ");
        shows(&mut window, "Glob (--iglob):");
        window.paste("!Target", &mut Registers::default());
        shows(&mut window, "Glob (--glob):");
        press(&mut window, Action::CaseIgnore);
        shows(&mut window, "Glob (--iglob):");
        hotkey(&mut window, '1');
        shows(&mut window, "Pattern (--fixed-strings --case-sensitive):");
        hotkey(&mut window, 'p');
        press(&mut window, Action::SearchRegex);
        press(&mut window, Action::CaseSmart);
        shows(&mut window, "Pattern (--regex):");
    }

    #[test]
    fn the_options_box_checks_the_arguments_of_each_tab_and_searches_once_it_closes() {
        let mut window = window_with(FindMode::Names, Decor::new(false));
        let names = |window: &FindWindow| match window.query() {
            FindQuery::Names(query) => query,
            FindQuery::Lines(query) => panic!("expected a search by name, got {query:?}"),
        };
        let hotkey = |window: &mut FindWindow, c| {
            window.handle(Typed::from(Resolved::Hotkey(c)), &mut Registers::default())
        };
        assert!(names(&window).walk.hidden, "as the panels show them");
        // Alt+O opens its list, which takes the keys; Alt and a letter there, and Space on the
        // row under the cursor, check an item or take its check, and search not yet.
        assert_eq!(hotkey(&mut window, 'o'), FindEvent::Pending);
        assert_eq!(
            (window.mode(), window.context()),
            (Mode::Normal, Context::ComboBox)
        );
        assert_eq!(hotkey(&mut window, 'l'), FindEvent::Pending);
        assert_eq!(press(&mut window, Action::Toggle), FindEvent::Pending);
        let query = names(&window);
        assert!(query.walk.hidden && !query.walk.follow, "not yet");
        assert_eq!(press(&mut window, Action::Confirm), FindEvent::Search);
        let query = names(&window);
        assert!(!query.walk.hidden && query.walk.follow);
        assert!(draw(&mut window, 80).contains("║ [--follow "));
        // Esc leaves the marks as they were, with no search.
        press(&mut window, Action::Toggle);
        assert_eq!(hotkey(&mut window, 'p'), FindEvent::Pending);
        assert_eq!(press(&mut window, Action::Cancel), FindEvent::Pending);
        assert!(!names(&window).full_path);
        // ripgrep's tab has its own.
        assert_eq!(hotkey(&mut window, '2'), FindEvent::Search);
        let walk = window.query().lines().walk;
        assert!(walk.hidden && !walk.follow, "its own");
        assert!(draw(&mut window, 80).contains("║ [--hidden "));
        let mut flags = FindFlags::new(true);
        flags.0[NAMES_MODE] = vec![false, false, true, false, false];
        assert_eq!(window.flags(), flags);
        hotkey(&mut window, '1');
        assert!(names(&window).walk.follow, "kept");
        assert_eq!(window.flags(), flags);
    }

    #[test]
    fn each_item_of_the_options_box_is_the_argument_it_adds() {
        let args = |find, flags| {
            let mut window = flagged(find, flags, Decor::new(false));
            // With text, as ripgrep takes those of how it reads files only to search lines.
            typed(&mut window, "x");
            match window.query() {
                FindQuery::Names(query) => query.args(),
                FindQuery::Lines(query) => query.args(),
            }
        };
        for (mode, find) in [(NAMES_MODE, FindMode::Names), (TEXT_MODE, FindMode::Text)] {
            let none = args(find, FindFlags::new(false));
            for (index, flag) in FLAGS[mode].iter().enumerate() {
                let mut flags = FindFlags::new(false);
                flags.0[mode][index] = true;
                let with = args(find, flags);
                let added: Vec<_> = with.iter().filter(|arg| !none.contains(arg)).collect();
                let label = Label::parse(&flag.label()).text;
                assert_eq!(added, [&std::ffi::OsString::from(label)], "{flag:?}");
            }
        }
        let mut window = flagged(FindMode::Text, FindFlags::new(false), Decor::new(false));
        assert!(draw(&mut window, 80).contains("║ [none "));
        for (mode, flags) in FLAGS.iter().enumerate() {
            let mut letters = options(mode, &vec![false; flags.len()]).letters();
            letters.sort_unstable();
            letters.dedup();
            assert_eq!(letters.len(), flags.len(), "a letter each: {letters:?}");
        }
    }

    #[test]
    fn alt_and_the_numbers_choose_the_mode_and_the_letters_reach_the_fields() {
        let mut window = window();
        assert_eq!(window.dialog.letters(), ['1', '2', 'p', 'l', 'o', 'r']);
        let hotkey = |window: &mut FindWindow, c| {
            window.handle(Typed::from(Resolved::Hotkey(c)), &mut Registers::default())
        };
        typed(&mut window, "fn");
        assert_eq!(hotkey(&mut window, 'l'), FindEvent::Pending);
        assert_eq!(
            (window.mode(), window.context()),
            (Mode::Insert, Context::FindInput)
        );
        typed(&mut window, "*.rs");
        assert_eq!(window.query().lines().globs, ["*.rs"]);
        // The number of a tab of the title shows it, the focus staying in the field, typing.
        assert_eq!(
            hotkey(&mut window, '1'),
            FindEvent::Search,
            "the other mode"
        );
        assert_matches!(window.query(), FindQuery::Names(_));
        assert_eq!(
            (window.mode(), window.search_focused()),
            (Mode::Insert, Some(Kind::FILES_FD))
        );
        assert_eq!(
            hotkey(&mut window, '1'),
            FindEvent::Pending,
            "the tab that shows"
        );
        assert_eq!(
            window.dialog.letters(),
            ['1', '2', 'p', 'x', 'o', 'r'],
            "the fields of fd, the same buttons"
        );
        assert_eq!(hotkey(&mut window, 'l'), FindEvent::Pending, "no Glob");
        for letter in ['g', 'v', 'e'] {
            assert_eq!(hotkey(&mut window, letter), FindEvent::Pending);
        }
        // Alt+r searches again while typing, the focus staying in the field.
        assert_eq!(hotkey(&mut window, 'r'), FindEvent::Search);
        assert_eq!(
            (window.mode(), window.search_focused()),
            (Mode::Insert, Some(Kind::FILES_FD))
        );
        hotkey(&mut window, 'p');
        assert_eq!(window.context(), Context::FindInput);
        typed(&mut window, "!");
        let FindQuery::Names(query) = window.query() else {
            panic!("expected names");
        };
        assert_eq!(query.pattern, "fn!", "typed in the text, at its end");
    }

    #[test]
    fn the_fields_and_the_case_of_the_text_make_the_query_as_in_a_dialog() {
        let mut window = window();
        assert_eq!(
            (window.mode(), window.context()),
            (Mode::Insert, Context::FindInput)
        );
        typed(&mut window, "fn x");
        assert_eq!(press(&mut window, Action::SearchMode), FindEvent::Search);
        // Down goes to the next field, as in every dialog.
        press(&mut window, Action::Down);
        typed(&mut window, "*.rs  !target");
        assert_eq!(press(&mut window, Action::Backspace), FindEvent::Search);
        let query = window.query();
        let query = query.lines();
        assert_eq!(query.pattern, "fn x");
        assert_eq!(query.globs, ["*.rs", "!targe"]);
        assert!(!query.regex && query.case == Case::Smart && query.walk.hidden);
        assert_eq!(query.globs_case, Case::Smart);
        assert_eq!(query.max_per_file, 2);
        // The globs have a case of their own, which the text keeps apart.
        assert_eq!(press(&mut window, Action::CaseMatch), FindEvent::Search);
        assert_eq!(
            (
                window.query().lines().globs_case,
                window.query().lines().case
            ),
            (Case::Match, Case::Smart)
        );
        assert_eq!(
            press(&mut window, Action::SearchMode),
            FindEvent::Pending,
            "one way"
        );
        press(&mut window, Action::Up);
        assert_eq!(press(&mut window, Action::CaseMatch), FindEvent::Search);
        assert_eq!(window.query().lines().case, Case::Match);
        assert_eq!(press(&mut window, Action::CaseMode), FindEvent::Search);
        assert_eq!(window.query().lines().case, Case::Smart, "round");
        press(&mut window, Action::NormalMode);
        press(&mut window, Action::Down);
        press(&mut window, Action::Up);
        assert_eq!(window.mode(), Mode::Normal, "a motion keeps Normal mode");
        press(&mut window, Action::Append);
        typed(&mut window, "y");
        assert_eq!(window.query().lines().pattern, "fn xy");
        // Esc leaves Insert mode in the field, and again closes the dialog.
        press(&mut window, Action::NormalMode);
        assert_eq!(
            (window.mode(), window.context()),
            (Mode::Normal, Context::FindInput)
        );
        assert_eq!(press(&mut window, Action::Cancel), FindEvent::Closed);
    }

    #[test]
    fn files_come_in_path_order_with_their_lines_and_keys_act_on_the_row() {
        let mut window = window();
        window.restart(3, CancellationToken::new(), Duration::ZERO);
        window.found(3, hits());
        window.found(2, vec![file("stale.rs")]);
        assert_eq!(window.rows.len(), 2, "an earlier search's are dropped");
        assert_eq!(window.rows[0].path, b"Cargo.toml");
        // The first row is Cargo.toml; F3 views it at its first line, from the field too.
        assert_eq!(
            press(&mut window, Action::View),
            FindEvent::View {
                location: Location::Local("/src/noc".into()),
                name: b"Cargo.toml".to_vec(),
                line: Some(4)
            }
        );
        // Enter in the field goes to the rows, as mc's Find File shows what it found; Down there
        // moves their cursor, and Enter presses Go to result.
        assert_eq!(press(&mut window, Action::Confirm), FindEvent::Pending);
        assert_eq!(
            (window.mode(), window.context()),
            (Mode::Normal, Context::Find)
        );
        for _ in 0..3 {
            press(&mut window, Action::Down);
        }
        assert_eq!(
            press(&mut window, Action::Edit),
            FindEvent::Edit {
                location: Location::Local("/src/noc/crates/noc/src/tui".into()),
                name: b"app.rs".to_vec(),
                line: Some(2599)
            }
        );
        // A file that comes in before the cursor leaves it on its row.
        window.found(3, vec![file("README.md")]);
        assert_eq!(
            press(&mut window, Action::Confirm),
            FindEvent::Go {
                location: Location::Local("/src/noc/crates/noc/src/tui".into()),
                name: b"app.rs".to_vec()
            }
        );
        // The next search keeps the rows until it finds something, which take no keys.
        window.restart(4, CancellationToken::new(), Duration::ZERO);
        assert_eq!(window.rows.len(), 3);
        assert_eq!(press(&mut window, Action::Confirm), FindEvent::Pending);
        window.finished(4, Ok(FindSummary::default()));
        assert!(window.rows.is_empty() && window.wait().is_none());
        // Rows that show none leave the focus to the text, typing, where Enter finds no row.
        assert_eq!(
            (window.mode(), window.context()),
            (Mode::Insert, Context::FindInput)
        );
        assert_eq!(press(&mut window, Action::Confirm), FindEvent::Pending);
        // Shift+Tab goes round to the buttons, where Refresh searches again, with no rows too,
        // and Cancel closes.
        press(&mut window, Action::PrevField);
        press(&mut window, Action::Left);
        assert_eq!(press(&mut window, Action::Confirm), FindEvent::Search);
        press(&mut window, Action::Right);
        assert_eq!(press(&mut window, Action::Confirm), FindEvent::Closed);
    }

    /// Types `text` in the filter of the rows, which searches nothing again.
    fn filtered(window: &mut FindWindow, text: &str) {
        for c in text.chars() {
            let typed = Typed::from(Resolved::Insert(c));
            let event = window.handle(typed, &mut Registers::default());
            assert_eq!(event, FindEvent::Pending);
        }
    }

    /// The rows the filter shows: the path of each, and the number of its line.
    fn shown(window: &FindWindow) -> Vec<(String, Option<u64>)> {
        (window.visible.iter())
            .map(|&(file, line)| {
                let row = &window.rows[file];
                let path = String::from_utf8_lossy(&row.path).into_owned();
                (path, line.map(|line| row.lines[line].number))
            })
            .collect()
    }

    #[test]
    fn result_buttons_require_a_visible_row_of_the_current_search() {
        let mut window = window();
        let empty = [Button::Refresh, Button::Cancel];
        assert_eq!(enabled(&window), empty);
        window.restart(1, CancellationToken::new(), Duration::ZERO);
        window.found(1, vec![file("a.rs")]);
        assert_eq!(enabled(&window), buttons(), "before the search ends");
        assert_eq!(
            window.dialog.letters(),
            ['1', '2', 'p', 'l', 'o', 'g', 'v', 'e', 'r']
        );
        press(&mut window, Action::QuickSearch);
        filtered(&mut window, "az");
        assert_eq!(enabled(&window), empty);
        assert_eq!(press(&mut window, Action::Confirm), FindEvent::Pending);
        window.found(1, vec![file("az.rs")]);
        assert_eq!(enabled(&window), buttons());
        let at = text_at(&mut window, "Go to result").unwrap();
        window.restart(2, CancellationToken::new(), Duration::from_secs(1));
        window.found(1, vec![file("az-old.rs")]);
        assert_eq!(enabled(&window), empty, "the old rows still show");
        let click = Pointer {
            press: Press::Click,
            at,
        };
        assert_eq!(window.pointer(click), FindEvent::Pending);
        for key in [Action::View, Action::Edit, Action::Confirm, Action::Toggle] {
            assert_eq!(press(&mut window, key), FindEvent::Pending);
        }
        window.found(2, vec![file("other.rs")]);
        assert_eq!(enabled(&window), empty, "still filtered");
        press(&mut window, Action::DeleteToStart);
        assert_eq!(enabled(&window), buttons());
        assert_matches!(press(&mut window, Action::Confirm), FindEvent::Go { .. });
    }

    #[test]
    fn slash_filters_what_it_found_keeping_a_line_with_its_file_as_the_help_does() {
        let mut window = window();
        window.restart(1, CancellationToken::new(), Duration::ZERO);
        window.found(1, hits());
        window.finished(1, Ok(FindSummary::default()));
        assert!(!draw(&mut window, 70).contains("║ > "), "folded");
        to_rows(&mut window);
        assert_eq!(press(&mut window, Action::QuickSearch), FindEvent::Pending);
        assert_eq!(
            (window.mode(), window.context()),
            (Mode::Insert, Context::Find)
        );
        assert_eq!(window.search_focused(), Some(Kind::FOUND));
        filtered(&mut window, "find");
        let app = || "crates/noc/src/tui/app.rs".to_owned();
        assert_eq!(shown(&window), [(app(), None), (app(), Some(3700))]);
        let screen = draw(&mut window, 70);
        let lines: Vec<&str> = screen.lines().collect();
        let filter = lines.iter().position(|line| line.contains("║ > find"));
        let filter = filter.unwrap_or_else(|| panic!("{screen}"));
        assert!(
            lines[filter - 1].contains("╟────"),
            "apart from the files: {screen}"
        );
        assert!(
            lines[filter + 1].contains("─ / ~/src/noc ─"),
            "under it: {screen}"
        );
        assert!(
            screen.contains("# 1 of 3 lines in 1 of 2 files ─"),
            "{screen}"
        );
        // A path that matches keeps every line of its file; the cursor goes to the first row.
        press(&mut window, Action::DeleteToStart);
        filtered(&mut window, "toml");
        let cargo = || "Cargo.toml".to_owned();
        assert_eq!(shown(&window), [(cargo(), None), (cargo(), Some(4))]);
        press(&mut window, Action::Down);
        let root = || Location::Local("/src/noc".into());
        assert_eq!(
            press(&mut window, Action::View),
            FindEvent::View {
                location: root(),
                name: b"Cargo.toml".to_vec(),
                line: Some(4)
            }
        );
        assert_eq!(
            press(&mut window, Action::Confirm),
            FindEvent::Go {
                location: root(),
                name: b"Cargo.toml".to_vec()
            },
            "Enter in the filter goes to the row"
        );
        // Esc keeps the filter while it has text; with none, it folds.
        press(&mut window, Action::NormalMode);
        assert_eq!(window.mode(), Mode::Normal);
        assert!(draw(&mut window, 70).contains("║ > toml"));
        press(&mut window, Action::QuickSearch);
        filtered(&mut window, "zz");
        assert!(draw(&mut window, 70).contains("Nothing matches"));
        press(&mut window, Action::DeleteToStart);
        assert_eq!(shown(&window).len(), 5);
        press(&mut window, Action::NormalMode);
        let screen = draw(&mut window, 70);
        assert!(
            !screen.contains("║ > ") && screen.contains("# 3 lines in 2 files ─"),
            "{screen}"
        );
    }

    #[test]
    fn what_comes_later_is_filtered_too_and_bracket_f_goes_through_the_files_shown() {
        let mut window = window();
        window.restart(1, CancellationToken::new(), Duration::ZERO);
        window.found(1, hits());
        to_rows(&mut window);
        press(&mut window, Action::QuickSearch);
        filtered(&mut window, "find");
        press(&mut window, Action::Down);
        // Rows that come in before the cursor, shown or hidden, leave it on its row.
        let later = vec![
            file("a/find.rs"),
            line(1, "nothing", &[0..7]),
            file("find.md"),
            line(9, "nothing", &[0..7]),
            file("z.rs"),
            line(1, "nothing", &[0..7]),
        ];
        window.found(1, later);
        let (rs, app, md) = ("a/find.rs", "crates/noc/src/tui/app.rs", "find.md");
        let rows = [
            (rs, None),
            (rs, Some(1)),
            (app, None),
            (app, Some(3700)),
            (md, None),
            (md, Some(9)),
        ];
        let rows = rows.map(|(path, line)| (path.to_owned(), line));
        assert_eq!(shown(&window), rows);
        assert_eq!(
            press(&mut window, Action::View),
            FindEvent::View {
                location: Location::Local("/src/noc/crates/noc/src/tui".into()),
                name: b"app.rs".to_vec(),
                line: Some(3700)
            }
        );
        // ] f and [ f in the viewer pass over Cargo.toml, which the filter hides.
        assert_matches!(
            window.step_file(true, 1),
            Some(FindEvent::View { name, line: Some(9), .. }) if name == b"find.md"
        );
        assert_matches!(
            window.step_file(false, 2),
            Some(FindEvent::View { name, .. }) if name == b"find.rs"
        );
        assert_eq!(window.step_file(false, 1), None, "the first it shows");
    }

    #[test]
    fn a_double_click_takes_its_row_though_the_filter_folds_under_it() {
        let mut window = window();
        window.restart(1, CancellationToken::new(), Duration::ZERO);
        window.found(1, hits());
        to_rows(&mut window);
        // Clicks twice on `text`, with `later` coming between, as the search goes on.
        let twice = |window: &mut FindWindow, text: &str, later: Vec<Finding>| {
            press(window, Action::QuickSearch);
            let at = text_at(window, text).unwrap();
            let click = |press| Pointer { press, at };
            assert_eq!(window.pointer(click(Press::Click)), FindEvent::Pending);
            window.found(1, later);
            // The filter, with no text, folds as the click takes the keys to the rows.
            assert!(!draw(window, 80).contains("║ > "));
            window.pointer(click(Press::DoubleClick))
        };
        let cargo = || FindEvent::Go {
            location: Location::Local("/src/noc".into()),
            name: b"Cargo.toml".to_vec(),
        };
        // The row under the second click is the file after it.
        assert_eq!(twice(&mut window, "handle = 1", Vec::new()), cargo());
        // The last row: none is under it.
        assert_eq!(
            twice(&mut window, "handle_find", Vec::new()),
            FindEvent::Go {
                location: Location::Local("/src/noc/crates/noc/src/tui".into()),
                name: b"app.rs".to_vec()
            }
        );
        // Rows that come before it in between leave its row under the cursor.
        let before = vec![file("A.md"), line(1, "nothing", &[0..7])];
        assert_eq!(twice(&mut window, "handle = 1", before), cargo());
        assert_eq!(shown(&window)[0], ("A.md".to_owned(), None));
    }

    #[test]
    fn a_double_click_cannot_open_a_result_of_a_different_search() {
        for label in ["Cargo.toml", "handle_find"] {
            let mut window = window();
            window.restart(1, CancellationToken::new(), Duration::ZERO);
            window.found(1, hits());
            let at = text_at(&mut window, label).unwrap();
            let click = |press| Pointer { press, at };
            window.restart(2, CancellationToken::new(), Duration::from_secs(1));
            assert_eq!(window.pointer(click(Press::Click)), FindEvent::Pending);
            window.found(2, vec![file("z.rs")]);
            draw(&mut window, 80);
            assert_eq!(
                window.pointer(click(Press::DoubleClick)),
                FindEvent::Pending
            );
        }
    }

    #[test]
    fn a_click_before_the_new_results_are_drawn_cannot_start_a_double_click() {
        let mut window = window();
        window.restart(1, CancellationToken::new(), Duration::ZERO);
        window.found(1, vec![file("old.rs")]);
        let at = text_at(&mut window, "old.rs").unwrap();
        let click = |press| Pointer { press, at };
        window.restart(2, CancellationToken::new(), Duration::ZERO);
        window.found(2, vec![file("new.rs")]);
        assert_eq!(window.pointer(click(Press::Click)), FindEvent::Pending);
        assert_eq!(text_at(&mut window, "new.rs"), Some(at));
        assert_eq!(
            window.pointer(click(Press::DoubleClick)),
            FindEvent::Pending
        );
    }

    #[test]
    fn a_click_on_the_row_under_the_cursor_keeps_it_there_as_rows_come_before_it() {
        let mut window = window();
        window.restart(1, CancellationToken::new(), Duration::ZERO);
        window.found(1, hits());
        to_rows(&mut window);
        // On the first row, where the cursor has stayed since the search started.
        let at = text_at(&mut window, "Cargo.toml").unwrap();
        let click = |press| Pointer { press, at };
        assert_eq!(window.pointer(click(Press::Click)), FindEvent::Pending);
        window.found(1, vec![file("A.md"), line(1, "nothing", &[0..7])]);
        draw(&mut window, 80);
        assert_eq!(
            window.pointer(click(Press::DoubleClick)),
            FindEvent::Go {
                location: Location::Local("/src/noc".into()),
                name: b"Cargo.toml".to_vec()
            }
        );
    }

    #[test]
    fn tab_goes_past_the_rows_while_they_show_none() {
        let mut window = window();
        for _ in 0..3 {
            press(&mut window, Action::NextField);
        }
        assert_eq!(press(&mut window, Action::Confirm), FindEvent::Search);
        window.restart(1, CancellationToken::new(), Duration::ZERO);
        window.found(1, hits());
        // From Refresh, past Edit, View and Go to result to the rows that came since.
        for _ in 0..4 {
            press(&mut window, Action::PrevField);
        }
        assert_eq!(
            (window.mode(), window.context()),
            (Mode::Normal, Context::Find)
        );
        press(&mut window, Action::PrevField);
        assert!(on_options(&mut window), "past the filter, folded");
        press(&mut window, Action::PrevField);
        assert_eq!(
            (window.mode(), window.context()),
            (Mode::Insert, Context::FindInput),
            "the files"
        );
    }

    #[test]
    fn a_result_button_keeps_its_file_as_a_directory_arrives_before_it() {
        for (tabs, button) in [(1, Button::GoTo), (2, Button::View), (3, Button::Edit)] {
            let mut window = window_with(FindMode::Names, Decor::new(false));
            window.restart(1, CancellationToken::new(), Duration::ZERO);
            window.found(1, vec![entry("src/a.rs", false, &[])]);
            to_rows(&mut window);
            for _ in 0..tabs {
                press(&mut window, Action::NextField);
            }
            let expected = window.press(button);
            assert_ne!(expected, FindEvent::Pending);
            window.found(1, vec![entry("src", true, &[])]);
            assert_eq!(press(&mut window, Action::Confirm), expected);
        }
    }

    #[test]
    fn the_result_buttons_follow_clicks_the_wheel_and_the_scroll_bar() {
        let mut window = window_with(FindMode::Names, Decor::new(false));
        window.restart(1, CancellationToken::new(), Duration::ZERO);
        let rows = (0..60)
            .map(|n| entry(&format!("row{n:02}"), n == 1 || n >= 30, &[]))
            .collect();
        window.found(1, rows);
        let click = |at| Pointer {
            press: Press::Click,
            at,
        };
        let view = text_at(&mut window, "[ View ]").unwrap();
        let dir = text_at(&mut window, "row01").unwrap();
        assert_eq!(window.pointer(click(dir)), FindEvent::Pending);
        let directory = [Button::GoTo, Button::Refresh, Button::Cancel];
        assert_eq!(enabled(&window), directory);
        assert_eq!(window.pointer(click(view)), FindEvent::Pending);
        for label in ["[ View ]", "[ Edit ]"] {
            let at = text_at(&mut window, label).unwrap();
            assert_eq!(window.pointer(click(at)), FindEvent::Pending);
        }
        press(&mut window, Action::Down);
        assert_eq!(enabled(&window), buttons(), "the rows kept the focus");
        // Tab to View. Scrolling onto a directory leaves the focus on Go to result.
        press(&mut window, Action::NextField);
        press(&mut window, Action::NextField);
        window.wheel(Action::Down, 36);
        assert_eq!(enabled(&window), directory);
        window.scroll_to(8);
        assert_eq!(enabled(&window), buttons());
        assert_matches!(press(&mut window, Action::Confirm), FindEvent::Go { .. });
    }

    #[test]
    fn a_scroll_before_the_shorter_list_is_drawn_keeps_its_result_usable() {
        let mut window = window();
        window.restart(1, CancellationToken::new(), Duration::ZERO);
        let rows = (0..60).map(|n| file(&format!("row{n:02}"))).collect();
        window.found(1, rows);
        draw(&mut window, 80);
        press(&mut window, Action::QuickSearch);
        filtered(&mut window, "row42");
        window.wheel(Action::Down, 10);
        draw(&mut window, 80);
        assert_eq!(enabled(&window), buttons());
        assert_matches!(
            press(&mut window, Action::View),
            FindEvent::View { name, .. } if name == b"row42"
        );
    }

    #[test]
    fn tab_and_a_click_reach_the_filter_where_it_shows_and_by_name_it_counts_what_it_shows() {
        let mut window = window_with(FindMode::Names, Decor::new(false));
        window.restart(1, CancellationToken::new(), Duration::ZERO);
        let found = vec![
            entry("src", true, &[]),
            entry("src/a.rs", false, &[]),
            entry("b.md", false, &[]),
        ];
        window.found(1, found);
        window.finished(1, Ok(FindSummary::default()));
        to_rows(&mut window);
        press(&mut window, Action::QuickSearch);
        filtered(&mut window, "src");
        let screen = draw(&mut window, 60);
        assert!(
            screen.contains("# 1 of 2 files and 1 of 1 dir ─"),
            "{screen}"
        );
        // Tab and Shift+Tab go through the stops as they show: the field of the files, the
        // Options box, the filter, the rows under it, then Go to result, which opens the first
        // directory shown under the cursor.
        let place = |window: &FindWindow| (window.mode(), window.context());
        press(&mut window, Action::NextField);
        assert_eq!(place(&window), (Mode::Normal, Context::Find), "the rows");
        press(&mut window, Action::PrevField);
        assert_eq!(place(&window), (Mode::Insert, Context::Find), "the filter");
        press(&mut window, Action::PrevField);
        assert!(on_options(&mut window));
        press(&mut window, Action::PrevField);
        assert_eq!(
            place(&window),
            (Mode::Insert, Context::FindInput),
            "the files"
        );
        press(&mut window, Action::NextField);
        press(&mut window, Action::NextField);
        assert_eq!(
            window.search_focused(),
            Some(Kind::FOUND),
            "the filter, with text"
        );
        press(&mut window, Action::NextField);
        press(&mut window, Action::NextField);
        assert_eq!(
            place(&window),
            (Mode::Normal, Context::Find),
            "Go to result"
        );
        assert_eq!(
            press(&mut window, Action::Confirm),
            FindEvent::Open {
                location: Location::Local("/src/noc/src".into())
            }
        );
        // A click on the filter types in it, at the character clicked on.
        let at = text_at(&mut window, "> src").unwrap();
        let click = Pointer {
            press: Press::Click,
            at: Position::new(at.x + 3, at.y),
        };
        assert_eq!(window.pointer(click), FindEvent::Pending);
        assert_eq!(place(&window), (Mode::Insert, Context::Find));
        filtered(&mut window, "/");
        assert!(draw(&mut window, 60).contains("║ > s/rc"));
        // Folded with no text, it is no stop: Tab from the Options box goes to the rows.
        press(&mut window, Action::TextEnd);
        press(&mut window, Action::DeleteToStart);
        press(&mut window, Action::NormalMode);
        assert!(!draw(&mut window, 60).contains("║ > "), "folded");
        press(&mut window, Action::PrevField);
        assert!(on_options(&mut window), "past it");
        press(&mut window, Action::NextField);
        assert_eq!(place(&window), (Mode::Normal, Context::Find), "the rows");
        // `/` types in the filter again from a button, and Ctrl+c closes from there.
        press(&mut window, Action::NextField);
        press(&mut window, Action::QuickSearch);
        assert_eq!(window.mode(), Mode::Insert);
        filtered(&mut window, "src");
        assert!(draw(&mut window, 60).contains("║ > src"));
        // A search that finds nothing counts zero, not zero of zero.
        window.restart(2, CancellationToken::new(), Duration::ZERO);
        window.finished(2, Ok(FindSummary::default()));
        let screen = draw(&mut window, 60);
        assert!(
            screen.contains("║ > src") && screen.contains("# 0 files and 0 dirs ─"),
            "{screen}"
        );
        assert_eq!(press(&mut window, Action::Cancel), FindEvent::Closed);
    }

    #[test]
    fn by_name_it_finds_files_and_directories_and_goes_into_one() {
        let mut window = window();
        // g t shows the next tab of the title, round: Files and dirs, the first.
        assert_eq!(press(&mut window, Action::NextTab), FindEvent::Search);
        assert_eq!(window.context(), Context::FindInput, "the focus stays");
        let FindQuery::Names(query) = window.query() else {
            panic!("expected a search by name");
        };
        assert!(query.pattern.is_empty() && query.walk.hidden);
        assert_eq!(query.syntax, fd::Syntax::Regex, "fzf has no meaning here");
        window.restart(1, CancellationToken::new(), Duration::ZERO);
        window.found(
            1,
            vec![
                entry("src/find.rs", false, &[4..8]),
                entry("src/find", true, &[4..8]),
                entry("Find.md", false, &[0..4]),
            ],
        );
        window.finished(1, Ok(FindSummary::default()));
        let screen = draw(&mut window, 70);
        assert!(
            screen.contains("═ Find · Files and dirs · fd ═"),
            "{screen}"
        );
        assert!(screen.contains("# 2 files and 1 dir ─"), "{screen}");
        assert!(
            screen.contains("{ Go to result } [ View ] [ Edit ] [ Refresh ] [ Cancel ]"),
            "the buttons of Text too: {screen}"
        );
        to_rows(&mut window);
        // Find.md first, then src/find, a directory, which Go to result opens and F3 and F4 skip.
        assert_eq!(
            press(&mut window, Action::Confirm),
            FindEvent::Go {
                location: Location::Local("/src/noc".into()),
                name: b"Find.md".to_vec()
            }
        );
        press(&mut window, Action::Down);
        for key in [Action::View, Action::Edit] {
            assert_eq!(press(&mut window, key), FindEvent::Pending);
        }
        assert_eq!(
            press(&mut window, Action::Confirm),
            FindEvent::Open {
                location: Location::Local("/src/noc/src/find".into())
            }
        );
        press(&mut window, Action::Down);
        assert_eq!(
            press(&mut window, Action::Edit),
            FindEvent::Edit {
                location: Location::Local("/src/noc/src".into()),
                name: b"find.rs".to_vec(),
                line: None
            }
        );
        // g T, from the rows too, goes back to the text, round.
        assert_eq!(press(&mut window, Action::PrevTab), FindEvent::Search);
        assert_eq!(window.context(), Context::Find);
        assert_matches!(window.query(), FindQuery::Lines(_));
        assert_eq!(
            press(&mut window, Action::PrevTab),
            FindEvent::Pending,
            "round, to what it found by name"
        );
        assert_matches!(window.query(), FindQuery::Names(_));
        // After a count, the tab of that number, as vim's `g t`; a number past them, none.
        let counted = |count| Typed {
            resolved: Resolved::Action(Action::NextTab),
            extra: Extra {
                count: Some(count),
                ..Extra::default()
            },
        };
        let registers = &mut Registers::default();
        assert_eq!(window.handle(counted(2), registers), FindEvent::Search);
        assert_matches!(window.query(), FindQuery::Lines(_));
        assert_eq!(window.handle(counted(3), registers), FindEvent::Pending);
    }

    fn switch_to_names(result: Finding, from: Button) -> FindWindow {
        let mut window = window_with(FindMode::Names, Decor::new(false));
        window.restart(1, CancellationToken::new(), Duration::ZERO);
        window.found(1, vec![result]);
        window.finished(1, Ok(FindSummary::default()));
        assert_eq!(press(&mut window, Action::NextTab), FindEvent::Search);
        window.restart(2, CancellationToken::new(), Duration::ZERO);
        window.found(2, hits());
        to_rows(&mut window);
        press(&mut window, Action::NextField);
        press(&mut window, Action::NextField);
        if from == Button::Edit {
            press(&mut window, Action::NextField);
        }
        assert_eq!(window.dialog.focused_button(), Some(from));
        let hotkey = Typed::from(Resolved::Hotkey('1'));
        assert_eq!(
            window.handle(hotkey, &mut Registers::default()),
            FindEvent::Pending
        );
        window
    }

    #[test]
    fn switching_to_a_tab_with_a_file_keeps_the_focus_on_view() {
        let mut window = switch_to_names(entry("Find.md", false, &[0..4]), Button::View);
        assert_eq!(
            press(&mut window, Action::Confirm),
            FindEvent::View {
                location: Location::Local("/src/noc".into()),
                name: b"Find.md".to_vec(),
                line: None
            },
            "View, by name too"
        );
    }

    #[test]
    fn switching_to_a_tab_with_a_directory_moves_focus_from_view_or_edit_to_go_to_result() {
        for from in [Button::View, Button::Edit] {
            let mut window = switch_to_names(entry("src", true, &[]), from);
            assert_eq!(window.dialog.focused_button(), Some(Button::GoTo));
            assert_eq!(
                press(&mut window, Action::Confirm),
                FindEvent::Open {
                    location: Location::Local("/src/noc/src".into())
                }
            );
        }
    }

    #[test]
    fn a_tab_that_found_nothing_leaves_the_focus_to_the_text() {
        let mut window = window();
        let hotkey = |window: &mut FindWindow, c| {
            window.handle(Typed::from(Resolved::Hotkey(c)), &mut Registers::default())
        };
        assert_eq!(hotkey(&mut window, '1'), FindEvent::Search);
        window.restart(1, CancellationToken::new(), Duration::ZERO);
        window.finished(1, Ok(FindSummary::default()));
        assert_eq!(hotkey(&mut window, '2'), FindEvent::Search);
        window.restart(2, CancellationToken::new(), Duration::ZERO);
        window.found(2, hits());
        window.finished(2, Ok(FindSummary::default()));
        assert_eq!(press(&mut window, Action::Confirm), FindEvent::Pending);
        assert_eq!(window.context(), Context::Find, "on the rows");
        assert_eq!(hotkey(&mut window, '1'), FindEvent::Pending, "kept");
        assert_eq!(
            (window.mode(), window.context()),
            (Mode::Insert, Context::FindInput)
        );
        assert_eq!(hotkey(&mut window, '2'), FindEvent::Pending);
        to_rows(&mut window);
        press(&mut window, Action::NextField);
        press(&mut window, Action::NextField);
        assert_eq!(hotkey(&mut window, '1'), FindEvent::Pending);
        assert_eq!(window.search_focused(), Some(Kind::PATTERN_FD));
        assert_eq!(press(&mut window, Action::Confirm), FindEvent::Pending);
    }

    #[test]
    fn each_tab_keeps_what_it_found_while_the_fields_ask_for_the_same() {
        let mut window = window();
        let hotkey = |window: &mut FindWindow, c| {
            window.handle(Typed::from(Resolved::Hotkey(c)), &mut Registers::default())
        };
        window.restart(1, CancellationToken::new(), Duration::ZERO);
        window.found(1, hits());
        window.finished(1, Ok(FindSummary::default()));
        to_rows(&mut window);
        press(&mut window, Action::QuickSearch);
        // The filter of the other tab takes the keys too, as the one left took them.
        assert_eq!(press(&mut window, Action::NextTab), FindEvent::Search);
        assert_eq!(
            (window.mode(), window.context()),
            (Mode::Insert, Context::Find)
        );
        assert_eq!(press(&mut window, Action::PrevTab), FindEvent::Pending);
        filtered(&mut window, "find");
        press(&mut window, Action::NormalMode);
        press(&mut window, Action::Down);
        // By name, the first time, it searches, with its own rows and filter.
        assert_eq!(hotkey(&mut window, '1'), FindEvent::Search);
        assert_eq!(window.mode(), Mode::Normal, "on the rows, as the tab left");
        let cancel = CancellationToken::new();
        window.restart(2, cancel.clone(), Duration::ZERO);
        window.found(2, vec![entry("src", true, &[])]);
        assert_eq!(shown(&window), [("src".to_owned(), None)]);
        // Back to the text: what it found, filtered, the cursor where it was, and no search;
        // the search by name, which had not ended, stops.
        assert_eq!(hotkey(&mut window, '2'), FindEvent::Pending);
        assert!(cancel.is_cancelled());
        let app = || "crates/noc/src/tui/app.rs".to_owned();
        assert_eq!(shown(&window), [(app(), None), (app(), Some(3700))]);
        assert_matches!(
            press(&mut window, Action::View),
            FindEvent::View {
                line: Some(3700),
                ..
            }
        );
        // R searches again all the same, as the files may have changed since.
        assert_eq!(press(&mut window, Action::Reload), FindEvent::Search);
        window.restart(3, CancellationToken::new(), Duration::ZERO);
        // By name, its search stopped before it ended: it starts again.
        assert_eq!(hotkey(&mut window, '1'), FindEvent::Search);
        window.restart(4, CancellationToken::new(), Duration::ZERO);
        window.found(4, vec![entry("src", true, &[])]);
        window.finished(4, Ok(FindSummary::default()));
        // So does the text, left before its new search ended; once it ended, each stays.
        assert_eq!(hotkey(&mut window, '2'), FindEvent::Search);
        window.restart(5, CancellationToken::new(), Duration::ZERO);
        window.finished(5, Ok(FindSummary::default()));
        assert_eq!(hotkey(&mut window, '1'), FindEvent::Pending);
        assert_eq!(hotkey(&mut window, '2'), FindEvent::Pending);
        // The text changed since, the other tab searches again.
        hotkey(&mut window, 'p');
        typed(&mut window, "x");
        assert_eq!(hotkey(&mut window, '1'), FindEvent::Search);
        // Left before its search found anything, a tab shows the rows of the one before, which
        // answer other fields: it searches again.
        window.restart(6, CancellationToken::new(), Duration::ZERO);
        assert_eq!(hotkey(&mut window, '2'), FindEvent::Search);
        window.restart(7, CancellationToken::new(), Duration::ZERO);
        window.finished(7, Ok(FindSummary::default()));
        assert_eq!(hotkey(&mut window, '1'), FindEvent::Search);
    }

    #[test]
    fn opens_in_files_and_dirs_typing_in_the_text_and_goes_back_to_text() {
        let mut window = FindWindow::new(
            (Location::Local("/src/noc".into()), "~/src/noc".to_owned()),
            FindMode::Names,
            (50, 2),
            FindFlags::new(true),
            opens(SearchMode::Fzf),
            Decor::new(false),
        );
        assert_eq!(
            (window.mode(), window.context()),
            (Mode::Insert, Context::FindInput)
        );
        typed(&mut window, "main");
        let FindQuery::Names(query) = window.query() else {
            panic!("expected a search by name");
        };
        assert_eq!(query.pattern, "main");
        // A click on the tab of Text shows it, the focus staying in the field, typing.
        let tab = text_at(&mut window, "│ 2 rg ╞").expect("the tab in the title");
        let click = |at: Position| Pointer {
            press: Press::Click,
            at,
        };
        assert_eq!(
            window.pointer(click(Position::new(tab.x + 2, tab.y))),
            FindEvent::Search
        );
        assert_eq!(window.query().lines().pattern, "main");
        assert_eq!(
            (window.mode(), window.context()),
            (Mode::Insert, Context::FindInput)
        );
        let title = text_at(&mut window, "Find · Text · rg").expect("the title names it");
        assert_eq!(
            window.pointer(click(title)),
            FindEvent::Pending,
            "the title is no tab"
        );
        let refresh = text_at(&mut window, "[ Refresh ]").expect("the button");
        assert_eq!(window.pointer(click(refresh)), FindEvent::Search);
    }

    #[test]
    fn a_long_path_found_by_name_keeps_its_name() {
        let mut window = window();
        window.restart(1, CancellationToken::new(), Duration::ZERO);
        let path = format!("{}/needle.txt", "deep/".repeat(30));
        let at = path.len() - "needle.txt".len();
        window.found(1, vec![entry(&path, false, &[at..at + 6])]);
        window.finished(1, Ok(FindSummary::default()));
        let screen = draw(&mut window, 60);
        assert!(screen.contains("needle.txt"), "{screen}");
    }

    #[test]
    fn what_it_finds_has_the_icon_of_its_name() {
        let decor = Decor::new(true);
        let mut window = window_with(FindMode::Names, decor);
        window.restart(1, CancellationToken::new(), Duration::ZERO);
        let found = vec![
            entry("Cargo.toml", false, &[]),
            entry("src", true, &[]),
            entry("src/main.rs", false, &[]),
        ];
        window.found(1, found);
        let prefixes: Vec<_> = (window.rows.iter())
            .map(|row| row.entry.as_ref().map(|entry| entry.prefix.clone()))
            .collect();
        let icon = |glyph| Some(format!("{glyph} "));
        let expected = [
            icon(decor.file(b"Cargo.toml")),
            icon(decor.directory()),
            icon(decor.file(b"main.rs")),
        ];
        assert_eq!(prefixes, expected);
        assert_ne!(expected[0], icon(decor.file(b"")), "not the icon of files");

        let mut window = window_with(FindMode::Text, decor);
        window.restart(1, CancellationToken::new(), Duration::ZERO);
        window.found(1, vec![file("src/main.rs")]);
        let main = format!("{} src/main.rs", decor.file(b"main.rs"));
        assert_eq!(window.rows[0].shown, main, "and by text");
    }

    #[test]
    fn a_long_root_keeps_its_end_on_the_line_over_the_rows() {
        let root = format!("~/{}end", "deep/".repeat(30));
        let mut window = FindWindow::new(
            (Location::Local("/x".into()), root),
            FindMode::Text,
            (50, 2),
            FindFlags::new(true),
            opens(SearchMode::Fzf),
            Decor::new(false),
        );
        let screen = draw(&mut window, 60);
        let line = screen
            .lines()
            .find(|line| line.contains("deep/end"))
            .unwrap_or_else(|| panic!("{screen}"));
        assert!(line.contains("╟─ / «"), "{screen}");
        assert!(line.contains("deep/end ─╢"), "{screen}");
    }

    #[test]
    fn the_line_after_the_root_keeps_the_color_of_the_line_before_it() {
        let mut window = window();
        let mut terminal = Terminal::new(TestBackend::new(70, 24)).unwrap();
        let spin = Spin::new(Instant::now(), Instant::now(), false, Glyphs::PLAIN.dots);
        terminal
            .draw(|frame| window.render(frame, frame.area(), &Theme::mc_classic(), &spin))
            .unwrap();
        let buffer = terminal.backend().buffer();
        let y = (0..24)
            .find(|&y| (0..70).any(|x| buffer[(x, y)].symbol() == "╟"))
            .unwrap();
        let lines: Vec<_> = (0..70)
            .map(|x| &buffer[(x, y)])
            .filter(|cell| cell.symbol() == "─")
            .collect();
        // The last is the frame's padding, which the label never reaches; the one before is in.
        let (first, after) = (lines[0], lines[lines.len() - 2]);
        assert_eq!(after.style(), first.style());
    }

    #[test]
    fn a_new_search_or_closing_stops_the_last() {
        let mut window = window();
        let first = CancellationToken::new();
        window.restart(1, first.clone(), Duration::ZERO);
        let second = CancellationToken::new();
        window.restart(2, second.clone(), Duration::ZERO);
        assert!(first.is_cancelled() && !second.is_cancelled());
        drop(window);
        assert!(second.is_cancelled());
    }

    #[test]
    fn parts_drop_leading_blanks_and_split_at_the_matches() {
        assert_eq!(
            parts(
                b"\t  let a = a\x07b;\tc",
                &[1..2, 7..8, 11..12, 16..17, 40..50]
            ),
            [
                ("let ".to_owned(), false),
                ("a".to_owned(), true),
                (" = ".to_owned(), false),
                ("a".to_owned(), true),
                ("\u{fffd}b;  ".to_owned(), false),
                ("c".to_owned(), true),
            ],
            "as the viewer shows it, a tab going to the stop of the whole line across the parts"
        );
        assert_eq!(
            parts(b"\x1b]0;\xff\0x", &[6..7]),
            [
                ("\u{fffd}]0;\u{fffd}\u{fffd}".to_owned(), false),
                ("x".to_owned(), true),
            ],
            "what a terminal would act on, and the bytes of a binary file"
        );
    }

    #[test]
    fn with_null_data_view_opens_the_file_at_its_start() {
        let mut window = flagged(FindMode::Text, FindFlags::new(false), Decor::new(false));
        typed(&mut window, "handle");
        window.restart(1, CancellationToken::new(), Duration::ZERO);
        window.found(1, hits());
        let hotkey = |window: &mut FindWindow, c| {
            window.handle(Typed::from(Resolved::Hotkey(c)), &mut Registers::default())
        };
        hotkey(&mut window, 'o');
        hotkey(&mut window, 'd');
        assert_eq!(press(&mut window, Action::Confirm), FindEvent::Search);
        assert!(window.query().lines().reading.null_data);
        assert_matches!(
            press(&mut window, Action::View),
            FindEvent::View { line: Some(4), .. },
            "the rows are of a search without it"
        );
        window.restart(2, CancellationToken::new(), Duration::ZERO);
        window.found(2, hits());
        assert_matches!(
            press(&mut window, Action::View),
            FindEvent::View { line: None, .. },
            "ripgrep numbered what lies between NULs"
        );
    }

    #[test]
    fn draws_the_fields_and_the_files_with_their_lines() {
        let mut window = window();
        typed(&mut window, "handle");
        window.restart(1, CancellationToken::new(), Duration::ZERO);
        window.found(1, hits());
        window.finished(
            1,
            Ok(FindSummary {
                limit: true,
                errors: 2,
                last_error: Some("rg: ./secret: Permission denied (os error 13)".to_owned()),
            }),
        );
        insta::assert_snapshot!(draw(&mut window, 70));
    }

    #[test]
    fn a_search_error_wraps_only_while_the_filter_hides_every_result() {
        let mut window = window();
        window.restart(1, CancellationToken::new(), Duration::ZERO);
        window.found(1, vec![file("Cargo.toml")]);
        window.finished(
            1,
            Ok(FindSummary {
                errors: 1,
                last_error: Some(format!("{}: Permission denied.", "x".repeat(48))),
                ..FindSummary::default()
            }),
        );
        to_rows(&mut window);
        press(&mut window, Action::QuickSearch);
        let results = draw(&mut window, 70);
        assert!(
            results.contains("Cargo.toml") && results.contains("»▐"),
            "{results}"
        );
        filtered(&mut window, "zzz");
        let empty = draw(&mut window, 70);
        assert!(
            empty.contains("Nothing matches.") && empty.contains("▌   Permission denied."),
            "{empty}"
        );
        press(&mut window, Action::DeleteToStart);
        assert_eq!(draw(&mut window, 70), results);
    }

    #[test]
    fn is_a_large_window() {
        let mut window = window();
        let screen = draw(&mut window, 160);
        // 80% of 160 columns and of 24 rows, before it found anything.
        assert_eq!(
            crate::tui::window::frame_size(&screen),
            (128, 19),
            "{screen}"
        );
    }

    #[test]
    fn a_match_has_a_color_of_its_own_on_the_cursor_too() {
        let mut window = window();
        window.restart(1, CancellationToken::new(), Duration::ZERO);
        window.found(1, hits());
        let theme = Theme::mc_classic();
        let row = &window.rows[1];
        for style in [theme.dialog, theme.cursor] {
            let spans = line_spans(row, 0, 60, style, &theme);
            let found = spans.iter().find(|span| span.content == "handle").unwrap();
            assert_eq!(found.style, style.patch(theme.find_match));
            assert_ne!(found.style.bg, theme.cursor.bg);
        }
    }

    #[test]
    fn a_long_line_starts_near_its_match() {
        let mut window = window();
        window.restart(1, CancellationToken::new(), Duration::ZERO);
        let text = format!("{}needle and more", "x".repeat(200));
        window.found(1, vec![file("a"), line(1, &text, &[200..206])]);
        window.finished(1, Ok(FindSummary::default()));
        let screen = draw(&mut window, 60);
        assert!(screen.contains("needle"), "{screen}");
    }

    /// How many bars each row of the skeleton on `screen` has.
    fn skeleton_bars(screen: &str) -> Vec<usize> {
        (screen.lines().filter(|line| line.contains("---")))
            .map(|line| {
                line.split_whitespace()
                    .filter(|word| word.starts_with('-'))
                    .count()
            })
            .collect()
    }

    #[test]
    fn the_skeleton_has_a_bar_on_the_right_only_for_lines() {
        let mut names = window_with(FindMode::Names, Decor::new(false));
        names.restart(1, CancellationToken::new(), Duration::ZERO);
        let screen = draw(&mut names, 60);
        assert_eq!(skeleton_bars(&screen), [1], "by name: {screen}");
        let mut window = window();
        window.restart(1, CancellationToken::new(), Duration::ZERO);
        let screen = draw(&mut window, 60);
        assert_eq!(
            skeleton_bars(&screen),
            [1],
            "the files, with no text: {screen}"
        );
        typed(&mut window, "handle");
        window.restart(2, CancellationToken::new(), Duration::ZERO);
        let screen = draw(&mut window, 60);
        assert_eq!(skeleton_bars(&screen), [2], "lines: {screen}");
    }

    #[test]
    fn says_why_it_found_nothing() {
        let mut window = window();
        window.restart(1, CancellationToken::new(), Duration::ZERO);
        let screen = draw(&mut window, 60);
        assert!(
            screen.contains("═ Find · Text · rg ═"),
            "no dots in front of the title: {screen}"
        );
        assert!(
            screen.contains("─ / ~/src/noc ─"),
            "where it searches over the skeleton: {screen}"
        );
        assert_eq!(skeleton_bars(&screen).len(), 1, "a skeleton row: {screen}");
        assert!(screen.contains("╟─ … Searching… ─"), "{screen}");
        window.finished(
            1,
            Ok(FindSummary {
                limit: false,
                errors: 1,
                last_error: Some("error: unclosed group".to_owned()),
            }),
        );
        assert!(draw(&mut window, 60).contains("error: unclosed group"));
        window.restart(2, CancellationToken::new(), Duration::ZERO);
        window.finished(2, Err("rg: command not found".to_owned()));
        let screen = draw(&mut window, 60);
        assert!(screen.contains("Cannot search here: rg: command not found"));
        assert!(screen.contains("╟─ # 0 files ─"), "{screen}");
        window.restart(3, CancellationToken::new(), Duration::ZERO);
        window.finished(3, Ok(FindSummary::default()));
        let screen = draw(&mut window, 60);
        assert!(screen.contains("Nothing found"), "{screen}");
        assert!(screen.contains("╟─ # 0 files ─"), "{screen}");
        // Until the wait of the next search shows, the last answer stays whole.
        window.restart(4, CancellationToken::new(), Duration::from_millis(150));
        let screen = draw(&mut window, 60);
        assert!(
            screen.contains("Nothing found") && screen.contains("╟─ # 0 files ─"),
            "{screen}"
        );
    }

    #[test]
    fn counts_the_rows_over_the_buttons_as_they_come() {
        let mut window = window();
        typed(&mut window, "handle");
        window.restart(1, CancellationToken::new(), Duration::ZERO);
        window.found(1, vec![file("a.rs"), line(1, "handle", &[0..6])]);
        let over_buttons = |screen: &str| {
            let lines: Vec<&str> = screen.lines().collect();
            let buttons = lines
                .iter()
                .position(|line| line.contains("[ View ] [ Edit ]"))
                .unwrap();
            lines[buttons - 1].to_owned()
        };
        let screen = draw(&mut window, 60);
        assert!(
            over_buttons(&screen).contains("╟─ … 1 line in 1 file ─"),
            "the dots in front while it searches: {screen}"
        );
        window.found(1, vec![file("b.rs"), line(2, "handle", &[0..6])]);
        window.finished(1, Ok(FindSummary::default()));
        let screen = draw(&mut window, 60);
        assert!(
            over_buttons(&screen).contains("╟─ # 2 lines in 2 files ─"),
            "{screen}"
        );
        // A host lost after the first rows came: why shows in their place, and they go.
        window.restart(2, CancellationToken::new(), Duration::ZERO);
        window.found(2, vec![file("c.rs"), line(3, "handle", &[0..6])]);
        window.finished(2, Err("connection lost".to_owned()));
        let screen = draw(&mut window, 60);
        assert!(screen.contains("Cannot search here"), "{screen}");
        assert!(
            over_buttons(&screen).contains("╟─ # 0 lines in 0 files ─"),
            "{screen}"
        );
        assert_eq!(press(&mut window, Action::View), FindEvent::Pending);
        assert_eq!(enabled(&window), [Button::Refresh, Button::Cancel]);
        assert_eq!(press(&mut window, Action::Confirm), FindEvent::Pending);
    }

    #[test]
    fn without_rows_the_fields_say_what_it_counts() {
        let mut window = window_with(FindMode::Names, Decor::new(false));
        window.restart(1, CancellationToken::new(), Duration::ZERO);
        window.finished(1, Ok(FindSummary::default()));
        let screen = draw(&mut window, 60);
        assert!(screen.contains("╟─ # 0 files and 0 dirs ─"), "{screen}");
        window.restart(2, CancellationToken::new(), Duration::ZERO);
        let found = vec![entry("src", true, &[]), entry("src/a.rs", false, &[])];
        window.found(2, found);
        window.finished(2, Ok(FindSummary::default()));
        let screen = draw(&mut window, 60);
        assert!(screen.contains("╟─ # 1 file and 1 dir ─"), "{screen}");
        let hotkey = |window: &mut FindWindow, c| {
            window.handle(Typed::from(Resolved::Hotkey(c)), &mut Registers::default())
        };
        assert_eq!(hotkey(&mut window, '2'), FindEvent::Search, "Text");
        window.restart(3, CancellationToken::new(), Duration::ZERO);
        let screen = draw(&mut window, 60);
        assert!(
            screen.contains("╟─ … Searching… ─"),
            "under the skeleton: {screen}"
        );
        window.finished(3, Ok(FindSummary::default()));
        let screen = draw(&mut window, 60);
        assert!(
            screen.contains("╟─ # 0 files ─"),
            "the files, with no text: {screen}"
        );
    }

    #[test]
    fn what_was_typed_veils_the_last_rows_once_the_wait_of_its_search_shows() {
        let mut window = window();
        typed(&mut window, "handle");
        window.restart(1, CancellationToken::new(), Duration::ZERO);
        window.found(1, hits());
        let limit = FindSummary {
            limit: true,
            ..FindSummary::default()
        };
        window.finished(1, Ok(limit));
        typed(&mut window, "_");
        let delay = Duration::from_millis(150);
        window.restart(2, CancellationToken::new(), delay);
        let start = Instant::now();
        let screen_at = |window: &mut FindWindow, at| {
            let mut terminal = Terminal::new(TestBackend::new(70, 24)).unwrap();
            let spin = Spin::new(at, start, false, Glyphs::PLAIN.dots);
            terminal
                .draw(|frame| window.render(frame, frame.area(), &Theme::terminal(), &spin))
                .unwrap();
            terminal.backend().to_string()
        };
        // Until the search has started and taken as long as a spinner waits, the last rows show.
        for at in [start, start + spinner::DELAY] {
            let screen = screen_at(&mut window, at);
            assert!(
                screen.contains("Cargo.toml") && screen.contains("limit"),
                "{screen}"
            );
            assert!(screen.contains("3 lines in 2 files"), "{screen}");
        }
        assert_eq!(
            press(&mut window, Action::View),
            FindEvent::Pending,
            "not a row of the last search"
        );
        let screen = screen_at(&mut window, start + spinner::DELAY + delay);
        assert!(
            screen.contains("═ Find · Text · rg ═"),
            "no dots in the title: {screen}"
        );
        assert!(!screen.contains("Cargo.toml"), "{screen}");
        assert_eq!(skeleton_bars(&screen).len(), 5, "a row each: {screen}");
        assert!(
            screen.contains("╟─ … Searching… ─") && !screen.contains("limit"),
            "no count or callout of the rows it veils: {screen}"
        );
        // A key more leaves them veiled: they are as old.
        typed(&mut window, "x");
        window.restart(3, CancellationToken::new(), delay);
        let screen = screen_at(&mut window, start + spinner::DELAY + delay);
        assert_eq!(skeleton_bars(&screen).len(), 5, "{screen}");
        window.found(3, vec![file("a.rs"), line(1, "handle_x", &[0..8])]);
        let screen = screen_at(&mut window, start + spinner::DELAY + delay);
        assert!(screen.contains("╟─ … 1 line in 1 file ─"), "{screen}");
        assert!(skeleton_bars(&screen).is_empty(), "{screen}");
    }
}
