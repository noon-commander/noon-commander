//! The Configuration dialog (Tools → Configuration…): the settings of `config.toml`, by
//! category. Categories are listed on the left, each with an icon and a digit, 1 for the first,
//! that Alt and it show; the settings of the chosen one are on the right, each with a letter
//! that Alt and it act on, and scroll, with a scroll bar, when they do not fit. There is no OK:
//! every change takes effect as it is made, a text field's when the cursor leaves it.

use std::path::{Path, PathBuf};
use std::str::FromStr;

use noc_config::{
    Borders, Config, DiffTool, LogLevel, MenuBar, Pause, Run, RunError, SearchMode, TabBar,
    UiConfig, Wheel,
};
use noc_scroll::Motion;
use noc_scroll::scrollbar::{self, Bar};
use noc_vars::VarsError;
use ratatui::Frame;
use ratatui::layout::{Position, Rect};
use ratatui::style::Modifier;
use ratatui::text::{Line, Span};

use super::cells::{self, Align};
use super::combo_box::{ComboBox, ComboEvent};
use super::dialog::Field;
use super::edit::Registers;
use super::glyphs::{self, categories};
use super::keymap::{Action, Context, Mode, Resolved, Typed};
use super::label::{self, Label};
use super::mouse::{Pointer, Press, Scroll};
use super::sidebar::{self, Sidebar};
use super::theme::Theme;
use super::window::{self, Callout, Colors, draw_box, draw_separator, right_frame};
use crate::i18n::fl;

/// Cells between a setting's name and its value.
const LABEL_GAP: usize = 2;
/// Lines reserved for the hint, more for a callout that wraps.
const HINT_ROWS: u16 = 2;

/// Which setting of `config.toml` a row shows.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Key {
    Language,
    Formats,
    Theme,
    Borders,
    Icons,
    ShowHidden,
    NaturalSort,
    HighlightChanges,
    DefaultSearchMode,
    Mouse,
    Wheel,
    TerminalTitle,
    Hints,
    HintsDelay,
    MenuBar,
    TabBar,
    AnimateWindows,
    Spinners,
    FadeChanges,
    AtomicUpload,
    ParallelJobs,
    SshProgram,
    SshConfigFile,
    SshArgs,
    Multiplex,
    SftpTimeout,
    HideHosts,
    HideVolumes,
    ZoxideRecord,
    ZoxideProgram,
    Run,
    HistorySize,
    Pause,
    SearchProgram,
    FdProgram,
    MaxResults,
    MaxPerFile,
    SearchDelay,
    ViewerPart,
    ViewerHostPart,
    ViewerWindow,
    Editor,
    EditLarge,
    DiffTool,
    DiffSplit,
    DiffSyntaxTheme,
    LogLevel,
    LogFilter,
    LogKeep,
}

/// A value and how it is edited.
#[derive(Debug)]
enum Value {
    /// A check box.
    Toggle(bool),
    /// One of `values`, as `config.toml` writes them, in a combo box of their texts.
    // Boxed: a combo box holds its list too.
    Choice {
        values: Vec<String>,
        combo: Box<ComboBox>,
    },
    /// A text field, and the text it had when it was last applied; lists are words in it,
    /// see [`split_words`].
    // Boxed: a field holds a whole editor.
    Text { field: Box<Field>, applied: String },
}

#[derive(Debug)]
struct Setting {
    key: Key,
    /// Its name, with the letter that Alt and it act on.
    label: Label,
    /// What it does, below the settings while it has the cursor.
    hint: String,
    value: Value,
    /// Takes effect after a restart.
    restart: bool,
}

impl Setting {
    fn new(key: Key, (label, hint): (String, String), value: Value) -> Self {
        Self {
            key,
            label: Label::parse(&label),
            hint,
            value,
            restart: false,
        }
    }

    /// Switches a check box, or opens the list of a combo box.
    fn toggle(&mut self) {
        match &mut self.value {
            Value::Toggle(on) => *on = !*on,
            Value::Choice { combo, .. } => combo.open(),
            Value::Text { .. } => {}
        }
    }

    /// Takes the next choice, or the one before, without the list.
    fn cycle(&mut self, forward: bool) -> bool {
        let Value::Choice { combo, .. } = &mut self.value else {
            return false;
        };
        combo.cycle(forward);
        true
    }

    fn on(&self) -> bool {
        matches!(self.value, Value::Toggle(true))
    }

    /// The value in `config.toml` of a choice or a text.
    fn text(&self) -> &str {
        match &self.value {
            Value::Choice { values, combo } => {
                values.get(combo.chosen()).map_or("", String::as_str)
            }
            Value::Text { field, .. } => field.text(),
            Value::Toggle(_) => "",
        }
    }

    /// Writes the value into `config`, or says why it is not valid.
    fn apply(&self, config: &mut Config) -> Result<(), String> {
        let text = self.text();
        let (ui, transfer) = (&mut config.ui, &mut config.transfer);
        match self.key {
            Key::Language => {
                let language = text.trim();
                if !crate::i18n::is_valid_language(language) {
                    let text = cells::sanitize(language.as_bytes());
                    return Err(fl!("config-language-invalid", text = text));
                }
                language.clone_into(&mut ui.language);
            }
            Key::Formats => {
                let formats = text.trim();
                if !noc_locale::is_valid(formats) {
                    let text = cells::sanitize(formats.as_bytes());
                    return Err(fl!("config-formats-invalid", text = text));
                }
                formats.clone_into(&mut ui.formats);
            }
            Key::Theme => text.clone_into(&mut ui.theme),
            Key::Borders => {
                ui.borders = match text {
                    "single" => Borders::Single,
                    _ => Borders::Double,
                };
            }
            Key::Icons => ui.icons = self.on(),
            Key::ShowHidden => ui.show_hidden = self.on(),
            Key::NaturalSort => ui.natural_sort = self.on(),
            Key::HighlightChanges => ui.highlight_changes = self.on(),
            Key::DefaultSearchMode => {
                ui.default_search_mode = match text {
                    "plain" => SearchMode::Plain,
                    "regex" => SearchMode::Regex,
                    _ => SearchMode::Fzf,
                };
            }
            Key::Mouse => ui.mouse = self.on(),
            Key::Wheel => {
                ui.wheel = Wheel::parse(text.trim()).ok_or_else(|| {
                    let text = cells::sanitize(text.as_bytes());
                    fl!("config-wheel-invalid", text = text, most = Wheel::MAX_LINES)
                })?;
            }
            Key::TerminalTitle => ui.terminal_title = self.on(),
            Key::Hints => ui.which_key = self.on(),
            Key::HintsDelay
            | Key::ParallelJobs
            | Key::HistorySize
            | Key::MaxResults
            | Key::MaxPerFile
            | Key::SearchDelay
            | Key::ViewerPart
            | Key::ViewerHostPart
            | Key::ViewerWindow
            | Key::EditLarge
            | Key::LogKeep => self.apply_number(config)?,
            Key::MenuBar => {
                ui.menu_bar = match text {
                    "always" => MenuBar::Always,
                    _ => MenuBar::OnDemand,
                };
            }
            Key::TabBar => {
                ui.tab_bar = match text {
                    "frame" => TabBar::Frame,
                    _ => TabBar::Line,
                };
            }
            Key::AnimateWindows => config.animations.windows = self.on(),
            Key::Spinners => config.animations.spinners = self.on(),
            Key::FadeChanges => config.animations.changes = self.on(),
            Key::AtomicUpload => transfer.atomic_upload = self.on(),
            Key::DiffTool | Key::DiffSplit | Key::DiffSyntaxTheme => self.apply_diff(config),
            Key::SshProgram | Key::ZoxideProgram | Key::SearchProgram | Key::FdProgram => {
                self.apply_program(config);
            }
            Key::SshConfigFile | Key::SshArgs | Key::Multiplex | Key::SftpTimeout => {
                self.apply_ssh(config)?;
            }
            Key::Editor => config.edit.editor = split_words(text),
            Key::HideHosts => config.discovery.hide = split_words(text),
            Key::HideVolumes => config.volumes.hide = split_words(text),
            Key::ZoxideRecord => config.zoxide.record = self.on(),
            Key::Run => config.shell.run = run_of(text)?,
            Key::Pause => {
                config.shell.pause = match text {
                    "on-error" => Pause::OnError,
                    "never" => Pause::Never,
                    _ => Pause::Always,
                };
            }
            Key::LogLevel | Key::LogFilter => self.apply_log(config)?,
        }
        Ok(())
    }

    /// Writes the level or the filter of the log into `config`, or says why the filter is not
    /// valid.
    fn apply_log(&self, config: &mut Config) -> Result<(), String> {
        let text = self.text();
        if self.key == Key::LogLevel {
            config.log.level = LOG_LEVELS
                .into_iter()
                .find(|level| level.as_str() == text)
                .unwrap_or_default();
            return Ok(());
        }
        let mut log = config.log.clone();
        text.trim().clone_into(&mut log.filter);
        crate::logging::filter(&log).map_err(|reason| {
            let text = cells::sanitize(log.filter.as_bytes());
            let reason = cells::sanitize(reason.as_bytes());
            fl!("config-log-filter-invalid", text = text, reason = reason)
        })?;
        config.log = log;
        Ok(())
    }

    /// Writes a setting of `[diff]` into `config`.
    fn apply_diff(&self, config: &mut Config) {
        let diff = &mut config.diff;
        match self.key {
            Key::DiffTool => {
                diff.tool = match self.text() {
                    "diff" => DiffTool::Diff,
                    "delta" => DiffTool::Delta,
                    _ => DiffTool::Auto,
                };
            }
            Key::DiffSplit => diff.split = self.on(),
            _ => self.text().trim().clone_into(&mut diff.syntax_theme),
        }
    }

    /// Writes a program into `config`; empty, Noon Commander finds it.
    fn apply_program(&self, config: &mut Config) {
        let program = match self.key {
            Key::SshProgram => &mut config.ssh.program,
            Key::ZoxideProgram => &mut config.zoxide.program,
            Key::SearchProgram => &mut config.search.program,
            _ => &mut config.search.fd,
        };
        *program = PathBuf::from(self.text().trim());
    }

    /// Writes a number into `config`, or says why the text is not one.
    fn apply_number(&self, config: &mut Config) -> Result<(), String> {
        let text = self.text();
        match self.key {
            Key::HintsDelay => {
                config.ui.which_key_delay_ms = number(text, |text| {
                    fl!("config-which-key-delay-invalid", text = text)
                })?;
            }
            Key::ParallelJobs => {
                config.transfer.parallel_jobs = number(text, |text| {
                    fl!("config-parallel-jobs-invalid", text = text)
                })?;
            }
            Key::HistorySize => {
                config.shell.history_size =
                    number(text, |text| fl!("config-history-size-invalid", text = text))?;
            }
            Key::MaxResults => {
                config.search.max_results =
                    number(text, |text| fl!("config-max-results-invalid", text = text))?;
            }
            Key::MaxPerFile => {
                config.search.max_per_file =
                    number(text, |text| fl!("config-max-per-file-invalid", text = text))?;
            }
            Key::SearchDelay => {
                config.search.delay_ms = number(text, |text| {
                    fl!("config-search-delay-invalid", text = text, most = u16::MAX)
                })?;
            }
            Key::ViewerPart => {
                config.viewer.part_mib =
                    number(text, |text| fl!("config-viewer-part-invalid", text = text))?;
            }
            Key::ViewerHostPart => {
                config.viewer.host_part_kib = number(text, |text| {
                    fl!("config-viewer-host-part-invalid", text = text)
                })?;
            }
            Key::ViewerWindow => {
                config.viewer.window_mib = number(text, |text| {
                    fl!("config-viewer-window-invalid", text = text)
                })?;
            }
            Key::EditLarge => {
                config.edit.large_mib =
                    number(text, |text| fl!("config-edit-large-invalid", text = text))?;
            }
            Key::LogKeep => {
                config.log.keep_days = number(text, |text| {
                    fl!("config-log-keep-days-invalid", text = text, most = u16::MAX)
                })?;
            }
            _ => {}
        }
        Ok(())
    }

    /// Writes a setting of `[ssh]` into `config`, or says why it is not valid.
    fn apply_ssh(&self, config: &mut Config) -> Result<(), String> {
        let (text, ssh) = (self.text(), &mut config.ssh);
        match self.key {
            Key::SshConfigFile => ssh.config_file = PathBuf::from(text.trim()),
            Key::SshArgs => {
                let args = split_words(text);
                noc_ssh::args::validate(&args).map_err(|error| {
                    let reason = cells::sanitize(error.to_string().as_bytes());
                    fl!("config-ssh-args-invalid", reason = reason)
                })?;
                ssh.args = args;
            }
            Key::Multiplex => ssh.multiplex = self.on(),
            Key::SftpTimeout => {
                ssh.sftp_timeout_secs = number(text, |text| {
                    fl!("config-sftp-timeout-invalid", text = text, most = u16::MAX)
                })?;
            }
            _ => {}
        }
        Ok(())
    }
}

/// `text` as a number, or the message that `invalid` gives for it, made terminal-safe.
fn number<T: FromStr>(text: &str, invalid: impl FnOnce(String) -> String) -> Result<T, String> {
    text.trim()
        .parse()
        .map_err(|_| invalid(cells::sanitize(text.as_bytes())))
}

#[derive(Debug)]
struct Category {
    /// A Nerd Font glyph.
    icon: &'static str,
    title: String,
    settings: Vec<Setting>,
}

/// Where the keys go.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Focus {
    Sidebar,
    /// The setting under the cursor in the chosen category.
    Settings,
}

/// What a key did to the dialog.
#[derive(Debug, Default, PartialEq, Eq)]
pub(crate) struct ConfigEvent {
    /// The settings changed: from what they were to what they are, both as `config.toml`
    /// writes them, with `~` in paths.
    pub(crate) change: Option<(Config, Config)>,
    /// The dialog closes.
    pub(crate) closed: bool,
}

/// The Configuration dialog.
#[derive(Debug)]
pub(crate) struct Configuration {
    categories: Vec<Category>,
    /// The chosen category.
    category: usize,
    focus: Focus,
    /// The setting under the cursor, in the chosen category.
    row: usize,
    /// First row on screen, and rows on screen at the last render.
    offset: usize,
    page: usize,
    icons: bool,
    /// The settings as they were last applied, as `config.toml` writes them.
    applied: Config,
    /// Why the text field under the cursor cannot be applied, shown in place of its hint.
    error: Option<String>,
    /// Where the last render drew the categories and the settings, for the mouse.
    drawn: Drawn,
}

/// Where the categories and the settings were drawn.
#[derive(Debug, Default)]
struct Drawn {
    /// The categories shown, by their index.
    categories: Vec<(usize, Rect)>,
    /// The settings shown, by their rows: each row, and its value.
    settings: Vec<(usize, Rect, Rect)>,
    /// Their scroll bar, if they do not fit.
    bar: Option<Bar>,
}

/// The values of a choice with their texts; `current` is chosen, and added if it is not
/// among them. The texts have no letters: the settings have them.
fn choice(options: &[(&str, String)], current: &str) -> Value {
    let mut values: Vec<String> = options
        .iter()
        .map(|(value, _)| (*value).to_owned())
        .collect();
    let mut texts: Vec<String> = options
        .iter()
        .map(|(_, text)| label::escape(text))
        .collect();
    let chosen = values
        .iter()
        .position(|value| value == current)
        .unwrap_or_else(|| {
            values.push(current.to_owned());
            texts.push(label::escape(current));
            values.len() - 1
        });
    let combo = Box::new(ComboBox::new(&texts, chosen));
    Value::Choice { values, combo }
}

fn text(value: &str) -> Value {
    Value::Text {
        field: Box::new(Field::normal(value)),
        applied: value.to_owned(),
    }
}

/// A path as the field shows it: under `home`, from `~`, as `config.toml` may write it.
fn path_text(path: &Path, home: &Path) -> Value {
    text(&from_home(path, home))
}

/// `path` under `home` from `~`, as `config.toml` may write it.
fn from_home(path: &Path, home: &Path) -> String {
    match path.strip_prefix(home) {
        Ok(rest) if rest.is_empty() => "~".to_owned(),
        Ok(rest) => format!("~/{}", rest.to_string_lossy()),
        Err(_) => path.to_string_lossy().into_owned(),
    }
}

/// The words of `edit.editor` as the field shows them, the program as [`path_text`] does.
fn editor_text(words: &[String], home: &Path) -> Value {
    let mut words = words.to_vec();
    if let Some(program) = words.first_mut() {
        *program = from_home(Path::new(program), home);
    }
    text(&join_words(&words))
}

/// The words of a list typed in a field: separated by spaces, with `"…"` around a word that
/// has spaces and `\` before a character to take it as it is, as a shell reads them.
fn split_words(text: &str) -> Vec<String> {
    let mut words = Vec::new();
    let mut word: Option<String> = None;
    let mut quoted = false;
    let mut chars = text.chars();
    while let Some(c) = chars.next() {
        match c {
            '\\' => {
                if let Some(next) = chars.next() {
                    word.get_or_insert_with(String::new).push(next);
                }
            }
            '"' => {
                quoted.toggle();
                word.get_or_insert_with(String::new);
            }
            c if c.is_whitespace() && !quoted => words.extend(word.take()),
            c => word.get_or_insert_with(String::new).push(c),
        }
    }
    words.extend(word);
    words
}

/// What runs a command of the command line, `shell.run` or a host's `run`, as a field shows it.
pub(crate) fn run_text(run: &Run) -> String {
    join_words(&Vec::<String>::from(run.clone()))
}

/// What runs a command of the command line, from its words typed in a field, or why they do
/// not name one.
pub(crate) fn run_of(text: &str) -> Result<Run, String> {
    Run::try_from(split_words(text)).map_err(|error| match error {
        RunError::Empty => fl!("config-run-empty"),
        RunError::Word(VarsError::Unclosed(text)) => {
            fl!(
                "config-run-unclosed",
                text = cells::sanitize(text.as_bytes())
            )
        }
        RunError::Word(VarsError::Name(text)) => {
            fl!("config-run-name", text = cells::sanitize(text.as_bytes()))
        }
    })
}

/// A list as [`split_words`] reads it back.
fn join_words(words: &[String]) -> String {
    words
        .iter()
        .map(|word| {
            let escaped = word.replace('\\', "\\\\").replace('"', "\\\"");
            if word.is_empty() || word.chars().any(char::is_whitespace) {
                format!("\"{escaped}\"")
            } else {
                escaped
            }
        })
        .collect::<Vec<_>>()
        .join(" ")
}

/// A change and the one made after it as one: from what the settings were before the first to
/// what the second left.
fn chain(
    first: Option<(Config, Config)>,
    then: Option<(Config, Config)>,
) -> Option<(Config, Config)> {
    match (first, then) {
        (Some((old, _)), Some((_, new))) => Some((old, new)),
        (first, then) => then.or(first),
    }
}

impl Configuration {
    /// The dialog with the settings `config` has, which shows paths under `home` from `~`;
    /// `themes` are the themes to choose from, and `icons` puts the categories' icons in front
    /// of their names.
    pub(crate) fn new(config: &Config, home: &Path, themes: &[&str], icons: bool) -> Self {
        let mut dialog = Self {
            categories: vec![
                interface(config, themes),
                animations(config),
                transfers(config),
                ssh(config, home),
                volumes(config),
                zoxide(config, home),
                shell(config),
                search(config, home),
                viewer(config, home),
                log(config),
            ],
            category: 0,
            focus: Focus::Settings,
            row: 0,
            offset: 0,
            page: 1,
            icons,
            applied: config.clone(),
            error: None,
            drawn: Drawn::default(),
        };
        if let Ok(applied) = dialog.config() {
            dialog.applied = applied;
        }
        // As a dialog that opens on a text field, in Insert mode.
        if let Some(field) = dialog.field_mut() {
            field.set_mode(Mode::Insert);
        }
        dialog
    }

    /// Applies the settings as the dialog has them: the change, if there is one, or, if a text
    /// field holds something invalid, `Err` with the cursor on it and the reason shown.
    fn apply(&mut self) -> Result<Option<(Config, Config)>, ()> {
        let config = match self.config() {
            Ok(config) => config,
            Err((category, row, message)) => {
                self.category = category;
                self.row = row;
                self.focus = Focus::Settings;
                self.error = Some(message);
                return Err(());
            }
        };
        self.error = None;
        for setting in self
            .categories
            .iter_mut()
            .flat_map(|category| &mut category.settings)
        {
            if let Value::Text { field, applied } = &mut setting.value {
                field.text().clone_into(applied);
            }
        }
        if config == self.applied {
            return Ok(None);
        }
        let old = std::mem::replace(&mut self.applied, config.clone());
        Ok(Some((old, config)))
    }

    /// Puts back what the text field under the cursor had when it was last applied.
    fn revert(&mut self) {
        self.error = None;
        if let Some(Setting {
            value: Value::Text { field, applied },
            ..
        }) = self.setting_mut()
        {
            **field = Field::normal(applied);
        }
    }

    /// The settings as the dialog has them, or the category and row of one that is not valid,
    /// and why.
    fn config(&self) -> Result<Config, (usize, usize, String)> {
        let mut config = self.applied.clone();
        for (index, category) in self.categories.iter().enumerate() {
            for (row, setting) in category.settings.iter().enumerate() {
                setting
                    .apply(&mut config)
                    .map_err(|message| (index, row, message))?;
            }
        }
        Ok(config)
    }

    fn settings(&self) -> &[Setting] {
        &self.categories[self.category].settings
    }

    fn setting_mut(&mut self) -> Option<&mut Setting> {
        let row = self.row;
        self.categories[self.category].settings.get_mut(row)
    }

    /// The text field under the cursor, if the settings have the focus.
    fn field_mut(&mut self) -> Option<&mut Field> {
        if self.focus != Focus::Settings {
            return None;
        }
        match &mut self.setting_mut()?.value {
            Value::Text { field, .. } => Some(&mut **field),
            Value::Toggle(_) | Value::Choice { .. } => None,
        }
    }

    /// The text field under the cursor, if the settings have the focus.
    pub(crate) fn field(&self) -> Option<&Field> {
        if self.focus != Focus::Settings {
            return None;
        }
        match &self.settings().get(self.row)?.value {
            Value::Text { field, .. } => Some(&**field),
            Value::Toggle(_) | Value::Choice { .. } => None,
        }
    }

    /// The keymap context for the next key: `DialogInput` in a text field, and `ComboBox` while
    /// the list of a combo box is open.
    pub(crate) fn context(&self) -> Context {
        if self.field().is_some() {
            Context::DialogInput
        } else if self.open_combo_box().is_some() {
            Context::ComboBox
        } else {
            Context::Dialog
        }
    }

    /// The combo box under the cursor whose list is open, which has the keys.
    pub(crate) fn open_combo_box(&self) -> Option<&ComboBox> {
        if self.focus != Focus::Settings {
            return None;
        }
        match &self.settings().get(self.row)?.value {
            Value::Choice { combo, .. } if combo.is_open() => Some(combo),
            _ => None,
        }
    }

    pub(crate) fn open_combo_box_mut(&mut self) -> Option<&mut ComboBox> {
        if self.focus != Focus::Settings {
            return None;
        }
        match &mut self.setting_mut()?.value {
            Value::Choice { combo, .. } if combo.is_open() => Some(combo),
            _ => None,
        }
    }

    /// Applies the choice that `event` of the open list took, at once.
    fn combo_event(&mut self, event: ComboEvent) -> ConfigEvent {
        let change = match event {
            ComboEvent::Chosen(_) => self.apply().unwrap_or_default(),
            ComboEvent::Pending | ComboEvent::Closed | ComboEvent::Marked => None,
        };
        ConfigEvent {
            change,
            closed: false,
        }
    }

    /// The mode keys are typed in: the text field's under the cursor, else Normal mode.
    pub(crate) fn mode(&self) -> Mode {
        self.field().map_or(Mode::Normal, Field::mode)
    }

    /// The operator that the text field under the cursor has waiting, as `showcmd` shows it.
    pub(crate) fn pending(&self) -> Option<String> {
        self.field().and_then(Field::pending)
    }

    /// Puts pasted `text` in the text field under the cursor, if any.
    pub(crate) fn paste(&mut self, text: &str, registers: &mut Registers) {
        if let Some(field) = self.field_mut() {
            field.paste(text, registers);
        }
    }

    /// Gives up the command of Normal mode that the text field under the cursor has waiting.
    pub(crate) fn give_up(&mut self) {
        if let Some(field) = self.field_mut() {
            field.give_up();
        }
    }

    fn choose_category(&mut self, index: usize) {
        if index != self.category {
            self.category = index;
            self.row = 0;
            self.offset = 0;
        }
    }

    /// Takes a key, as typed without a count or a register.
    #[cfg(test)]
    pub(crate) fn handle(&mut self, input: Resolved) -> ConfigEvent {
        self.handle_typed(Typed::from(input), &mut Registers::default())
    }

    /// Takes a key, with its count and register. Tab moves between the categories and the
    /// settings; Up and Down move within them; Space or Enter switches a check box or opens the
    /// list of a combo box, and Left and Right take the choice before or the next without it,
    /// each applied at once. The open list takes every key until it closes, and what it takes is
    /// applied at once. Alt and a letter or a digit go to what has it (see [`Self::hotkey`]). A
    /// text field edits its text in vim's modes; it is applied when the cursor leaves it or on
    /// Enter, and keeps the cursor while it holds something invalid. A text field the cursor
    /// comes to is in Normal mode, but after Tab or its letter, or from a field in Insert mode.
    /// Esc in Normal mode closes the dialog, applying the text field under the cursor, or
    /// putting it back if invalid.
    pub(crate) fn handle_typed(&mut self, typed: Typed, registers: &mut Registers) -> ConfigEvent {
        if let Some(combo) = self.open_combo_box_mut() {
            let event = match typed.resolved {
                Resolved::Action(action) => combo.handle(action, typed.extra),
                Resolved::Hotkey(c) => combo.hotkey(c),
                Resolved::Insert(_) => ComboEvent::Pending,
            };
            return self.combo_event(event);
        }
        let before = (self.focus, self.category, self.row);
        // A field after Ctrl+o is in Insert mode but for one command.
        let left = if self.field().is_some_and(Field::once) {
            Mode::Insert
        } else {
            self.mode()
        };
        let event = match typed.resolved {
            Resolved::Hotkey(c) => self.hotkey(c),
            _ => self.take(typed, registers),
        };
        if (self.focus, self.category, self.row) != before {
            let tab = matches!(
                typed.resolved,
                Resolved::Action(Action::NextField | Action::PrevField) | Resolved::Hotkey(_)
            );
            let mode = if tab || left == Mode::Insert {
                Mode::Insert
            } else {
                Mode::Normal
            };
            if let Some(field) = self.field_mut() {
                field.set_mode(mode);
            }
        }
        event
    }

    fn take(&mut self, Typed { resolved, extra }: Typed, registers: &mut Registers) -> ConfigEvent {
        let mut event = ConfigEvent::default();
        let in_text = self.field_mut().is_some();
        let action = match (resolved, self.field_mut()) {
            (Resolved::Insert(c), Some(field)) => {
                field.insert(c);
                return event;
            }
            (Resolved::Insert(_), None) | (Resolved::Hotkey(_), _) => return event,
            (Resolved::Action(action), Some(field)) => {
                if field.handle(action, extra, registers) {
                    return event;
                }
                // A key of the dialog's is the one command after Ctrl+o.
                field.give_up();
                action
            }
            (Resolved::Action(action), None) => action,
        };
        if action == Action::Cancel {
            if in_text {
                match self.apply() {
                    Ok(change) => event.change = change,
                    Err(()) => self.revert(),
                }
            }
            event.closed = true;
            return event;
        }
        let leaves = matches!(
            action,
            Action::Up
                | Action::Down
                | Action::PageUp
                | Action::PageDown
                | Action::Home
                | Action::End
                | Action::NextField
                | Action::PrevField
                | Action::Confirm
        );
        if in_text && leaves {
            match self.apply() {
                Ok(change) => event.change = change,
                Err(()) => return event,
            }
            if action == Action::Confirm {
                return event;
            }
        }
        let rows = self.settings().len();
        let last = rows.saturating_sub(1);
        let page = self.page.max(1);
        // A count moves as many rows, past the text fields too, as vim's `3j` moves three lines.
        let count = extra.times();
        match (self.focus, action) {
            (
                Focus::Sidebar,
                Action::NextField | Action::Right | Action::Toggle | Action::Confirm,
            ) if rows > 0 => {
                self.focus = Focus::Settings;
            }
            (Focus::Settings, Action::NextField | Action::PrevField)
            | (Focus::Sidebar, Action::PrevField) => {
                self.focus = match self.focus {
                    Focus::Sidebar if rows > 0 => Focus::Settings,
                    Focus::Sidebar | Focus::Settings => Focus::Sidebar,
                };
            }
            (Focus::Sidebar, Action::Up) => {
                self.choose_category(self.category.saturating_sub(count));
            }
            (Focus::Sidebar, Action::Down) => {
                let last = self.categories.len() - 1;
                self.choose_category(self.category.saturating_add(count).min(last));
            }
            (Focus::Sidebar, Action::Home | Action::PageUp) => self.choose_category(0),
            (Focus::Sidebar, Action::End | Action::PageDown) => {
                self.choose_category(self.categories.len() - 1);
            }
            (Focus::Settings, Action::Up) => self.row = self.row.saturating_sub(count),
            (Focus::Settings, Action::Down) => self.row = self.row.saturating_add(count).min(last),
            (Focus::Settings, Action::PageUp) => self.row = self.row.saturating_sub(page),
            (Focus::Settings, Action::PageDown) => self.row = (self.row + page).min(last),
            (Focus::Settings, Action::Home) => self.row = 0,
            (Focus::Settings, Action::End) => self.row = last,
            (Focus::Settings, Action::Toggle | Action::Confirm) => {
                if let Some(setting) = self.setting_mut() {
                    setting.toggle();
                }
                event.change = self.apply().unwrap_or_default();
            }
            (Focus::Settings, Action::Left | Action::Right) => {
                let forward = action == Action::Right;
                if self.cycle(forward, count) {
                    event.change = self.apply().unwrap_or_default();
                } else if !forward {
                    self.focus = Focus::Sidebar;
                }
            }
            _ => {}
        }
        event
    }

    /// Picks the next choice of the setting under the cursor, or the one before, `count` times;
    /// whether it has choices.
    fn cycle(&mut self, forward: bool, count: usize) -> bool {
        let mut cycled = false;
        for _ in 0..count {
            if !self
                .setting_mut()
                .is_some_and(|setting| setting.cycle(forward))
            {
                break;
            }
            cycled = true;
        }
        cycled
    }

    /// Alt and `c`, as mc and Far take them, from the categories or the settings. A category's
    /// digit shows it, with the focus on the categories, as moving their cursor there does. A
    /// setting's letter, among those of the category shown, puts the cursor on it and does
    /// what Space does there: switches a check box, applied at once, or opens the list of a
    /// combo box; a text field gets the focus in Insert mode. Leaving a text field applies it,
    /// as a key that leaves it does, and one that holds something invalid keeps the cursor.
    /// Nothing else has it.
    fn hotkey(&mut self, c: char) -> ConfigEvent {
        let mut event = ConfigEvent::default();
        let category = self.category_labels().iter().position(|label| label.has(c));
        let row = self
            .settings()
            .iter()
            .position(|setting| setting.label.has(c));
        if category.is_none() && row.is_none() {
            return event;
        }
        self.give_up();
        let stays = self.focus == Focus::Settings && row == Some(self.row);
        if self.field().is_some() && !stays {
            match self.apply() {
                Ok(change) => event.change = change,
                Err(()) => return event,
            }
        }
        if let Some(index) = category {
            self.focus = Focus::Sidebar;
            self.choose_category(index);
            return event;
        }
        let Some(row) = row else {
            return event;
        };
        self.focus = Focus::Settings;
        self.row = row;
        let Some(setting) = self.setting_mut() else {
            return event;
        };
        if let Value::Text { field, .. } = &mut setting.value {
            field.set_mode(Mode::Insert);
            return event;
        }
        setting.toggle();
        event.change = chain(event.change, self.apply().unwrap_or_default());
        event
    }

    /// Takes a press of the mouse, where the dialog was drawn last. A click on a category shows
    /// its settings; one on a setting puts the cursor there, and on its value switches a check
    /// box, opens the list of a combo box, or puts the cursor in the text where clicked.
    /// Leaving a text field applies it, as a key that leaves it does, and one that holds
    /// something invalid keeps the cursor. The open list of a combo box takes every press, and
    /// the second click of a double click that closed it does nothing.
    pub(crate) fn pointer(&mut self, pointer: Pointer) -> ConfigEvent {
        if let Some(combo) = self.open_combo_box_mut() {
            let event = combo.pointer(pointer);
            return self.combo_event(event);
        }
        let spent = match self.setting_mut().map(|setting| &mut setting.value) {
            Some(Value::Choice { combo, .. }) => combo.spent(pointer),
            _ => false,
        };
        let Pointer { press, at } = pointer;
        let mut event = ConfigEvent::default();
        if spent {
            return event;
        }
        if !matches!(press, Press::Click | Press::DoubleClick) {
            return event;
        }
        let category = self
            .drawn
            .categories
            .iter()
            .find(|(_, row)| row.contains(at))
            .map(|(index, _)| *index);
        let setting = self
            .drawn
            .settings
            .iter()
            .find(|(_, row, _)| row.contains(at))
            .map(|(index, _, value)| (*index, *value));
        if category.is_none() && setting.is_none() {
            return event;
        }
        let stays =
            self.focus == Focus::Settings && setting.is_some_and(|(row, _)| row == self.row);
        if self.field_mut().is_some() && !stays {
            match self.apply() {
                Ok(change) => event.change = change,
                Err(()) => return event,
            }
        }
        if let Some(index) = category {
            self.focus = Focus::Sidebar;
            self.choose_category(index);
            return event;
        }
        let Some((row, value)) = setting else {
            return event;
        };
        self.focus = Focus::Settings;
        self.row = row;
        if !value.contains(at) {
            // A click on the name of a text field types in it, as one on its value does.
            if let Some(field) = self.field_mut() {
                field.set_mode(Mode::Insert);
            }
            return event;
        }
        let column = usize::from(at.x - value.x);
        let Some(setting) = self.setting_mut() else {
            return event;
        };
        if let Value::Text { field, .. } = &mut setting.value {
            field.click(column, usize::from(value.width));
            return event;
        }
        setting.toggle();
        event.change = chain(event.change, self.apply().unwrap_or_default());
        event
    }

    /// The scroll bar of the settings at the last render, for the mouse.
    pub(crate) fn bar(&self) -> Option<Bar> {
        self.drawn.bar
    }

    /// Moves the cursor in the settings as a press on their scroll bar asks, as the wheel moves
    /// it: a row or a page up or down, or onto the screen scrolled to where the thumb was
    /// dragged. The settings get the focus. Leaving a text field applies it, and one that
    /// holds something invalid keeps the cursor.
    pub(crate) fn scroll(&mut self, scroll: Scroll) -> ConfigEvent {
        let mut event = ConfigEvent::default();
        let page = self.page.max(1);
        let last = self.settings().len().saturating_sub(1);
        let (row, offset) = match scroll {
            Scroll::By(Motion::Up) => (self.row.saturating_sub(1), None),
            Scroll::By(Motion::Down) => ((self.row + 1).min(last), None),
            Scroll::By(Motion::PageUp) => (self.row.saturating_sub(page), None),
            Scroll::By(Motion::PageDown) => ((self.row + page).min(last), None),
            Scroll::By(_) => return event,
            Scroll::To(offset) => {
                let row = self.row.clamp(offset, offset + page - 1).min(last);
                (row, Some(offset))
            }
        };
        let stays = self.focus == Focus::Settings && row == self.row;
        if self.field_mut().is_some() && !stays {
            match self.apply() {
                Ok(change) => event.change = change,
                Err(()) => return event,
            }
        }
        self.focus = Focus::Settings;
        self.row = row;
        if let Some(offset) = offset {
            self.offset = offset;
        }
        event
    }

    /// Draws the dialog centered in `area`, a large window, with the terminal cursor in a focused
    /// text field.
    pub(crate) fn render(&mut self, frame: &mut Frame<'_>, area: Rect, theme: &Theme) {
        let colors = Colors::plain(theme);
        let size = window::large(area);
        let inner = draw_box(frame, area, size, &fl!("config-title"), colors, theme);
        self.drawn = Drawn::default();
        // Keep at least one setting visible above the separator and the hint.
        if inner.height < HINT_ROWS + 2 || inner.width < 20 {
            return;
        }
        self.row = self.row.min(self.settings().len().saturating_sub(1));
        let hint_style = (theme.dialog.patch(theme.disabled), theme.truncated_dialog);
        let plain = (theme.dialog, theme.truncated_dialog);
        let (hint, styles, callout) = match (&self.error, self.settings().get(self.row)) {
            (Some(error), _) => (error.clone(), plain, Some(Callout::Error)),
            (None, Some(setting)) if self.focus == Focus::Settings && setting.restart => (
                format!("{} {}", setting.hint, fl!("config-restart")),
                hint_style,
                Some(Callout::Info),
            ),
            (None, Some(setting)) if self.focus == Focus::Settings => {
                (setting.hint.clone(), hint_style, None)
            }
            _ => (String::new(), plain, None),
        };
        let width = usize::from(inner.width);
        let callout = callout.map(|kind| kind.wrap(&hint, width));
        let hint_rows = callout.as_ref().map_or(HINT_ROWS, |note| {
            note.height().clamp(HINT_ROWS, inner.height - 2)
        });
        let body = Rect {
            height: inner.height - hint_rows - 1,
            ..inner
        };
        let names = self.category_labels();
        let sidebar = Sidebar {
            rows: &names,
            width: sidebar::width(&names),
            chosen: self.category,
            focused: self.focus == Focus::Sidebar,
        };
        let sidebar = sidebar::render(frame, body, sidebar, theme, colors);
        self.drawn.categories = sidebar.rows;
        let (x, content) = (sidebar.line, sidebar.content);
        self.render_settings(frame, content, theme, colors);
        draw_separator(frame, inner, body.bottom(), colors, theme);
        // The line between the categories and the settings meets it.
        frame.render_widget(
            Line::styled(glyphs::COLUMN_FOOT.to_string(), theme.dialog),
            Rect::new(x, body.bottom(), 1, 1),
        );

        if let Some(note) = callout {
            let hint_area = Rect::new(inner.x, body.bottom() + 1, inner.width, hint_rows);
            note.draw(frame, hint_area, styles, theme);
        } else {
            for (row, line) in (0..HINT_ROWS).zip(cells::wrap(&hint, width)) {
                let line = cells::fit(&line, width, Align::Left, styles, theme.glyphs.marks);
                let area = Rect::new(inner.x, body.bottom() + 1 + row, inner.width, 1);
                frame.render_widget(Line::from(line).style(styles.0), area);
            }
        }
        if let Some(combo) = self.open_combo_box() {
            combo.render_list(frame, area, colors, theme);
        }
    }

    /// The names of the categories, as the sidebar shows them, each after its digit as its
    /// letter: 1 for the first, and 0 for the tenth.
    fn category_labels(&self) -> Vec<Label> {
        self.categories
            .iter()
            .enumerate()
            .map(|(index, category)| {
                let name = format!("&{} {}", (index + 1) % 10, label::escape(&category.title));
                if self.icons {
                    Label::parse(&format!(" {} {name} ", category.icon))
                } else {
                    Label::parse(&format!(" {name} "))
                }
            })
            .collect()
    }

    /// The settings of the chosen category in `area`, scrolled to the cursor, with a scroll
    /// bar on the right of the frame.
    fn render_settings(
        &mut self,
        frame: &mut Frame<'_>,
        area: Rect,
        theme: &Theme,
        colors: Colors,
    ) {
        let page = usize::from(area.height).max(1);
        let total = self.settings().len();
        self.offset = self
            .offset
            .min(self.row)
            .max((self.row + 1).saturating_sub(page))
            .min(total.saturating_sub(page));
        self.page = page;
        let bar = right_frame(area, area.y, area.height);
        let position = (total, page, self.offset);
        self.drawn.bar =
            scrollbar::render(frame, bar, position, theme.dialog, theme.glyphs.scroll_bar);
        let room = usize::from(area.width);
        let label_width = self
            .settings()
            .iter()
            .map(|setting| cells::width(&setting.label.text))
            .max()
            .unwrap_or(0)
            .min(room / 2);
        let value_width = room.saturating_sub(label_width + LABEL_GAP);
        let mut cursor = None;
        let mut drawn = Vec::new();
        for (index, setting) in self
            .settings()
            .iter()
            .enumerate()
            .skip(self.offset)
            .take(page)
        {
            let y = area.y + u16::try_from(index - self.offset).unwrap_or(0);
            let focused = self.focus == Focus::Settings && index == self.row;
            let on_cursor = focused && !matches!(setting.value, Value::Text { .. });
            // The cursor's row while the focus is elsewhere: under its name, and its check box.
            let idle = self.focus != Focus::Settings && index == self.row;
            let styles = if on_cursor {
                (colors.focused_style(), theme.truncated_cursor)
            } else if idle {
                (theme.unfocused_cursor(theme.dialog), theme.truncated_dialog)
            } else {
                (theme.dialog, theme.truncated_dialog)
            };
            let label = setting.label.fit(
                label_width + LABEL_GAP,
                styles,
                colors.hotkey_style(on_cursor),
                theme.glyphs.marks,
            );
            let value = match &setting.value {
                Value::Toggle(on) if idle => unfocused(colors.check_box(*on, false, theme), theme),
                Value::Toggle(on) => colors.check_box(*on, on_cursor, theme),
                // A field, as the text fields are, whose name shows the cursor; within the row,
                // which leaves two cells before the frame.
                Value::Choice { combo, .. } => {
                    combo.box_spans(value_width.saturating_sub(2), false, colors, theme)
                }
                Value::Text { field, .. } => {
                    let ([before, selected, after], column) = field.visible_parts(value_width);
                    if focused {
                        let label = u16::try_from(label_width + LABEL_GAP).unwrap_or(0);
                        let column = u16::try_from(column).unwrap_or(0);
                        cursor = Some(Position::new(area.x + label + column, y));
                    }
                    // What Visual mode selects shows in reverse.
                    let used = cells::width(&before) + cells::width(&selected);
                    let after = cells::fit(
                        &after,
                        value_width.saturating_sub(used),
                        Align::Left,
                        (theme.dialog_input, theme.truncated_cursor),
                        theme.glyphs.marks,
                    );
                    let reversed = theme.dialog_input.add_modifier(Modifier::REVERSED);
                    let mut spans = vec![
                        Span::styled(before, theme.dialog_input),
                        Span::styled(selected, reversed),
                    ];
                    spans.extend(after);
                    spans
                }
            };
            let x = area.x + u16::try_from(label_width + LABEL_GAP).unwrap_or(0);
            let value_cells = value.iter().map(Span::width).sum::<usize>();
            let value_cells = u16::try_from(value_cells).unwrap_or(0);
            let row = Rect::new(area.x, y, area.width.saturating_sub(2), 1);
            let mut spans = label;
            spans.extend(value);
            let line = Line::from(spans).style(theme.dialog);
            frame.render_widget(line, row);
            let value = Rect::new(x, y, value_cells, 1).intersection(row);
            if let Value::Choice { combo, .. } = &setting.value {
                combo.place(Some(value));
            }
            drawn.push((index, row, value));
        }
        if let Some(position) = cursor {
            frame.set_cursor_position(position);
        }
        self.drawn.settings = drawn;
    }
}

/// `spans` on the row under the cursor of the settings while the focus is elsewhere.
fn unfocused(spans: Vec<Span<'static>>, theme: &Theme) -> Vec<Span<'static>> {
    let under = |span: Span<'static>| {
        let style = theme.unfocused_cursor(span.style);
        span.style(style)
    };
    spans.into_iter().map(under).collect()
}

/// Choices whose text is their value, as the names of themes are.
fn names<'a>(names: &[&'a str]) -> Vec<(&'a str, String)> {
    names
        .iter()
        .map(|name| (*name, (*name).to_owned()))
        .collect()
}

/// Interface, `[ui]`.
fn interface(config: &Config, themes: &[&str]) -> Category {
    let ui = &config.ui;
    let borders = match ui.borders {
        Borders::Double => "double",
        Borders::Single => "single",
    };
    let search_mode = match ui.default_search_mode {
        SearchMode::Plain => "plain",
        SearchMode::Fzf => "fzf",
        SearchMode::Regex => "regex",
    };
    let mut settings = Vec::from(region(ui));
    settings.extend([
        Setting::new(
            Key::Theme,
            (fl!("config-theme"), fl!("config-theme-hint")),
            choice(&names(themes), &ui.theme),
        ),
        Setting::new(
            Key::Borders,
            (fl!("config-borders"), fl!("config-borders-hint")),
            choice(
                &[
                    ("double", fl!("config-borders-double")),
                    ("single", fl!("config-borders-single")),
                ],
                borders,
            ),
        ),
        Setting::new(
            Key::Icons,
            (fl!("config-icons"), fl!("config-icons-hint")),
            Value::Toggle(ui.icons),
        ),
        Setting::new(
            Key::ShowHidden,
            (fl!("config-show-hidden"), fl!("config-show-hidden-hint")),
            Value::Toggle(ui.show_hidden),
        ),
        Setting::new(
            Key::NaturalSort,
            (fl!("config-natural-sort"), fl!("config-natural-sort-hint")),
            Value::Toggle(ui.natural_sort),
        ),
        Setting::new(
            Key::DefaultSearchMode,
            (
                fl!("config-default-search-mode"),
                fl!("config-default-search-mode-hint"),
            ),
            choice(
                &[
                    ("plain", fl!("config-default-search-mode-plain")),
                    ("fzf", fl!("config-default-search-mode-fzf")),
                    ("regex", fl!("config-default-search-mode-regex")),
                ],
                search_mode,
            ),
        ),
        Setting::new(
            Key::Mouse,
            (fl!("config-mouse"), fl!("config-mouse-hint")),
            Value::Toggle(ui.mouse),
        ),
        Setting::new(
            Key::Wheel,
            (fl!("config-wheel"), fl!("config-wheel-hint")),
            text(&ui.wheel.to_string()),
        ),
        Setting::new(
            Key::TerminalTitle,
            (
                fl!("config-terminal-title"),
                fl!("config-terminal-title-hint"),
            ),
            Value::Toggle(ui.terminal_title),
        ),
        Setting::new(
            Key::Hints,
            (fl!("config-which-key"), fl!("config-which-key-hint")),
            Value::Toggle(ui.which_key),
        ),
        Setting::new(
            Key::HintsDelay,
            (
                fl!("config-which-key-delay"),
                fl!("config-which-key-delay-hint"),
            ),
            text(&ui.which_key_delay_ms.to_string()),
        ),
    ]);
    settings.extend(bars(ui));
    settings.push(highlight_changes(ui));
    Category {
        icon: categories::INTERFACE,
        title: fl!("config-interface"),
        settings,
    }
}

/// The settings of the language and the formats of the region.
fn region(ui: &UiConfig) -> [Setting; 2] {
    [
        Setting {
            restart: true,
            ..Setting::new(
                Key::Language,
                (fl!("config-language"), fl!("config-language-hint")),
                text(&ui.language),
            )
        },
        Setting::new(
            Key::Formats,
            (fl!("config-formats"), fl!("config-formats-hint")),
            text(&ui.formats),
        ),
    ]
}

/// The setting of the light on what changed in a panel.
fn highlight_changes(ui: &UiConfig) -> Setting {
    Setting::new(
        Key::HighlightChanges,
        (
            fl!("config-highlight-changes"),
            fl!("config-highlight-changes-hint"),
        ),
        Value::Toggle(ui.highlight_changes),
    )
}

/// The settings of the menu bar and the tab bar.
fn bars(ui: &UiConfig) -> [Setting; 2] {
    let menu_bar = match ui.menu_bar {
        MenuBar::OnDemand => "on-demand",
        MenuBar::Always => "always",
    };
    let tab_bar = match ui.tab_bar {
        TabBar::Line => "line",
        TabBar::Frame => "frame",
    };
    [
        Setting::new(
            Key::MenuBar,
            (fl!("config-menu-bar"), fl!("config-menu-bar-hint")),
            choice(
                &[
                    ("on-demand", fl!("config-menu-bar-on-demand")),
                    ("always", fl!("config-menu-bar-always")),
                ],
                menu_bar,
            ),
        ),
        Setting::new(
            Key::TabBar,
            (fl!("config-tab-bar"), fl!("config-tab-bar-hint")),
            choice(
                &[
                    ("line", fl!("config-tab-bar-line")),
                    ("frame", fl!("config-tab-bar-frame")),
                ],
                tab_bar,
            ),
        ),
    ]
}

/// Animations, `[animations]`.
fn animations(config: &Config) -> Category {
    let animations = &config.animations;
    Category {
        icon: categories::ANIMATIONS,
        title: fl!("config-animations"),
        settings: vec![
            Setting::new(
                Key::AnimateWindows,
                (
                    fl!("config-animations-windows"),
                    fl!("config-animations-windows-hint"),
                ),
                Value::Toggle(animations.windows),
            ),
            Setting::new(
                Key::Spinners,
                (
                    fl!("config-animations-spinners"),
                    fl!("config-animations-spinners-hint"),
                ),
                Value::Toggle(animations.spinners),
            ),
            Setting::new(
                Key::FadeChanges,
                (
                    fl!("config-animations-changes"),
                    fl!("config-animations-changes-hint"),
                ),
                Value::Toggle(animations.changes),
            ),
        ],
    }
}

/// Transfers, `[transfer]`.
fn transfers(config: &Config) -> Category {
    let transfer = &config.transfer;
    Category {
        icon: categories::TRANSFERS,
        title: fl!("config-transfers"),
        settings: vec![
            Setting::new(
                Key::AtomicUpload,
                (
                    fl!("config-atomic-upload"),
                    fl!("config-atomic-upload-hint"),
                ),
                Value::Toggle(transfer.atomic_upload),
            ),
            Setting::new(
                Key::ParallelJobs,
                (
                    fl!("config-parallel-jobs"),
                    fl!("config-parallel-jobs-hint"),
                ),
                text(&transfer.parallel_jobs.to_string()),
            ),
        ],
    }
}

/// SSH, `[ssh]` and `[discovery]`: how ssh runs, and which hosts are listed.
fn ssh(config: &Config, home: &Path) -> Category {
    let ssh = &config.ssh;
    Category {
        icon: categories::SSH,
        title: fl!("config-ssh"),
        settings: vec![
            Setting::new(
                Key::SshProgram,
                (fl!("config-ssh-program"), fl!("config-ssh-program-hint")),
                path_text(&ssh.program, home),
            ),
            Setting::new(
                Key::SshConfigFile,
                (
                    fl!("config-ssh-config-file"),
                    fl!("config-ssh-config-file-hint"),
                ),
                path_text(&ssh.config_file, home),
            ),
            Setting::new(
                Key::SshArgs,
                (fl!("config-ssh-args"), fl!("config-ssh-args-hint")),
                text(&join_words(&ssh.args)),
            ),
            Setting::new(
                Key::Multiplex,
                (fl!("config-multiplex"), fl!("config-multiplex-hint")),
                Value::Toggle(ssh.multiplex),
            ),
            Setting::new(
                Key::SftpTimeout,
                (fl!("config-sftp-timeout"), fl!("config-sftp-timeout-hint")),
                text(&ssh.sftp_timeout_secs.to_string()),
            ),
            Setting::new(
                Key::HideHosts,
                (fl!("config-hide-hosts"), fl!("config-hide-hosts-hint")),
                text(&join_words(&config.discovery.hide)),
            ),
        ],
    }
}

/// Volumes, `[volumes]`.
fn volumes(config: &Config) -> Category {
    Category {
        icon: categories::VOLUMES,
        title: fl!("config-volumes"),
        settings: vec![Setting::new(
            Key::HideVolumes,
            (fl!("config-hide-volumes"), fl!("config-hide-volumes-hint")),
            text(&join_words(&config.volumes.hide)),
        )],
    }
}

/// zoxide, `[zoxide]`.
fn zoxide(config: &Config, home: &Path) -> Category {
    let zoxide = &config.zoxide;
    Category {
        icon: categories::ZOXIDE,
        title: fl!("config-zoxide"),
        settings: vec![
            Setting::new(
                Key::ZoxideRecord,
                (
                    fl!("config-zoxide-record"),
                    fl!("config-zoxide-record-hint"),
                ),
                Value::Toggle(zoxide.record),
            ),
            Setting::new(
                Key::ZoxideProgram,
                (
                    fl!("config-zoxide-program"),
                    fl!("config-zoxide-program-hint"),
                ),
                path_text(&zoxide.program, home),
            ),
        ],
    }
}

/// Command line, `[shell]`.
fn shell(config: &Config) -> Category {
    Category {
        icon: categories::SHELL,
        title: fl!("config-shell"),
        settings: vec![
            Setting::new(
                Key::Run,
                (fl!("config-run"), fl!("config-run-hint")),
                text(&run_text(&config.shell.run)),
            ),
            Setting::new(
                Key::Pause,
                (fl!("config-pause"), fl!("config-pause-hint")),
                choice(
                    &[
                        ("always", fl!("config-pause-always")),
                        ("on-error", fl!("config-pause-on-error")),
                        ("never", fl!("config-pause-never")),
                    ],
                    match config.shell.pause {
                        Pause::Always => "always",
                        Pause::OnError => "on-error",
                        Pause::Never => "never",
                    },
                ),
            ),
            Setting::new(
                Key::HistorySize,
                (fl!("config-history-size"), fl!("config-history-size-hint")),
                text(&config.shell.history_size.to_string()),
            ),
        ],
    }
}

/// Search, `[search]`: ripgrep and fd, how much the search of a whole tree finds, and how long it
/// waits after a key.
fn search(config: &Config, home: &Path) -> Category {
    let search = &config.search;
    Category {
        icon: categories::SEARCH,
        title: fl!("config-search"),
        settings: vec![
            Setting::new(
                Key::SearchProgram,
                (
                    fl!("config-search-program"),
                    fl!("config-search-program-hint"),
                ),
                path_text(&search.program, home),
            ),
            Setting::new(
                Key::FdProgram,
                (fl!("config-fd-program"), fl!("config-fd-program-hint")),
                path_text(&search.fd, home),
            ),
            Setting::new(
                Key::MaxResults,
                (fl!("config-max-results"), fl!("config-max-results-hint")),
                text(&search.max_results.to_string()),
            ),
            Setting::new(
                Key::MaxPerFile,
                (fl!("config-max-per-file"), fl!("config-max-per-file-hint")),
                text(&search.max_per_file.to_string()),
            ),
            Setting::new(
                Key::SearchDelay,
                (fl!("config-search-delay"), fl!("config-search-delay-hint")),
                text(&search.delay_ms.to_string()),
            ),
        ],
    }
}

/// The levels of the log, from the least to the most it writes.
const LOG_LEVELS: [LogLevel; 6] = [
    LogLevel::Off,
    LogLevel::Error,
    LogLevel::Warn,
    LogLevel::Info,
    LogLevel::Debug,
    LogLevel::Trace,
];

/// Log, `[log]`: what the log of the TUI gets, and how many files of it are kept.
fn log(config: &Config) -> Category {
    let log = &config.log;
    let levels: Vec<(&str, String)> = LOG_LEVELS
        .into_iter()
        .map(|level| {
            let text = match level {
                LogLevel::Off => fl!("config-log-level-off"),
                LogLevel::Error => fl!("config-log-level-error"),
                LogLevel::Warn => fl!("config-log-level-warn"),
                LogLevel::Info => fl!("config-log-level-info"),
                LogLevel::Debug => fl!("config-log-level-debug"),
                LogLevel::Trace => fl!("config-log-level-trace"),
            };
            (level.as_str(), text)
        })
        .collect();
    Category {
        icon: categories::LOG,
        title: fl!("config-log"),
        settings: vec![
            Setting::new(
                Key::LogLevel,
                (fl!("config-log-level"), fl!("config-log-level-hint")),
                choice(&levels, log.level.as_str()),
            ),
            Setting::new(
                Key::LogFilter,
                (fl!("config-log-filter"), fl!("config-log-filter-hint")),
                text(&log.filter),
            ),
            Setting::new(
                Key::LogKeep,
                (
                    fl!("config-log-keep-days"),
                    fl!("config-log-keep-days-hint"),
                ),
                text(&log.keep_days.to_string()),
            ),
        ],
    }
}

/// View and edit, `[viewer]`, `[edit]`, and `[diff]`: how much of a file F3 reads at once, and
/// how much it keeps; the editor of F4, and the files it asks about first; and what `f d` shows
/// the differences with, whether delta shows the two side by side, and its colors of code.
fn viewer(config: &Config, home: &Path) -> Category {
    let viewer = &config.viewer;
    let diff_tool = match config.diff.tool {
        DiffTool::Auto => "auto",
        DiffTool::Diff => "diff",
        DiffTool::Delta => "delta",
    };
    Category {
        icon: categories::VIEWER,
        title: fl!("config-viewer"),
        settings: vec![
            Setting::new(
                Key::ViewerPart,
                (fl!("config-viewer-part"), fl!("config-viewer-part-hint")),
                text(&viewer.part_mib.to_string()),
            ),
            Setting::new(
                Key::ViewerHostPart,
                (
                    fl!("config-viewer-host-part"),
                    fl!("config-viewer-host-part-hint"),
                ),
                text(&viewer.host_part_kib.to_string()),
            ),
            Setting::new(
                Key::ViewerWindow,
                (
                    fl!("config-viewer-window"),
                    fl!("config-viewer-window-hint"),
                ),
                text(&viewer.window_mib.to_string()),
            ),
            Setting::new(
                Key::Editor,
                (fl!("config-editor"), fl!("config-editor-hint")),
                editor_text(&config.edit.editor, home),
            ),
            Setting::new(
                Key::EditLarge,
                (fl!("config-edit-large"), fl!("config-edit-large-hint")),
                text(&config.edit.large_mib.to_string()),
            ),
            Setting::new(
                Key::DiffTool,
                (fl!("config-diff-tool"), fl!("config-diff-tool-hint")),
                choice(
                    &[
                        ("auto", fl!("config-diff-tool-auto")),
                        ("diff", fl!("config-diff-tool-diff")),
                        ("delta", fl!("config-diff-tool-delta")),
                    ],
                    diff_tool,
                ),
            ),
            Setting::new(
                Key::DiffSplit,
                (fl!("config-diff-split"), fl!("config-diff-split-hint")),
                Value::Toggle(config.diff.split),
            ),
            Setting::new(
                Key::DiffSyntaxTheme,
                (
                    fl!("config-diff-syntax-theme"),
                    fl!("config-diff-syntax-theme-hint"),
                ),
                text(&config.diff.syntax_theme),
            ),
        ],
    }
}

#[cfg(test)]
mod tests {
    use std::num::NonZeroUsize;

    use ratatui::Terminal;
    use ratatui::backend::TestBackend;

    use super::*;

    const PRESETS: &[&str] = &["mc-classic", "terminal"];

    fn action(action: Action) -> Resolved {
        Resolved::Action(action)
    }

    const HOME: &str = "/home/me";

    fn dialog_of(config: &Config) -> Configuration {
        Configuration::new(config, Path::new(HOME), PRESETS, false)
    }

    fn dialog() -> Configuration {
        dialog_of(&Config::default())
    }

    fn draw(dialog: &mut Configuration, width: u16, height: u16) -> String {
        let mut terminal = Terminal::new(TestBackend::new(width, height)).unwrap();
        terminal
            .draw(|frame| dialog.render(frame, frame.area(), &Theme::terminal()))
            .unwrap();
        terminal.backend().to_string()
    }

    /// Types `text` in the text field under the cursor in place of what it holds, as A,
    /// Ctrl+u, and typing do.
    fn typed(dialog: &mut Configuration, text: &str) {
        dialog.handle(action(Action::AppendAtEnd));
        dialog.handle(action(Action::DeleteToStart));
        for c in text.chars() {
            dialog.handle(Resolved::Insert(c));
        }
    }

    /// Opens the category `index`, with the cursor on its first setting.
    fn category(dialog: &mut Configuration, index: usize) {
        if dialog.focus != Focus::Sidebar {
            dialog.handle(action(Action::PrevField));
        }
        assert_eq!(dialog.focus, Focus::Sidebar, "{:?}", dialog.error);
        dialog.handle(action(Action::Home));
        for _ in 0..index {
            dialog.handle(action(Action::Down));
        }
        dialog.handle(action(Action::Right));
    }

    #[test]
    fn shows_the_settings_as_the_file_writes_them() {
        let mut config = Config::default();
        config.ui.theme = "solarized".to_owned();
        config.ssh.program = PathBuf::from("/home/me/bin/ssh");
        config.ssh.args = vec!["-o".to_owned(), "ServerAliveInterval=15".to_owned()];
        config.volumes.hide = vec!["/Volumes/My Disk".to_owned()];
        config.edit.editor = vec!["/home/me/bin/hx".to_owned(), "/home/me/x".to_owned()];
        let dialog = dialog_of(&config);
        let shown = dialog.config().unwrap();
        assert_eq!(shown, dialog.applied, "nothing changed");
        assert_eq!(shown.ui.theme, "solarized", "an unknown value is kept");
        assert_eq!(shown.ssh.program, Path::new("~/bin/ssh"), "paths from ~");
        assert_eq!(
            shown.edit.editor,
            ["~/bin/hx", "/home/me/x"],
            "its program too"
        );
        assert_eq!(shown.ssh.args, config.ssh.args);
        assert_eq!(shown.volumes.hide, config.volumes.hide);
    }

    #[test]
    fn an_empty_program_is_found() {
        let mut config = Config::default();
        config.ssh.program = PathBuf::from("/opt/ssh");
        let mut dialog = dialog_of(&config);
        category(&mut dialog, 3);
        typed(&mut dialog, " ");
        let (old, new) = dialog.handle(action(Action::Down)).change.unwrap();
        assert_eq!(old.ssh.program, Path::new("/opt/ssh"));
        assert_eq!(new.ssh.program, Path::new(""));
    }

    #[test]
    fn each_change_takes_effect_at_once() {
        let mut dialog = dialog();
        assert_eq!(dialog.context(), Context::DialogInput, "on the language");
        let event = dialog.handle(action(Action::Down));
        assert_eq!(event, ConfigEvent::default(), "the language did not change");
        let event = dialog.handle(action(Action::Down));
        assert_eq!(event, ConfigEvent::default(), "nor the formats");
        let event = dialog.handle(action(Action::Right));
        let (old, new) = event.change.unwrap();
        assert_eq!(
            (old.ui.theme.as_str(), new.ui.theme.as_str()),
            ("mc-classic", "terminal")
        );
        dialog.handle(action(Action::Down));
        assert_eq!(
            dialog.handle(action(Action::Confirm)),
            ConfigEvent::default(),
            "Enter opens the list"
        );
        assert_eq!(
            (dialog.context(), dialog.mode()),
            (Context::ComboBox, Mode::Normal)
        );
        assert_eq!(dialog.handle(action(Action::Down)), ConfigEvent::default());
        let (old, new) = dialog.handle(action(Action::Confirm)).change.unwrap();
        assert_eq!(old.ui.theme, "terminal", "the change before counts");
        assert_eq!(
            new.ui.borders,
            Borders::Single,
            "Enter takes the row under the cursor"
        );
        assert_eq!(dialog.context(), Context::Dialog);
        dialog.handle(action(Action::Toggle));
        dialog.handle(action(Action::Up));
        let event = dialog.handle(action(Action::Cancel));
        assert_eq!(event, ConfigEvent::default(), "Esc keeps the choice");
        assert_eq!(dialog.context(), Context::Dialog, "and the dialog");

        // A text field takes effect when the cursor leaves it.
        category(&mut dialog, 2);
        dialog.handle(action(Action::Down));
        typed(&mut dialog, "4");
        let (_, new) = dialog.handle(action(Action::Up)).change.unwrap();
        assert_eq!(new.transfer.parallel_jobs.get(), 4);
        // Or on Enter, which keeps the cursor there; or as the dialog closes.
        dialog.handle(action(Action::Down));
        dialog.handle(action(Action::DeleteToStart));
        typed(&mut dialog, "5");
        let event = dialog.handle(action(Action::Confirm));
        assert_eq!(event.change.unwrap().1.transfer.parallel_jobs.get(), 5);
        assert_eq!(dialog.row, 1);
        dialog.handle(action(Action::DeleteToStart));
        typed(&mut dialog, "3");
        let event = dialog.handle(action(Action::Cancel));
        assert!(event.closed);
        assert_eq!(event.change.unwrap().1.transfer.parallel_jobs.get(), 3);
    }

    #[test]
    fn g_g_and_g_apply_a_text_field_and_a_key_after_ctrl_o_leaves_insert_mode_on() {
        let mut dialog = dialog();
        category(&mut dialog, 2);
        dialog.handle(action(Action::Down));
        typed(&mut dialog, "4");
        dialog.handle(action(Action::NormalMode));
        let event = dialog.handle(action(Action::Home));
        assert_eq!(dialog.row, 0, "g g");
        assert_eq!(event.change.unwrap().1.transfer.parallel_jobs.get(), 4);
        // After Ctrl+o, j is the one command, and the next field is in Insert mode.
        category(&mut dialog, 3);
        dialog.handle(action(Action::AppendAtEnd));
        dialog.handle(action(Action::NormalOnce));
        assert_eq!(dialog.mode(), Mode::Normal);
        dialog.handle(action(Action::Down));
        assert_eq!((dialog.row, dialog.mode()), (1, Mode::Insert));
    }

    /// Presses the mouse on the first cell of `text`, with `offset` cells more, where `dialog`
    /// is drawn at 76 by 20.
    fn press_on(dialog: &mut Configuration, text: &str, offset: u16) -> ConfigEvent {
        let mut terminal = Terminal::new(TestBackend::new(76, 20)).unwrap();
        terminal
            .draw(|frame| dialog.render(frame, frame.area(), &Theme::terminal()))
            .unwrap();
        let mut at = super::super::mouse::find(terminal.backend().buffer(), text);
        at.x += offset;
        dialog.pointer(Pointer {
            press: Press::Click,
            at,
        })
    }

    #[test]
    fn the_mouse_picks_categories_and_changes_settings() {
        let mut dialog = dialog();
        assert_eq!(
            press_on(&mut dialog, "Transfers", 0),
            ConfigEvent::default()
        );
        assert_eq!((dialog.category, dialog.focus), (2, Focus::Sidebar));
        assert_eq!(
            press_on(&mut dialog, "Parallel jobs", 0),
            ConfigEvent::default()
        );
        assert_eq!((dialog.row, dialog.focus), (1, Focus::Settings));
        // On a text field, the cursor goes where clicked: before the `2`, at column 15.
        press_on(&mut dialog, "Parallel jobs", 15);
        typed(&mut dialog, "1");
        // Leaving it applies it; on the value of a check box, the click switches it too.
        let checked = format!("[{}]", Theme::terminal().glyphs.check);
        let (old, new) = press_on(&mut dialog, &checked, 0).change.unwrap();
        assert_eq!(old.transfer.parallel_jobs.get(), 2);
        assert_eq!(new.transfer.parallel_jobs.get(), 12);
        assert!(!new.transfer.atomic_upload);
        assert_eq!(dialog.row, 0);
        // On its name, a click only puts the cursor there.
        assert_eq!(
            press_on(&mut dialog, "Parallel jobs", 0),
            ConfigEvent::default()
        );
        assert_eq!(dialog.row, 1);

        // On the value of a combo box, the click opens its list, where a click takes a row.
        category(&mut dialog, 0);
        assert_eq!(
            press_on(&mut dialog, "[mc-classic", 3),
            ConfigEvent::default()
        );
        assert_eq!(dialog.context(), Context::ComboBox);
        let (_, new) = press_on(&mut dialog, " terminal ", 1).change.unwrap();
        assert_eq!(new.ui.theme, "terminal");
        assert_eq!(dialog.context(), Context::Dialog);
        press_on(&mut dialog, "[terminal", 0);
        assert_eq!(
            press_on(&mut dialog, "Interface", 0),
            ConfigEvent::default(),
            "a click outside the list closes it"
        );
        assert_eq!((dialog.context(), dialog.category), (Context::Dialog, 0));
    }

    #[test]
    fn draws_the_list_of_a_combo_box_over_the_settings() {
        let mut dialog = dialog();
        dialog.handle(action(Action::Down));
        dialog.handle(action(Action::Down));
        dialog.handle(action(Action::Toggle));
        insta::assert_snapshot!(draw(&mut dialog, 72, 18));
    }

    #[test]
    fn is_a_large_window() {
        let mut dialog = dialog();
        let screen = draw(&mut dialog, 160, 40);
        // 80% of 160 columns and of 40 rows.
        assert_eq!(window::frame_size(&screen), (128, 32), "{screen}");
    }

    #[test]
    fn every_category_has_an_icon() {
        for category in &dialog().categories {
            assert_eq!(
                category.icon.chars().count(),
                1,
                "{} has no single Nerd Font glyph",
                category.title
            );
        }
    }

    #[test]
    fn reads_every_category() {
        let mut dialog = dialog();
        typed(&mut dialog, "de");
        dialog.handle(action(Action::Down));
        typed(&mut dialog, "iso");
        dialog.handle(action(Action::Down));
        dialog.handle(action(Action::Right));
        dialog.handle(action(Action::Down));
        dialog.handle(action(Action::Right));
        dialog.handle(action(Action::Down));
        dialog.handle(action(Action::Toggle));
        for _ in 0..2 {
            dialog.handle(action(Action::Down));
        }
        dialog.handle(action(Action::Toggle));
        for _ in 0..2 {
            dialog.handle(action(Action::Down));
        }
        dialog.handle(action(Action::Toggle));
        dialog.handle(action(Action::Down));
        typed(&mut dialog, "page");
        dialog.handle(action(Action::Down));
        dialog.handle(action(Action::Toggle));
        dialog.handle(action(Action::End));
        dialog.handle(action(Action::Toggle));
        dialog.handle(action(Action::Up));
        dialog.handle(action(Action::Left));
        category(&mut dialog, 1);
        dialog.handle(action(Action::Toggle));
        dialog.handle(action(Action::Down));
        dialog.handle(action(Action::Toggle));
        dialog.handle(action(Action::Down));
        dialog.handle(action(Action::Toggle));
        category(&mut dialog, 2);
        dialog.handle(action(Action::Toggle));
        dialog.handle(action(Action::Down));
        typed(&mut dialog, "4");
        category(&mut dialog, 3);
        dialog.handle(action(Action::Down));
        typed(&mut dialog, "~/.ssh/work");
        dialog.handle(action(Action::Down));
        typed(&mut dialog, "-o \"SetEnv A=b c\"");
        dialog.handle(action(Action::Down));
        dialog.handle(action(Action::Toggle));
        dialog.handle(action(Action::Down));
        typed(&mut dialog, "0");
        dialog.handle(action(Action::Down));
        typed(&mut dialog, "");
        category(&mut dialog, 4);
        typed(&mut dialog, "/mnt/*");
        category(&mut dialog, 5);
        dialog.handle(action(Action::Toggle));
        dialog.handle(action(Action::Down));
        typed(&mut dialog, "~/.cargo/bin/zoxide");
        category(&mut dialog, 6);
        typed(&mut dialog, "$SHELL --rcfile \"${HOME}/my rc\" -ic");
        category(&mut dialog, 7);
        typed(&mut dialog, "/opt/rg");
        dialog.handle(action(Action::Down));
        typed(&mut dialog, "fdfind");
        for _ in 0..3 {
            dialog.handle(action(Action::Down));
        }
        typed(&mut dialog, "0");
        category(&mut dialog, 8);
        dialog.handle(action(Action::Down));
        typed(&mut dialog, "64");
        dialog.handle(action(Action::Down));
        dialog.handle(action(Action::Down));
        typed(&mut dialog, "\"~/My Apps/hx\" --vsplit");
        dialog.handle(action(Action::Down));
        typed(&mut dialog, "0");
        dialog.handle(action(Action::Down));
        dialog.handle(action(Action::Right));
        dialog.handle(action(Action::Down));
        dialog.handle(action(Action::Toggle));
        dialog.handle(action(Action::Down));
        typed(&mut dialog, " GitHub ");
        category(&mut dialog, 9);
        dialog.handle(action(Action::Right));
        dialog.handle(action(Action::Down));
        typed(&mut dialog, " info,noc_ssh=trace ");
        dialog.handle(action(Action::Down));
        typed(&mut dialog, "3");
        assert!(dialog.handle(action(Action::Cancel)).closed);
        let mut expected = Config::default();
        expected.ui.language = "de".to_owned();
        expected.ui.formats = "iso".to_owned();
        expected.ui.natural_sort = false;
        expected.ui.theme = "terminal".to_owned();
        expected.ui.borders = Borders::Single;
        expected.animations.windows = false;
        expected.animations.spinners = false;
        expected.animations.changes = false;
        expected.ui.icons = false;
        expected.ui.highlight_changes = false;
        expected.ui.tab_bar = TabBar::Frame;
        expected.ui.mouse = false;
        expected.ui.wheel = Wheel::Page;
        expected.ui.terminal_title = false;
        expected.transfer.atomic_upload = false;
        expected.transfer.parallel_jobs = NonZeroUsize::new(4).unwrap();
        expected.ssh.config_file = PathBuf::from("~/.ssh/work");
        expected.ssh.args = vec!["-o".to_owned(), "SetEnv A=b c".to_owned()];
        expected.ssh.multiplex = false;
        expected.ssh.sftp_timeout_secs = 0;
        expected.discovery.hide = Vec::new();
        expected.volumes.hide = vec!["/mnt/*".to_owned()];
        expected.zoxide.record = false;
        expected.zoxide.program = PathBuf::from("~/.cargo/bin/zoxide");
        let run = ["$SHELL", "--rcfile", "${HOME}/my rc", "-ic"].map(str::to_owned);
        expected.shell.run = Run::try_from(run.to_vec()).unwrap();
        expected.search.program = PathBuf::from("/opt/rg");
        expected.search.fd = PathBuf::from("fdfind");
        expected.search.delay_ms = 0;
        expected.viewer.host_part_kib = NonZeroUsize::new(64).unwrap();
        expected.edit.editor = vec!["~/My Apps/hx".to_owned(), "--vsplit".to_owned()];
        expected.edit.large_mib = 0;
        expected.diff.tool = DiffTool::Diff;
        expected.diff.split = true;
        expected.diff.syntax_theme = "GitHub".to_owned();
        expected.log.level = LogLevel::Debug;
        expected.log.filter = "info,noc_ssh=trace".to_owned();
        expected.log.keep_days = 3;
        assert_eq!(dialog.applied, expected);
        assert_eq!(
            run_text(&expected.shell.run),
            "$SHELL --rcfile \"${HOME}/my rc\" -ic"
        );
    }

    #[test]
    fn an_error_can_take_more_than_two_hint_rows_without_hiding_the_setting() {
        let mut dialog = dialog();
        dialog.error = Some(format!("Invalid value: {}: out of range", "x".repeat(100)));
        let screen = draw(&mut dialog, 50, 20);
        assert!(screen.contains("▌ ✗ Invalid value:"), "{screen}");
        assert!(screen.contains("out of range"), "{screen}");
        assert!(screen.contains("Language"), "{screen}");
    }

    #[test]
    fn an_invalid_text_keeps_the_cursor_and_says_why() {
        let cases: [(usize, usize, &str, &str); 19] = [
            (0, 0, "?", "is not auto or a language tag"),
            (0, 1, "not a tag", "is not auto, iso, or a language tag"),
            (0, 9, "0", "is not a step of the wheel"),
            (0, 9, "pages", "is not a step of the wheel"),
            (2, 1, "x", "is not a number of jobs"),
            (3, 2, "-F other_config", "Invalid extra ssh arguments"),
            (3, 4, "1m", "is not a number of seconds"),
            (3, 4, "65536", "is not a number of seconds"),
            (6, 0, "", "Shell needs a program"),
            (6, 0, "$SHELL ${HOME -c", "has no closing }"),
            (6, 0, "\"${1}\"", "\"${1}\" names no variable"),
            (6, 2, "-1", "is not a number of commands"),
            (7, 2, "0", "is not a number of results"),
            (7, 4, "65536", "is not a delay"),
            (8, 1, "0", "is not a number of KiB"),
            (8, 1, "many", "is not a number of KiB"),
            (
                8,
                4,
                "-1",
                "is not a number of MiB: it takes a whole number, 0 or more",
            ),
            (9, 1, "noc_ssh=loud", "is not a filter of the log"),
            (9, 2, "-1", "is not a number of days"),
        ];
        for (index, row, text, message) in cases {
            let mut dialog = dialog();
            category(&mut dialog, index);
            for _ in 0..row {
                dialog.handle(action(Action::Down));
            }
            let before = dialog.config().unwrap();
            dialog.handle(action(Action::DeleteToStart));
            dialog.handle(action(Action::DeleteToEnd));
            typed(&mut dialog, text);
            for key in [Action::Down, Action::NextField, Action::Confirm] {
                assert_eq!(
                    dialog.handle(action(key)),
                    ConfigEvent::default(),
                    "{message}"
                );
                assert_eq!((dialog.category, dialog.row), (index, row), "{message}");
                assert_eq!(dialog.focus, Focus::Settings);
            }
            let error = dialog.error.clone().unwrap();
            assert!(error.contains(message), "{error}");
            let screen = draw(&mut dialog, 76, 20);
            assert!(screen.contains(message), "{message}");
            // In an error, beside its bar, under the line over the hint.
            let lines: Vec<&str> = screen.lines().collect();
            let hint = lines.iter().position(|line| line.contains("║▌ ✗ "));
            let hint = hint.unwrap_or_else(|| panic!("{screen}"));
            assert!(lines[hint - 1].contains('┴'), "{screen}");
            // Esc puts back what was there and closes.
            let event = dialog.handle(action(Action::Cancel));
            assert_eq!(event.change, None);
            assert!(event.closed);
            assert_eq!(dialog.config().unwrap(), before);
            assert_eq!(dialog.error, None);
        }
    }

    #[test]
    fn lists_are_words_as_a_shell_reads_them() {
        let words = |text: &str| split_words(text);
        assert_eq!(words("  a b\tc "), ["a", "b", "c"]);
        assert_eq!(words(r#"-o "SetEnv A=b c""#), ["-o", "SetEnv A=b c"]);
        assert_eq!(words(r#"a\ b \"q\" "" x\\"#), ["a b", "\"q\"", "", "x\\"]);
        assert_eq!(words(""), Vec::<String>::new());
        let list: Vec<String> = ["/Volumes/My Disk", "a\"b", "", "c\\d", "plain"]
            .map(str::to_owned)
            .to_vec();
        assert_eq!(
            join_words(&list),
            r#""/Volumes/My Disk" a\"b "" c\\d plain"#
        );
        assert_eq!(split_words(&join_words(&list)), list);
    }

    #[test]
    fn tab_moves_between_the_categories_and_the_settings() {
        let mut dialog = dialog();
        dialog.handle(action(Action::NextField));
        assert_eq!(dialog.focus, Focus::Sidebar);
        dialog.handle(action(Action::NextField));
        assert_eq!(dialog.focus, Focus::Settings);
        dialog.handle(action(Action::PrevField));
        assert_eq!(dialog.focus, Focus::Sidebar);
        dialog.handle(action(Action::PrevField));
        assert_eq!(dialog.focus, Focus::Settings);
        // Left on a check box goes back to the categories; in a text field it moves the
        // cursor.
        let mut dialog = self::dialog();
        dialog.handle(action(Action::Left));
        assert_eq!(dialog.focus, Focus::Settings);
        for _ in 0..4 {
            dialog.handle(action(Action::Down));
        }
        dialog.handle(action(Action::Left));
        assert_eq!(dialog.focus, Focus::Sidebar);
        assert!(dialog.handle(action(Action::Cancel)).closed);
    }

    #[test]
    fn scrolls_to_the_cursor_with_a_scroll_bar_when_the_settings_do_not_fit() {
        let mut dialog = dialog();
        category(&mut dialog, 1);
        let tall = draw(&mut dialog, 72, 24);
        assert!(!tall.contains('█'), "{tall}");
        category(&mut dialog, 0);
        // Home and End in the language field move its cursor.
        dialog.handle(action(Action::Down));
        dialog.handle(action(Action::Down));
        dialog.handle(action(Action::End));
        let short = draw(&mut dialog, 72, 9);
        assert!(
            short.contains("Highlight changes") && !short.contains("Language"),
            "{short}"
        );
        assert!(short.contains('█') && short.contains('░'), "{short}");
        dialog.handle(action(Action::Home));
        let top = draw(&mut dialog, 72, 9);
        assert!(
            top.contains("Language") && !top.contains("Highlight changes"),
            "{top}"
        );
        assert!(top.contains("Takes effect after a restart"), "{top}");
    }

    #[test]
    fn its_scroll_bar_moves_the_cursor_in_the_settings_as_the_wheel() {
        let mut dialog = dialog();
        let drawn = draw(&mut dialog, 72, 12);
        assert!(drawn.contains('▲') && drawn.contains('▼'), "{drawn}");
        let bar = dialog.bar().unwrap();
        let last = dialog.settings().len() - 1;
        dialog.handle(action(Action::NextField));
        dialog.scroll(Scroll::By(Motion::Down));
        assert_eq!((dialog.focus, dialog.row), (Focus::Settings, 1));
        dialog.scroll(Scroll::By(Motion::PageDown));
        assert_eq!(dialog.row, (1 + dialog.page).min(last));
        dialog.scroll(Scroll::By(Motion::Up));
        assert_eq!(dialog.row, dialog.page.min(last));
        // Dragged to the bottom, the cursor comes onto the last page.
        let end = bar.dragged(0, u16::MAX);
        dialog.scroll(Scroll::To(end));
        draw(&mut dialog, 72, 12);
        assert_eq!(dialog.offset, last + 1 - dialog.page);
        assert!(dialog.row >= dialog.offset, "{}", dialog.row);
        dialog.scroll(Scroll::To(0));
        draw(&mut dialog, 72, 12);
        assert_eq!(dialog.offset, 0);
        assert_eq!(dialog.row, dialog.page - 1, "the nearest row on screen");
    }

    #[test]
    fn text_fields_take_vims_modes_and_show_what_visual_mode_selects() {
        let mut dialog = dialog();
        assert_eq!(dialog.mode(), Mode::Insert, "it opens on the language");
        dialog.handle(action(Action::NormalMode));
        dialog.handle(action(Action::NextField));
        dialog.handle(action(Action::PrevField));
        assert_eq!(dialog.mode(), Mode::Insert, "Shift+Tab, as Tab");
        dialog.handle(action(Action::NormalMode));
        dialog.handle(action(Action::Down));
        dialog.handle(action(Action::Up));
        assert_eq!(dialog.mode(), Mode::Normal, "j and k");
        for step in [Action::TextStart, Action::VisualMode, Action::WordEnd] {
            dialog.handle(action(step));
        }
        assert_eq!(dialog.mode(), Mode::Visual);
        let mut terminal = Terminal::new(TestBackend::new(80, 20)).unwrap();
        terminal
            .draw(|frame| dialog.render(frame, frame.area(), &Theme::mc_classic()))
            .unwrap();
        let buffer = terminal.backend().buffer();
        let reversed: String = buffer
            .content()
            .iter()
            .filter(|cell| cell.modifier.contains(Modifier::REVERSED))
            .map(ratatui::buffer::Cell::symbol)
            .collect();
        assert_eq!(reversed, "auto");
    }

    #[test]
    fn draws_the_categories_and_the_settings() {
        let mut dialog = Configuration::new(&Config::default(), Path::new(HOME), PRESETS, true);
        dialog.handle(action(Action::Down));
        insta::assert_snapshot!(draw(&mut dialog, 72, 18));
    }

    #[test]
    fn the_cursor_without_the_focus_keeps_the_colors_of_its_row_on_a_background_of_its_own() {
        let theme = Theme::mc_classic();
        let mut dialog = dialog();
        for _ in 0..4 {
            dialog.handle(action(Action::Down));
        }
        let colors = |dialog: &mut Configuration, texts: [&str; 3]| {
            let mut terminal = Terminal::new(TestBackend::new(72, 18)).unwrap();
            terminal
                .draw(|frame| dialog.render(frame, frame.area(), &theme))
                .unwrap();
            let buffer = terminal.backend().buffer();
            texts.map(|text| {
                let at = crate::tui::mouse::find(buffer, text);
                (Some(buffer[at].fg), Some(buffer[at].bg))
            })
        };
        let check = format!("[{}]", theme.glyphs.check);
        // Past the letter of Icons, which has its own color.
        let texts = ["Interface", "cons", &check];
        let idle = theme.unfocused_cursor(theme.dialog);
        let idle = (idle.fg, idle.bg);
        let focused = Colors::plain(&theme).focused_style();
        let focused = (focused.fg, focused.bg);
        let [category, label, check_box] = colors(&mut dialog, texts);
        assert_eq!(
            category, idle,
            "the category, while the settings have the focus"
        );
        assert_eq!((label, check_box), (focused, focused));

        dialog.handle(action(Action::PrevField));
        assert_eq!(dialog.focus, Focus::Sidebar);
        let [category, label, check_box] = colors(&mut dialog, texts);
        assert_eq!(category, focused);
        assert_eq!(
            label, idle,
            "the setting, while the categories have the focus"
        );
        let bracket = theme.unfocused_cursor(theme.dialog.patch(theme.dialog_bracket));
        assert_eq!(check_box, (bracket.fg, bracket.bg), "its check box too");
    }

    #[test]
    fn every_setting_has_a_letter_of_its_own_in_its_category() {
        let dialog = dialog();
        for category in &dialog.categories {
            let letters: Vec<char> = category
                .settings
                .iter()
                .filter_map(|setting| setting.label.letter())
                .collect();
            assert_eq!(letters.len(), category.settings.len(), "{}", category.title);
            let mut unique = letters.clone();
            unique.sort_unstable();
            unique.dedup();
            assert_eq!(
                unique.len(),
                letters.len(),
                "{}: {letters:?}",
                category.title
            );
        }
        let digits: Vec<Option<char>> =
            dialog.category_labels().iter().map(Label::letter).collect();
        assert_eq!(
            digits,
            "1234567890".chars().map(Some).collect::<Vec<_>>(),
            "the categories have their digits"
        );
    }

    #[test]
    fn draws_the_letters_apart() {
        let mut dialog = dialog();
        let mut underlined = |width| {
            // Tall enough for every setting of the first category and the wrapped restart hint.
            let mut terminal = Terminal::new(TestBackend::new(width, 30)).unwrap();
            terminal
                .draw(|frame| dialog.render(frame, frame.area(), &Theme::terminal()))
                .unwrap();
            let buffer = terminal.backend().buffer().clone();
            let underlined: String = buffer
                .content()
                .iter()
                .filter(|cell| cell.modifier.contains(Modifier::UNDERLINED))
                .map(ratatui::buffer::Cell::symbol)
                .collect();
            (underlined, terminal.backend().to_string())
        };
        assert_eq!(underlined(76).0, "1L2F3T4B5I6h7r8s9M0weKdnac");
        // Names cut short keep the letter before the cut, as Command line its 7 and Show hidden
        // files its h, and lose one after it, as Default search mode its s and Key hints delay
        // its d and Highlight changes its c.
        let (letters, screen) = underlined(40);
        assert!(screen.contains(" 7 Co"), "{screen}");
        assert_eq!(letters, "1L2F3T4B5I6h7r89M0weKna", "{screen}");
    }

    #[test]
    fn alt_and_a_digit_shows_its_category() {
        let mut dialog = dialog();
        typed(&mut dialog, "de");
        let event = dialog.handle(Resolved::Hotkey('3'));
        let (old, new) = event.change.unwrap();
        assert_eq!(
            (old.ui.language.as_str(), new.ui.language.as_str()),
            ("auto", "de")
        );
        assert_eq!((dialog.category, dialog.focus), (2, Focus::Sidebar));
        assert_eq!(dialog.context(), Context::Dialog);
        assert_eq!(dialog.handle(Resolved::Hotkey('1')), ConfigEvent::default());
        assert_eq!(
            (dialog.category, dialog.focus, dialog.row),
            (0, Focus::Sidebar, 0)
        );
        assert_eq!(dialog.handle(Resolved::Hotkey('9')), ConfigEvent::default());
        assert_eq!((dialog.category, dialog.focus), (8, Focus::Sidebar));
        assert_eq!(dialog.handle(Resolved::Hotkey('0')), ConfigEvent::default());
        assert_eq!(
            (dialog.category, dialog.focus),
            (9, Focus::Sidebar),
            "the tenth"
        );
    }

    #[test]
    fn alt_and_a_letter_acts_on_its_setting() {
        let mut dialog = dialog();
        // From the language, typed in and so applied: the icons switch.
        typed(&mut dialog, "de");
        let (old, new) = dialog.handle(Resolved::Hotkey('i')).change.unwrap();
        assert_eq!((old.ui.language.as_str(), old.ui.icons), ("auto", true));
        assert_eq!((new.ui.language.as_str(), new.ui.icons), ("de", false));
        assert_eq!((dialog.focus, dialog.row), (Focus::Settings, 4));
        // A combo box opens its list, in either case of its letter.
        assert_eq!(dialog.handle(Resolved::Hotkey('T')), ConfigEvent::default());
        assert_eq!((dialog.context(), dialog.row), (Context::ComboBox, 2));
        assert_eq!(
            dialog.handle(Resolved::Hotkey('w')),
            ConfigEvent::default(),
            "the list's letters alone, which its choices have not"
        );
        dialog.handle(action(Action::End));
        let (_, new) = dialog.handle(action(Action::Confirm)).change.unwrap();
        assert_eq!(new.ui.theme, "terminal");
        // A text field gets the focus in Insert mode, from the categories too.
        dialog.handle(action(Action::PrevField));
        assert_eq!(dialog.handle(Resolved::Hotkey('w')), ConfigEvent::default());
        assert_eq!((dialog.focus, dialog.row), (Focus::Settings, 9));
        assert_eq!(
            (dialog.context(), dialog.mode()),
            (Context::DialogInput, Mode::Insert)
        );
        dialog.handle(action(Action::NormalMode));
        dialog.handle(Resolved::Hotkey('w'));
        assert_eq!(
            (dialog.row, dialog.mode()),
            (9, Mode::Insert),
            "its own letter"
        );
        // From a field in Normal mode, the next one is in Insert mode all the same.
        dialog.handle(action(Action::NormalMode));
        dialog.handle(Resolved::Hotkey('d'));
        assert_eq!((dialog.row, dialog.mode()), (12, Mode::Insert));
        // Leaving a field that holds something invalid keeps the cursor and says why.
        dialog.handle(Resolved::Hotkey('w'));
        typed(&mut dialog, "0");
        assert_eq!(dialog.handle(Resolved::Hotkey('b')), ConfigEvent::default());
        assert_eq!((dialog.row, dialog.mode()), (9, Mode::Insert));
        assert!(dialog.error.is_some());
        assert_eq!(dialog.handle(Resolved::Hotkey('2')), ConfigEvent::default());
        assert_eq!((dialog.category, dialog.focus), (0, Focus::Settings));
        typed(&mut dialog, "page");
        let (_, new) = dialog.handle(Resolved::Hotkey('b')).change.unwrap();
        assert_eq!(
            (new.ui.wheel, new.ui.borders),
            (Wheel::Page, Borders::Double)
        );
        assert_eq!((dialog.row, dialog.error.as_deref()), (3, None));
        assert_eq!(dialog.context(), Context::ComboBox, "its list");
    }

    #[test]
    fn a_letter_that_nothing_shown_has_does_nothing() {
        let mut dialog = dialog();
        typed(&mut dialog, "de");
        // `z` is no setting's; `p` is Parallel jobs', which Transfers shows.
        for c in ['z', 'p', '!'] {
            assert_eq!(dialog.handle(Resolved::Hotkey(c)), ConfigEvent::default());
            assert_eq!(
                (dialog.focus, dialog.category, dialog.row),
                (Focus::Settings, 0, 0)
            );
            assert_eq!(dialog.mode(), Mode::Insert);
        }
        assert_eq!(
            dialog.settings()[0].text(),
            "de",
            "still typed, not applied"
        );
        assert_eq!(dialog.applied.ui.language, "auto");
    }
}
