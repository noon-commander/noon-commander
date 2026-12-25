//! The help of F1, laid out as the Configuration dialog: its sections down the left, and the
//! text of the chosen one on the right, which scrolls. About says what the app is, what it was
//! built from, what it runs on, and where it keeps its files. Keys, a title over its groups, has
//! the keys of each part of the app, read from the keymap, and tips. Search modes says how the
//! fields that search match, with what each glyph at their end means.

use std::path::{Path, PathBuf};

use noc_scroll::scrollbar::{self, Bar};
use noc_scroll::scrolled;
use ratatui::Frame;
use ratatui::buffer::Buffer;
use ratatui::layout::{Position, Rect};
use ratatui::style::Style;
use ratatui::text::{Line, Span};
use ratatui::widgets::Widget;

use super::cells::{self, Align};
use super::dialog::Field;
use super::glyphs::{self, Glyphs, categories};
use super::keymap::{Action, Context, Group as KeyGroup, Heading, Keymap, Mode, Resolved};
use super::label::Label;
use super::mouse::{Pointer, Press, Scroll};
use super::panel::home_text;
use super::search::{Case, GlyphSpots, Input, Kind, Matcher, Prompt, Switch, Way, case_glyph};
use super::sidebar::{self, Sidebar};
use super::theme::Theme;
use super::window::{self, Colors, draw_box, draw_separator, right_frame};
use crate::about::{Build, Fact, Report, Topic, Value};
use crate::i18n::fl;

/// Widest the key column gets; longer lists of keys go on to the next lines.
const MAX_KEYS_WIDTH: usize = 16;

/// Cells of the bullet of a point of a tip, with the blank after it.
const BULLET_WIDTH: usize = 2;

#[derive(Debug, Clone, PartialEq, Eq)]
enum Entry {
    Heading(String),
    /// The name of a group of keys, over them.
    Subheading(String),
    Keys {
        keys: String,
        text: String,
    },
    /// A fact on the About page: what it is, and its value.
    Fact {
        name: String,
        value: String,
    },
    Note(String),
    /// A point of a tip, after a bullet, its lines indented under its first.
    Point(String),
    /// What the glyph of a way to match at the end of a field that searches means, after it.
    Way(Way, String),
    /// What the glyph of whether case counts means, after it.
    Case(Case, String),
    Blank,
}

impl Entry {
    /// The texts the search of the help finds it by.
    fn texts(&self) -> Vec<&str> {
        match self {
            Self::Heading(text)
            | Self::Subheading(text)
            | Self::Note(text)
            | Self::Point(text)
            | Self::Way(_, text)
            | Self::Case(_, text) => vec![text],
            Self::Keys { keys, text } => vec![keys, text],
            Self::Fact { name, value } => vec![name, value],
            Self::Blank => Vec::new(),
        }
    }

    /// The glyph in front of it, by `ui.icons`, if it says what one means.
    fn glyph(&self, glyphs: &Glyphs) -> Option<&'static str> {
        match self {
            Self::Way(way, _) => Some(way.glyph(glyphs.search_modes)),
            Self::Case(case, _) => Some(case_glyph(*case, glyphs.case_modes)),
            _ => None,
        }
    }
}

/// What the About page tells: the report of `noc debug version`, and where the files are.
#[derive(Debug, Clone)]
pub(crate) struct About {
    pub(crate) report: Report,
    /// Where the files are, once the app knows.
    pub(crate) files: Option<Files>,
}

impl About {
    /// What the app knows before it asks the system.
    pub(crate) fn new(build: Build) -> Self {
        Self {
            report: Report::new(build),
            files: None,
        }
    }
}

/// The files the app keeps, and the home directory, from which they are shown with `~`.
#[derive(Debug, Clone)]
pub(crate) struct Files {
    pub(crate) home: PathBuf,
    pub(crate) config: PathBuf,
    pub(crate) hosts: PathBuf,
    pub(crate) workspaces: PathBuf,
    pub(crate) history: PathBuf,
    pub(crate) recent: PathBuf,
    /// The log of this run, or why there is none.
    pub(crate) log: Result<PathBuf, String>,
}

/// A part of the app with keys of its own, a group under Keys; the tips come last.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Part {
    Everywhere,
    Panels,
    TextFields,
    SearchAndRenaming,
    CommandLine,
    ListsAndMenus,
    MenusAndDialogs,
    Viewer,
    Tips,
}

impl Part {
    const ALL: [Self; 9] = [
        Self::Everywhere,
        Self::Panels,
        Self::TextFields,
        Self::SearchAndRenaming,
        Self::CommandLine,
        Self::ListsAndMenus,
        Self::MenusAndDialogs,
        Self::Viewer,
        Self::Tips,
    ];

    fn title(self) -> String {
        match self {
            Self::Everywhere => fl!("help-group-everywhere"),
            Self::Panels => fl!("help-group-panels"),
            Self::TextFields => fl!("help-group-text"),
            Self::SearchAndRenaming => fl!("help-group-search"),
            Self::CommandLine => fl!("help-group-command-line"),
            Self::ListsAndMenus => fl!("help-group-lists"),
            Self::MenusAndDialogs => fl!("help-group-dialogs"),
            Self::Viewer => fl!("help-group-viewer"),
            Self::Tips => fl!("help-group-tips"),
        }
    }

    /// The modes and contexts whose keys the part lists, each under its heading.
    fn sections(self) -> Vec<(Mode, Context, String)> {
        match self {
            Self::Everywhere => vec![(Mode::Normal, Context::Global, fl!("help-everywhere"))],
            Self::Panels => vec![
                (Mode::Normal, Context::Panel, fl!("help-panels")),
                (Mode::Visual, Context::Panel, fl!("help-panels-visual")),
            ],
            Self::TextFields => vec![
                (Mode::Insert, Context::Input, fl!("help-text-insert")),
                (Mode::Normal, Context::Input, fl!("help-text-normal")),
                (Mode::Visual, Context::Input, fl!("help-text-visual")),
                (Mode::Insert, Context::DialogInput, fl!("help-text-fields")),
                (Mode::Insert, Context::PathInput, fl!("help-path-fields")),
                (Mode::Insert, Context::Completion, fl!("help-completion")),
            ],
            Self::SearchAndRenaming => vec![
                (Mode::Insert, Context::QuickSearch, fl!("help-quick-search")),
                (
                    Mode::Insert,
                    Context::SearchInput,
                    fl!("help-search-fields"),
                ),
                (Mode::Insert, Context::FindInput, fl!("help-find-fields")),
                (
                    Mode::Normal,
                    Context::FindInput,
                    fl!("help-find-fields-normal"),
                ),
                (Mode::Normal, Context::Find, fl!("help-find")),
                (Mode::Insert, Context::Find, fl!("help-find-filtering")),
                (Mode::Insert, Context::Rename, fl!("help-renaming-insert")),
                (Mode::Normal, Context::Rename, fl!("help-renaming")),
            ],
            Self::CommandLine => vec![
                (Mode::Insert, Context::CommandLine, fl!("help-command-line")),
                (
                    Mode::Normal,
                    Context::CommandLine,
                    fl!("help-command-line-normal"),
                ),
                (
                    Mode::Visual,
                    Context::CommandLine,
                    fl!("help-command-line-visual"),
                ),
                (Mode::Normal, Context::CommandHistory, fl!("help-history")),
            ],
            Self::ListsAndMenus => vec![
                (Mode::Normal, Context::List, fl!("help-lists")),
                (Mode::Insert, Context::List, fl!("help-lists-filter")),
                (Mode::Normal, Context::LocationMenu, fl!("help-menu")),
                (Mode::Normal, Context::TabMenu, fl!("help-tab-menu")),
                (Mode::Normal, Context::Workspaces, fl!("help-workspaces")),
                (Mode::Normal, Context::Checksums, fl!("help-checksums")),
                (
                    Mode::Insert,
                    Context::Checksums,
                    fl!("help-checksums-filtering"),
                ),
            ],
            Self::MenusAndDialogs => vec![
                (Mode::Normal, Context::PullDown, fl!("help-pulldown")),
                (Mode::Normal, Context::Dialog, fl!("help-dialogs")),
                (Mode::Normal, Context::ComboBox, fl!("help-combo-box")),
                (Mode::Normal, Context::Help, fl!("help-this-help")),
            ],
            Self::Viewer => vec![(Mode::Normal, Context::Viewer, fl!("help-viewer"))],
            Self::Tips => Vec::new(),
        }
    }

    /// Its text: the keys `keymap` binds in each of its sections, under the section's heading
    /// when it has more than one, and those of a context with groups under their names.
    fn entries(self, keymap: &Keymap) -> Vec<Entry> {
        let sections = self.sections();
        let headed = sections.len() > 1;
        let mut entries = Vec::new();
        for (mode, context, title) in sections {
            let mut rows: Vec<Entry> = Vec::new();
            let mut last = None;
            for (action, keys) in keymap.help(mode, context) {
                let Some(text) = describe_in((mode, context), action) else {
                    continue;
                };
                let group = keymap.group(mode, context, action);
                if let Some(group) = group.filter(|group| last != Some(*group)) {
                    push_title(&mut rows, Entry::Subheading(group_title(group)));
                    last = Some(group);
                }
                rows.push(Entry::Keys { keys, text });
            }
            if rows.is_empty() {
                continue;
            }
            if headed {
                push_title(&mut entries, Entry::Heading(title));
            }
            entries.extend(rows);
        }
        entries
    }
}

/// Puts `title` at the end of `entries`, after a blank line unless it is the first or right
/// under another title, as the lists put their headings (`picker::push_heading`).
fn push_title(entries: &mut Vec<Entry>, title: Entry) {
    let after = |last: &Entry| !matches!(last, Entry::Heading(_) | Entry::Subheading(_));
    if entries
        .last()
        .is_some_and(|last| *last != Entry::Blank && after(last))
    {
        entries.push(Entry::Blank);
    }
    entries.push(title);
}

/// The tips, after the keys: how the modes, counts, and the windows work, each under its title
/// in points.
fn tips() -> Vec<Entry> {
    let tips = vec![
        (
            fl!("help-tip-modes"),
            vec![
                fl!("help-tip-modes-keys"),
                fl!("help-tip-modes-fields"),
                fl!("help-tip-modes-close"),
                fl!("help-tip-modes-line"),
                fl!("help-tip-modes-alt"),
                fl!("help-tip-modes-ctrl-slash"),
                fl!("help-tip-modes-cancel"),
            ],
        ),
        (
            fl!("help-tip-counts"),
            vec![
                fl!("help-tip-counts-count"),
                fl!("help-tip-counts-register"),
            ],
        ),
        (
            fl!("help-tip-lists"),
            vec![fl!("help-tip-lists-open"), fl!("help-tip-lists-jump")],
        ),
        (
            fl!("help-tip-workspaces"),
            vec![
                fl!("help-tip-workspaces-what"),
                fl!("help-tip-workspaces-list"),
            ],
        ),
        (
            fl!("help-tip-command"),
            vec![
                fl!("help-tip-command-open"),
                fl!("help-tip-command-run"),
                fl!("help-tip-command-shell"),
            ],
        ),
        (
            fl!("help-tip-pulldown"),
            vec![fl!("help-tip-pulldown-letters")],
        ),
        (
            fl!("help-tip-dialogs"),
            vec![
                fl!("help-tip-dialogs-letters"),
                fl!("help-tip-dialogs-combo-box"),
            ],
        ),
        (
            fl!("help-tip-key-hints"),
            vec![
                fl!("help-tip-key-hints-show"),
                fl!("help-tip-key-hints-keys"),
                fl!("help-tip-key-hints-list"),
            ],
        ),
    ];
    let mut entries = Vec::new();
    for (title, points) in tips {
        push_title(&mut entries, Entry::Heading(title));
        entries.extend(points.into_iter().map(Entry::Point));
    }
    entries
}

/// The Search modes section: how the fields that search match and whether case counts, each
/// under its title, with what every glyph at the end of a field means.
fn search_modes() -> Vec<Entry> {
    vec![
        Entry::Heading(fl!("help-modes-ways")),
        Entry::Note(fl!("help-modes-ways-where")),
        Entry::Way(Way::Plain, fl!("help-modes-plain")),
        Entry::Way(Way::Fzf, fl!("help-modes-fzf")),
        Entry::Way(Way::Regex, fl!("help-modes-regex")),
        Entry::Way(Way::Glob, fl!("help-modes-glob")),
        Entry::Blank,
        Entry::Heading(fl!("help-modes-case")),
        Entry::Note(fl!("help-modes-case-where")),
        Entry::Case(Case::Smart, fl!("help-modes-smart")),
        Entry::Case(Case::Ignore, fl!("help-modes-ignore")),
        Entry::Case(Case::Match, fl!("help-modes-match")),
    ]
}

/// The About page: what the app is, every fact of the report of `noc debug version` under
/// the title of its topic, and where the files are.
fn about_entries(about: &About) -> Vec<Entry> {
    let report = &about.report;
    let build = &report.build;
    let fact = |name: String, value: Value| Entry::Fact {
        name,
        value: match value {
            Value::Text(text) => text,
            Value::Unknown => fl!("help-about-unknown"),
            Value::Missing => fl!("help-about-missing"),
        },
    };
    let mut entries = vec![
        Entry::Heading(fl!("help-about-name", version = build.version)),
        Entry::Note(fl!("help-about-description")),
        Entry::Blank,
        fact(
            fl!("help-about-license"),
            Value::Text(build.license.to_owned()),
        ),
        fact(
            fl!("help-about-source"),
            Value::Text(build.repository.to_owned()),
        ),
    ];
    let mut topic = None;
    // Each under the title of its topic, though the report adds new ones at its end; where a
    // program is, under it.
    let mut facts: Vec<Fact> = Fact::ALL
        .into_iter()
        .filter(|fact| !fact.is_path())
        .collect();
    facts.sort_by_key(|fact| fact.topic());
    let facts = facts
        .into_iter()
        .flat_map(|fact| std::iter::once(fact).chain(fact.path()));
    for each in facts {
        let Some(name) = fact_name(each) else {
            continue;
        };
        if topic != Some(each.topic()) {
            topic = Some(each.topic());
            match topic_title(each.topic()) {
                Some(title) => push_title(&mut entries, Entry::Heading(title)),
                None => entries.push(Entry::Blank),
            }
        }
        entries.push(fact(name, report.value(each)));
    }
    if let Some(files) = &about.files {
        let path = |name: String, path: &Path| Entry::Fact {
            name,
            value: home_text(path, &files.home),
        };
        push_title(&mut entries, Entry::Heading(fl!("help-about-files")));
        entries.extend([
            path(fl!("help-about-config"), &files.config),
            path(fl!("help-about-hosts"), &files.hosts),
            path(fl!("help-about-workspaces"), &files.workspaces),
            path(fl!("help-about-history"), &files.history),
            path(fl!("help-about-recent"), &files.recent),
            match &files.log {
                Ok(log) => path(fl!("help-about-log"), log),
                Err(reason) => Entry::Fact {
                    name: fl!("help-about-log"),
                    value: fl!(
                        "help-about-log-none",
                        reason = cells::sanitize(reason.as_bytes())
                    ),
                },
            },
        ]);
    }
    entries
}

/// The name of `fact` on the About page; `None` for the name and the version, which its first
/// title has.
fn fact_name(fact: Fact) -> Option<String> {
    Some(match fact {
        Fact::Name | Fact::Version => return None,
        Fact::Commit => fl!("help-about-commit"),
        Fact::Dirty => fl!("help-about-dirty"),
        Fact::CommitTime => fl!("help-about-commit-time"),
        Fact::Target => fl!("help-about-target"),
        Fact::Profile => fl!("help-about-profile"),
        Fact::Os => fl!("help-about-os"),
        Fact::Kernel => fl!("help-about-kernel"),
        Fact::Arch => fl!("help-about-arch"),
        Fact::Terminal => fl!("help-about-terminal-program"),
        Fact::Term => fl!("help-about-term"),
        Fact::Multiplexer => fl!("help-about-multiplexer"),
        Fact::Colors => fl!("help-about-colors"),
        Fact::Keyboard => fl!("help-about-keyboard"),
        Fact::Editor => fl!("help-about-editor"),
        Fact::Zoxide => fl!("help-about-zoxide"),
        Fact::Ripgrep => fl!("help-about-ripgrep"),
        Fact::Fd => fl!("help-about-fd"),
        Fact::Language => fl!("help-about-language"),
        Fact::Formats => fl!("help-about-formats"),
        Fact::EditorPath => fl!("help-about-editor-path"),
        Fact::ZoxidePath => fl!("help-about-zoxide-path"),
        Fact::RipgrepPath => fl!("help-about-ripgrep-path"),
        Fact::FdPath => fl!("help-about-fd-path"),
        Fact::Diff => fl!("help-about-diff"),
        Fact::DiffPath => fl!("help-about-diff-path"),
    })
}

/// The title of `topic` on the About page; `None` for the name and the version.
fn topic_title(topic: Topic) -> Option<String> {
    Some(match topic {
        Topic::App => return None,
        Topic::Build => fl!("help-about-build"),
        Topic::System => fl!("help-about-system"),
        Topic::Terminal => fl!("help-about-terminal"),
        Topic::Tools => fl!("help-about-tools"),
        Topic::Region => fl!("help-about-region"),
    })
}

/// Where the help was when it closed, to open there again: the section, the group of keys
/// chosen last, what had the keys, and how far down the text was. At first, the top of About.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Spot {
    row: Row,
    group: usize,
    focus: Focus,
    offset: usize,
}

impl Default for Spot {
    fn default() -> Self {
        Self {
            row: Row::About,
            group: 0,
            focus: Focus::Text,
            offset: 0,
        }
    }
}

/// A group of keys under Keys: its title in the sidebar, with its letter, and its text.
#[derive(Debug)]
struct Group {
    title: Label,
    entries: Vec<Entry>,
}

/// A row of the sidebar, in its order. Each but Keys is also a section of the help.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum Row {
    About,
    /// The title over the groups, which the cursor passes over.
    Keys,
    /// A group of keys, by its index.
    Group(usize),
    SearchModes,
}

/// Where the keys go.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Focus {
    Sidebar,
    Text,
}

/// An entry of the help: its section, as [`Help::shown`] names it, and its index there; in the
/// order of the sidebar.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
struct At {
    section: Row,
    entry: usize,
}

/// The search of the help, after `/`: what is typed, how it matches, and what it found.
#[derive(Debug)]
struct Search {
    field: Field,
    input: Input,
    /// The field has the keys, in Insert mode.
    typing: bool,
    /// The field shows over the sidebar and the text, which show only what it matches; once
    /// Enter went to what it found, the whole text shows, with that highlighted.
    filtering: bool,
    /// The entries each section keeps while the field filters, in the order of the sidebar.
    kept: Vec<(Row, Vec<usize>)>,
    /// The entries whose own text matches, in the order of the sidebar, and the one marked.
    found: Vec<At>,
    current: usize,
    /// The marked entry comes into sight at the next render.
    reveal: bool,
    /// Where the last render drew the field, and the glyphs at its end, for the mouse.
    drawn: Rect,
    glyphs: Option<GlyphSpots>,
}

impl Search {
    fn new(input: Input) -> Self {
        Self {
            field: Field::plain(""),
            input,
            typing: false,
            filtering: false,
            kept: Vec::new(),
            found: Vec::new(),
            current: 0,
            reveal: false,
            drawn: Rect::default(),
            glyphs: None,
        }
    }

    /// What it looks for; `None` while nothing is typed.
    fn pattern(&self) -> Option<&str> {
        Some(self.field.text()).filter(|text| !text.is_empty())
    }

    fn marked(&self) -> Option<At> {
        self.found.get(self.current).copied()
    }
}

/// The entries that a search keeps of `entries`, whose own texts it matches as `own` says, by
/// their indexes: those, and all of a section whose name it matches (`whole`) or under a title
/// it matches, with the titles over them, and a blank between the parts kept.
fn keep(entries: &[Entry], own: &[bool], whole: bool) -> Vec<usize> {
    let mut shown = vec![false; entries.len()];
    let (mut heading, mut subheading) = (None, None);
    for (index, entry) in entries.iter().enumerate() {
        match entry {
            Entry::Heading(_) => {
                heading = Some(index);
                subheading = None;
            }
            Entry::Subheading(_) => subheading = Some(index),
            Entry::Blank => {}
            _ => {
                let titles = [heading, subheading].into_iter().flatten();
                if whole || own[index] || titles.clone().any(|title| own[title]) {
                    shown[index] = true;
                    titles.for_each(|title| shown[title] = true);
                }
            }
        }
    }
    let mut kept: Vec<usize> = Vec::new();
    for (index, entry) in entries.iter().enumerate() {
        // A blank goes after a part, never after a title or another blank.
        let after = kept.last().is_some_and(|&last| {
            !matches!(
                entries[last],
                Entry::Blank | Entry::Heading(_) | Entry::Subheading(_)
            )
        });
        if shown[index] || (*entry == Entry::Blank && after) {
            kept.push(index);
        }
    }
    if kept
        .last()
        .is_some_and(|&last| entries[last] == Entry::Blank)
    {
        kept.pop();
    }
    kept
}

/// The help, its sections and the text of the one chosen, scrolled to `offset`.
#[derive(Debug)]
pub(crate) struct Help {
    about: Vec<Entry>,
    groups: Vec<Group>,
    search_modes: Vec<Entry>,
    /// The row of the sidebar with the cursor: a section, never Keys.
    row: Row,
    /// The group of keys chosen last, which Keys goes back to.
    group: usize,
    focus: Focus,
    /// First screen row of the text shown.
    offset: usize,
    /// Rows the text had at the last render, the one that marks its end among them, and how
    /// many fit on screen.
    rows: usize,
    page: usize,
    /// The scroll bar of the last render, if the text did not fit.
    bar: Option<Bar>,
    /// Where the last render drew the rows of the sidebar and the text, for the mouse.
    drawn_rows: Vec<(Row, Rect)>,
    drawn_text: Rect,
    search: Search,
}

impl Help {
    /// The help with the keys `keymap` binds to what the app can do, by part of the app, and
    /// `about` on its About page. It opens at the top of About, the text having the keys.
    pub(crate) fn new(keymap: &Keymap, about: &About) -> Self {
        let groups = Part::ALL
            .into_iter()
            .map(|part| Group {
                title: Label::parse(&part.title()),
                entries: match part {
                    Part::Tips => tips(),
                    part => part.entries(keymap),
                },
            })
            .collect();
        Self {
            about: about_entries(about),
            groups,
            search_modes: search_modes(),
            row: Row::About,
            group: 0,
            focus: Focus::Text,
            offset: 0,
            rows: 0,
            page: 1,
            bar: None,
            drawn_rows: Vec::new(),
            drawn_text: Rect::default(),
            search: Search::new(Input::new(Kind::HELP, Way::Plain)),
        }
    }

    /// The same help, whose search matches as `input` says, as it was last.
    pub(crate) fn with_input(mut self, input: Input) -> Self {
        self.search.input = input;
        self
    }

    /// The mode keys are typed in: Insert while the search takes them.
    pub(crate) fn mode(&self) -> Mode {
        if self.search.typing {
            Mode::Insert
        } else {
            Mode::Normal
        }
    }

    /// The kind of the search while it takes the keys.
    pub(crate) fn search(&self) -> Option<Kind> {
        self.search.typing.then_some(self.search.input.kind())
    }

    /// How the search matches now, and whether case counts.
    pub(crate) fn input(&self) -> Input {
        self.search.input
    }

    /// Tells `about` on the About page, where it is, with what the search found there; if the
    /// search no longer keeps the section shown, the help goes to one it keeps.
    pub(crate) fn set_about(&mut self, about: &About) {
        self.about = about_entries(about);
        self.refilter();
        if !self.keeps(self.shown()) {
            self.show_marked();
        }
    }

    /// Opens at `spot`, where it was when it closed last.
    pub(crate) fn at(mut self, spot: Spot) -> Self {
        let Spot {
            row,
            group,
            focus,
            offset,
        } = spot;
        self.group = group.min(self.groups.len().saturating_sub(1));
        self.row = match row {
            Row::Keys | Row::Group(_) => Row::Group(self.group),
            row => row,
        };
        self.focus = focus;
        self.offset = offset;
        self
    }

    /// Where it is, to open there the next time.
    pub(crate) fn spot(&self) -> Spot {
        Spot {
            row: self.row,
            group: self.group,
            focus: self.focus,
            offset: self.offset,
        }
    }

    /// The rows the sidebar shows: while the search filters, those of the sections it keeps.
    fn sidebar_rows(&self) -> Vec<Row> {
        let groups: Vec<Row> = (0..self.groups.len())
            .map(Row::Group)
            .filter(|&group| self.keeps(group))
            .collect();
        let mut rows = Vec::new();
        if self.keeps(Row::About) {
            rows.push(Row::About);
        }
        if !groups.is_empty() {
            rows.push(Row::Keys);
            rows.extend(groups);
        }
        if self.keeps(Row::SearchModes) {
            rows.push(Row::SearchModes);
        }
        rows
    }

    /// The sections in the order of the sidebar, as [`shown`](Self::shown) names them, with
    /// their names and their entries.
    fn sections(&self) -> impl Iterator<Item = (Row, String, &[Entry])> {
        let name = |text: String| Label::parse(&text).text;
        let about = (
            Row::About,
            name(fl!("help-section-about")),
            self.about.as_slice(),
        );
        let groups = self.groups.iter().enumerate().map(|(index, group)| {
            (
                Row::Group(index),
                group.title.text.clone(),
                group.entries.as_slice(),
            )
        });
        let search_modes = (
            Row::SearchModes,
            name(fl!("help-section-search-modes")),
            self.search_modes.as_slice(),
        );
        std::iter::once(about)
            .chain(groups)
            .chain(std::iter::once(search_modes))
    }

    /// The entries of `section` that the search keeps while it filters, by their indexes;
    /// `None` while the whole text shows.
    fn kept(&self, section: Row) -> Option<&[usize]> {
        if !self.search.filtering || self.search.pattern().is_none() {
            return None;
        }
        Some(
            (self.search.kept.iter())
                .find(|(each, _)| *each == section)
                .map_or(&[], |(_, kept)| kept.as_slice()),
        )
    }

    /// Whether the sidebar shows `section`: always, but while the search filters, only if it
    /// keeps some of it.
    fn keeps(&self, section: Row) -> bool {
        self.kept(section).is_none_or(|kept| !kept.is_empty())
    }

    /// Whether the field of the search shows, over the sidebar and the text: while it has the
    /// keys, or has text, until Enter goes to what it found.
    fn filter_shows(&self) -> bool {
        self.search.filtering && (self.search.typing || self.search.pattern().is_some())
    }

    /// Matches the entries again, as what is typed or how it matches changed, or the entries
    /// did: those each section keeps, and those whose own text matches. The mark stays on its
    /// entry, or goes to the next one found if that one no longer matches.
    fn refilter(&mut self) {
        let (mut kept, mut found) = (Vec::new(), Vec::new());
        if let Some(pattern) = self.search.pattern() {
            let mut matcher = self.search.input.matcher(pattern);
            let mut finds = |text: &str| matcher.score(text).is_some();
            for (section, name, entries) in self.sections() {
                let own: Vec<bool> = entries
                    .iter()
                    .map(|entry| entry.texts().into_iter().any(&mut finds))
                    .collect();
                found.extend(
                    (own.iter().enumerate())
                        .filter(|(_, own)| **own)
                        .map(|(entry, _)| At { section, entry }),
                );
                kept.push((section, keep(entries, &own, finds(name.as_str()))));
            }
        }
        self.search.current = (self.search.marked())
            .and_then(|marked| found.iter().position(|at| *at >= marked))
            .unwrap_or(0);
        self.search.kept = kept;
        self.search.found = found;
    }

    /// Matches the entries again as what is typed changed, and marks the first entry found
    /// from the section shown on, as vim's incremental search does from the cursor.
    fn find_again(&mut self) {
        self.refilter();
        let here = self.shown();
        self.search.current = (self.search.found.iter())
            .position(|at| at.section >= here)
            .unwrap_or(0);
        self.show_marked();
    }

    /// Shows the section of the entry marked, and brings the entry into sight; with none
    /// marked, the first section the search keeps, if it does not keep the one shown.
    fn show_marked(&mut self) {
        let section = match self.search.marked() {
            Some(at) => Some(at.section),
            None if self.keeps(self.shown()) => None,
            None => (self.sidebar_rows().into_iter()).find(|&row| row != Row::Keys),
        };
        if let Some(section) = section {
            self.choose(section);
        }
        self.search.reveal = true;
    }

    /// Marks the next entry found, or the one before, from the last round to the first, and
    /// shows it.
    fn step(&mut self, forward: bool) {
        let count = self.search.found.len();
        if count == 0 {
            return;
        }
        let current = self.search.current;
        self.search.current = if forward {
            (current + 1) % count
        } else {
            (current + count - 1) % count
        };
        self.show_marked();
    }

    /// Gives the field of the search the keys, as it was, over the sidebar and the text that
    /// it filters.
    fn start_search(&mut self) {
        self.search.typing = true;
        self.search.filtering = true;
        self.show_marked();
    }

    /// Takes the keys from the field, which stays while it has text.
    fn leave_search(&mut self) {
        self.search.typing = false;
        if self.search.pattern().is_none() {
            self.search.filtering = false;
        }
    }

    /// Goes from the field to the entry marked, in the whole text, which keeps what the search
    /// found highlighted, for n and N; with none marked, as only the name of a section matches,
    /// to that section whole; with nothing typed, closes the field. Where the search keeps
    /// nothing, the field stays.
    fn go_to_marked(&mut self) {
        if self.search.pattern().is_some()
            && self.search.kept.iter().all(|(_, kept)| kept.is_empty())
        {
            return;
        }
        self.search.typing = false;
        self.search.filtering = false;
        self.focus = Focus::Text;
        self.show_marked();
    }

    /// Takes a key while the search has the keys: characters and the keys of text fields edit
    /// what it looks for, Up and Down mark the entry found before and the next, Enter goes to
    /// it, Esc leaves the field, and the other motions scroll the text; `true` when the help
    /// should close.
    fn type_in(&mut self, input: Resolved) -> bool {
        let action = match input {
            Resolved::Insert(c) => {
                self.search.field.insert(c);
                self.find_again();
                return false;
            }
            Resolved::Hotkey(c) => {
                self.hotkey(c);
                return false;
            }
            Resolved::Action(action) => action,
        };
        match action {
            Action::Up => self.step(false),
            Action::Down => self.step(true),
            Action::Confirm => self.go_to_marked(),
            Action::NormalMode => self.leave_search(),
            Action::Cancel => return true,
            action => {
                let before = self.search.field.text().to_owned();
                if self.search.field.edit(action) {
                    if self.search.field.text() != before {
                        self.find_again();
                    }
                } else if let Some(motion) = action.motion() {
                    self.scroll(Scroll::By(motion));
                }
            }
        }
        false
    }

    /// The text shown: the About page, a group of keys, or the search modes.
    fn entries(&self) -> &[Entry] {
        match self.row {
            Row::About => &self.about,
            Row::Keys | Row::Group(_) => self
                .groups
                .get(self.group)
                .map_or(&[], |group| group.entries.as_slice()),
            Row::SearchModes => &self.search_modes,
        }
    }

    /// Puts the cursor of the sidebar on `row`, and the text at its top if it shows another.
    /// For Keys, a title, the cursor goes to the group chosen last, or, if the search filters
    /// it out, to the first group it keeps.
    fn choose(&mut self, row: Row) {
        let shown = self.shown();
        self.row = match row {
            Row::Keys => Row::Group(
                std::iter::once(self.group)
                    .chain(0..self.groups.len())
                    .find(|&group| self.keeps(Row::Group(group)))
                    .unwrap_or(self.group),
            ),
            row => row,
        };
        if let Row::Group(group) = self.row {
            self.group = group;
        }
        if self.shown() != shown {
            self.offset = 0;
        }
    }

    /// The section the text shows: About, the group of keys by its index, or Search modes;
    /// never Keys.
    fn shown(&self) -> Row {
        match self.row {
            Row::Keys | Row::Group(_) => Row::Group(self.group),
            row => row,
        }
    }

    /// The title of the window, with the section shown: `Help · About`, `Help · Keys · Panels`.
    fn title(&self) -> String {
        let name = |text: String| Label::parse(&text).text;
        match self.shown() {
            Row::About => fl!("help-title", section = name(fl!("help-section-about"))),
            Row::SearchModes => fl!(
                "help-title",
                section = name(fl!("help-section-search-modes"))
            ),
            Row::Keys | Row::Group(_) => fl!(
                "help-title-keys",
                keys = name(fl!("help-section-keys")),
                group = self
                    .groups
                    .get(self.group)
                    .map_or_default(|group| group.title.text.clone())
            ),
        }
    }

    /// Moves the cursor of the sidebar `by` rows, up when negative, within them, passing over
    /// Keys.
    fn move_by(&mut self, by: isize) {
        let mut rows = self.sidebar_rows();
        rows.retain(|row| *row != Row::Keys);
        if rows.is_empty() {
            return;
        }
        let at = rows.iter().position(|row| *row == self.row).unwrap_or(0);
        let to = at.saturating_add_signed(by).min(rows.len() - 1);
        self.choose(rows[to]);
    }

    /// The scroll bar of the last render, for the mouse.
    pub(crate) fn bar(&self) -> Option<Bar> {
        self.bar
    }

    /// Scrolls the text as a press on the scroll bar asks, never past the end at the bottom.
    pub(crate) fn scroll(&mut self, scroll: Scroll) {
        self.offset = match scroll {
            Scroll::By(motion) => scrolled(motion, self.offset, self.rows, self.page),
            Scroll::To(offset) => offset.min(self.rows.saturating_sub(self.page)),
        };
    }

    /// Scrolls the text as a step of the wheel does, whatever has the keys.
    pub(crate) fn wheel(&mut self, action: Action) {
        if let Some(motion) = action.motion() {
            self.scroll(Scroll::By(motion));
        }
    }

    /// Takes a key; `true` when the help should close. Tab moves between the sidebar and the
    /// text. In the sidebar, Up and Down choose a section, and Right and Enter give the keys to
    /// the text; the other motions scroll the text. In the text, the motions scroll it, never
    /// past its end at the bottom, Left goes back to the sidebar, and Enter closes. Alt and the
    /// letter of a section show it, from either. `/` gives the keys to the field of the search,
    /// and n and N mark the next entry it found and the one before; Enter in the text it
    /// filters goes to the one marked.
    pub(crate) fn handle(&mut self, input: Resolved) -> bool {
        if let Resolved::Action(action) = input
            && let Some(switch) = Switch::of(action)
        {
            if self.search.input.switch(switch) {
                self.find_again();
            }
            return false;
        }
        if self.search.typing {
            return self.type_in(input);
        }
        let action = match input {
            Resolved::Action(action) => action,
            Resolved::Hotkey(c) => {
                self.hotkey(c);
                return false;
            }
            Resolved::Insert(_) => return false,
        };
        match (self.focus, action) {
            (_, Action::QuickSearch) => self.start_search(),
            (_, Action::NextMatch) => self.step(true),
            (_, Action::PrevMatch) => self.step(false),
            (Focus::Text, Action::Confirm) if self.filter_shows() => self.go_to_marked(),
            (_, Action::Cancel) | (Focus::Text, Action::Confirm) => return true,
            (
                Focus::Sidebar,
                Action::NextField | Action::PrevField | Action::Right | Action::Confirm,
            ) => self.focus = Focus::Text,
            (Focus::Text, Action::NextField | Action::PrevField | Action::Left) => {
                self.focus = Focus::Sidebar;
            }
            (Focus::Sidebar, Action::Up) => self.move_by(-1),
            (Focus::Sidebar, Action::Down) => self.move_by(1),
            (Focus::Sidebar, Action::Home | Action::PageUp) => self.move_by(isize::MIN),
            (Focus::Sidebar, Action::End | Action::PageDown) => self.move_by(isize::MAX),
            (_, action) => {
                if let Some(motion) = action.motion() {
                    self.scroll(Scroll::By(motion));
                }
            }
        }
        false
    }

    /// Alt and `c`, as in the dialogs: the section with that letter shows, whole, Keys the
    /// group chosen last, and its text has the keys, to scroll it. Nothing else has it.
    fn hotkey(&mut self, c: char) {
        let (about, keys) = (fl!("help-section-about"), fl!("help-section-keys"));
        let row = if Label::parse(&about).has(c) {
            Row::About
        } else if Label::parse(&keys).has(c) {
            Row::Keys
        } else if let Some(group) = self.groups.iter().position(|group| group.title.has(c)) {
            Row::Group(group)
        } else if Label::parse(&fl!("help-section-search-modes")).has(c) {
            Row::SearchModes
        } else {
            return;
        };
        self.search.typing = false;
        self.search.filtering = false;
        self.choose(row);
        self.focus = Focus::Text;
    }

    /// Takes a press of the mouse, where the help was drawn last: a click on a section shows
    /// it, one on Keys the group chosen last; a click on the text gives it the keys. A
    /// click on the field of the search gives it the keys, and returns the key that one on a
    /// glyph at its end stands for: Ctrl+s Ctrl+s or Ctrl+s c.
    pub(crate) fn pointer(&mut self, Pointer { press, at }: Pointer) -> Option<Action> {
        if !matches!(press, Press::Click | Press::DoubleClick) {
            return None;
        }
        if self.filter_shows() && self.search.drawn.contains(at) {
            self.search.typing = true;
            let glyph = self.search.glyphs.and_then(|glyphs| glyphs.action_at(at));
            return glyph.filter(|_| press == Press::Click);
        }
        if self.search.typing {
            self.leave_search();
        }
        let clicked = self
            .drawn_rows
            .iter()
            .find(|(_, area)| area.contains(at))
            .map(|(row, _)| *row);
        if let Some(row) = clicked {
            self.focus = Focus::Sidebar;
            self.choose(row);
        } else if self.drawn_text.contains(at) {
            self.focus = Focus::Text;
        }
        None
    }

    /// The texts of `rows` of the sidebar as it draws them, and the cells the widest of them
    /// takes, of all the rows it can show, so that it keeps its width as the search filters.
    fn sidebar_texts(&self, rows: &[Row], theme: &Theme) -> (Vec<Label>, usize) {
        let icons = theme.glyphs.icons;
        let top = |icon: &str, title: String| {
            if icons {
                format!(" {icon} {title} ")
            } else {
                format!(" {title} ")
            }
        };
        let about = top(categories::ABOUT, fl!("help-section-about"));
        let keys = top(categories::KEYS, fl!("help-section-keys"));
        let search_modes = top(categories::SEARCH, fl!("help-section-search-modes"));
        let group = |group: &Group, branch: &str| {
            let lead = format!(" {branch} ");
            let mut title = group.title.clone();
            title.text = format!("{lead}{} ", title.text);
            let indent = lead.chars().count();
            title.hotkey = title.hotkey.map(|(at, letter)| (at + indent, letter));
            title
        };
        let groups: Vec<Label> = (self.groups.iter())
            .map(|each| group(each, glyphs::BRANCH))
            .collect();
        let (about, keys) = (Label::parse(&about), Label::parse(&keys));
        let search_modes = Label::parse(&search_modes);
        let width = sidebar::width(&groups)
            .max(cells::width(&about.text))
            .max(cells::width(&keys.text))
            .max(cells::width(&search_modes.text));
        let last = rows.iter().rev().find_map(|row| match row {
            Row::Group(index) => Some(*index),
            _ => None,
        });
        let texts = (rows.iter())
            .filter_map(|row| match *row {
                Row::About => Some(about.clone()),
                Row::Keys => Some(keys.clone()),
                Row::Group(index) if Some(index) == last => {
                    Some(group(self.groups.get(index)?, glyphs::LAST_BRANCH))
                }
                Row::Group(index) => groups.get(index).cloned(),
                Row::SearchModes => Some(search_modes.clone()),
            })
            .collect();
        (texts, width)
    }

    /// Draws the help centered in `area`, a large window, with the scroll bar of its text on the
    /// right of the frame, and the field of the search across its top while it shows. What the
    /// search finds is highlighted, and the entry marked is in the colors of the cursor.
    pub(crate) fn render(&mut self, frame: &mut Frame<'_>, area: Rect, theme: &Theme) {
        let colors = Colors::plain(theme);
        let size = window::large(area);
        let inner = draw_box(frame, area, size, &self.title(), colors, theme);
        let filter = self.filter_shows() && inner.height > 2;
        let body = if filter {
            self.render_filter(frame, inner, theme);
            Rect {
                y: inner.y + 2,
                height: inner.height - 2,
                ..inner
            }
        } else {
            self.search.drawn = Rect::default();
            self.search.glyphs = None;
            inner
        };
        let rows = self.sidebar_rows();
        let (texts, sidebar_width) = self.sidebar_texts(&rows, theme);
        let sidebar = Sidebar {
            rows: &texts,
            width: sidebar_width,
            chosen: rows.iter().position(|row| *row == self.row).unwrap_or(0),
            focused: self.focus == Focus::Sidebar && !self.search.typing,
        };
        let drawn = sidebar::render(frame, body, sidebar, theme, colors);
        if filter {
            let tee = Rect::new(drawn.line, inner.y + 1, 1, 1).intersection(frame.area());
            let line = Line::styled(glyphs::COLUMN_HEAD.to_string(), theme.dialog);
            frame.render_widget(line, tee);
        }
        self.drawn_rows = drawn
            .rows
            .iter()
            .filter_map(|(index, area)| Some((*rows.get(*index)?, *area)))
            .collect();
        // The branch of the chosen group stays a part of the tree, out of the row's highlight.
        if let Row::Group(_) = self.row
            && let Some((_, row)) = self.drawn_rows.iter().find(|(row, _)| *row == self.row)
        {
            let branch = cells::width(&format!(" {}", glyphs::BRANCH));
            let width = u16::try_from(branch).unwrap_or(u16::MAX).min(row.width);
            let style = Style::reset().patch(colors.body).patch(theme.dialog);
            frame.buffer_mut().set_style(Rect { width, ..*row }, style);
        }
        let text = drawn.content;
        self.drawn_text = text;
        let lines = self.lines(usize::from(text.width), theme);
        self.rows = lines.len();
        self.page = usize::from(body.height).max(1);
        if std::mem::take(&mut self.search.reveal) {
            self.reveal(&lines);
        }
        self.offset = self.offset.min(self.rows.saturating_sub(self.page));
        let position = (self.rows, self.page, self.offset);
        let bar = right_frame(inner, body.y, body.height);
        self.bar = scrollbar::render(frame, bar, position, theme.dialog, theme.glyphs.scroll_bar);
        self.render_position(frame, inner, theme);
        let marked = (self.search.marked())
            .filter(|at| at.section == self.shown())
            .map(|at| at.entry);
        let mut matcher = (self.search.pattern()).map(|pattern| self.search.input.matcher(pattern));
        // The line marked is the cursor of the text, as the sidebar's row is of the sections.
        let mark = if self.focus == Focus::Text || self.search.typing {
            colors.focused_style()
        } else {
            theme.dialog_cursor_inactive
        };
        let buffer = frame.buffer_mut();
        for (index, (entry, lead, line)) in lines
            .into_iter()
            .skip(self.offset)
            .take(self.page)
            .enumerate()
        {
            let y = text.y + u16::try_from(index).unwrap_or(u16::MAX);
            let row = Rect::new(text.x, y, text.width, 1);
            line.render(row, buffer);
            if marked == Some(entry) {
                buffer.set_style(row, mark);
            }
            if let Some(matcher) = &mut matcher {
                let lead = u16::try_from(lead).unwrap_or(u16::MAX).min(row.width);
                let after = Rect {
                    x: row.x + lead,
                    width: row.width - lead,
                    ..row
                };
                highlight(buffer, after, matcher, theme.find_match);
            }
        }
        if let Some(matcher) = &mut matcher {
            for (_, row) in &self.drawn_rows {
                highlight(buffer, *row, matcher, theme.find_match);
            }
        }
    }

    /// Draws the field of the search across the top of `inner`, after its prompt, in the colors
    /// of the text fields of dialogs, with the glyphs of how it matches at its end and its cursor
    /// while it has the keys, and a line under it that joins the frame.
    fn render_filter(&mut self, frame: &mut Frame<'_>, inner: Rect, theme: &Theme) {
        let search = &mut self.search;
        let area = Rect { height: 1, ..inner };
        let invalid = search.input.invalid(search.field.text());
        let mark = search.input.mark(invalid, theme.dialog_input, theme);
        let prompt = Prompt::filter(theme.glyphs, search.field.text());
        let field = (&prompt, &search.field);
        let (column, glyphs) = mark.render_field(frame, area, field, theme.dialog, theme);
        if search.typing {
            let x = inner.x.saturating_add(column);
            frame.set_cursor_position(Position::new(x.min(inner.right() - 1), inner.y));
        }
        search.drawn = area;
        search.glyphs = glyphs;
        draw_separator(frame, inner, inner.y + 1, Colors::plain(theme), theme);
    }

    /// Scrolls the text so that the entry marked shows, in the middle if it was out of sight,
    /// as vim's `n` puts a match far off.
    fn reveal(&mut self, lines: &[(usize, usize, Line<'static>)]) {
        let Some(at) = self.search.marked().filter(|at| at.section == self.shown()) else {
            return;
        };
        let Some(line) = lines.iter().position(|(entry, ..)| *entry == at.entry) else {
            return;
        };
        if line < self.offset || line >= self.offset + self.page {
            self.offset = line.saturating_sub(self.page / 2);
        }
    }

    /// Why the search keeps nothing: what is typed is no regular expression, or nothing
    /// matches it.
    fn nothing(&self) -> String {
        let pattern = self.search.pattern().unwrap_or_default();
        match self.search.input.matcher(pattern).error() {
            Some(reason) => fl!(
                "picker-not-regex",
                reason = cells::sanitize(reason.to_string().as_bytes())
            ),
            None => fl!("picker-nothing"),
        }
    }

    /// The lines of the text shown, in `width` cells, each with the index of its entry and the
    /// cells before its text, the `#` of a title, a bullet, or a glyph: those that the search
    /// keeps while it filters, or why it keeps none.
    fn lines(&self, width: usize, theme: &Theme) -> Vec<(usize, usize, Line<'static>)> {
        let nothing;
        let (entries, kept) = match self.kept(self.shown()) {
            Some([]) => {
                nothing = [Entry::Note(self.nothing())];
                (nothing.as_slice(), vec![0])
            }
            Some(kept) => (self.entries(), kept.to_vec()),
            None => (self.entries(), (0..self.entries().len()).collect()),
        };
        let column = |names: &mut dyn Iterator<Item = &String>, most: usize| {
            names
                .map(|name| cells::width(name))
                .max()
                .unwrap_or(0)
                .min(most)
                .min(width / 2)
        };
        let keys_width = column(
            &mut entries.iter().filter_map(|entry| match entry {
                Entry::Keys { keys, .. } => Some(keys),
                _ => None,
            }),
            MAX_KEYS_WIDTH,
        );
        let names_width = column(
            &mut entries.iter().filter_map(|entry| match entry {
                Entry::Fact { name, .. } => Some(name),
                _ => None,
            }),
            usize::MAX,
        );
        // The glyphs of the search modes in a column of their own, with a blank after them.
        let glyphs_width = (entries.iter())
            .filter_map(|entry| entry.glyph(theme.glyphs))
            .map(cells::width)
            .max()
            .unwrap_or(0)
            + 1;
        let marks = theme.glyphs.marks;
        let title = (theme.keys, theme.truncated_dialog);
        let body = (theme.dialog, theme.truncated_dialog);
        let entry_lines = |entry: &Entry, level: usize| -> Vec<Line<'static>> {
            match entry {
                Entry::Heading(title) | Entry::Subheading(title) => {
                    vec![window::heading_line(title, level, width, theme)]
                }
                Entry::Keys { keys, text } => {
                    let room = width.saturating_sub(keys_width + 1);
                    let text = cells::fit(text, room, Align::Left, body, marks);
                    key_lines(keys, keys_width)
                        .into_iter()
                        .zip(std::iter::once(text).chain(std::iter::repeat(Vec::new())))
                        .map(|(keys, text)| {
                            let mut spans =
                                cells::fit(&keys, keys_width, Align::Left, title, marks);
                            spans.push(Span::raw(" "));
                            spans.extend(text);
                            Line::from(spans)
                        })
                        .collect()
                }
                Entry::Fact { name, value } => {
                    let room = width.saturating_sub(names_width + 1);
                    let mut spans = cells::fit(name, names_width, Align::Left, title, marks);
                    spans.push(Span::raw(" "));
                    spans.extend(cells::fit(value, room, Align::Left, body, marks));
                    vec![Line::from(spans)]
                }
                Entry::Note(text) => cells::wrap(text, width)
                    .into_iter()
                    .map(Line::raw)
                    .collect(),
                Entry::Point(text) => point_lines(text, width, theme),
                Entry::Way(_, text) | Entry::Case(_, text) => {
                    let glyph = entry.glyph(theme.glyphs).unwrap_or_default();
                    led_lines(glyph, glyphs_width, text, width, theme)
                }
                Entry::Blank => vec![Line::default()],
            }
        };
        let levels = levels(entries);
        (kept.into_iter())
            .flat_map(|index| {
                let level = levels.get(index).copied().unwrap_or(0);
                let lead = match entries.get(index) {
                    Some(Entry::Point(_)) => BULLET_WIDTH,
                    Some(Entry::Way(..) | Entry::Case(..)) => glyphs_width,
                    _ => cells::width(&window::heading_mark(level)),
                };
                let lines = (entries.get(index)).map_or_default(|entry| entry_lines(entry, level));
                lines.into_iter().map(move |line| (index, lead, line))
            })
            .collect()
    }

    /// How far down the text is, in the frame below `inner`, on the right: the last row of text
    /// on screen in percent, or that the end shows.
    fn render_position(&self, frame: &mut Frame<'_>, inner: Rect, theme: &Theme) {
        let bottom = self.offset + self.page;
        let position = if bottom >= self.rows {
            noc_viewer::end_mark()
        } else {
            let percent = (bottom * 100).checked_div(self.rows).unwrap_or(100);
            fl!("help-position", percent = percent)
        };
        let position = format!(" {position} ");
        let width = u16::try_from(cells::width(&position)).unwrap_or(u16::MAX);
        if width > inner.width || inner.bottom() >= frame.area().bottom() {
            return;
        }
        let x = inner.right() - width;
        let line = Line::styled(position, theme.dialog);
        frame.render_widget(line, Rect::new(x, inner.bottom(), width, 1));
    }
}

/// Puts `style` over the characters of the row `area` that `matcher` finds, as `buffer` has
/// them drawn: a match that a cut or the break of a line parts is found only as far as one row
/// holds it.
fn highlight(buffer: &mut Buffer, area: Rect, matcher: &mut Matcher, style: Style) {
    let area = area.intersection(buffer.area);
    let mut text = String::new();
    let mut columns = Vec::new();
    let mut x = area.left();
    while x < area.right() {
        let symbol = buffer[(x, area.y)].symbol();
        columns.extend(std::iter::repeat_n(x, symbol.chars().count()));
        text.push_str(symbol);
        let width = u16::try_from(cells::width(symbol)).unwrap_or(1);
        x = x.saturating_add(width.max(1));
    }
    for at in matcher.positions(&text) {
        if let Some(&x) = columns.get(at) {
            buffer[(x, area.y)].set_style(style);
        }
    }
}

/// The lines of a point of a tip in `width` cells: a bullet in the color of keys, and the text
/// wrapped beside it, its lines after the first indented as far.
fn point_lines(text: &str, width: usize, theme: &Theme) -> Vec<Line<'static>> {
    led_lines(
        &theme.glyphs.bullet.to_string(),
        BULLET_WIDTH,
        text,
        width,
        theme,
    )
}

/// The lines of `text` in `width` cells after `lead`, in the color of keys, in a column of
/// `indent` cells: the text wrapped beside it, its lines after the first indented as far.
fn led_lines(
    lead: &str,
    indent: usize,
    text: &str,
    width: usize,
    theme: &Theme,
) -> Vec<Line<'static>> {
    let first = format!(
        "{lead}{}",
        " ".repeat(indent.saturating_sub(cells::width(lead)))
    );
    cells::wrap(text, width.saturating_sub(indent).max(1))
        .into_iter()
        .enumerate()
        .map(|(index, line)| {
            let lead = if index == 0 {
                Span::styled(first.clone(), theme.keys)
            } else {
                Span::raw(" ".repeat(indent))
            };
            Line::from(vec![lead, Span::raw(line)])
        })
        .collect()
}

/// How deep each of `entries` is among the titles, as Markdown counts its `#`: a title of a part
/// 1, the name of a group of keys 2 under such a title and else 1, the rest 0.
fn levels(entries: &[Entry]) -> Vec<usize> {
    let mut titled = false;
    (entries.iter())
        .map(|entry| match entry {
            Entry::Heading(_) => {
                titled = true;
                1
            }
            Entry::Subheading(_) => 1 + usize::from(titled),
            _ => 0,
        })
        .collect()
}

/// `keys`, a list such as `Space, Shift+Down`, in lines of at most `width` cells, broken after
/// the commas. A single key wider than that gets a line of its own.
fn key_lines(keys: &str, width: usize) -> Vec<String> {
    let mut lines: Vec<String> = Vec::new();
    let mut alternatives = keys.split(", ").peekable();
    while let Some(key) = alternatives.next() {
        let key = if alternatives.peek().is_some() {
            format!("{key},")
        } else {
            key.to_owned()
        };
        match lines.last_mut() {
            Some(line) if cells::width(line) + 1 + cells::width(&key) <= width => {
                line.push(' ');
                line.push_str(&key);
            }
            _ => lines.push(key),
        }
    }
    lines
}

/// The name of a group of keys, over them in the help and in the list of the key hints.
fn group_title(group: KeyGroup) -> String {
    match group {
        KeyGroup::Navigation => fl!("help-keys-navigation"),
        KeyGroup::Panels => fl!("help-keys-panels"),
        KeyGroup::Tabs => fl!("help-keys-tabs"),
        KeyGroup::Workspaces => fl!("help-keys-workspaces"),
        KeyGroup::Options => fl!("help-keys-options"),
        KeyGroup::Marks => fl!("help-keys-marks"),
        KeyGroup::Names => fl!("help-keys-names"),
        KeyGroup::Search => fl!("help-keys-search"),
        KeyGroup::CommandLine => fl!("help-keys-command-line"),
        KeyGroup::GoTo => fl!("help-keys-go-to"),
        KeyGroup::Files => fl!("help-keys-files"),
        KeyGroup::Lines => fl!("help-keys-lines"),
        KeyGroup::Motions => fl!("help-keys-motions"),
        KeyGroup::Modes => fl!("help-keys-modes"),
        KeyGroup::Changes => fl!("help-keys-changes"),
        KeyGroup::Other => fl!("help-keys-other"),
    }
}

/// The name of `context`, over the keys it binds without groups in the list of the key hints.
fn context_title(context: Context) -> String {
    match context {
        Context::Global => fl!("help-everywhere"),
        Context::Panel => fl!("help-panels"),
        Context::List => fl!("help-lists"),
        Context::LocationMenu => fl!("help-menu"),
        Context::TabMenu => fl!("help-tab-menu"),
        Context::Jump => fl!("help-context-jump"),
        Context::Workspaces => fl!("help-workspaces"),
        Context::PullDown => fl!("help-pulldown"),
        Context::Input => fl!("help-context-input"),
        Context::SearchInput => fl!("help-context-search"),
        Context::QuickSearch => fl!("help-quick-search"),
        Context::Rename => fl!("help-renaming-insert"),
        Context::Dialog => fl!("help-context-dialog"),
        Context::Help => fl!("help-this-help"),
        Context::DialogInput => fl!("help-text-fields"),
        Context::PathInput => fl!("help-path-fields"),
        Context::Completion | Context::CommandCompletion => fl!("help-completion"),
        Context::ComboBox => fl!("help-combo-box"),
        Context::Viewer => fl!("help-viewer"),
        Context::CommandLine => fl!("help-command-line"),
        Context::CommandHistory => fl!("help-history"),
        Context::Find => fl!("help-find"),
        Context::FindInput => fl!("help-find-fields"),
        Context::Checksums => fl!("help-checksums"),
        Context::KeyHints => fl!("help-context-key-hints"),
        Context::UserScreen => fl!("help-context-user-screen"),
    }
}

/// What the list of the key hints shows over the commands listed under `heading`.
pub(crate) fn heading_title(heading: Heading) -> String {
    match heading {
        Heading::Group(group) => group_title(group),
        Heading::Context(context) => context_title(context),
    }
}

/// What `action` does in `context` in `mode`: as [`describe`] says, but where the mode changes
/// what a key does, such as the commands of files in Visual mode, which act on the rows
/// selected.
pub(crate) fn describe_in((mode, context): (Mode, Context), action: Action) -> Option<String> {
    let text = match (mode, context, action) {
        (Mode::Visual, Context::Panel, Action::Mark) => fl!("help-visual-mark"),
        (Mode::Visual, Context::Panel, Action::Copy) => fl!("help-visual-copy"),
        (Mode::Visual, Context::Panel, Action::Move) => fl!("help-visual-move"),
        (Mode::Visual, Context::Panel, Action::Delete) => fl!("help-visual-delete"),
        (Mode::Visual, Context::Panel, Action::Attributes) => fl!("help-visual-attributes"),
        (Mode::Visual, Context::Panel, Action::Checksum) => fl!("help-visual-checksum"),
        (Mode::Visual, Context::Panel, Action::SystemOpen) => fl!("help-visual-system-open"),
        (Mode::Visual, Context::Panel, Action::Symlink) => fl!("help-visual-symlink"),
        (Mode::Visual, Context::Panel, Action::RelativeSymlink) => {
            fl!("help-visual-relative-symlink")
        }
        (Mode::Visual, Context::Panel, Action::HardLink) => fl!("help-visual-hard-link"),
        (Mode::Visual, Context::CommandLine, Action::Up) => fl!("help-command-visual-up"),
        (Mode::Visual, Context::CommandLine, Action::Down) => fl!("help-command-visual-down"),
        // The filter of the help's search.
        (Mode::Insert, Context::Help, Action::Up) => fl!("help-search-prev"),
        (Mode::Insert, Context::Help, Action::Down) => fl!("help-search-next-match"),
        (Mode::Insert, Context::Help, Action::Confirm) => fl!("help-this-help-go"),
        // The filters of the dialogs with rows.
        (Mode::Insert, Context::Find | Context::Checksums, Action::NextField) => {
            fl!("help-filter-next")
        }
        (Mode::Insert, Context::Find | Context::Checksums, Action::PrevField) => {
            fl!("help-filter-prev")
        }
        // Typed, they take no count.
        (Mode::Insert, Context::DialogInput | Context::Find, Action::NextTab) => {
            fl!("help-dialog-next-tab-insert")
        }
        (Mode::Insert, Context::DialogInput | Context::Find, Action::PrevTab) => {
            fl!("help-dialog-prev-tab-insert")
        }
        _ => return describe(context, action),
    };
    Some(text)
}

/// What `action` does in `context`; `None` for what the app cannot do yet, which the help
/// and the key hints leave out.
pub(crate) fn describe(context: Context, action: Action) -> Option<String> {
    if let Some(text) = describe_find(context, action)
        .or_else(|| describe_rows(context, action))
        .or_else(|| describe_panel(context, action))
        .or_else(|| describe_viewer(context, action))
        .or_else(|| describe_tabs(context, action))
        .or_else(|| describe_completion(context, action))
        .or_else(|| describe_list(context, action))
        .or_else(|| describe_location_menu(context, action))
        .or_else(|| describe_tab_menu(context, action))
        .or_else(|| describe_help(context, action))
        .or_else(|| describe_workspaces(context, action))
        .or_else(|| describe_command_line(context, action))
        .or_else(|| describe_history(context, action))
        .or_else(|| describe_checksums(context, action))
        .or_else(|| describe_text(context, action))
    {
        return Some(text);
    }
    let text = match (context, action) {
        (Context::Panel | Context::Viewer, Action::Help) => fl!("help-help"),
        (Context::Global, Action::KeyHints) => fl!("help-key-hints"),
        (Context::Global, Action::Alt) => fl!("help-alt"),
        (Context::Global, Action::UserScreen) => fl!("help-user-screen"),
        (Context::Global, Action::Redraw) => fl!("help-redraw"),
        (Context::Global, Action::ViewLog) => fl!("help-view-log"),
        (Context::Global, Action::Register) => fl!("help-register"),
        (Context::PullDown, Action::Cancel) => fl!("help-pulldown-close"),
        (Context::PullDown, Action::Up) => fl!("help-pulldown-up"),
        (Context::PullDown, Action::Down) => fl!("help-pulldown-down"),
        (Context::PullDown, Action::Left) => fl!("help-pulldown-left"),
        (Context::PullDown, Action::Right) => fl!("help-pulldown-right"),
        (Context::PullDown, Action::Home) => fl!("help-pulldown-home"),
        (Context::PullDown, Action::End) => fl!("help-pulldown-end"),
        (Context::PullDown, Action::Confirm) => fl!("help-pulldown-run"),
        (Context::QuickSearch, Action::Cancel) => fl!("help-search-end"),
        (Context::QuickSearch, Action::Abort) => fl!("help-search-abort"),
        (Context::QuickSearch, Action::QuickSearch) => fl!("help-search-next"),
        (Context::QuickSearch, Action::PrevMatch) => fl!("help-search-prev"),
        (Context::SearchInput, Action::SearchMode) => fl!("help-search-mode"),
        (Context::SearchInput, Action::SearchPlain) => fl!("help-search-plain"),
        (Context::SearchInput, Action::SearchFzf) => fl!("help-search-fzf"),
        (Context::SearchInput, Action::SearchRegex) => fl!("help-search-regex"),
        (Context::SearchInput, Action::SearchGlob) => fl!("help-search-glob"),
        (Context::SearchInput, Action::CaseMode) => fl!("help-case-mode"),
        (Context::SearchInput, Action::CaseSmart) => fl!("help-case-smart"),
        (Context::SearchInput, Action::CaseIgnore) => fl!("help-case-ignore"),
        (Context::SearchInput, Action::CaseMatch) => fl!("help-case-match"),
        (Context::QuickSearch, Action::TextStart) => fl!("help-field-home"),
        (Context::QuickSearch, Action::TextEnd) => fl!("help-field-end"),
        (Context::Dialog | Context::DialogInput, Action::Up) => fl!("help-dialog-up"),
        (Context::Dialog | Context::DialogInput, Action::Down) => fl!("help-dialog-down"),
        (Context::Dialog, Action::Left) => fl!("help-dialog-left"),
        (Context::Dialog, Action::Right) => fl!("help-dialog-right"),
        (Context::Dialog, Action::PageUp) => fl!("help-dialog-page-up"),
        (Context::Dialog, Action::PageDown) => fl!("help-dialog-page-down"),
        (Context::Dialog, Action::Home) => fl!("help-dialog-home"),
        (Context::Dialog, Action::End) => fl!("help-dialog-end"),
        (Context::Dialog, Action::NextTab) => fl!("help-dialog-next-tab"),
        (Context::Dialog, Action::PrevTab) => fl!("help-dialog-prev-tab"),
        (Context::Dialog | Context::DialogInput, Action::NextField) => fl!("help-next-field"),
        (Context::Dialog | Context::DialogInput, Action::PrevField) => fl!("help-prev-field"),
        (Context::Dialog | Context::DialogInput, Action::Confirm) => fl!("help-confirm"),
        (Context::Dialog, Action::Toggle) => fl!("help-toggle"),
        (Context::Dialog | Context::DialogInput, Action::Cancel) => fl!("help-dialog-cancel"),
        (Context::ComboBox, Action::Home) => fl!("help-first-row"),
        (Context::ComboBox, Action::End) => fl!("help-last-row"),
        (Context::ComboBox, Action::NextField) => fl!("help-combo-box-next"),
        (Context::ComboBox, Action::PrevField) => fl!("help-combo-box-prev"),
        (Context::ComboBox, Action::Confirm) => fl!("help-combo-box-take"),
        (Context::ComboBox, Action::Toggle) => fl!("help-combo-box-check"),
        (Context::ComboBox, Action::Cancel) => fl!("help-combo-box-close"),
        (Context::Jump, Action::Confirm) => fl!("help-jump-go"),
        (Context::Jump, Action::Cancel) => fl!("help-menu-close"),
        (Context::KeyHints, Action::Confirm) => fl!("help-key-hints-run"),
        (Context::KeyHints, Action::Cancel) => fl!("help-key-hints-close"),
        (Context::Rename, Action::Confirm) => fl!("help-rename-confirm"),
        (Context::Rename, Action::Cancel) => fl!("help-rename-cancel"),
        (Context::QuickSearch, Action::NextMatch) => fl!("help-search-next-match"),
        // The F-keys of quick search do what they do in the panel.
        (Context::QuickSearch, _) => return describe(Context::Panel, action),
        _ => return None,
    };
    Some(text)
}

/// What keys do in the viewer beyond scrolling by rows and pages.
fn describe_viewer(context: Context, action: Action) -> Option<String> {
    if context != Context::Viewer {
        return None;
    }
    let text = match action {
        Action::Home => fl!("help-viewer-top"),
        Action::End => fl!("help-viewer-end"),
        Action::Left => fl!("help-viewer-left"),
        Action::Right => fl!("help-viewer-right"),
        Action::ScrollLeft => fl!("help-viewer-scroll-left"),
        Action::ScrollRight => fl!("help-viewer-scroll-right"),
        Action::ScrollHalfLeft => fl!("help-viewer-scroll-half-left"),
        Action::ScrollHalfRight => fl!("help-viewer-scroll-half-right"),
        Action::ScrollStart => fl!("help-viewer-scroll-start"),
        Action::ScrollEnd => fl!("help-viewer-scroll-end"),
        Action::ToggleWrap => fl!("help-viewer-wrap"),
        Action::ToggleRaw => fl!("help-viewer-raw"),
        Action::ToggleSplit => fl!("help-viewer-split"),
        Action::Edit => fl!("help-viewer-edit"),
        Action::SystemOpen => fl!("help-viewer-system-open"),
        Action::Reload => fl!("help-viewer-reload"),
        Action::NextFile => fl!("help-viewer-next-file"),
        Action::PrevFile => fl!("help-viewer-prev-file"),
        Action::Follow => fl!("help-viewer-follow"),
        Action::Jobs => fl!("help-viewer-jobs"),
        Action::Quit => fl!("help-viewer-quit"),
        _ => return None,
    };
    Some(text)
}

/// What keys do in a panel, in Normal and in Visual mode.
fn describe_panel(context: Context, action: Action) -> Option<String> {
    if context != Context::Panel {
        return None;
    }
    let text = match action {
        Action::Home => fl!("help-first-row"),
        Action::End => fl!("help-last-row"),
        Action::Enter => fl!("help-enter"),
        Action::Mark => fl!("help-mark"),
        Action::MarkUp => fl!("help-mark-up"),
        Action::ScrollLeft => fl!("help-names-left"),
        Action::ScrollRight => fl!("help-names-right"),
        Action::ScrollHalfLeft => fl!("help-names-half-left"),
        Action::ScrollHalfRight => fl!("help-names-half-right"),
        Action::ScrollStart => fl!("help-names-start"),
        Action::ScrollEnd => fl!("help-names-end"),
        Action::ShowFull => fl!("help-show-full"),
        Action::PanelInfo => fl!("help-panel-info"),
        Action::InvertMarks => fl!("help-invert-marks"),
        Action::Select => fl!("help-select"),
        Action::Unselect => fl!("help-unselect"),
        Action::Parent => fl!("help-parent"),
        Action::JumpBack => fl!("help-jump-back"),
        Action::JumpForward => fl!("help-jump-forward"),
        Action::VisualMode => fl!("help-visual"),
        Action::VisualLineMode => fl!("help-visual-line"),
        Action::Reselect => fl!("help-reselect"),
        Action::OtherEnd => fl!("help-other-end"),
        Action::NormalMode => fl!("help-visual-end"),
        Action::SwitchPanel => fl!("help-switch-panel"),
        Action::FocusLeft => fl!("help-focus-left"),
        Action::FocusRight => fl!("help-focus-right"),
        Action::SwapPanels => fl!("help-swap-panels"),
        Action::OtherPanelOpen => fl!("help-other-open"),
        Action::OtherPanelSync => fl!("help-other-sync"),
        Action::Reload => fl!("help-reload"),
        Action::Cancel => fl!("help-stop"),
        Action::Configuration => fl!("help-configuration"),
        Action::ToggleHidden => fl!("help-toggle-hidden"),
        Action::SortByName => fl!("help-sort-name"),
        Action::SortByExtension => fl!("help-sort-extension"),
        Action::SortByTime => fl!("help-sort-time"),
        Action::SortBySize => fl!("help-sort-size"),
        Action::QuickSearch => fl!("help-quick-search-start"),
        Action::QuickSearchBack => fl!("help-quick-search-back"),
        Action::NextMatch => fl!("help-match-next"),
        Action::PrevMatch => fl!("help-match-prev"),
        Action::FindFile => fl!("help-find-open"),
        Action::FindNames => fl!("help-find-names"),
        Action::CommandHistory => fl!("help-command-history"),
        Action::View => fl!("help-view"),
        Action::Edit => fl!("help-edit"),
        Action::SystemOpen => fl!("help-system-open"),
        Action::Copy => fl!("help-copy"),
        Action::Duplicate => fl!("help-duplicate"),
        Action::Move => fl!("help-move"),
        Action::Rename => fl!("help-rename"),
        Action::Mkdir => fl!("help-mkdir"),
        Action::Delete => fl!("help-delete"),
        Action::Symlink => fl!("help-symlink"),
        Action::RelativeSymlink => fl!("help-relative-symlink"),
        Action::HardLink => fl!("help-hard-link"),
        Action::EditSymlink => fl!("help-edit-symlink"),
        Action::FollowSymlink => fl!("help-follow-symlink"),
        Action::Jobs => fl!("help-jobs"),
        Action::Attributes => fl!("help-attributes"),
        Action::Checksum => fl!("help-checksum"),
        Action::Diff => fl!("help-diff"),
        Action::OtherPanel => fl!("help-other-panel"),
        Action::LocationMenu => fl!("help-location-menu"),
        Action::Jump => fl!("help-jump-open"),
        Action::GoToDir => fl!("help-goto"),
        Action::PullDown => fl!("help-pulldown-open"),
        Action::PullDownLast => fl!("help-pulldown-last"),
        Action::Quit => fl!("help-quit"),
        _ => return None,
    };
    Some(text)
}

/// What the keys of tabs and workspaces do in a panel.
fn describe_tabs(context: Context, action: Action) -> Option<String> {
    if context != Context::Panel {
        return None;
    }
    let text = match action {
        Action::NewTab => fl!("help-new-tab"),
        Action::CloseTab => fl!("help-close-tab"),
        Action::NextTab => fl!("help-next-tab"),
        Action::PrevTab => fl!("help-prev-tab"),
        Action::GoToTab => fl!("help-go-to-tab"),
        Action::LastTab => fl!("help-last-tab"),
        Action::TabList => fl!("help-tab-list"),
        Action::SaveWorkspace => fl!("help-save-workspace"),
        Action::Workspaces => fl!("help-workspaces-open"),
        _ => return None,
    };
    Some(text)
}

/// What keys do in the dialog of the search of a whole tree, besides those of dialogs.
fn describe_find(context: Context, action: Action) -> Option<String> {
    if !matches!(context, Context::Find | Context::FindInput) {
        return None;
    }
    let text = match action {
        Action::QuickSearch => fl!("help-find-filter"),
        Action::View => fl!("help-find-view"),
        Action::Edit => fl!("help-find-edit"),
        Action::Reload => fl!("help-find-reload"),
        _ => return None,
    };
    Some(text)
}

/// What keys do in the window of the command history.
fn describe_history(context: Context, action: Action) -> Option<String> {
    if context != Context::CommandHistory {
        return None;
    }
    let text = match action {
        Action::NextField => fl!("help-history-hosts"),
        Action::Confirm => fl!("help-history-take"),
        Action::Delete => fl!("help-history-delete"),
        _ => return None,
    };
    Some(text)
}

/// What keys do in the window of the checksums of several files, besides those of dialogs.
fn describe_checksums(context: Context, action: Action) -> Option<String> {
    if context != Context::Checksums {
        return None;
    }
    let text = match action {
        Action::QuickSearch => fl!("help-list-filter"),
        Action::View => fl!("help-checksums-view"),
        _ => return None,
    };
    Some(text)
}

/// The keys that open the command line and those it adds to the keys of text fields.
fn describe_command_line(context: Context, action: Action) -> Option<String> {
    match (context, action) {
        (Context::Panel | Context::Viewer, Action::Shell) => return Some(fl!("help-shell")),
        (Context::Panel | Context::Viewer, Action::Command) => return Some(fl!("help-command")),
        (Context::CommandLine, _) => {}
        _ => return None,
    }
    let text = match action {
        Action::Up => fl!("help-command-up"),
        Action::Down => fl!("help-command-down"),
        Action::TextStart => fl!("help-command-home"),
        Action::TextEnd => fl!("help-command-end"),
        Action::NewLine => fl!("help-command-new-line"),
        Action::NormalMode => fl!("help-command-normal"),
        Action::OlderCommand => fl!("help-command-older"),
        Action::NewerCommand => fl!("help-command-newer"),
        Action::CommandHistory => fl!("help-command-history"),
        Action::Confirm => fl!("help-command-run"),
        Action::Cancel => fl!("help-command-cancel"),
        Action::Abort => fl!("help-command-close"),
        _ => return None,
    };
    Some(text)
}

/// What the keys of text fields do, in vim's modes: in quick search, the field of an entry
/// renamed in its row, the text fields of dialogs, the command line, and the filters of lists.
fn describe_text(context: Context, action: Action) -> Option<String> {
    if !matches!(
        context,
        Context::Input
            | Context::QuickSearch
            | Context::Rename
            | Context::DialogInput
            | Context::PathInput
            | Context::CommandLine
            | Context::List
    ) {
        return None;
    }
    let text = match action {
        Action::Left => fl!("help-field-left"),
        Action::Right => fl!("help-field-right"),
        Action::CharForward => fl!("help-field-char-forward"),
        Action::CharBackward => fl!("help-field-char-backward"),
        Action::TextStart => fl!("help-field-home"),
        Action::FirstNonBlank => fl!("help-field-first-non-blank"),
        Action::TextEnd => fl!("help-field-end"),
        Action::PrevLine => fl!("help-field-prev-line"),
        Action::NextLine => fl!("help-field-next-line"),
        Action::ThisLine => fl!("help-field-this-line"),
        Action::WordForward => fl!("help-field-word-forward"),
        Action::WordBackward => fl!("help-field-word-backward"),
        Action::WordEnd => fl!("help-field-word-end"),
        Action::BigWordForward => fl!("help-field-big-word-forward"),
        Action::BigWordBackward => fl!("help-field-big-word-backward"),
        Action::BigWordEnd => fl!("help-field-big-word-end"),
        Action::FindChar => fl!("help-field-find"),
        Action::FindCharBack => fl!("help-field-find-back"),
        Action::TillChar => fl!("help-field-till"),
        Action::TillCharBack => fl!("help-field-till-back"),
        Action::RepeatFind => fl!("help-field-repeat-find"),
        Action::RepeatFindBack => fl!("help-field-repeat-find-back"),
        Action::Backspace => fl!("help-field-backspace"),
        Action::DeleteChar => fl!("help-field-delete"),
        Action::DeleteToStart => fl!("help-field-delete-to-start"),
        Action::DeleteToEnd => fl!("help-field-delete-to-end"),
        Action::DeleteWord => fl!("help-field-delete-word"),
        Action::InsertMode => fl!("help-field-insert"),
        Action::Append => fl!("help-field-append"),
        Action::InsertAtStart => fl!("help-field-insert-at-start"),
        Action::AppendAtEnd => fl!("help-field-append-at-end"),
        Action::VisualMode => fl!("help-field-visual"),
        Action::OtherEnd => fl!("help-other-end"),
        Action::NormalMode => fl!("help-field-normal"),
        Action::NormalOnce => fl!("help-field-normal-once"),
        Action::Substitute => fl!("help-field-substitute"),
        Action::SubstituteLine => fl!("help-field-substitute-line"),
        Action::ChangeToEnd => fl!("help-field-change-to-end"),
        Action::ReplaceChar => fl!("help-field-replace"),
        Action::ToggleCase => fl!("help-field-toggle-case"),
        Action::DeleteOperator => fl!("help-field-delete-operator"),
        Action::ChangeOperator => fl!("help-field-change-operator"),
        Action::YankOperator => fl!("help-field-yank-operator"),
        Action::PutAfter => fl!("help-field-put-after"),
        Action::PutBefore => fl!("help-field-put-before"),
        Action::Undo => fl!("help-field-undo"),
        Action::Redo => fl!("help-field-redo"),
        Action::PasteRegister => fl!("help-field-paste-register"),
        Action::InsertLiteral => fl!("help-field-literal"),
        _ => return None,
    };
    Some(text)
}

/// What the arrows and the page keys do in lists of rows.
fn describe_rows(context: Context, action: Action) -> Option<String> {
    let rows = matches!(
        context,
        Context::Panel
            | Context::Viewer
            | Context::Help
            | Context::List
            | Context::Find
            | Context::Checksums
            | Context::ComboBox
    );
    let text = match action {
        Action::Up if rows => fl!("help-row-up"),
        Action::Down if rows => fl!("help-row-down"),
        Action::PageUp if rows => fl!("help-page-up"),
        Action::PageDown if rows => fl!("help-page-down"),
        Action::WindowUp if rows => fl!("help-window-up"),
        Action::WindowDown if rows => fl!("help-window-down"),
        Action::HalfPageUp if rows => fl!("help-half-page-up"),
        Action::HalfPageDown if rows => fl!("help-half-page-down"),
        _ => return None,
    };
    Some(text)
}

/// What the keys that the windows listing items share do.
fn describe_list(context: Context, action: Action) -> Option<String> {
    if context != Context::List {
        return None;
    }
    let text = match action {
        Action::Home => fl!("help-first-row"),
        Action::End => fl!("help-last-row"),
        Action::QuickSearch => fl!("help-list-filter"),
        Action::NormalMode => fl!("help-list-rows"),
        Action::Confirm => fl!("help-list-take"),
        Action::Cancel => fl!("help-list-close"),
        _ => return None,
    };
    Some(text)
}

/// What `action` does in the location menu, beyond what the lists do.
fn describe_location_menu(context: Context, action: Action) -> Option<String> {
    if context != Context::LocationMenu {
        return None;
    }
    let text = match action {
        Action::Confirm => fl!("help-menu-open"),
        Action::Cancel => fl!("help-menu-close"),
        Action::View => fl!("help-view-host-config"),
        Action::EditHost => fl!("help-edit-host"),
        Action::Disconnect => fl!("help-disconnect"),
        Action::Reload => fl!("help-menu-reload"),
        _ => return None,
    };
    Some(text)
}

/// What `action` does in the tab menu, beyond what the lists do.
fn describe_tab_menu(context: Context, action: Action) -> Option<String> {
    if context != Context::TabMenu {
        return None;
    }
    let text = match action {
        Action::Confirm => fl!("help-tab-menu-show"),
        Action::Cancel => fl!("help-menu-close"),
        Action::CloseTab => fl!("help-tab-menu-close"),
        _ => return None,
    };
    Some(text)
}

/// What `action` does in this help, beyond scrolling it by rows and pages.
fn describe_help(context: Context, action: Action) -> Option<String> {
    if context != Context::Help {
        return None;
    }
    let text = match action {
        Action::Home => fl!("help-this-help-top"),
        Action::End => fl!("help-this-help-end"),
        Action::Cancel => fl!("help-this-help-close"),
        Action::QuickSearch => fl!("help-this-help-search"),
        Action::NextMatch => fl!("help-search-next-match"),
        Action::PrevMatch => fl!("help-search-prev"),
        _ => return None,
    };
    Some(text)
}

/// What `action` does in the window of the saved workspaces, beyond what the lists do.
fn describe_workspaces(context: Context, action: Action) -> Option<String> {
    if context != Context::Workspaces {
        return None;
    }
    let text = match action {
        Action::SaveWorkspace => fl!("help-workspaces-save"),
        Action::ReplaceWorkspace => fl!("help-workspaces-replace"),
        Action::Confirm => fl!("help-workspaces-restore"),
        Action::Move => fl!("help-workspaces-rename"),
        Action::Delete => fl!("help-workspaces-delete"),
        Action::Cancel => fl!("help-workspaces-close"),
        _ => return None,
    };
    Some(text)
}

/// What Tab does in path fields and on the command line, and the keys of the list of
/// completions.
fn describe_completion(context: Context, action: Action) -> Option<String> {
    let text = match (context, action) {
        (Context::PathInput, Action::Complete) => fl!("help-complete"),
        (Context::CommandLine, Action::Complete) => fl!("help-command-complete"),
        (Context::PathInput | Context::CommandLine, Action::ListCompletions) => {
            fl!("help-complete-list")
        }
        (Context::Completion, Action::Complete) => fl!("help-complete-tab"),
        (Context::Completion, Action::Down) => fl!("help-complete-next"),
        (Context::Completion, Action::Up) => fl!("help-complete-prev"),
        (Context::Completion, Action::PageDown) => fl!("help-complete-page-down"),
        (Context::Completion, Action::PageUp) => fl!("help-complete-page-up"),
        (Context::Completion, Action::CompleteParent) => fl!("help-complete-parent"),
        (Context::Completion, Action::CompleteInto) => fl!("help-complete-into"),
        (Context::Completion, Action::AcceptCompletion) => fl!("help-complete-take"),
        (Context::Completion, Action::Confirm) => fl!("help-complete-keep"),
        (Context::Completion, Action::CancelCompletion) => fl!("help-complete-close"),
        _ => return None,
    };
    Some(text)
}

#[cfg(test)]
mod tests {
    use std::assert_matches;

    use noc_scroll::Motion;
    use ratatui::Terminal;
    use ratatui::backend::TestBackend;
    use ratatui::layout::Position;

    use super::*;
    use crate::about::{self, Detected, Keyboard, Program, System, Tool};
    use crate::tui::ColorDepth;

    fn action(action: Action) -> Resolved {
        Resolved::Action(action)
    }

    /// A program that says it is `version`, not found anywhere yet.
    fn says(version: Detected) -> Program {
        Program {
            version,
            ..Program::default()
        }
    }

    fn build() -> Build {
        Build {
            version: "1.2.3",
            commit: "0123456789ab",
            dirty: "yes",
            commit_time: "2026-10-12T14:03:27Z",
            target: "aarch64-apple-darwin",
            profile: "release",
            license: "GPL-3.0-or-later",
            repository: "https://example.com/noc",
        }
    }

    fn help() -> Help {
        Help::new(&Keymap::default(), &About::new(build()))
    }

    /// The help on the group of keys `group`.
    fn on(group: usize) -> Help {
        help().at(Spot {
            row: Row::Group(group),
            group,
            ..Spot::default()
        })
    }

    fn draw(help: &mut Help, width: u16, height: u16) -> String {
        let mut terminal = Terminal::new(TestBackend::new(width, height)).unwrap();
        terminal
            .draw(|frame| help.render(frame, frame.area(), &Theme::terminal()))
            .unwrap();
        terminal.backend().to_string()
    }

    /// The rows of the sidebar, as it draws them.
    fn sidebar(help: &Help, theme: &Theme) -> Vec<Label> {
        help.sidebar_texts(&help.sidebar_rows(), theme).0
    }

    /// The help on Panels after `/` and `typed`.
    fn searching(typed: &str) -> Help {
        let mut help = on(1);
        help.handle(action(Action::QuickSearch));
        for c in typed.chars() {
            help.handle(Resolved::Insert(c));
        }
        help
    }

    /// The texts of the entries the search keeps of the section shown.
    fn kept_texts(help: &Help) -> Vec<String> {
        let kept = help.kept(help.shown()).unwrap();
        kept.iter()
            .map(|&index| help.entries()[index].texts().join(" "))
            .collect()
    }

    fn all_entries(help: &Help) -> impl Iterator<Item = &Entry> {
        help.groups.iter().flat_map(|group| &group.entries)
    }

    fn headings(entries: &[Entry]) -> Vec<&str> {
        entries
            .iter()
            .filter_map(|entry| match entry {
                Entry::Heading(title) => Some(title.as_str()),
                _ => None,
            })
            .collect()
    }

    #[test]
    fn lists_what_the_app_can_do_by_mode_and_context() {
        let help = help();
        let has = |keys: &str, text: &str| {
            all_entries(&help).any(|entry| {
                *entry
                    == Entry::Keys {
                        keys: keys.to_owned(),
                        text: text.to_owned(),
                    }
            })
        };
        assert!(has("Z Z, F10", "Quit"));
        assert!(has("d d, F8", "Disconnect the host under the cursor"));
        assert!(has("/", "Quick search, typed as vim's search"));
        assert!(has(
            "Space",
            "Mark the rows selected, and Normal mode again"
        ));
        assert!(has("y, f y, F5", "Copy the rows selected"));
        assert!(has("f E", &fl!("help-attributes")));
        assert!(has("f E", &fl!("help-visual-attributes")));
        assert!(has("f c", &fl!("help-diff")));
        assert!(has(
            "n, Shift+F7",
            "The next name that matches the last quick search, the way it went"
        ));
        assert!(has("Ctrl+w h", "The left panel"));
        assert!(has(
            "Ctrl+o",
            "Back to where the panel was before its last jump, as vim's jump list"
        ));
        assert!(has("Tab, Ctrl+i", "Forward again, where Ctrl+o came from"));
        assert!(has(
            "Esc, Ctrl+[, Ctrl+c, q, F10",
            "Cancel, or close this help"
        ));
        assert!(has(
            "Ctrl+g",
            "The next match; with nothing typed, the last search"
        ));
        assert!(has("u", "Undo the last change"));
        // Tab completes in path fields and on the command line, and goes on in the list.
        assert!(has("Tab, Ctrl+i, Shift+Tab", &fl!("help-complete")));
        assert!(has("Tab, Ctrl+i, Shift+Tab", &fl!("help-command-complete")));
        assert!(has("Tab, Ctrl+i", &fl!("help-complete-tab")));
        assert!(has("Ctrl+n, Down", &fl!("help-complete-next")));
        assert!(has("Shift+Tab, Ctrl+p, Up", &fl!("help-complete-prev")));
        assert!(has("Left", &fl!("help-complete-parent")));
        assert!(has("Right", &fl!("help-complete-into")));
        assert!(has("Ctrl+d, Ctrl+Space", &fl!("help-complete-list")));
        assert!(has("Ctrl+y", &fl!("help-complete-take")));
        assert!(has("Enter, Ctrl+m", &fl!("help-complete-keep")));
        assert!(has("Tab, Ctrl+i", &fl!("help-combo-box-next")));
        assert!(has("Shift+Tab", &fl!("help-combo-box-prev")));
        assert!(has("Ctrl+e, Esc, Ctrl+[", &fl!("help-complete-close")));
        assert!(has("/", &fl!("help-list-filter")));
        // One key, three meanings, by mode and context.
        let ctrl_u: Vec<&str> = all_entries(&help)
            .filter_map(|entry| match entry {
                Entry::Keys { keys, text } if keys == "Ctrl+u" => Some(text.as_str()),
                _ => None,
            })
            .collect();
        assert_eq!(
            ctrl_u,
            [
                "Half a page up",
                "Half a page up",
                "Delete to the start of the line",
                "Half a page up",
                "Half a page up",
                "Half a page up"
            ]
        );
        // The help's own keys, which scroll it as less does.
        assert!(has("Space, f", "A whole page down, as less's Space and f"));
        assert!(has("Ctrl+f, PgDn, Space", &fl!("help-page-down")));
        assert!(has("f j", &fl!("help-viewer-jobs")));
        let tips = &help.groups.last().unwrap().entries;
        assert_eq!(
            tips.last(),
            Some(&Entry::Point(fl!("help-tip-key-hints-list")))
        );
        assert!(tips.contains(&Entry::Point(fl!("help-tip-lists-jump"))));
    }

    #[test]
    fn the_fields_and_filters_of_the_dialogs_with_rows_list_their_keys_in_each_mode() {
        let help = help();
        let under = |title: &str| -> Vec<(String, String)> {
            all_entries(&help)
                .skip_while(|entry| **entry != Entry::Heading(title.to_owned()))
                .skip(1)
                .take_while(|entry| !matches!(entry, Entry::Heading(_)))
                .filter_map(|entry| match entry {
                    Entry::Keys { keys, text } => Some((keys.clone(), text.clone())),
                    _ => None,
                })
                .collect()
        };
        let row = |keys: &str, text: String| (keys.to_owned(), text);
        assert_eq!(
            under(&fl!("help-find-fields-normal")),
            [
                row("/", fl!("help-find-filter")),
                row("F3", fl!("help-find-view")),
                row("F4", fl!("help-find-edit")),
            ]
        );
        assert_eq!(
            under(&fl!("help-find-filtering")),
            [
                row("F3", fl!("help-find-view")),
                row("F4", fl!("help-find-edit")),
                row("Ctrl+PgDn", fl!("help-dialog-next-tab-insert")),
                row("Ctrl+PgUp", fl!("help-dialog-prev-tab-insert")),
                row("Tab, Ctrl+i", fl!("help-filter-next")),
                row("Shift+Tab", fl!("help-filter-prev")),
            ]
        );
        assert_eq!(
            under(&fl!("help-checksums-filtering")),
            [
                row("F3", fl!("help-checksums-view")),
                row("Tab, Ctrl+i", fl!("help-filter-next")),
                row("Shift+Tab", fl!("help-filter-prev")),
            ]
        );
    }

    #[test]
    fn every_mode_and_context_with_keys_of_its_own_has_a_section() {
        let keymap = Keymap::default();
        let listed: Vec<(Mode, Context)> = (Part::ALL.into_iter())
            .flat_map(Part::sections)
            .map(|(mode, context, _)| (mode, context))
            .collect();
        // An action that a section of its context in another mode lists with each of its
        // `keys`, saying the same, as the F-keys of the filter of a list are those of its rows.
        let elsewhere = |(mode, context), action, keys: &str| {
            listed.iter().any(|&(other, listed)| {
                let there = keymap.help(other, context);
                let has = |key| {
                    (there.iter()).any(|(bound, all)| {
                        *bound == action && all.split(", ").any(|each| each == key)
                    })
                };
                listed == context
                    && other != mode
                    && keys.split(", ").all(has)
                    && describe_in((other, context), action) == describe_in((mode, context), action)
            })
        };
        let mut missing = Vec::new();
        for &mode in Mode::ALL {
            for &context in Context::ALL {
                let place = (mode, context);
                let unlisted = (keymap.help(mode, context).into_iter()).any(|(action, keys)| {
                    describe_in(place, action).is_some() && !elsewhere(place, action, &keys)
                });
                if unlisted && !listed.contains(&place) {
                    missing.push(place);
                }
            }
        }
        assert_eq!(missing, []);
    }

    #[test]
    fn tips_have_titles_and_points_under_them() {
        let help = help();
        let tips = &help.groups.last().unwrap().entries;
        assert_eq!(
            headings(tips),
            [
                "Modes",
                "Counts and registers",
                "Lists",
                "Workspaces",
                "Command line",
                "Pull-down menu",
                "Dialogs",
                "Key hints"
            ]
        );
        // Each title has points, and a blank line goes before the next.
        for (index, entry) in tips.iter().enumerate() {
            match entry {
                Entry::Heading(_) => assert_matches!(tips[index + 1], Entry::Point(_)),
                Entry::Blank => assert_matches!(tips[index + 1], Entry::Heading(_)),
                Entry::Point(_) => {}
                entry => panic!("{entry:?}"),
            }
        }
        let theme = Theme::terminal();
        let lines: Vec<String> = point_lines("one two three four", 9, &theme)
            .into_iter()
            .map(|line| {
                line.spans
                    .iter()
                    .map(|span| span.content.as_ref())
                    .collect()
            })
            .collect();
        assert_eq!(lines, ["- one two", "  three", "  four"]);
    }

    #[test]
    fn groups_the_keys_by_part_of_the_app() {
        let help = help();
        let groups: Vec<(&str, Vec<&str>)> = help
            .groups
            .iter()
            .map(|group| (group.title.text.as_str(), headings(&group.entries)))
            .collect();
        assert_eq!(
            groups,
            [
                ("Everywhere", vec![]),
                ("Panels", vec!["Panels", "Panels in Visual mode"]),
                (
                    "Text fields",
                    vec![
                        "Text fields in Insert mode",
                        "Text fields in Normal mode",
                        "Text fields in Visual mode",
                        "Text fields of dialogs",
                        "Path fields",
                        "Completion list"
                    ]
                ),
                (
                    "Search and renaming",
                    vec![
                        "Quick search",
                        "Every field that searches, while it has the focus",
                        "Search of a whole tree, in its fields",
                        "Search of a whole tree, in its fields, in Normal mode",
                        "Search of a whole tree",
                        "Search of a whole tree, in the filter of what it found",
                        "Renaming in place",
                        "Renaming in place, in Normal mode"
                    ]
                ),
                (
                    "Command line",
                    vec![
                        "Command line",
                        "Command line in Normal mode",
                        "Command line in Visual mode",
                        "Command history"
                    ]
                ),
                (
                    "Lists and menus",
                    vec![
                        "Lists",
                        "The filter of a list",
                        "Location menu",
                        "Tab menu",
                        "Workspaces",
                        "Checksums of several files",
                        "Checksums of several files, in the filter"
                    ]
                ),
                (
                    "Menus and dialogs",
                    vec![
                        "Pull-down menu",
                        "Dialogs and help",
                        "The list of a combo box",
                        "This help"
                    ]
                ),
                ("Viewer", vec![]),
                (
                    "Tips",
                    vec![
                        "Modes",
                        "Counts and registers",
                        "Lists",
                        "Workspaces",
                        "Command line",
                        "Pull-down menu",
                        "Dialogs",
                        "Key hints"
                    ]
                ),
            ]
        );
        assert!(help.groups.iter().all(|group| !group.entries.is_empty()));
    }

    #[test]
    fn the_keys_of_a_context_with_groups_show_under_their_names() {
        let help = help();
        let subheadings = |title: &str| -> Vec<&str> {
            let group = help
                .groups
                .iter()
                .find(|group| group.title.text == title)
                .unwrap();
            group
                .entries
                .iter()
                .filter_map(|entry| match entry {
                    Entry::Subheading(title) => Some(title.as_str()),
                    _ => None,
                })
                .collect()
        };
        assert_eq!(
            subheadings("Panels"),
            [
                // Normal mode
                "Navigation",
                "Two panels",
                "Tabs",
                "Workspaces",
                "Options and sorting",
                "Marks and selection",
                "Long names",
                "Search",
                "Command line",
                "Go to",
                "Files",
                "Other",
                // Visual mode
                "Navigation",
                "Two panels",
                "Tabs",
                "Marks and selection",
                "Search",
                "Files",
                "Other",
            ]
        );
        assert_eq!(
            subheadings("Viewer"),
            ["Navigation", "Long lines", "Files", "Command line", "Other"]
        );
        assert_eq!(subheadings("Menus and dialogs"), Vec::<&str>::new());
        // Each comes after a heading or a blank line, right before its keys.
        for group in &help.groups {
            for (index, entry) in group.entries.iter().enumerate() {
                if let Entry::Subheading(title) = entry {
                    let before = index.checked_sub(1).map(|before| &group.entries[before]);
                    assert_matches!(
                        before,
                        None | Some(Entry::Heading(_) | Entry::Blank),
                        "{title}"
                    );
                    assert_matches!(group.entries[index + 1], Entry::Keys { .. }, "{title}");
                }
            }
        }
    }

    #[test]
    fn every_section_has_a_letter_of_its_own() {
        let letters: Vec<char> = sidebar(&help(), &Theme::terminal())
            .iter()
            .filter_map(Label::letter)
            .collect();
        assert_eq!(
            letters,
            ['a', 'k', 'e', 'p', 't', 's', 'c', 'l', 'm', 'v', 'i', 'r'],
            "one for each section, each its own"
        );
        let mut help = help();
        let mut terminal = Terminal::new(TestBackend::new(120, 30)).unwrap();
        terminal
            .draw(|frame| help.render(frame, frame.area(), &Theme::terminal()))
            .unwrap();
        let underlined: String = terminal
            .backend()
            .buffer()
            .content()
            .iter()
            .filter(|cell| cell.modifier.contains(ratatui::style::Modifier::UNDERLINED))
            .map(ratatui::buffer::Cell::symbol)
            .collect();
        assert_eq!(underlined, "AKEPTSCLMVir", "drawn apart");
    }

    #[test]
    fn alt_and_a_letter_show_its_section_with_the_keys_in_its_text() {
        let mut help = help();
        help.handle(action(Action::NextField));
        assert_eq!(help.focus, Focus::Sidebar);
        assert!(!help.handle(Resolved::Hotkey('v')));
        assert_eq!(
            (help.row, help.shown(), help.focus),
            (Row::Group(7), Row::Group(7), Focus::Text)
        );
        help.handle(Resolved::Hotkey('I'));
        assert_eq!(help.row, Row::Group(8));
        help.handle(Resolved::Hotkey('a'));
        assert_eq!((help.row, help.shown()), (Row::About, Row::About));
        help.handle(Resolved::Hotkey('k'));
        assert_eq!(
            (help.row, help.shown()),
            (Row::Group(8), Row::Group(8)),
            "the group of before"
        );
        help.handle(Resolved::Hotkey('z'));
        assert_eq!(
            (help.row, help.focus),
            (Row::Group(8), Focus::Text),
            "nothing has z"
        );
        assert!(!draw(&mut help, 120, 30).contains('&'));
    }

    #[test]
    fn opens_at_the_top_of_about_and_then_where_it_was_left() {
        let first = help();
        assert_eq!((first.row, first.shown()), (Row::About, Row::About));
        assert_eq!(first.focus, Focus::Text);
        assert_eq!(first.spot(), Spot::default());
        let mut help = on(7);
        draw(&mut help, 120, 30);
        help.handle(action(Action::PageDown));
        help.handle(action(Action::NextField));
        let spot = help.spot();
        let mut again = self::help().at(spot);
        assert_eq!(
            (again.row, again.shown(), again.focus, again.offset),
            (Row::Group(7), Row::Group(7), Focus::Sidebar, help.offset)
        );
        assert_eq!(draw(&mut again, 120, 30), draw(&mut help, 120, 30));
    }

    #[test]
    fn keys_is_a_title_over_its_groups_that_the_cursor_passes_over() {
        let mut help = on(7);
        help.handle(Resolved::Hotkey('a'));
        let mut help = self::help().at(help.spot());
        assert_eq!(help.row, Row::About);
        help.handle(Resolved::Hotkey('k'));
        assert_eq!((help.row, help.shown()), (Row::Group(7), Row::Group(7)));
        help.handle(action(Action::NextField));
        help.handle(action(Action::Home));
        help.handle(action(Action::Down));
        assert_eq!(help.row, Row::Group(0), "past Keys");
        help.handle(action(Action::Up));
        assert_eq!(help.row, Row::About);
        let screen = draw(&mut help, 120, 30);
        assert!(
            screen.contains(" Keys   ") && screen.contains("└─ Tips"),
            "{screen}"
        );
        assert!(
            !screen.contains('▸') && !screen.contains('▾'),
            "no fold: {screen}"
        );
    }

    #[test]
    fn the_branch_of_the_chosen_group_keeps_the_look_of_the_tree() {
        for theme in [Theme::mc_classic(), Theme::terminal()] {
            let mut help = on(1);
            for focus in [Focus::Text, Focus::Sidebar] {
                help.focus = focus;
                let mut terminal = Terminal::new(TestBackend::new(120, 26)).unwrap();
                terminal
                    .draw(|frame| help.render(frame, frame.area(), &theme))
                    .unwrap();
                let buffer = terminal.backend().buffer();
                let cells = |name: &str| {
                    let at = super::super::mouse::find(buffer, name);
                    let style = |x: u16| buffer[(x, at.y)].style();
                    (
                        [style(at.x - 1), style(at.x), style(at.x + 1)],
                        style(at.x + 3),
                    )
                };
                let (branch, name) = cells("├─ Panels");
                let (other_branch, other_name) = cells("├─ Everywhere");
                assert_eq!(branch, other_branch, "{focus:?}");
                assert_ne!(name, other_name, "the name stands out: {focus:?}");
            }
        }
    }

    #[test]
    fn groups_hang_on_branches_under_keys() {
        for glyphs in [&glyphs::Glyphs::NERD, &glyphs::Glyphs::PLAIN] {
            let texts = sidebar(&help(), &Theme::terminal().with_glyphs(glyphs));
            let rows: Vec<&str> = texts[2..].iter().map(|row| row.text.as_str()).collect();
            let (search_modes, groups) = rows.split_last().unwrap();
            let after = if glyphs.icons {
                format!(" {} Search modes ", categories::SEARCH)
            } else {
                " Search modes ".to_owned()
            };
            assert_eq!(*search_modes, after, "a section of its own, after them");
            let (last, others) = groups.split_last().unwrap();
            assert_eq!(*last, " └─ Tips ", "icons: {}", glyphs.icons);
            assert_eq!(others[0], " ├─ Everywhere ");
            assert!(
                others.iter().all(|row| row.starts_with(" ├─ ")),
                "{others:?}"
            );
        }
        // The longest group still fits with icons on a screen of 80 columns.
        let mut terminal = Terminal::new(TestBackend::new(80, 24)).unwrap();
        let theme = Theme::terminal().with_glyphs(&glyphs::Glyphs::NERD);
        terminal
            .draw(|frame| on(1).render(frame, frame.area(), &theme))
            .unwrap();
        let screen = terminal.backend().to_string();
        assert!(screen.contains(" Search and renaming │"), "{screen}");
    }

    #[test]
    fn a_search_keeps_what_matches_and_what_is_under_a_title_that_does() {
        let keys = |text: &str| Entry::Keys {
            keys: "k".to_owned(),
            text: text.to_owned(),
        };
        let entries = [
            Entry::Heading("A".to_owned()),
            Entry::Subheading("x".to_owned()),
            keys("one"),
            keys("two"),
            Entry::Blank,
            Entry::Subheading("y".to_owned()),
            keys("three"),
            Entry::Blank,
            Entry::Heading("B".to_owned()),
            keys("four"),
        ];
        let mut own = [false; 10];
        (own[3], own[8]) = (true, true);
        assert_eq!(keep(&entries, &own, false), [0, 1, 3, 4, 8, 9]);
        let mut own = [false; 10];
        own[6] = true;
        assert_eq!(
            keep(&entries, &own, false),
            [0, 5, 6],
            "no blank under a title"
        );
        assert_eq!(keep(&entries, &[false; 10], false), [] as [usize; 0]);
        let whole = keep(&entries, &[false; 10], true);
        assert_eq!(whole, (0..10).collect::<Vec<_>>(), "a section by its name");
    }

    #[test]
    fn slash_filters_the_sections_and_their_lines() {
        let mut help = on(1);
        help.handle(action(Action::QuickSearch));
        assert_eq!(
            (help.mode(), help.search()),
            (Mode::Insert, Some(Kind::HELP))
        );
        let screen = draw(&mut help, 120, 26);
        assert!(
            screen.contains("║ > ") && screen.contains(" About "),
            "the field, over all: {screen}"
        );
        for c in "page up".chars() {
            help.handle(Resolved::Insert(c));
        }
        assert_eq!(help.row, Row::Group(1), "the first match from Panels on");
        let rows = help.sidebar_rows();
        assert!(
            !rows.contains(&Row::About) && rows.contains(&Row::Group(7)),
            "{rows:?}"
        );
        let texts = kept_texts(&help);
        assert!(texts.contains(&"Navigation".to_owned()), "{texts:?}");
        assert!(
            (texts.iter())
                .filter(|text| text.starts_with("Ctrl"))
                .all(|text| text.to_lowercase().contains("page up")),
            "{texts:?}"
        );
        insta::assert_snapshot!(draw(&mut help, 120, 26));
        // A title that matches keeps all under it, and the name of a section all of it.
        let help = searching("navigation");
        assert!(
            kept_texts(&help)
                .iter()
                .any(|text| text.contains("One row up"))
        );
        let mut help = searching("tips");
        assert_eq!(help.row, Row::Group(8));
        assert_eq!(kept_texts(&help).len(), help.entries().len());
        // With no line of its own found, Enter shows that section whole.
        help.handle(action(Action::Confirm));
        assert_eq!((help.mode(), help.row), (Mode::Normal, Row::Group(8)));
        assert_eq!(help.kept(help.shown()), None);
    }

    #[test]
    fn keys_shows_a_group_that_the_search_keeps() {
        let mut help = help();
        help.handle(action(Action::QuickSearch));
        for c in "zoxide".chars() {
            help.handle(Resolved::Insert(c));
        }
        assert_eq!(help.row, Row::About);
        help.handle(action(Action::NormalMode));
        // Keys, as a click on it, goes to the group chosen last, Everywhere, which it filters out.
        help.choose(Row::Keys);
        assert_matches!(help.row, Row::Group(1..));
        assert!(!kept_texts(&help).is_empty(), "{:?}", help.shown());
    }

    #[test]
    fn what_matches_stands_out_after_wide_characters_too() {
        let mut buffer = Buffer::with_lines(["日本 page"]);
        let mut matcher = Input::new(Kind::HELP, Way::Plain).matcher("page");
        let style = Style::new().underlined();
        let area = buffer.area;
        highlight(&mut buffer, area, &mut matcher, style);
        let lit: Vec<u16> = (0..buffer.area.width)
            .filter(|&x| (buffer[(x, 0)].modifier).contains(ratatui::style::Modifier::UNDERLINED))
            .collect();
        assert_eq!(lit, [5, 6, 7, 8]);
    }

    #[test]
    fn a_regular_expression_from_the_start_finds_titles_after_their_marks() {
        let theme = Theme::mc_classic();
        let mut help = on(1);
        help.handle(action(Action::QuickSearch));
        help.handle(action(Action::SearchRegex));
        for c in "^(g g|Panels|Navigation)".chars() {
            help.handle(Resolved::Insert(c));
        }
        let mut terminal = Terminal::new(TestBackend::new(120, 26)).unwrap();
        terminal
            .draw(|frame| help.render(frame, frame.area(), &theme))
            .unwrap();
        let buffer = terminal.backend().buffer();
        let lit = |text, past| {
            let at = super::super::mouse::find(buffer, text);
            buffer[(at.x + past, at.y)].bg == theme.find_match.bg.unwrap()
        };
        assert!(lit("g g, Home", 0), "a row of keys");
        assert!(lit("# Panels", 2), "after the mark of a title");
        assert!(!lit("# Panels", 0), "not the mark");
        assert!(lit("## Navigation", 3), "after the mark of a group");
        assert!(!lit("## Navigation", 1), "not the mark of a group");
        // And the text of a tip, after its bullet.
        let mut help = on(8);
        help.handle(action(Action::QuickSearch));
        help.handle(action(Action::SearchRegex));
        for c in r"^Ctrl\+c closes".chars() {
            help.handle(Resolved::Insert(c));
        }
        terminal
            .draw(|frame| help.render(frame, frame.area(), &theme))
            .unwrap();
        let buffer = terminal.backend().buffer();
        let at = super::super::mouse::find(buffer, "Ctrl+c closes");
        assert_eq!(buffer[(at.x, at.y)].bg, theme.find_match.bg.unwrap());
    }

    #[test]
    fn about_that_stops_matching_leaves_the_cursor_on_a_section_that_does() {
        let mut about = About::new(build());
        about
            .report
            .set(Tool::Fd, says(Detected::Found("fd page".to_owned())));
        let mut help = Help::new(&Keymap::default(), &about);
        help.handle(action(Action::QuickSearch));
        for c in "page".chars() {
            help.handle(Resolved::Insert(c));
        }
        assert_eq!(help.row, Row::About);
        // A section still kept stays, though the line marked is elsewhere.
        help.choose(Row::Group(7));
        help.set_about(&about);
        assert_eq!(help.row, Row::Group(7));
        help.choose(Row::About);
        about.report.set(Tool::Fd, says(Detected::Missing));
        help.set_about(&about);
        assert_matches!(help.row, Row::Group(_));
        assert!(help.sidebar_rows().contains(&help.row), "{:?}", help.row);
    }

    #[test]
    fn a_match_that_about_gains_or_loses_leaves_the_mark_on_its_line() {
        let mut help = searching("page");
        help.handle(action(Action::Down));
        let (marked, count) = (help.search.marked(), help.search.found.len());
        let mut about = About::new(build());
        about
            .report
            .set(Tool::Fd, says(Detected::Found("fd page".to_owned())));
        help.set_about(&about);
        assert_eq!(help.search.found.len(), count + 1, "About matches now");
        assert_eq!(help.search.marked(), marked);
        about.report.set(Tool::Fd, says(Detected::Missing));
        help.set_about(&about);
        assert_eq!(help.search.marked(), marked);
        // A line that no longer matches gives the mark to the next one found, not the first.
        let page = |tool: &str| says(Detected::Found(format!("{tool} page")));
        about.report.set(Tool::Zoxide, page("zoxide"));
        about.report.set(Tool::Fd, page("fd"));
        let mut help = Help::new(&Keymap::default(), &about);
        help.handle(action(Action::QuickSearch));
        for c in "page".chars() {
            help.handle(Resolved::Insert(c));
        }
        help.handle(action(Action::Down));
        assert_eq!(help.search.current, 1);
        assert_eq!(help.search.marked().map(|at| at.section), Some(Row::About));
        about.report.set(Tool::Fd, says(Detected::Missing));
        help.set_about(&about);
        let next = help.search.found.iter().find(|at| at.section != Row::About);
        assert_eq!(help.search.marked().as_ref(), next);
    }

    #[test]
    fn says_why_the_search_keeps_nothing() {
        let mut help = searching("zqxj");
        assert_eq!(help.sidebar_rows(), [] as [Row; 0]);
        let screen = draw(&mut help, 120, 26);
        assert!(screen.contains("Nothing matches."), "{screen}");
        let mut help = on(1);
        help.handle(action(Action::QuickSearch));
        help.handle(action(Action::SearchRegex));
        help.handle(Resolved::Insert('('));
        let screen = draw(&mut help, 120, 26);
        assert!(screen.contains("Not a regular expression"), "{screen}");
        help.handle(action(Action::Down));
        help.handle(action(Action::Confirm));
        assert_eq!(help.mode(), Mode::Insert, "nothing to go to");
    }

    #[test]
    fn enter_goes_to_the_line_marked_in_the_whole_text_and_n_goes_on() {
        let mut help = searching("half a page");
        let first = help.search.marked().unwrap();
        assert_eq!(first.section, Row::Group(1));
        // Up and Down in the field mark the line found before and the next.
        let at = help.search.current;
        help.handle(action(Action::Down));
        assert_eq!(help.search.current, at + 1);
        help.handle(action(Action::Up));
        assert_eq!(help.search.current, at);
        help.handle(action(Action::Confirm));
        assert_eq!(help.mode(), Mode::Normal);
        assert_eq!(help.kept(help.shown()), None, "the whole text");
        assert!(!draw(&mut help, 120, 26).contains("║ > "));
        // n and N go round what it found, from section to section.
        let count = help.search.found.len();
        let mut sections = Vec::new();
        for _ in 0..count {
            help.handle(action(Action::NextMatch));
            sections.push(help.shown());
        }
        assert_eq!(help.search.marked(), Some(first), "round to the first");
        assert!(
            sections.contains(&Row::Group(7)),
            "the viewer: {sections:?}"
        );
        help.handle(action(Action::PrevMatch));
        assert_eq!(help.search.current, count - 1);
        assert_eq!(help.shown(), help.search.marked().unwrap().section);
        // `/` brings the field back, with its text, and what it keeps.
        help.handle(action(Action::QuickSearch));
        assert_eq!(help.search.field.text(), "half a page");
        assert!(help.kept(help.shown()).is_some());
    }

    #[test]
    fn the_line_marked_shows_in_the_colors_of_the_cursor_and_what_matches_stands_out() {
        let theme = Theme::mc_classic();
        let mut help = searching("quit");
        help.handle(action(Action::Confirm));
        let mut terminal = Terminal::new(TestBackend::new(120, 26)).unwrap();
        terminal
            .draw(|frame| help.render(frame, frame.area(), &theme))
            .unwrap();
        let buffer = terminal.backend().buffer();
        let keys = super::super::mouse::find(buffer, "Z Z, F10");
        let focused = Colors::plain(&theme).focused_style();
        assert_eq!(
            buffer[(keys.x, keys.y)].bg,
            focused.bg.unwrap(),
            "far down, in sight"
        );
        let row: String = (keys.x..buffer.area.right())
            .map(|x| buffer[(x, keys.y)].symbol())
            .collect();
        let quit = keys.x + u16::try_from(row.find("Quit").unwrap()).unwrap();
        assert_eq!(buffer[(quit, keys.y)].bg, theme.find_match.bg.unwrap());
        assert_eq!(buffer[(quit - 1, keys.y)].bg, focused.bg.unwrap());
        // With the focus on the sidebar, on the background of a cursor without it.
        help.handle(action(Action::NextField));
        assert_eq!(help.focus, Focus::Sidebar);
        terminal
            .draw(|frame| help.render(frame, frame.area(), &theme))
            .unwrap();
        let buffer = terminal.backend().buffer();
        let keys = super::super::mouse::find(buffer, "Z Z, F10");
        let idle = theme.dialog_cursor_inactive.bg.unwrap();
        assert_eq!(buffer[(keys.x, keys.y)].bg, idle, "the mark");
        assert_eq!(
            buffer[(keys.x, keys.y)].fg,
            theme.keys.fg.unwrap(),
            "its colors"
        );
        assert_eq!(buffer[(quit, keys.y)].bg, theme.find_match.bg.unwrap());
        // In the sidebar too.
        let mut help = searching("viewer");
        terminal
            .draw(|frame| help.render(frame, frame.area(), &theme))
            .unwrap();
        let buffer = terminal.backend().buffer();
        let viewer = super::super::mouse::find(buffer, "─ Viewer");
        assert_eq!(
            buffer[(viewer.x + 2, viewer.y)].bg,
            theme.find_match.bg.unwrap()
        );
    }

    #[test]
    fn esc_leaves_the_field_which_stays_while_it_has_text() {
        let mut help = on(1);
        help.handle(action(Action::QuickSearch));
        help.handle(action(Action::NormalMode));
        assert!(!help.filter_shows(), "empty, it goes");
        let mut help = searching("page");
        help.handle(action(Action::NormalMode));
        assert_eq!(help.mode(), Mode::Normal);
        assert!(help.filter_shows());
        assert!(draw(&mut help, 120, 26).contains("║ > page"));
        // A click on the field gives it the keys; one on a glyph at its end switches it.
        let click = |at| Pointer {
            press: Press::Click,
            at,
        };
        let field = help.search.drawn;
        assert_eq!(help.pointer(click(Position::new(field.x, field.y))), None);
        assert_eq!(help.mode(), Mode::Insert);
        let glyphs = help.search.glyphs.unwrap().left();
        let case = help.pointer(click(Position::new(glyphs + 1, field.y)));
        assert_eq!(case, Some(Action::CaseMode));
        let twice = Pointer {
            press: Press::DoubleClick,
            at: Position::new(glyphs + 1, field.y),
        };
        assert_eq!(help.pointer(twice), None, "the click before switched it");
        help.handle(action(Action::NormalMode));
        // Alt and a letter show a section whole, and Esc then closes the help.
        help.handle(Resolved::Hotkey('a'));
        assert_eq!((help.row, help.kept(Row::About)), (Row::About, None));
        assert!(help.handle(action(Action::Cancel)));
    }

    #[test]
    fn the_sidebar_chooses_sections_and_passes_over_keys() {
        let mut help = on(1);
        assert_eq!(help.row, Row::Group(1));
        help.handle(action(Action::NextField));
        assert_eq!(help.focus, Focus::Sidebar);
        help.handle(action(Action::Down));
        assert_eq!((help.row, help.shown()), (Row::Group(2), Row::Group(2)));
        // Left there does nothing; Up goes past Keys to About.
        help.handle(action(Action::Left));
        assert_eq!((help.row, help.focus), (Row::Group(2), Focus::Sidebar));
        help.handle(action(Action::Up));
        help.handle(action(Action::Up));
        assert_eq!(help.row, Row::Group(0));
        help.handle(action(Action::Up));
        assert_eq!((help.row, help.shown()), (Row::About, Row::About));
        help.handle(action(Action::End));
        assert_eq!(help.row, Row::SearchModes);
        // Right and Enter give the keys to the text.
        help.handle(action(Action::Right));
        assert_eq!(help.focus, Focus::Text);
        help.handle(action(Action::Left));
        assert!(!help.handle(action(Action::Confirm)));
        assert_eq!(help.focus, Focus::Text);
        // In the text, Left goes back to the sidebar, and Enter closes.
        help.handle(action(Action::Left));
        assert_eq!(help.focus, Focus::Sidebar);
        help.handle(action(Action::Home));
        assert_eq!(help.row, Row::About);
        help.handle(action(Action::NextField));
        assert!(help.handle(action(Action::Confirm)));
        assert!(help.handle(action(Action::Cancel)));
    }

    #[test]
    fn another_section_shows_from_its_top() {
        let mut help = on(1);
        draw(&mut help, 100, 20);
        help.handle(action(Action::PageDown));
        let offset = help.offset;
        assert!(offset > 0);
        // Keys goes to the group shown, where it was.
        help.handle(Resolved::Hotkey('k'));
        assert_eq!((help.row, help.offset), (Row::Group(1), offset));
        help.handle(action(Action::Left));
        help.handle(action(Action::Down));
        assert_eq!(help.offset, 0);
    }

    #[test]
    fn scrolls_within_its_rows_and_closes() {
        let mut help = on(1);
        let top = draw(&mut help, 100, 20);
        assert!(top.contains("Panels"), "{top}");
        assert!(top.contains("% ") && top.contains('█'), "{top}");
        assert!(!help.handle(action(Action::PageDown)));
        assert_ne!(draw(&mut help, 100, 20), top);
        help.handle(action(Action::End));
        let bottom = draw(&mut help, 100, 20);
        assert!(bottom.contains("Make a directory"), "{bottom}");
        assert!(
            !bottom.contains("EOF") && bottom.contains(" (END) "),
            "no line after the text, and the frame says it ends: {bottom}"
        );
        for key in [
            Action::Down,
            Action::PageDown,
            Action::HalfPageDown,
            Action::WindowDown,
        ] {
            help.handle(action(key));
            assert_eq!(draw(&mut help, 100, 20), bottom, "{key:?} stops at the end");
        }
        // The bar is at the bottom with the last line of text, just above the arrow down.
        let bar_at_bottom = |screen: &str| {
            let rows: Vec<&str> = screen.lines().collect();
            let frame = rows.iter().position(|row| row.contains('╚')).unwrap();
            let edge = |row: &str| row.trim_end_matches(['"', ' ']).chars().last();
            edge(rows[frame - 1]) == Some('▼') && edge(rows[frame - 2]) == Some('█')
        };
        assert!(bar_at_bottom(&bottom), "{bottom}");
        help.handle(action(Action::Up));
        let above = draw(&mut help, 100, 20);
        assert!(!above.contains(" (END) "), "{above}");
        assert!(!bar_at_bottom(&above), "{above}");
        help.handle(action(Action::Home));
        assert_eq!(draw(&mut help, 100, 20), top);
        assert!(help.handle(action(Action::Cancel)));
        assert!(help.handle(action(Action::Confirm)));
    }

    #[test]
    fn the_sidebar_scrolls_the_text_by_the_keys_it_does_not_take() {
        let mut help = on(1);
        draw(&mut help, 100, 20);
        help.handle(action(Action::NextField));
        help.handle(action(Action::WindowDown));
        assert!(help.offset > 0);
        assert_eq!(help.row, Row::Group(1));
        let offset = help.offset;
        help.wheel(Action::Down);
        assert_eq!(help.offset, offset + 1, "the wheel scrolls the text");
        assert_eq!(help.row, Row::Group(1));
    }

    #[test]
    fn scrolls_as_its_scroll_bar_is_pressed_and_dragged() {
        let mut help = on(1);
        let top = draw(&mut help, 100, 20);
        let bar = help.bar().unwrap();
        help.scroll(Scroll::By(Motion::PageDown));
        assert_eq!(help.offset, help.page - 2, "the page less vim's two rows");
        help.scroll(Scroll::To(bar.dragged(0, u16::MAX)));
        assert_eq!(
            help.offset,
            help.rows - help.page,
            "the last line of text at the bottom"
        );
        help.scroll(Scroll::To(usize::MAX));
        draw(&mut help, 100, 20);
        assert_eq!(
            help.offset,
            help.rows - help.page,
            "no further than the end"
        );
        help.scroll(Scroll::To(0));
        assert_eq!(draw(&mut help, 100, 20), top);
    }

    #[test]
    fn clicks_choose_sections_and_keys_the_group_chosen_last() {
        let mut help = on(1);
        let screen = draw(&mut help, 120, 30);
        let at = |text: &str| {
            let (y, row) = screen
                .lines()
                .enumerate()
                .find(|(_, row)| row.contains(text))
                .unwrap();
            let x = row[..row.find(text).unwrap()].chars().count() - 1;
            Position::new(u16::try_from(x).unwrap(), u16::try_from(y).unwrap())
        };
        let click = |at| Pointer {
            press: Press::Click,
            at,
        };
        help.pointer(click(at(" Viewer ")));
        assert_eq!((help.row, help.focus), (Row::Group(7), Focus::Sidebar));
        help.pointer(click(at(" About ")));
        assert_eq!(help.row, Row::About);
        help.pointer(click(at(" Keys  ")));
        assert_eq!((help.row, help.shown()), (Row::Group(7), Row::Group(7)));
        help.pointer(click(Position::new(80, 15)));
        assert_eq!(help.focus, Focus::Text);
    }

    #[test]
    fn takes_a_share_of_the_screen() {
        let mut help = on(1);
        let screen = draw(&mut help, 160, 40);
        // 80% of 160 columns and of 40 rows.
        assert_eq!(window::frame_size(&screen), (128, 32), "{screen}");
        assert!(
            screen.contains("Open the directory under the cursor"),
            "{screen}"
        );
    }

    #[test]
    fn titles_follow_a_faint_mark_as_deep_as_they_are_and_keys_have_a_color_of_their_own() {
        use ratatui::style::Modifier;
        let theme = Theme::mc_classic();
        let mut terminal = Terminal::new(TestBackend::new(120, 26)).unwrap();
        let mut help = on(1);
        terminal
            .draw(|frame| help.render(frame, frame.area(), &theme))
            .unwrap();
        let buffer = terminal.backend().buffer();
        let find = |text| super::super::mouse::find(buffer, text);
        let (mark, group, keys) = (find("# Panels"), find("## Navigation"), find("k, Up"));
        // The marks say how deep: nothing goes in.
        assert_eq!((group.x, keys.x), (mark.x, mark.x));
        for at in [(mark.x, mark.y), (group.x, group.y), (group.x + 1, group.y)] {
            assert_eq!(buffer[at].fg, theme.dialog_bracket.fg.unwrap());
        }
        assert_ne!(theme.dialog_bracket.fg, theme.dialog_title.fg);
        // No band: the row is the dialog's past the title.
        assert_eq!(buffer[(mark.x + 40, mark.y)].bg, theme.dialog.bg.unwrap());
        let title = (mark.x + 2, mark.y);
        let subheading = (group.x + 3, group.y);
        for at in [title, subheading] {
            assert_eq!(buffer[at].fg, theme.dialog_title.fg.unwrap());
            assert!(buffer[at].modifier.contains(Modifier::BOLD));
        }
        assert_eq!(buffer[(keys.x, keys.y)].fg, theme.keys.fg.unwrap());
        assert_ne!(theme.keys.fg, theme.dialog_title.fg);

        let keys = || Entry::Keys {
            keys: String::new(),
            text: String::new(),
        };
        let title = || Entry::Heading(String::new());
        let subheading = || Entry::Subheading(String::new());
        // A group is as deep as the titles over it make it.
        assert_eq!(levels(&[subheading(), keys()]), [1, 0]);
        assert_eq!(
            levels(&[title(), keys(), subheading(), keys(), title()]),
            [1, 0, 2, 0, 1]
        );
    }

    #[test]
    fn draws_keys_and_what_they_do() {
        let mut help = on(1);
        insta::assert_snapshot!(draw(&mut help, 120, 26));
    }

    #[test]
    fn draws_the_tips() {
        let mut help = on(8);
        insta::assert_snapshot!(draw(&mut help, 120, 40));
    }

    #[test]
    fn search_modes_is_a_section_after_keys_that_says_what_each_glyph_means() {
        let mut help = on(8);
        help.handle(Resolved::Hotkey('r'));
        assert_eq!((help.shown(), help.focus), (Row::SearchModes, Focus::Text));
        assert_eq!(help.title(), "Help · Search modes");
        assert_eq!(self::help().at(help.spot()).row, Row::SearchModes);
        // Each glyph, by `ui.icons`, in a column of its own before what it means.
        let text = |glyphs| -> Vec<String> {
            let theme = Theme::terminal().with_glyphs(glyphs);
            (help.lines(100, &theme).into_iter())
                .map(|(.., line)| line.to_string())
                .collect()
        };
        let plain = text(&glyphs::Glyphs::PLAIN);
        for start in [
            "=  Plain:",
            "~  fzf:",
            ".* Regular",
            "*  Shell",
            "Aa Smart",
            "AA Match",
        ] {
            assert!(
                plain.iter().any(|line| line.starts_with(start)),
                "{start}: {plain:?}"
            );
        }
        let nerd = text(&glyphs::Glyphs::NERD);
        let modes = glyphs::Glyphs::NERD.search_modes;
        let cases = glyphs::Glyphs::NERD.case_modes;
        for start in [
            format!("{} fzf:", modes.fzf),
            format!("{} Smart", cases.smart),
        ] {
            assert!(
                nerd.iter().any(|line| line.starts_with(&start)),
                "{start}: {nerd:?}"
            );
        }
        // The search finds its lines, and goes there; what it finds stands out past the glyph.
        let mut help = searching("^fzf:");
        assert!(help.search.found.is_empty(), "plain text");
        help.handle(action(Action::SearchRegex));
        assert_eq!(help.row, Row::SearchModes);
        let marked = help.search.marked().unwrap();
        assert_eq!(
            help.entries()[marked.entry],
            Entry::Way(Way::Fzf, fl!("help-modes-fzf"))
        );
        let theme = Theme::mc_classic();
        let mut terminal = Terminal::new(TestBackend::new(120, 40)).unwrap();
        terminal
            .draw(|frame| help.render(frame, frame.area(), &theme))
            .unwrap();
        let buffer = terminal.backend().buffer();
        let at = super::super::mouse::find(buffer, "fzf: the letters");
        assert_eq!(buffer[(at.x, at.y)].bg, theme.find_match.bg.unwrap());
    }

    #[test]
    fn draws_the_search_modes() {
        let mut help = help();
        help.handle(Resolved::Hotkey('r'));
        insta::assert_snapshot!(draw(&mut help, 120, 50));
    }

    /// ADR 0133.
    #[test]
    fn says_what_the_app_is_as_the_readme_and_the_packages_do() {
        let description = fl!("help-about-description");
        assert_eq!(description, env!("CARGO_PKG_DESCRIPTION"));
        let unarticled = description.strip_prefix("A ").unwrap();
        let short =
            "Two-panel terminal file manager where SFTP hosts work just like the local disk";
        // The packages leave out the middle, for the 80 characters of Homebrew.
        assert_eq!(
            format!("{}.", short.to_lowercase()),
            unarticled
                .replace(" for macOS and Linux, written in Rust,", "")
                .to_lowercase()
        );
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
        for (path, says) in [
            ("README.md", description.as_str()),
            ("packaging/tarball/README.md", &description),
            ("docs/architecture.md", unarticled),
            ("packaging/homebrew/noon-commander.rb.in", short),
            ("packaging/aur/noon-commander/PKGBUILD.in", short),
            ("packaging/aur/noon-commander-bin/PKGBUILD.in", short),
            ("packaging/aur/noon-commander-git/PKGBUILD.in", short),
        ] {
            let text = std::fs::read_to_string(root.join(path)).unwrap();
            assert!(text.contains(says), "{path} says it otherwise");
        }
    }

    #[test]
    fn draws_what_the_app_is_and_where_it_keeps_its_files() {
        let report = Report {
            build: build(),
            system: System {
                os: Some("macOS 26.0".to_owned()),
                kernel: Some("Darwin 25.0.0".to_owned()),
                arch: None,
            },
            terminal: about::Terminal {
                program: Some("kitty 0.35.2".to_owned()),
                term: Some("xterm-kitty".to_owned()),
                multiplexer: "tmux",
                colors: ColorDepth::TrueColor,
                keyboard: Keyboard::Kitty,
            },
            editor: Program {
                version: Detected::Found("nvim -p".to_owned()),
                path: Detected::Found("/usr/bin/nvim".to_owned()),
            },
            zoxide: Program {
                version: Detected::Missing,
                path: Detected::Missing,
            },
            ripgrep: Program {
                version: Detected::Found("ripgrep 15.2.0".to_owned()),
                path: Detected::Found("/opt/homebrew/bin/rg".to_owned()),
            },
            fd: Program {
                version: Detected::Found("fd 10.5.0".to_owned()),
                path: Detected::Found("/home/me/.cargo/bin/fd".to_owned()),
            },
            diff: Program {
                version: Detected::Found("diff (GNU diffutils) 3.10".to_owned()),
                path: Detected::Found("/usr/bin/diff".to_owned()),
            },
            language: Some("en-US".to_owned()),
            formats: Some("iso".to_owned()),
        };
        let about = About {
            report,
            files: Some(Files {
                home: PathBuf::from("/home/me"),
                config: PathBuf::from("/home/me/.config/noc/config.toml"),
                hosts: PathBuf::from("/home/me/.config/noc/hosts.toml"),
                workspaces: PathBuf::from("/home/me/.local/share/noc/workspaces.toml"),
                history: PathBuf::from("/home/me/.local/state/noc/history.toml"),
                recent: PathBuf::from("/home/me/.local/state/noc/recent.toml"),
                log: Ok(PathBuf::from("/var/log/noc/noc.log")),
            }),
        };
        let mut help = Help::new(&Keymap::default(), &about);
        help.handle(action(Action::NextField));
        help.handle(action(Action::Home));
        insta::assert_snapshot!(draw(&mut help, 120, 68));
    }

    #[test]
    fn says_why_there_is_no_log() {
        let about = About {
            files: Some(Files {
                home: PathBuf::from("/home/me"),
                config: PathBuf::from("/home/me/.config/noc/config.toml"),
                hosts: PathBuf::from("/home/me/.config/noc/hosts.toml"),
                workspaces: PathBuf::from("/home/me/.local/share/noc/workspaces.toml"),
                history: PathBuf::from("/home/me/.local/state/noc/history.toml"),
                recent: PathBuf::from("/home/me/.local/state/noc/recent.toml"),
                log: Err("Permission denied\x1b[2J".to_owned()),
            }),
            ..About::new(Build::current())
        };
        let log = about_entries(&about)
            .into_iter()
            .find_map(|entry| match entry {
                Entry::Fact { name, value } if name == "Log" => Some(value),
                _ => None,
            });
        assert_eq!(
            log.as_deref(),
            Some("none: Permission denied?[2J"),
            "{log:?}"
        );
    }
}
