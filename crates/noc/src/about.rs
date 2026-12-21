//! What the binary is, the system and the terminal it runs on, and the programs it runs: the
//! report that `noc debug version` prints and the About page of the help shows. Both list
//! [`Fact::ALL`], so a fact added here shows in both; the help names each in a `match` that a
//! new one does not compile without.

use std::ffi::OsString;
use std::os::unix::ffi::OsStrExt as _;
use std::path::{Path, PathBuf};

use noc_locale::{Formats, Origin};
use noc_tools::ToolError;
use noc_tools::diff::Diff;
use noc_tools::editor::Editor;
use noc_tools::fd::Fd;
use noc_tools::ripgrep::Ripgrep;
use noc_tools::zoxide::Zoxide;

use crate::tui::ColorDepth;

/// What was decided when the binary was built.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Build {
    pub(crate) version: &'static str,
    pub(crate) commit: &'static str,
    pub(crate) dirty: &'static str,
    pub(crate) commit_time: &'static str,
    pub(crate) target: &'static str,
    pub(crate) profile: &'static str,
    pub(crate) license: &'static str,
    pub(crate) repository: &'static str,
}

impl Build {
    pub(crate) fn current() -> Self {
        Self {
            version: env!("CARGO_PKG_VERSION"),
            commit: env!("NOC_BUILD_COMMIT"),
            dirty: env!("NOC_BUILD_DIRTY"),
            commit_time: env!("NOC_BUILD_COMMIT_TIME"),
            target: env!("NOC_BUILD_TARGET"),
            profile: env!("NOC_BUILD_PROFILE"),
            license: env!("CARGO_PKG_LICENSE"),
            repository: env!("CARGO_PKG_REPOSITORY"),
        }
    }
}

/// What a fact of the report is about; the help shows each under a title of its own, in this
/// order.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) enum Topic {
    /// The name and the version, which the help has in its first title.
    App,
    Build,
    System,
    Terminal,
    /// The programs other than ssh that Noon Commander runs.
    Tools,
    /// The language of the interface, and the formats of dates and numbers.
    Region,
}

/// A fact of the report. `noc debug version` prints them in the order of [`Fact::ALL`], one
/// per line after its [`key`](Self::key): the keys are an interface, so keep them and their
/// order, and add new ones at the end.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Fact {
    Name,
    Version,
    Commit,
    Dirty,
    CommitTime,
    Target,
    Profile,
    Os,
    Kernel,
    Arch,
    Terminal,
    Term,
    Multiplexer,
    Colors,
    Keyboard,
    Editor,
    Zoxide,
    Ripgrep,
    Fd,
    Language,
    Formats,
    EditorPath,
    ZoxidePath,
    RipgrepPath,
    FdPath,
    Diff,
    DiffPath,
}

impl Fact {
    pub(crate) const ALL: [Self; 27] = [
        Self::Name,
        Self::Version,
        Self::Commit,
        Self::Dirty,
        Self::CommitTime,
        Self::Target,
        Self::Profile,
        Self::Os,
        Self::Kernel,
        Self::Arch,
        Self::Terminal,
        Self::Term,
        Self::Multiplexer,
        Self::Colors,
        Self::Keyboard,
        Self::Editor,
        Self::Zoxide,
        Self::Ripgrep,
        Self::Fd,
        Self::Language,
        Self::Formats,
        Self::EditorPath,
        Self::ZoxidePath,
        Self::RipgrepPath,
        Self::FdPath,
        Self::Diff,
        Self::DiffPath,
    ];

    /// Its key in `noc debug version`.
    pub(crate) fn key(self) -> &'static str {
        match self {
            Self::Name => "name",
            Self::Version => "version",
            Self::Commit => "commit",
            Self::Dirty => "dirty",
            Self::CommitTime => "commit-time",
            Self::Target => "target",
            Self::Profile => "profile",
            Self::Os => "os",
            Self::Kernel => "kernel",
            Self::Arch => "arch",
            Self::Terminal => "terminal",
            Self::Term => "term",
            Self::Multiplexer => "multiplexer",
            Self::Colors => "colors",
            Self::Keyboard => "keyboard",
            Self::Editor => "editor",
            Self::Zoxide => "zoxide",
            Self::Ripgrep => "ripgrep",
            Self::Fd => "fd",
            Self::Language => "language",
            Self::Formats => "formats",
            Self::EditorPath => "editor-path",
            Self::ZoxidePath => "zoxide-path",
            Self::RipgrepPath => "ripgrep-path",
            Self::FdPath => "fd-path",
            Self::Diff => "diff",
            Self::DiffPath => "diff-path",
        }
    }

    /// Where the program of this fact is, which the report has after it, the help under it.
    pub(crate) fn path(self) -> Option<Self> {
        match self {
            Self::Editor => Some(Self::EditorPath),
            Self::Zoxide => Some(Self::ZoxidePath),
            Self::Ripgrep => Some(Self::RipgrepPath),
            Self::Fd => Some(Self::FdPath),
            Self::Diff => Some(Self::DiffPath),
            _ => None,
        }
    }

    /// Whether this fact is where a program is.
    pub(crate) fn is_path(self) -> bool {
        Self::ALL.iter().any(|fact| fact.path() == Some(self))
    }

    pub(crate) fn topic(self) -> Topic {
        match self {
            Self::Name | Self::Version => Topic::App,
            Self::Commit | Self::Dirty | Self::CommitTime | Self::Target | Self::Profile => {
                Topic::Build
            }
            Self::Os | Self::Kernel | Self::Arch => Topic::System,
            Self::Terminal | Self::Term | Self::Multiplexer | Self::Colors | Self::Keyboard => {
                Topic::Terminal
            }
            Self::Editor
            | Self::Zoxide
            | Self::Ripgrep
            | Self::Fd
            | Self::EditorPath
            | Self::ZoxidePath
            | Self::RipgrepPath
            | Self::FdPath
            | Self::Diff
            | Self::DiffPath => Topic::Tools,
            Self::Language | Self::Formats => Topic::Region,
        }
    }
}

/// The value of a fact.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Value {
    Text(String),
    /// It could not be found: `unknown`.
    Unknown,
    /// A program that is not there: `not found`.
    Missing,
}

impl Value {
    /// As `noc debug version` prints it.
    pub(crate) fn text(&self) -> &str {
        match self {
            Self::Text(text) => text,
            Self::Unknown => UNKNOWN,
            Self::Missing => "not found",
        }
    }
}

/// What `build.rs` gives for what it could not find.
const UNKNOWN: &str = "unknown";

/// The report: everything [`Fact::ALL`] tells.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Report {
    pub(crate) build: Build,
    pub(crate) system: System,
    pub(crate) terminal: Terminal,
    /// The command of F4, and where its program is.
    pub(crate) editor: Program,
    pub(crate) zoxide: Program,
    /// The ripgrep of `f /`, for local directories.
    pub(crate) ripgrep: Program,
    /// The fd of `f f`, likewise.
    pub(crate) fd: Program,
    /// The `diff` program for local comparisons.
    pub(crate) diff: Program,
    /// The language of the messages, as [`crate::i18n::selected`] tells it.
    pub(crate) language: Option<String>,
    /// Where the formats of dates, numbers, and names come from, as [`formats_text`] tells it.
    pub(crate) formats: Option<String>,
}

impl Report {
    /// What is known of the build alone: the rest is unknown until it is found.
    pub(crate) fn new(build: Build) -> Self {
        Self {
            build,
            system: System::default(),
            terminal: Terminal::default(),
            editor: Program::default(),
            zoxide: Program::default(),
            ripgrep: Program::default(),
            fd: Program::default(),
            diff: Program::default(),
            language: None,
            formats: None,
        }
    }

    /// Takes what `tool` said it is, and where it is.
    pub(crate) fn set(&mut self, tool: Tool, program: Program) {
        match tool {
            Tool::Editor => self.editor = program,
            Tool::Zoxide => self.zoxide = program,
            Tool::Ripgrep => self.ripgrep = program,
            Tool::Fd => self.fd = program,
            Tool::Diff => self.diff = program,
        }
    }

    pub(crate) fn value(&self, fact: Fact) -> Value {
        let build = &self.build;
        let text = |text: &str| {
            if text == UNKNOWN {
                Value::Unknown
            } else {
                Value::Text(text.to_owned())
            }
        };
        let known = |value: &Option<String>| value.as_deref().map_or(Value::Unknown, text);
        let terminal = &self.terminal;
        match fact {
            Fact::Name => text("Noon Commander"),
            Fact::Version => text(build.version),
            Fact::Commit => text(build.commit),
            Fact::Dirty => text(build.dirty),
            Fact::CommitTime => text(build.commit_time),
            Fact::Target => text(build.target),
            Fact::Profile => text(build.profile),
            Fact::Os => known(&self.system.os),
            Fact::Kernel => known(&self.system.kernel),
            Fact::Arch => known(&self.system.arch),
            Fact::Terminal => known(&terminal.program),
            Fact::Term => known(&terminal.term),
            Fact::Multiplexer => text(terminal.multiplexer),
            Fact::Colors => text(match terminal.colors {
                ColorDepth::TrueColor => "truecolor",
                ColorDepth::Indexed => "256",
            }),
            Fact::Keyboard => match terminal.keyboard {
                Keyboard::Unknown => Value::Unknown,
                keyboard => text(keyboard.name()),
            },
            Fact::Editor => self.editor.version.value(),
            Fact::Zoxide => self.zoxide.version.value(),
            Fact::Ripgrep => self.ripgrep.version.value(),
            Fact::Fd => self.fd.version.value(),
            Fact::Language => known(&self.language),
            Fact::Formats => known(&self.formats),
            Fact::EditorPath => self.editor.path.value(),
            Fact::ZoxidePath => self.zoxide.path.value(),
            Fact::RipgrepPath => self.ripgrep.path.value(),
            Fact::FdPath => self.fd.path.value(),
            Fact::Diff => self.diff.version.value(),
            Fact::DiffPath => self.diff.path.value(),
        }
    }
}

/// What the terminal says of itself, and what it answers.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Terminal {
    /// The name the terminal answers with, else `TERM_PROGRAM` and `TERM_PROGRAM_VERSION`,
    /// else a variable that only one terminal sets.
    pub(crate) program: Option<String>,
    pub(crate) term: Option<String>,
    pub(crate) multiplexer: &'static str,
    pub(crate) colors: ColorDepth,
    pub(crate) keyboard: Keyboard,
}

impl Default for Terminal {
    fn default() -> Self {
        Self {
            program: None,
            term: None,
            multiplexer: UNKNOWN,
            colors: ColorDepth::Indexed,
            keyboard: Keyboard::Unknown,
        }
    }
}

/// Variables by which terminals that set no `TERM_PROGRAM` can be told.
const TERMINAL_VARS: &[(&str, &str)] = &[
    ("KITTY_WINDOW_ID", "kitty"),
    ("ALACRITTY_WINDOW_ID", "Alacritty"),
    ("GHOSTTY_RESOURCES_DIR", "ghostty"),
    ("WEZTERM_PANE", "WezTerm"),
    ("KONSOLE_VERSION", "Konsole"),
];

impl Terminal {
    /// The terminal as the variables of `var` tell it, named `name` where it answered with
    /// its name, with `keyboard` as it answered.
    pub(crate) fn from_env(
        var: impl Fn(&str) -> Option<OsString>,
        name: Option<String>,
        keyboard: Keyboard,
    ) -> Self {
        let text = |name: &str| var(name).and_then(|value| known(value.as_bytes()));
        let program = name.or_else(
            || match (text("TERM_PROGRAM"), text("TERM_PROGRAM_VERSION")) {
                (Some(program), Some(version)) => Some(format!("{program} {version}")),
                (Some(program), None) => Some(program),
                (None, _) => TERMINAL_VARS
                    .iter()
                    .find(|(name, _)| var(name).is_some())
                    .map(|(_, terminal)| (*terminal).to_owned()),
            },
        );
        let multiplexer = [("TMUX", "tmux"), ("STY", "screen"), ("ZELLIJ", "zellij")]
            .into_iter()
            .find(|(name, _)| var(name).is_some())
            .map_or("none", |(_, multiplexer)| multiplexer);
        Self {
            program,
            term: text("TERM"),
            multiplexer,
            colors: ColorDepth::from_colorterm(var("COLORTERM").as_deref()),
            keyboard,
        }
    }
}

/// Whether the terminal speaks the kitty keyboard protocol, which the TUI turns on.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Keyboard {
    Kitty,
    Legacy,
    /// The terminal gave no answer that could be read.
    Unknown,
    /// stdin is not a terminal, or noc runs in the background, so it was not asked.
    Unchecked,
}

impl Keyboard {
    fn name(self) -> &'static str {
        match self {
            Self::Kitty => "kitty",
            Self::Legacy => "legacy",
            Self::Unknown => UNKNOWN,
            Self::Unchecked => "unchecked",
        }
    }
}

/// Where `formats` come from: the origin of all, such as `de_CH.UTF-8 (LC_ALL)`, or of each
/// part where they differ.
pub(crate) fn formats_text(formats: &Formats) -> String {
    let parts = [
        ("dates", formats.dates_from()),
        ("numbers", formats.numbers_from()),
        ("names", formats.names_from()),
    ];
    if parts.iter().all(|(_, origin)| *origin == parts[0].1) {
        return origin_text(parts[0].1);
    }
    parts
        .iter()
        .map(|(part, origin)| format!("{part} {}", origin_text(origin)))
        .collect::<Vec<_>>()
        .join(", ")
}

fn origin_text(origin: &Origin) -> String {
    let safe = |locale: &str| noc_text::sanitize(locale.as_bytes());
    match origin {
        Origin::Iso => "iso".to_owned(),
        Origin::Setting(tag) => format!("{tag} (ui.formats)"),
        // The whole value of the variable, of which only the part before `.` or `@` was read.
        Origin::Environment { variable, locale } => format!("{} ({variable})", safe(locale)),
        Origin::System(locale) => format!("{} (system)", safe(locale)),
    }
}

/// The command of F4, as `noc_tools` picks it.
fn editor_command(editor: &Editor) -> Option<String> {
    let mut words = vec![editor.program().to_string_lossy().into_owned()];
    words.extend(editor.args().iter().cloned());
    known(words.join(" ").as_bytes())
}

/// An external program that the report says the version of, or for the editor, the command.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Tool {
    Editor,
    Zoxide,
    Ripgrep,
    Fd,
    Diff,
}

/// What an external program says it is, and where it is.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(crate) struct Program {
    /// Its version, or the command of the editor.
    pub(crate) version: Detected,
    pub(crate) path: Detected,
}

impl Program {
    /// Asks `program`, named `name` in the log, what it is with `version`, and finds it.
    async fn detect(
        name: &str,
        program: &Path,
        version: impl Future<Output = Result<String, ToolError>>,
    ) -> Self {
        let (version, path) = tokio::join!(version, locate(program));
        Self {
            version: Detected::of(name, version),
            path,
        }
    }
}

/// Whether a program is there, and what it says it is, or where it is.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(crate) enum Detected {
    /// It says it is this, such as `zoxide 0.9.8`, or it is there, such as `/usr/bin/zoxide`.
    Found(String),
    Missing,
    /// Not asked yet, or it did not say.
    #[default]
    Unchecked,
}

impl Detected {
    /// As the report has it.
    fn value(&self) -> Value {
        match self {
            Self::Found(version) => Value::Text(version.clone()),
            Self::Missing => Value::Missing,
            Self::Unchecked => Value::Unknown,
        }
    }

    /// What `answer`, the version `program` gave or why it gave none, says of it.
    fn of(program: &str, answer: Result<String, ToolError>) -> Self {
        match answer {
            Ok(version) => known(version.as_bytes()).map_or(Self::Unchecked, Self::Found),
            Err(error) if error.is_not_found() => Self::Missing,
            Err(error) => {
                tracing::info!("{program} does not say what it is: {error}");
                Self::Unchecked
            }
        }
    }
}

/// Asks `zoxide` what it is, and finds it.
pub(crate) async fn detect_zoxide(zoxide: &Zoxide) -> Program {
    Program::detect("zoxide", zoxide.program(), zoxide.version()).await
}

/// Asks `rg` what it is, and finds it.
pub(crate) async fn detect_ripgrep(ripgrep: &Ripgrep) -> Program {
    Program::detect("rg", ripgrep.program(), ripgrep.version()).await
}

/// Asks `fd` what it is, and finds it.
pub(crate) async fn detect_fd(fd: &Fd) -> Program {
    Program::detect("fd", fd.program(), fd.version()).await
}

/// Finds the local `diff` program and asks for its version.
pub(crate) async fn detect_diff(diff: &Diff) -> Program {
    Program::detect("diff", diff.program(), diff.version()).await
}

/// Where the program of `editor` is. Blocks.
fn editor_path(editor: &Editor) -> Detected {
    located(noc_tools::locate(editor.program()))
}

/// The command of `editor`, and where its program is. Blocks.
pub(crate) fn detect_editor(editor: &Editor) -> Program {
    Program {
        version: editor_command(editor).map_or(Detected::Unchecked, Detected::Found),
        path: editor_path(editor),
    }
}

/// Where `program` is, found in a blocking task.
async fn locate(program: &Path) -> Detected {
    let program = program.to_path_buf();
    tokio::task::spawn_blocking(move || located(noc_tools::locate(&program)))
        .await
        .unwrap_or(Detected::Unchecked)
}

/// What [`noc_tools::locate`] found, as the report has it.
fn located(path: Option<PathBuf>) -> Detected {
    match path {
        Some(path) => {
            known(path.as_os_str().as_bytes()).map_or(Detected::Unchecked, Detected::Found)
        }
        None => Detected::Missing,
    }
}

/// The system the binary runs on.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(crate) struct System {
    /// The distribution, or macOS and its version.
    pub(crate) os: Option<String>,
    pub(crate) kernel: Option<String>,
    pub(crate) arch: Option<String>,
}

impl System {
    /// Reads files on macOS and Linux: call it where blocking is allowed.
    pub(crate) fn current() -> Self {
        let uname = rustix::system::uname();
        let sysname = known(uname.sysname().to_bytes());
        let release = known(uname.release().to_bytes());
        let kernel = match (sysname, release) {
            (Some(sysname), Some(release)) => Some(format!("{sysname} {release}")),
            (sysname, _) => sysname,
        };
        Self {
            os: os_name(),
            kernel,
            arch: known(uname.machine().to_bytes()),
        }
    }
}

/// The macOS version, which `uname` does not give, or the Linux distribution.
fn os_name() -> Option<String> {
    if cfg!(target_os = "macos") {
        let plist =
            std::fs::read_to_string("/System/Library/CoreServices/SystemVersion.plist").ok()?;
        let name = plist_string(&plist, "ProductName")?;
        let version = plist_string(&plist, "ProductVersion")?;
        Some(format!("{name} {version}"))
    } else {
        ["/etc/os-release", "/usr/lib/os-release"]
            .into_iter()
            .find_map(|path| std::fs::read_to_string(path).ok())
            .and_then(|text| os_release_name(&text))
    }
}

/// The `<string>` after `<key>key</key>` in a property list.
fn plist_string(plist: &str, key: &str) -> Option<String> {
    let tag = format!("<key>{key}</key>");
    let rest = plist[plist.find(&tag)? + tag.len()..].trim_start();
    let rest = rest.strip_prefix("<string>")?;
    known(&rest.as_bytes()[..rest.find("</string>")?])
}

/// `PRETTY_NAME` from `os-release`, or `NAME` where it is missing.
fn os_release_name(text: &str) -> Option<String> {
    let value = |key: &str| {
        text.lines()
            .find_map(|line| line.trim().strip_prefix(key)?.strip_prefix('='))
            .and_then(|value| known(unquote(value).as_bytes()))
    };
    value("PRETTY_NAME").or_else(|| value("NAME"))
}

/// An `os-release` value without its quotes and backslashes, as a shell would read it.
fn unquote(value: &str) -> String {
    let value = value.trim();
    if let Some(inner) = value.strip_circumfix('\'', '\'') {
        return inner.to_owned();
    }
    let inner = value.strip_circumfix('"', '"').unwrap_or(value);
    let mut text = String::with_capacity(inner.len());
    let mut chars = inner.chars();
    while let Some(c) = chars.next() {
        match c {
            '\\' => text.extend(chars.next()),
            c => text.push(c),
        }
    }
    text
}

/// Text from the system, made safe to print on one line; `None` when empty.
pub(crate) fn known(bytes: &[u8]) -> Option<String> {
    let text = noc_text::sanitize(bytes);
    let text = text.trim();
    (!text.is_empty()).then(|| text.to_owned())
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;

    use noc_locale::Origin;

    use super::{Detected, Fact, located, origin_text, os_release_name, plist_string};

    #[test]
    fn every_fact_is_listed_once_with_a_key_of_its_own() {
        for (index, fact) in Fact::ALL.iter().enumerate() {
            assert_eq!(
                Fact::ALL.iter().position(|other| other == fact),
                Some(index)
            );
            let key = fact.key();
            assert_eq!(
                Fact::ALL.iter().filter(|other| other.key() == key).count(),
                1,
                "{key}"
            );
        }
        // A new fact does not compile without its place here, and then needs it in `ALL`.
        let place = |fact: Fact| match fact {
            Fact::Name => 0,
            Fact::Version => 1,
            Fact::Commit => 2,
            Fact::Dirty => 3,
            Fact::CommitTime => 4,
            Fact::Target => 5,
            Fact::Profile => 6,
            Fact::Os => 7,
            Fact::Kernel => 8,
            Fact::Arch => 9,
            Fact::Terminal => 10,
            Fact::Term => 11,
            Fact::Multiplexer => 12,
            Fact::Colors => 13,
            Fact::Keyboard => 14,
            Fact::Editor => 15,
            Fact::Zoxide => 16,
            Fact::Ripgrep => 17,
            Fact::Fd => 18,
            Fact::Language => 19,
            Fact::Formats => 20,
            Fact::EditorPath => 21,
            Fact::ZoxidePath => 22,
            Fact::RipgrepPath => 23,
            Fact::FdPath => 24,
            Fact::Diff => 25,
            Fact::DiffPath => 26,
        };
        for (index, fact) in Fact::ALL.into_iter().enumerate() {
            assert_eq!(place(fact), index, "{fact:?}");
        }
        assert_eq!(
            place(Fact::DiffPath) + 1,
            Fact::ALL.len(),
            "the last is last"
        );
    }

    #[test]
    fn every_path_is_of_one_program_and_shares_its_topic() {
        for fact in Fact::ALL {
            if let Some(path) = fact.path() {
                assert!(path.is_path() && !fact.is_path(), "{fact:?}");
                assert_eq!(path.topic(), fact.topic(), "{fact:?}");
            }
        }
        let paths = Fact::ALL.iter().filter(|fact| fact.is_path()).count();
        assert_eq!(
            paths,
            Fact::ALL.iter().filter_map(|fact| fact.path()).count()
        );
    }

    #[test]
    fn a_path_is_terminal_safe_and_a_missing_one_not_found() {
        assert_eq!(
            located(Some(PathBuf::from("/opt/a\x1b[2Jb/rg"))),
            Detected::Found("/opt/a?[2Jb/rg".to_owned())
        );
        assert_eq!(located(None), Detected::Missing);
    }

    #[test]
    fn macos_version_comes_from_the_property_list() {
        let plist = "<dict>\n\t<key>ProductName</key>\n\t<string>macOS</string>\n\t\
                     <key>ProductVersion</key>\n\t<string>26.0.1</string>\n</dict>";
        assert_eq!(plist_string(plist, "ProductName").as_deref(), Some("macOS"));
        assert_eq!(
            plist_string(plist, "ProductVersion").as_deref(),
            Some("26.0.1")
        );
        assert_eq!(plist_string(plist, "ProductBuildVersion"), None);
        assert_eq!(
            plist_string("<key>ProductName</key><true/>", "ProductName"),
            None
        );
        assert_eq!(plist_string("", "ProductName"), None);
    }

    #[test]
    fn linux_distribution_comes_from_os_release() {
        let text = "NAME=\"Ubuntu\"\nVERSION_ID=\"24.04\"\nPRETTY_NAME=\"Ubuntu 24.04.1 LTS\"\n";
        assert_eq!(os_release_name(text).as_deref(), Some("Ubuntu 24.04.1 LTS"));
        assert_eq!(os_release_name("NAME=Arch\n").as_deref(), Some("Arch"));
        assert_eq!(
            os_release_name("PRETTY_NAME=\"Say \\\"hi\\\"\"\n").as_deref(),
            Some("Say \"hi\"")
        );
        assert_eq!(
            os_release_name("PRETTY_NAME='C:\\\\'\n").as_deref(),
            Some("C:\\\\")
        );
        assert_eq!(
            os_release_name("PRETTY_NAME=\"\"\nNAME=Foo"),
            Some("Foo".to_owned())
        );
        assert_eq!(os_release_name(""), None);
    }

    #[test]
    fn the_origin_of_the_formats_is_terminal_safe() {
        let origin = Origin::Environment {
            variable: "LC_ALL",
            locale: "de_DE.UTF-8\x1b]0;x\x07".to_owned(),
        };
        assert_eq!(origin_text(&origin), "de_DE.UTF-8?]0;x? (LC_ALL)");
    }
}
