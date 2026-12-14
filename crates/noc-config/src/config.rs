use std::fs;
use std::io;
use std::num::NonZeroUsize;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::write::write_new;
use crate::{ConfigError, Run};

/// Commented default configuration written by `noc config init`.
///
/// It parses to [`Config::default()`].
pub const DEFAULT_CONFIG: &str = include_str!("../assets/default-config.toml");

/// Settings from `config.toml`. Every section and field is optional.
///
/// Unknown keys are errors, so a typo does not silently fall back to a default.
#[derive(Debug, Clone, PartialEq, Eq, Default, Deserialize, Serialize)]
#[serde(default, deny_unknown_fields)]
pub struct Config {
    /// `[ssh]`: how the system OpenSSH client is run.
    pub ssh: SshConfig,
    /// `[discovery]`: which hosts from `ssh_config` are listed.
    pub discovery: DiscoveryConfig,
    /// `[volumes]`: which mounted volumes the location menu lists.
    pub volumes: VolumesConfig,
    /// `[ui]`: how the TUI looks.
    pub ui: UiConfig,
    /// `[animations]`: what moves on screen.
    pub animations: AnimationsConfig,
    /// `[transfer]`: how files are copied.
    pub transfer: TransferConfig,
    /// `[zoxide]`: the directories zoxide ranks, for jumping to them.
    pub zoxide: ZoxideConfig,
    /// `[shell]`: the command line of `!` and `:`.
    pub shell: ShellConfig,
    /// `[search]`: the search of the files below the panel's directory, `f /` and `f f`.
    pub search: SearchConfig,
    /// `[viewer]`: how the viewer, F3, reads a file.
    pub viewer: ViewerConfig,
    /// `[edit]`: when F4 asks before it edits a file.
    pub edit: EditConfig,
    /// `[diff]`: how `f d` shows what differs between files and directories.
    pub diff: DiffConfig,
    /// `[log]`: what the TUI writes to its log.
    pub log: LogConfig,
}

/// The `[log]` section: the TUI writes a log file of its own for each run, in the state
/// directory, and keeps the last few (ADR 0067).
#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize)]
#[serde(default, deny_unknown_fields)]
pub struct LogConfig {
    /// The least severe events it writes. Default: `info`.
    pub level: LogLevel,
    /// Directives such as `info,noc_ssh=trace`, which take the place of
    /// [`level`](Self::level) unless empty; the TUI checks them. Default: none.
    pub filter: String,
    /// How many days a log file is kept after it was last written to; older ones are removed,
    /// but never this run's. `0` keeps them all. Default: `7`.
    pub keep_days: u16,
}

impl Default for LogConfig {
    fn default() -> Self {
        Self {
            level: LogLevel::default(),
            filter: String::new(),
            keep_days: 7,
        }
    }
}

/// The least severe events the log gets: `log.level`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Deserialize, Serialize)]
#[serde(rename_all = "kebab-case")]
pub enum LogLevel {
    /// None at all.
    Off,
    Error,
    Warn,
    #[default]
    Info,
    Debug,
    Trace,
}

impl LogLevel {
    /// As `config.toml` writes it, which is also a directive of a filter.
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Off => "off",
            Self::Error => "error",
            Self::Warn => "warn",
            Self::Info => "info",
            Self::Debug => "debug",
            Self::Trace => "trace",
        }
    }
}

/// The `[viewer]` section: the viewer reads a file in parts and keeps a window of them, so
/// that a file of any size opens at once and takes no more memory than the window.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize)]
#[serde(default, deny_unknown_fields)]
pub struct ViewerConfig {
    /// Mebibytes of a part of a local file: how much it reads at once, before showing anything
    /// and again each time scrolling reaches the edge of what it holds. Default: `1`.
    pub part_mib: NonZeroUsize,
    /// Kibibytes of a part of a file on a host, where every part read is sent over the
    /// connection, so a smaller part shows sooner on a slow one. Default: `256`.
    pub host_part_kib: NonZeroUsize,
    /// Mebibytes of the parts it holds at once; the ones farthest away go, to be read again
    /// when scrolling comes back. At least two parts; less counts as two. Default: `128`.
    pub window_mib: NonZeroUsize,
}

impl Default for ViewerConfig {
    fn default() -> Self {
        Self {
            part_mib: NonZeroUsize::MIN,
            host_part_kib: NonZeroUsize::new(256).unwrap_or(NonZeroUsize::MIN),
            window_mib: NonZeroUsize::new(128).unwrap_or(NonZeroUsize::MIN),
        }
    }
}

/// The `[edit]` section: F4 edits a file in the editor, after a question if the file looks
/// binary or is large.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize)]
#[serde(default, deny_unknown_fields)]
pub struct EditConfig {
    /// The editor: a program, a name looked up in `PATH` or a path, and its arguments, such as
    /// `["code", "-w"]`. Empty: the first of `$VISUAL`, `$EDITOR`, `editor`, `vi`, and `nano`
    /// that `PATH` has. Default: empty.
    pub editor: Vec<String>,
    /// F4 asks first before it edits a file of more mebibytes, as the editor of mc does; `0`
    /// never asks for the size. Default: `64`.
    pub large_mib: u64,
}

impl Default for EditConfig {
    fn default() -> Self {
        Self {
            editor: Vec::new(),
            large_mib: 64,
        }
    }
}

/// The `[diff]` section: `f d` shows what differs between the files or directories under the
/// cursors of the panels, in the viewer.
#[derive(Debug, Clone, PartialEq, Eq, Default, Deserialize, Serialize)]
#[serde(default, deny_unknown_fields)]
pub struct DiffConfig {
    /// What shows the differences: `diff`, or delta, which shows what `diff` prints. Default:
    /// `auto`.
    pub tool: DiffTool,
    /// delta shows the two side by side, in two columns, rather than one below the other;
    /// Ctrl+w v and F8 switch in the viewer. `diff` shows them one below the other. Default:
    /// `false`.
    pub split: bool,
    /// The colors of the code that delta shows, a name of `delta --list-syntax-themes`; empty,
    /// those of `ui.theme`. Default: empty.
    pub syntax_theme: String,
}

/// What `f d` shows the differences with: `diff.tool`. Both programs are found in `PATH`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Deserialize, Serialize)]
#[serde(rename_all = "kebab-case")]
pub enum DiffTool {
    /// delta where `PATH` has it, else `diff`.
    #[default]
    Auto,
    /// `diff` alone, in its colors.
    Diff,
    /// What `diff` prints, shown by delta.
    Delta,
}

/// The `[search]` section: the search of a whole tree with ripgrep, or of the names in it with
/// fd, which `f /` and `f f` start in a panel.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize)]
#[serde(default, deny_unknown_fields)]
pub struct SearchConfig {
    /// The ripgrep program for local directories: a name looked up in `PATH`, or a path; empty,
    /// `rg`. On a host, `rg` in the host's `PATH` runs. Default: empty.
    pub program: PathBuf,
    /// The fd program for local directories, likewise; empty, `fd`, or `fdfind` where `PATH`
    /// has no `fd`. On a host, `fd` in the host's `PATH` runs, or `fdfind`. Default: empty.
    pub fd: PathBuf,
    /// It stops after finding this many lines, or files and directories when it lists them.
    /// Default: `10000`.
    pub max_results: NonZeroUsize,
    /// The most lines it finds in one file. Default: `100`.
    pub max_per_file: NonZeroUsize,
    /// How long it waits after a key before it searches again, in milliseconds, so that a word
    /// typed starts one search. Default: `400`.
    pub delay_ms: u16,
}

impl Default for SearchConfig {
    fn default() -> Self {
        Self {
            program: PathBuf::new(),
            fd: PathBuf::new(),
            max_results: NonZeroUsize::new(10_000).unwrap_or(NonZeroUsize::MIN),
            max_per_file: NonZeroUsize::new(100).unwrap_or(NonZeroUsize::MIN),
            delay_ms: 400,
        }
    }
}

/// The `[shell]` section.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize)]
#[serde(default, deny_unknown_fields)]
pub struct ShellConfig {
    /// What runs a command, locally and on a host without a `run` of its own in `hosts.toml`.
    /// Default: `["$SHELL", "-i", "-c"]`.
    pub run: Run,
    /// How many commands of the command line `history.toml` keeps, of all hosts together; `0`
    /// keeps none. Default: `500`, as bash's `HISTSIZE`.
    pub history_size: usize,
    /// When the output of a command stays on screen until a key. Default: `always`.
    pub pause: Pause,
}

impl Default for ShellConfig {
    fn default() -> Self {
        Self {
            run: Run::default(),
            history_size: 500,
            pause: Pause::default(),
        }
    }
}

/// When the output of a command of the command line stays on screen until a key, instead of
/// the panels coming back at once: `shell.pause`. Ctrl+o shows the output later either way.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Deserialize, Serialize)]
#[serde(rename_all = "kebab-case")]
pub enum Pause {
    /// After every command, as mc without a subshell.
    #[default]
    Always,
    /// After a command that failed.
    OnError,
    Never,
}

/// The `[zoxide]` section.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize)]
#[serde(default, deny_unknown_fields)]
pub struct ZoxideConfig {
    /// The zoxide program: a name looked up in `PATH`, or a path; empty, `zoxide`. Default:
    /// empty.
    pub program: PathBuf,
    /// Whether local directories where the user did something, such as copy, delete, or view a
    /// file, are added to zoxide; merely passing through does not count. Nothing happens
    /// without zoxide. Default: `true`.
    pub record: bool,
}

impl Default for ZoxideConfig {
    fn default() -> Self {
        Self {
            program: PathBuf::new(),
            record: true,
        }
    }
}

/// The `[transfer]` section.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize)]
#[serde(default, deny_unknown_fields)]
pub struct TransferConfig {
    /// Whether a copy, or a file saved, is written under a hidden temporary name next to its
    /// target and renamed when complete, so that the target never holds part of a file;
    /// otherwise the target is written directly. Default: `true`.
    pub atomic_upload: bool,
    /// How many jobs run at once; later ones wait their turn. Editing (F4) never waits.
    /// Default: `2`.
    pub parallel_jobs: NonZeroUsize,
}

impl Default for TransferConfig {
    fn default() -> Self {
        Self {
            atomic_upload: true,
            parallel_jobs: NonZeroUsize::new(2).unwrap_or(NonZeroUsize::MIN),
        }
    }
}

/// The `[ui]` section. Values are checked by the TUI, which knows its languages.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize)]
#[serde(default, deny_unknown_fields)]
#[expect(
    clippy::struct_excessive_bools,
    reason = "each bool is a switch of its own in `config.toml`, not a state"
)]
pub struct UiConfig {
    /// Interface language as a language tag such as `en-US`, or `auto` for the system locale.
    /// Default: `auto`.
    pub language: String,
    /// How dates and numbers are written, and the order of names: `auto` for the system's,
    /// `iso` for neutral ones, or a language tag that names a region's. Default: `auto`.
    pub formats: String,
    /// Whether panels sort names as the language of the formats orders them, with the numbers
    /// in them by value (`file2` before `file10`); otherwise by their characters, ignoring
    /// case. Default: `true`.
    pub natural_sort: bool,
    /// A built-in color theme: `mc-classic`, `terminal`, `noon-dark`, `noon-light`,
    /// `catppuccin-mocha`, or `catppuccin-latte`. Default: `mc-classic`.
    pub theme: String,
    /// The lines that frame panels and dialogs. Default: `double`.
    pub borders: Borders,
    /// Whether names get Nerd Font icons; otherwise mc's type markers (`/`, `*`, `@`, …).
    /// Needs a Nerd Font in the terminal. Default: `true`.
    pub icons: bool,
    /// Whether panels start out showing files whose names begin with a dot. Default: `true`.
    pub show_hidden: bool,
    /// Whether a panel that reads its directory again lights for a moment the rows that came,
    /// changed, or went, which stay in place. Default: `true`.
    pub highlight_changes: bool,
    /// How each field that searches matches what is typed the first time it opens while Noon
    /// Commander runs; it then keeps the way it had last. Default: `fzf`.
    pub default_search_mode: SearchMode,
    /// When the menu bar of F9 shows. Default: `on-demand`.
    pub menu_bar: MenuBar,
    /// Where a panel with more than one tab shows them. Default: `line`.
    pub tab_bar: TabBar,
    /// Whether the mouse clicks and scrolls; the terminal then selects text only with a
    /// modifier, such as Shift or Option. Default: `true`.
    pub mouse: bool,
    /// How far the mouse wheel scrolls. Default: `3` lines.
    pub wheel: Wheel,
    /// Whether the terminal's window or tab is titled with the active panel's directory while
    /// Noon Commander runs. Default: `true`.
    pub terminal_title: bool,
    /// Whether the keys that can follow a key that starts longer sequences, such as g or Ctrl+w,
    /// show after [`which_key_delay_ms`](Self::which_key_delay_ms), as which-key shows them;
    /// such a key then waits for the next one. Default: `true`.
    pub which_key: bool,
    /// How long after such a key the keys that can follow it show, in milliseconds.
    /// Default: `500`.
    pub which_key_delay_ms: u16,
}

impl Default for UiConfig {
    fn default() -> Self {
        Self {
            language: "auto".to_owned(),
            formats: "auto".to_owned(),
            natural_sort: true,
            theme: "mc-classic".to_owned(),
            borders: Borders::default(),
            icons: true,
            show_hidden: true,
            highlight_changes: true,
            default_search_mode: SearchMode::default(),
            menu_bar: MenuBar::default(),
            tab_bar: TabBar::default(),
            mouse: true,
            wheel: Wheel::default(),
            terminal_title: true,
            which_key: true,
            which_key_delay_ms: 500,
        }
    }
}

/// The `[animations]` section: what moves on screen.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize)]
#[serde(default, deny_unknown_fields)]
pub struct AnimationsConfig {
    /// Whether a window's frame grows from its middle as it opens and shrinks back as it
    /// closes. Default: `true`.
    pub windows: bool,
    /// Whether the dots in front of what waits, such as a directory being read, turn, and a shine
    /// crosses what is still to come; otherwise a still mark stands for the dots and the shine
    /// rests. Default: `true`.
    pub spinners: bool,
    /// Whether the rows that `ui.highlight_changes` lights fade out, as those that went do;
    /// otherwise they go at once. Default: `true`.
    pub changes: bool,
}

impl Default for AnimationsConfig {
    fn default() -> Self {
        Self {
            windows: true,
            spinners: true,
            changes: true,
        }
    }
}

/// How far a step of the mouse wheel scrolls: `ui.wheel`, a number of lines or `"page"`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Wheel {
    /// So many lines, from 1 to [`Wheel::MAX_LINES`].
    Lines(u8),
    /// A page, as the keys `PageUp` and `PageDown` move.
    Page,
}

impl Wheel {
    /// The most lines a step scrolls.
    pub const MAX_LINES: u8 = 20;

    /// The value of `ui.wheel` in `text`: a number of lines, or `page`.
    pub fn parse(text: &str) -> Option<Self> {
        if text == "page" {
            return Some(Self::Page);
        }
        let lines = text.parse::<u8>().ok()?;
        (1..=Self::MAX_LINES)
            .contains(&lines)
            .then_some(Self::Lines(lines))
    }
}

impl Default for Wheel {
    fn default() -> Self {
        Self::Lines(3)
    }
}

impl std::fmt::Display for Wheel {
    /// As `config.toml` writes it, without quotes.
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Lines(lines) => write!(formatter, "{lines}"),
            Self::Page => formatter.write_str("page"),
        }
    }
}

impl Serialize for Wheel {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        match self {
            Self::Lines(lines) => serializer.serialize_u8(*lines),
            Self::Page => serializer.serialize_str("page"),
        }
    }
}

impl<'de> Deserialize<'de> for Wheel {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        struct Visitor;

        impl serde::de::Visitor<'_> for Visitor {
            type Value = Wheel;

            fn expecting(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
                write!(
                    formatter,
                    "a number of lines from 1 to {}, or \"page\"",
                    Wheel::MAX_LINES
                )
            }

            fn visit_i64<E: serde::de::Error>(self, value: i64) -> Result<Wheel, E> {
                u8::try_from(value)
                    .ok()
                    .filter(|lines| (1..=Wheel::MAX_LINES).contains(lines))
                    .map(Wheel::Lines)
                    .ok_or_else(|| E::invalid_value(serde::de::Unexpected::Signed(value), &self))
            }

            fn visit_u64<E: serde::de::Error>(self, value: u64) -> Result<Wheel, E> {
                i64::try_from(value)
                    .map_err(|_| E::invalid_value(serde::de::Unexpected::Unsigned(value), &self))
                    .and_then(|value| self.visit_i64(value))
            }

            fn visit_str<E: serde::de::Error>(self, value: &str) -> Result<Wheel, E> {
                match value {
                    "page" => Ok(Wheel::Page),
                    _ => Err(E::invalid_value(serde::de::Unexpected::Str(value), &self)),
                }
            }
        }

        deserializer.deserialize_any(Visitor)
    }
}

/// The lines that frame panels and dialogs: `ui.borders`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Deserialize, Serialize)]
#[serde(rename_all = "kebab-case")]
pub enum Borders {
    /// `═`, `║`, `╔`, …, as mc draws them.
    #[default]
    Double,
    /// `─`, `│`, `┌`, ….
    Single,
}

/// How a field that searches matches what is typed the first time it opens:
/// `ui.default_search_mode`. Quick search and the filters of the lists (the location menu, the
/// tab menu, the zoxide window, the workspaces, the command history, the list of the key hints)
/// start in it; the search of a tree and the pattern of `g +` and `g -` too, which have no fzf
/// mode and take it as a regular expression and a shell pattern; and the list of completions,
/// whose plain mode is the start of a name, and which takes a regular expression as it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Deserialize, Serialize)]
#[serde(rename_all = "kebab-case")]
pub enum SearchMode {
    /// The text as it is, anywhere; the zoxide window gives it to zoxide as keywords.
    Plain,
    /// As fzf does: the characters in order, not necessarily together, best matches first.
    #[default]
    Fzf,
    /// A regular expression.
    Regex,
}

/// When the menu bar of F9 shows: `ui.menu_bar`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Deserialize, Serialize)]
#[serde(rename_all = "kebab-case")]
pub enum MenuBar {
    /// Only while a menu is open, over the top line of the panels, as in Far Manager.
    #[default]
    OnDemand,
    /// Always, above the panels, as in mc.
    Always,
}

/// Where a panel with more than one tab shows them: `ui.tab_bar`. A panel with one tab shows
/// none.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Deserialize, Serialize)]
#[serde(rename_all = "kebab-case")]
pub enum TabBar {
    /// On a line of its own above the panel, as in Total Commander.
    #[default]
    Line,
    /// In the top line of the panel's frame, in place of its title; it takes no room.
    Frame,
}

/// The `[ssh]` section.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize)]
#[serde(default, deny_unknown_fields)]
pub struct SshConfig {
    /// The ssh program: a name looked up in `PATH`, or a path; empty, `ssh`. Default: empty.
    pub program: PathBuf,
    /// Replaces `~/.ssh/config` and `/etc/ssh/ssh_config`, like `ssh -F`, for connections and
    /// host discovery; empty, it replaces none. Default: empty.
    pub config_file: PathBuf,
    /// Extra arguments for every ssh invocation. Default: none.
    pub args: Vec<String>,
    /// Whether to share one `ControlMaster` connection per host. Default: `true`.
    pub multiplex: bool,
    /// Seconds a host's SFTP server may send nothing while requests wait for it; then a dialog
    /// asks whether to reconnect, or to wait as long again (ADR 0099). `0` waits forever.
    /// Default: `60`.
    pub sftp_timeout_secs: u16,
}

impl Default for SshConfig {
    fn default() -> Self {
        Self {
            program: PathBuf::new(),
            config_file: PathBuf::new(),
            args: Vec::new(),
            multiplex: true,
            sftp_timeout_secs: 60,
        }
    }
}

/// The `[discovery]` section.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize)]
#[serde(default, deny_unknown_fields)]
pub struct DiscoveryConfig {
    /// Host aliases to leave out of the location menu, as patterns with `*` and `?`. Default:
    /// `github.com`, `gitlab.com`, and `bitbucket.org`.
    pub hide: Vec<String>,
}

impl Default for DiscoveryConfig {
    fn default() -> Self {
        Self {
            hide: ["github.com", "gitlab.com", "bitbucket.org"]
                .map(String::from)
                .into(),
        }
    }
}

/// The `[volumes]` section.
#[derive(Debug, Clone, PartialEq, Eq, Default, Deserialize, Serialize)]
#[serde(default, deny_unknown_fields)]
pub struct VolumesConfig {
    /// Mount points to leave out of the location menu, as patterns with `*` and `?`, such as
    /// `/Volumes/Backup*`. The system volume is always listed. Default: none.
    pub hide: Vec<String>,
}

impl Config {
    /// Loads the configuration from `path`; a missing file yields the defaults.
    ///
    /// A leading `~` is expanded to `home`, see [`expand_tilde`](Self::expand_tilde).
    ///
    /// # Errors
    ///
    /// [`ConfigError::Read`] if the file cannot be read, [`ConfigError::HostsMoved`] if it has a
    /// `[hosts]` table, [`ConfigError::Parse`] if it is not valid TOML or does not match the
    /// schema.
    pub fn load(path: &Path, home: &Path) -> Result<Self, ConfigError> {
        let text = match fs::read_to_string(path) {
            Ok(text) => text,
            Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(Self::default()),
            Err(source) => {
                return Err(ConfigError::Read {
                    path: path.to_path_buf(),
                    source,
                });
            }
        };
        let mut config = Self::from_toml(&text, path)?;
        config.expand_tilde(home);
        Ok(config)
    }

    /// Parses TOML text; `origin` is only used in errors. Does not expand `~`.
    ///
    /// # Errors
    ///
    /// [`ConfigError::HostsMoved`] if `text` has a `[hosts]` table, [`ConfigError::Parse`] if it
    /// is not valid TOML or does not match the schema.
    pub fn from_toml(text: &str, origin: &Path) -> Result<Self, ConfigError> {
        // Older versions kept the hosts here; say where they went rather than that the key is
        // unknown.
        if toml::from_str::<toml::Table>(text).is_ok_and(|table| table.contains_key("hosts")) {
            return Err(ConfigError::HostsMoved {
                path: origin.to_path_buf(),
            });
        }
        toml::from_str(text).map_err(|source| ConfigError::Parse {
            path: origin.to_path_buf(),
            source: Box::new(source),
        })
    }

    /// Expands a leading `~` or `~/` to `home` in [`SshConfig::program`],
    /// [`SshConfig::config_file`], [`ZoxideConfig::program`], [`SearchConfig::program`],
    /// [`SearchConfig::fd`], and the program of [`EditConfig::editor`]. `~user` is left alone.
    pub fn expand_tilde(&mut self, home: &Path) {
        expand_tilde_in(&mut self.ssh.program, home);
        expand_tilde_in(&mut self.ssh.config_file, home);
        expand_tilde_in(&mut self.zoxide.program, home);
        expand_tilde_in(&mut self.search.program, home);
        expand_tilde_in(&mut self.search.fd, home);
        if let Some(program) = self.edit.editor.first_mut() {
            let mut path = PathBuf::from(&*program);
            expand_tilde_in(&mut path, home);
            // A home that is not UTF-8 leaves it as it was.
            if let Ok(expanded) = path.into_os_string().into_string() {
                *program = expanded;
            }
        }
    }
}

fn expand_tilde_in(path: &mut PathBuf, home: &Path) {
    // Matches whole components, so `~user` and `~foo/bar` do not count.
    let Ok(rest) = path.strip_prefix("~") else {
        return;
    };
    let expanded = if rest.is_empty() {
        home.to_path_buf()
    } else {
        home.join(rest)
    };
    *path = expanded;
}

/// Writes [`DEFAULT_CONFIG`] to `path`, creating parent directories; with `force`, replaces the
/// file there atomically, so a write that fails leaves it whole.
///
/// # Errors
///
/// [`ConfigError::AlreadyExists`] if `path` exists, unless `force` is set;
/// [`ConfigError::Write`] if the file or its parent directories cannot be created or written.
pub fn write_default_config(path: &Path, force: bool) -> Result<(), ConfigError> {
    write_new(path, DEFAULT_CONFIG, force)
}

#[cfg(test)]
mod tests {
    use std::fs;
    use std::io;
    use std::num::NonZeroUsize;
    use std::os::unix::fs::PermissionsExt as _;
    use std::path::{Path, PathBuf};

    use super::{
        AnimationsConfig, Borders, Config, DEFAULT_CONFIG, DiffConfig, DiffTool, DiscoveryConfig,
        EditConfig, LogConfig, LogLevel, MenuBar, Pause, SearchConfig, SearchMode, ShellConfig,
        SshConfig, TabBar, TransferConfig, UiConfig, ViewerConfig, VolumesConfig, Wheel,
        ZoxideConfig,
    };
    use crate::{ConfigError, Run, write_default_config};

    const ORIGIN: &str = "/cfg/noc/config.toml";

    fn parse(text: &str) -> Config {
        Config::from_toml(text, Path::new(ORIGIN)).unwrap()
    }

    fn assert_parse_error(text: &str) {
        match Config::from_toml(text, Path::new(ORIGIN)) {
            Err(ConfigError::Parse { path, .. }) => assert_eq!(path, Path::new(ORIGIN)),
            other => panic!("expected a parse error for {text:?}, got {other:?}"),
        }
    }

    fn strings(values: &[&str]) -> Vec<String> {
        values.iter().map(|value| (*value).to_owned()).collect()
    }

    const FULL: &str = r#"
        [ssh]
        program = "/opt/homebrew/bin/ssh"
        config_file = "/etc/noc/ssh_config"
        args = ["-o", "ServerAliveInterval=15"]
        multiplex = false
        sftp_timeout_secs = 300

        [discovery]
        hide = ["*.internal", "git?"]

        [volumes]
        hide = ["/Volumes/Backup*"]

        [ui]
        language = "de-DE"
        formats = "iso"
        natural_sort = false
        theme = "terminal"
        borders = "single"
        icons = false
        show_hidden = false
        highlight_changes = false
        default_search_mode = "regex"
        menu_bar = "always"
        tab_bar = "frame"
        mouse = false
        wheel = "page"
        terminal_title = false
        which_key = false
        which_key_delay_ms = 200

        [animations]
        windows = false
        spinners = false
        changes = false

        [transfer]
        atomic_upload = false
        parallel_jobs = 4

        [zoxide]
        program = "/opt/homebrew/bin/zoxide"
        record = false

        [shell]
        run = ["/bin/bash", "--rcfile", "${HOME}/.noc-rc", "-ic"]
        history_size = 50
        pause = "on-error"

        [search]
        program = "/opt/homebrew/bin/rg"
        fd = "/opt/homebrew/bin/fd"
        max_results = 1000
        max_per_file = 20
        delay_ms = 250

        [viewer]
        part_mib = 4
        host_part_kib = 512
        window_mib = 64

        [edit]
        editor = ["code", "-w"]
        large_mib = 16

        [diff]
        tool = "delta"
        split = true
        syntax_theme = "GitHub"

        [log]
        level = "debug"
        filter = "info,noc_ssh=trace"
        keep_days = 30
    "#;

    fn full() -> Config {
        Config {
            ssh: SshConfig {
                program: PathBuf::from("/opt/homebrew/bin/ssh"),
                config_file: PathBuf::from("/etc/noc/ssh_config"),
                args: strings(&["-o", "ServerAliveInterval=15"]),
                multiplex: false,
                sftp_timeout_secs: 300,
            },
            discovery: DiscoveryConfig {
                hide: strings(&["*.internal", "git?"]),
            },
            volumes: VolumesConfig {
                hide: strings(&["/Volumes/Backup*"]),
            },
            ui: UiConfig {
                language: "de-DE".to_owned(),
                formats: "iso".to_owned(),
                natural_sort: false,
                theme: "terminal".to_owned(),
                borders: Borders::Single,
                icons: false,
                show_hidden: false,
                highlight_changes: false,
                default_search_mode: SearchMode::Regex,
                menu_bar: MenuBar::Always,
                tab_bar: TabBar::Frame,
                mouse: false,
                wheel: Wheel::Page,
                terminal_title: false,
                which_key: false,
                which_key_delay_ms: 200,
            },
            animations: AnimationsConfig {
                windows: false,
                spinners: false,
                changes: false,
            },
            transfer: TransferConfig {
                atomic_upload: false,
                parallel_jobs: NonZeroUsize::new(4).unwrap(),
            },
            zoxide: ZoxideConfig {
                program: PathBuf::from("/opt/homebrew/bin/zoxide"),
                record: false,
            },
            shell: ShellConfig {
                run: Run::try_from(strings(&[
                    "/bin/bash",
                    "--rcfile",
                    "${HOME}/.noc-rc",
                    "-ic",
                ]))
                .unwrap(),
                history_size: 50,
                pause: Pause::OnError,
            },
            search: SearchConfig {
                program: PathBuf::from("/opt/homebrew/bin/rg"),
                fd: PathBuf::from("/opt/homebrew/bin/fd"),
                max_results: NonZeroUsize::new(1000).unwrap(),
                max_per_file: NonZeroUsize::new(20).unwrap(),
                delay_ms: 250,
            },
            viewer: ViewerConfig {
                part_mib: NonZeroUsize::new(4).unwrap(),
                host_part_kib: NonZeroUsize::new(512).unwrap(),
                window_mib: NonZeroUsize::new(64).unwrap(),
            },
            edit: EditConfig {
                editor: strings(&["code", "-w"]),
                large_mib: 16,
            },
            diff: DiffConfig {
                tool: DiffTool::Delta,
                split: true,
                syntax_theme: "GitHub".to_owned(),
            },
            log: LogConfig {
                level: LogLevel::Debug,
                filter: "info,noc_ssh=trace".to_owned(),
                keep_days: 30,
            },
        }
    }

    #[test]
    fn defaults() {
        let config = Config::default();
        assert_eq!(config.ssh.program, Path::new(""));
        assert_eq!(config.ssh.config_file, Path::new(""));
        assert_eq!(config.ssh.args, [] as [String; 0]);
        assert!(config.ssh.multiplex);
        assert_eq!(config.ssh.sftp_timeout_secs, 60);
        assert_eq!(
            config.discovery.hide,
            ["github.com", "gitlab.com", "bitbucket.org"]
        );
        assert_eq!(config.ui.language, "auto");
        assert_eq!(config.ui.formats, "auto");
        assert!(config.ui.natural_sort);
        assert_eq!(config.ui.theme, "mc-classic");
        assert_eq!(config.ui.borders, Borders::Double);
        assert!(config.ui.icons);
        assert!(config.ui.show_hidden);
        assert_eq!(config.ui.default_search_mode, SearchMode::Fzf);
        assert_eq!(config.ui.menu_bar, MenuBar::OnDemand);
        assert_eq!(config.ui.tab_bar, TabBar::Line);
        assert!(config.ui.mouse);
        assert_eq!(config.ui.wheel, Wheel::Lines(3));
        assert!(config.ui.terminal_title);
        assert!(config.ui.which_key);
        assert_eq!(config.ui.which_key_delay_ms, 500);
        assert!(config.ui.highlight_changes);
        assert!(config.animations.windows);
        assert!(config.animations.spinners);
        assert!(config.animations.changes);
        assert!(config.transfer.atomic_upload);
        assert_eq!(config.transfer.parallel_jobs.get(), 2);
        assert_eq!(config.zoxide.program, Path::new(""));
        assert!(config.zoxide.record);
        assert_eq!(config.shell.run, Run::default());
        assert_eq!(config.shell.history_size, 500);
        assert_eq!(config.shell.pause, Pause::Always);
        assert_eq!(config.search.program, Path::new(""));
        assert_eq!(config.search.fd, Path::new(""));
        assert_eq!(config.search.max_results.get(), 10_000);
        assert_eq!(config.search.max_per_file.get(), 100);
        assert_eq!(config.search.delay_ms, 400);
        assert_eq!(config.viewer.part_mib.get(), 1);
        assert_eq!(config.viewer.host_part_kib.get(), 256);
        assert_eq!(config.viewer.window_mib.get(), 128);
        assert_eq!(config.edit.editor, [] as [String; 0]);
        assert_eq!(config.edit.large_mib, 64);
        assert_eq!(config.diff.tool, DiffTool::Auto);
        assert!(!config.diff.split);
        assert_eq!(config.diff.syntax_theme, "");
        assert_eq!(config.log.level, LogLevel::Info);
        assert_eq!(config.log.filter, "");
        assert_eq!(config.log.keep_days, 7);
    }

    #[test]
    fn the_log_has_a_level_and_keeps_whole_days() {
        let level = |text: &str| parse(&format!("[log]\nlevel = \"{text}\"")).log.level;
        for each in [
            LogLevel::Off,
            LogLevel::Error,
            LogLevel::Warn,
            LogLevel::Info,
            LogLevel::Debug,
            LogLevel::Trace,
        ] {
            assert_eq!(level(each.as_str()), each);
        }
        assert_parse_error("[log]\nlevel = \"verbose\"");
        assert_parse_error("[log]\nlevel = \"INFO\"");
        assert_eq!(
            parse("[log]\nkeep_days = 0").log.keep_days,
            0,
            "keeps them all"
        );
        for text in ["-1", "1.5", "65536", "\"7d\""] {
            assert_parse_error(&format!("[log]\nkeep_days = {text}"));
        }
        // It was a number of files.
        assert_parse_error("[log]\nkeep = 10");
    }

    #[test]
    fn the_sftp_timeout_is_whole_seconds_and_0_waits_forever() {
        let timeout = |text: &str| parse(&format!("[ssh]\nsftp_timeout_secs = {text}"));
        assert_eq!(timeout("0").ssh.sftp_timeout_secs, 0);
        assert_eq!(timeout("65535").ssh.sftp_timeout_secs, u16::MAX);
        for text in ["-1", "65536", "1.5", "\"60s\""] {
            assert_parse_error(&format!("[ssh]\nsftp_timeout_secs = {text}"));
        }
    }

    #[test]
    fn at_least_one_job_runs() {
        let error = toml::from_str::<Config>("[transfer]\nparallel_jobs = 0").unwrap_err();
        assert!(error.to_string().contains("nonzero"), "{error}");
    }

    #[test]
    fn a_search_finds_a_result_at_least() {
        for text in [
            "[search]\nmax_results = 0",
            "[search]\nmax_per_file = 0",
            "[viewer]\npart_mib = 0",
            "[viewer]\nhost_part_kib = 0",
            "[viewer]\nwindow_mib = 0",
        ] {
            let error = toml::from_str::<Config>(text).unwrap_err();
            assert!(error.to_string().contains("nonzero"), "{error}");
        }
    }

    #[test]
    fn the_wheel_scrolls_lines_or_a_page() {
        let wheel = |text: &str| parse(&format!("[ui]\nwheel = {text}")).ui.wheel;
        assert_eq!(wheel("1"), Wheel::Lines(1));
        assert_eq!(wheel("20"), Wheel::Lines(20));
        assert_eq!(wheel("\"page\""), Wheel::Page);
        for text in ["0", "21", "-1", "\"lines\"", "2.5", "true"] {
            assert_parse_error(&format!("[ui]\nwheel = {text}"));
        }
        assert_eq!(Wheel::parse("page"), Some(Wheel::Page));
        assert_eq!(Wheel::parse("5"), Some(Wheel::Lines(5)));
        assert_eq!(Wheel::parse("0"), None);
        assert_eq!(Wheel::Lines(7).to_string(), "7");
        assert_eq!(Wheel::Page.to_string(), "page");
    }

    #[test]
    fn empty_text_yields_the_defaults() {
        assert_eq!(parse(""), Config::default());
        assert_eq!(parse("# only a comment\n"), Config::default());
        assert_eq!(parse("[ssh]\n[discovery]\n"), Config::default());
    }

    #[test]
    fn full_example() {
        assert_eq!(parse(FULL), full());
    }

    #[test]
    fn missing_fields_keep_their_defaults() {
        let config = parse("[ssh]\nargs = [\"-v\"]\n");
        assert_eq!(
            config.ssh,
            SshConfig {
                args: strings(&["-v"]),
                ..SshConfig::default()
            }
        );
        assert_eq!(config.discovery, DiscoveryConfig::default());
    }

    #[test]
    fn an_empty_hide_list_shows_every_host() {
        assert_eq!(
            parse("[discovery]\nhide = []\n").discovery.hide,
            [] as [String; 0]
        );
    }

    #[test]
    fn unknown_keys_are_parse_errors() {
        for text in [
            "colour = true",
            "[unknown]\nkey = true",
            "[ssh]\nprogramm = \"ssh\"",
            "[discovery]\nshow = []",
            // There is one keymap, vim's (ADR 0022).
            "[ui]\nkeymap = \"vim\"",
            // Moved to `[animations]`, as `windows` (ADR 0037).
            "[ui]\nanimations = true",
        ] {
            assert_parse_error(text);
        }
    }

    #[test]
    fn wrong_types_are_parse_errors() {
        for text in [
            "ssh = \"ssh\"",
            "[ssh]\nprogram = 1",
            "[ssh]\nargs = \"-v\"",
            "[ssh]\nargs = [1]",
            "[ssh]\nmultiplex = \"yes\"",
            "[discovery]\nhide = \"github.com\"",
            "[shell]\nrun = \"$SHELL -c\"",
            "[shell]\nrun = []",
            "[shell]\nrun = [\"${SHELL\", \"-c\"]",
            "[edit]\neditor = \"code -w\"",
        ] {
            assert_parse_error(text);
        }
    }

    #[test]
    fn invalid_toml_is_a_parse_error() {
        assert_parse_error("[ssh");
        assert_parse_error("[ssh]\nmultiplex = true\nmultiplex = false");
    }

    #[test]
    fn hosts_moved_to_their_own_file() {
        for text in ["[hosts.web]\nlabel = \"Web\"", "[hosts]\n"] {
            match Config::from_toml(text, Path::new(ORIGIN)) {
                Err(ConfigError::HostsMoved { path }) => assert_eq!(path, Path::new(ORIGIN)),
                other => panic!("expected HostsMoved for {text:?}, got {other:?}"),
            }
        }
    }

    #[test]
    fn expand_tilde_expands_program_and_config_file() {
        let mut config = full();
        config.ssh.program = PathBuf::from("~/bin/ssh");
        config.ssh.config_file = PathBuf::from("~/.ssh/work_config");
        config.zoxide.program = PathBuf::from("~/.cargo/bin/zoxide");
        config.search.program = PathBuf::from("~/.cargo/bin/rg");
        config.search.fd = PathBuf::from("~/.cargo/bin/fd");
        config.edit.editor = strings(&["~/bin/hx", "~/notes"]);
        config.expand_tilde(Path::new("/home/u"));
        assert_eq!(config.ssh.program.as_os_str(), "/home/u/bin/ssh");
        assert_eq!(config.search.program.as_os_str(), "/home/u/.cargo/bin/rg");
        assert_eq!(
            config.zoxide.program.as_os_str(),
            "/home/u/.cargo/bin/zoxide"
        );
        assert_eq!(
            config.ssh.config_file.as_os_str(),
            "/home/u/.ssh/work_config"
        );
        // Nothing else changes, nor the editor's arguments.
        assert_eq!(
            config,
            Config {
                ssh: SshConfig {
                    program: PathBuf::from("/home/u/bin/ssh"),
                    config_file: PathBuf::from("/home/u/.ssh/work_config"),
                    ..full().ssh
                },
                zoxide: ZoxideConfig {
                    program: PathBuf::from("/home/u/.cargo/bin/zoxide"),
                    ..full().zoxide
                },
                search: SearchConfig {
                    program: PathBuf::from("/home/u/.cargo/bin/rg"),
                    fd: PathBuf::from("/home/u/.cargo/bin/fd"),
                    ..full().search
                },
                edit: EditConfig {
                    editor: strings(&["/home/u/bin/hx", "~/notes"]),
                    ..full().edit
                },
                ..full()
            }
        );
    }

    #[test]
    fn expand_tilde_only_touches_a_leading_tilde_component() {
        for (input, expected) in [
            ("~", "/home/u"),
            ("~/", "/home/u"),
            ("~/bin/ssh", "/home/u/bin/ssh"),
            ("ssh", "ssh"),
            ("/usr/bin/ssh", "/usr/bin/ssh"),
            ("~user/bin/ssh", "~user/bin/ssh"),
            ("~~/ssh", "~~/ssh"),
            ("bin/~/ssh", "bin/~/ssh"),
            ("/~/ssh", "/~/ssh"),
        ] {
            let mut config = Config::default();
            config.ssh.program = PathBuf::from(input);
            config.ssh.config_file = PathBuf::from(input);
            config.edit.editor = strings(&[input]);
            config.expand_tilde(Path::new("/home/u"));
            assert_eq!(config.ssh.program.as_os_str(), expected, "{input}");
            assert_eq!(config.ssh.config_file.as_os_str(), expected, "{input}");
            assert_eq!(config.edit.editor, [expected], "{input}");
        }
    }

    #[test]
    fn expand_tilde_keeps_what_is_empty() {
        let mut config = Config::default();
        config.expand_tilde(Path::new("/home/u"));
        assert_eq!(config, Config::default());
    }

    #[test]
    fn default_config_parses_to_the_defaults() {
        assert_eq!(parse(DEFAULT_CONFIG), Config::default());
        // The defaults are spelled out, not just implied by missing keys.
        let table: toml::Table = toml::from_str(DEFAULT_CONFIG).unwrap();
        for key in [
            "program",
            "config_file",
            "args",
            "multiplex",
            "sftp_timeout_secs",
        ] {
            assert!(table["ssh"].get(key).is_some(), "ssh.{key}");
        }
        assert!(table["discovery"].get("hide").is_some());
        assert!(table["volumes"].get("hide").is_some());
        assert!(table["ui"].get("language").is_some());
        assert!(table["ui"].get("formats").is_some());
        assert!(table["ui"].get("natural_sort").is_some());
        assert!(table["ui"].get("theme").is_some());
        assert!(table["ui"].get("borders").is_some());
        assert!(table["ui"].get("icons").is_some());
        assert!(table["ui"].get("show_hidden").is_some());
        assert!(table["ui"].get("default_search_mode").is_some());
        assert!(table["ui"].get("menu_bar").is_some());
        assert!(table["ui"].get("tab_bar").is_some());
        assert!(table["ui"].get("mouse").is_some());
        assert!(table["ui"].get("wheel").is_some());
        assert!(table["ui"].get("terminal_title").is_some());
        assert!(table["ui"].get("which_key").is_some());
        assert!(table["ui"].get("which_key_delay_ms").is_some());
        assert!(table["ui"].get("highlight_changes").is_some());
        assert!(table["animations"].get("windows").is_some());
        assert!(table["animations"].get("spinners").is_some());
        assert!(table["animations"].get("changes").is_some());
        assert!(table["zoxide"].get("program").is_some());
        assert!(table["zoxide"].get("record").is_some());
        assert!(table["shell"].get("run").is_some());
        assert!(table["shell"].get("history_size").is_some());
        assert!(table["shell"].get("pause").is_some());
        assert!(table["search"].get("max_per_file").is_some());
        assert!(table["search"].get("max_results").is_some());
        assert!(table["search"].get("program").is_some());
        assert!(table["search"].get("fd").is_some());
        assert!(table["search"].get("delay_ms").is_some());
        assert!(table["viewer"].get("part_mib").is_some());
        assert!(table["viewer"].get("host_part_kib").is_some());
        assert!(table["viewer"].get("window_mib").is_some());
        assert!(table["edit"].get("editor").is_some());
        assert!(table["edit"].get("large_mib").is_some());
        assert!(table["diff"].get("tool").is_some());
        assert!(table["diff"].get("split").is_some());
        assert!(table["diff"].get("syntax_theme").is_some());
        assert!(table["log"].get("level").is_some());
        assert!(table["log"].get("filter").is_some());
        assert!(table["log"].get("keep_days").is_some());
    }

    #[test]
    fn default_config_examples_are_valid() {
        // Uncomments `# key = value` and `# [table]` lines, as a user would.
        let uncommented: Vec<&str> = DEFAULT_CONFIG
            .lines()
            .map(|line| match line.strip_prefix("# ") {
                Some(rest)
                    if rest.starts_with('[')
                        || rest.split_once(" = ").is_some_and(|(key, _)| {
                            key.chars().all(|c| c.is_ascii_lowercase() || c == '_')
                        }) =>
                {
                    rest
                }
                _ => line,
            })
            .collect();
        parse(&uncommented.join("\n"));
    }

    #[test]
    fn serialization_round_trips() {
        for config in [Config::default(), full()] {
            let text = toml::to_string(&config).unwrap();
            assert_eq!(parse(&text), config, "{text}");
        }
    }

    #[test]
    fn load_of_a_missing_file_yields_the_defaults() {
        let tmp = tempfile::tempdir().unwrap();
        let path = tmp.path().join("missing/config.toml");
        assert_eq!(
            Config::load(&path, Path::new("/home/u")).unwrap(),
            Config::default()
        );
    }

    #[test]
    fn load_parses_the_file_and_expands_tilde() {
        let tmp = tempfile::tempdir().unwrap();
        let path = tmp.path().join("config.toml");
        fs::write(
            &path,
            "[ssh]\nprogram = \"~/bin/ssh\"\nconfig_file = \"~/.ssh/work_config\"\n",
        )
        .unwrap();
        let config = Config::load(&path, Path::new("/home/u")).unwrap();
        assert_eq!(config.ssh.program.as_os_str(), "/home/u/bin/ssh");
        assert_eq!(
            config.ssh.config_file,
            Path::new("/home/u/.ssh/work_config")
        );
    }

    #[test]
    fn load_reports_errors_with_the_path() {
        let tmp = tempfile::tempdir().unwrap();
        // A directory can be opened but not read.
        match Config::load(tmp.path(), Path::new("/home/u")) {
            Err(ConfigError::Read { path, .. }) => assert_eq!(path, tmp.path()),
            other => panic!("expected a read error, got {other:?}"),
        }
        let file = tmp.path().join("config.toml");
        fs::write(&file, "[ssh]\nmultiplex = \"yes\"\n").unwrap();
        match Config::load(&file, Path::new("/home/u")) {
            Err(ConfigError::Parse { path, .. }) => assert_eq!(path, file),
            other => panic!("expected a parse error, got {other:?}"),
        }
    }

    #[test]
    fn write_default_config_creates_parent_directories() {
        let tmp = tempfile::tempdir().unwrap();
        let path = tmp.path().join("config/noc/config.toml");
        write_default_config(&path, false).unwrap();
        assert_eq!(fs::read_to_string(&path).unwrap(), DEFAULT_CONFIG);
        assert_eq!(
            Config::load(&path, Path::new("/home/u")).unwrap(),
            Config::default()
        );
    }

    #[test]
    fn write_default_config_refuses_to_overwrite() {
        let tmp = tempfile::tempdir().unwrap();
        let path = tmp.path().join("config.toml");
        fs::write(&path, "# mine\n").unwrap();
        match write_default_config(&path, false) {
            Err(ConfigError::AlreadyExists { path: existing }) => assert_eq!(existing, path),
            other => panic!("expected AlreadyExists, got {other:?}"),
        }
        assert_eq!(fs::read_to_string(&path).unwrap(), "# mine\n");
    }

    #[test]
    fn write_default_config_with_force_creates_a_missing_file() {
        let tmp = tempfile::tempdir().unwrap();
        let path = tmp.path().join("config.toml");
        write_default_config(&path, true).unwrap();
        assert_eq!(fs::read_to_string(&path).unwrap(), DEFAULT_CONFIG);
    }

    #[test]
    fn write_default_config_with_force_replaces_the_file_whole() {
        let tmp = tempfile::tempdir().unwrap();
        let path = tmp.path().join("config.toml");
        fs::write(&path, "# mine\n").unwrap();
        fs::set_permissions(&path, fs::Permissions::from_mode(0o640)).unwrap();
        let old = fs::File::open(&path).unwrap();
        write_default_config(&path, true).unwrap();
        assert_eq!(
            io::read_to_string(old).unwrap(),
            "# mine\n",
            "the old file is replaced, not emptied"
        );
        assert_eq!(fs::read_to_string(&path).unwrap(), DEFAULT_CONFIG);
        let mode = fs::metadata(&path).unwrap().permissions().mode();
        assert_eq!(mode & 0o7777, 0o640);
        let names: Vec<_> = fs::read_dir(tmp.path()).unwrap().collect();
        assert_eq!(names.len(), 1, "no temporary file is left");
    }

    #[test]
    fn write_default_config_reports_unwritable_parents() {
        let tmp = tempfile::tempdir().unwrap();
        let blocker = tmp.path().join("file");
        fs::write(&blocker, "").unwrap();
        match write_default_config(&blocker.join("config.toml"), false) {
            Err(ConfigError::Write { path, .. }) => assert_eq!(path, blocker),
            other => panic!("expected a write error, got {other:?}"),
        }
    }
}
