//! State and drawing of the whole screen.

use std::collections::{BTreeSet, HashMap, HashSet, VecDeque};
use std::os::unix::ffi::OsStrExt as _;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};

use jiff::tz::TimeZone;
use noc_config::{
    Config, HistoryEntry, HostConfig, Hosts, LogConfig, Recent, UiConfig, Workspace, Workspaces,
};
use noc_diff::{CopyNames, DiffView, Layout};
use noc_ops::{Algorithm, ChmodTarget, Conflict, CopyOptions, LinkKind, Resolution, Sum};
use noc_vfs::{DirEntry, Location, RemotePath, Volume};
use noc_viewer::{Command as ViewerCommand, Stamp, Styles as ViewerStyles, Viewer, Want};
use ratatui::Frame;
use ratatui::layout::{Margin, Position, Rect};
use tokio::sync::{oneshot, watch};
use tokio_util::sync::CancellationToken;

use super::cells::{self};
use super::command::{CommandLine, Run};
use super::complete::{Candidate, Choices, Offer, Quote};
use super::configuration::Configuration;
use super::decor::Decor;
use super::describe::Reason;
use super::dialog::{Button, Chmod, Dialog, DialogEvent, Reply};
use super::edit::Registers;
use super::find::{FindCursor, FindEvent, FindFlags, FindQuery, FindWindow};
use super::glyphs::{self, Glyphs};
use super::help::{About, Help, Spot};
use super::history::HistoryWindow;
use super::jobs::JobsList;
use super::jump::JumpMenu;
use super::key_hints::KeyHintsWindow;
use super::keymap::{Action, Context, Extra, Hints, KeyState, Keyboard, Keymap, Mode, Resolved};
use super::machine::{Identity, Machine};
use super::menu::LocationMenu;
use super::panel::{Failure, ListRequest, Panel, location_text, place_text, short_size};
use super::progress::{JobView, Look, RowLook};
use super::pulldown::PullDown;
use super::reading::Reading;
use super::search::{self, GlyphSpots, Input};
use super::spinner::{Spin, Wait};
use super::sums::SumsWindow;
use super::tab_menu::TabMenu;
use super::tabs::{PanelId, Tab, Tabs};
use super::tasks::{HostHandle, HostLink, Relink, Watched};
use super::theme::{ColorDepth, Theme};
use super::transfer::{self, Sources};
use super::window::{Callout, Tone};
use super::workspaces::WorkspacesWindow;
use crate::about::{Build, Program, Tool};
use crate::i18n::fl;

mod attributes;
mod checksums;
mod command_line;
mod completion;
mod copying;
mod dialogs;
mod diffing;
mod editing;
mod files;
mod finding;
mod hosts;
mod input;
mod jobs;
mod keys;
mod links;
mod menus;
mod pointer;
mod render;
mod searching;
mod tab;
mod viewer;
mod watching;
mod workspace;

#[cfg(test)]
mod tests;

/// One of the two panels, named by the side it starts on. Ctrl+w x swaps where the panels are
/// drawn, not who they are, so replies to requests in flight still reach the panel that asked.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Side {
    Left,
    Right,
}

impl Side {
    fn other(self) -> Self {
        match self {
            Self::Left => Self::Right,
            Self::Right => Self::Left,
        }
    }
}

impl Side {
    const BOTH: [Self; 2] = [Self::Left, Self::Right];
}

/// Whether the status lines of the panels show the whole name under the cursor, in two rows, as
/// `K` asks. The lists always show their row under the cursor whole.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
enum Whole {
    /// Only cut, in its row.
    #[default]
    Cut,
    Shown,
}

impl Whole {
    fn toggled(self) -> Self {
        match self {
            Self::Cut => Self::Shown,
            Self::Shown => Self::Cut,
        }
    }
}

/// A message on the line of the mode until the next key, as vim's on its command line.
#[derive(Debug, Clone, PartialEq, Eq)]
enum Message {
    /// As vim's error and warning messages, in the theme's color for them.
    Warning(String),
    /// What a command tells, as vim's Ctrl+g, plain.
    Info(String),
}

/// Work the app asks the event loop to do.
#[derive(Debug)]
pub(crate) enum Effect {
    /// List a location and pass the result to [`App::listed`]. Remote locations go to the task
    /// of their host.
    List {
        panel: PanelId,
        request: ListRequest,
        host: Option<HostHandle>,
    },
    /// Read the volumes and the hosts for the location menu and pass them to [`App::places`].
    ListPlaces { generation: u64 },
    /// Run `ssh -G` for the host under the cursor of the location menu once the cursor has
    /// rested on it a moment, and report to [`App::resolving`] and [`App::resolved`], or
    /// [`App::not_resolved`]; `None` when no host needs it any more, which stops one that waits
    /// to start.
    Resolve(Option<String>),
    /// Read a part of a file for the viewer, and report to [`App::read_progress`] and
    /// [`App::read`].
    Read(ReadRequest),
    /// A second from now, read how the file of the viewer is, and pass it to [`App::polled`]:
    /// the viewer follows the file as it grows.
    Poll(PollRequest),
    /// List the directory at `dir`, through `host` if it is remote, and pass its entries to
    /// [`App::siblings`]: the viewer goes from its file to another file there.
    ListSiblings {
        id: u64,
        dir: Location,
        host: Option<HostHandle>,
    },
    /// Read the first bytes and the size of the file at `location`, through `host` if it is
    /// remote, and pass what they tell to [`App::sniffed`]: whether F4 asks before it edits
    /// the file.
    Sniff {
        id: u64,
        location: Location,
        host: Option<HostHandle>,
    },
    /// Release a copy that F4 made, removing it only if unchanged or safely sent back.
    Discard(PathBuf),
    /// Leave an unsent copy in place and release its handles.
    Keep(PathBuf),
    /// Check the local paths before the quit dialog `id` counts the copies and offers their tabs.
    CheckEdits { id: u64, paths: Vec<PathBuf> },
    /// Remove the temporary directories and their contents after a comparison.
    RemoveCopies(Vec<PathBuf>),
    /// Resolve the symlink at `location` through `host` for comparison `id` and pass the result
    /// to [`App::link_resolved`].
    ResolveLink {
        id: u64,
        location: Location,
        host: Option<HostHandle>,
        cancel: CancellationToken,
    },
    /// Walk and compare both directories, reporting complete differences as they arrive.
    CompareDirs(Box<TreeRequest>),
    /// Fetch a regular file for F4 or a comparison, rechecking it after the listing.
    Download {
        id: u64,
        source: Location,
        host: HostLink,
        copy: PathBuf,
        cancel: CancellationToken,
        pause: watch::Receiver<bool>,
    },
    /// Publish an edited regular file on its host or at the local path of Save as….
    SendBack {
        id: u64,
        copy: PathBuf,
        host: Option<HostLink>,
        target: Location,
        cancel: CancellationToken,
        pause: watch::Receiver<bool>,
    },
    /// Run `diff` for the request, and pass what it printed, laid out, to [`App::diffed`].
    Diff(Box<DiffRequest>),
    /// Lay out what `diff` printed for the comparison `id` again and pass it to [`App::diffed`],
    /// unless `cancel` stops it.
    ShowDiff {
        id: u64,
        unified: Vec<u8>,
        layout: Layout,
        cancel: CancellationToken,
    },
    /// Make the directory at `location` and report to [`App::created`]. Remote ones go to the
    /// task of their host.
    CreateDir {
        panel: PanelId,
        location: Location,
        host: Option<HostHandle>,
    },
    /// Rename `from` to `to`, a new name in the same directory, over a file there if
    /// `replace`, through `host` if it is remote, and report to [`App::entry_renamed`].
    Rename {
        panel: PanelId,
        from: Location,
        to: Location,
        replace: bool,
        host: Option<HostHandle>,
    },
    /// Run the delete job `id` on `targets`, which are all local or all on the host of `host`,
    /// and report to [`App::job_event`]; `cancel` stops it, and `pause` holds it.
    Delete {
        id: u64,
        targets: Vec<Location>,
        host: Option<HostLink>,
        cancel: CancellationToken,
        pause: watch::Receiver<bool>,
    },
    /// Run the copy or move job of the request, and report to [`App::job_event`].
    Copy(CopyRequest),
    /// Run the link job of the request, and report to [`App::job_event`].
    Link(LinkRequest),
    /// Make the symlink at `link` hold `text`, through `host` if it is remote, and report to
    /// [`App::retargeted`].
    Retarget {
        panel: PanelId,
        link: Location,
        text: Vec<u8>,
        host: Option<HostHandle>,
    },
    /// Find where the symlink at `link` leads, the symlinks on the way resolved, through `host`
    /// if it is remote, and report to [`App::followed`].
    Follow {
        panel: PanelId,
        link: Location,
        host: Option<HostHandle>,
    },
    /// Read the targets only after the user checks Follow symlinks in dialog `id`.
    ReadPermissions {
        id: u64,
        links: Vec<(PathBuf, noc_vfs::Metadata)>,
        cancel: CancellationToken,
    },
    /// Resolve the owner and group typed in the attributes dialog before starting its job.
    CheckOwner {
        id: u64,
        input: [String; 2],
        cancel: CancellationToken,
    },
    /// Apply the attributes confirmed in the dialog.
    Chmod {
        id: u64,
        targets: Vec<ChmodTarget>,
        change: Chmod,
        owner: noc_ops::Ownership,
        cancel: CancellationToken,
        pause: watch::Receiver<bool>,
    },
    /// Run the checksum job `id` on `targets`, groups of locations that are all local or all on
    /// the host of their handle, and report to [`App::job_event`]; `cancel` stops it, and
    /// `pause` holds it.
    Checksum {
        id: u64,
        targets: Vec<(Vec<Location>, Option<HostLink>)>,
        algorithm: Algorithm,
        cancel: CancellationToken,
        pause: watch::Receiver<bool>,
    },
    /// Write `bytes` to a new file at `location`, or with `replace` over the one there, under a
    /// temporary name renamed to it once complete if `atomic`, through `host` if it is remote,
    /// and report to [`App::written`].
    WriteFile {
        location: Location,
        bytes: Vec<u8>,
        replace: bool,
        atomic: bool,
        host: Option<HostHandle>,
    },
    /// Connect to a host and report to [`App::connected`] and [`App::closed`]; `stop` ends the
    /// attempt or the connection.
    Connect {
        host: String,
        connection: u64,
        stop: CancellationToken,
    },
    /// Write the settings of the host `name` to `hosts.toml`, or remove them if `None`, and
    /// report to [`App::host_saved`].
    SaveHost {
        name: String,
        host: Option<HostConfig>,
    },
    /// Add the local directory to zoxide, after the ones before; failures only go to the log.
    ZoxideAdd(PathBuf),
    /// Open the local files and directories, absolute paths, with the programs of the desktop,
    /// one after another, and report the first that fails to [`App::open_failed`].
    Open(Vec<PathBuf>),
    /// Ask a tool what it is, for the About page of the help, and pass it to
    /// [`App::detected`].
    Detect(Tool),
    /// Make the formats that `ui.formats` names, use them, and tell [`App::formats_changed`].
    Formats(String),
    /// Log as the settings say from now on: with their filter, and keeping as many files.
    Log(LogConfig),
    /// Ask zoxide for the directories that match `keywords`, without `exclude`, and pass them
    /// to [`App::jumps`].
    ZoxideQuery {
        generation: u64,
        keywords: Vec<String>,
        exclude: Option<PathBuf>,
    },
    /// List the names in `dir`, through `host` if it is remote, and, with `hosts`, the hosts of
    /// the ssh config, for completion, and pass them to [`App::names`]. Without `dir`, only the
    /// hosts.
    ListNames {
        generation: u64,
        dir: Option<Location>,
        host: Option<HostHandle>,
        hosts: bool,
    },
    /// Search the files under `location` with ripgrep, through `host` if it is remote, and
    /// pass what it finds to [`App::found`] as it comes, then how it ended to
    /// [`App::find_ended`]; `cancel` stops it.
    Find(FindRequest),
    /// List the commands in `dirs`, the directories of `$PATH`, for completion, and pass them
    /// to [`App::names`]; with `with_dirs`, the directories in them too.
    ListCommands {
        generation: u64,
        dirs: Vec<PathBuf>,
        with_dirs: bool,
    },
    /// Use `config` for new connections and listings, write to the config file the settings
    /// that differ between `old`, what the dialog showed, and `new`, both as the file writes
    /// them, and report to [`App::config_saved`].
    SaveConfig {
        old: Box<Config>,
        new: Box<Config>,
        config: Box<Config>,
    },
    /// Read or change `workspaces.toml`, after the changes before, and report to
    /// [`App::workspaces`].
    Workspaces(WorkspaceChange),
    /// Read or change `history.toml`, after the changes before, and report to
    /// [`App::history_changed`].
    History(HistoryChange),
    /// Read or write `recent.toml`, after the changes before, and report what it read to
    /// [`App::recent_loaded`].
    Recent(RecentChange),
}

/// The search of the files under `location` for `query`, through `host` if it is remote, after
/// `delay`, so that typing fast starts one search rather than many; it takes `max_results` at
/// most, until `cancel`.
#[derive(Debug)]
pub(crate) struct FindRequest {
    pub(crate) generation: u64,
    pub(crate) location: Location,
    pub(crate) host: Option<HostHandle>,
    pub(crate) query: FindQuery,
    pub(crate) max_results: usize,
    pub(crate) delay: Duration,
    pub(crate) cancel: CancellationToken,
}

/// The read of the part `want` of the file at `location` for the viewer `id`, through `host`
/// if it is remote; `stop` ends it with what it read, `cancel` drops it.
#[derive(Debug)]
pub(crate) struct ReadRequest {
    pub(crate) id: u64,
    pub(crate) location: Location,
    pub(crate) host: Option<HostHandle>,
    pub(crate) want: Want,
    pub(crate) stop: CancellationToken,
    pub(crate) cancel: CancellationToken,
}

/// The copy job `id` of `sources`, all local or all on one host, to `target`, or the move job
/// if the options remove sources; `hosts` lead to the hosts of the sources and of the target,
/// if they are remote, `cancel` stops it, and `pause` holds it.
#[derive(Debug)]
pub(crate) struct CopyRequest {
    pub(crate) id: u64,
    pub(crate) sources: Vec<Location>,
    pub(crate) target: Location,
    pub(crate) hosts: (Option<HostLink>, Option<HostLink>),
    pub(crate) options: CopyOptions,
    pub(crate) cancel: CancellationToken,
    pub(crate) pause: watch::Receiver<bool>,
}

/// The link job `id`, which makes links of `kind` to `sources` at `target`, all local or all on
/// the host of `host`; `cancel` stops it, and `pause` holds it.
#[derive(Debug)]
pub(crate) struct LinkRequest {
    pub(crate) id: u64,
    pub(crate) sources: Vec<Location>,
    pub(crate) target: Location,
    pub(crate) kind: LinkKind,
    pub(crate) host: Option<HostLink>,
    pub(crate) cancel: CancellationToken,
    pub(crate) pause: watch::Receiver<bool>,
}

/// One comparison, including the first download question and all subsequent file pairs.
#[derive(Debug)]
pub(crate) struct TreeRequest {
    pub(crate) id: u64,
    pub(crate) roots: [Location; 2],
    pub(crate) hosts: [Option<HostLink>; 2],
    pub(crate) dir: PathBuf,
    pub(crate) layout: Layout,
    pub(crate) cancel: CancellationToken,
    pub(crate) pause: watch::Receiver<bool>,
}

/// Comparison `id` runs `diff` on `left` and `right` locally or on their shared `host`. `copies`
/// lists temporary directories to remove on completion or cancellation. `names` gives the original
/// paths to show in place of the paths of copies.
#[derive(Debug)]
pub(crate) struct DiffRequest {
    pub(crate) id: u64,
    pub(crate) left: Location,
    pub(crate) right: Location,
    pub(crate) host: Option<HostHandle>,
    pub(crate) layout: Layout,
    pub(crate) copies: Vec<PathBuf>,
    pub(crate) names: Option<CopyNames>,
    pub(crate) cancel: CancellationToken,
}

/// A look at how the file of the viewer `id` at `location` is now, through `host` if it is
/// remote, which the viewer follows; `cancel` drops it.
#[derive(Debug)]
pub(crate) struct PollRequest {
    pub(crate) id: u64,
    pub(crate) location: Location,
    pub(crate) host: Option<HostHandle>,
    pub(crate) cancel: CancellationToken,
}

/// What the event loop hands the terminal to, with the panels hidden.
#[derive(Debug)]
pub(crate) enum Handover {
    /// The editor of F4, on a local file or a private `copy` of a remote one.
    Edit {
        file: PathBuf,
        line: Option<u64>,
        copy: bool,
    },
    /// A shell command of the command line.
    Run(Run),
    /// Nothing: the terminal's own screen shows, with the output of commands, until `g <`;
    /// then whatever was in front is there again.
    UserScreen,
}

/// What to do with `history.toml`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum HistoryChange {
    /// Read it.
    Load,
    /// Add a command as the newest, keeping the newest `size`.
    Add { entry: HistoryEntry, size: usize },
    /// Remove `command` on `host`.
    Remove {
        host: Option<String>,
        command: String,
    },
}

/// What to do with `recent.toml`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum RecentChange {
    /// Read it.
    Load,
    /// Write these hosts and volumes in it.
    Save(Recent),
}

/// What to do with `workspaces.toml`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum WorkspaceChange {
    /// Read it.
    Load,
    /// Save a workspace, in place of the one with its name if there is one.
    Save(Workspace),
    Remove(String),
    /// Rename `from`, in its place, replacing another workspace named `to`.
    Rename {
        from: String,
        to: String,
    },
}

/// A host that is connected or on its way. `connection` tells attempts apart, so that reports
/// about an earlier one are ignored.
#[derive(Debug)]
enum Host {
    /// `declined` holds the prompts declined since it was asked to stop, unanswered while it
    /// lasts: ssh would take the refusal for an empty answer and send it to the server.
    Connecting {
        connection: u64,
        stop: CancellationToken,
        declined: Vec<Reply>,
    },
    Connected {
        connection: u64,
        stop: CancellationToken,
        handle: HostHandle,
        /// Who the connection runs as on the host, once `id` told it.
        identity: Option<Identity>,
        /// Its home directory, once its SFTP server told it.
        home: Option<RemotePath>,
        /// Since when its SFTP server has said nothing while requests wait, once that has
        /// lasted a few seconds (ADR 0099).
        quiet: Option<Instant>,
    },
    /// Connection asks about a failed attempt or a lost connection, after F4 recovery if needed.
    Stalled { connection: u64, lost: bool },
}

impl Host {
    fn connection(&self) -> u64 {
        match self {
            Self::Connecting { connection, .. }
            | Self::Connected { connection, .. }
            | Self::Stalled { connection, .. } => *connection,
        }
    }

    fn stop(&self) {
        match self {
            Self::Connecting { stop, .. } | Self::Connected { stop, .. } => stop.cancel(),
            Self::Stalled { .. } => {}
        }
    }
}

/// What `ssh -G` told of hosts in this session, by host, and what it runs for.
#[derive(Debug, Default)]
struct SshG {
    /// `user@hostname[:port]`.
    addresses: HashMap<String, String>,
    /// The users, terminal-safe.
    users: HashMap<String, String>,
    /// The `ProxyJump` of the hosts in `addresses` that have one, terminal-safe.
    jumps: HashMap<String, String>,
    /// Those it failed for, until `R` in the location menu lets it run again.
    unresolved: HashSet<String>,
    /// The hosts it runs for, from the location menu.
    resolving: HashSet<String>,
    /// The host that the location menu asked it for last, which may still wait to start.
    asked: Option<String>,
}

/// Most times a count repeats a motion, so that a long count cannot keep the app busy.
const MAX_REPEAT: usize = 10_000;
/// Cells of what a pending command has typed that the line above the F-key bar shows, as
/// vim's `showcmd` shows at most.
const SHOWCMD_WIDTH: usize = 10;
/// The fewest cells the prompt keeps for the directory before it leaves out the user, and
/// then the directory.
const PROMPT_DIR_WIDTH: usize = 8;
/// The fields of the dialog of F4 on a host.
const HOST_START_DIR: usize = 0;
const HOST_OTHER_DIR: usize = 1;
const HOST_RUN: usize = 2;

/// A dialog on screen or waiting for its turn, and what it is for.
#[derive(Debug)]
struct Open {
    dialog: Dialog,
    purpose: Purpose,
}

impl Open {
    /// Whether it is a question of the job `id` or about it, or the new name for one.
    fn asks_for(&self, id: u64) -> bool {
        match &self.purpose {
            Purpose::Failure { job, .. }
            | Purpose::Abort { job }
            | Purpose::DiffCopy { id: job, .. }
            | Purpose::Conflict {
                answer: Answer::Job { job, .. },
                ..
            } => *job == id,
            Purpose::ConflictRename { question } => question.asks_for(id),
            _ => false,
        }
    }

    /// The original question can expire while the user confirms stopping the jobs.
    fn connection_question(&self) -> &Purpose {
        match &self.purpose {
            Purpose::Disconnect {
                held: Some((open, _)),
                ..
            } => &open.purpose,
            purpose => purpose,
        }
    }

    fn silence(&self) -> Option<&Silence> {
        match self.connection_question() {
            Purpose::Silent(silence) => Some(silence),
            _ => None,
        }
    }
}

/// The question of Connection about the connection `connection` to `host`, whose SFTP server has
/// said nothing for `seconds` while requests wait (ADR 0099).
#[derive(Debug)]
struct Silence {
    host: String,
    connection: u64,
    seconds: u64,
}

#[derive(Debug)]
enum Purpose {
    /// A prompt from ssh connecting to `host`, or a notice, which has no `reply`. Declining a
    /// prompt that `stops` stops connecting: ssh would ask again; a notice always stops.
    Ssh {
        id: u64,
        host: String,
        stops: bool,
        reply: Option<Reply>,
    },
    /// `g +` (`mark`) or `g -` in `panel`.
    Pattern { panel: PanelId, mark: bool },
    /// F7 in `panel`.
    Mkdir { panel: PanelId },
    /// F8 in a panel on `dir`, for the entries `names`.
    Delete { dir: Location, names: Vec<Vec<u8>> },
    /// The selection when `f E` opened, even if a panel refreshes in the meantime.
    Attributes(attributes::Attributes),
    /// F5, F6, Shift+F5, `f s`, `f v`, or `f l` (by `kind`) in `panel`, which shows `dir`, for
    /// the entries `names`. The field opened with `offered`, the text for the other panel's
    /// location, if it shows one.
    Transfer {
        kind: transfer::Kind,
        panel: PanelId,
        dir: Location,
        names: Vec<Vec<u8>>,
        sources: Sources,
        offered: Option<(String, Location)>,
    },
    /// A failure in the job `job`, which waits for `reply`.
    Failure {
        job: u64,
        retry: bool,
        reply: oneshot::Sender<Resolution>,
    },
    /// A taken name (ADR 0060): a new file was to go to `target`, where a file is, and `free`
    /// is a name free beside it; `answer` says who waits for the answer.
    Conflict {
        answer: Answer,
        target: Location,
        free: Vec<u8>,
    },
    /// Keep the original [`Purpose::Conflict`] in case the user cancels the new name.
    ConflictRename { question: Box<Open> },
    /// F4 on the host `name`, whose settings were `old`. Use current dir fills in `current`, the
    /// directory a panel shows on the host, if one does.
    EditHost {
        name: String,
        old: Option<HostConfig>,
        current: Option<String>,
    },
    /// The checksum dialog in the panel on `side`, which shows `dir`, for the entries
    /// `names`; with a check box to compare the one file with `other`, the file under the
    /// cursor of the other panel, and a field for the expected checksum if `expect`.
    Checksum {
        dir: Location,
        names: Vec<Vec<u8>>,
        other: Option<Location>,
        expect: bool,
    },
    /// The dialog that saves a file (ADR 0059): OK writes `bytes` where the name typed points
    /// from `dir`.
    SaveFile { dir: Location, bytes: Vec<u8> },
    /// Keep the copy under its guard until the user decides what to do with it.
    RecoverEdit {
        edit: Edited,
        recovery: EditRecovery,
    },
    /// Save as… resolves the path from the local `dir`. Cancel returns to the same recovery dialog.
    SaveEdit {
        dir: Location,
        edit: Edited,
        recovery: EditRecovery,
    },
    /// Go to directory in `panel`: OK opens the path typed there.
    GoToDir { panel: PanelId },
    /// `f S` in `panel` on the symlink `link`: OK makes it hold the text typed.
    Retarget { panel: PanelId, link: Location },
    /// A question about workspaces.
    Workspace(WorkspaceQuestion),
    /// Connecting to `host` failed for `reason`, or its connection was lost: Retry tries
    /// again for the panels that wait for it.
    Reconnect { host: String, reason: String },
    /// A host's SFTP server says nothing while requests wait: Reconnect, Wait, or Disconnect.
    Silent(Silence),
    /// `panel` could not read a directory. The user can retry, go up or change the path.
    ListFailed { panel: PanelId, failure: Failure },
    /// A key in `panel`, which is on a host that is not connected: Connect reads its directory
    /// again, Switch to local goes to the last local directory of the panel or home.
    NotConnected { panel: PanelId },
    /// F10: Yes quits and stops running jobs. `None` when there were no copies to check.
    Quit { copies: Option<BTreeSet<PathBuf>> },
    /// Abort of the running job `job`: Yes stops it (ADR 0102).
    Abort { job: u64 },
    /// Disconnecting `host` would stop its jobs (ADR 0103). No restores any prompt held here.
    Disconnect {
        host: String,
        held: Option<(Box<Open>, DialogEvent)>,
    },
    /// F4 on the file `name` in `dir`, which looks binary or is large: Edit edits it, at `line`,
    /// where it is `real`, if that is another place.
    EditAnyway {
        origin: PanelId,
        dir: Location,
        name: Vec<u8>,
        line: Option<u64>,
        real: Option<Location>,
    },
    /// An error, with a way on from it besides Cancel, which `way` says.
    Problem { way: Way },
    /// `diff` failed without output. Dismiss its viewer with the error.
    DiffFailed(u64),
    /// The comparison `id` needs local copies from `hosts`. The check box grants permission
    /// until quit. Cancel stops the comparison.
    DiffCopy { id: u64, hosts: Vec<String> },
    /// Something to read, such as an error.
    Info,
    /// An error about the dialog after it, which shows under it and has the keys again once
    /// it closes.
    InfoOver,
}

/// Who waits for the answer to the question about a taken name, and what the new file is.
#[derive(Debug)]
enum Answer {
    /// The copy job `job`, whose `source` was to go there, waits for `reply`.
    Job {
        job: u64,
        source: Location,
        reply: oneshot::Sender<Conflict>,
    },
    /// An in-place rename in `panel` can overwrite another file or use a different name.
    Rename { panel: PanelId, from: Location },
    /// Save `bytes` over the existing file or under another name.
    Save { bytes: Vec<u8> },
}

/// What an error dialog offers besides Cancel, its first button and the default (ADR 0063).
#[derive(Debug)]
enum Way {
    /// Retry the operation, connecting first if necessary.
    Again(Again),
    /// Reopen the name or destination field with what was typed there.
    Change(Change),
}

/// What to retry after an error, once the hosts it needs are connected.
#[derive(Debug)]
enum Again {
    /// F8 deletes `names` in `dir`.
    Delete {
        dir: Location,
        names: Vec<Vec<u8>>,
    },
    /// F5, F6, `f s`, `f v`, or `f l`, by `kind`, takes `names` in `dir` to `target`, or links
    /// them there; `typed` is the dialog again.
    Transfer {
        kind: transfer::Kind,
        dir: Location,
        names: Vec<Vec<u8>>,
        target: Location,
        typed: Change,
    },
    /// `f #` hashes the `groups` of files with `algorithm`, against `expected`, comparing the
    /// two groups if `compare`; their checksums may be saved in `dir`.
    Checksum {
        dir: Location,
        groups: Vec<Vec<Location>>,
        algorithm: Algorithm,
        expected: Option<String>,
        compare: bool,
    },
    /// F4 edits the file `name` in `dir`, at `line` if there is one.
    EditFile {
        origin: PanelId,
        dir: Location,
        name: Vec<u8>,
        line: Option<u64>,
    },
    /// `!` or `:` runs `command` in `dir`, after `prompt`.
    RunIn {
        dir: Location,
        command: String,
        prompt: String,
    },
    /// F7 makes the directory at `location` for `panel`.
    CreateDir {
        panel: PanelId,
        location: Location,
    },
    /// Shift+F6 renames `from` to `to` for `panel`.
    Rename {
        panel: PanelId,
        from: Location,
        to: Location,
    },
    /// `f S` makes the symlink `link` hold `text` for `panel`.
    Retarget {
        panel: PanelId,
        link: Location,
        text: Vec<u8>,
    },
    /// `g s` takes `panel` where the symlink `link` leads.
    Follow {
        panel: PanelId,
        link: Location,
    },
    /// The dialog that saves a file writes `bytes` to `location`.
    Write {
        location: Location,
        bytes: Vec<u8>,
    },
    /// The viewer waiting for `id` resumes the failed read of `location`.
    Read {
        id: u64,
        location: Location,
    },
    /// `f c` resumes getting `location` ready in the waiting viewer.
    Diff {
        id: u64,
        location: Location,
    },
    /// F4 runs the editor again; Cancel leaves any unsent changes in the local copy.
    Edit(Editing),
    /// Send the same edit once the host is connected.
    SendBack(Edited),
    /// `!` or `:` runs the command again.
    Run(Run),
    /// The configuration is written again.
    SaveConfig {
        old: Box<Config>,
        new: Box<Config>,
    },
    /// The settings of the host `name` are written again.
    SaveHost {
        name: String,
        host: Option<HostConfig>,
    },
    Workspaces(WorkspaceChange),
    History(HistoryChange),
}

impl Again {
    /// The hosts it works on, which must be connected for it to work.
    fn hosts(&self) -> Vec<&str> {
        let locations: Vec<&Location> = match self {
            Self::Delete { dir, .. } | Self::EditFile { dir, .. } | Self::RunIn { dir, .. } => {
                vec![dir]
            }
            Self::Transfer { dir, target, .. } => vec![dir, target],
            Self::Checksum { groups, .. } => {
                groups.iter().filter_map(|group| group.first()).collect()
            }
            Self::CreateDir { location, .. }
            | Self::Write { location, .. }
            | Self::Diff { location, .. }
            | Self::Read { location, .. }
            | Self::Retarget { link: location, .. }
            | Self::Follow { link: location, .. } => vec![location],
            Self::Rename { from, .. } => vec![from],
            Self::SendBack(edit) => vec![&edit.remote],
            // Even a remote file is already local when retrying the editor.
            Self::Edit(_)
            | Self::Run(_)
            | Self::SaveConfig { .. }
            | Self::SaveHost { .. }
            | Self::Workspaces(_)
            | Self::History(_) => Vec::new(),
        };
        let mut hosts = Vec::new();
        for location in locations {
            if let Location::Remote { host, .. } = location
                && !hosts.contains(&host.as_str())
            {
                hosts.push(host.as_str());
            }
        }
        hosts
    }
}

/// The input to reopen after an error, with the text typed in it.
#[derive(Debug)]
enum Change {
    /// Shift+F6 on `from` in `panel`, the field holding `text`.
    Rename {
        panel: PanelId,
        from: Location,
        text: String,
    },
    /// F5, F6, Shift+F5, `f s`, `f v`, or `f l`, by `kind`, in `panel` on `dir`, for `names`,
    /// which the prompt names as `sources`.
    Transfer {
        kind: transfer::Kind,
        panel: PanelId,
        dir: Location,
        names: Vec<Vec<u8>>,
        sources: Sources,
        text: String,
    },
    /// F7 in `panel`.
    Mkdir { panel: PanelId, text: String },
}

/// What a dialog about workspaces is for.
#[derive(Debug)]
enum WorkspaceQuestion {
    /// t W, or a in the window: OK saves the tabs of both panels under the name typed.
    Save,
    /// The name typed for `workspace` is taken: Yes saves it in place of that one.
    Replace { workspace: Workspace },
    /// F6 in the window of the workspaces: OK renames `from` to the name typed.
    Rename { from: String },
    /// The new name of `from` is taken: Yes renames it, and the other one goes.
    RenameOver { from: String, to: String },
    /// F8 in the window of the workspaces: Yes deletes `name`.
    Delete { name: String },
}

/// Which hosts a path field takes before a `:`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum FieldHosts {
    /// Every host of the ssh config, which Go to directory connects to.
    All,
    /// The hosts that are connected, as the targets of F5 and F6.
    Connected,
    /// None: F7 makes local or remote directories by name only.
    None,
}

/// What the path field of a dialog completes, from [`App::completion_of`].
struct FieldCompletion {
    /// The directory a relative path starts from.
    here: Location,
    /// Where `:` without a host starts a local path, in Go to directory only.
    last_local: Option<PathBuf>,
    offer: Offer,
    hosts: FieldHosts,
}

/// Where a completion goes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Completes {
    /// The path field of the dialog in front.
    Field,
    /// The command line of `!` and `:`.
    CommandLine,
}

/// What a completion puts in the field.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Pick {
    /// The only match, or the start that several share: Tab, Shift+Tab, and Left and Right in
    /// the list (ADR 0129).
    Common,
    /// None, the list only showing them: Ctrl+d, or an edit while a list showed or its names
    /// were on their way.
    None,
}

/// What the completion that `input` starts puts in: Tab, Shift+Tab, and Ctrl+d start one.
fn pick_of(input: Resolved) -> Option<Pick> {
    match input {
        Resolved::Action(Action::Complete) => Some(Pick::Common),
        Resolved::Action(Action::ListCompletions) => Some(Pick::None),
        _ => None,
    }
}

/// A Tab, a Shift+Tab, a Ctrl+d, or an edit while a list showed, in a path field or on the
/// command line: what it waits for, then the list it shows.
#[derive(Debug)]
struct Completing {
    generation: u64,
    target: Completes,
    pick: Pick,
    /// The text before the cursor at the Tab, or since the last edit: a reply for other text
    /// is dropped, and Ctrl+e puts it back.
    before: String,
    /// What stays of it, before the part completed.
    keep: String,
    /// Where the path completed starts in it, for Left and Right in the list, which go up and
    /// down its directories, and the word on the command line, which an edit stays in.
    word: usize,
    /// The part completed, as names are matched: without the escapes of the command line.
    prefix: String,
    offer: Offer,
    quote: Quote,
    /// The hosts whose aliases complete the part too.
    hosts: FieldHosts,
    /// The hosts that were connected at the Tab.
    connected: Vec<String>,
    /// The name under the panel's cursor, in the directory listed: the match that the first
    /// Tab in the list puts in, on the command line.
    cursor: Option<Vec<u8>>,
    /// The names listed, hosts too, once they came: an edit in the same directory filters
    /// them without listing it again.
    names: Option<Vec<Candidate>>,
    /// The list that shows; while the names are on their way, the one that showed before, or
    /// one of none yet, whose rows take no keys, as they may not be those to come.
    choices: Option<Choices>,
    /// How the list matches the part completed, which the keys after Ctrl+s in it switch.
    input: Input,
    /// The keys after Ctrl+s switched how it matches: where nothing matches then, the list stays
    /// and says so, for the next switch, until an edit (ADR 0161).
    switched: bool,
    /// For the names, from the first key whose names have not come: a skeleton stands for the
    /// rows once it shows (ADR 0150).
    wait: Wait,
}

impl Completing {
    /// Whether its names are on their way.
    fn waits(&self) -> bool {
        self.names.is_none()
    }
}

/// The list of completions of `completion` for `target`, if it shows or waits for its names.
fn choices_for(completion: &mut Option<Completing>, target: Completes) -> Option<&mut Choices> {
    completion
        .as_mut()
        .filter(|completing| completing.target == target)
        .and_then(|completing| completing.choices.as_mut())
}

/// What a job does.
#[derive(Debug, Clone, PartialEq, Eq)]
enum JobKind {
    Delete,
    /// Also refresh other names for the selected objects, wherever the panels are at the end.
    Attributes {
        inodes: HashSet<(u64, u64)>,
        recursive: bool,
    },
    /// One job for the whole directory comparison, cancelled when its viewer closes.
    Compare,
    /// From the directory of its sources to its target.
    Transfer {
        kind: transfer::Kind,
        from: Location,
        to: Location,
    },
    Checksum,
}

impl JobKind {
    /// Whether it makes links, which have no size or time of their own to weigh against what
    /// has their names.
    fn links(&self) -> bool {
        matches!(self, Self::Transfer { kind, .. } if kind.link().is_some())
    }
}

/// What follows a job of F4 or `f c` on a host.
#[derive(Debug)]
enum Then {
    /// The copy for the editor is there: open it.
    Edit(Editing),
    /// One side of comparison `id` is at `copy`: copy the other side or start comparing.
    Diff { id: u64, copy: PathBuf },
    /// Discard the private copy only after publication. A local save returns to the same dialog
    /// if it fails or is cancelled, even when the editor closed without an error.
    Discard {
        edit: Edited,
        recovery: Option<EditRecovery>,
        failure: Option<Reason>,
    },
}

/// What a checksum job was asked for, and the checksums it has found.
#[derive(Debug)]
struct Hashing {
    algorithm: Algorithm,
    /// In lowercase hex.
    expected: Option<String>,
    /// Two files, one in each panel, to compare.
    compare: bool,
    /// Where the files are, for saving their checksums; compared files have none.
    dir: Option<Location>,
    /// `None` until the job reports them, which an aborted one never does.
    sums: Option<Vec<Sum<Location>>>,
}

/// The window of a finished checksum job, with what it shows.
#[derive(Debug)]
struct Results {
    /// The job's id.
    id: u64,
    window: SumsWindow,
    algorithm: Algorithm,
    dir: Option<Location>,
    /// The names, as files of checksums list them, and the checksums in hex; `None` for
    /// skipped files.
    lines: Vec<(Vec<u8>, Option<String>)>,
}

/// What the start and the size of a file tell before F4 edits it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Sniffed {
    /// Its start is of a binary file ([`noc_text::is_binary`]).
    pub(crate) binary: bool,
    /// The size it reports, if any.
    pub(crate) size: Option<u64>,
    /// Where the file is, if it is a symlink on a host: the file it leads to, which F4 copies
    /// and sends back to, so that the symlink stays.
    pub(crate) real: Option<Location>,
}

/// F4 state outside a transfer job or a dialog.
#[derive(Debug, Default)]
struct Edits {
    sniffing: Option<Sniffing>,
    /// The running editor, if any, followed by the edits in terminal handover order.
    ready: VecDeque<Editing>,
    /// Once a write defers a program, opening the log or a preview must not release it.
    holding: Option<u64>,
    /// Copies left in temporary storage during this run, for the question on quit.
    kept: BTreeSet<PathBuf>,
}

/// The file `name` in `dir` that F4 is to edit, at `line`, while [`Effect::Sniff`] `id` reads
/// what it is.
#[derive(Debug)]
struct Sniffing {
    id: u64,
    origin: PanelId,
    dir: Location,
    name: Vec<u8>,
    line: Option<u64>,
}

/// One side of a comparison.
#[derive(Debug, Clone, PartialEq, Eq)]
struct DiffSide {
    /// Where it is, as the panel shows it, which the title of the viewer names.
    shown: Location,
    /// It is a symlink on a host: a copy of it would be one, so what it leads to is copied.
    link: bool,
    /// A directory, including a symlink to one under the cursor.
    directory: bool,
}

/// What `f c` compares, `id`, while it gets the sides ready: where a symlink on a host leads,
/// and a copy here of what is on a host; or while `diff` runs on the host of both.
#[derive(Debug)]
struct Diffing {
    id: u64,
    cancel: CancellationToken,
    sides: [DiffSide; 2],
    /// Both are on one host, where `diff` runs, until the host says it has none or runs no
    /// programs.
    on_host: bool,
    /// Where each side is, once known: a symlink on a host resolved.
    real: [Option<Location>; 2],
    /// The local path `diff` takes for each side: where it is, or its copy, once made.
    paths: [Option<PathBuf>; 2],
    /// The directory walk waits at the first pair it needs to download.
    permission: Option<oneshot::Sender<()>>,
    /// Copy was pressed in the question before what is on a host is copied here.
    copy_allowed: bool,
}

/// A file in the editor of F4.
#[derive(Debug)]
struct Editing {
    origin: PanelId,
    /// The local file the editor works on.
    file: PathBuf,
    /// Where it came from, if it is a copy of a remote file; it goes back there if it changes.
    remote: Option<Location>,
    /// Panels on this directory read it again afterwards.
    dir: Location,
    /// The line the editor starts at, if not the first.
    line: Option<u64>,
    /// Closing a copy opened for review does not give permission to upload it.
    reviewing: bool,
    /// An interrupted replacement can still need recovery after another edit.
    aside: Option<RemotePath>,
}

/// A verified change can survive an unsuccessful exit from the editor.
#[derive(Debug)]
pub(crate) struct EditChange {
    pub(crate) was: Stamp,
    pub(crate) error: Option<Reason>,
}

#[derive(Debug)]
pub(crate) enum EditFailure {
    Failed(Reason),
    /// Retry could find a partial write from this attempt.
    Unverified(Reason),
}

impl From<Reason> for EditFailure {
    fn from(reason: Reason) -> Self {
        Self::Failed(reason)
    }
}

impl From<String> for EditFailure {
    fn from(message: String) -> Self {
        Self::Failed(message.into())
    }
}

/// A changed remote file. Ctrl+x may have returned the keys before the first read finished.
#[derive(Debug)]
struct Edited {
    origin: PanelId,
    copy: PathBuf,
    remote: Location,
    /// The directory of the name as edited, which may be a symlink.
    dir: Location,
    /// What came from the host, for the overwrite check on every upload attempt.
    was: Stamp,
    /// Edit reopens the copy at the same line after any number of transfer attempts.
    line: Option<u64>,
    /// The worker keeps the metadata for restoring it. The dialog needs only the path.
    aside: Option<RemotePath>,
}

/// Closing the editor successfully after Edit still requires an explicit Upload.
#[derive(Debug)]
enum EditRecovery {
    UploadNotStarted(Reason),
    UploadFailed(Reason),
    Review(Option<Reason>),
}

/// How much the screen shows of a job.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Sight {
    /// Its window, in front.
    Window,
    /// Its row in the list of jobs, from the background.
    Row,
    /// Only its share of the corner, from the background.
    Corner,
}

/// What the screen shows of a job beyond its share of the corner, before it is put in words.
#[derive(Debug, PartialEq)]
enum Shown {
    Window(Box<Look>),
    Row(RowLook),
}

/// A running job: in front, in its window over the panels, or in the background.
#[derive(Debug)]
struct Job {
    id: u64,
    kind: JobKind,
    background: bool,
    /// What starts the job when its turn comes, while it waits.
    queued: Option<Effect>,
    then: Option<Then>,
    hashing: Option<Hashing>,
    /// Directories it changes, which panels read again when it ends.
    changes: Vec<Location>,
    /// The sources it moves or deletes that panels showed as it started, each with where a move
    /// put it, once it did: panels on one go there when the job ends, or else read it again and
    /// go up past it if it is gone.
    followed: Vec<(Location, Option<Location>)>,
    /// Hosts it works on. It waits while one is lost, and goes on once the host connects
    /// again; it ends when the user gives the host up (ADR 0064).
    hosts: Vec<String>,
    /// A question waiting for a lost host. Only a failure offering Retry can resume on its own.
    held: Option<Box<Open>>,
    /// F5, F6, Shift+F5, or a link of one entry, by its kind, to its target, from the dialog
    /// typed in, until the job first reports: a failure that the target is the source or in it,
    /// which comes before, goes back to that dialog, as where the path shows it.
    typed: Option<(transfer::Kind, Location, Change)>,
    cancel: CancellationToken,
    /// Holds the job between operations while `true`; its request takes a receiver.
    pause: watch::Sender<bool>,
    view: JobView,
}

impl Job {
    /// Only the upload of F4 works on the host. Save as writes the same copy locally.
    fn uploads_edit(&self) -> bool {
        matches!(self.then, Some(Then::Discard { recovery: None, .. }))
    }

    /// What follows the job, which then stays in front: a job of F4.
    fn then(mut self, then: Then) -> Self {
        self.then = Some(then);
        self.view.keep_in_front();
        self
    }

    /// The sources it moves or deletes that panels show, which they follow.
    fn followed(mut self, sources: Vec<Location>) -> Self {
        self.followed = sources.into_iter().map(|source| (source, None)).collect();
        self
    }

    /// The copy or move of one entry, by `kind`, to `target`, from the dialog `typed` in.
    fn typed(mut self, kind: transfer::Kind, target: Location, typed: Change) -> Self {
        self.typed = Some((kind, target, typed));
        self
    }

    /// The job `id`, whose window names local paths with `~` for the home directory `home`.
    fn new(
        id: u64,
        kind: JobKind,
        changes: Vec<Location>,
        cancel: CancellationToken,
        home: &Path,
    ) -> Self {
        let hosts = changes
            .iter()
            .filter_map(|location| match location {
                Location::Remote { host, .. } => Some(host.clone()),
                Location::Local(_) => None,
            })
            .collect();
        let view = match &kind {
            JobKind::Delete => {
                JobView::new(fl!("delete-title"), fl!("delete-deleting")).paced_by_entries()
            }
            JobKind::Attributes { recursive, .. } => {
                let view = JobView::new(fl!("permissions-title"), fl!("attributes-changing"));
                if *recursive {
                    view.recursive()
                } else {
                    view.paced_by_entries()
                }
            }
            JobKind::Transfer { kind, from, to } => {
                let view = JobView::new(kind.title(), kind.working())
                    .between(place_text(from, home), place_text(to, home));
                if kind.link().is_some() {
                    view.paced_by_entries()
                } else {
                    view
                }
            }
            JobKind::Checksum => JobView::new(fl!("checksum-title"), fl!("checksum-hashing")),
            JobKind::Compare => JobView::new(fl!("diff-dialog"), fl!("diff-comparing")),
        };
        Self {
            id,
            kind,
            background: false,
            queued: None,
            then: None,
            hashing: None,
            changes,
            followed: Vec::new(),
            hosts,
            held: None,
            typed: None,
            cancel,
            pause: watch::Sender::new(false),
            view,
        }
    }
}

/// How many lines of rows the windows whose rows come later had the last time, if they came.
#[derive(Debug, Clone, Copy, Default)]
struct Sizes {
    /// Of the location menu, headings of groups too.
    menu: Option<u16>,
    /// Of the zoxide window.
    jump: Option<u16>,
    /// Of the list of completions, as its names came.
    completion: Option<usize>,
}

/// What the viewer shows.
#[derive(Debug)]
enum Source {
    /// A file, which a task reads in parts.
    File(Location),
    /// Text that the app holds, under a name of its own, such as the lines of the checksums of
    /// a window of them, `results`, which goes back in front when the viewer closes (ADR
    /// 0058), or a file that a save would write.
    Text {
        name: String,
        bytes: Vec<u8>,
        results: Option<Box<Results>>,
    },
    /// The comparison of `sides`, with the id of its current request.
    Diff {
        id: u64,
        sides: Box<[DiffSide; 2]>,
        view: Box<DiffView>,
        /// A reload can be the first comparison with files to download.
        copy_allowed: bool,
    },
}

/// A viewer, on screen or under another, the part it reads, and what stops it loading.
#[derive(Debug)]
struct Viewing {
    id: u64,
    /// Jobs started after the viewer opened can cover it. Its read id changes on reload.
    opened: u64,
    /// The job `f j` brings back. Its id survives a change of read id under another viewer.
    job: Option<u64>,
    viewer: Viewer,
    /// The title spinner keeps turning while the job adds to the text already on screen.
    wait: Wait,
    source: Source,
    /// The message under the title stays with this viewer while another one covers it.
    callout: Option<(Callout, String)>,
    /// The part being read, if any, with its window.
    reading: Option<Reading>,
    /// G and End show the last available lines before starting a new file read.
    read_after_draw: bool,
    /// The read awaiting a retry or connection. Covering the viewer changes `id`, not this.
    failed: Option<u64>,
    /// Until the replacement file can show the requested position.
    previous: Option<Box<PreviousFile>>,
    /// The window of the part read last, full for a moment.
    finished: Option<Reading>,
    cancel: CancellationToken,
    /// The question about a taken name whose file it views, which waits for it to close; the
    /// viewer covers the older job, but an edit from this preview can start another upload.
    question: Option<Box<Open>>,
    /// It views the log of this run, in front of every window and of the dialogs open when it
    /// opened, by their ids, which stay as they were under it; a dialog that comes in front of
    /// them later stands in front of it.
    log: Option<Vec<u64>>,
    /// It opened over the location menu, which stays under it until it closes.
    menu: bool,
    /// What `] f` and `[ f` go through.
    neighbours: Neighbours,
    /// The listing of the directory of the file in flight for `] f` or `[ f`, if any.
    stepping: Option<Step>,
    /// It waits for [`Effect::Poll`] while it follows the file.
    polling: bool,
    /// The viewer it opened over, which is on screen again once it closes (`App::cover`).
    under: Option<Box<Viewing>>,
    /// Input it covered, so that a command typed in the viewer has a line of its own.
    covered: Option<Box<CoveredInput>>,
}

#[derive(Debug, Default)]
struct CoveredInput {
    line: Option<CommandLine>,
    history: Option<HistoryWindow>,
    completion: Option<Completing>,
}

#[derive(Debug)]
struct PreviousFile {
    location: Location,
    found: Option<FindCursor>,
}

/// The files around the one the viewer shows, which `] f` and `[ f` go through.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Neighbours {
    /// The files of the panel it was viewed from, as the panel shows them; its cursor goes
    /// along.
    Panel(PanelId),
    /// The files the search of a tree found, which it was viewed from; its cursor goes along.
    Found,
    /// The files of the directory of the file, in the order of the active panel, as of the log.
    Dir,
    /// None: the file of a question about a taken name, the `ssh_config` of a host, or text
    /// that the app holds.
    Alone,
}

/// A step of `] f` or `[ f` that waits for the listing `id` of the directory: `count` files on,
/// `forward` or back.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Step {
    id: u64,
    forward: bool,
    count: usize,
}

impl Viewing {
    fn busy(&self) -> bool {
        self.viewer.loading() || self.job.is_some()
    }

    fn title_wait(&self) -> Option<&Wait> {
        self.busy().then_some(&self.wait)
    }

    /// The path of the file, or the name of the text, as messages name it: as the title shows
    /// it.
    fn name(&self) -> String {
        self.viewer.title().to_owned()
    }

    /// The file the viewer can hand to an editor or a desktop program.
    fn to_open(&self, jobs: &[Job]) -> Option<&Location> {
        let Source::File(location) = &self.source else {
            return None;
        };
        if self.previous.is_some() {
            return None;
        }
        // A save by rename would invalidate the copy pinned by the waiting upload.
        if let (Location::Local(path), Some(question)) = (location, &self.question)
            && jobs.iter().any(|job| {
                question.asks_for(job.id)
                    && matches!(&job.then, Some(Then::Discard { edit, .. }) if edit.copy == *path)
            })
        {
            return None;
        }
        Some(location)
    }

    /// The file as F4 edits it, once its start is read: where it is, what its start and its
    /// size tell, and the line on top, from 1, if the lines have numbers.
    fn to_edit(&self, jobs: &[Job]) -> Option<(Location, Sniffed, Option<u64>)> {
        let location = self.to_open(jobs)?;
        if self.viewer.loading() {
            return None;
        }
        let sniffed = Sniffed {
            binary: self.viewer.binary()?,
            size: self.viewer.size(),
            real: None,
        };
        let line = self
            .viewer
            .line()
            .map(|line| u64::try_from(line).unwrap_or(u64::MAX).saturating_add(1));
        Some((location.clone(), sniffed, line))
    }

    /// Draws the viewer over `area`. A slow read of one part shows a gauge over the text.
    fn render(
        &mut self,
        frame: &mut Frame<'_>,
        area: Rect,
        (theme, decor): (&Theme, Decor),
        spin: &Spin,
    ) {
        let notice_rows = self.callout.as_ref().map_or(0, |(kind, text)| {
            draw_viewer_notice(frame, area, *kind, text, theme)
        });
        if matches!(self.source, Source::Diff { .. }) {
            self.viewer.resize(area, notice_rows);
            self.read_diff();
        }
        let icon = self
            .title_wait()
            .and_then(|wait| spin.wait_dots(wait))
            .unwrap_or_else(|| match &self.source {
                Source::File(location) => {
                    let shown = self.previous.as_ref().map_or(location, |old| &old.location);
                    decor.file(&file_name(shown).unwrap_or_default())
                }
                Source::Text { name, .. } => decor.file(name.as_bytes()),
                Source::Diff { .. } => decor.file(b".diff"),
            });
        let styles = viewer_styles(theme, notice_rows);
        let pair = |first: &str, second: &str| fl!("pair", first = first, second = second);
        self.viewer
            .render(frame, area, &styles, icon, &short_size, &pair);
        if self
            .finished
            .as_ref()
            .is_some_and(|finished| finished.gone(spin.at()))
        {
            self.finished = None;
        }
        // The window of the next part, once it shows, covers that of the last.
        for reading in [&mut self.finished, &mut self.reading]
            .into_iter()
            .flatten()
        {
            reading.render(frame, area, theme, spin);
        }
    }

    /// Whether the window of the part being read is on screen.
    fn window_shown(&self) -> bool {
        self.reading.as_ref().is_some_and(Reading::shown)
    }
}

/// How F5 and F6 copy and move: what their dialog asked for last, which it starts with, and
/// the setting.
#[derive(Debug, Clone, Copy)]
struct CopyChoices {
    preserve: bool,
    /// Through temporary names: `transfer.atomic_upload`.
    atomic: bool,
}

/// What `g +` and `g -` asked for last; their dialogs start with it, and with how the pattern
/// matched (`Slot::Mark`).
#[derive(Debug, Clone)]
struct PatternOptions {
    pattern: String,
    /// Leaves directories alone.
    files_only: bool,
}

impl Default for PatternOptions {
    /// As in mc: every name, directories too.
    fn default() -> Self {
        Self {
            pattern: "*".to_owned(),
            files_only: false,
        }
    }
}

/// What the TUI shows and whether it keeps running.
#[derive(Debug)]
pub(crate) struct App {
    left: Tabs,
    right: Tabs,
    /// The number of the last tab opened.
    last_tab: u64,
    active: Side,
    /// The panel that Ctrl+x took the keys from for a command of the other one, and gives them
    /// back to once it ends (ADR 0051), with the mode the other panel had, which its command may
    /// end in too: Visual mode, if it kept that (ADR 0066).
    returns: Option<(Side, Mode)>,
    /// The right panel is drawn on the left.
    swapped: bool,
    /// Whether `K` shows the whole name under the cursor on the status lines, until it is asked
    /// again; for this run only.
    whole: Whole,
    /// What the last quick search found, in any panel, for `n` and `N`, as vim keeps the last
    /// pattern; whether it went up the rows, as `?` does, which `n` then does too; and how it
    /// matched, as `n` matches too.
    last_search: Option<(String, bool, Input)>,
    hosts: HashMap<String, Host>,
    connections: u64,
    /// The settings, with `~` expanded; `ui.show_hidden` follows `o h`.
    config: Config,
    decor: Decor,
    theme: Theme,
    /// What the terminal can show, for themes in RGB.
    color_depth: ColorDepth,
    /// When the first frame was drawn, which the dots turn from.
    epoch: Wait,
    /// Hosts whose last attempt failed or whose connection was lost, with why, terminal-safe
    /// and on one line.
    failed: HashMap<String, String>,
    /// What `ssh -G` told of hosts in this session, and what it runs for.
    ssh_g: SshG,
    /// The machine Noon Commander runs on and who runs it; nothing until told.
    machine: Machine,
    /// The settings from `hosts.toml`.
    host_settings: Arc<Hosts>,
    /// The last directory shown on each host in this session, for `remember_dir`.
    last_dirs: HashMap<String, RemotePath>,
    /// The first one is on screen and gets the keys; the others wait, so that a new prompt
    /// never takes the keys from a dialog in use.
    dialogs: VecDeque<Open>,
    pattern_options: PatternOptions,
    /// How each field that searches was last, which it opens with again.
    searches: search::Memory,
    /// The Options box of each tab of the search of a tree as it was last; nothing before it
    /// opens.
    find_flags: Option<FindFlags>,
    copy_choices: CopyChoices,
    /// The algorithm the checksum dialog chose last.
    algorithm: Algorithm,
    /// Windows of finished checksum jobs: the first one is on screen, over the panels and the
    /// jobs, under the dialogs.
    results: VecDeque<Results>,
    /// Text for the event loop to put on the clipboard.
    clipboard: Option<String>,
    /// Files that the dialog of saving writes, with what goes in them and whether it replaces
    /// what is there, one write after another: the first is under way, the others wait for it.
    saving: HashMap<Location, VecDeque<(Vec<u8>, bool)>>,
    /// For the times in questions and in the command history.
    tz: TimeZone,
    /// Running jobs. An upload from a preview can cover the job whose question it previews.
    jobs: Vec<Job>,
    /// How the jobs on each host reach it, through each of its connections in turn.
    links: HashMap<String, Relink>,
    /// Operations to run once all their hosts are connected.
    pending: Vec<Again>,
    /// Instead of the panels.
    viewing: Option<Viewing>,
    edits: Edits,
    /// What `f c` compares while it gets the sides ready.
    diffing: Option<Diffing>,
    /// The hosts that `f c` copies from without asking, until Noon Commander quits.
    diff_copies: HashSet<String>,
    /// A pending command and an editor download can become ready in the same batch.
    handovers: VecDeque<Handover>,
    /// The command line of `!` and `:`, above the F-key bar.
    command_line: Option<CommandLine>,
    /// The commands of the command line, oldest first, as `history.toml` held them last.
    history: Vec<HistoryEntry>,
    /// The window of the command history, over the panels or the viewer and under the dialogs.
    history_window: Option<HistoryWindow>,
    /// The dialog of the search of a whole tree, over the panels and under the other dialogs.
    find: Option<FindWindow>,
    /// The generation of the last search of a tree.
    finds: u64,
    message: Option<Message>,
    /// The working directory last handed to the event loop.
    work_dir: Option<PathBuf>,
    /// The directories last handed to the event loop to watch.
    watched: Vec<Watched>,
    /// The local ones of them whose changes are not seen, which their panels mark.
    unwatched: HashSet<PathBuf>,
    /// Where copies of remote files for the editor go.
    runtime_dir: PathBuf,
    /// The id of the last job started.
    last_job: u64,
    /// How many jobs run at once: `transfer.parallel_jobs`.
    parallel_jobs: usize,
    /// The list of jobs, over the panels and the help.
    jobs_list: Option<JobsList>,
    /// Over the panels, under the dialogs.
    help: Option<Help>,
    /// Where the help was when it closed last, where it opens the next time.
    help_spot: Spot,
    /// What the About page of the help tells.
    about: About,
    /// The location menu of `g l`, over the panels and under the dialogs.
    menu: Option<LocationMenu>,
    /// The generation of the last listing for the menu.
    menu_listings: u64,
    /// The tab menu of `t /`, over the panels and under the dialogs.
    tab_menu: Option<TabMenu>,
    /// Tab completion in the dialog in front, or on the command line.
    completion: Option<Completing>,
    /// The generation of the last listing for completion.
    completions: u64,
    /// The directories of `$PATH`, whose commands the command line completes.
    command_dirs: Vec<PathBuf>,
    /// The zoxide window of `g z`, over the panels and under the dialogs.
    jump: Option<JumpMenu>,
    /// The generation of the last query for the zoxide window.
    jump_queries: u64,
    /// How many rows the windows whose rows come later had the last time, for the skeleton of
    /// the next, so that their boxes do not grow when the rows come. Not kept past a run.
    sizes: Sizes,
    /// The pull-down menu of F9, over the panels and under the windows and dialogs.
    pulldown: Option<PullDown>,
    /// The command of the pull-down menu that ran last, for Shift+F9 to open the menu on it.
    pulldown_last: Option<Action>,
    /// The Configuration dialog, over the panels and the menus, under the other windows and
    /// the dialogs.
    configuration: Option<Configuration>,
    /// The saved workspaces, as `workspaces.toml` held them last.
    workspaces: Workspaces,
    /// The workspace restored or saved last, which the dialog of t W offers.
    workspace: Option<String>,
    /// The window of the saved workspaces, over the panels and under the dialogs.
    workspaces_window: Option<WorkspacesWindow>,
    /// The home directory, the first row of the location menu.
    home: PathBuf,
    /// The hosts and volumes used last, as `recent.toml` holds them with those used since.
    recent: Recent,
    /// `recent` as `recent.toml` holds it, or will once it is written.
    recent_written: Recent,
    /// The volumes as read last, which tell which one a panel arrives on.
    volumes: Vec<Volume>,
    keymap: Keymap,
    /// The key hints, over everything at the bottom of the panels, as the event loop's key
    /// state has them; for a moment, those whose keys Ctrl+k lists.
    hints: Option<Hints>,
    /// The list of the key hints, after Ctrl+k: over everything, the dialogs too.
    key_hints: Option<KeyHintsWindow>,
    /// What the pending command has typed so far, as the event loop's key state has it, for
    /// vim's `showcmd`.
    showcmd: String,
    /// The Alt indicator after Ctrl+/, including while a field takes the line of the mode.
    alt: Option<String>,
    /// The count, the register, and the character that came with the key being handled.
    extra: Extra,
    /// What yanks and deletes keep, which every text field and the command line share.
    registers: Registers,
    /// Where the last render drew what the mouse can press.
    spots: Spots,
    /// Where the last render leaves the cursor if it hides it: after the mode, or the message
    /// in its place, as the line above the F-key bar shows them.
    park: Position,
    /// What was in front after the last click, if that click left it there: a double click
    /// counts only then.
    clicked: Option<Front>,
    /// The thumb of a scroll bar that the left button holds: what its bar scrolls, and by
    /// which of its rows.
    grab: Option<(Scrolled, u16)>,
    /// What frames keep from one to the next: the windows, and what the panels drew.
    frames: render::Frames,
    quit: bool,
    redraw: bool,
}

/// What the mouse can press, where the last render drew it.
#[derive(Debug, Default)]
struct Spots {
    /// The slots of the F-key bar, F1 first.
    fkeys: Vec<Rect>,
    /// The panel on each side with the line of its tabs, if it has one; none while the viewer
    /// shows.
    sides: Vec<(Side, Rect)>,
    /// The tabs shown, by side and index.
    tabs: Vec<(Side, usize, Rect)>,
    /// The titles of the menu bar that `ui.menu_bar` keeps.
    menu_bar: Vec<Rect>,
    /// The corner that says how many jobs run in the background, if it shows.
    jobs: Option<Rect>,
    /// The comparison whose Copy locally button showed on the last frame, before window animations.
    diff_copy: Option<u64>,
    /// The glyphs at the end of quick search, while it shows.
    search: Option<GlyphSpots>,
}

/// What a scroll bar scrolls.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Scrolled {
    Help,
    Configuration,
    Viewer,
    Panel(Side),
    Menu,
    TabMenu,
    Jump,
    Workspaces,
    History,
    Find,
    KeyHints,
    PullDown,
    /// The list of completions.
    Choices,
    /// The open list of a combo box in what is in front.
    ComboBox,
    JobsList,
    /// The window of a checksum job's results.
    Results,
    CommandLine,
    /// The message of the dialog in front.
    Dialog,
}

/// What is in front, and takes the mouse.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Front {
    KeyHints,
    /// The dialog in front, by its id.
    Dialog(u64),
    Menu,
    TabMenu,
    Jump,
    Workspaces,
    History,
    Find,
    Results(usize),
    Job,
    JobsList,
    Help,
    Configuration,
    PullDown,
    /// The window of the part the viewer reads.
    Reading,
    Viewer,
    CommandLine,
    Panels,
}

impl App {
    /// Both panels on the local directory `start`, and the listings to request for them. The
    /// location menu opens `home`, which `~` in dialogs stands for too.
    pub(crate) fn new(start: &Path, home: &Path, config: &Config) -> (Self, Vec<Effect>) {
        let (ui, transfer) = (&config.ui, &config.transfer);
        let (left, left_request) = start_panel(start, home, ui);
        let (right, right_request) = start_panel(start, home, ui);
        let [left_id, right_id] =
            [(Side::Left, 1), (Side::Right, 2)].map(|(side, tab)| PanelId { side, tab });
        let mut app = Self {
            left: Tabs::new(Tab::new(left_id, left)),
            right: Tabs::new(Tab::new(right_id, right)),
            last_tab: 2,
            active: Side::Left,
            returns: None,
            swapped: false,
            whole: Whole::Cut,
            last_search: None,
            hosts: HashMap::new(),
            connections: 0,
            config: config.clone(),
            decor: Decor::new(ui.icons),
            // `ui.theme` was checked when the config was loaded.
            theme: theme_of(ui, ColorDepth::TrueColor),
            color_depth: ColorDepth::TrueColor,
            epoch: Wait::default(),
            failed: HashMap::new(),
            ssh_g: SshG::default(),
            machine: Machine::default(),
            host_settings: Arc::default(),
            last_dirs: HashMap::new(),
            dialogs: VecDeque::new(),
            pattern_options: PatternOptions::default(),
            searches: search::Memory::default(),
            find_flags: None,
            copy_choices: CopyChoices {
                preserve: true,
                atomic: transfer.atomic_upload,
            },
            algorithm: Algorithm::Sha256,
            results: VecDeque::new(),
            clipboard: None,
            saving: HashMap::new(),
            tz: TimeZone::UTC,
            jobs: Vec::new(),
            links: HashMap::new(),
            pending: Vec::new(),
            viewing: None,
            edits: Edits::default(),
            diffing: None,
            diff_copies: HashSet::new(),
            handovers: VecDeque::new(),
            command_line: None,
            history: Vec::new(),
            history_window: None,
            find: None,
            finds: 0,
            message: None,
            work_dir: None,
            watched: Vec::new(),
            unwatched: HashSet::new(),
            runtime_dir: std::env::temp_dir(),
            last_job: 0,
            parallel_jobs: transfer.parallel_jobs.get(),
            jobs_list: None,
            help: None,
            help_spot: Spot::default(),
            about: About::new(Build::current()),
            menu: None,
            menu_listings: 0,
            tab_menu: None,
            completion: None,
            completions: 0,
            command_dirs: Vec::new(),
            jump: None,
            jump_queries: 0,
            sizes: Sizes::default(),
            pulldown: None,
            pulldown_last: None,
            configuration: None,
            workspaces: Workspaces::default(),
            workspace: None,
            workspaces_window: None,
            home: home.to_path_buf(),
            recent: Recent::default(),
            recent_written: Recent::default(),
            volumes: Vec::new(),
            keymap: Keymap::default(),
            hints: None,
            key_hints: None,
            showcmd: String::new(),
            alt: None,
            extra: Extra::default(),
            registers: Registers::default(),
            spots: Spots::default(),
            park: Position::ORIGIN,
            clicked: None,
            grab: None,
            frames: render::Frames::default(),
            quit: false,
            redraw: false,
        };
        let mut effects = app.route(left_id, left_request);
        effects.extend(app.route(right_id, right_request));
        (app, effects)
    }

    /// Whether the user asked to quit.
    pub(crate) fn quits(&self) -> bool {
        self.quit
    }

    /// Whether the whole screen must be drawn again; resets the request.
    pub(crate) fn take_redraw(&mut self) -> bool {
        std::mem::take(&mut self.redraw)
    }

    /// Text to put on the clipboard now; resets the request.
    pub(crate) fn take_clipboard(&mut self) -> Option<String> {
        self.clipboard.take()
    }

    /// Puts copies of remote files for the editor in `dir`, which is private.
    pub(crate) fn set_runtime_dir(&mut self, dir: PathBuf) {
        self.runtime_dir = dir;
    }

    /// The next program to take the terminal, with the panels hidden.
    pub(crate) fn take_handover(&mut self) -> Option<Handover> {
        // Hold queued programs, but let the user review one copy while another awaits Connect.
        let explicit = match self.handovers.front()? {
            Handover::UserScreen => true,
            Handover::Edit { .. } => self.edits.ready.front().is_some_and(|edit| edit.reviewing),
            Handover::Run(_) => false,
        };
        if !explicit && self.edit_holds_terminal() {
            return None;
        }
        let handover = self.handovers.pop_front()?;
        if let Handover::Edit { file, copy, .. } = &handover
            && (*copy || self.edits.kept.contains(file))
        {
            // F10 during inspection could have asked with Yes selected, before this edit.
            self.dismiss_quit();
        }
        self.frames.stage.settle();
        Some(handover)
    }

    /// Debug builds only: windows take as long to grow or shrink as `debug` says, and show their
    /// sizes if it says so.
    #[cfg(debug_assertions)]
    pub(crate) fn debug_windows(&mut self, debug: &super::DebugOptions) {
        if let Some(whole) = debug.slow_windows {
            self.frames.stage.slow(whole);
        }
        self.frames.stage.show_sizes(debug.show_sizes);
    }

    /// Whether the next frame is drawn for time `alone`, as nothing but time went by since the
    /// last one, for a spinner or a window that grows: then what does not move with time shows
    /// as the last frame drew it, and windows stay where they were found.
    pub(crate) fn frame_for_time(&mut self, alone: bool) {
        self.frames.for_time = alone;
    }

    /// When the next frame of a window growing or shrinking is due, if one is.
    pub(crate) fn frame_due(&self) -> Option<Instant> {
        self.frames.stage.due()
    }

    /// Takes pasted text: the command line gets all of it, line breaks included, and runs
    /// nothing; a text field gets it but its control characters, as one change in any mode;
    /// either filters a list of completions as an edit does; quick search, the filter of a list
    /// or of what the search of a tree found, and the search of the help get its characters, a
    /// list, the search of a tree off its fields, or the help in Normal mode typing in its filter
    /// first; panels and menus whose keys are commands take none of it.
    pub(crate) fn paste(&mut self, text: &str) -> Vec<Effect> {
        let typed = || text.chars().filter(|c| !c.is_control());
        match self.place() {
            (_, Context::CommandLine | Context::CommandCompletion) => {
                let filtering = self.take_completion(Completes::CommandLine);
                if let Some(line) = &mut self.command_line {
                    line.paste(text, &mut self.registers);
                }
                if let Some((old, text)) = filtering {
                    if self
                        .command_line
                        .as_ref()
                        .is_some_and(|line| line.text() == text)
                    {
                        self.completion = Some(old);
                    } else {
                        return self.complete_command(Pick::None, Some(old));
                    }
                }
            }
            (_, Context::Rename) => {
                let mut registers = std::mem::take(&mut self.registers);
                if let Some(field) = self.panel_mut(self.active).rename_field() {
                    field.paste(text, &mut registers);
                }
                self.registers = registers;
            }
            (_, Context::DialogInput | Context::PathInput | Context::Completion) => {
                let filtering = self.take_completion(Completes::Field);
                match (self.dialogs.front_mut(), &mut self.configuration) {
                    (Some(open), _) => open.dialog.paste(text, &mut self.registers),
                    (None, Some(configuration)) => configuration.paste(text, &mut self.registers),
                    (None, None) => {}
                }
                if let Some((old, text)) = filtering {
                    if self
                        .dialogs
                        .front()
                        .is_some_and(|open| open.dialog.text() == text)
                    {
                        self.completion = Some(old);
                    } else {
                        return self.complete(Pick::None, Some(old));
                    }
                }
            }
            (_, Context::QuickSearch) => {
                return typed()
                    .flat_map(|c| self.handle(Resolved::Insert(c)))
                    .collect();
            }
            (_, Context::FindInput) => {
                // One search for all of it.
                if let Some(window) = &mut self.find
                    && window.paste(text, &mut self.registers) == FindEvent::Search
                {
                    return self.search_tree(self.find_delay());
                }
            }
            (
                mode,
                Context::LocationMenu
                | Context::TabMenu
                | Context::Jump
                | Context::Workspaces
                | Context::CommandHistory
                | Context::KeyHints
                | Context::Checksums
                | Context::Help
                | Context::Find,
            ) => {
                let mut effects = Vec::new();
                if mode == Mode::Normal {
                    effects.extend(self.handle(Resolved::Action(Action::QuickSearch)));
                }
                effects.extend(typed().flat_map(|c| self.handle(Resolved::Insert(c))));
                return effects;
            }
            _ => {}
        }
        Vec::new()
    }

    /// The directory of the active panel if it is local and new since the last call: the
    /// working directory of the process follows it. A remote panel leaves the working
    /// directory where it was.
    pub(crate) fn take_work_dir(&mut self) -> Option<PathBuf> {
        let Location::Local(dir) = self.panel(self.active).location() else {
            return None;
        };
        if self.work_dir.as_ref() == Some(dir) {
            return None;
        }
        self.work_dir = Some(dir.clone());
        self.work_dir.clone()
    }

    /// Tells `about` on the About page of the help.
    pub(crate) fn set_about(&mut self, about: About) {
        self.about = about;
    }

    /// Tells what `tool` is, and where, on the About page of the help, open or not.
    pub(crate) fn detected(&mut self, tool: Tool, program: Program) {
        self.about.report.set(tool, program);
        self.refresh_help();
    }

    /// Tells the open help what its About page shows now, where it is, its search too.
    fn refresh_help(&mut self) {
        if let Some(help) = &mut self.help {
            help.set_about(&self.about);
        }
    }

    /// Uses `hosts`, the settings from `hosts.toml`.
    pub(crate) fn set_hosts(&mut self, hosts: Arc<Hosts>) {
        self.host_settings = hosts;
    }

    /// Completes the first word on the command line from the commands in `dirs`, the
    /// directories of `$PATH`.
    pub(crate) fn set_command_dirs(&mut self, dirs: Vec<PathBuf>) {
        self.command_dirs = dirs;
    }

    /// Draws in the colors that the terminal can show, `depth`.
    pub(crate) fn set_color_depth(&mut self, depth: ColorDepth) {
        self.color_depth = depth;
        self.theme = theme_of(&self.config.ui, depth);
    }

    /// Shows who runs Noon Commander where, `machine`, on the line of the mode and in the
    /// prompt.
    pub(crate) fn set_machine(&mut self, machine: Machine) {
        self.machine = machine;
    }

    /// Shows times in `tz`.
    pub(crate) fn set_time_zone(&mut self, tz: TimeZone) {
        self.tz = tz;
    }

    /// Reads keys as a terminal that sends them as `keyboard` says.
    pub(crate) fn set_keyboard(&mut self, keyboard: Keyboard) {
        self.keymap = Keymap::new(keyboard);
    }

    /// What turns keys into actions.
    pub(crate) fn keymap(&self) -> &Keymap {
        &self.keymap
    }

    /// How long after a key that starts longer sequences the keys that can follow it show:
    /// `ui.which_key_delay_ms`; `None` while `ui.which_key` is off.
    pub(crate) fn hints_delay(&self) -> Option<Duration> {
        let ui = &self.config.ui;
        ui.which_key
            .then(|| Duration::from_millis(u64::from(ui.which_key_delay_ms)))
    }

    /// Shows the key hints that `keys` has, if any, and what its pending command has typed,
    /// from the next render.
    pub(crate) fn set_hints(&mut self, keys: &KeyState) {
        let place = self.key_place();
        self.hints = self.keymap.hints_of(keys, place);
        // Keys typed where the keys no longer go, as under a dialog that opened, are forgotten
        // at the next key.
        let here = keys.place() == Some(place);
        self.showcmd = if here { keys.showcmd() } else { String::new() };
        self.alt = (here && keys.alt_pending()).then(|| fl!("mode-alt"));
    }

    /// Whether the mouse is on: `ui.mouse`.
    pub(crate) fn mouse(&self) -> bool {
        self.config.ui.mouse
    }

    /// The help screen, for the keymap and the settings, where it was when it closed last.
    fn help_screen(&self) -> Help {
        Help::new(&self.keymap, &self.about)
            .at(self.help_spot)
            .with_input(self.search_opens(search::Slot::Help))
    }

    fn ask_quit(&mut self) -> Vec<Effect> {
        let mut copies = self.edits.kept.clone();
        copies.extend(self.waiting_edits().map(|(_, copy)| copy.clone()));
        let (dialog, effects) = if copies.is_empty() {
            (Self::quit_question(self.jobs.len(), 0), Vec::new())
        } else {
            let dialog = Dialog::notice(&fl!("quit-title"), &fl!("quit-checking-edits"));
            let check = Effect::CheckEdits {
                id: dialog.id(),
                paths: copies.iter().cloned().collect(),
            };
            (dialog, vec![check])
        };
        self.dialogs.push_back(Open {
            dialog,
            purpose: Purpose::Quit {
                copies: (!copies.is_empty()).then_some(copies),
            },
        });
        effects
    }

    fn dismiss_quit(&mut self) -> bool {
        let before = self.dialogs.len();
        self.dialogs
            .retain(|o| !matches!(o.purpose, Purpose::Quit { .. }));
        self.dialogs.len() != before
    }

    /// Esc, a new copy or a resumed upload can retire this question before the check finishes.
    pub(crate) fn edits_checked(&mut self, id: u64, missing: Vec<PathBuf>) {
        let Some(Open {
            dialog,
            purpose: Purpose::Quit {
                copies: Some(copies),
            },
        }) = self.dialogs.iter_mut().find(|open| open.dialog.id() == id)
        else {
            return;
        };
        for path in missing {
            copies.remove(&path);
            self.edits.kept.remove(&path);
        }
        dialog.replace_notice(Self::quit_question(self.jobs.len(), copies.len()));
    }

    /// No is the default with running jobs or edits left in temporary files.
    fn quit_question(jobs: usize, edits: usize) -> Dialog {
        let mut message = if jobs == 0 {
            fl!("quit-ask")
        } else {
            fl!("quit-jobs", count = jobs)
        };
        let mut buttons = vec![Button::Yes];
        if edits > 0 {
            let warning = fl!("quit-edits", count = edits);
            message = [warning, message].join("\n\n");
            buttons.push(Button::ShowInTab(edits));
        }
        let default = if jobs > 0 || edits > 0 {
            buttons.len()
        } else {
            0
        };
        buttons.push(Button::No);
        Dialog::question(
            &fl!("quit-title"),
            &message,
            buttons,
            default,
            Tone::Warning,
        )
    }

    fn tabs(&self, side: Side) -> &Tabs {
        match side {
            Side::Left => &self.left,
            Side::Right => &self.right,
        }
    }

    fn tabs_mut(&mut self, side: Side) -> &mut Tabs {
        match side {
            Side::Left => &mut self.left,
            Side::Right => &mut self.right,
        }
    }

    /// The panel of the tab that shows on `side`.
    fn panel(&self, side: Side) -> &Panel {
        &self.tabs(side).active().panel
    }

    fn panel_mut(&mut self, side: Side) -> &mut Panel {
        &mut self.tabs_mut(side).active_mut().panel
    }

    /// The panel that shows on `side`.
    fn shown(&self, side: Side) -> PanelId {
        self.tabs(side).active().id
    }

    fn is_shown(&self, id: PanelId) -> bool {
        self.shown(id.side) == id
    }

    fn tab_mut(&mut self, id: PanelId) -> Option<&mut Tab> {
        self.tabs_mut(id.side).get_mut(id.tab)
    }

    /// The panel `id`, unless its tab was closed.
    fn panel_of(&self, id: PanelId) -> Option<&Panel> {
        self.tabs(id.side).get(id.tab).map(|tab| &tab.panel)
    }

    fn panel_of_mut(&mut self, id: PanelId) -> Option<&mut Panel> {
        self.tab_mut(id).map(|tab| &mut tab.panel)
    }

    /// Every panel, shown or not.
    fn panel_ids(&self) -> Vec<PanelId> {
        Side::BOTH
            .iter()
            .flat_map(|&side| self.tabs(side).iter().map(|tab| tab.id))
            .collect()
    }

    fn panels_mut(&mut self) -> impl Iterator<Item = &mut Panel> {
        self.left
            .iter_mut()
            .chain(self.right.iter_mut())
            .map(|tab| &mut tab.panel)
    }
}

/// Draws a callout under the title and returns its height, leaving a row for text if possible.
fn draw_viewer_notice(
    frame: &mut Frame<'_>,
    area: Rect,
    kind: Callout,
    text: &str,
    theme: &Theme,
) -> u16 {
    if area.height < 2 || area.width < 2 {
        return 0;
    }
    let callout = kind.wrap(text, usize::from(area.width - 2));
    let height = callout.height().min((area.height - 2).max(1));
    let rows = Rect::new(area.x, area.y + 1, area.width, height);
    frame.buffer_mut().set_style(rows, theme.dialog);
    let inner = rows.inner(Margin::new(1, 0));
    let styles = (theme.dialog, theme.truncated_dialog);
    callout.draw(frame, inner, styles, theme);
    height
}

/// The colors and glyphs of the viewer in `theme`, with room for a notice under its title.
fn viewer_styles(theme: &Theme, notice_rows: u16) -> ViewerStyles {
    ViewerStyles {
        header: theme.cursor,
        header_mark: theme.truncated_cursor,
        notice_rows,
        text: theme.panel,
        bar: theme.glyphs.scroll_bar,
        line: glyphs::LINE,
        divider: theme.diff.band,
        branch: glyphs::BRANCH,
        vertical: glyphs::COLUMN,
        heavy_vertical: glyphs::HEAVY_COLUMN,
        guide: theme.diff.hunk,
        mark: theme.truncated,
        marks: theme.glyphs.marks,
        hidden: theme.glyphs.hidden,
        hidden_style: theme.hidden,
    }
}

/// What the viewer does for `action`, if anything.
fn viewer_command(action: Action) -> Option<ViewerCommand> {
    if let Some(motion) = action.motion() {
        return Some(ViewerCommand::Scroll(motion));
    }
    Some(match action {
        Action::Left => ViewerCommand::Left,
        Action::Right => ViewerCommand::Right,
        // A count repeats them, as it does `h` and `l`.
        Action::ScrollLeft => ViewerCommand::ScrollLeft(1),
        Action::ScrollRight => ViewerCommand::ScrollRight(1),
        Action::ScrollHalfLeft => ViewerCommand::HalfLeft(1),
        Action::ScrollHalfRight => ViewerCommand::HalfRight(1),
        Action::ScrollStart => ViewerCommand::ScrollStart,
        Action::ScrollEnd => ViewerCommand::ScrollEnd,
        Action::ToggleWrap => ViewerCommand::ToggleWrap,
        _ => return None,
    })
}

/// A panel on the local directory `start`, sorted and showing hidden files as `ui` says, and the
/// request for its first listing; `~` in dialogs stands for `home`.
fn start_panel(start: &Path, home: &Path, ui: &UiConfig) -> (Panel, ListRequest) {
    let start = Location::Local(start.to_path_buf());
    let (mut panel, request) = Panel::new(start, home.to_path_buf(), ui.show_hidden);
    panel.set_natural_sort(ui.natural_sort);
    (panel, request)
}

/// The theme that `ui` picks, in the colors of `depth`, with its frames and the glyphs of its
/// scroll bars. `ui.theme` was checked when the config was loaded, and the dialog offers only
/// the built-in themes.
fn theme_of(ui: &UiConfig, depth: ColorDepth) -> Theme {
    Theme::by_name(&ui.theme, depth)
        .unwrap_or_else(Theme::mc_classic)
        .with_borders(ui.borders)
        .with_glyphs(Glyphs::of(ui.icons))
}

/// Whether `text` can be the name of an entry in a directory, which a rename gives: not `.` or
/// `..`, and without a slash or a NUL. Empty text is a name nothing has.
fn names_an_entry(text: &str) -> bool {
    text != "." && text != ".." && !text.contains(['/', '\0'])
}

/// What files of checksums of `algorithm` end in, as `sha256sum` and `b3sum` users name them.
fn extension(algorithm: Algorithm) -> &'static str {
    match algorithm {
        Algorithm::Sha256 => "sha256",
        Algorithm::Sha512 => "sha512",
        Algorithm::Sha1 => "sha1",
        Algorithm::Md5 => "md5",
        Algorithm::Blake3 => "b3",
    }
}

/// `bytes` in lowercase hex.
fn hex(bytes: &[u8]) -> String {
    use std::fmt::Write as _;

    bytes.iter().fold(String::new(), |mut text, byte| {
        let _ = write!(text, "{byte:02x}");
        text
    })
}

/// An expected checksum as typed or pasted, in lowercase hex, with the algorithm it is for:
/// `chosen` if its length fits, else the one whose length it has. Only the first word counts,
/// so a line that `sha256sum` printed works too. `None` if it is not hex of a known length.
fn parse_expected(text: &str, chosen: Algorithm) -> Option<(String, Algorithm)> {
    let word = text.split_whitespace().next()?.to_ascii_lowercase();
    if !word.bytes().all(|byte| byte.is_ascii_hexdigit()) {
        return None;
    }
    let length = word.len();
    let algorithm = if chosen.digest_len() * 2 == length {
        chosen
    } else {
        *Algorithm::ALL
            .iter()
            .find(|algorithm| algorithm.digest_len() * 2 == length)?
    };
    Some((word, algorithm))
}

/// The name of a file of the checksums of `results`: `name.sha256` for one file, `SHA256SUMS`
/// for several, with the extension of the algorithm.
fn sums_name(results: &Results) -> String {
    match results.lines.as_slice() {
        [(name, _)] => {
            let name = String::from_utf8_lossy(name).into_owned();
            format!("{name}.{}", extension(results.algorithm))
        }
        _ => format!("{}SUMS", extension(results.algorithm).to_uppercase()),
    }
}

/// The lines of a file of checksums, as `sha256sum` writes them: the checksum, two spaces, and
/// the name. A name with a backslash or a line break is escaped, and its line starts with a
/// backslash, as GNU coreutils does. Skipped files are left out.
fn sums_file(lines: &[(Vec<u8>, Option<String>)]) -> Vec<u8> {
    let mut text = Vec::new();
    for (name, hex) in lines {
        let Some(hex) = hex else { continue };
        let escape = name
            .iter()
            .any(|byte| matches!(byte, b'\\' | b'\n' | b'\r'));
        if escape {
            text.push(b'\\');
        }
        text.extend_from_slice(hex.as_bytes());
        text.extend_from_slice(b"  ");
        for &byte in name {
            match byte {
                b'\\' => text.extend_from_slice(b"\\\\"),
                b'\n' => text.extend_from_slice(b"\\n"),
                b'\r' => text.extend_from_slice(b"\\r"),
                byte => text.push(byte),
            }
        }
        text.push(b'\n');
    }
    text
}

/// Whether `inner` is `outer` or in it, on the same file system.
fn within(outer: &Location, inner: &Location) -> bool {
    below(outer, inner).is_some()
}

/// The names that lead from `outer` down to `inner`, if `inner` is `outer` or in it, on the
/// same file system.
fn below(outer: &Location, inner: &Location) -> Option<Vec<Vec<u8>>> {
    match (outer, inner) {
        (Location::Local(outer), Location::Local(inner)) => {
            let rest = inner.strip_prefix(outer).ok()?;
            Some(rest.iter().map(|name| name.as_bytes().to_vec()).collect())
        }
        (
            Location::Remote {
                host: outer_host,
                path: outer,
            },
            Location::Remote {
                host: inner_host,
                path: inner,
            },
        ) if outer_host == inner_host && remote_within(outer, inner) => {
            Some(remote_names(inner).split_off(remote_names(outer).len()))
        }
        _ => None,
    }
}

/// Whether the remote path `inner` is `outer` or in it, by their components.
fn remote_within(outer: &RemotePath, inner: &RemotePath) -> bool {
    let absolute = |path: &RemotePath| path.as_bytes().starts_with(b"/");
    absolute(outer) == absolute(inner) && remote_names(inner).starts_with(&remote_names(outer))
}

/// The components of a remote path.
fn remote_names(path: &RemotePath) -> Vec<Vec<u8>> {
    path.as_bytes()
        .split(|&byte| byte == b'/')
        .filter(|part| !part.is_empty())
        .map(<[u8]>::to_vec)
        .collect()
}

/// The last component of a local or remote path.
pub(crate) fn file_name(location: &Location) -> Option<Vec<u8>> {
    match location {
        Location::Local(path) => path.file_name().map(|name| name.as_bytes().to_vec()),
        Location::Remote { path, .. } => path.file_name().map(<[u8]>::to_vec),
    }
}

/// Whether `panel` waits for a listing on `host`.
fn waits_for(panel: &Panel, host: &str) -> bool {
    panel.pending_request().is_some_and(
        |request| matches!(&request.location, Location::Remote { host: wanted, .. } if wanted == host),
    )
}

/// `location` as Go to directory reads it: a host's home directory as `host:`.
fn cd_text(location: &Location) -> String {
    match location {
        Location::Remote { host, path } if path.as_bytes().is_empty() => {
            format!("{}:", cells::sanitize(host.as_bytes()))
        }
        _ => location_text(location),
    }
}

/// How many of `entries` are files and how many directories, counted as the panel's frame
/// counts them: a symlink to a directory is a directory.
fn files_and_dirs(entries: &[&DirEntry]) -> (usize, usize) {
    let dirs = entries.iter().filter(|entry| entry.is_dir_like()).count();
    (entries.len() - dirs, dirs)
}

/// The label of an action in the F-key bar; one that switches something has one for each way,
/// which says what it does while what it switches is `on` or not.
fn fkey_label(action: Action, on: bool) -> Option<String> {
    match action {
        Action::Help => Some(fl!("fkey-help")),
        Action::Quit => Some(fl!("fkey-quit")),
        Action::Cancel => Some(fl!("fkey-cancel")),
        Action::Disconnect => Some(fl!("fkey-disconnect")),
        Action::EditHost => Some(fl!("fkey-edit-host")),
        Action::Mkdir => Some(fl!("fkey-mkdir")),
        Action::Delete => Some(fl!("fkey-delete")),
        Action::View => Some(fl!("fkey-view")),
        Action::Edit => Some(fl!("fkey-edit")),
        Action::ToggleWrap if on => Some(fl!("fkey-unwrap")),
        Action::ToggleWrap => Some(fl!("fkey-wrap")),
        Action::ToggleRaw if on => Some(fl!("fkey-parsed")),
        Action::ToggleRaw => Some(fl!("fkey-raw")),
        Action::ToggleSplit if on => Some(fl!("fkey-unsplit")),
        Action::ToggleSplit => Some(fl!("fkey-split")),
        Action::Copy => Some(fl!("fkey-copy")),
        Action::Move => Some(fl!("fkey-move")),
        Action::PullDown => Some(fl!("fkey-pulldown")),
        Action::CloseTab => Some(fl!("fkey-close-tab")),
        _ => None,
    }
}
