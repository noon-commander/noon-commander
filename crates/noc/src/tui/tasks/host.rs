//! The task of each host: connecting, serving requests, and the link jobs keep to it.

use std::ffi::OsString;
use std::pin::Pin;
use std::sync::Arc;
use std::time::{Duration, Instant, SystemTime};

use futures_util::StreamExt as _;
use futures_util::stream::FuturesUnordered;
use noc_config::Run;
use noc_ssh::askpass::{AskpassEnv, AskpassEvent, AskpassServer};
use noc_ssh::resolve::resolve;
use noc_ssh::version::check_version;
use noc_ssh::{ChannelProcess, Session, SftpChannel, SshError, Target, cleanup_stale};
use noc_vfs::{
    DirEntry, Location, Metadata, RemotePath, SftpFs, SftpReader, SftpWriter, Space, Vfs, VfsError,
};
use tokio::sync::{mpsc, oneshot, watch};
use tokio_util::sync::CancellationToken;

use crate::context::Context;
use crate::i18n::fl;
use crate::tui::cd;
use crate::tui::describe;
use crate::tui::dialog::{Ask, Reply};
use crate::tui::machine::{Identity, Names};
use crate::tui::panel::{ListError, ListRequest, Listed, Listing};
use crate::tui::tabs::PanelId;

use super::{Done, Unmade, itself, space};

/// How long closing an SFTP session may take: long enough, over a slow link, for what a job
/// sent before it was cancelled and let go, as the removal of a file it did not finish.
pub(super) const SFTP_CLOSE_TIMEOUT: Duration = Duration::from_secs(4);

/// How long a failed channel gets to exit and finish its stderr, which says why it failed.
pub(super) const CHANNEL_EXIT_WAIT: Duration = Duration::from_secs(1);

/// How often a connection looks whether its SFTP server keeps requests waiting for longer than
/// `ssh.sftp_timeout_secs`.
const SILENCE_CHECK: Duration = Duration::from_secs(1);

/// The longest a connection stays idle before it asks its server something.
const PING_AFTER: Duration = Duration::from_secs(30);

/// How long a server may say nothing while requests wait before the jobs on it say so.
const QUIET_AFTER: Duration = Duration::from_secs(5);

/// Work for the task of a connected host, for a panel.
#[derive(Debug)]
pub(crate) enum HostRequest {
    List(PanelId, ListRequest),
    /// Makes the directory at `path`.
    CreateDir(PanelId, RemotePath),
    /// Shares the host's SFTP session, for a job that runs elsewhere, such as a copy between
    /// two hosts.
    Share(oneshot::Sender<Arc<SftpFs>>),
    /// The ssh command that runs `command` with `shell` in `dir` on the host, for the event
    /// loop to start with the terminal handed over, or why there is none.
    Command {
        dir: RemotePath,
        shell: Run,
        command: String,
        reply: oneshot::Sender<Result<tokio::process::Command, String>>,
    },
    /// Starts `program` with `args` in `dir` on the host without a terminal, its stdout and
    /// stderr piped, and gives it once it runs there, or says why not (ADR 0028, ADR 0178).
    Spawn {
        dir: RemotePath,
        program: &'static str,
        args: Vec<OsString>,
        reply: oneshot::Sender<Result<noc_process::Child, SshError>>,
    },
}

/// Passes requests to the task of a connected host.
#[derive(Debug, Clone)]
pub(crate) struct HostHandle(pub(super) mpsc::UnboundedSender<HostRequest>);

#[cfg(test)]
impl HostHandle {
    /// A handle and what it receives.
    pub(crate) fn channel() -> (Self, mpsc::UnboundedReceiver<HostRequest>) {
        let (sender, receiver) = mpsc::unbounded_channel();
        (Self(sender), receiver)
    }
}

/// How the jobs on a host reach it: the connection it has, and once it connects again after
/// losing one, the next (ADR 0064).
#[derive(Debug, Clone)]
pub(crate) struct HostLink(watch::Receiver<HostHandle>);

/// Where the app gives the jobs on a host each connection of the host in turn.
#[derive(Debug)]
pub(crate) struct Relink(watch::Sender<HostHandle>);

impl Relink {
    pub(crate) fn new(handle: HostHandle) -> Self {
        Self(watch::channel(handle).0)
    }

    /// The host is connected again, through `handle`.
    pub(crate) fn connected(&self, handle: HostHandle) {
        self.0.send_replace(handle);
    }

    /// A link for a job, to the connection the host has now, and to those that follow.
    pub(crate) fn link(&self) -> HostLink {
        HostLink(self.0.subscribe())
    }
}

/// The SFTP session of a host for a job, through its [`HostLink`]: it takes the session of
/// the connection the host has when it first needs one, and that of the next connection once
/// the host connects again. An operation that failed as the connection was lost works when the
/// job tries it again then; a reader or a writer opened before stays on the old session.
#[derive(Debug)]
pub(super) struct Rejoin {
    link: HostLink,
    /// Shared by nested operations of one job. A retry can rejoin once the last guard goes.
    held: std::sync::Mutex<std::sync::Weak<HostHandle>>,
    /// The connection whose session it has, and that session.
    joined: std::sync::Mutex<Option<(HostHandle, Arc<SftpFs>)>>,
}

impl Rejoin {
    pub(super) fn new(mut link: HostLink) -> Self {
        // A job can wait in the queue through a reconnect before it reads any sources.
        link.0.mark_unchanged();
        Self {
            link,
            held: std::sync::Mutex::default(),
            joined: std::sync::Mutex::default(),
        }
    }

    /// A comparison may start another command after the host reconnected.
    pub(super) fn handle(&self) -> HostHandle {
        self.held
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .upgrade()
            .map_or_else(|| self.link.0.borrow().clone(), |held| (*held).clone())
    }

    /// The session of the connection the host has now, from its task the first time.
    async fn fs(&self) -> Result<Arc<SftpFs>, VfsError> {
        let handle = self.handle();
        {
            let joined = self
                .joined
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            if let Some((used, fs)) = &*joined
                && used.0.same_channel(&handle.0)
            {
                return Ok(Arc::clone(fs));
            }
        }
        let Some(Some(fs)) = share(Some(handle.clone())).await else {
            return Err(VfsError::Io(std::io::ErrorKind::NotConnected.into()));
        };
        *self
            .joined
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner) = Some((handle, Arc::clone(&fs)));
        Ok(fs)
    }
}

impl Vfs for Rejoin {
    type Path = RemotePath;
    type Reader = SftpReader;
    type Writer = SftpWriter;
    type Dir = RemotePath;

    fn hold_connection(&self) -> impl Fn() -> bool + Send + Sync {
        let mut held = self
            .held
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let current = held.upgrade().unwrap_or_else(|| {
            let handle = Arc::new(self.link.0.borrow().clone());
            *held = Arc::downgrade(&handle);
            handle
        });
        move || current.0.same_channel(&self.link.0.borrow().0)
    }

    fn reconnected(&self) -> bool {
        // Reading with borrow() leaves the version at the start of the job intact.
        self.link.0.borrow().has_changed()
    }

    async fn list_dir(&self, path: &RemotePath) -> Result<Vec<DirEntry>, VfsError> {
        self.fs().await?.list_dir(path).await
    }

    async fn list_entries(&self, path: &RemotePath) -> Result<Vec<DirEntry>, VfsError> {
        self.fs().await?.list_entries(path).await
    }

    async fn metadata(&self, path: &RemotePath) -> Result<Metadata, VfsError> {
        self.fs().await?.metadata(path).await
    }

    async fn symlink_metadata(&self, path: &RemotePath) -> Result<Metadata, VfsError> {
        self.fs().await?.symlink_metadata(path).await
    }

    async fn space(&self, path: &RemotePath) -> Result<Option<Space>, VfsError> {
        self.fs().await?.space(path).await
    }

    async fn canonicalize(&self, path: &RemotePath) -> Result<RemotePath, VfsError> {
        self.fs().await?.canonicalize(path).await
    }

    async fn create_dir(&self, path: &RemotePath) -> Result<(), VfsError> {
        self.fs().await?.create_dir(path).await
    }

    async fn remove_file(&self, path: &RemotePath) -> Result<(), VfsError> {
        self.fs().await?.remove_file(path).await
    }

    async fn remove_dir(&self, path: &RemotePath) -> Result<(), VfsError> {
        self.fs().await?.remove_dir(path).await
    }

    async fn open_dir(
        &self,
        parent: Option<&RemotePath>,
        path: &RemotePath,
    ) -> Result<RemotePath, VfsError> {
        self.fs().await?.open_dir(parent, path).await
    }

    async fn remove_in(
        &self,
        dir: &RemotePath,
        path: &RemotePath,
        is_dir: bool,
    ) -> Result<(), VfsError> {
        self.fs().await?.remove_in(dir, path, is_dir).await
    }

    async fn open_file_in(
        &self,
        dir: &RemotePath,
        path: &RemotePath,
    ) -> Result<SftpReader, VfsError> {
        self.fs().await?.open_file_in(dir, path).await
    }

    async fn open_regular_file(&self, path: &RemotePath) -> Result<SftpReader, VfsError> {
        self.fs().await?.open_regular_file(path).await
    }

    async fn set_dir_attributes(
        &self,
        dir: &RemotePath,
        path: &RemotePath,
        permissions: Option<u32>,
        modified: Option<SystemTime>,
    ) -> Result<(), VfsError> {
        let fs = self.fs().await?;
        fs.set_dir_attributes(dir, path, permissions, modified)
            .await
    }

    async fn read_link_in(&self, dir: &RemotePath, path: &RemotePath) -> Result<Vec<u8>, VfsError> {
        self.fs().await?.read_link_in(dir, path).await
    }

    async fn symlink_metadata_in(
        &self,
        dir: &RemotePath,
        path: &RemotePath,
    ) -> Result<Metadata, VfsError> {
        self.fs().await?.symlink_metadata_in(dir, path).await
    }

    async fn rename(
        &self,
        from: &RemotePath,
        to: &RemotePath,
        replace: bool,
    ) -> Result<(), VfsError> {
        self.fs().await?.rename(from, to, replace).await
    }

    async fn publish_file(
        &self,
        from: &RemotePath,
        to: &RemotePath,
        check: impl Fn() -> Result<(), VfsError> + Send + Sync,
        published: impl FnOnce() + Send,
    ) -> Result<(), VfsError> {
        self.fs()
            .await?
            .publish_file(from, to, check, published)
            .await
    }

    async fn read_link(&self, path: &RemotePath) -> Result<Vec<u8>, VfsError> {
        self.fs().await?.read_link(path).await
    }

    async fn create_symlink(&self, target: &[u8], path: &RemotePath) -> Result<(), VfsError> {
        self.fs().await?.create_symlink(target, path).await
    }

    async fn hard_link(&self, from: &RemotePath, to: &RemotePath) -> Result<(), VfsError> {
        self.fs().await?.hard_link(from, to).await
    }

    async fn open_file_range(
        &self,
        path: &RemotePath,
        offset: u64,
        length: u64,
    ) -> Result<SftpReader, VfsError> {
        self.fs().await?.open_file_range(path, offset, length).await
    }

    async fn create_file(
        &self,
        path: &RemotePath,
        replace: Option<&Metadata>,
    ) -> Result<SftpWriter, VfsError> {
        self.fs().await?.create_file(path, replace).await
    }

    async fn create_temporary(
        &self,
        path: &RemotePath,
        private: bool,
    ) -> Result<(SftpWriter, RemotePath), VfsError> {
        self.fs().await?.create_temporary(path, private).await
    }
}

/// The runtime directory and the askpass bridge, whose prompts go to the app as [`Done`]s.
pub(super) async fn prepare_ssh(
    context: &Context,
    done: mpsc::UnboundedSender<Done>,
) -> Result<AskpassServer, String> {
    let paths = context.paths.clone();
    tokio::task::spawn_blocking(move || paths.ensure_runtime_dir())
        .await
        .map_err(|error| error.to_string())?
        .map_err(|error| describe::reason(&error).with_code())?;
    let runtime_dir = context.paths.runtime_dir.clone();
    let settings = context.settings();
    tokio::spawn(async move { cleanup_stale(&runtime_dir, &settings).await });
    let program = std::env::current_exe().map_err(|error| describe::reason(&error).with_code())?;
    let (server, mut events) = AskpassServer::bind(&context.paths.runtime_dir, program)
        .map_err(|error| describe::reason(&error).with_code())?;
    tokio::spawn(async move {
        while let Some(event) = events.recv().await {
            let done_event = match event {
                AskpassEvent::Prompt(prompt) => Done::Ask(Ask {
                    id: prompt.id,
                    context: prompt.context.clone(),
                    message: prompt.message.clone(),
                    kind: prompt.kind,
                    reply: Reply::new(move |answer| match answer {
                        Some(text) => prompt.answer(text),
                        None => prompt.cancel(),
                    }),
                }),
                AskpassEvent::Notice {
                    id,
                    context,
                    message,
                } => Done::Notice {
                    id,
                    context,
                    message,
                },
                AskpassEvent::Closed { id } => Done::PromptClosed { id },
            };
            if done.send(done_event).is_err() {
                break;
            }
        }
    });
    Ok(server)
}

/// Runs `ssh -G` for a host that is being connected to, or that the cursor of the location menu
/// rests on, and reports the address, or why there is none. A stop reports nothing.
pub(super) async fn resolve_address(
    context: Arc<Context>,
    host: String,
    stop: CancellationToken,
    done: mpsc::UnboundedSender<Done>,
) {
    let target = Target::new(host.as_str());
    let settings = context.settings();
    let resolved = tokio::select! {
        resolved = resolve(&settings, &target) => resolved,
        () = stop.cancelled() => return,
    };
    let _ = done.send(match resolved {
        Ok(resolved) => Done::Resolved {
            address: resolved.address(),
            host,
            user: resolved.user,
            jump: resolved.proxy_jump,
        },
        Err(SshError::Cancelled) => return,
        Err(error) => {
            // The card of the host says that it failed; why, which may run long, goes here.
            tracing::warn!(%host, error = %describe::chain(&error), "ssh -G failed");
            Done::NotResolved { host }
        }
    });
}

/// The session of a connected host, from its task; `None` if the host is gone.
pub(super) async fn share(handle: Option<HostHandle>) -> Option<Option<Arc<SftpFs>>> {
    let Some(handle) = handle else {
        return Some(None);
    };
    let (reply, shared) = oneshot::channel();
    handle.0.send(HostRequest::Share(reply)).ok()?;
    shared.await.ok().map(Some)
}

/// How long a silence lasts before the jobs on the host say so: [`QUIET_AFTER`], or the
/// timeout if that is shorter.
fn quiet_after(timeout: u16) -> Duration {
    match timeout {
        0 => QUIET_AFTER,
        timeout => QUIET_AFTER.min(Duration::from_secs(timeout.into())),
    }
}

/// How many whole `timeout`s of seconds the requests that wait have had no byte, as when the
/// connection is gone without either end noticing; always 0 if `timeout` is, which waits
/// forever (ADR 0099).
pub(super) fn timeouts(silence: Option<Duration>, timeout: u16) -> u64 {
    match silence {
        Some(silence) if timeout > 0 => silence.as_secs() / u64::from(timeout),
        _ => 0,
    }
}

/// Whether a connection idle for `idle` asks its server something, so that one that is gone
/// is found without waiting for the next request: after half of `timeout`, at most
/// [`PING_AFTER`]; never if `timeout` is 0, as nothing would come of it (ADR 0099).
pub(super) fn ping_due(idle: Duration, timeout: u16) -> bool {
    timeout > 0 && idle >= PING_AFTER.min(Duration::from_secs(timeout.into()) / 2)
}

/// A question the server answers from memory, waking no disk: the canonical form of `/`.
async fn ping(fs: &SftpFs) {
    let _ = fs.canonicalize(&RemotePath::root()).await;
}

/// Starts `program` with `args` in `dir` on the host of `session` for whoever sent `reply`, and
/// gives it to them once it runs there, or why not; once they no longer wait, the program goes.
async fn start(
    session: &Session,
    dir: RemotePath,
    program: &'static str,
    args: Vec<OsString>,
    mut reply: oneshot::Sender<Result<noc_process::Child, SshError>>,
) {
    let started = tokio::select! {
        started = session.spawn_in(dir.as_bytes(), program, &args) => started,
        () = reply.closed() => return,
    };
    let _ = reply.send(started);
}

/// A connection to a host: the session, an SFTP channel, and the ssh process behind it.
pub(super) struct Connection {
    session: Session,
    fs: SftpFs,
    process: ChannelProcess,
}

/// Connects to one host, serves its listings, and shuts the connection down.
pub(super) struct HostTask {
    pub(super) context: Arc<Context>,
    pub(super) host: String,
    pub(super) connection: u64,
    pub(super) stop: CancellationToken,
    pub(super) done: mpsc::UnboundedSender<Done>,
}

impl HostTask {
    pub(super) async fn run(self, askpass: Result<AskpassEnv, String>) {
        let reason = match self.connect(askpass).await {
            Ok(connection) => self.serve(connection).await,
            Err(reason) => reason,
        };
        let _ = self.done.send(Done::Closed {
            host: self.host.clone(),
            connection: self.connection,
            reason,
        });
    }

    /// Connects; the error is `None` if the attempt was stopped.
    async fn connect(
        &self,
        askpass: Result<AskpassEnv, String>,
    ) -> Result<Connection, Option<String>> {
        let askpass = askpass.map_err(Some)?;
        let settings = &self.context.settings();
        let failed = |error: SshError| describe::ssh_error(&error);
        tokio::select! {
            result = check_version(settings) => result.map_err(failed)?,
            () = self.stop.cancelled() => return Err(None),
        };
        let target = Target::new(self.host.as_str());
        let runtime_dir = &self.context.paths.runtime_dir;
        let session = Session::connect(settings, &target, runtime_dir, Some(askpass), &self.stop)
            .await
            .map_err(failed)?;
        let SftpChannel {
            stdin,
            stdout,
            mut process,
        } = match session.open_sftp() {
            Ok(channel) => channel,
            Err(error) => {
                session.close().await;
                return Err(failed(error));
            }
        };
        let fs = tokio::select! {
            fs = SftpFs::from_pipes(stdin, stdout) => fs,
            () = self.stop.cancelled() => {
                process.finish().await;
                session.close().await;
                return Err(None);
            }
        };
        match fs {
            Ok(fs) => {
                // Without multiplexing the channel connected; with it, the master did.
                process.stderr().forget().await;
                Ok(Connection {
                    session,
                    fs,
                    process,
                })
            }
            Err(error) => {
                // Without multiplexing, authentication happens here, and ssh says what failed.
                let _ = tokio::time::timeout(CHANNEL_EXIT_WAIT, process.wait()).await;
                let stderr = process.stderr().text();
                process.finish().await;
                session.close().await;
                Err(Some(describe::last_line(&stderr).map_or_else(
                    || describe::vfs_reason(&error).with_code(),
                    str::to_owned,
                )))
            }
        }
    }

    /// Serves requests until the connection is lost or asked to stop, then shuts it down.
    /// Returns why it ended: `None` if asked to stop.
    async fn serve(&self, connection: Connection) -> Option<String> {
        let Connection {
            session,
            fs,
            mut process,
        } = connection;
        let fs = Arc::new(fs);
        let (requests, mut incoming) = mpsc::unbounded_channel();
        let _ = self.done.send(Done::Connected {
            host: self.host.clone(),
            connection: self.connection,
            handle: HostHandle(requests),
        });
        let mut running: FuturesUnordered<Pin<Box<dyn Future<Output = Done> + Send + '_>>> =
            FuturesUnordered::new();
        running.push(Box::pin(self.find_home(&fs)));
        // Without the master, each command would connect, and may ask, again.
        if session.is_multiplexed() {
            running.push(self.identify(&session));
        }
        let mut check = tokio::time::interval(SILENCE_CHECK);
        check.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
        let mut pings = FuturesUnordered::new();
        let mut starting = FuturesUnordered::new();
        // The silence the app has been told of: since when, and how many timeouts of it.
        let mut told: Option<(Instant, u64)> = None;
        let reason = loop {
            tokio::select! {
                Some(request) = incoming.recv() => match request {
                    HostRequest::List(panel, request) => {
                        running.push(Box::pin(self.list(&fs, panel, request)));
                    }
                    HostRequest::CreateDir(panel, path) => {
                        running.push(Box::pin(self.create_dir(&fs, panel, path)));
                    }
                    HostRequest::Share(reply) => {
                        let _ = reply.send(Arc::clone(&fs));
                    }
                    HostRequest::Command { dir, shell, command, reply } => {
                        let built = session.command_in(dir.as_bytes(), shell.words(), &command).map_err(|error| {
                            describe::ssh_error(&error)
                                .unwrap_or_else(|| fl!("error-connection-closed"))
                        });
                        let _ = reply.send(built);
                    }
                    HostRequest::Spawn { dir, program, args, reply } => {
                        starting.push(start(&session, dir, program, args, reply));
                    }
                },
                Some(done) = running.next() => {
                    let _ = self.done.send(done);
                }
                Some(()) = pings.next() => {}
                Some(()) = starting.next() => {}
                () = self.stop.cancelled() => break None,
                () = session.closed() => {
                    break Some(describe::lost(&session.stderr(), session.exit_status()));
                }
                // Without multiplexing the channel is the connection.
                status = process.wait() => {
                    break Some(describe::lost(&process.stderr().text(), status));
                }
                _ = check.tick() => {
                    let timeout = self.context.config().ssh.sftp_timeout_secs;
                    told = self.tell_silence(fs.silent_since(), told, timeout);
                    if fs.idle().is_some_and(|idle| ping_due(idle, timeout)) {
                        pings.push(ping(&fs));
                    }
                }
            }
        };
        // Requests in flight are abandoned; dropping them is safe.
        drop(running);
        drop(pings);
        drop(starting);
        drop(incoming);
        // A job that shares the session still holds it; the session goes with that job, which,
        // with the channel gone, soon fails.
        if let Ok(fs) = Arc::try_unwrap(fs) {
            let _ = tokio::time::timeout(SFTP_CLOSE_TIMEOUT, fs.close()).await;
        }
        session.close().await;
        process.finish().await;
        reason
    }

    /// Tells the app of the silence of the server since `since`, if any, past what it was
    /// `told` of: that it is quiet, after a few seconds; each whole timeout of it, for
    /// Connection to ask; and that it has ended, with any byte. Returns what the app has been
    /// told now (ADR 0099).
    fn tell_silence(
        &self,
        since: Option<Instant>,
        told: Option<(Instant, u64)>,
        timeout: u16,
    ) -> Option<(Instant, u64)> {
        let (host, connection) = (self.host.clone(), self.connection);
        let since = since.filter(|since| since.elapsed() >= quiet_after(timeout));
        let mut told = match told {
            // Any byte ends a silence, and one that comes after it is another.
            Some((told, _)) if Some(told) != since => {
                let _ = self.done.send(Done::Heard {
                    host: host.clone(),
                    connection,
                });
                None
            }
            told => told,
        };
        let since = since?;
        let (_, asked) = told.get_or_insert_with(|| {
            let (host, connection) = (host.clone(), connection);
            let _ = self.done.send(Done::Quiet {
                host,
                connection,
                since,
            });
            (since, 0)
        });
        let timeouts = timeouts(Some(since.elapsed()), timeout);
        if timeouts > *asked {
            *asked = timeouts;
            let seconds = timeouts * u64::from(timeout);
            tracing::warn!(seconds, "no answer from the SFTP server");
            let _ = self.done.send(Done::Silent {
                host,
                connection,
                seconds,
            });
        }
        told
    }

    /// Who the connection runs as on the host, as `id -u` and `id -G` tell, for the panels to
    /// set apart what is its own (ADR 0097); with the names `id -un` and `id -Gn` give, which
    /// they show for those numbers (ADR 0098).
    fn identify<'a>(
        &self,
        session: &'a Session,
    ) -> Pin<Box<dyn Future<Output = Done> + Send + 'a>> {
        let (host, connection) = (self.host.clone(), self.connection);
        Box::pin(async move {
            let printed = |flag: &'static str| async move {
                let args = [OsString::from(flag)];
                let child = session.spawn_in(b"", "id", &args).await.ok()?;
                let output = child.wait_with_output().await.ok()?;
                output.status.success().then_some(output.stdout)
            };
            let (uid, groups, user, group_names) =
                tokio::join!(printed("-u"), printed("-G"), printed("-un"), printed("-Gn"));
            let identity = (uid.zip(groups))
                .and_then(|(uid, groups)| Identity::parse(&uid, &groups))
                .map(|identity| identity.named(user.as_deref(), group_names.as_deref()));
            Done::Identified {
                host,
                connection,
                identity,
            }
        })
    }

    /// The home directory of the connection, from which the app reads paths with `~` on it.
    async fn find_home(&self, fs: &SftpFs) -> Done {
        Done::Home {
            host: self.host.clone(),
            connection: self.connection,
            home: fs.home().await.ok(),
        }
    }

    async fn create_dir(&self, fs: &SftpFs, panel: PanelId, path: RemotePath) -> Done {
        let result = fs
            .create_dir(&path)
            .await
            .map_err(|error| Unmade::of(&error));
        let location = Location::Remote {
            host: self.host.clone(),
            path,
        };
        Done::Created {
            panel,
            location,
            result,
        }
    }

    /// Lists a remote directory. The empty path is where the host opens: the directory to
    /// resume, if it is still there, else its `start_dir`, else the remote home directory; a
    /// relative path starts at the home directory. The reply, or the failure, names it as an
    /// absolute path.
    pub(super) async fn list(&self, fs: &SftpFs, panel: PanelId, request: ListRequest) -> Done {
        let result = async {
            let Location::Remote { path, .. } = &request.location else {
                return Err(ListError::other(fl!("error-connection-closed")));
            };
            if !path.as_bytes().is_empty() {
                let path = if path.is_absolute() {
                    path.clone()
                } else {
                    let home = fs.home().await.map_err(|error| ListError::vfs(&error))?;
                    cd::from_home(&home, path)
                };
                return self
                    .list_dir(fs, path.clone())
                    .await
                    .map_err(|error| ListError::vfs(&error).at(self.remote(path)));
            }
            if let Some(dir) = &request.resume
                && let Ok(listed) = self.list_dir(fs, dir.clone()).await
            {
                return Ok(listed);
            }
            let path = self.start_dir(fs).await?;
            self.list_dir(fs, path.clone())
                .await
                .map_err(|error| ListError::vfs(&error).at(self.remote(path)))
        }
        .await;
        Done::Listed {
            panel,
            generation: request.generation,
            result,
        }
    }

    /// The directory the host opens in, with no directory to resume: its `start_dir`, else the
    /// remote home directory. A `start_dir` that cannot be resolved fails at its path, which
    /// goes from the home directory if it is relative.
    async fn start_dir(&self, fs: &SftpFs) -> Result<RemotePath, ListError> {
        let hosts = self.context.hosts();
        let Some(dir) = hosts.get(&self.host).and_then(|host| host.start_dir()) else {
            return fs.home().await.map_err(|error| ListError::vfs(&error));
        };
        let dir = RemotePath::from(dir);
        let error = match fs.canonicalize(&dir).await {
            Ok(path) => return Ok(path),
            Err(error) => ListError::vfs(&error),
        };
        let path = if dir.is_absolute() {
            Some(dir)
        } else {
            fs.home().await.ok().map(|home| home.join(dir.as_bytes()))
        };
        Err(match path {
            Some(path) => error.at(self.remote(path)),
            None => error,
        })
    }

    async fn list_dir(&self, fs: &SftpFs, path: RemotePath) -> Result<Listed, VfsError> {
        // No timeout, unlike locally: the server serves requests in order, so a statvfs that
        // hangs there would hold up the listing anyway.
        let (space, entries, this) =
            tokio::join!(space(fs, &path), fs.list_dir(&path), itself(fs, &path));
        Ok(Listed {
            location: self.remote(path),
            listing: Listing::Dir(entries?),
            this,
            space,
            // Those of who the connection runs as come with it (ADR 0098).
            owners: Names::default(),
        })
    }

    /// `path` on this host.
    fn remote(&self, path: RemotePath) -> Location {
        Location::Remote {
            host: self.host.clone(),
            path,
        }
    }
}
