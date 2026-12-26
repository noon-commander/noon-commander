//! Background work for the app: listings, new directories, jobs, and one task per connected
//! host that owns its ssh session and SFTP channel.

use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet, VecDeque};
use std::ffi::OsStr;
use std::io::{self, Write as _};
use std::os::unix::ffi::{OsStrExt as _, OsStringExt as _};
use std::os::unix::fs::PermissionsExt as _;
use std::path::PathBuf;
use std::pin::pin;
use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, Instant};

use futures_util::future::{BoxFuture, FutureExt as _, join_all};
use futures_util::stream::{FuturesUnordered, StreamExt as _};
use jiff::tz::TimeZone;
use noc_config::{Config, HistoryEntry, HostConfig, Hosts, Recent, Run, Workspaces};
use noc_diff::{CopyNames, DiffShown, Layout};
use noc_locale::Formats;
use noc_ops::{Algorithm, ChmodTarget, Conflict, Outcome, Resolution, Step, Sum};
use noc_ssh::SshError;
use noc_ssh::askpass::AskpassServer;
use noc_tools::ToolError;
use noc_tools::diff::{Compared, DIFF, Diff};
use noc_tools::opener::Opener;
use noc_tools::zoxide::Scored;
use noc_vfs::{
    DirEntry, FileKind, FileReader as _, LateAnswer, LocalFs, Location, Metadata, RemotePath,
    Space, Vfs, VfsError, VfsPath as _,
};
use noc_viewer::{Part, Progress, Stamp, Want, read_part};
use tokio::sync::{mpsc, oneshot, watch};
use tokio::task::{AbortHandle, JoinSet};
use tokio_util::sync::CancellationToken;
use tracing::Instrument as _;

use super::app::{
    CopyRequest, DiffRequest, Effect, FindRequest, HistoryChange, LinkRequest, PollRequest,
    ReadRequest, RecentChange, Sniffed, WorkspaceChange, file_name,
};
use super::cells;
use super::describe::{self, Reason};
use super::dialog::Ask;
use super::find::{FindQuery, FindSummary, Finding};
use super::machine::{Account, Identity, Names};
use super::panel::{ListError, ListRequest, Listed, Listing, location_text};
use super::places::{self, Places};
use super::progress::{Counts, Found};
use super::tabs::PanelId;
use crate::about::{self, Program, Tool};
use crate::context::Context;
use crate::i18n::fl;

mod batching;
mod copies;
mod diffing;
mod host;
mod jobs;
mod saving;
mod searching;
mod watching;

#[cfg(test)]
mod tests;

use batching::forward;
pub(super) use copies::EditHandle;
use copies::{Copies, CopyDir, remove_copies};
pub(crate) use diffing::{TreeEvent, TreeProgress, TreeStage};
pub(crate) use host::{HostHandle, HostLink, HostRequest, Relink};
use host::{HostTask, Rejoin, prepare_ssh, resolve_address, share};
use jobs::{Controls, CopyJob, rename, retarget, run_checksum, run_delete, run_link, write_file};
use saving::{change_history, change_recent, change_workspaces, save_configs, save_hosts};
use searching::{Batches, FIND_REPORTS, Named, Searched, remote_spawn};
pub(crate) use watching::{Wanted, Watched};

/// How long quitting waits for the jobs to clean up, the files to be saved, and the renames to
/// end, and then for the connections to shut down and the changes of the state files to be made.
const SHUTDOWN_TIMEOUT: Duration = Duration::from_secs(5);
/// How long a wait of quitting goes before it says what it waits for, so that one that ends at
/// once says nothing.
const SAY_WAITING: Duration = Duration::from_secs(1);
/// How long the cursor of the location menu rests on a host before `ssh -G` runs for it, so
/// that moving over hosts runs it for none of them.
const RESOLVE_DELAY: Duration = Duration::from_millis(150);
/// How long the viewer waits before it looks at a file it follows again: a second, as
/// `tail -f` sleeps between its reads.
const POLL_DELAY: Duration = Duration::from_secs(1);
/// How long a local listing waits for the names of the owners of its entries, as the space of a
/// volume, so that a directory service that does not answer does not hold it up.
const NAMES_TIMEOUT: Duration = places::VOLUME_TIMEOUT;
/// A finished piece of background work.
#[derive(Debug)]
pub(crate) enum Done {
    Listed {
        panel: PanelId,
        generation: u64,
        result: Result<Listed, ListError>,
    },
    /// The volumes and hosts of [`Effect::ListPlaces`], for the location menu.
    Places {
        generation: u64,
        result: Result<Places, String>,
    },
    /// The volume at `mount_point` answered after [`Done::Places`] listed it without its
    /// answer: as it is now, not one to show, or failed.
    VolumeAnswered {
        mount_point: PathBuf,
        answer: LateAnswer,
    },
    /// A report from the job `id` of [`Effect::Delete`] or [`Effect::Copy`].
    Job { id: u64, event: JobEvent },
    /// The part of the file of [`Effect::Read`], `None` if stopped before the first byte.
    Read {
        id: u64,
        result: Result<Option<Part>, Reason>,
    },
    /// How far [`Effect::Read`] is with its part.
    ReadProgress { id: u64, progress: Progress },
    /// How the file of [`Effect::Poll`] is now, or why that could not be read.
    Polled {
        id: u64,
        result: Result<Stamp, Reason>,
    },
    /// The entries of the directory of [`Effect::ListSiblings`], or why not.
    Siblings {
        id: u64,
        result: Result<Vec<DirEntry>, Reason>,
    },
    /// What the start and the size of the file of [`Effect::Sniff`] tell, or why they could
    /// not be read.
    Sniffed {
        id: u64,
        result: Result<Sniffed, Reason>,
    },
    /// The directory of [`Effect::CreateDir`] was made, or why not.
    Created {
        panel: PanelId,
        location: Location,
        result: Result<(), Unmade>,
    },
    /// The host of [`Effect::Connect`] is connected; its listings go through `handle`.
    Connected {
        host: String,
        connection: u64,
        handle: HostHandle,
    },
    /// Who the connection `connection` to `host` runs as there, as `id` told it; `None` where it
    /// did not.
    Identified {
        host: String,
        connection: u64,
        identity: Option<Identity>,
    },
    /// The home directory of the connection `connection` to `host`, as its SFTP server told it;
    /// `None` where it did not.
    Home {
        host: String,
        connection: u64,
        home: Option<RemotePath>,
    },
    /// ssh asks something.
    Ask(Ask),
    /// ssh tells something that needs no answer, until [`Done::PromptClosed`].
    Notice {
        id: u64,
        context: String,
        message: String,
    },
    /// ssh no longer waits for the prompt or notice `id`.
    PromptClosed { id: u64 },
    /// `ssh -G` gave the address, the user, and the `ProxyJump`, if any, of a host that
    /// [`Effect::Connect`] connects to, or of [`Effect::Resolve`].
    Resolved {
        host: String,
        address: String,
        user: String,
        jump: Option<String>,
    },
    /// `ssh -G` runs for the host of [`Effect::Resolve`], after its wait.
    Resolving { host: String },
    /// `ssh -G` failed for a host; why is in the log.
    NotResolved { host: String },
    /// The SFTP server of the connection `connection` to `host` has kept requests waiting
    /// without a byte since `since`, for a few seconds now: the jobs on it say so, with the
    /// time, until [`Done::Heard`] (ADR 0099).
    Quiet {
        host: String,
        connection: u64,
        since: Instant,
    },
    /// The silence of [`Done::Quiet`] has lasted `seconds`, a whole number of
    /// `ssh.sftp_timeout_secs`: Connection asks whether to wait, until [`Done::Heard`].
    Silent {
        host: String,
        connection: u64,
        seconds: u64,
    },
    /// The SFTP server of [`Done::Quiet`] has sent something again.
    Heard { host: String, connection: u64 },
    /// The attempt or connection of [`Effect::Connect`] ended; `reason` is `None` if it was
    /// asked to stop.
    Closed {
        host: String,
        connection: u64,
        reason: Option<String>,
    },
    /// The entry of [`Effect::Rename`] is renamed, or why not.
    Renamed {
        panel: PanelId,
        from: Location,
        to: Location,
        result: Result<(), Refused>,
    },
    /// The symlink of [`Effect::Retarget`] holds `text` now, or why not.
    Retargeted {
        panel: PanelId,
        link: Location,
        text: Vec<u8>,
        result: Result<(), Reason>,
    },
    /// Where the symlink of [`Effect::Follow`] leads, or why that is not known.
    Followed {
        panel: PanelId,
        link: Location,
        result: Result<Location, Reason>,
    },
    /// Attributes of the requested symlink targets.
    PermissionsRead {
        id: u64,
        results: Vec<Result<ChmodTarget, Reason>>,
        cancel: CancellationToken,
    },
    OwnerChecked {
        id: u64,
        result: Result<noc_ops::Ownership, (Account, String)>,
        cancel: CancellationToken,
    },
    /// Where the symlink of [`Effect::ResolveLink`] leads, or why that is not known.
    LinkResolved {
        id: u64,
        result: Result<Location, Reason>,
    },
    /// Progress, output, or completion of one directory comparison.
    Tree { id: u64, event: TreeEvent },
    /// The copy job owns no directory to clean up.
    CopyDirFailed { id: u64, reason: Reason },
    /// The edited file was kept. An unsent edit has no new error for the UI.
    CopyKept {
        path: PathBuf,
        reason: Option<Reason>,
    },
    /// A tab opened from Quit can still be showing the directory F4 just removed.
    CopyDirRemoved(Location),
    /// Only paths confirmed missing can be left out of the quit warning.
    EditsChecked { id: u64, missing: Vec<PathBuf> },
    /// What `diff` printed for [`Effect::Diff`] or [`Effect::ShowDiff`], laid out, or why it
    /// could not compare.
    Diffed {
        id: u64,
        result: Result<DiffShown, Reason>,
    },
    /// The host of the comparison [`Effect::Diff`] `id` has no `diff`, or runs no programs.
    NoDiffOnHost { id: u64 },
    /// The file of [`Effect::WriteFile`] is written, or why not.
    Written {
        location: Location,
        result: Result<(), Refused>,
    },
    /// The settings of [`Effect::SaveHost`] are saved, and these are all the host settings
    /// now; or why not.
    HostSaved {
        name: String,
        host: Option<HostConfig>,
        result: Result<Arc<Hosts>, Reason>,
    },
    /// The settings of [`Effect::SaveConfig`] are written, or why not.
    ConfigSaved {
        old: Box<Config>,
        new: Box<Config>,
        result: Result<(), Reason>,
    },
    /// The workspaces as `workspaces.toml` holds them after an [`Effect::Workspaces`], or why
    /// it could not be read, or changed if `changed`.
    Workspaces {
        change: WorkspaceChange,
        result: Result<Workspaces, Reason>,
    },
    /// The commands of `history.toml`, oldest first, after a change, or why it could not be
    /// read or written.
    History {
        change: HistoryChange,
        result: Result<Vec<HistoryEntry>, Reason>,
    },
    /// The hosts and volumes of `recent.toml`, of [`RecentChange::Load`], or why they could not
    /// be read.
    Recent(Result<Recent, String>),
    /// The entries of the [`Effect::ListNames`] `generation`, or why there are none; and the
    /// aliases of the hosts.
    Names {
        generation: u64,
        entries: Result<Vec<DirEntry>, String>,
        hosts: Vec<String>,
    },
    /// What a tool said it is, and where it is, after an [`Effect::Detect`].
    Detected(Tool, Program),
    /// The formats of [`Effect::Formats`], made.
    Formats(Box<Formats>),
    /// zoxide's answer to the [`Effect::ZoxideQuery`] `generation`, or why there is none.
    Jumps {
        generation: u64,
        result: Result<Vec<Scored>, String>,
    },
    /// What the search `generation` of [`Effect::Find`] found since its last report.
    Found {
        generation: u64,
        found: Vec<Finding>,
    },
    /// How the search `generation` of [`Effect::Find`] ended, after what it found, or why it
    /// could not search.
    FindEnded {
        generation: u64,
        result: Result<FindSummary, String>,
    },
    /// The path of [`Effect::Open`] that did not open, and why; the ones after it were not
    /// tried.
    OpenFailed { path: PathBuf, reason: Reason },
    /// Something changed in a directory of [`Tasks::watch`].
    Changed(Location),
    /// Whether the changes of a local directory of [`Tasks::watch`] are seen: told as it starts
    /// to be watched, and each time that changes.
    Watching { dir: PathBuf, seen: bool },
}

/// A report from a job, with its paths as locations and its errors in words. Reports of how
/// far it is and questions come with `at`, when the job made them: the UI may take them
/// later, as a report that waits for its batch, or a question asked while the terminal was
/// handed over to another program.
#[derive(Debug)]
pub(crate) enum JobEvent {
    /// Counting what to do: what it `found` so far, as the last of the reports it stands for
    /// said; `at` the first of them, made as the job started to count or went on counting.
    Scanning { at: Instant, found: Found },
    /// How far the job is: what it had behind it in reports it made one after another, each
    /// with `at`, the last at `current`, which a copy puts at `target`. A busy job sends a
    /// batch at most every `BATCH`.
    Progress {
        current: Location,
        target: Option<Location>,
        reports: Vec<(Instant, Counts)>,
    },
    /// `step` failed at `path`, for `reason`; the job waits for `reply`. Retry would fail
    /// again unless `retry`, as when the target is the source itself, or in it, or the backend
    /// cannot do it.
    Failed {
        at: Instant,
        path: Location,
        step: Step,
        reason: Reason,
        retry: bool,
        reply: oneshot::Sender<Resolution>,
    },
    /// An unanswered failure after `chown`. The job no longer needs a decision.
    OwnershipChanged { path: Location, reason: Reason },
    /// The name of a copy is taken; the job waits for the answer.
    Exists { at: Instant, taken: Box<TakenName> },
    /// A source a move was given is at `target` now.
    Placed { source: Location, target: Location },
    /// Objects reached during a recursive attribute change, for refreshing aliases.
    Permissions(HashSet<(u64, u64)>),
    /// The checksums of a checksum job that was not aborted, just before it is over.
    Sums(Vec<Sum<Location>>),
    /// The edited file could not be verified before saving it. The job is over.
    EditFailed(Reason),
    /// The upload ended without confirmation. The original may still be under `aside`.
    UploadFailed { aside: Option<RemotePath> },
    /// The job is over; `complete` if it did all it was asked, without skipping or aborting.
    Finished { complete: bool },
}

/// A taken name that a copy job asks about: `source` was to go to `target`, where a file is,
/// both with their metadata, and `free` is a name free beside it; the answer goes to `reply`.
#[derive(Debug)]
pub(crate) struct TakenName {
    pub(crate) source: Location,
    pub(crate) target: Location,
    pub(crate) source_metadata: Metadata,
    pub(crate) target_metadata: Metadata,
    pub(crate) free: Vec<u8>,
    pub(crate) reply: oneshot::Sender<Conflict>,
}

/// Why a directory was not made.
#[derive(Debug)]
pub(crate) enum Unmade {
    /// Something has the name.
    Taken(Reason),
    Failed(Reason),
}

impl Unmade {
    fn of(error: &VfsError) -> Self {
        let reason = describe::vfs_reason(error);
        match error {
            VfsError::AlreadyExists(..) => Self::Taken(reason),
            _ => Self::Failed(reason),
        }
    }
}

/// Why a rename or a write of a file left everything as it was.
#[derive(Debug)]
pub(crate) enum Refused {
    /// A file has the name.
    Taken(Box<TakenFile>),
    /// Anything else.
    Failed(Reason),
}

/// A file that has the name a rename or a write was to give: what the entry renamed is, if
/// anything is, what the file there is, and `free`, a name free beside it.
#[derive(Debug)]
pub(crate) struct TakenFile {
    pub(crate) source: Option<Metadata>,
    pub(crate) target: Metadata,
    pub(crate) free: Vec<u8>,
}

impl JobEvent {
    /// Whether it tells only how far the job is, which changes nothing but how its window, its
    /// row, and the corner look.
    pub(crate) fn is_progress(&self) -> bool {
        matches!(self, Self::Scanning { .. } | Self::Progress { .. })
    }
}

/// Runs [`Effect`]s; their results come back as [`Done`].
pub(crate) struct Tasks {
    context: Arc<Context>,
    done: mpsc::UnboundedSender<Done>,
    /// The askpass bridge, or why there is none.
    askpass: Result<AskpassServer, String>,
    hosts: JoinSet<()>,
    /// Jobs that run here, not in the task of a host.
    jobs: JoinSet<()>,
    /// Downloads waiting for the app to start a comparison, edit or discard them.
    copies: Arc<Copies>,
    /// Copies handed to an editor, kept across retries and conflicts.
    edits: HashMap<PathBuf, EditHandle>,
    /// The writes of [`Effect::WriteFile`], which quitting waits for.
    files: JoinSet<()>,
    /// The end of the last write to each file, which the saves that wait for it start after
    /// while quitting.
    ends: HashMap<Location, oneshot::Receiver<()>>,
    /// The renames of [`Effect::Rename`], which quitting waits for.
    renames: JoinSet<()>,
    /// The names of what failed writes of files left beside them, as they could not remove it,
    /// for the next write there to remove.
    unsaved: Arc<Mutex<HashMap<Location, Vec<noc_ops::Unfinished>>>>,
    /// Changes to the config file, which one task writes in turn, so that a change never
    /// overtakes the one before it.
    config_saves: mpsc::UnboundedSender<(Config, Config)>,
    /// Changes to the settings of hosts, which one task writes in turn, so that a change never
    /// overtakes the one before it.
    host_saves: mpsc::UnboundedSender<(String, Option<HostConfig>)>,
    /// Reads and changes of `workspaces.toml`, which one task makes in turn.
    workspace_changes: mpsc::UnboundedSender<WorkspaceChange>,
    /// Reads and changes of `history.toml`, which one task makes in turn.
    history_changes: mpsc::UnboundedSender<HistoryChange>,
    /// Reads and writes of `recent.toml`, which one task makes in turn.
    recent_changes: mpsc::UnboundedSender<RecentChange>,
    /// The tasks of the state files above, which quitting waits for.
    saving: JoinSet<()>,
    /// Directories for zoxide, which one task adds in turn.
    zoxide_adds: mpsc::UnboundedSender<PathBuf>,
    /// The zoxide query in flight; a newer one replaces it.
    zoxide_query: Option<AbortHandle>,
    /// New working directories for the process, which one task changes to in turn.
    work_dirs: mpsc::UnboundedSender<PathBuf>,
    /// The directories to watch, all of them each time.
    watches: mpsc::UnboundedSender<Wanted>,
    /// The listing of the places, until the volumes it listed without their answers have
    /// answered; a newer one replaces it.
    places: Option<AbortHandle>,
    /// The `ssh -G` of [`Effect::Resolve`] while it waits to start; a newer one replaces it.
    /// Once started, it runs to its end.
    resolve: Option<AbortHandle>,
    /// Debug builds only: how long the answer of every volume is held back (`--slow-volumes`).
    #[cfg(debug_assertions)]
    slow_volumes: Option<Duration>,
    /// Debug builds only: how long every job waits before each step, and the viewer after each
    /// chunk it reads (`--slow-jobs`).
    #[cfg(debug_assertions)]
    slow_jobs: Option<Duration>,
    /// Debug builds only: how long diff, ripgrep, fd, and a query of zoxide wait before they
    /// start (`--slow-tools`).
    #[cfg(debug_assertions)]
    slow_tools: Option<Duration>,
}

/// The answer of a volume that did not answer in time, once it comes.
type Answer = BoxFuture<'static, (PathBuf, LateAnswer)>;

impl Tasks {
    /// Prepares the runtime directory and the askpass bridge, and cleans up after crashed
    /// instances in the background. A failure here only affects connections.
    pub(crate) async fn start(context: Arc<Context>, done: mpsc::UnboundedSender<Done>) -> Self {
        let askpass = prepare_ssh(&context, done.clone()).await;
        if let Err(reason) = &askpass {
            let reason = reason.replace('\n', ": ");
            tracing::warn!(%reason, "cannot prepare for ssh connections");
        }
        let mut saving = JoinSet::new();
        let home = &context.paths.home;
        let config = (context.config_file.clone(), home.clone());
        let config_saves = save_configs(config, done.clone(), &mut saving);
        let host_saves = save_hosts(Arc::clone(&context), done.clone(), &mut saving);
        let workspaces = (context.paths.workspaces_file(), home.clone());
        let workspace_changes = change_workspaces(workspaces, done.clone(), &mut saving);
        let history = (context.paths.history_file(), home.clone());
        let history_changes = change_history(history, done.clone(), &mut saving);
        let recent_changes = change_recent(context.paths.recent_file(), done.clone(), &mut saving);
        let zoxide_adds = add_to_zoxide(Arc::clone(&context));
        let watches = watching::watch_dirs(done.clone());
        Self {
            context,
            done,
            askpass,
            hosts: JoinSet::new(),
            jobs: JoinSet::new(),
            copies: Arc::default(),
            edits: HashMap::new(),
            files: JoinSet::new(),
            ends: HashMap::new(),
            renames: JoinSet::new(),
            unsaved: Arc::default(),
            config_saves,
            host_saves,
            workspace_changes,
            history_changes,
            recent_changes,
            saving,
            zoxide_adds,
            zoxide_query: None,
            work_dirs: change_work_dirs(),
            watches,
            places: None,
            resolve: None,
            #[cfg(debug_assertions)]
            slow_volumes: None,
            #[cfg(debug_assertions)]
            slow_jobs: None,
            #[cfg(debug_assertions)]
            slow_tools: None,
        }
    }

    /// The settings it runs with, which the editor of F4 takes too.
    pub(crate) fn context(&self) -> Arc<Context> {
        Arc::clone(&self.context)
    }

    /// Debug builds only: holds back the answer of every volume of the location menu by
    /// `delay`, as if none answered in time (`--slow-volumes`).
    #[cfg(debug_assertions)]
    pub(crate) fn slow_volumes(&mut self, delay: Option<Duration>) {
        self.slow_volumes = delay;
    }

    /// Debug builds only: holds every job by `delay` before each step, and the viewer after
    /// each chunk it reads (`--slow-jobs`).
    #[cfg(debug_assertions)]
    pub(crate) fn slow_jobs(&mut self, delay: Option<Duration>) {
        self.slow_jobs = delay;
    }

    /// Debug builds only: holds back the start of diff, ripgrep, fd, and a query of zoxide by
    /// `delay` (`--slow-tools`).
    #[cfg(debug_assertions)]
    pub(crate) fn slow_tools(&mut self, delay: Option<Duration>) {
        self.slow_tools = delay;
    }

    /// Debug builds only: the wait of `--slow-tools`, from now.
    #[cfg(debug_assertions)]
    fn slow_tool(&self) -> tokio::time::Sleep {
        tokio::time::sleep(self.slow_tools.unwrap_or_default())
    }

    /// What stops a job, `cancel`, and what holds it, `pause`, and in debug builds `--slow-jobs`.
    #[cfg_attr(
        not(debug_assertions),
        expect(clippy::unused_self, reason = "only debug builds slow jobs down")
    )]
    fn controls(&self, cancel: CancellationToken, pause: watch::Receiver<bool>) -> Controls {
        Controls {
            cancel,
            pause,
            #[cfg(debug_assertions)]
            slow: self.slow_jobs,
        }
    }

    /// Makes `dir` the working directory of the process, after the changes before.
    pub(crate) fn change_work_dir(&self, dir: PathBuf) {
        let _ = self.work_dirs.send(dir);
    }

    /// Watches `wanted`, and no other directories, for changes, which come as [`Done::Changed`].
    pub(crate) fn watch(&self, wanted: Wanted) {
        let _ = self.watches.send(wanted);
    }

    #[expect(clippy::too_many_lines, reason = "an arm for each kind of effect")]
    pub(crate) fn run(&mut self, effects: Vec<Effect>) {
        for effect in effects {
            match effect {
                Effect::List {
                    panel,
                    request,
                    host: Some(handle),
                } => {
                    // If the host's task has ended, its `Closed` report is on its way.
                    let _ = handle.0.send(HostRequest::List(panel, request));
                }
                Effect::List {
                    panel,
                    request,
                    host: None,
                } => self.list(panel, request),
                Effect::ListPlaces { generation } => self.list_places(generation),
                Effect::Resolve(host) => self.resolve(host),
                Effect::CreateDir {
                    panel,
                    location,
                    host,
                } => self.create_dir(panel, location, host),
                Effect::Rename {
                    panel,
                    from,
                    to,
                    replace,
                    host,
                } => self.rename(panel, from, to, replace, host),
                Effect::Discard(path) => self.discard(path),
                Effect::Keep(path) => {
                    self.edits.remove(&path);
                }
                Effect::CheckEdits { id, paths } => self.check_edits(id, paths),
                Effect::RemoveCopies(dirs) => {
                    self.reap_jobs();
                    self.jobs.spawn(remove_copies(self.copies.take(&dirs)));
                }
                Effect::ResolveLink {
                    id,
                    location,
                    host,
                    cancel,
                } => self.resolve_link(id, location, host, cancel),
                Effect::CompareDirs(request) => {
                    let done = self.done.clone();
                    let id = request.id;
                    let controls = self.controls(request.cancel.clone(), request.pause.clone());
                    let diff = self.context.diff();
                    #[cfg(debug_assertions)]
                    let delay = self.slow_tools.unwrap_or_default();
                    #[cfg(not(debug_assertions))]
                    let delay = Duration::ZERO;
                    self.reap_jobs();
                    self.jobs.spawn(
                        diffing::run(*request, controls, diff, done, delay)
                            .instrument(tracing::info_span!("job", id, kind = "diff")),
                    );
                }
                Effect::Download {
                    id,
                    source,
                    host,
                    copy,
                    cancel,
                    pause,
                } => {
                    let done = self.done.clone();
                    let controls = self.controls(cancel.clone(), pause);
                    let copies = Arc::clone(&self.copies);
                    self.reap_jobs();
                    self.jobs.spawn(
                        async move {
                            let path = copy.parent().unwrap_or_default();
                            let result = match CopyDir::create(path).await {
                                Ok(mut dir) => {
                                    let target = dir.file(copy);
                                    let result =
                                        controls.download(id, &done, source, host, target).await;
                                    copies.keep(dir, &cancel).await;
                                    result
                                }
                                Err(error) => Done::CopyDirFailed {
                                    id,
                                    reason: describe::vfs_reason(&error),
                                },
                            };
                            let _ = done.send(result);
                        }
                        .instrument(tracing::info_span!(
                            "job",
                            id,
                            kind = "copy"
                        )),
                    );
                }
                Effect::SendBack {
                    id,
                    copy,
                    host,
                    target,
                    cancel,
                    pause,
                } => {
                    let done = self.done.clone();
                    let controls = self.controls(cancel, pause);
                    let edit = self.edits.get(&copy).cloned();
                    self.reap_jobs();
                    self.jobs.spawn(
                        async move {
                            let result = match edit {
                                Some(edit) => {
                                    let mut edit = edit.lock().await;
                                    let send =
                                        controls.send_back(id, &done, &mut edit, host, target);
                                    Box::pin(send).await
                                }
                                None => finished(id, None),
                            };
                            let _ = done.send(result);
                        }
                        .instrument(tracing::info_span!(
                            "job",
                            id,
                            kind = "copy"
                        )),
                    );
                }
                Effect::Diff(request) => self.diff(*request),
                Effect::ShowDiff {
                    id,
                    unified,
                    layout,
                    cancel,
                } => self.show_diff(id, unified, layout, cancel),
                Effect::Read(request) => self.read(request),
                Effect::Poll(request) => self.poll(request),
                Effect::ListSiblings { id, dir, host } => self.list_siblings(id, dir, host),
                Effect::Sniff { id, location, host } => self.sniff(id, location, host),
                Effect::Delete {
                    id,
                    targets,
                    host,
                    cancel,
                    pause,
                } => self.delete(id, targets, host, cancel, pause),
                Effect::Copy(request) => self.copy(request),
                Effect::Link(request) => self.link(request),
                Effect::Retarget {
                    panel,
                    link,
                    text,
                    host,
                } => self.retarget(panel, link, text, host),
                Effect::Follow { panel, link, host } => self.follow(panel, link, host),
                Effect::ReadPermissions { id, links, cancel } => {
                    let done = self.done.clone();
                    tokio::spawn(async move {
                        let results = tokio::select! {
                            () = cancel.cancelled() => return,
                            results = jobs::read_permissions(links) => results,
                        };
                        let _ = done.send(Done::PermissionsRead {
                            id,
                            results,
                            cancel,
                        });
                    });
                }
                Effect::CheckOwner { id, input, cancel } => {
                    let done = self.done.clone();
                    tokio::spawn(async move {
                        let result = tokio::select! {
                            () = cancel.cancelled() => return,
                            result = check_owner(input) => result,
                        };
                        let _ = done.send(Done::OwnerChecked { id, result, cancel });
                    });
                }
                Effect::Chmod {
                    id,
                    targets,
                    change,
                    owner,
                    cancel,
                    pause,
                } => {
                    let done = self.done.clone();
                    let controls = self.controls(cancel, pause);
                    self.reap_jobs();
                    let span = tracing::info_span!("job", id, kind = "attributes");
                    self.jobs.spawn(
                        async move {
                            let ended =
                                jobs::run_chmod(id, targets, change, owner, controls, &done).await;
                            let _ = done.send(ended);
                        }
                        .instrument(span),
                    );
                }
                Effect::Checksum {
                    id,
                    targets,
                    algorithm,
                    cancel,
                    pause,
                } => self.checksum(id, targets, algorithm, cancel, pause),
                Effect::WriteFile {
                    location,
                    bytes,
                    replace,
                    atomic,
                    host,
                } => self.write_file(location, bytes, (replace, atomic), host),
                Effect::Connect {
                    host,
                    connection,
                    stop,
                } => self.connect(host, connection, stop),
                Effect::SaveHost { name, host } => {
                    let _ = self.host_saves.send((name, host));
                }
                Effect::ZoxideAdd(dir) => {
                    let _ = self.zoxide_adds.send(dir);
                }
                Effect::Open(paths) => self.open(paths),
                Effect::ListNames {
                    generation,
                    dir,
                    host,
                    hosts,
                } => self.list_names(generation, dir, host, hosts),
                Effect::ListCommands {
                    generation,
                    dirs,
                    with_dirs,
                } => self.list_commands(generation, dirs, with_dirs),
                Effect::Detect(tool) => self.detect(tool),
                Effect::Formats(setting) => self.formats(setting),
                Effect::Log(config) => apply_log(config),
                Effect::ZoxideQuery {
                    generation,
                    keywords,
                    exclude,
                } => self.query_zoxide(generation, keywords, exclude),
                Effect::Find(request) => self.find(request),
                Effect::SaveConfig { old, new, config } => self.save_config(*old, *new, *config),
                Effect::Workspaces(change) => self.change_workspaces(change),
                Effect::History(change) => {
                    let _ = self.history_changes.send(change);
                }
                Effect::Recent(change) => {
                    let _ = self.recent_changes.send(change);
                }
            }
        }
    }

    /// Runs the copy or move job of `request` in a task of its own.
    fn copy(&mut self, request: CopyRequest) {
        let CopyRequest {
            id,
            sources,
            target,
            hosts,
            options,
            cancel,
            pause,
        } = request;
        let done = self.done.clone();
        let controls = self.controls(cancel, pause);
        self.reap_jobs();
        let kind = if options.remove_sources {
            "move"
        } else {
            "copy"
        };
        let span = tracing::info_span!("job", id, kind);
        self.jobs.spawn(
            async move {
                let job = CopyJob {
                    id,
                    options,
                    controls,
                    done: &done,
                };
                let finished = job.run(sources, target, hosts).await;
                let _ = done.send(finished);
            }
            .instrument(span),
        );
    }

    /// Runs the link job of `request` in a task of its own.
    fn link(&mut self, request: LinkRequest) {
        let LinkRequest {
            id,
            sources,
            target,
            kind,
            host,
            cancel,
            pause,
        } = request;
        let done = self.done.clone();
        let controls = self.controls(cancel, pause);
        self.reap_jobs();
        let span = tracing::info_span!("job", id, kind = "link");
        self.jobs.spawn(
            async move {
                let finished = match (target, host) {
                    (Location::Remote { host: on, path }, Some(link)) => {
                        let sources = sources.into_iter().filter_map(|source| match source {
                            Location::Remote { path, .. } => Some(path),
                            Location::Local(_) => None,
                        });
                        let location = move |path| Location::Remote {
                            host: on.clone(),
                            path,
                        };
                        let work = (sources.collect(), path, kind);
                        run_link(&Rejoin::new(link), work, controls, id, &done, location).await
                    }
                    (Location::Local(target), _) => {
                        let sources = sources.into_iter().filter_map(|source| match source {
                            Location::Local(path) => Some(path),
                            Location::Remote { .. } => None,
                        });
                        let work = (sources.collect(), target, kind);
                        run_link(&LocalFs, work, controls, id, &done, Location::Local).await
                    }
                    // The app gives a link to the host of a remote target.
                    (Location::Remote { .. }, None) => finished(id, None),
                };
                let _ = done.send(finished);
            }
            .instrument(span),
        );
    }

    /// Makes the symlink `link` hold `text` in a task of its own, through the session of `host`
    /// if it is remote; quitting waits for it, as for a rename.
    fn retarget(
        &mut self,
        panel: PanelId,
        link: Location,
        text: Vec<u8>,
        host: Option<HostHandle>,
    ) {
        let done = self.done.clone();
        while self.renames.try_join_next().is_some() {}
        self.renames.spawn(async move {
            let result = retarget(&link, &text, host).await;
            let _ = done.send(Done::Retargeted {
                panel,
                link,
                text,
                result,
            });
        });
    }

    /// Finds where the symlink `link` leads in a task of its own, through the session of `host`
    /// if it is remote.
    fn follow(&self, panel: PanelId, link: Location, host: Option<HostHandle>) {
        let done = self.done.clone();
        tokio::spawn(async move {
            let result = follow(&link, host).await;
            let _ = done.send(Done::Followed {
                panel,
                link,
                result,
            });
        });
    }

    /// Finds where the symlink at `location` leads in a task of its own, through the session of
    /// `host` if it is remote, for comparison `id`.
    fn resolve_link(
        &self,
        id: u64,
        location: Location,
        host: Option<HostHandle>,
        cancel: CancellationToken,
    ) {
        let done = self.done.clone();
        tokio::spawn(async move {
            let result = tokio::select! {
                () = cancel.cancelled() => return,
                result = follow(&location, host) => result,
            };
            let _ = done.send(Done::LinkResolved { id, result });
        });
    }

    /// Runs `diff` for `request` in a task of its own, and removes the copies it compares once
    /// it ends, or `cancel` stops it.
    fn diff(&mut self, request: DiffRequest) {
        let DiffRequest {
            id,
            left,
            right,
            host,
            layout,
            copies,
            names,
            cancel,
        } = request;
        let (done, diff) = (self.done.clone(), self.context.diff());
        #[cfg(debug_assertions)]
        let held = self.slow_tool();
        let dirs = self.copies.take(&copies);
        let quit = self.copies.quit.clone();
        self.reap_jobs();
        self.jobs.spawn(async move {
            let compare = async {
                #[cfg(debug_assertions)]
                held.await;
                if let Err(reason) =
                    diffing::check_files([&left, &right], host.as_ref(), &copies, &dirs).await
                {
                    return Some(Done::Diffed {
                        id,
                        result: Err(reason),
                    });
                }
                compare(id, (&diff, left, right), host, names, layout, &cancel).await
            };
            let compared = tokio::select! {
                biased;
                () = quit.cancelled() => {
                    cancel.cancel();
                    None
                }
                () = cancel.cancelled() => None,
                compared = compare => compared,
            };
            remove_copies(dirs).await;
            if let Some(compared) = compared {
                let _ = done.send(compared);
            }
        });
    }

    /// Lays out `unified`, what `diff` printed for the comparison `id`, again, as `layout` says
    /// ([`lay_out`]), in a task of its own, unless `cancel` stops it.
    fn show_diff(&self, id: u64, unified: Vec<u8>, layout: Layout, cancel: CancellationToken) {
        let done = self.done.clone();
        tokio::spawn(async move {
            let result = tokio::select! {
                biased;
                () = cancel.cancelled() => None,
                result = lay_out(unified, None, layout, cancel.clone()) => result,
            };
            if let Some(result) = result {
                let _ = done.send(Done::Diffed { id, result });
            }
        });
    }

    /// Renames `from` to `to` in a task of its own, through the session of `host` if they are
    /// remote.
    fn rename(
        &mut self,
        panel: PanelId,
        from: Location,
        to: Location,
        replace: bool,
        host: Option<HostHandle>,
    ) {
        let done = self.done.clone();
        while self.renames.try_join_next().is_some() {}
        self.renames.spawn(async move {
            let result = rename(&from, &to, replace, host).await;
            let _ = done.send(Done::Renamed {
                panel,
                from,
                to,
                result,
            });
        });
    }

    /// Starts the task of `host`, which connects to it, and finds its address.
    fn connect(&mut self, host: String, connection: u64, stop: CancellationToken) {
        let askpass = match &self.askpass {
            Ok(server) => Ok(server.env(&host)),
            Err(reason) => Err(reason.clone()),
        };
        let span = tracing::info_span!("host", %host, connection);
        self.hosts.spawn(
            resolve_address(
                Arc::clone(&self.context),
                host.clone(),
                stop.clone(),
                self.done.clone(),
            )
            .instrument(span.clone()),
        );
        let task = HostTask {
            context: Arc::clone(&self.context),
            host,
            connection,
            stop,
            done: self.done.clone(),
        };
        self.hosts.spawn(task.run(askpass).instrument(span));
    }

    /// Runs `ssh -G` for `host` after [`RESOLVE_DELAY`], unless a newer request comes first;
    /// `None` only stops the one that waits. One that has started runs to its end, and the app
    /// keeps its result for this run, as a connection's.
    fn resolve(&mut self, host: Option<String>) {
        if let Some(waiting) = self.resolve.take() {
            waiting.abort();
        }
        let Some(host) = host else {
            return;
        };
        let context = Arc::clone(&self.context);
        let done = self.done.clone();
        let waiting = tokio::spawn(async move {
            tokio::time::sleep(RESOLVE_DELAY).await;
            // From here on nothing awaits, so that an abort stops it before or not at all.
            let _ = done.send(Done::Resolving { host: host.clone() });
            let span = tracing::info_span!("resolve", %host);
            let stop = CancellationToken::new();
            tokio::spawn(resolve_address(context, host, stop, done).instrument(span));
        });
        self.resolve = Some(waiting.abort_handle());
    }

    /// Uses `config` from now on, and writes to the config file the settings that differ
    /// between `old` and `new`, after the changes before.
    fn save_config(&self, old: Config, new: Config, config: Config) {
        self.context.set_config(config);
        let _ = self.config_saves.send((old, new));
    }

    /// Reads or changes `workspaces.toml`, after the changes before.
    fn change_workspaces(&self, change: WorkspaceChange) {
        let _ = self.workspace_changes.send(change);
    }

    /// Lists the names in `dir` and, with `hosts`, the hosts of the ssh config, for completion.
    /// A remote directory is read through the session of its host; with no host to read it
    /// through, it holds nothing.
    fn list_names(
        &self,
        generation: u64,
        dir: Option<Location>,
        host: Option<HostHandle>,
        hosts: bool,
    ) {
        let context = Arc::clone(&self.context);
        let done = self.done.clone();
        tokio::spawn(async move {
            let entries = names_in(dir, host);
            let aliases = async {
                if !hosts {
                    return Vec::new();
                }
                tokio::task::spawn_blocking(move || places::read_hosts(&context))
                    .await
                    .map_or_default(|hosts| hosts.into_iter().map(|host| host.alias).collect())
            };
            let (entries, hosts) = tokio::join!(entries, aliases);
            let _ = done.send(Done::Names {
                generation,
                entries,
                hosts,
            });
        });
    }

    /// Lists the commands in `dirs`, for completion.
    fn list_commands(&self, generation: u64, dirs: Vec<PathBuf>, with_dirs: bool) {
        let done = self.done.clone();
        tokio::spawn(async move {
            let entries = tokio::task::spawn_blocking(move || commands_in(&dirs, with_dirs))
                .await
                .map_err(|error| error.to_string());
            let _ = done.send(Done::Names {
                generation,
                entries,
                hosts: Vec::new(),
            });
        });
    }

    /// Asks `tool` what it is, and finds it.
    fn detect(&self, tool: Tool) {
        let done = self.done.clone();
        let context = Arc::clone(&self.context);
        let detection: BoxFuture<'static, Program> = match tool {
            Tool::Editor => async move {
                tokio::task::spawn_blocking(move || about::detect_editor(&context.editor()))
                    .await
                    .unwrap_or_default()
            }
            .boxed(),
            Tool::Zoxide => {
                let zoxide = self.context.zoxide();
                async move { about::detect_zoxide(&zoxide).await }.boxed()
            }
            Tool::Ripgrep => {
                let ripgrep = self.context.ripgrep();
                async move { about::detect_ripgrep(&ripgrep).await }.boxed()
            }
            Tool::Fd => async move {
                match tokio::task::spawn_blocking(move || context.fd()).await {
                    Ok(fd) => about::detect_fd(&fd).await,
                    Err(_) => Program::default(),
                }
            }
            .boxed(),
            Tool::Diff => {
                let diff = self.context.diff();
                async move { about::detect_diff(&diff).await }.boxed()
            }
        };
        tokio::spawn(async move {
            let _ = done.send(Done::Detected(tool, detection.await));
        });
    }

    /// Makes the formats `setting` names, which reads the environment and asks the system.
    fn formats(&self, setting: String) {
        let done = self.done.clone();
        tokio::spawn(async move {
            if let Ok(formats) =
                tokio::task::spawn_blocking(move || Formats::detect(&setting)).await
            {
                let _ = done.send(Done::Formats(Box::new(formats)));
            }
        });
    }

    /// Asks zoxide for the directories that match `keywords`, without `exclude`; a query that
    /// is still running is dropped, which stops zoxide.
    fn query_zoxide(&mut self, generation: u64, keywords: Vec<String>, exclude: Option<PathBuf>) {
        if let Some(previous) = self.zoxide_query.take() {
            previous.abort();
        }
        let zoxide = self.context.zoxide();
        let done = self.done.clone();
        #[cfg(debug_assertions)]
        let held = self.slow_tool();
        let task = tokio::spawn(async move {
            #[cfg(debug_assertions)]
            held.await;
            let result = zoxide
                .query(&keywords, exclude.as_deref())
                .await
                .map_err(|error| describe::zoxide_error(&error));
            let _ = done.send(Done::Jumps { generation, result });
        });
        self.zoxide_query = Some(task.abort_handle());
    }

    /// Searches the files under `location` with ripgrep, or their names with fd, after `delay`,
    /// in a task of its own, through the session of `host` if it is remote, until `cancel`.
    fn find(&self, request: FindRequest) {
        let FindRequest {
            generation,
            location,
            host,
            query,
            max_results,
            delay,
            cancel,
        } = request;
        let (ripgrep, context) = (self.context.ripgrep(), Arc::clone(&self.context));
        let done = self.done.clone();
        #[cfg(debug_assertions)]
        let delay = delay + self.slow_tools.unwrap_or_default();
        tokio::spawn(async move {
            let search = async {
                tokio::time::sleep(delay).await;
                let mut batches = Batches {
                    generation,
                    found: Vec::new(),
                    sent: None,
                    done: done.clone(),
                };
                // After the delay, so that a search typed over is no span of its own.
                let kind = match &query {
                    FindQuery::Lines(_) => "lines",
                    FindQuery::Names(_) => "names",
                };
                let span = tracing::info_span!("search", generation, kind);
                let result = match &query {
                    FindQuery::Lines(query) => {
                        let searched = Searched { query, max_results };
                        searched
                            .search(&ripgrep, location, host, &mut batches)
                            .instrument(span)
                            .await
                    }
                    FindQuery::Names(query) => {
                        match tokio::task::spawn_blocking(move || context.fd()).await {
                            Ok(fd) => {
                                let named = Named { query, max_results };
                                named
                                    .search(&fd, location, host, &mut batches)
                                    .instrument(span)
                                    .await
                            }
                            Err(error) => Err(error.to_string()),
                        }
                    }
                };
                batches.flush();
                result
            };
            let result = tokio::select! {
                () = cancel.cancelled() => return,
                result = search => result,
            };
            let _ = done.send(Done::FindEnded { generation, result });
        });
    }

    /// Opens `paths` with the programs of the desktop, one after another, until one fails.
    fn open(&self, paths: Vec<PathBuf>) {
        let done = self.done.clone();
        tokio::spawn(async move {
            let opener = Opener::default();
            for path in paths {
                if let Err(error) = opener.open(&path).await {
                    let reason = describe::open_error(&error);
                    let _ = done.send(Done::OpenFailed { path, reason });
                    return;
                }
            }
        });
    }

    /// Reads the volumes and the hosts for the location menu, then sends the answers of the
    /// volumes that did not answer in time, as they come. A newer listing stops waiting for
    /// them: it waits for those still to come itself.
    fn list_places(&mut self, generation: u64) {
        if let Some(listing) = self.places.take() {
            listing.abort();
        }
        let context = Arc::clone(&self.context);
        let done = self.done.clone();
        #[cfg(debug_assertions)]
        let slow = self.slow_volumes;
        let listing = tokio::spawn(async move {
            let (result, late) = places::read_places(context, places::FIRST_ANSWER).await;
            let mut answers: FuturesUnordered<Answer> = (late.into_iter())
                .map(|late| {
                    let mount_point = late.mount_point().to_path_buf();
                    late.answer().map(|answer| (mount_point, answer)).boxed()
                })
                .collect();
            #[cfg(debug_assertions)]
            let result = match (result, slow) {
                (Ok(places), Some(delay)) => Ok(held_back(places, delay, &mut answers)),
                (result, _) => result,
            };
            // Before the answers, so that none comes before the listing that waits for it.
            let _ = done.send(Done::Places { generation, result });
            while let Some((mount_point, answer)) = answers.next().await {
                if done
                    .send(Done::VolumeAnswered {
                        mount_point,
                        answer,
                    })
                    .is_err()
                {
                    break;
                }
            }
        });
        self.places = Some(listing.abort_handle());
    }

    /// Lists a local directory here.
    fn list(&self, panel: PanelId, request: ListRequest) {
        let done = self.done.clone();
        tokio::spawn(async move {
            let generation = request.generation;
            let result = list(request.location).await;
            let _ = done.send(Done::Listed {
                panel,
                generation,
                result,
            });
        });
    }

    /// Reads a part of a file for the viewer, reporting how far it is at most every
    /// [`FIND_REPORTS`]; in debug builds it waits after each chunk as long as a job waits
    /// before each step (`--slow-jobs`).
    fn read(&self, request: ReadRequest) {
        let ReadRequest {
            id,
            location,
            host,
            want,
            stop,
            cancel,
        } = request;
        let done = self.done.clone();
        #[cfg(debug_assertions)]
        let slow = self.slow_jobs;
        tokio::spawn(async move {
            let mut sent: Option<Instant> = None;
            let report = |progress: Progress| {
                // The last report always goes, so that the gauge ends full.
                let last = progress.read >= progress.total;
                if last || sent.is_none_or(|sent| sent.elapsed() >= FIND_REPORTS) {
                    sent = Some(Instant::now());
                    let _ = done.send(Done::ReadProgress { id, progress });
                }
                async move {
                    #[cfg(debug_assertions)]
                    if let Some(pace) = slow {
                        tokio::time::sleep(pace).await;
                    }
                }
            };
            let result = tokio::select! {
                result = read(location, host, want, &stop, report) => result,
                () = cancel.cancelled() => return,
            };
            let _ = done.send(Done::Read { id, result });
        });
    }

    /// Reads how the file of the viewer that follows it is a moment from now; nothing once its
    /// token stops it.
    fn poll(&self, request: PollRequest) {
        let PollRequest {
            id,
            location,
            host,
            cancel,
        } = request;
        let done = self.done.clone();
        tokio::spawn(async move {
            let stamp = async {
                tokio::time::sleep(POLL_DELAY).await;
                stamp(location, host).await
            };
            let result = tokio::select! {
                result = stamp => result,
                () = cancel.cancelled() => return,
            };
            let _ = done.send(Done::Polled { id, result });
        });
    }

    /// Lists the directory at `dir` for the viewer, which goes to a file there.
    fn list_siblings(&self, id: u64, dir: Location, host: Option<HostHandle>) {
        let done = self.done.clone();
        tokio::spawn(async move {
            let result = entries_in(dir, host).await;
            let _ = done.send(Done::Siblings { id, result });
        });
    }

    /// Reads the first bytes and the size of the file at `location`, which F4 is to edit.
    fn sniff(&self, id: u64, location: Location, host: Option<HostHandle>) {
        let done = self.done.clone();
        tokio::spawn(async move {
            let result = sniff(location, host).await;
            let _ = done.send(Done::Sniffed { id, result });
        });
    }

    /// Makes a local directory here, or passes a remote one to the task of its host.
    fn create_dir(&self, panel: PanelId, location: Location, host: Option<HostHandle>) {
        match (&location, host) {
            (Location::Remote { path, .. }, Some(handle)) => {
                let _ = handle.0.send(HostRequest::CreateDir(panel, path.clone()));
            }
            (Location::Local(path), _) => {
                let path = path.clone();
                let done = self.done.clone();
                tokio::spawn(async move {
                    let result = LocalFs
                        .create_dir(&path)
                        .await
                        .map_err(|error| Unmade::of(&error));
                    let _ = done.send(Done::Created {
                        panel,
                        location,
                        result,
                    });
                });
            }
            (Location::Remote { .. }, None) => {
                let result = Err(Unmade::Failed(fl!("error-connection-closed").into()));
                let _ = self.done.send(Done::Created {
                    panel,
                    location,
                    result,
                });
            }
        }
    }

    /// Runs the delete job `id` on `targets`, all local or all on the host of `host`, in a
    /// task of its own.
    fn delete(
        &mut self,
        id: u64,
        targets: Vec<Location>,
        host: Option<HostLink>,
        cancel: CancellationToken,
        pause: watch::Receiver<bool>,
    ) {
        let mut local = Vec::new();
        let mut remote = Vec::new();
        let mut on = String::new();
        for target in targets {
            match target {
                Location::Local(path) => local.push(path),
                Location::Remote { host, path } => {
                    on = host;
                    remote.push(path);
                }
            }
        }
        let done = self.done.clone();
        let controls = self.controls(cancel, pause);
        self.reap_jobs();
        let span = tracing::info_span!("job", id, kind = "delete");
        self.jobs.spawn(
            async move {
                let finished = if let Some(link) = host {
                    let location = move |path| Location::Remote {
                        host: on.clone(),
                        path,
                    };
                    run_delete(&Rejoin::new(link), remote, controls, id, &done, location).await
                } else {
                    run_delete(&LocalFs, local, controls, id, &done, Location::Local).await
                };
                let _ = done.send(finished);
            }
            .instrument(span),
        );
    }

    /// Runs the checksum job `id` here.
    fn checksum(
        &mut self,
        id: u64,
        targets: Vec<(Vec<Location>, Option<HostLink>)>,
        algorithm: Algorithm,
        cancel: CancellationToken,
        pause: watch::Receiver<bool>,
    ) {
        let done = self.done.clone();
        let controls = self.controls(cancel, pause);
        self.reap_jobs();
        let span = tracing::info_span!("job", id, kind = "checksum");
        self.jobs.spawn(
            async move {
                let finished = run_checksum(id, targets, algorithm, controls, &done).await;
                let _ = done.send(finished);
            }
            .instrument(span),
        );
    }

    /// Writes a small file in a task of its own, as [`save_file`] does.
    fn write_file(
        &mut self,
        location: Location,
        bytes: Vec<u8>,
        flags: (bool, bool),
        host: Option<HostHandle>,
    ) {
        let done = self.done.clone();
        let unsaved = Arc::clone(&self.unsaved);
        while self.files.try_join_next().is_some() {}
        self.ends
            .retain(|_, end| matches!(end.try_recv(), Err(oneshot::error::TryRecvError::Empty)));
        let (ended, end) = oneshot::channel();
        self.ends.insert(location.clone(), end);
        self.files.spawn(async move {
            save_file(location, bytes, flags, host, &unsaved, &done).await;
            let _ = ended.send(());
        });
    }

    /// Forgets the jobs that are over.
    fn reap_jobs(&mut self) {
        while self.jobs.try_join_next().is_some() {}
    }

    /// Waits a while for the jobs, which the app has told to stop, to clean up: a copy removes
    /// its unfinished file, through a session that is still there. In the same while, it waits
    /// for the files being written, and writes `queued`, the [`Effect::WriteFile`]s that wait,
    /// a list for each file: each list once the write to its file has ended, one after
    /// another; those it did not start in time it names. The renames under way it waits for
    /// too. Returns whether all of it ended in time.
    pub(crate) async fn finish_jobs(&mut self, mut queued: Vec<VecDeque<Effect>>) -> bool {
        let deadline = tokio::time::Instant::now() + SHUTDOWN_TIMEOUT;
        // A finished download may still be waiting for its editor or comparison.
        let copies = self.copies.stop();
        if !copies.is_empty() {
            self.jobs.spawn(remove_copies(copies));
        }
        for path in self.edits.keys().cloned().collect::<Vec<_>>() {
            self.discard(path);
        }
        let (jobs, files, renaming) = (&mut self.jobs, &mut self.files, &mut self.renames);
        let (done, unsaved) = (&self.done, &*self.unsaved);
        let mut ends = std::mem::take(&mut self.ends);
        let stopped = async { while jobs.join_next().await.is_some() {} };
        let stopped = waiting(stopped, || say(&fl!("quit-waiting-jobs")));
        let renamed = async { while renaming.join_next().await.is_some() {} };
        let renamed = waiting(renamed, || say(&fl!("quit-waiting-renames")));
        let in_turn = queued.iter_mut().map(|queue| {
            let end = match queue.front() {
                Some(Effect::WriteFile { location, .. }) => ends.remove(location),
                _ => None,
            };
            async move {
                if let Some(end) = end {
                    let _ = end.await;
                }
                while let Some(Effect::WriteFile {
                    location,
                    bytes,
                    replace,
                    atomic,
                    host,
                }) = queue.pop_front()
                {
                    save_file(location, bytes, (replace, atomic), host, unsaved, done).await;
                }
            }
        });
        let written = async {
            let under_way = async { while files.join_next().await.is_some() {} };
            tokio::join!(under_way, join_all(in_turn));
        };
        let written = waiting(written, || say(&fl!("quit-waiting-files")));
        let (stopped, renamed, written) = tokio::join!(
            tokio::time::timeout_at(deadline, stopped),
            tokio::time::timeout_at(deadline, renamed),
            tokio::time::timeout_at(deadline, written),
        );
        let in_time = stopped.is_ok() && renamed.is_ok() && written.is_ok();
        if stopped.is_err() {
            tracing::warn!("some jobs did not stop in time");
            say(&fl!("quit-late-jobs"));
        }
        if renamed.is_err() {
            tracing::warn!("some renames did not end in time");
            say(&fl!("quit-late-renames"));
        }
        if written.is_err() {
            tracing::warn!("some files were not written in time");
            say(&fl!("quit-late-files"));
            // Those never started; the line above covers one cut short.
            for effect in queued.into_iter().flatten() {
                if let Effect::WriteFile { location, .. } = effect {
                    say(&(fl!("save-error") + "\n  " + &location_text(&location)));
                }
            }
        }
        in_time
    }

    /// Waits a while for the host tasks, which the app has told to stop, to shut down, and for
    /// the changes of the state files sent so far to be made; then says which of those changes,
    /// and of the files written and renamed before, failed, from the reports in `done` that the
    /// app did not take. Returns whether all of it was done: in time, and with no failure to
    /// tell.
    pub(crate) async fn shutdown(self, done: &mut mpsc::UnboundedReceiver<Done>) -> bool {
        let Self {
            mut hosts,
            config_saves,
            host_saves,
            workspace_changes,
            history_changes,
            recent_changes,
            mut saving,
            ..
        } = self;
        // Each task of a state file ends once it has made the changes sent before its sender went.
        drop((
            config_saves,
            host_saves,
            workspace_changes,
            history_changes,
            recent_changes,
        ));
        let deadline = tokio::time::Instant::now() + SHUTDOWN_TIMEOUT;
        let connections = async { while hosts.join_next().await.is_some() {} };
        let connections = waiting(connections, || say(&fl!("quit-waiting-connections")));
        let saves = async { while saving.join_next().await.is_some() {} };
        let saves = waiting(saves, || say(&fl!("quit-waiting-saves")));
        let (connections, saves) = tokio::join!(
            tokio::time::timeout_at(deadline, connections),
            tokio::time::timeout_at(deadline, saves),
        );
        let mut done_all = connections.is_ok() && saves.is_ok();
        if connections.is_err() {
            tracing::warn!("some connections did not shut down in time");
            say(&fl!("quit-late-connections"));
        }
        if saves.is_err() {
            tracing::warn!("some changes of the state files were not made in time");
            say(&fl!("quit-late-saves"));
        }
        for report in super::queued(done) {
            if let Some(line) = unsaved(report) {
                say(&line);
                done_all = false;
            }
        }
        done_all
    }
}

/// Writes a small file, here or through the session of its host, and reports to `done`; first
/// it removes what earlier writes there left, as `unsaved` has them, and keeps there what this
/// one leaves.
async fn save_file(
    location: Location,
    bytes: Vec<u8>,
    flags: (bool, bool),
    host: Option<HostHandle>,
    unsaved: &Mutex<HashMap<Location, Vec<noc_ops::Unfinished>>>,
    done: &mpsc::UnboundedSender<Done>,
) {
    let lock = || unsaved.lock().unwrap_or_else(PoisonError::into_inner);
    let mut left = lock().remove(&location).unwrap_or_default();
    let result = write_file(&location, bytes, flags, host, &mut left).await;
    if !left.is_empty() {
        lock().insert(location.clone(), left);
    }
    let _ = done.send(Done::Written { location, result });
}

/// What a report says could not be saved or renamed, as lines for stderr: the head of the
/// dialog the app would show, the path of a file under it, then why, a line each, indented, as
/// the dialog has them. A name taken, which no one can be asked about now, is a failure, `taken`.
/// Reading a file, and the places used last, which only go to the log, are not saves to tell
/// of.
fn unsaved(report: Done) -> Option<String> {
    let on = |head: String, location: &Location, refused: Refused, taken: String| {
        let reason = match refused {
            Refused::Failed(reason) => reason,
            Refused::Taken(_) => taken.into(),
        };
        (head + "\n  " + &location_text(location), reason)
    };
    let (head, reason) = match report {
        Done::Job {
            event: JobEvent::OwnershipChanged { path, reason },
            ..
        } => (
            fl!("step-set-attributes") + "\n  " + &location_text(&path),
            reason,
        ),
        Done::Job {
            event: JobEvent::UploadFailed { aside: Some(path) },
            ..
        } => return Some(describe::original_aside(&path)),
        Done::CopyKept { path, reason } => (
            fl!("edit-copy-kept") + "\n  " + &location_text(&Location::Local(path)),
            reason.unwrap_or_else(|| fl!("edit-copy-unsent").into()),
        ),
        Done::Written {
            location,
            result: Err(refused),
        } => on(
            fl!("save-error"),
            &location,
            refused,
            fl!("error-already-exists"),
        ),
        Done::Renamed {
            from,
            to,
            result: Err(refused),
            ..
        } => {
            // The path under the head is that of the entry renamed, as in the dialog.
            let name = cells::sanitize(&file_name(&to).unwrap_or_default());
            let taken = fl!("rename-taken", name = name);
            on(fl!("rename-error"), &from, refused, taken)
        }
        Done::Retargeted {
            link,
            result: Err(reason),
            ..
        } => (
            fl!("symlink-edit-error") + "\n  " + &location_text(&link),
            reason,
        ),
        Done::ConfigSaved {
            result: Err(reason),
            ..
        } => (fl!("config-save-error"), reason),
        Done::HostSaved {
            result: Err(reason),
            ..
        } => (fl!("host-save-error"), reason),
        Done::Workspaces {
            change,
            result: Err(reason),
        } if change != WorkspaceChange::Load => (fl!("workspaces-save-error"), reason),
        Done::History {
            change,
            result: Err(reason),
        } if change != HistoryChange::Load => (fl!("history-error"), reason),
        _ => return None,
    };
    let reason = reason.sanitized().with_code();
    Some(reason.lines().fold(head, |text, line| text + "\n  " + line))
}

/// Waits for `wait`, and calls `say` once it has taken [`SAY_WAITING`].
async fn waiting(wait: impl Future<Output = ()>, say: impl FnOnce()) {
    let mut wait = pin!(wait);
    if tokio::time::timeout(SAY_WAITING, &mut wait).await.is_err() {
        say();
        wait.await;
    }
}

/// Writes `text` as a line to stderr, which is the shell's again while quitting waits; a
/// terminal that went away takes nothing, which is no error worth telling.
fn say(text: &str) {
    let _ = writeln!(io::stderr(), "{text}");
}

/// The entries of `dir`, read through `host` if it is remote; nothing without a host to read it
/// through.
async fn names_in(
    dir: Option<Location>,
    host: Option<HostHandle>,
) -> Result<Vec<DirEntry>, String> {
    let entries = match dir {
        Some(Location::Local(path)) => LocalFs.list_dir(&path).await,
        Some(Location::Remote { path, .. }) => {
            let Some(Some(fs)) = share(host).await else {
                return Ok(Vec::new());
            };
            // The empty path is the home directory, where the session starts.
            let path = if path.as_bytes().is_empty() {
                RemotePath::from(".")
            } else {
                path
            };
            fs.list_dir(&path).await
        }
        None => return Ok(Vec::new()),
    };
    entries.map_err(|error| describe::vfs_error(&error))
}

/// The commands in `dirs`: the regular files, and links to them, with an execute bit, each name
/// once; `with_dirs`, the directories too, as vim's `:!` offers them for a path. All of them, as
/// fzf may match any. Directories that are not absolute, or cannot be read, hold none. As
/// entries whose kind and mode are those of what a link leads to, a link marked as one. Blocks.
fn commands_in(dirs: &[PathBuf], with_dirs: bool) -> Vec<DirEntry> {
    let mut names = BTreeMap::new();
    for dir in dirs.iter().filter(|dir| dir.is_absolute()) {
        let Ok(entries) = std::fs::read_dir(dir) else {
            continue;
        };
        for entry in entries.flatten() {
            let name = entry.file_name();
            // Names that are not UTF-8 cannot be typed.
            let Some(name) = name.to_str() else {
                continue;
            };
            if names.contains_key(name) {
                continue;
            }
            // Follows links, as the shell does.
            let Ok(metadata) = std::fs::metadata(entry.path()) else {
                continue;
            };
            let runs = metadata.is_file() && metadata.permissions().mode() & 0o111 != 0;
            let dir = with_dirs && metadata.is_dir();
            if runs || dir {
                let kind = if dir { FileKind::Dir } else { FileKind::File };
                let link = entry.file_type().is_ok_and(|kind| kind.is_symlink());
                let metadata = Metadata {
                    kind: if link { FileKind::Symlink } else { kind },
                    size: None,
                    permissions: Some(metadata.permissions().mode() & 0o7777),
                    modified: None,
                    uid: None,
                    gid: None,
                    inode: None,
                };
                let entry = DirEntry {
                    name: name.as_bytes().to_vec(),
                    metadata,
                    target_kind: link.then_some(kind),
                    link_target: None,
                };
                names.insert(name.to_owned(), entry);
            }
        }
    }
    names.into_values().collect()
}

/// Starts the task that adds directories to zoxide, one after another, so that no two zoxide
/// processes write its database at once; returns where to send them. Failures only go to the
/// log; a missing zoxide goes there once, and is not tried again until `zoxide.program`
/// changes.
fn add_to_zoxide(context: Arc<Context>) -> mpsc::UnboundedSender<PathBuf> {
    let (sender, mut dirs) = mpsc::unbounded_channel::<PathBuf>();
    tokio::spawn(async move {
        let mut missing: Option<PathBuf> = None;
        while let Some(dir) = dirs.recv().await {
            let zoxide = context.zoxide();
            if missing.as_deref() == Some(zoxide.program()) {
                continue;
            }
            match zoxide.add(&dir).await {
                Ok(()) => {}
                Err(error) if error.is_not_found() => {
                    let program = zoxide.program().display().to_string();
                    tracing::info!(%program, "zoxide is not installed; directories are not recorded");
                    missing = Some(zoxide.program().to_path_buf());
                }
                Err(error) => {
                    let error = describe::chain(&error);
                    tracing::debug!(dir = %dir.display(), %error, "cannot add to zoxide");
                }
            }
        }
    });
    sender
}

/// Starts the task that changes the working directory of the process, one change after
/// another, so that the last one wins; returns where to send them. `chdir` can hang on a
/// network volume, so it runs off the event loop. Failures only go to the log: the directory
/// may be gone by now.
fn change_work_dirs() -> mpsc::UnboundedSender<PathBuf> {
    let (sender, mut dirs) = mpsc::unbounded_channel::<PathBuf>();
    tokio::spawn(async move {
        while let Some(mut dir) = dirs.recv().await {
            // Only the latest of the waiting ones matters.
            while let Ok(newer) = dirs.try_recv() {
                dir = newer;
            }
            let changed = tokio::task::spawn_blocking(move || {
                std::env::set_current_dir(&dir).map_err(|error| (dir, error))
            })
            .await;
            if let Ok(Err((dir, error))) = changed {
                tracing::debug!(dir = %dir.display(), %error, "cannot change the working directory");
            }
        }
    });
    sender
}

/// The end of the job `id`, with its outcome if it ran.
fn finished(id: u64, outcome: Option<Outcome>) -> Done {
    let complete = outcome.is_some_and(|outcome| !outcome.aborted && outcome.skipped == 0);
    Done::Job {
        id,
        event: JobEvent::Finished { complete },
    }
}

/// The ssh command that runs `command` with `shell` in `dir` on the host of `handle`, over its
/// connection, or why there is none.
pub(crate) async fn remote_command(
    handle: &HostHandle,
    dir: RemotePath,
    shell: Run,
    command: String,
) -> Result<tokio::process::Command, String> {
    let (reply, answer) = oneshot::channel();
    let request = HostRequest::Command {
        dir,
        shell,
        command,
        reply,
    };
    let closed = || fl!("error-connection-closed");
    handle.0.send(request).map_err(|_| closed())?;
    answer.await.map_err(|_| closed())?
}

/// The part `want` of the file at `location`; `report` hears how far it is.
async fn read<F: Future<Output = ()>>(
    location: Location,
    host: Option<HostHandle>,
    want: Want,
    stop: &CancellationToken,
    report: impl FnMut(Progress) -> F,
) -> Result<Option<Part>, Reason> {
    let Some(shared) = stop.run_until_cancelled(share(host)).await else {
        return Ok(None);
    };
    let result = match (location, shared) {
        (Location::Local(path), _) => {
            read_part(&LocalFs, &path, want, stop.cancelled(), report).await
        }
        (Location::Remote { path, .. }, Some(Some(fs))) => {
            read_part(&*fs, &path, want, stop.cancelled(), report).await
        }
        _ => return Err(fl!("error-connection-closed").into()),
    };
    result.map_err(|error| describe::vfs_reason(&error))
}

/// Logs as `config` says from now on, on a thread for blocking work.
fn apply_log(config: noc_config::LogConfig) {
    tokio::task::spawn_blocking(move || crate::logging::apply(&config));
}

/// How the file at `location` is now: its size and the time of its last change.
async fn stamp(location: Location, host: Option<HostHandle>) -> Result<Stamp, Reason> {
    let metadata = match (location, share(host).await) {
        (Location::Local(path), _) => LocalFs.metadata(&path).await,
        (Location::Remote { path, .. }, Some(Some(fs))) => fs.metadata(&path).await,
        _ => return Err(fl!("error-connection-closed").into()),
    };
    metadata
        .map(|metadata| Stamp {
            size: metadata.size,
            modified: metadata.modified,
        })
        .map_err(|error| describe::vfs_reason(&error))
}

/// The entries of the directory at `dir`, read through `host` if it is remote.
async fn entries_in(dir: Location, host: Option<HostHandle>) -> Result<Vec<DirEntry>, Reason> {
    let entries = match (dir, share(host).await) {
        (Location::Local(path), _) => LocalFs.list_dir(&path).await,
        (Location::Remote { path, .. }, Some(Some(fs))) => {
            // The empty path is the home directory, where the session starts.
            let path = if path.as_bytes().is_empty() {
                RemotePath::from(".")
            } else {
                path
            };
            fs.list_dir(&path).await
        }
        _ => return Err(fl!("error-connection-closed").into()),
    };
    entries.map_err(|error| describe::vfs_reason(&error))
}

/// What the first bytes and the size of the file at `location` tell, read through `host` if it
/// is remote: no byte past those that tell whether it is binary, and none of a FIFO, a socket,
/// or a device, which tells nothing. On a host, where a symlink leads too.
async fn sniff(location: Location, host: Option<HostHandle>) -> Result<Sniffed, Reason> {
    let result = match (location, share(host).await) {
        (Location::Local(path), _) => sniff_in(&LocalFs, &path).await.map(|(sniffed, _)| sniffed),
        (Location::Remote { host: name, path }, Some(Some(fs))) => {
            sniff_in(&*fs, &path).await.map(|(sniffed, real)| Sniffed {
                real: real.map(|path| Location::Remote { host: name, path }),
                ..sniffed
            })
        }
        _ => return Err(fl!("error-connection-closed").into()),
    };
    result.map_err(|error| describe::vfs_reason(&error))
}

/// What [`sniff`] tells of `path`, and where it is, if `path` is a symlink: the path its server
/// resolves it to, which is no symlink.
async fn sniff_in<V: Vfs>(vfs: &V, path: &V::Path) -> Result<(Sniffed, Option<V::Path>), VfsError> {
    let length = u64::try_from(noc_text::BINARY_START).unwrap_or(u64::MAX);
    // One after the other, though on a host each takes a round trip: opening a FIFO waits for a
    // writer, here or on the host, whose server serves nothing else meanwhile, and reading a
    // device may wait too.
    let mut metadata = vfs.symlink_metadata(path).await?;
    let mut real = None;
    if metadata.kind == FileKind::Symlink {
        let (resolved, there) = resolve_link(vfs, path).await?;
        metadata = there;
        real = Some(resolved);
    }
    // F4 on a host would copy all of it; the editor of a local one says why it cannot edit.
    if metadata.kind == FileKind::Dir {
        return Err(VfsError::Io(rustix::io::Errno::ISDIR.into()));
    }
    if !matches!(metadata.kind, FileKind::File | FileKind::Unknown) {
        let sniffed = Sniffed {
            binary: false,
            size: None,
            real: None,
        };
        return Ok((sniffed, real));
    }
    let at = real.as_ref().unwrap_or(path);
    let mut reader = vfs.open_file_range(at, 0, length).await?;
    let mut start = Vec::new();
    while start.len() < noc_text::BINARY_START {
        let Some(chunk) = reader.read().await? else {
            break;
        };
        start.extend_from_slice(&chunk);
    }
    let sniffed = Sniffed {
        binary: noc_text::is_binary(&start),
        size: metadata.size,
        real: None,
    };
    Ok((sniffed, real))
}

/// Where the symlink `path` leads, the symlinks on the way resolved by the file system or the
/// host's SFTP server, and what is there, which is no symlink.
async fn resolve_link<V: Vfs>(vfs: &V, path: &V::Path) -> Result<(V::Path, Metadata), VfsError> {
    let resolved = vfs.canonicalize(path).await?;
    let metadata = vfs.symlink_metadata(&resolved).await?;
    if metadata.kind == FileKind::Symlink {
        // A server whose realpath resolves no symlinks, as Go's pkg/sftp.
        let unresolved = io::Error::other(fl!("edit-link-unresolved"));
        return Err(VfsError::Io(unresolved));
    }
    Ok((resolved, metadata))
}

/// Where the symlink at `link` leads, as [`resolve_link`] finds it, through `host` if it is
/// remote.
async fn follow(link: &Location, host: Option<HostHandle>) -> Result<Location, Reason> {
    let result =
        match (link, share(host).await) {
            (Location::Local(path), _) => resolve_link(&LocalFs, path)
                .await
                .map(|(real, _)| Location::Local(real)),
            (Location::Remote { host, path }, Some(Some(fs))) => resolve_link(&*fs, path)
                .await
                .map(|(path, _)| Location::Remote {
                    host: host.clone(),
                    path,
                }),
            _ => return Err(fl!("error-connection-closed").into()),
        };
    result.map_err(|error| describe::vfs_reason(&error))
}

/// Why `diff` on a host compared nothing: why ssh did not start it, or what it did.
enum OnHost {
    Ssh(SshError),
    Tool(ToolError),
}

impl From<ToolError> for OnHost {
    fn from(error: ToolError) -> Self {
        Self::Tool(error)
    }
}

enum CompareFailure {
    NoDiffOnHost,
    Disconnected(Reason),
    CannotStart(Reason),
    Failed(Reason),
}

/// A pair of files selected directly.
async fn compare(
    id: u64,
    (diff, left, right): (&Diff, Location, Location),
    host: Option<HostHandle>,
    names: Option<CopyNames>,
    layout: Layout,
    cancel: &CancellationToken,
) -> Option<Done> {
    let result = compare_files(diff, [&left, &right], host.as_ref(), names.as_ref()).await;
    let result = match result {
        Ok(printed) => lay_out(printed.output, names, layout, cancel.clone())
            .await?
            .map(|shown| DiffShown {
                trouble: printed.trouble,
                ..shown
            }),
        Err(CompareFailure::NoDiffOnHost) => return Some(Done::NoDiffOnHost { id }),
        Err(
            CompareFailure::Failed(reason)
            | CompareFailure::Disconnected(reason)
            | CompareFailure::CannotStart(reason),
        ) => Err(reason),
    };
    Some(Done::Diffed { id, result })
}

/// Compare one regular file pair, either here or where both files are on one host.
async fn compare_files(
    diff: &Diff,
    [left, right]: [&Location; 2],
    host: Option<&HostHandle>,
    names: Option<&CopyNames>,
) -> Result<Compared, CompareFailure> {
    match (left, right, host) {
        (Location::Local(left), Location::Local(right), _) => {
            let mut result = diff.compare((left, right)).await;
            let line = match &mut result {
                Ok(printed) => printed.trouble.as_mut(),
                Err(ToolError::Failed { stderr, .. }) => Some(stderr),
                Err(_) => None,
            };
            if let (Some(names), Some(line)) = (names, line) {
                names.diagnostic(line);
            }
            if let Err(error @ ToolError::Spawn { .. }) = &result {
                return Err(CompareFailure::CannotStart(describe::diff_error(error)));
            }
            result.map_err(|error| describe::diff_error(&error))
        }
        (
            Location::Remote { path: left, .. },
            Location::Remote { path: right, .. },
            Some(handle),
        ) => {
            let run = |dir: PathBuf, args| {
                let handle = handle.clone();
                async move {
                    let dir = RemotePath::new(dir.into_os_string().into_vec());
                    remote_spawn(&handle, dir, DIFF, args)
                        .await
                        .map_err(OnHost::Ssh)
                }
            };
            let paths = (
                OsStr::from_bytes(left.as_bytes()),
                OsStr::from_bytes(right.as_bytes()),
            );
            let result = Diff::new(DIFF.into()).compare_by(run, paths).await;
            let status = match &result {
                Ok(printed) => printed.status.code(),
                Err(
                    OnHost::Tool(ToolError::Failed { status, .. })
                    | OnHost::Ssh(SshError::Exited { status, .. }),
                ) => status.code(),
                _ => None,
            };
            // Before the remote marker, ssh reports its own status. After it, even a
            // partial hunk may precede the same disconnect.
            if status == Some(255) {
                return Err(CompareFailure::Disconnected(
                    fl!("error-connection-closed").into(),
                ));
            }
            match result {
                Ok(compared) => Ok(compared),
                Err(OnHost::Tool(ToolError::Failed { status, .. }))
                    if status.code() == Some(127) =>
                {
                    return Err(CompareFailure::NoDiffOnHost);
                }
                Err(OnHost::Ssh(SshError::NoPrograms)) => return Err(CompareFailure::NoDiffOnHost),
                Err(OnHost::Ssh(error @ SshError::Disconnected { .. })) => {
                    let reason = describe::ssh_error(&error)
                        .unwrap_or_else(|| fl!("error-connection-closed"));
                    return Err(CompareFailure::Disconnected(reason.into()));
                }
                Err(OnHost::Tool(error)) => Err(describe::diff_error(&error)),
                Err(OnHost::Ssh(error)) => Err(describe::ssh_error(&error)
                    .unwrap_or_else(|| fl!("error-connection-closed"))
                    .into()),
            }
        }
        _ => Err(fl!("error-connection-closed").into()),
    }
    .map_err(CompareFailure::Failed)
}

/// Lay out the comparison away from the thread that draws, the times of the files in the zone
/// here. Nothing once `cancel` stops it, which stops the thread too.
async fn lay_out(
    unified: Vec<u8>,
    names: Option<CopyNames>,
    layout: Layout,
    cancel: CancellationToken,
) -> Option<Result<DiffShown, Reason>> {
    let render = move || {
        layout.lay_out(
            unified,
            names.as_ref(),
            &noc_locale::current(),
            &TimeZone::system(),
            &cancel,
        )
    };
    match tokio::task::spawn_blocking(render).await {
        Ok(shown) => shown.map(Ok),
        Err(error) => Some(Err(describe::reason(&error))),
    }
}

/// Lists a local directory.
async fn list(location: Location) -> Result<Listed, ListError> {
    let Location::Local(path) = &location else {
        // The app sends remote ones to the host's task.
        return Err(ListError::other(fl!("error-connection-closed")));
    };
    // The listing does not wait for a file system that is slow to tell its space.
    let space = tokio::time::timeout(places::VOLUME_TIMEOUT, space(&LocalFs, path));
    let (entries, this, space) =
        tokio::join!(LocalFs.list_dir(path), itself(&LocalFs, path), space);
    let entries = entries.map_err(|error| ListError::vfs(&error))?;
    let owners = owner_names(entries.iter().chain(&this)).await;
    Ok(Listed {
        location,
        listing: Listing::Dir(entries),
        this,
        space: space.ok().flatten(),
        owners,
    })
}

async fn check_owner([user, group]: [String; 2]) -> Result<noc_ops::Ownership, (Account, String)> {
    async fn id(account: Account, text: String) -> Result<Option<u32>, (Account, String)> {
        if text.is_empty() {
            return Ok(None);
        }
        let invalid = || (account, fl!("permissions-invalid-id"));
        let id = if text.bytes().all(|b| b.is_ascii_digit()) {
            text.parse().map_err(|_| invalid())?
        } else {
            let lookup = tokio::task::spawn_blocking(move || account.lookup(&text));
            match tokio::time::timeout(NAMES_TIMEOUT, lookup).await {
                Ok(Ok(Ok(Some(id)))) => id,
                Ok(Ok(Ok(None))) => {
                    let reason = match account {
                        Account::User => fl!("permissions-unknown-user"),
                        Account::Group => fl!("permissions-unknown-group"),
                    };
                    return Err((account, reason));
                }
                _ => return Err((account, fl!("permissions-lookup-failed"))),
            }
        };
        // chown reserves the all-ones value to mean "leave unchanged".
        if id == u32::MAX {
            return Err(invalid());
        }
        Ok(Some(id))
    }
    Ok(noc_ops::Ownership {
        uid: id(Account::User, user).await?,
        gid: id(Account::Group, group).await?,
    })
}

/// The names this machine gives the owners of `entries` and their groups (ADR 0098); none that
/// it does not tell within [`NAMES_TIMEOUT`], as a directory service that does not answer.
async fn owner_names<'a>(entries: impl Iterator<Item = &'a DirEntry>) -> Names {
    let (mut uids, mut gids) = (BTreeSet::new(), BTreeSet::new());
    for metadata in entries.map(|entry| &entry.metadata) {
        uids.extend(metadata.uid);
        gids.extend(metadata.gid);
    }
    let names = tokio::task::spawn_blocking(move || Names::local(&uids, &gids));
    match tokio::time::timeout(NAMES_TIMEOUT, names).await {
        Ok(Ok(names)) => names,
        _ => Names::default(),
    }
}

/// Debug builds only: `places` with every volume as if it did not answer in time, without its
/// space, its answer added to `answers`, coming `delay` from now (`--slow-volumes`).
#[cfg(debug_assertions)]
fn held_back(
    mut places: Places,
    delay: Duration,
    answers: &mut FuturesUnordered<Answer>,
) -> Places {
    let since = Instant::now();
    for volume in &mut places.volumes {
        if places.waiting.contains_key(&volume.mount_point) {
            continue;
        }
        places.waiting.insert(volume.mount_point.clone(), since);
        let answer = (
            volume.mount_point.clone(),
            LateAnswer::Volume(volume.clone()),
        );
        volume.space = None;
        answers.push(tokio::time::sleep(delay).map(move |()| answer).boxed());
    }
    places
}

/// The directory at `path` as its parent lists it, which `..` stands for: a symlink is not
/// followed. `None` for `/`, a path that ends in `.` or `..`, and where it cannot be read.
async fn itself<V: Vfs>(vfs: &V, path: &V::Path) -> Option<DirEntry> {
    let name = path.name()?;
    if matches!(name, b"." | b"..") {
        return None;
    }
    let name = name.to_vec();
    let metadata = vfs.symlink_metadata(path).await.ok()?;
    let link = metadata.kind == FileKind::Symlink;
    let link_target = if link {
        vfs.read_link(path).await.ok()
    } else {
        None
    };
    Some(DirEntry {
        name,
        metadata,
        // The panel lists it through the link, so the link leads to a directory.
        target_kind: link.then_some(FileKind::Dir),
        link_target,
    })
}

/// The space of the file system that holds `path`, or `None` if it cannot be told.
async fn space<V: Vfs>(vfs: &V, path: &V::Path) -> Option<Space> {
    match vfs.space(path).await {
        Ok(space) => space,
        Err(error) => {
            tracing::debug!(path = %path.display(), %error, "no file system space");
            None
        }
    }
}
