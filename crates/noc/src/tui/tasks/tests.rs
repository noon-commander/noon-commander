use std::assert_matches;
use std::ffi::OsString;
use std::path::Path;
use std::process::Stdio;

use noc_config::{Config, HostConfig, Hosts, Paths, SftpHost};
use noc_ops::{Event, Step};
use noc_tools::fd;
use noc_tools::fd::Fd;
use noc_tools::ripgrep::{Hit, Query, Reading, Ripgrep};
use noc_tools::walk::Walk;
use noc_vfs::{RemotePath, SftpFs};
use tokio::process::Command;

use super::batching::Waiting;
use super::host::{ping_due, timeouts};
use super::*;
use crate::tui::app::TreeRequest;
use crate::tui::dialog::Chmod;
use crate::tui::theme::Theme;

const FAKE_SSH: &str = concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/../noc-ssh/tests/support/fake-ssh"
);

/// `$SFTP_SERVER`, or the first `sftp-server` in the usual places.
fn sftp_server() -> Option<PathBuf> {
    std::env::var_os("SFTP_SERVER")
        .filter(|program| !program.is_empty())
        .map(PathBuf::from)
        .or_else(|| {
            [
                "/usr/libexec/sftp-server",
                "/usr/lib/openssh/sftp-server",
                "/usr/libexec/openssh/sftp-server",
                "/usr/lib/ssh/sftp-server",
            ]
            .into_iter()
            .map(PathBuf::from)
            .find(|path| path.exists())
        })
}

/// A session with a local `sftp-server` that starts in `dir`; `None` without one.
pub(super) async fn local_sftp(dir: &Path) -> Option<(tokio::process::Child, SftpFs)> {
    let mut child = Command::new(sftp_server()?)
        .arg("-e")
        .arg("-d")
        .arg(dir)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .kill_on_drop(true)
        .spawn()
        .unwrap();
    let stdin = child.stdin.take().unwrap();
    let stdout = child.stdout.take().unwrap();
    let fs = SftpFs::from_pipes(stdin, stdout).await.unwrap();
    Some((child, fs))
}

/// A handle to a host whose task shares `fs`, until the handle and its copies go.
pub(super) fn sharing(fs: SftpFs) -> HostHandle {
    let (handle, mut requests) = HostHandle::channel();
    let fs = Arc::new(fs);
    tokio::spawn(async move {
        while let Some(request) = requests.recv().await {
            if let HostRequest::Share(reply) = request {
                let _ = reply.send(Arc::clone(&fs));
            }
        }
    });
    handle
}

#[tokio::test]
async fn a_job_takes_the_session_of_the_next_connection_once_one_is_lost() {
    let tmp = tempfile::tempdir().unwrap();
    let root = std::fs::canonicalize(tmp.path()).unwrap();
    std::fs::write(root.join("a"), b"a").unwrap();
    let (Some((mut first_server, first)), Some((_second_server, second))) =
        (local_sftp(&root).await, local_sftp(&root).await)
    else {
        return;
    };
    let path = RemotePath::from(root.join("a").to_str().unwrap());
    let within = |work| tokio::time::timeout(Duration::from_secs(10), work);

    let relink = Relink::new(sharing(first));
    let queued = relink.link();
    let fs = Rejoin::new(relink.link());
    assert!(!fs.reconnected());
    assert!(within(fs.metadata(&path)).await.unwrap().is_ok());
    let writing = fs.hold_connection();
    let publishing = fs.hold_connection();
    assert!(writing() && publishing());
    // The connection is lost: what the job tries fails, until the host is back.
    first_server.kill().await.unwrap();
    assert!(within(fs.metadata(&path)).await.unwrap().is_err());
    assert!(within(fs.metadata(&path)).await.unwrap().is_err());
    relink.connected(sharing(second));
    assert!(!writing() && !publishing());
    drop(publishing);
    assert!(fs.remove_file(&path).await.is_err());
    assert_eq!(std::fs::read(root.join("a")).unwrap(), b"a");
    drop(writing);
    assert!(within(fs.metadata(&path)).await.unwrap().is_ok());
    assert!(fs.reconnected());
    assert!(!Rejoin::new(queued).reconnected());
    assert!(!Rejoin::new(relink.link()).reconnected());

    // A host whose task is gone has no session to give.
    let (gone, requests) = HostHandle::channel();
    drop(requests);
    let fs = Rejoin::new(Relink::new(gone).link());
    assert!(within(fs.metadata(&path)).await.unwrap().is_err());
}

/// Writes `script` to `path` as a program, through a child: this process never has the file
/// open for writing, which a test in another thread could pass on to its child until that
/// child's exec, and Linux runs no file open for writing (ETXTBSY).
fn write_program(path: &Path, script: &str) {
    let mut writer = std::process::Command::new("/bin/sh")
        .args(["-c", r#"cat > "$1" && chmod 755 "$1""#, "sh"])
        .arg(path)
        .stdin(Stdio::piped())
        .spawn()
        .unwrap();
    let mut stdin = writer.stdin.take().unwrap();
    std::io::Write::write_all(&mut stdin, script.as_bytes()).unwrap();
    drop(stdin);
    assert!(writer.wait().unwrap().success());
}

/// The next of `events` that `pick` takes, skipping the others.
async fn next<T>(
    events: &mut mpsc::UnboundedReceiver<Done>,
    mut pick: impl FnMut(Done) -> Option<T>,
) -> T {
    let wait = async {
        loop {
            if let Some(found) = pick(events.recv().await.unwrap()) {
                return found;
            }
        }
    };
    tokio::time::timeout(Duration::from_secs(30), wait)
        .await
        .unwrap()
}

/// The task of a host `web` connected through the fake ssh, with `ssh.sftp_timeout_secs` at
/// 1, whose `sftp-server` a test can stop.
struct Stoppable {
    _dirs: [tempfile::TempDir; 2],
    events: mpsc::UnboundedReceiver<Done>,
    handle: HostHandle,
    fs: Arc<SftpFs>,
    pid: String,
    /// Stops the task, as the app does when it gives the connection up.
    give_up: CancellationToken,
}

impl Stoppable {
    async fn connect() -> Option<Self> {
        let server = sftp_server()?;
        let tmp = tempfile::tempdir().unwrap();
        let root = std::fs::canonicalize(tmp.path()).unwrap();
        // Short, so the control socket fits in `sun_path`.
        let runtime = tempfile::Builder::new()
            .prefix("st")
            .tempdir_in("/tmp")
            .unwrap();
        let pid_file = root.join("sftp-server.pid");
        let sftp = root.join("sftp-server");
        let script = format!(
            "#!/bin/sh\necho $$ > '{}'\nexec '{}' \"$@\"\n",
            pid_file.display(),
            server.display()
        );
        write_program(&sftp, &script);
        let ssh = root.join("ssh");
        let script = format!(
            "#!/bin/sh\nFAKE_SSH_SFTP_SERVER='{}' FAKE_SSH_ROOT='{}' exec '{FAKE_SSH}' \"$@\"\n",
            sftp.display(),
            root.display()
        );
        write_program(&ssh, &script);
        let mut config = Config::default();
        config.ssh.program = ssh;
        config.ssh.sftp_timeout_secs = 1;
        let env =
            |name: &str| (name == "XDG_RUNTIME_DIR").then(|| runtime.path().as_os_str().to_owned());
        let paths = Paths::resolve(&root, rustix::process::getuid().as_raw(), &env);
        paths.ensure_runtime_dir().unwrap();
        let (askpass, _prompts) =
            AskpassServer::bind(&paths.runtime_dir, PathBuf::from("/bin/false")).unwrap();
        let context = Context::new(paths, config, root.join("config.toml"), Hosts::default());
        let (done, mut events) = mpsc::unbounded_channel();
        let give_up = CancellationToken::new();
        let task = HostTask {
            context: Arc::new(context),
            host: "web".to_owned(),
            connection: 1,
            stop: give_up.clone(),
            done,
        };
        tokio::spawn(task.run(Ok(askpass.env("web"))));
        let handle = next(&mut events, |done| match done {
            Done::Connected { handle, .. } => Some(handle),
            _ => None,
        })
        .await;
        let fs = share(Some(handle.clone())).await.unwrap().unwrap();
        fs.metadata(&RemotePath::from(".")).await.unwrap();
        let pid = std::fs::read_to_string(&pid_file).unwrap();
        Some(Self {
            _dirs: [tmp, runtime],
            events,
            handle,
            fs,
            pid: pid.trim().to_owned(),
            give_up,
        })
    }

    /// Sends the server `signal`: `-STOP`, and from then on it says nothing, or `-CONT`.
    fn signal(&self, signal: &str) {
        let status = std::process::Command::new("kill")
            .args([signal, &self.pid])
            .status();
        assert!(status.unwrap().success());
    }

    /// A request to the server, in a task of its own.
    fn request(&self) -> tokio::task::JoinHandle<Result<noc_vfs::Metadata, VfsError>> {
        let fs = Arc::clone(&self.fs);
        tokio::spawn(async move { fs.metadata(&RemotePath::from(".")).await })
    }

    /// Since when the server has said nothing, as the next [`Done::Quiet`] tells.
    async fn quiet(&mut self) -> Instant {
        next(&mut self.events, |done| match done {
            Done::Quiet { since, .. } => Some(since),
            _ => None,
        })
        .await
    }

    /// The seconds of the next [`Done::Silent`].
    async fn silent(&mut self) -> u64 {
        next(&mut self.events, |done| match done {
            Done::Silent { seconds, .. } => Some(seconds),
            _ => None,
        })
        .await
    }

    /// Waits for [`Done::Heard`]; fails on a [`Done::Silent`] before it.
    async fn heard(&mut self) {
        next(&mut self.events, |done| match done {
            Done::Heard { .. } => Some(()),
            Done::Silent { seconds, .. } => panic!("silent for {seconds} s again"),
            _ => None,
        })
        .await;
    }

    /// Why the connection ended.
    async fn closed(&mut self) -> Option<String> {
        next(&mut self.events, |done| match done {
            Done::Closed { reason, .. } => Some(reason),
            _ => None,
        })
        .await
    }
}

async fn answer_of<T>(request: tokio::task::JoinHandle<T>) -> T {
    let answer = tokio::time::timeout(Duration::from_secs(30), request).await;
    answer.expect("the request still waits").unwrap()
}

#[tokio::test]
async fn cancelling_a_viewer_read_while_the_host_is_silent_returns_no_part() {
    let tmp = tempfile::tempdir().unwrap();
    let (context, _runtime) = context_under(tmp.path());
    let (done, mut reports) = mpsc::unbounded_channel();
    let tasks = Tasks::start(context, done).await;
    let (host, mut requests) = HostHandle::channel();
    let stop = CancellationToken::new();
    tasks.read(ReadRequest {
        id: 7,
        location: Location::Remote {
            host: "web".to_owned(),
            path: RemotePath::new(b"/file".to_vec()),
        },
        host: Some(host),
        want: tree_viewer().want().unwrap(),
        stop: stop.clone(),
        cancel: CancellationToken::new(),
    });
    let Some(HostRequest::Share(reply)) = requests.recv().await else {
        panic!("expected a request for the session");
    };
    stop.cancel();
    let result = next(&mut reports, |done| match done {
        Done::Read { id: 7, result } => Some(result),
        _ => None,
    })
    .await;
    assert_eq!(result.unwrap(), None);
    assert!(reply.is_closed());
}

#[tokio::test]
async fn f4_reads_the_start_of_regular_files_alone_and_follows_symlinks() {
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path();
    std::fs::write(root.join("text"), "text").unwrap();
    std::fs::write(root.join("binary"), b"a\0b").unwrap();
    // Opened, here or on a host, it would wait for a writer.
    let status = std::process::Command::new("mkfifo")
        .arg(root.join("fifo"))
        .status()
        .unwrap();
    assert!(status.success(), "mkfifo: {status}");
    // A symlink stands for the file it leads to, and tells where that is.
    std::os::unix::fs::symlink("text", root.join("link")).unwrap();
    std::os::unix::fs::symlink("nowhere", root.join("dangling")).unwrap();
    // F4 on a host would copy all of a directory.
    std::fs::create_dir(root.join("dir")).unwrap();
    std::os::unix::fs::symlink("dir", root.join("to-dir")).unwrap();
    let sniffed = |binary, size| Sniffed {
        binary,
        size,
        real: None,
    };
    let expected = [
        ("text", sniffed(false, Some(4)), None),
        ("binary", sniffed(true, Some(3)), None),
        ("fifo", sniffed(false, None), None),
        ("link", sniffed(false, Some(4)), Some("text")),
    ];
    let canonical = std::fs::canonicalize(root).unwrap();
    for (name, expected, real) in &expected {
        let local = sniff_in(&LocalFs, &root.join(name)).await.unwrap();
        let real = real.map(|real| canonical.join(real));
        assert_eq!(local, (expected.clone(), real), "{name}");
    }
    let refused = ["dangling", "dir", "to-dir"];
    for name in refused {
        assert!(
            sniff_in(&LocalFs, &root.join(name)).await.is_err(),
            "{name}"
        );
    }
    let Some((_child, fs)) = local_sftp(root).await else {
        return;
    };
    for (name, expected, real) in &expected {
        let remote = sniff_in(&fs, &RemotePath::from(*name)).await.unwrap();
        let real = real.map(|real| RemotePath::from(canonical.join(real).to_str().unwrap()));
        assert_eq!(remote, (expected.clone(), real), "{name}");
    }
    for name in refused {
        assert!(
            sniff_in(&fs, &RemotePath::from(name)).await.is_err(),
            "{name}"
        );
    }
}

#[tokio::test]
async fn g_s_finds_where_a_symlink_leads_through_every_symlink_on_the_way() {
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path();
    std::fs::create_dir(root.join("dir")).unwrap();
    std::fs::write(root.join("dir/file"), "x").unwrap();
    std::os::unix::fs::symlink("dir", root.join("via")).unwrap();
    std::os::unix::fs::symlink("via/file", root.join("link")).unwrap();
    std::os::unix::fs::symlink("nowhere", root.join("dangling")).unwrap();
    let canonical = std::fs::canonicalize(root).unwrap();
    let found = follow(&Location::Local(root.join("link")), None).await;
    assert_eq!(found, Ok(Location::Local(canonical.join("dir/file"))));
    let dangling = follow(&Location::Local(root.join("dangling")), None).await;
    assert!(dangling.is_err());
    let Some((_child, fs)) = local_sftp(root).await else {
        return;
    };
    let (real, metadata) = resolve_link(&fs, &RemotePath::from("link")).await.unwrap();
    let file = canonical.join("dir/file");
    assert_eq!(real, RemotePath::from(file.to_str().unwrap()));
    assert_eq!(metadata.kind, FileKind::File);
    assert!(
        resolve_link(&fs, &RemotePath::from("dangling"))
            .await
            .is_err()
    );
}

#[tokio::test]
async fn a_host_whose_sftp_server_says_nothing_is_asked_about_at_each_timeout() {
    let Some(mut host) = Stoppable::connect().await else {
        return;
    };
    host.signal("-STOP");
    let request = host.request();
    let since = host.quiet().await;
    assert!(since.elapsed() >= Duration::from_secs(1), "{since:?}");
    // A whole number of timeouts: 1, or more on a machine so busy that the check came late.
    let first = host.silent().await;
    assert!(first >= 1);
    // Waiting: the app is told again after another timeout.
    assert!(host.silent().await > first);
    host.signal("-CONT");
    host.heard().await;
    assert!(answer_of(request).await.is_ok(), "the connection stayed");
}

#[tokio::test]
async fn a_silent_host_given_up_fails_the_requests_that_wait() {
    let Some(mut host) = Stoppable::connect().await else {
        return;
    };
    host.signal("-STOP");
    let request = host.request();
    assert!(host.silent().await >= 1);
    // Both Reconnect and Disconnect stop the task.
    host.give_up.cancel();
    assert_eq!(host.closed().await, None);
    // The request fails, so the job that made it can wait for Retry.
    assert!(answer_of(request).await.is_err());
}

#[tokio::test]
async fn an_idle_host_asks_its_server_so_that_one_gone_is_found_too() {
    let Some(mut host) = Stoppable::connect().await else {
        return;
    };
    host.signal("-STOP");
    // Nothing waits: the ping after half the timeout finds it out.
    assert!(host.silent().await >= 1);
}

#[tokio::test]
async fn a_host_gives_a_program_once_it_runs_there_and_id_tells_who_the_connection_is() {
    let Some(mut host) = Stoppable::connect().await else {
        return;
    };
    let args = vec![OsString::from("%s"), OsString::from("here")];
    let child = remote_spawn(&host.handle, RemotePath::default(), "printf", args);
    let output = child.await.unwrap().wait_with_output().await.unwrap();
    assert_eq!(output.stdout, b"here", "without the marker before it");
    let identity = next(&mut host.events, |done| match done {
        Done::Identified { identity, .. } => Some(identity),
        _ => None,
    })
    .await;
    assert!(identity.is_some());
}

#[test]
fn the_silence_counts_in_whole_timeouts_and_0_waits_forever() {
    let silence = |seconds| Some(Duration::from_millis(seconds));
    assert_eq!(timeouts(None, 60), 0, "nothing waits");
    assert_eq!(timeouts(silence(59_999), 60), 0);
    assert_eq!(timeouts(silence(60_000), 60), 1);
    assert_eq!(timeouts(silence(185_000), 60), 3);
    assert_eq!(timeouts(silence(3_600_000), 0), 0);
}

#[test]
fn an_idle_connection_pings_after_half_the_timeout_at_most_30_seconds() {
    let seconds = Duration::from_secs;
    assert!(!ping_due(seconds(29), 60));
    assert!(ping_due(seconds(30), 60));
    assert!(ping_due(seconds(30), 600), "at most 30 seconds");
    assert!(ping_due(Duration::from_millis(500), 1));
    assert!(
        !ping_due(seconds(3600), 0),
        "0 waits forever, so it never asks"
    );
}

fn task(dir: &Path, start_dir: Option<&str>) -> HostTask {
    let mut hosts = Hosts::default();
    let host = SftpHost {
        start_dir: start_dir.map(str::to_owned),
        ..SftpHost::default()
    };
    hosts.hosts.insert("web".to_owned(), HostConfig::Sftp(host));
    let paths = Paths::resolve(dir, 501, &|_| None);
    let context = Context::new(paths, Config::default(), dir.join("config.toml"), hosts);
    HostTask {
        context: Arc::new(context),
        host: "web".to_owned(),
        connection: 1,
        stop: CancellationToken::new(),
        done: mpsc::unbounded_channel().0,
    }
}

/// Where opening `web` lands, resuming `resume`; else where it failed, if the failure says.
async fn opened(
    task: &HostTask,
    fs: &SftpFs,
    resume: Option<&Path>,
) -> Result<String, Option<String>> {
    listed_at(task, fs, "", resume).await
}

/// Where listing `path` on `web` lands, as [`opened`] says.
async fn listed_at(
    task: &HostTask,
    fs: &SftpFs,
    path: &str,
    resume: Option<&Path>,
) -> Result<String, Option<String>> {
    let request = ListRequest {
        generation: 1,
        location: Location::Remote {
            host: "web".to_owned(),
            path: RemotePath::from(path),
        },
        resume: resume.map(|path| RemotePath::from(path.to_str().unwrap())),
    };
    let panel = PanelId {
        side: crate::tui::app::Side::Left,
        tab: 1,
    };
    let Done::Listed { result, .. } = task.list(fs, panel, request).await else {
        panic!("expected a listing");
    };
    let path = |location: Location| match location {
        Location::Remote { path, .. } => String::from_utf8_lossy(path.as_bytes()).into_owned(),
        other @ Location::Local(_) => panic!("expected a remote location, got {other:?}"),
    };
    result
        .map(|listed| path(listed.location))
        .map_err(|error| error.location.map(path))
}

#[tokio::test]
async fn a_host_opens_where_it_left_off_else_at_its_start_dir_else_at_home() {
    let tmp = tempfile::tempdir().unwrap();
    let root = std::fs::canonicalize(tmp.path()).unwrap();
    std::fs::create_dir_all(root.join("www/app")).unwrap();
    let Some((_child, fs)) = local_sftp(&root).await else {
        return;
    };
    let text = |path: &Path| path.to_str().unwrap().to_owned();
    let with_start = task(&root, Some("www"));
    let app = root.join("www/app");
    assert_eq!(opened(&with_start, &fs, Some(&app)).await, Ok(text(&app)));
    let gone = root.join("gone");
    assert_eq!(
        opened(&with_start, &fs, Some(&gone)).await,
        Ok(text(&root.join("www"))),
        "a directory that is gone falls back to start_dir"
    );
    let plain = task(&root, None);
    assert_eq!(opened(&plain, &fs, Some(&gone)).await, Ok(text(&root)));
    // A missing start_dir reports its path so the user can go up or change it.
    let absolute = text(&root.join("gone/deeper"));
    for (start_dir, path) in [
        ("missing", root.join("missing")),
        ("missing/deeper", root.join("missing/deeper")),
        (absolute.as_str(), root.join("gone/deeper")),
    ] {
        let missing = task(&root, Some(start_dir));
        assert_eq!(
            opened(&missing, &fs, None).await,
            Err(Some(text(&path))),
            "{start_dir}"
        );
    }
}

#[tokio::test]
async fn a_relative_path_lists_from_the_home_directory_as_an_absolute_one() {
    let tmp = tempfile::tempdir().unwrap();
    let root = std::fs::canonicalize(tmp.path()).unwrap();
    let home = root.join("home/me");
    std::fs::create_dir_all(home.join("app")).unwrap();
    let Some((_child, fs)) = local_sftp(&home).await else {
        return;
    };
    let text = |path: &Path| path.to_str().unwrap().to_owned();
    let task = task(&root, Some("app"));
    for (path, expected) in [
        (".", home.clone()),
        ("..", root.join("home")),
        ("app/../app", home.join("app")),
    ] {
        assert_eq!(
            listed_at(&task, &fs, path, None).await,
            Ok(text(&expected)),
            "{path}: from home, not start_dir"
        );
    }
    assert_eq!(
        listed_at(&task, &fs, "gone", None).await,
        Err(Some(text(&home.join("gone")))),
        "a failure names it too"
    );
}

#[tokio::test]
async fn a_listing_comes_with_the_directory_itself_as_its_parent_lists_it() {
    let tmp = tempfile::tempdir().unwrap();
    let root = std::fs::canonicalize(tmp.path()).unwrap();
    std::fs::create_dir(root.join("dir")).unwrap();
    std::os::unix::fs::symlink("dir", root.join("link")).unwrap();
    let this = |path: &Path| {
        let location = Location::Local(path.to_path_buf());
        async move { list(location).await.unwrap().this }
    };
    let dir = this(&root.join("dir")).await.unwrap();
    assert_eq!(
        (dir.name.as_slice(), dir.metadata.kind),
        (&b"dir"[..], FileKind::Dir)
    );
    let link = this(&root.join("link")).await.unwrap();
    assert_eq!(link.metadata.kind, FileKind::Symlink, "not followed");
    assert_eq!(link.target_kind, Some(FileKind::Dir));
    assert_eq!(link.link_target.as_deref(), Some(&b"dir"[..]));
    assert_eq!(this(Path::new("/")).await, None, "a `/` has no parent");

    let Some((_child, fs)) = local_sftp(&root).await else {
        return;
    };
    let request = ListRequest {
        generation: 1,
        location: Location::Remote {
            host: "web".to_owned(),
            path: RemotePath::from(root.join("dir").to_str().unwrap()),
        },
        resume: None,
    };
    let panel = PanelId {
        side: crate::tui::app::Side::Left,
        tab: 1,
    };
    let Done::Listed { result, .. } = task(&root, None).list(&fs, panel, request).await else {
        panic!("expected a listing");
    };
    let this = result.unwrap().this.unwrap();
    assert_eq!(
        (this.name.as_slice(), this.metadata.kind),
        (&b"dir"[..], FileKind::Dir)
    );
    for path in [".", ".."] {
        assert!(
            itself(&fs, &RemotePath::from(path)).await.is_none(),
            "not an entry as its parent lists it: {path}"
        );
    }
}

#[tokio::test]
async fn ownership_accepts_names_or_decimal_ids_and_leaves_empty_fields_alone() {
    let names = Names::local(&BTreeSet::from([0]), &BTreeSet::from([0]));
    let cases = [
        (["", "00020"], (None, Some(20))),
        (["4294967294", ""], (Some(u32::MAX - 1), None)),
        (["root", &names.groups[&0]], (Some(0), Some(0))),
    ];
    for (input, expected) in cases {
        let owner = check_owner(input.map(str::to_owned)).await.unwrap();
        assert_eq!((owner.uid, owner.gid), expected);
    }
    for (input, field) in [
        (["4294967295", "10"], Account::User),
        (["", "4294967296"], Account::Group),
        (["", "noc/no-such-group"], Account::Group),
        (["noc/no-such-user", "0"], Account::User),
    ] {
        let (invalid, _) = check_owner(input.map(str::to_owned)).await.unwrap_err();
        assert_eq!(invalid, field);
    }
}

#[tokio::test]
async fn a_local_listing_comes_with_the_names_of_its_owners() {
    use std::collections::BTreeSet;

    let tmp = tempfile::tempdir().unwrap();
    std::fs::write(tmp.path().join("file"), "").unwrap();
    let listed = list(Location::Local(tmp.path().to_path_buf()))
        .await
        .unwrap();
    let Listing::Dir(entries) = &listed.listing;
    let uids: BTreeSet<u32> = entries
        .iter()
        .filter_map(|entry| entry.metadata.uid)
        .collect();
    let gids: BTreeSet<u32> = entries
        .iter()
        .filter_map(|entry| entry.metadata.gid)
        .collect();
    assert_eq!(uids, BTreeSet::from([rustix::process::geteuid().as_raw()]));
    assert_eq!(listed.owners, Names::local(&uids, &gids));
}

#[tokio::test]
async fn names_to_complete_tell_directories_and_links_to_them() {
    let tmp = tempfile::tempdir().unwrap();
    std::fs::create_dir(tmp.path().join("dir")).unwrap();
    std::fs::write(tmp.path().join("file"), "").unwrap();
    std::os::unix::fs::symlink("dir", tmp.path().join("link")).unwrap();
    let dir = Some(Location::Local(tmp.path().to_path_buf()));
    let mut names: Vec<_> = names_in(dir, None)
        .await
        .unwrap()
        .into_iter()
        .map(|entry| (entry.name, entry.metadata.kind, entry.target_kind))
        .collect();
    names.sort_by(|one, other| one.0.cmp(&other.0));
    assert_eq!(
        names,
        [
            (b"dir".to_vec(), FileKind::Dir, None),
            (b"file".to_vec(), FileKind::File, None),
            (b"link".to_vec(), FileKind::Symlink, Some(FileKind::Dir))
        ]
    );
    let missing = Some(Location::Local(tmp.path().join("gone")));
    assert!(names_in(missing, None).await.is_err());
    let remote = Location::Remote {
        host: "web".to_owned(),
        path: RemotePath::from("/srv"),
    };
    assert_eq!(names_in(Some(remote), None).await, Ok(Vec::new()));
}

#[tokio::test]
async fn ssh_g_reports_the_address_of_a_host_or_why_it_has_none() {
    let tmp = tempfile::tempdir().unwrap();
    let context = |program: &Path| {
        let mut config = Config::default();
        config.ssh.program = program.to_path_buf();
        let paths = Paths::resolve(tmp.path(), 501, &|_| None);
        let file = tmp.path().join("config.toml");
        Arc::new(Context::new(paths, config, file, Hosts::default()))
    };
    let fake = Path::new(FAKE_SSH);
    let (done, mut results) = mpsc::unbounded_channel();
    let stop = CancellationToken::new;
    let web = context(fake);
    resolve_address(web, "web".to_owned(), stop(), done.clone()).await;
    let Some(Done::Resolved {
        host,
        address,
        user,
        jump,
    }) = results.recv().await
    else {
        panic!("expected an address");
    };
    let resolved = (host.as_str(), address.as_str(), user.as_str(), jump);
    assert_eq!(resolved, ("web", "tester@web.example", "tester", None));
    let cache = tmp.path().join(".cache/noc");
    assert!(!cache.exists(), "nothing cached");

    let missing = context(&tmp.path().join("no-ssh"));
    resolve_address(missing, "db".to_owned(), stop(), done).await;
    let Some(Done::NotResolved { host }) = results.recv().await else {
        panic!("expected that there is none");
    };
    assert_eq!(host, "db");
}

#[tokio::test]
async fn host_saves_are_written_in_the_order_sent_and_all_before_their_task_ends() {
    let tmp = tempfile::tempdir().unwrap();
    let paths = Paths::resolve(tmp.path(), 501, &|_| None);
    let file = tmp.path().join("config.toml");
    let context = Arc::new(Context::new(
        paths,
        Config::default(),
        file,
        Hosts::default(),
    ));
    let (done, mut reports) = mpsc::unbounded_channel();
    let mut saving = JoinSet::new();
    let saves = save_hosts(Arc::clone(&context), done, &mut saving);
    let dir = |n: usize| format!("/srv/{n}");
    for n in 0..20 {
        let host = SftpHost {
            start_dir: Some(dir(n)),
            ..SftpHost::default()
        };
        saves
            .send(("web".to_owned(), Some(HostConfig::Sftp(host))))
            .unwrap();
    }
    drop(saves);
    saving.join_next().await.unwrap().unwrap();
    let start_dir = |hosts: &Hosts| {
        hosts
            .get("web")
            .and_then(HostConfig::start_dir)
            .map(str::to_owned)
    };
    for n in 0..20 {
        let Some(Done::HostSaved { host, result, .. }) = reports.recv().await else {
            panic!("expected a report");
        };
        assert_eq!(
            host.as_ref().and_then(HostConfig::start_dir),
            Some(dir(n).as_str())
        );
        assert_eq!(
            start_dir(&result.unwrap()),
            Some(dir(n)),
            "read again after its own write"
        );
    }
    assert_eq!(start_dir(&context.hosts()), Some(dir(19)));
    let written = Hosts::load(&context.hosts_file).unwrap();
    assert_eq!(
        start_dir(&written),
        Some(dir(19)),
        "the last one sent stays"
    );
}

/// A context whose files are under `root`, and the temporary runtime directory it has, for the
/// askpass bridge.
fn context_under(root: &Path) -> (Arc<Context>, tempfile::TempDir) {
    // Short, so the socket of the askpass bridge fits in `sun_path`.
    let runtime = tempfile::Builder::new()
        .prefix("st")
        .tempdir_in("/tmp")
        .unwrap();
    let env =
        |name: &str| (name == "XDG_RUNTIME_DIR").then(|| runtime.path().as_os_str().to_owned());
    let paths = Paths::resolve(root, rustix::process::getuid().as_raw(), &env);
    let config_file = root.join("config.toml");
    let context = Context::new(paths, Config::default(), config_file, Hosts::default());
    (Arc::new(context), runtime)
}

#[tokio::test]
async fn quitting_waits_for_every_change_of_a_state_file_sent() {
    let tmp = tempfile::tempdir().unwrap();
    let root = std::fs::canonicalize(tmp.path()).unwrap();
    let (context, _runtime) = context_under(&root);
    let (done, mut reports) = mpsc::unbounded_channel();
    let mut tasks = Tasks::start(Arc::clone(&context), done).await;
    let mut config = Config::default();
    config.ui.show_hidden = !config.ui.show_hidden;
    let tab = noc_config::SavedTab {
        place: noc_config::Place::Local("~".to_owned()),
        sort: noc_config::SortBy::default(),
        descending: false,
        cursor: None,
        current: false,
    };
    let workspace = noc_config::Workspace {
        name: "work".to_owned(),
        active: noc_config::PanelSide::default(),
        left: vec![tab.clone()],
        right: vec![tab],
    };
    let entry = HistoryEntry {
        command: "make".to_owned(),
        host: None,
        dir: "/src".to_owned(),
        time: 0,
    };
    let recent = Recent {
        hosts: vec!["web".to_owned()],
        volumes: Vec::new(),
    };
    tasks.run(vec![
        Effect::SaveConfig {
            old: Box::default(),
            new: Box::new(config.clone()),
            config: Box::new(config),
        },
        Effect::Workspaces(WorkspaceChange::Save(workspace)),
        Effect::History(HistoryChange::Add { entry, size: 10 }),
        Effect::Recent(RecentChange::Save(recent.clone())),
    ]);
    let started = tokio::time::Instant::now();
    assert!(tasks.shutdown(&mut reports).await, "all of it done");
    assert!(
        reports.is_empty(),
        "the reports there after the waits are read"
    );
    assert!(
        started.elapsed() < SHUTDOWN_TIMEOUT,
        "a queue kept its sender"
    );
    let config = std::fs::read_to_string(&context.config_file).unwrap();
    assert!(config.contains("show_hidden"), "{config}");
    let workspaces = Workspaces::load(&context.paths.workspaces_file()).unwrap();
    assert_eq!(workspaces.workspaces[0].name, "work");
    let history = noc_config::History::load(&context.paths.history_file()).unwrap();
    assert_eq!(history.commands[0].command, "make");
    assert_eq!(Recent::load(&context.paths.recent_file()).unwrap(), recent);
}

#[tokio::test]
async fn quitting_waits_for_a_file_being_saved_then_saves_those_that_waited_in_turn() {
    let tmp = tempfile::tempdir().unwrap();
    let root = std::fs::canonicalize(tmp.path()).unwrap();
    let (context, _runtime) = context_under(&root);
    let (done, mut reports) = mpsc::unbounded_channel();
    let mut tasks = Tasks::start(context, done).await;
    let location = Location::Local(root.join("SUMS"));
    let save = |bytes: &[u8], replace| Effect::WriteFile {
        location: location.clone(),
        bytes: bytes.to_vec(),
        replace,
        atomic: true,
        host: None,
    };
    tasks.run(vec![save(b"1", false)]);
    let in_time = tasks
        .finish_jobs(vec![VecDeque::from([save(b"2", true), save(b"3", false)])])
        .await;
    assert!(in_time);
    assert_eq!(std::fs::read(root.join("SUMS")).unwrap(), b"2");
    let names: Vec<_> = (std::fs::read_dir(&root).unwrap())
        .map(|entry| entry.unwrap().file_name())
        .collect();
    assert!(
        !names
            .iter()
            .any(|name| name.to_string_lossy().starts_with(".SUMS")),
        "no unfinished file: {names:?}"
    );
    let written: Vec<_> = std::iter::from_fn(|| reports.try_recv().ok())
        .filter(|report| matches!(report, Done::Written { .. }))
        .collect();
    assert_matches!(
        &written[..],
        [
            Done::Written { result: Ok(()), .. },
            Done::Written { result: Ok(()), .. },
            Done::Written {
                result: Err(Refused::Taken(_)),
                ..
            },
        ],
        "in turn, the last on the name the one before took"
    );
    let taken = written.into_iter().next_back().and_then(unsaved);
    let path = root.join("SUMS");
    assert_eq!(
        taken,
        Some(format!(
            "Cannot save the file\n  {}\n  Already exists",
            path.display()
        )),
        "asked about by no one"
    );
}

#[tokio::test]
async fn quitting_waits_for_the_renames_under_way() {
    let tmp = tempfile::tempdir().unwrap();
    let root = std::fs::canonicalize(tmp.path()).unwrap();
    let (context, _runtime) = context_under(&root);
    let (done, mut reports) = mpsc::unbounded_channel();
    let mut tasks = Tasks::start(context, done).await;
    for name in ["a", "b", "c"] {
        std::fs::write(root.join(name), name).unwrap();
    }
    let at = |name: &str| Location::Local(root.join(name));
    let rename = |from: &str, to: &str| Effect::Rename {
        panel: PanelId {
            side: crate::tui::app::Side::Left,
            tab: 1,
        },
        from: at(from),
        to: at(to),
        replace: false,
        host: None,
    };
    tasks.run(vec![rename("a", "d"), rename("b", "c")]);
    assert!(tasks.finish_jobs(Vec::new()).await);
    assert_eq!(std::fs::read(root.join("d")).unwrap(), b"a");
    let taken = std::iter::from_fn(|| reports.try_recv().ok())
        .filter(|report| matches!(report, Done::Renamed { result: Err(_), .. }))
        .map(unsaved)
        .collect::<Vec<_>>();
    let path = root.join("b");
    assert_eq!(
        taken,
        [Some(format!(
            "Cannot rename\n  {}\n  \"c\" already exists",
            path.display()
        ))],
        "asked about by no one"
    );
}

#[tokio::test]
async fn quitting_saves_what_waited_for_a_file_while_a_save_to_another_hangs() {
    let tmp = tempfile::tempdir().unwrap();
    let root = std::fs::canonicalize(tmp.path()).unwrap();
    let (context, _runtime) = context_under(&root);
    let (done, mut reports) = mpsc::unbounded_channel();
    let mut tasks = Tasks::start(context, done).await;
    // A host that never shares its session, until it goes.
    let (host, requests) = HostHandle::channel();
    let here = Location::Local(root.join("SUMS"));
    let there = Location::Remote {
        host: "web".to_owned(),
        path: RemotePath::from("/srv/SUMS"),
    };
    let save = |location: &Location, bytes: &[u8], host| Effect::WriteFile {
        location: location.clone(),
        bytes: bytes.to_vec(),
        replace: true,
        atomic: true,
        host,
    };
    tasks.run(vec![
        save(&there, b"x", Some(host)),
        save(&here, b"1", None),
    ]);
    let finish = tasks.finish_jobs(vec![VecDeque::from([save(&here, b"2", None)])]);
    let release = async {
        let mut made = 0;
        while made < 2 {
            if let Some(Done::Written { location, result }) = reports.recv().await {
                assert_eq!(location, here, "while the one to web hangs");
                assert_matches!(result, Ok(()));
                made += 1;
            }
        }
        drop(requests);
    };
    // Short of the wait of quitting, which a save that waited for all others would run out.
    let ended = tokio::time::timeout(Duration::from_secs(4), async {
        tokio::join!(finish, release)
    })
    .await;
    assert_matches!(
        ended,
        Ok((true, ())),
        "the save that waited held up by another file"
    );
    assert_eq!(std::fs::read(root.join("SUMS")).unwrap(), b"2");
    let last = std::iter::from_fn(|| reports.try_recv().ok())
        .find(|report| matches!(report, Done::Written { .. }));
    assert_matches!(
        last,
        Some(Done::Written {
            location,
            result: Err(Refused::Failed(_)),
        }) if location == there,
        "the host gone"
    );
}

#[tokio::test(start_paused = true)]
async fn quitting_fails_where_a_wait_ran_out_or_a_save_failed() {
    let tmp = tempfile::tempdir().unwrap();
    let root = std::fs::canonicalize(tmp.path()).unwrap();
    let (context, _runtime) = context_under(&root);
    let (done, mut reports) = mpsc::unbounded_channel();
    let mut tasks = Tasks::start(context, done.clone()).await;
    // A host that never shares its session.
    let (host, _requests) = HostHandle::channel();
    let there = Location::Remote {
        host: "web".to_owned(),
        path: RemotePath::from("/srv/SUMS"),
    };
    let save = |bytes: &[u8]| Effect::WriteFile {
        location: there.clone(),
        bytes: bytes.to_vec(),
        replace: true,
        atomic: true,
        host: Some(host.clone()),
    };
    tasks.run(vec![save(b"1")]);
    let in_time = tasks.finish_jobs(vec![VecDeque::from([save(b"2")])]).await;
    assert!(!in_time, "the save hangs");
    let failed = Done::Written {
        location: there.clone(),
        result: Err(Refused::Failed("Disk full".to_owned().into())),
    };
    done.send(failed).unwrap();
    let started = tokio::time::Instant::now();
    assert!(
        !tasks.shutdown(&mut reports).await,
        "told of a save that failed"
    );
    assert!(started.elapsed() < SHUTDOWN_TIMEOUT, "not a wait run out");
}

#[tokio::test]
async fn a_wait_of_quitting_says_what_it_waits_for_once_it_takes_a_while() {
    let said = std::cell::Cell::new(false);
    waiting(async {}, || said.set(true)).await;
    assert!(!said.get(), "one that ends at once says nothing");
    let ended = std::cell::Cell::new(false);
    // The line lets the wait end, so that no margin of time decides which comes first.
    let (release, released) = oneshot::channel::<()>();
    let slow = async {
        let _ = released.await;
        ended.set(true);
    };
    let say = || {
        said.set(!ended.get());
        let _ = release.send(());
    };
    let waited = tokio::time::timeout(Duration::from_secs(10), waiting(slow, say)).await;
    assert!(waited.is_ok(), "the line lets the wait end");
    assert!(said.get(), "a slow one says so while it still waits");
    assert!(ended.get(), "and waits to its end");
}

#[test]
fn quitting_reports_where_an_interrupted_upload_may_have_left_the_original() {
    let upload = |aside| Done::Job {
        id: 1,
        event: JobEvent::UploadFailed { aside },
    };
    let path = RemotePath::from("/srv/old\u{1b}[2J.noc-1-1");
    let warning = unsaved(upload(Some(path))).unwrap();
    assert!(warning.contains("/srv/old?[2J.noc-1-1"), "{warning}");
    assert_eq!(unsaved(upload(None)), None);
}

#[test]
fn quitting_tells_of_a_change_not_saved_but_not_of_a_read_or_the_recent_places() {
    let reason = || Reason {
        text: "cannot write /c/hosts.toml\nPermission\u{1b}[2J denied".to_owned(),
        code: Some(noc_vfs::Code::Os(13)),
    };
    let failed = Done::HostSaved {
        name: "web".to_owned(),
        host: None,
        result: Err(reason()),
    };
    assert_eq!(
        unsaved(failed).as_deref(),
        Some(
            "Cannot save the host settings\n  cannot write /c/hosts.toml\n  Permission?[2J denied \
             (errno 13)"
        ),
        "as the dialog has it, safe for the terminal"
    );
    let history = Done::History {
        change: HistoryChange::Remove {
            host: None,
            command: "make".to_owned(),
        },
        result: Err(reason()),
    };
    assert!(unsaved(history).is_some());
    let left_aside = Done::Renamed {
        panel: PanelId {
            side: crate::tui::app::Side::Left,
            tab: 1,
        },
        from: Location::Local(PathBuf::from("/srv/new")),
        to: Location::Local(PathBuf::from("/srv/old")),
        result: Err(Refused::Failed(
            "The original file may be under \"old.noc-1-1\"\nConnection lost"
                .to_owned()
                .into(),
        )),
    };
    assert_eq!(
        unsaved(left_aside).as_deref(),
        Some(
            "Cannot rename\n  /srv/new\n  The original file may be under \"old.noc-1-1\"\n  \
             Connection lost"
        ),
        "with where the file replaced went"
    );
    let file = Done::Written {
        location: Location::Remote {
            host: "web".to_owned(),
            path: RemotePath::from("/srv/SUMS\u{1b}[2J"),
        },
        result: Err(Refused::Failed(reason())),
    };
    assert_eq!(
        unsaved(file).as_deref(),
        Some(
            "Cannot save the file\n  web:/srv/SUMS?[2J\n  cannot write /c/hosts.toml\n  \
             Permission?[2J denied (errno 13)"
        ),
        "with the path under the head"
    );
    let read = Done::Workspaces {
        change: WorkspaceChange::Load,
        result: Err(reason()),
    };
    assert_eq!(unsaved(read), None);
    let read = Done::History {
        change: HistoryChange::Load,
        result: Err(reason()),
    };
    assert_eq!(unsaved(read), None);
    assert_eq!(unsaved(Done::Recent(Err("full".to_owned()))), None);
    let saved = Done::ConfigSaved {
        old: Box::default(),
        new: Box::default(),
        result: Ok(()),
    };
    assert_eq!(unsaved(saved), None);
}

#[cfg(debug_assertions)]
#[tokio::test]
async fn slow_volumes_hold_back_every_answer_as_if_none_came_in_time() {
    let space = Space {
        total: 2,
        available: 1,
    };
    let volume = |path: &str| noc_vfs::Volume {
        mount_point: PathBuf::from(path),
        label: None,
        fs_type: None,
        source: None,
        kind: noc_vfs::VolumeKind::Local,
        space: Some(space),
    };
    let since = Instant::now();
    let places = Places {
        volumes: vec![volume("/"), volume("/Volumes/NAS")],
        waiting: [(PathBuf::from("/Volumes/NAS"), since)].into(),
        ..Places::default()
    };
    let mut answers = FuturesUnordered::new();
    let held = held_back(places, Duration::from_millis(10), &mut answers);
    assert_eq!(held.volumes[0].space, None, "listed without its answer");
    assert_eq!(held.waiting.len(), 2);
    assert_eq!(
        held.waiting[Path::new("/Volumes/NAS")],
        since,
        "one already waiting keeps its own answer"
    );
    assert_eq!(answers.len(), 1);
    let (mount_point, answer) = answers.next().await.expect("its answer");
    assert_eq!(mount_point, PathBuf::from("/"));
    let LateAnswer::Volume(volume) = answer else {
        panic!("expected a volume");
    };
    assert_eq!(volume.space, Some(space));
}

#[test]
fn commands_are_the_executable_files_of_path_each_once() {
    let tmp = tempfile::tempdir().unwrap();
    let (bin, more) = (tmp.path().join("bin"), tmp.path().join("more"));
    for dir in [&bin, &more] {
        std::fs::create_dir(dir).unwrap();
    }
    let file = |path: PathBuf, mode: u32| {
        std::fs::write(&path, "").unwrap();
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(mode)).unwrap();
    };
    file(bin.join("mytool"), 0o755);
    file(bin.join("mynotes"), 0o644);
    file(bin.join("other"), 0o755);
    file(more.join("mytool"), 0o700);
    file(more.join("MyCase"), 0o100);
    std::fs::create_dir(bin.join("mydir")).unwrap();
    std::fs::set_permissions(bin.join("mydir"), std::fs::Permissions::from_mode(0o755)).unwrap();
    std::os::unix::fs::symlink("mytool", bin.join("mylink")).unwrap();
    std::os::unix::fs::symlink("mynotes", bin.join("mynotelink")).unwrap();
    std::os::unix::fs::symlink("gone", bin.join("mygone")).unwrap();
    let names = |dirs: &[PathBuf]| -> Vec<String> {
        commands_in(dirs, false)
            .into_iter()
            .map(|entry| {
                assert!(!entry.is_dir_like());
                String::from_utf8(entry.name).unwrap()
            })
            .collect()
    };
    let path = [
        bin.clone(),
        PathBuf::from("relative"),
        tmp.path().join("missing"),
        more,
    ];
    assert_eq!(names(&path), ["MyCase", "mylink", "mytool", "other"]);
    assert_eq!(
        names(std::slice::from_ref(&bin)),
        ["mylink", "mytool", "other"]
    );
    // A path to a program offers the directories too, as vim's `:!` does; a link is one, in
    // the mode of what it leads to, as the panels show it.
    std::fs::remove_file(bin.join("other")).unwrap();
    let with_dirs: Vec<_> = commands_in(&[bin], true)
        .into_iter()
        .map(|entry| {
            let name = String::from_utf8(entry.name).unwrap();
            let kinds = (entry.metadata.kind, entry.target_kind);
            (name, kinds, entry.metadata.permissions)
        })
        .collect();
    let expected = [
        ("mydir", (FileKind::Dir, None), Some(0o755)),
        (
            "mylink",
            (FileKind::Symlink, Some(FileKind::File)),
            Some(0o755),
        ),
        ("mytool", (FileKind::File, None), Some(0o755)),
    ];
    assert_eq!(
        with_dirs,
        expected.map(|(name, kinds, mode)| (name.to_owned(), kinds, mode))
    );
}

/// Searches `dir` for `pattern` with the rg in `PATH`, taking `max_results`: what it
/// found, and how it ended; `None` without rg.
async fn rg(
    dir: &std::path::Path,
    pattern: &str,
    max_results: usize,
) -> Option<(Vec<Hit>, Result<FindSummary, String>)> {
    let ripgrep = Ripgrep::new(PathBuf::from("rg"));
    let query = Query {
        pattern: pattern.to_owned(),
        globs: Vec::new(),
        globs_case: noc_pattern::Case::Smart,
        regex: true,
        case: noc_pattern::Case::Smart,
        walk: Walk {
            hidden: true,
            ..Walk::default()
        },
        reading: Reading::default(),
        max_per_file: 1000,
    };
    let (done, mut reports) = mpsc::unbounded_channel();
    let mut batches = Batches {
        generation: 1,
        found: Vec::new(),
        sent: None,
        done,
    };
    let searched = Searched {
        query: &query,
        max_results,
    };
    let location = Location::Local(dir.to_path_buf());
    let result = searched
        .search(&ripgrep, location, None, &mut batches)
        .await;
    if result
        .as_ref()
        .is_err_and(|reason| reason.contains("not installed"))
    {
        return None;
    }
    batches.flush();
    Some((hits_of(&mut reports), result))
}

/// What ripgrep found, from the reports of a search.
fn hits_of(reports: &mut mpsc::UnboundedReceiver<Done>) -> Vec<Hit> {
    let mut hits = Vec::new();
    while let Ok(report) = reports.try_recv() {
        if let Done::Found { found, .. } = report {
            hits.extend(found.into_iter().map(|finding| match finding {
                Finding::Hit(hit) => hit,
                entry @ Finding::Entry { .. } => panic!("expected a hit, got {entry:?}"),
            }));
        }
    }
    hits
}

#[tokio::test]
async fn ripgrep_finds_lines_stops_at_the_limit_and_says_what_is_wrong() {
    let tmp = tempfile::tempdir().unwrap();
    let lines: String = (0..100)
        .map(|n| format!("needle {n}\n"))
        .collect::<Vec<_>>()
        .concat();
    std::fs::write(tmp.path().join("many"), lines).unwrap();
    std::fs::write(tmp.path().join("one"), "a needle\n").unwrap();
    let Some((hits, result)) = rg(tmp.path(), "needle", 1000).await else {
        return;
    };
    assert_eq!(result.unwrap(), FindSummary::default());
    let lines = hits
        .iter()
        .filter(|hit| matches!(hit, Hit::Line { .. }))
        .count();
    assert_eq!(lines, 101);
    assert!(hits.contains(&Hit::File(b"one".to_vec())));
    let (hits, result) = rg(tmp.path(), "needle", 10).await.unwrap();
    assert!(result.unwrap().limit);
    let lines = hits
        .iter()
        .filter(|hit| matches!(hit, Hit::Line { .. }))
        .count();
    assert_eq!(lines, 10);
    let (hits, result) = rg(tmp.path(), "needle (", 10).await.unwrap();
    assert_eq!(hits, []);
    let summary = result.unwrap();
    assert!(
        summary
            .last_error
            .as_deref()
            .is_some_and(|error| error.contains("unclosed")),
        "{summary:?}"
    );
}

#[tokio::test]
async fn the_stderr_of_a_search_is_read_to_its_end_past_what_is_kept() {
    let mut child = Command::new("/bin/sh")
        .args(["-c", "yes line | head -c 1000000 >&2 && echo whole"])
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .kill_on_drop(true)
        .spawn()
        .unwrap();
    let stderr = searching::read_stderr(child.stderr.take().unwrap()).await;
    // The whole lines of the first 64 KiB, without the one cut there.
    assert_eq!(stderr, b"line\n".repeat(64 * 1024 / 5));
    let output = child.wait_with_output().await.unwrap();
    assert!(output.status.success(), "{output:?}");
    assert_eq!(output.stdout, b"whole\n");
}

#[tokio::test]
async fn on_a_host_ripgrep_runs_there_through_its_task() {
    let (handle, mut requests) = HostHandle::channel();
    let host = tokio::spawn(async move {
        let Some(HostRequest::Spawn {
            dir,
            program,
            args,
            reply,
        }) = requests.recv().await
        else {
            panic!("expected a program to start");
        };
        assert_eq!(dir.as_bytes(), b"/srv");
        assert_eq!(program, "rg");
        assert!(args.iter().any(|arg| arg == "--json"), "{args:?}");
        let json = r#"{"type":"begin","data":{"path":{"text":"./a"}}}"#;
        let child = noc_process::spawn(
            tokio::process::Command::new("/bin/sh")
                .args(["-c", "printf '%s\n' \"$0\"", json])
                .stdout(std::process::Stdio::piped())
                .stderr(std::process::Stdio::piped()),
        )
        .map_err(SshError::Io);
        let _ = reply.send(child);
    });
    let query = Query {
        pattern: "x".to_owned(),
        globs: Vec::new(),
        globs_case: noc_pattern::Case::Smart,
        regex: true,
        case: noc_pattern::Case::Smart,
        walk: Walk::default(),
        reading: Reading::default(),
        max_per_file: 10,
    };
    let (done, mut reports) = mpsc::unbounded_channel();
    let mut batches = Batches {
        generation: 1,
        found: Vec::new(),
        sent: None,
        done,
    };
    let searched = Searched {
        query: &query,
        max_results: 10,
    };
    let location = Location::Remote {
        host: "web".to_owned(),
        path: RemotePath::from("/srv"),
    };
    let ripgrep = Ripgrep::new(PathBuf::from("/nonexistent/rg"));
    let result = searched
        .search(&ripgrep, location, Some(handle), &mut batches)
        .await;
    host.await.unwrap();
    assert_eq!(result.unwrap(), FindSummary::default());
    batches.flush();
    assert_eq!(hits_of(&mut reports), [Hit::File(b"a".to_vec())]);
}

/// Looks for `query` in `location` with the fd of `fd`, through `host` if remote, taking
/// `max_results`: what it found, and how it ended.
async fn fd_in(
    (fd, location, host): (&Fd, Location, Option<HostHandle>),
    query: &fd::Query,
    max_results: usize,
) -> (Vec<Finding>, Result<FindSummary, String>) {
    let (done, mut reports) = mpsc::unbounded_channel();
    let mut batches = Batches {
        generation: 1,
        found: Vec::new(),
        sent: None,
        done,
    };
    let named = Named { query, max_results };
    let result = named.search(fd, location, host, &mut batches).await;
    batches.flush();
    let mut found = Vec::new();
    while let Ok(report) = reports.try_recv() {
        if let Done::Found { found: more, .. } = report {
            found.extend(more);
        }
    }
    (found, result)
}

fn names(pattern: &str) -> fd::Query {
    fd::Query {
        pattern: pattern.to_owned(),
        syntax: fd::Syntax::Fixed,
        exclude: Vec::new(),
        case: noc_pattern::Case::Smart,
        walk: Walk::default(),
        full_path: false,
    }
}

fn entry(path: &str, dir: bool, matches: &[std::ops::Range<usize>]) -> Finding {
    Finding::Entry {
        path: path.as_bytes().to_vec(),
        dir,
        matches: matches.to_vec(),
    }
}

/// The paths of what fd found, in their order.
fn sorted(mut found: Vec<Finding>) -> Vec<Finding> {
    found.sort_by_key(|finding| match finding {
        Finding::Entry { path, .. } => path.clone(),
        Finding::Hit(_) => Vec::new(),
    });
    found
}

#[tokio::test]
#[expect(
    clippy::single_range_in_vec_init,
    reason = "matches are ranges; one is common"
)]
async fn fd_finds_names_leaves_out_what_is_excluded_and_stops_at_the_limit() {
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path();
    std::fs::create_dir_all(root.join("src/find")).unwrap();
    std::fs::write(root.join("src/find.rs"), "").unwrap();
    std::fs::write(root.join("src/main.rs"), "").unwrap();
    std::fs::write(root.join("Find.md"), "").unwrap();
    let fd = Fd::new(PathBuf::from("fd"));
    let local = || Location::Local(root.to_path_buf());
    let (found, result) = fd_in((&fd, local(), None), &names("find"), 100).await;
    if result
        .as_ref()
        .is_err_and(|reason| reason.contains("not installed"))
    {
        return;
    }
    assert_eq!(result.unwrap(), FindSummary::default());
    assert_eq!(
        sorted(found),
        [
            entry("Find.md", false, &[0..4]),
            entry("src/find", true, &[4..8]),
            entry("src/find.rs", false, &[4..8]),
        ]
    );
    let files = fd::Query {
        syntax: fd::Syntax::Glob,
        exclude: vec!["main.rs".to_owned(), "Find.*".to_owned()],
        ..names("*")
    };
    let (found, _) = fd_in((&fd, local(), None), &files, 100).await;
    assert_eq!(
        sorted(found),
        [
            entry("src", true, &[]),
            entry("src/find", true, &[]),
            entry("src/find.rs", false, &[]),
        ]
    );
    let (found, result) = fd_in((&fd, local(), None), &names(""), 2).await;
    assert_eq!(found.len(), 2);
    assert!(result.unwrap().limit);
    let bad = fd::Query {
        syntax: fd::Syntax::Regex,
        ..names("(")
    };
    let (found, result) = fd_in((&fd, local(), None), &bad, 10).await;
    assert_eq!(found, []);
    let result = result.unwrap();
    assert_eq!(result.last_error.as_deref(), Some("error: unclosed group"));
    let missing = Fd::new(PathBuf::from("/nonexistent/fd"));
    let (_, result) = fd_in((&missing, local(), None), &names("x"), 10).await;
    assert!(result.unwrap_err().contains("fd is not installed"));
}

#[tokio::test]
async fn on_a_host_without_fd_fdfind_runs_in_its_place() {
    let (handle, mut requests) = HostHandle::channel();
    let host = tokio::spawn(async move {
        let mut programs = Vec::new();
        while let Some(HostRequest::Spawn { program, reply, .. }) = requests.recv().await {
            programs.push(program);
            // The host has fdfind only: its shell says 127 for fd.
            let script = if program == "fd" {
                "echo 'sh: fd: not found' >&2; exit 127"
            } else {
                "printf 'src/\\0src/a.rs\\0'"
            };
            let child = noc_process::spawn(
                tokio::process::Command::new("/bin/sh")
                    .args(["-c", script])
                    .stdout(std::process::Stdio::piped())
                    .stderr(std::process::Stdio::piped()),
            )
            .map_err(SshError::Io);
            let _ = reply.send(child);
        }
        programs
    });
    let location = Location::Remote {
        host: "web".to_owned(),
        path: RemotePath::from("/srv"),
    };
    let fd = Fd::new(PathBuf::from("/nonexistent/fd"));
    let (found, result) = fd_in((&fd, location, Some(handle)), &names(""), 10).await;
    assert_eq!(result.unwrap(), FindSummary::default());
    assert_eq!(
        found,
        [entry("src", true, &[]), entry("src/a.rs", false, &[])]
    );
    assert_eq!(host.await.unwrap(), ["fd", "fdfind"]);
}

#[tokio::test]
async fn a_search_on_a_host_that_runs_no_programs_says_so() {
    let (handle, mut requests) = HostHandle::channel();
    let host = tokio::spawn(async move {
        let mut programs = Vec::new();
        while let Some(HostRequest::Spawn { program, reply, .. }) = requests.recv().await {
            programs.push(program);
            let _ = reply.send(Err(SshError::NoPrograms));
        }
        programs
    });
    let location = Location::Remote {
        host: "web".to_owned(),
        path: RemotePath::from("/srv"),
    };
    let fd = Fd::new(PathBuf::from("/nonexistent/fd"));
    let (found, result) = fd_in((&fd, location, Some(handle)), &names(""), 10).await;
    assert_eq!(found, []);
    assert_eq!(
        result.unwrap_err(),
        "The host runs no programs: it may serve SFTP alone"
    );
    assert_eq!(host.await.unwrap(), ["fd"], "nor fdfind");
}

/// What stops a job, `cancel`, never paused nor slowed.
fn controls(cancel: CancellationToken) -> Controls {
    Controls {
        cancel,
        pause: watch::channel(false).1,
        #[cfg(debug_assertions)]
        slow: None,
    }
}

#[tokio::test]
async fn recursive_chmod_changes_the_group_of_roots_children_and_links_or_their_targets() {
    use std::fs;
    use std::os::unix::fs::{MetadataExt as _, symlink};

    let tmp = tempfile::tempdir().unwrap();
    let original = fs::metadata(tmp.path()).unwrap().gid();
    let Some(group) = rustix::process::getgroups()
        .unwrap()
        .into_iter()
        .map(rustix::process::Gid::as_raw)
        .find(|&gid| gid != original && gid != u32::MAX)
    else {
        return;
    };
    for follow_symlinks in [false, true] {
        let root = tempfile::tempdir_in(tmp.path()).unwrap();
        let path = |name: &str| root.path().join(name);
        fs::create_dir_all(path("dir/sub")).unwrap();
        fs::write(path("dir/sub/file"), "").unwrap();
        fs::write(path("outside"), "").unwrap();
        symlink("../../outside", path("dir/sub/link")).unwrap();
        let target = ChmodTarget {
            path: path("dir"),
            metadata: LocalFs.metadata(&path("dir")).await.unwrap(),
            link: None,
            resolved: None,
        };
        let change = Chmod::Recursive(noc_ops::RecursiveChmod {
            files: noc_ops::ModeChange::default(),
            directories: noc_ops::ModeChange::default(),
            follow_symlinks,
            cross_filesystems: false,
        });
        let owner = check_owner([String::new(), group.to_string()])
            .await
            .unwrap();
        let (done, _reports) = mpsc::unbounded_channel();
        let job = jobs::run_chmod(
            3,
            vec![target],
            change,
            owner,
            controls(CancellationToken::new()),
            &done,
        );
        let end = tokio::time::timeout(Duration::from_secs(5), job)
            .await
            .unwrap();
        assert_matches!(
            end,
            Done::Job {
                event: JobEvent::Finished { complete: true },
                ..
            }
        );
        let gid = |name| fs::symlink_metadata(path(name)).unwrap().gid();
        for name in ["dir", "dir/sub", "dir/sub/file"] {
            assert_eq!(gid(name), group, "{name}");
        }
        assert_eq!(
            gid("dir/sub/link"),
            if follow_symlinks { original } else { group }
        );
        assert_eq!(
            gid("outside"),
            if follow_symlinks { group } else { original }
        );
    }
}

#[tokio::test]
async fn recursive_chmod_reports_descendants_and_no_preliminary_count() {
    use std::fs;
    use std::os::unix::fs::symlink;

    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path().join("dir");
    fs::create_dir(&dir).unwrap();
    let file = tmp.path().join("file");
    fs::write(&file, "keep").unwrap();
    symlink("../file", dir.join("link")).unwrap();
    let inode = LocalFs.metadata(&file).await.unwrap().inode.unwrap();
    let root = ChmodTarget {
        metadata: LocalFs.metadata(&dir).await.unwrap(),
        path: dir,
        link: None,
        resolved: None,
    };
    let change = Chmod::Recursive(noc_ops::RecursiveChmod {
        files: noc_ops::ModeChange {
            mask: 0o777,
            value: 0o740,
        },
        directories: noc_ops::ModeChange { mask: 0, value: 0 },
        follow_symlinks: true,
        cross_filesystems: false,
    });
    let (done, mut reports) = mpsc::unbounded_channel();
    let job = jobs::run_chmod(
        3,
        vec![root],
        change,
        noc_ops::Ownership::default(),
        controls(CancellationToken::new()),
        &done,
    );
    let end = tokio::time::timeout(Duration::from_secs(5), job)
        .await
        .unwrap();
    assert_matches!(
        end,
        Done::Job {
            id: 3,
            event: JobEvent::Finished { complete: true }
        }
    );
    let mut visited = None;
    let mut processed = 0;
    while let Ok(Done::Job { id: 3, event }) = reports.try_recv() {
        match event {
            JobEvent::Progress { reports, .. } => {
                for (_, counts) in reports {
                    assert_eq!(counts.total, 0);
                    processed = counts.done;
                }
            }
            JobEvent::Permissions(inodes) => visited = Some(inodes),
            other => panic!("unexpected event {other:?}"),
        }
    }
    assert!(processed > 0);
    assert!(visited.unwrap().contains(&inode));
    assert_eq!(
        LocalFs.metadata(&file).await.unwrap().permissions,
        Some(0o740)
    );
}

#[tokio::test]
async fn recursive_chmod_of_files_alone_keeps_the_count_for_failure_decisions() {
    let tmp = tempfile::tempdir().unwrap();
    let path = tmp.path().join("file");
    std::fs::write(&path, "keep").unwrap();
    let target = ChmodTarget {
        metadata: LocalFs.metadata(&path).await.unwrap(),
        path: path.clone(),
        link: None,
        resolved: None,
    };
    let change = Chmod::Recursive(noc_ops::RecursiveChmod {
        files: noc_ops::ModeChange {
            mask: 0o777,
            value: 0o740,
        },
        directories: noc_ops::ModeChange { mask: 0, value: 0 },
        follow_symlinks: false,
        cross_filesystems: false,
    });
    let (done, mut events) = mpsc::unbounded_channel();
    let job = jobs::run_chmod(
        3,
        vec![target],
        change,
        noc_ops::Ownership::default(),
        controls(CancellationToken::new()),
        &done,
    );
    tokio::time::timeout(Duration::from_secs(5), job)
        .await
        .unwrap();
    let Done::Job {
        event: JobEvent::Progress { reports, .. },
        ..
    } = events.try_recv().unwrap()
    else {
        panic!("expected file progress");
    };
    assert_eq!(reports[0].1.total, 1);
    assert_eq!(
        LocalFs.metadata(&path).await.unwrap().permissions,
        Some(0o740)
    );
}

#[tokio::test]
async fn chmod_reads_the_socket_behind_a_selected_symlink() {
    let tmp = tempfile::tempdir().unwrap();
    let socket = tmp.path().join("socket");
    let _listener = std::os::unix::net::UnixListener::bind(&socket).unwrap();
    let path = tmp.path().join("link");
    std::os::unix::fs::symlink("socket", &path).unwrap();
    let link = LocalFs.symlink_metadata(&path).await.unwrap();
    let results = jobs::read_permissions(vec![(path.clone(), link.clone())]).await;
    let [target] = <[_; 1]>::try_from(results).unwrap();
    let target = target.unwrap();
    assert_eq!(target.path, path);
    assert_eq!(target.link, Some(link));
    assert_eq!(target.resolved, Some(socket.canonicalize().unwrap()));
    assert_eq!(target.metadata.kind, FileKind::Socket);
    assert_eq!(target.metadata, LocalFs.metadata(&socket).await.unwrap());
}

#[tokio::test]
async fn chmod_reads_only_the_requested_links_and_changes_the_verified_target() {
    use std::fs;
    use std::os::unix::fs::symlink;

    let tmp = tempfile::tempdir().unwrap();
    let file = tmp.path().join("file");
    let link = tmp.path().join("link");
    let missing = tmp.path().join("missing");
    let cycle = tmp.path().join("cycle");
    fs::write(&file, "keep").unwrap();
    fs::set_permissions(&file, fs::Permissions::from_mode(0o640)).unwrap();
    symlink("file", &link).unwrap();
    symlink("gone", &missing).unwrap();
    symlink("cycle", &cycle).unwrap();
    let actual = LocalFs.symlink_metadata(&link).await.unwrap();
    let dangling = LocalFs.symlink_metadata(&missing).await.unwrap();
    let links = vec![
        (
            cycle.clone(),
            LocalFs.symlink_metadata(&cycle).await.unwrap(),
        ),
        (missing, dangling.clone()),
        (link.clone(), dangling),
        (link.clone(), actual.clone()),
    ];
    let results = jobs::read_permissions(links).await;
    let [Err(_), Err(_), Err(changed), Ok(target)] = <[_; 4]>::try_from(results).unwrap() else {
        panic!("only the original link resolves");
    };
    assert_eq!(changed.text, fl!("error-changed"));
    assert_eq!(target.metadata.permissions, Some(0o640));
    assert_eq!(target.link, Some(actual));
    assert_eq!(target.resolved, Some(file.canonicalize().unwrap()));
    let (done, mut reports) = mpsc::unbounded_channel();
    let change = noc_ops::ModeChange {
        mask: 0o100,
        value: 0o100,
    };
    let job = jobs::run_chmod(
        3,
        vec![target],
        Chmod::Selection(change),
        noc_ops::Ownership::default(),
        controls(CancellationToken::new()),
        &done,
    );
    let end = tokio::time::timeout(Duration::from_secs(5), job)
        .await
        .unwrap();
    assert_matches!(
        end,
        Done::Job {
            id: 3,
            event: JobEvent::Finished { complete: true }
        }
    );
    assert_matches!(
        reports.try_recv(),
        Ok(Done::Job {
            id: 3,
            event: JobEvent::Progress { current: Location::Local(path), .. }
        }) if path == link
    );
    assert_eq!(
        LocalFs.metadata(&file).await.unwrap().permissions,
        Some(0o740)
    );
    assert_eq!(fs::read_to_string(file).unwrap(), "keep");
}

#[tokio::test]
async fn a_checksum_job_reports_its_sums_then_its_end() {
    let tmp = tempfile::tempdir().unwrap();
    let file = tmp.path().join("abc");
    std::fs::write(&file, "abc").unwrap();
    let (done, mut reports) = mpsc::unbounded_channel();
    let targets = vec![(vec![Location::Local(file.clone())], None)];
    let end = run_checksum(
        7,
        targets,
        Algorithm::Sha256,
        controls(CancellationToken::new()),
        &done,
    )
    .await;
    assert_matches!(
        end,
        Done::Job {
            id: 7,
            event: JobEvent::Finished { complete: true }
        }
    );
    let mut sums = None;
    while let Ok(report) = reports.try_recv() {
        if let Done::Job {
            event: JobEvent::Sums(found),
            ..
        } = report
        {
            sums = Some(found);
        }
    }
    let sums = sums.unwrap();
    assert_eq!(sums.len(), 1);
    assert_eq!(sums[0].path, Location::Local(file));
    assert_eq!(sums[0].name, b"abc");
    assert_eq!(
        sums[0].digest.as_ref().unwrap()[..4],
        [0xba, 0x78, 0x16, 0xbf]
    );

    let cancel = CancellationToken::new();
    cancel.cancel();
    let targets = vec![(vec![Location::Local(tmp.path().join("abc"))], None)];
    run_checksum(8, targets, Algorithm::Sha256, controls(cancel), &done).await;
    while let Ok(report) = reports.try_recv() {
        assert!(
            !matches!(
                report,
                Done::Job {
                    event: JobEvent::Sums(_),
                    ..
                }
            ),
            "an aborted job has no sums"
        );
    }
}

fn file_mode(path: &Path) -> u32 {
    std::fs::metadata(path).unwrap().permissions().mode() & 0o777
}

async fn owned_edit(tasks: &mut Tasks, copy: &Path) -> EditHandle {
    let mut dir = CopyDir::create(copy.parent().unwrap().to_owned())
        .await
        .unwrap();
    dir.file(copy.to_owned()).create().await.unwrap();
    std::fs::write(copy, b"one").unwrap();
    tasks.copies.keep(dir, &CancellationToken::new()).await;
    tasks.edit_copy(copy).unwrap()
}

fn save_as(copy: &Path, target: &Path) -> Effect {
    Effect::SendBack {
        id: 1,
        copy: copy.to_owned(),
        host: None,
        target: Location::Local(target.to_owned()),
        cancel: CancellationToken::new(),
        pause: watch::channel(false).1,
    }
}

async fn next_job_event(reports: &mut mpsc::UnboundedReceiver<Done>, id: u64) -> JobEvent {
    next(reports, |done| match done {
        Done::Job { id: job, event } if job == id && !event.is_progress() => Some(event),
        _ => None,
    })
    .await
}

#[tokio::test]
async fn f4_only_removes_verified_copies_and_leaves_editor_backups() {
    let tmp = tempfile::tempdir().unwrap();
    let (context, _runtime) = context_under(tmp.path());
    let (done, mut reports) = mpsc::unbounded_channel();
    let mut tasks = Tasks::start(context, done).await;
    for (ran, backup) in [(false, false), (true, false), (true, true)] {
        let dir = tmp.path().join("edit-1-2-web");
        let copy = dir.join("notes");
        let edit = owned_edit(&mut tasks, &copy).await;
        assert_eq!((file_mode(&dir), file_mode(&copy)), (0o700, 0o600));
        edit.lock().await.before().await.unwrap();
        if backup {
            std::fs::rename(&copy, dir.join("notes~")).unwrap();
            std::fs::write(&copy, "two").unwrap();
            assert!(edit.lock().await.after(ran).await.unwrap().is_some());
            let saved = tmp.path().join("saved");
            tasks.run(vec![save_as(&copy, &saved)]);
            assert_matches!(
                next_job_event(&mut reports, 1).await,
                JobEvent::Finished { complete: true }
            );
            wait_for_job(&mut tasks).await;
            assert_eq!(std::fs::read(&saved).unwrap(), b"two");
            assert_eq!(file_mode(&saved), 0o600);
            assert!(copy.exists());
        } else {
            assert_eq!(edit.lock().await.after(ran).await.unwrap(), None);
        }
        tasks.run(vec![Effect::Discard(copy.clone())]);
        wait_for_job(&mut tasks).await;
        if !backup {
            assert_matches!(
                reports.try_recv(),
                Ok(Done::CopyDirRemoved(Location::Local(path))) if path == dir
            );
        }
        assert!(reports.is_empty());
        assert!(!copy.exists());
        assert_eq!(dir.exists(), backup);
        if backup {
            assert_eq!(std::fs::read(dir.join("notes~")).unwrap(), b"one");
        }
    }
}

#[tokio::test]
async fn f4_asks_before_a_local_overwrite_and_keeps_only_the_ordinary_permissions() {
    use std::fs;

    for choice in [noc_ops::Choice::Abort, noc_ops::Choice::Overwrite] {
        let tmp = tempfile::tempdir().unwrap();
        let (context, _runtime) = context_under(tmp.path());
        let (done, mut reports) = mpsc::unbounded_channel();
        let mut tasks = Tasks::start(context, done).await;
        let copy = tmp.path().join("edit/notes");
        owned_edit(&mut tasks, &copy).await;
        let target = tmp.path().join("saved");
        fs::write(&target, b"old").unwrap();
        fs::set_permissions(&target, fs::Permissions::from_mode(0o4750)).unwrap();
        tasks.run(vec![save_as(&copy, &target)]);
        let event = next_job_event(&mut reports, 1).await;
        let JobEvent::Exists { taken, .. } = event else {
            panic!("expected an overwrite question, got {event:?}");
        };
        assert_eq!(taken.source, Location::Local(copy.clone()));
        assert_eq!(taken.target, Location::Local(target.clone()));
        assert_eq!(fs::read(&target).unwrap(), b"old");
        let overwrite = choice == noc_ops::Choice::Overwrite;
        taken.reply.send(Conflict::once(choice)).unwrap();
        assert_matches!(
            next_job_event(&mut reports, 1).await,
            JobEvent::Finished { complete } if complete == overwrite
        );
        assert!(tasks.finish_jobs(Vec::new()).await);
        if overwrite {
            assert_eq!(fs::read(&target).unwrap(), b"one");
            let mode = fs::metadata(target).unwrap().permissions().mode();
            assert_eq!(mode & 0o7777, 0o750);
            assert!(!copy.exists());
        } else {
            assert_eq!(fs::read(target).unwrap(), b"old");
            assert_eq!(fs::read(copy).unwrap(), b"one");
        }
    }
}

#[tokio::test]
async fn a_local_save_refuses_a_replacement_at_the_path_of_the_edit() {
    let tmp = tempfile::tempdir().unwrap();
    let (context, _runtime) = context_under(tmp.path());
    let (done, mut reports) = mpsc::unbounded_channel();
    let mut tasks = Tasks::start(context, done).await;
    let copy = tmp.path().join("edit/notes");
    owned_edit(&mut tasks, &copy).await;
    let original = copy.with_extension("bak");
    std::fs::rename(&copy, &original).unwrap();
    std::fs::copy(&original, &copy).unwrap();
    let target = tmp.path().join("saved");
    tasks.run(vec![save_as(&copy, &target)]);
    assert_matches!(
        next_job_event(&mut reports, 1).await,
        JobEvent::EditFailed(reason) if reason.text == fl!("error-changed")
    );
    assert!(tasks.finish_jobs(Vec::new()).await);
    assert!(!target.exists());
    assert!(original.exists() && copy.exists());
}

#[tokio::test]
async fn an_editor_retry_uses_the_original_content_and_stamp_even_when_the_time_is_restored() {
    let tmp = tempfile::tempdir().unwrap();
    let (context, _runtime) = context_under(tmp.path());
    let (done, mut reports) = mpsc::unbounded_channel();
    let mut tasks = Tasks::start(context, done).await;
    let copy = tmp.path().join("edit/notes");
    let edit = owned_edit(&mut tasks, &copy).await;
    let modified = std::fs::metadata(&copy).unwrap().modified().unwrap();
    let original = Stamp {
        size: Some(3),
        modified: Some(modified),
    };
    edit.lock().await.before().await.unwrap();
    std::fs::write(&copy, b"two").unwrap();
    std::fs::File::open(&copy)
        .unwrap()
        .set_modified(modified)
        .unwrap();
    assert_eq!(edit.lock().await.after(true).await.unwrap(), Some(original));
    let retry = tasks.edit_copy(&copy).unwrap();
    retry.lock().await.before().await.unwrap();
    assert_eq!(
        retry.lock().await.after(true).await.unwrap(),
        Some(original)
    );
    // The editor already reported the error. Cancel must still tell the app which copy it kept.
    tasks.run(vec![Effect::Discard(copy.clone())]);
    wait_for_job(&mut tasks).await;
    let report = reports.try_recv().unwrap();
    assert_matches!(&report, Done::CopyKept { path, reason: None } if path == &copy);
    assert!(unsaved(report).unwrap().contains(&fl!("edit-copy-unsent")));
    assert!(tasks.finish_jobs(Vec::new()).await);
    assert!(reports.is_empty());
    assert_eq!(std::fs::read(copy).unwrap(), b"two");
}

#[tokio::test]
async fn an_exact_revert_after_an_unconfirmed_upload_still_needs_a_decision() {
    use std::fs;

    let tmp = tempfile::tempdir().unwrap();
    let (context, _runtime) = context_under(tmp.path());
    let (done, mut reports) = mpsc::unbounded_channel();
    let mut tasks = Tasks::start(context, done).await;
    let copy = tmp.path().join("edit/notes");
    let edit = owned_edit(&mut tasks, &copy).await;
    edit.lock().await.before().await.unwrap();
    let backup = copy.with_extension("bak");
    fs::rename(&copy, &backup).unwrap();
    fs::write(&copy, b"two").unwrap();
    let original = edit.lock().await.after(true).await.unwrap().unwrap();

    let (host, requests) = HostHandle::channel();
    drop(requests);
    tasks.run(vec![Effect::SendBack {
        id: 1,
        copy: copy.clone(),
        host: Some(Relink::new(host).link()),
        target: Location::parse("web:notes"),
        cancel: CancellationToken::new(),
        pause: watch::channel(false).1,
    }]);
    let JobEvent::Failed { reply, .. } = next_job_event(&mut reports, 1).await else {
        panic!("expected the connection to be unavailable");
    };
    reply
        .send(Resolution::once(noc_ops::Decision::Abort))
        .unwrap();
    assert_matches!(
        next_job_event(&mut reports, 1).await,
        JobEvent::UploadFailed { aside: None }
    );

    edit.lock().await.before().await.unwrap();
    fs::rename(backup, &copy).unwrap();
    assert_eq!(edit.lock().await.after(true).await.unwrap(), Some(original));
    assert!(tasks.finish_jobs(Vec::new()).await);
    assert_eq!(fs::read(copy).unwrap(), b"one");
}

#[tokio::test]
async fn quit_only_excludes_copies_known_to_have_gone() {
    use std::fs;

    let tmp = tempfile::tempdir().unwrap();
    let (context, _runtime) = context_under(tmp.path());
    let (done, mut reports) = mpsc::unbounded_channel();
    let mut tasks = Tasks::start(context, done).await;
    let [kept, moved, deleted, unknown] =
        ["kept", "moved", "deleted", "loop"].map(|name| tmp.path().join(name));
    for path in [&kept, &moved, &deleted] {
        fs::write(path, "changes").unwrap();
    }
    fs::rename(&moved, tmp.path().join("saved")).unwrap();
    fs::remove_file(&deleted).unwrap();
    // A symlink loop makes inspection fail even if the test runs as root.
    std::os::unix::fs::symlink("loop", &unknown).unwrap();
    let paths = vec![
        moved.clone(),
        kept.clone(),
        unknown.join("notes"),
        deleted.clone(),
        kept.join("notes"),
    ];
    tasks.run(vec![Effect::CheckEdits { id: 7, paths }]);
    let missing = next(&mut reports, |done| match done {
        Done::EditsChecked { id: 7, missing } => Some(missing),
        _ => None,
    })
    .await;
    assert_eq!(missing, [moved, deleted, kept.join("notes")]);
    assert_eq!(fs::read_to_string(kept).unwrap(), "changes");
}

#[tokio::test]
async fn quitting_keeps_uncertain_edits_and_rechecks_those_waiting_for_removal() {
    let tmp = tempfile::tempdir().unwrap();
    let (context, _runtime) = context_under(tmp.path());
    let (done, mut reports) = mpsc::unbounded_channel();
    let mut tasks = Tasks::start(context, done).await;
    let running = tmp.path().join("running/notes");
    let waiting = tmp.path().join("waiting/notes");
    let unchanged = tmp.path().join("unchanged/notes");
    let unsafe_copy = tmp.path().join("unsafe/notes");
    let dirty = tmp.path().join("dirty/notes");
    let kept = tmp.path().join("kept/notes");
    for path in [&running, &waiting, &unchanged, &unsafe_copy, &dirty, &kept] {
        let edit = owned_edit(&mut tasks, path).await;
        edit.lock().await.before().await.unwrap();
        if path == &unsafe_copy {
            std::fs::rename(path, path.with_extension("bak")).unwrap();
            std::os::unix::fs::symlink(&unchanged, path).unwrap();
            assert!(edit.lock().await.after(true).await.is_err());
            assert!(edit.lock().await.before().await.is_err());
        } else if path == &dirty || path == &kept {
            std::fs::write(path, b"two").unwrap();
            assert!(edit.lock().await.after(true).await.unwrap().is_some());
        } else if path != &running {
            assert_eq!(edit.lock().await.after(true).await.unwrap(), None);
        }
    }
    tasks.run(vec![Effect::Keep(kept.clone())]);
    std::fs::write(&waiting, b"two").unwrap();
    assert!(tasks.finish_jobs(Vec::new()).await);
    assert_eq!(std::fs::read(&running).unwrap(), b"one");
    assert_eq!(std::fs::read(&waiting).unwrap(), b"two");
    assert_eq!(std::fs::read(&dirty).unwrap(), b"two");
    assert_eq!(std::fs::read(&kept).unwrap(), b"two");
    assert!(!unchanged.parent().unwrap().exists());
    assert!(unsafe_copy.is_symlink());
    assert_eq!(
        std::fs::read(unsafe_copy.with_extension("bak")).unwrap(),
        b"one"
    );
    let mut reported = BTreeSet::new();
    while let Ok(report) = reports.try_recv() {
        if let Done::CopyKept { path, reason } = &report {
            assert_eq!(reason.is_some(), path == &waiting);
            let path = path.clone();
            assert!(unsaved(report).unwrap().contains(&*path.to_string_lossy()));
            assert!(reported.insert(path));
        }
    }
    assert_eq!(
        reported,
        BTreeSet::from([running, waiting, unsafe_copy, dirty])
    );
}

fn download(id: u64, host: HostLink, dir: &Path, cancel: CancellationToken) -> Effect {
    Effect::Download {
        id,
        source: Location::parse("web:notes"),
        host,
        copy: dir.join("notes"),
        cancel,
        pause: watch::channel(false).1,
    }
}

async fn wait_for_job(tasks: &mut Tasks) {
    tokio::time::timeout(Duration::from_secs(30), tasks.jobs.join_next())
        .await
        .expect("job did not end")
        .expect("no job running")
        .unwrap();
}

fn with_one_blocking_thread(test: impl Future<Output = ()>) {
    tokio::runtime::Builder::new_current_thread()
        .max_blocking_threads(1)
        .enable_all()
        .build()
        .unwrap()
        .block_on(test);
}

#[test]
fn cancelling_a_queued_chmod_waits_for_the_worker_and_prevents_the_write() {
    with_one_blocking_thread(async {
        let tmp = tempfile::tempdir().unwrap();
        let path = tmp.path().join("file");
        std::fs::write(&path, "original").unwrap();
        let metadata = LocalFs.metadata(&path).await.unwrap();
        let mode = metadata.permissions.unwrap();
        let target = ChmodTarget {
            path: path.clone(),
            metadata,
            link: None,
            resolved: None,
        };
        let change = noc_ops::ModeChange {
            mask: 0o777,
            value: mode ^ 0o100,
        };
        let (done, _reports) = mpsc::unbounded_channel();
        let cancel = CancellationToken::new();
        let (release, wait) = oneshot::channel::<()>();
        let worker = tokio::task::spawn_blocking(move || wait.blocking_recv());
        let job = jobs::run_chmod(
            3,
            vec![target],
            Chmod::Selection(change),
            noc_ops::Ownership::default(),
            controls(cancel.clone()),
            &done,
        );
        let mut job = pin!(job);
        assert!(futures_util::poll!(&mut job).is_pending());
        tokio::time::pause();
        cancel.cancel();
        assert!(futures_util::poll!(&mut job).is_pending());
        tokio::time::advance(Duration::from_secs(3)).await;
        assert!(
            futures_util::poll!(&mut job).is_pending(),
            "past the grace period"
        );
        release.send(()).unwrap();
        worker.await.unwrap().unwrap();
        assert_matches!(
            job.await,
            Done::Job {
                event: JobEvent::Finished { complete: false },
                ..
            }
        );
        assert_eq!(
            LocalFs.metadata(&path).await.unwrap().permissions,
            Some(mode)
        );
    });
}

async fn abort_during_read<F: Future>(read: F, cancel: &CancellationToken) -> F::Output {
    // Hold the only blocking thread across both polls. A ready read wins over cancellation.
    let (started, ready) = oneshot::channel();
    let (release, wait) = oneshot::channel::<()>();
    let worker = tokio::task::spawn_blocking(move || {
        started.send(()).unwrap();
        let _ = wait.blocking_recv();
    });
    ready.await.unwrap();
    let mut read = pin!(read);
    assert!(futures_util::poll!(&mut read).is_pending());
    cancel.cancel();
    let result = read.now_or_never().expect("read ignored cancellation");
    drop(release);
    worker.await.unwrap();
    result
}

#[test]
fn abort_before_an_upload_stops_the_read_and_keeps_the_edit() {
    with_one_blocking_thread(async {
        let tmp = tempfile::tempdir().unwrap();
        let (context, _runtime) = context_under(tmp.path());
        let (done, mut reports) = mpsc::unbounded_channel();
        let mut tasks = Tasks::start(context, done.clone()).await;
        let copy = tmp.path().join("edit/notes");
        let edit = owned_edit(&mut tasks, &copy).await;
        edit.lock().await.before().await.unwrap();
        std::fs::write(&copy, b"two").unwrap();
        let (host, requests) = HostHandle::channel();
        let cancel = CancellationToken::new();
        {
            let mut edit = edit.lock().await;
            let send = controls(cancel.clone()).send_back(
                1,
                &done,
                &mut edit,
                Some(Relink::new(host).link()),
                Location::parse("web:notes"),
            );
            assert_matches!(
                abort_during_read(send, &cancel).await,
                Done::Job {
                    event: JobEvent::Finished { complete: false },
                    ..
                }
            );
        }
        assert!(requests.is_empty());
        assert!(tasks.finish_jobs(Vec::new()).await);
        assert_matches!(
            reports.try_recv(),
            Ok(Done::CopyKept { path, reason: None }) if path == copy
        );
        assert_eq!(std::fs::read(copy).unwrap(), b"two");
    });
}

#[test]
fn aborting_the_check_after_publication_keeps_the_copy_and_reports_it_once_even_on_quit() {
    with_one_blocking_thread(async {
        for (local, quitting) in [(false, false), (false, true), (true, false), (true, true)] {
            let tmp = tempfile::tempdir().unwrap();
            let (context, _runtime) = context_under(tmp.path());
            let (done, mut reports) = mpsc::unbounded_channel();
            let mut tasks = Tasks::start(context, done).await;
            let copy = tmp.path().join("edit/notes");
            let edit = owned_edit(&mut tasks, &copy).await;
            {
                let mut edit = edit.lock().await;
                let before = edit.sending().await.unwrap();
                let cancel = CancellationToken::new();
                abort_during_read(edit.sent(before, &cancel, local), &cancel).await;
            }
            if !quitting {
                tasks.run(vec![Effect::Discard(copy.clone())]);
            }
            assert!(tasks.finish_jobs(Vec::new()).await);
            assert_eq!(std::fs::read(&copy).unwrap(), b"one");
            let report = reports.try_recv().unwrap();
            assert_matches!(&report, Done::CopyKept { path, reason: Some(_) } if path == &copy);
            let message = unsaved(report).unwrap();
            let reason = if local {
                fl!("edit-save-unchecked")
            } else {
                fl!("edit-copy-unchecked")
            };
            assert!(message.contains(&reason));
            assert!(message.contains(&*copy.to_string_lossy()));
            assert!(reports.is_empty());
        }
    });
}

#[tokio::test]
async fn a_failed_check_after_a_local_save_only_reports_the_retained_copy() {
    for replaced in [false, true] {
        let tmp = tempfile::tempdir().unwrap();
        let (context, _runtime) = context_under(tmp.path());
        let (done, mut reports) = mpsc::unbounded_channel();
        let mut tasks = Tasks::start(context, done).await;
        let copy = tmp.path().join("edit/notes");
        let edit = owned_edit(&mut tasks, &copy).await;
        let before = edit.lock().await.sending().await.unwrap();
        let reason = if replaced {
            let backup = copy.with_extension("bak");
            std::fs::rename(&copy, &backup).unwrap();
            std::fs::copy(backup, &copy).unwrap();
            fl!("error-changed")
        } else {
            std::fs::write(&copy, "later edit").unwrap();
            fl!("edit-save-changed")
        };
        edit.lock()
            .await
            .sent(before, &CancellationToken::new(), true)
            .await;
        tasks.run(vec![Effect::Discard(copy.clone())]);
        assert!(tasks.finish_jobs(Vec::new()).await);
        assert!(copy.exists());
        assert_matches!(
            reports.try_recv(),
            Ok(Done::CopyKept { path, reason: Some(why) }) if path == copy && why.text == reason
        );
        assert!(reports.is_empty());
    }
}

#[tokio::test]
async fn f4_returns_only_a_verified_regular_file_and_keeps_an_edit_made_during_upload() {
    use std::fs;

    let tmp = tempfile::tempdir().unwrap();
    let root = fs::canonicalize(tmp.path()).unwrap();
    let Some((_server, fs)) = local_sftp(&root).await else {
        return;
    };
    let host = Relink::new(sharing(fs)).link();
    let original = root.join("notes");
    for changed in [false, true] {
        let (context, _runtime) = context_under(&root);
        let (done, mut reports) = mpsc::unbounded_channel();
        let mut tasks = Tasks::start(context, done).await;
        fs::write(&original, b"one").unwrap();
        fs::set_permissions(&original, fs::Permissions::from_mode(0o640)).unwrap();
        let dir = root.join("edit");
        let copy = dir.join("notes");
        tasks.run(vec![download(
            1,
            host.clone(),
            &dir,
            CancellationToken::new(),
        )]);
        assert_matches!(
            next_job_event(&mut reports, 1).await,
            JobEvent::Finished { complete: true }
        );
        assert_eq!((file_mode(&dir), file_mode(&copy)), (0o700, 0o600));
        assert_eq!(fs::read(&copy).unwrap(), b"one");
        let edit = tasks.edit_copy(&copy).unwrap();
        edit.lock().await.before().await.unwrap();
        fs::write(&copy, b"two").unwrap();
        assert!(edit.lock().await.after(true).await.unwrap().is_some());
        tasks.run(vec![Effect::SendBack {
            id: 2,
            copy: copy.clone(),
            host: Some(host.clone()),
            target: Location::parse("web:notes"),
            cancel: CancellationToken::new(),
            pause: watch::channel(false).1,
        }]);
        let event = next_job_event(&mut reports, 2).await;
        let JobEvent::Exists { taken, .. } = event else {
            panic!("expected an overwrite question, got {event:?}");
        };
        if changed {
            let modified = fs::metadata(&copy).unwrap().modified().unwrap();
            fs::write(&copy, b"new").unwrap();
            fs::File::open(&copy)
                .unwrap()
                .set_modified(modified)
                .unwrap();
        }
        taken
            .reply
            .send(Conflict::once(noc_ops::Choice::Overwrite))
            .unwrap();
        assert_matches!(
            next_job_event(&mut reports, 2).await,
            JobEvent::Finished { complete: true }
        );
        if !changed {
            assert_eq!(fs::read(&original).unwrap(), b"two");
            assert_eq!(file_mode(&original), 0o640);
        }
        // Quit before the event loop acts on the terminal report.
        assert!(tasks.finish_jobs(Vec::new()).await);
        if changed {
            assert_matches!(
                reports.try_recv(),
                Ok(Done::CopyKept { path, reason: Some(reason) })
                    if path == copy && reason.text == fl!("edit-copy-changed")
            );
            assert!(reports.is_empty());
            assert_eq!(fs::read(copy).unwrap(), b"new");
        } else {
            assert!(!dir.exists());
        }
    }
}

#[tokio::test]
async fn a_disconnected_download_cleans_up_whichever_side_of_its_last_report_was_cancelled() {
    let tmp = tempfile::tempdir().unwrap();
    let (context, _runtime) = context_under(tmp.path());
    let (done, _reports) = mpsc::unbounded_channel();
    let mut tasks = Tasks::start(context, done).await;
    for registered in [false, true] {
        let dir = tmp.path().join("edit");
        let path = dir.join("notes");
        let mut owned = CopyDir::create(dir.clone()).await.unwrap();
        owned.file(path.clone()).create().await.unwrap();
        let cancel = CancellationToken::new();
        if registered {
            tasks.copies.keep(owned, &cancel).await;
            cancel.cancel();
            tasks.run(vec![Effect::Discard(path)]);
            wait_for_job(&mut tasks).await;
        } else {
            cancel.cancel();
            tasks.run(vec![Effect::Discard(path)]);
            tasks.copies.keep(owned, &cancel).await;
        }
        assert!(!dir.exists());
    }
    let old = tmp.path().join("edit");
    std::fs::create_dir(&old).unwrap();
    let other = old.join("notes");
    std::fs::write(&other, "earlier run").unwrap();
    assert!(tasks.edit_copy(&other).is_err());
    tasks.run(vec![Effect::Discard(other.clone())]);
    assert!(tasks.finish_jobs(Vec::new()).await);
    assert_eq!(std::fs::read(other).unwrap(), b"earlier run");
}

#[cfg(debug_assertions)]
#[tokio::test]
async fn quitting_removes_diff_downloads_at_each_handoff() {
    let tmp = tempfile::tempdir().unwrap();
    let root = std::fs::canonicalize(tmp.path()).unwrap();
    let Some((_server, fs)) = local_sftp(&root).await else {
        return;
    };
    let host = Relink::new(sharing(fs)).link();
    std::fs::write(root.join("notes"), "one\n").unwrap();
    for stage in ["queued", "second", "comparing", "removing"] {
        let (context, _runtime) = context_under(&root);
        let (done, mut reports) = mpsc::unbounded_channel();
        let mut tasks = Tasks::start(context, done).await;
        let first = root.join(stage);
        let second = root.join("second-copy");
        tasks.run(vec![download(
            1,
            host.clone(),
            &first,
            CancellationToken::new(),
        )]);
        // The worker has ended, but its report may still be waiting for the event loop.
        wait_for_job(&mut tasks).await;
        assert_eq!(std::fs::read(first.join("notes")).unwrap(), b"one\n");
        if stage != "queued" {
            next(&mut reports, |report| match report {
                Done::Job {
                    id: 1,
                    event: JobEvent::Finished { complete: true },
                } => Some(()),
                _ => None,
            })
            .await;
        }
        let cancel = CancellationToken::new();
        let mut unanswered = None;
        match stage {
            "second" => {
                let (silent, mut requests) = HostHandle::channel();
                tasks.run(vec![download(
                    2,
                    Relink::new(silent).link(),
                    &second,
                    cancel.clone(),
                )]);
                let Some(HostRequest::Share(reply)) = requests.recv().await else {
                    panic!("expected a request for the second session");
                };
                assert!(second.is_dir());
                unanswered = Some(reply);
                cancel.cancel();
            }
            "comparing" => {
                tasks.slow_tools(Some(Duration::from_secs(3600)));
                tasks.run(vec![Effect::Diff(Box::new(DiffRequest {
                    id: 3,
                    left: Location::Local(first.join("notes")),
                    right: Location::Local(root.join("notes")),
                    host: None,
                    layout: Theme::terminal().diff_layout(false),
                    copies: vec![first.clone()],
                    names: None,
                    cancel: cancel.clone(),
                }))]);
                tokio::task::yield_now().await;
                assert!(tasks.jobs.try_join_next().is_none());
            }
            "removing" => tasks.run(vec![Effect::RemoveCopies(vec![first.clone()])]),
            _ => {}
        }
        assert!(tasks.finish_jobs(Vec::new()).await, "{stage}");
        if let Some(reply) = unanswered {
            assert!(reply.is_closed());
        }
        if stage == "comparing" {
            assert!(cancel.is_cancelled());
        }
        assert!(!first.exists(), "{stage}: the first copy stayed");
        assert!(!second.exists(), "{stage}: the second directory stayed");
        assert_eq!(std::fs::read(root.join("notes")).unwrap(), b"one\n");
    }
}

#[tokio::test]
async fn quitting_does_not_remove_a_diff_directory_that_was_already_there() {
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path().join("diff-1-2-web");
    std::fs::create_dir(&dir).unwrap();
    std::fs::write(dir.join("notes"), "another run").unwrap();
    let (context, _runtime) = context_under(tmp.path());
    let (done, mut reports) = mpsc::unbounded_channel();
    let mut tasks = Tasks::start(context, done).await;
    let (handle, _requests) = HostHandle::channel();
    tasks.run(vec![download(
        2,
        Relink::new(handle).link(),
        &dir,
        CancellationToken::new(),
    )]);
    next(&mut reports, |report| match report {
        Done::CopyDirFailed { id: 2, .. } => Some(()),
        _ => None,
    })
    .await;
    tasks.run(vec![Effect::RemoveCopies(vec![dir.clone()])]);
    assert!(tasks.finish_jobs(Vec::new()).await);
    assert_eq!(std::fs::read(dir.join("notes")).unwrap(), b"another run");
}

#[tokio::test]
async fn diff_removes_the_copies_it_compared_once_it_ends_or_stops() {
    let tmp = tempfile::tempdir().unwrap();
    let root = std::fs::canonicalize(tmp.path()).unwrap();
    let (context, _runtime) = context_under(&root);
    let (done, mut reports) = mpsc::unbounded_channel();
    let mut tasks = Tasks::start(context, done).await;
    let copies = root.join("diff-1-2-web");
    let downloads = Arc::clone(&tasks.copies);
    let request = async |cancel: CancellationToken| {
        let copy = copies.join("a");
        let mut dir = CopyDir::create(copies.clone()).await.unwrap();
        dir.file(copy.clone()).create().await.unwrap();
        std::fs::write(&copy, "one\n").unwrap();
        downloads.keep(dir, &CancellationToken::new()).await;
        Effect::Diff(Box::new(DiffRequest {
            id: 7,
            left: Location::Local(copy),
            right: Location::Local(root.join("b")),
            host: None,
            layout: Theme::terminal().diff_layout(false),
            copies: vec![copies.clone()],
            names: Some(CopyNames {
                printed: ["diff-1-2-web/".into(), PathBuf::new()],
                shown: ["web:".into(), String::new()],
            }),
            cancel,
        }))
    };
    std::fs::write(root.join("b"), "two\n").unwrap();
    tasks.run(vec![request(CancellationToken::new()).await]);
    let (id, result) = next(&mut reports, |done| match done {
        Done::Diffed { id, result } => Some((id, result)),
        _ => None,
    })
    .await;
    assert_eq!(id, 7);
    let compared = result.unwrap();
    let noc_diff::Output::Unified(text) = compared.output else {
        panic!("expected unified output");
    };
    let text = String::from_utf8(text.into_bytes()).unwrap();
    assert!(
        text.contains("\x1b[48;5;1m\x1b[K\x1b[49mone") && text.ends_with("\x1b[49mtwo\n"),
        "{text}"
    );
    let unified = compared.unified.into_bytes();
    assert!(unified.starts_with(b"--- web:a\t"));
    assert!(
        text.contains("web:a") && !text.contains("diff-1-2-web"),
        "{text}"
    );
    assert!(
        unified.ends_with(b"-one\n+two\n"),
        "kept as diff printed it"
    );
    assert!(!copies.exists(), "the copies go");

    // Side by side, from what diff printed, even after the copies are gone.
    tasks.run(vec![Effect::ShowDiff {
        id: 8,
        unified: unified.clone(),
        layout: Theme::terminal().diff_layout(true),
        cancel: CancellationToken::new(),
    }]);
    let (id, result) = next(&mut reports, |done| match done {
        Done::Diffed { id, result } => Some((id, result)),
        _ => None,
    })
    .await;
    let shown = result.unwrap();
    let noc_diff::Output::Split(document) = shown.output else {
        panic!("expected columns");
    };
    let rows = document.as_slice();
    assert!(matches!(
        &rows[0],
        noc_viewer::Row::Pair { cells: [Some(old), _], .. }
            if old.text() == "web:a" && old.suffix.is_some()
    ));
    assert!(matches!(
        rows.last(),
        Some(noc_viewer::Row::Pair { cells: [Some(old), Some(new)], .. })
            if old.text() == "one" && new.text() == "two"
                && old.runs().is_empty() && old.heavy_guide
    ));
    assert_eq!((id, shown.unified.into_bytes()), (8, unified));
    assert!(
        matches!(shown.starts[..], [.., one, two] if one == two),
        "-one beside +two: {:?}",
        shown.starts
    );

    let stopped = CancellationToken::new();
    stopped.cancel();
    tasks.run(vec![request(stopped).await]);
    wait_for_job(&mut tasks).await;
    assert!(!copies.exists());
}

#[tokio::test]
async fn reloading_a_selected_remote_file_never_downloads_a_replacement_link_or_directory() {
    use std::fs;

    let tmp = tempfile::tempdir().unwrap();
    let Some((_server, fs)) = local_sftp(tmp.path()).await else {
        return;
    };
    let host = Relink::new(sharing(fs)).link();
    let source = tmp.path().join("notes");
    let copy = tmp.path().join("copy");
    let dir = LocalFs
        .open_dir(None, &tmp.path().to_owned())
        .await
        .unwrap();
    let other = tmp.path().join("other");
    fs::write(&source, b"first").unwrap();
    fs::write(&other, b"local only").unwrap();
    let (done, mut reports) = mpsc::unbounded_channel();
    for pass in 0..3 {
        if pass > 0 {
            fs::remove_file(&source).unwrap();
            if pass == 1 {
                std::os::unix::fs::symlink(&other, &source).unwrap();
            } else {
                fs::create_dir(&source).unwrap();
                fs::write(source.join("inside"), b"unrequested").unwrap();
            }
        }
        let files = Location::parse("web:notes");
        let mut target = dir.temporary_file(copy.clone());
        let work =
            controls(CancellationToken::new()).download(7, &done, files, host.clone(), &mut target);
        if pass == 0 {
            assert_matches!(
                work.await,
                Done::Job {
                    event: JobEvent::Finished { complete: true },
                    ..
                }
            );
            assert_eq!(fs::read(&copy).unwrap(), b"first");
            target.remove().await.unwrap();
        } else {
            let failure = next(&mut reports, |done| match done {
                Done::Job {
                    event: JobEvent::Failed { step, reply, .. },
                    ..
                } => {
                    assert_eq!(step, Step::Inspect);
                    reply
                        .send(Resolution::once(noc_ops::Decision::Abort))
                        .unwrap();
                    Some(())
                }
                _ => None,
            });
            let (end, ()) = tokio::join!(work, failure);
            assert_matches!(
                end,
                Done::Job {
                    event: JobEvent::Finished { complete: false },
                    ..
                }
            );
            assert!(fs::symlink_metadata(&copy).is_err());
        }
    }
}

fn tree_request(roots: [Location; 2], hosts: [Option<HostLink>; 2], dir: PathBuf) -> TreeRequest {
    TreeRequest {
        id: 3,
        roots,
        hosts,
        dir,
        layout: Theme::terminal().diff_layout(false),
        cancel: CancellationToken::new(),
        pause: watch::channel(false).1,
    }
}

fn tree_viewer() -> noc_viewer::Viewer {
    noc_viewer::Viewer::new(
        "test".to_owned(),
        noc_viewer::Sizes {
            part: 1024,
            window: 4096,
            ahead: 1024,
        },
    )
}

async fn collect_tree(
    request: TreeRequest,
    diff: Diff,
    split: bool,
) -> (noc_diff::DiffView, Result<(), Reason>, usize) {
    let (done, mut reports) = mpsc::unbounded_channel();
    let control = controls(request.cancel.clone());
    let work = tokio::spawn(diffing::run(request, control, diff, done, Duration::ZERO));
    let mut view = noc_diff::DiffView::new(split);
    let mut viewer = tree_viewer();
    let mut asked = 0;
    let result = loop {
        let event = next(&mut reports, |done| match done {
            Done::Tree { id: 3, event } => Some(event),
            other => panic!("unexpected report: {other:?}"),
        })
        .await;
        match event {
            TreeEvent::Progress(_) => {}
            TreeEvent::Permission(reply) => {
                asked += 1;
                reply.send(()).unwrap();
            }
            TreeEvent::Chunk(chunk) => view.append(&mut viewer, *chunk),
            TreeEvent::Finished(result) => break result,
            TreeEvent::Aborted => panic!("unexpected abort"),
        }
    };
    work.await.unwrap();
    view.finish_stream(&mut viewer);
    (view, result, asked)
}

#[tokio::test]
async fn a_tree_streams_before_consent_and_cleans_the_current_pair_on_cancel() {
    let tmp = tempfile::tempdir().unwrap();
    for sub in ["a", "b"] {
        let dir = tmp.path().join(sub);
        std::fs::create_dir(&dir).unwrap();
        std::fs::write(dir.join("first"), sub).unwrap();
        std::fs::write(dir.join("second"), "not downloaded yet").unwrap();
    }
    // Even a name sorted after both files is available before the first transfer.
    std::fs::create_dir(tmp.path().join("a/unique")).unwrap();
    let Some((_server, fs)) = local_sftp(tmp.path()).await else {
        return;
    };
    let roots = [
        Location::parse("web:a"),
        Location::Local(tmp.path().join("b")),
    ];
    let dir = tmp.path().join("copies");
    let request = tree_request(
        roots,
        [Some(Relink::new(sharing(fs)).link()), None],
        dir.clone(),
    );
    let cancel = request.cancel.clone();
    let (done, mut reports) = mpsc::unbounded_channel();
    // Hold the first file comparison indefinitely: the second pair must still be untouched.
    let work = tokio::spawn(diffing::run(
        request,
        controls(cancel.clone()),
        Diff::new(DIFF.into()),
        done,
        Duration::from_secs(3600),
    ));
    let mut permission = None;
    let mut early = false;
    while permission.is_none() || !early {
        let event = next(&mut reports, |done| match done {
            Done::Tree { event, .. } => Some(event),
            other => panic!("unexpected report: {other:?}"),
        })
        .await;
        match event {
            TreeEvent::Progress(_) => {}
            TreeEvent::Chunk(_) => early = true,
            TreeEvent::Permission(reply) => permission = Some(reply),
            other => panic!("unexpected event: {other:?}"),
        }
    }
    assert!(!dir.exists());
    permission.unwrap().send(()).unwrap();
    let update = next(&mut reports, |done| match done {
        Done::Tree {
            event: TreeEvent::Progress(p),
            ..
        } if matches!(p.stage, TreeStage::Comparing) => Some(p),
        _ => None,
    })
    .await;
    assert_eq!(update.path, Location::parse("web:a/first"));
    assert_eq!((update.files, update.differences), (0, 1));
    assert_eq!(std::fs::read_dir(&dir).unwrap().count(), 1);
    assert_eq!(std::fs::read(dir.join("left")).unwrap(), b"a");
    cancel.cancel();
    answer_of(work).await;
    assert!(!dir.exists());
    next(&mut reports, |done| match done {
        Done::Tree {
            event: TreeEvent::Aborted,
            ..
        } => Some(()),
        _ => None,
    })
    .await;
}

#[tokio::test]
async fn a_missing_local_diff_stops_before_downloading_the_next_pair() {
    let tmp = tempfile::tempdir().unwrap();
    let [here, there] = ["here", "there"].map(|name| tmp.path().join(name));
    for root in [&here, &there] {
        std::fs::create_dir(root).unwrap();
        for name in ["first", "second"] {
            std::fs::write(root.join(name), "test").unwrap();
        }
    }
    let Some((_server, fs)) = local_sftp(tmp.path()).await else {
        return;
    };
    let dir = tmp.path().join("copies");
    let request = tree_request(
        [Location::Local(here), Location::parse("web:there")],
        [None, Some(Relink::new(sharing(fs)).link())],
        dir.clone(),
    );
    let control = controls(request.cancel.clone());
    let (done, mut reports) = mpsc::unbounded_channel();
    let missing = Diff::new(tmp.path().join("missing-diff"));
    let work = tokio::spawn(diffing::run(
        request,
        control,
        missing,
        done,
        Duration::ZERO,
    ));
    let error = next(&mut reports, |done| match done {
        Done::Tree {
            event: TreeEvent::Permission(reply),
            ..
        } => {
            // A second download would now ask how to handle a missing source.
            std::fs::remove_file(there.join("second")).unwrap();
            reply.send(()).unwrap();
            None
        }
        Done::Tree {
            event: TreeEvent::Finished(Err(reason)),
            ..
        } => Some(reason),
        Done::Tree {
            event: TreeEvent::Progress(_),
            ..
        } => None,
        other => panic!("unexpected report: {other:?}"),
    })
    .await;
    assert!(error.text.contains("missing-diff"), "{error:?}");
    work.await.unwrap();
    assert!(!dir.exists());
}

#[tokio::test]
async fn diff_downloads_only_paired_files_and_shows_the_original_tree_names() {
    use std::os::unix::fs::symlink;

    let tmp = tempfile::tempdir().unwrap();
    let [web, db] = ["web", "db"].map(|name| tmp.path().join(name));
    for (root, data) in [(&web, "a"), (&db, "b")] {
        let dir = root.join("tree");
        std::fs::create_dir_all(dir.join("sub")).unwrap();
        symlink("tree", root.join("src")).unwrap();
        std::fs::write(dir.join("x"), format!("root {data}\n")).unwrap();
        std::fs::write(dir.join("sub/x"), format!("sub {data}\n")).unwrap();
        std::fs::write(dir.join("binary"), format!("\0{data}")).unwrap();
        symlink(format!("/srv/{data}"), dir.join("link")).unwrap();
        symlink("cycle", dir.join("cycle")).unwrap();
        symlink("../missing", dir.join("broken")).unwrap();
    }
    std::fs::write(db.join("tree/extra"), "one side").unwrap();
    std::fs::create_dir(web.join("tree/unique")).unwrap();
    std::fs::write(web.join("tree/unique/ignored"), "one side").unwrap();
    symlink("x", web.join("tree/type")).unwrap();
    std::fs::write(db.join("tree/type"), "regular").unwrap();
    let (Some((_one, a)), Some((_two, b))) = (local_sftp(&web).await, local_sftp(&db).await) else {
        return;
    };
    let hosts = [a, b].map(|fs| Relink::new(sharing(fs)).link());
    let roots = ["web:src", "db:src"].map(Location::parse);
    let dir = tmp.path().join("diff-1-2");
    let request = tree_request(roots, hosts.map(Some), dir.clone());
    let (view, result, asked) = collect_tree(request, Diff::new(DIFF.into()), false).await;
    result.unwrap();
    assert_eq!(asked, 1);
    assert!(!dir.exists());
    let text = std::str::from_utf8(view.shown().unwrap().unified.as_slice()).unwrap();
    for name in [
        "web:src/x",
        "db:src/x",
        "web:src/binary",
        "db:src/binary",
        "db:src: extra",
        "web:src: unique",
        "web:src/type and db:src/type have different types",
        "--- web:src/link\n+++ db:src/link\n@@ -1 +1 @@ Symlink\n-/srv/a\n+/srv/b",
        "--- web:src/sub/x",
        "-sub a\n+sub b",
        "-root a\n+root b",
    ] {
        assert!(text.contains(name), "{name}: {text}");
    }
    for hidden in ["diff-1-", "cycle", "broken", "ignored"] {
        assert!(!text.contains(hidden), "{text}");
    }
}

#[tokio::test]
async fn diff_compares_link_bytes_without_any_file_program_and_renders_both_columns() {
    use std::os::unix::fs::symlink;

    let tmp = tempfile::tempdir().unwrap();
    let [left, right] = ["old", "new"].map(|name| tmp.path().join(name));
    for dir in [&left, &right] {
        std::fs::create_dir_all(dir.join("empty")).unwrap();
        symlink("loop", dir.join("loop")).unwrap();
        symlink("/missing", dir.join("absolute")).unwrap();
        symlink("..", dir.join("parent")).unwrap();
    }
    symlink("../new", left.join("link")).unwrap();
    symlink(".././new", right.join("link")).unwrap();
    symlink(
        OsStr::from_bytes(b"old\n@@ -2 +2 @@\xff"),
        left.join("strange"),
    )
    .unwrap();
    symlink("new", right.join("strange")).unwrap();
    symlink("old", tmp.path().join("selected")).unwrap();
    std::fs::create_dir(left.join("only")).unwrap();
    let roots = [tmp.path().join("selected"), right].map(Location::Local);
    let request = tree_request(roots, [None, None], tmp.path().join("unused"));
    let missing = Diff::new(tmp.path().join("no-such-program"));
    let (view, result, asked) = collect_tree(request, missing, true).await;
    result.unwrap();
    assert_eq!(asked, 0);
    let shown = view.shown().unwrap();
    let text = std::str::from_utf8(shown.unified.as_slice()).unwrap();
    assert!(text.contains("--- selected/link\n+++ new/link\n"), "{text}");
    assert!(text.contains("-../new\n+.././new\n"), "{text}");
    assert!(text.contains("-old\\n@@ -2 +2 @@\\xff\n+new\n"), "{text}");
    assert!(text.contains("Only in selected: only"), "{text}");
    assert_eq!(text.matches("\n@@ ").count(), 2);
    let noc_diff::Output::Split(doc) = &shown.output else {
        panic!("expected columns");
    };
    assert!(doc.as_slice().iter().any(|row| matches!(row,
        noc_viewer::Row::Pair { cells: [Some(old), Some(new)], .. }
            if old.text() == "../new" && new.text() == ".././new"
    )));
}

#[tokio::test]
async fn paired_sockets_leave_a_warning_beside_the_other_directory_differences() {
    let tmp = tempfile::tempdir().unwrap();
    let dirs = ["one", "two"].map(|name| tmp.path().join(name));
    let _listeners = dirs.each_ref().map(|dir| {
        std::fs::create_dir(dir).unwrap();
        std::os::unix::net::UnixListener::bind(dir.join("socket")).unwrap()
    });
    std::fs::create_dir(dirs[1].join("extra")).unwrap();
    let roots = dirs.map(Location::Local);
    let request = tree_request(roots, [None, None], tmp.path().join("unused"));
    let (view, result, asked) = collect_tree(request, Diff::new("unused".into()), false).await;
    assert_eq!(asked, 0);
    assert_eq!(
        view.shown().unwrap().unified.as_slice(),
        b"Only in two: extra\n"
    );
    let warning = result.unwrap_err().text;
    assert!(
        warning.contains("one/socket") && warning.contains("two/socket"),
        "{warning}"
    );
}

#[tokio::test]
async fn a_tree_diff_never_reports_equality_after_a_file_changed_kind() {
    let tmp = tempfile::tempdir().unwrap();
    let dirs = ["one", "two"].map(|name| tmp.path().join(name));
    for dir in &dirs {
        std::fs::create_dir(dir).unwrap();
        std::fs::write(dir.join("file"), "same").unwrap();
    }
    let Some((_server, fs)) = local_sftp(tmp.path()).await else {
        return;
    };
    let roots = [Location::Local(dirs[0].clone()), Location::parse("web:two")];
    let request = tree_request(
        roots,
        [None, Some(Relink::new(sharing(fs)).link())],
        tmp.path().join("copies"),
    );
    let (done, mut reports) = mpsc::unbounded_channel();
    let control = controls(request.cancel.clone());
    let work = tokio::spawn(diffing::run(
        request,
        control,
        Diff::new(DIFF.into()),
        done,
        Duration::ZERO,
    ));
    let reply = next(&mut reports, |done| match done {
        Done::Tree {
            event: TreeEvent::Permission(reply),
            ..
        } => Some(reply),
        _ => None,
    })
    .await;
    let name = dirs[0].join("file");
    std::fs::remove_file(&name).unwrap();
    std::os::unix::fs::symlink("../two/file", name).unwrap();
    reply.send(()).unwrap();
    let result = next(&mut reports, |done| match done {
        Done::Tree {
            event: TreeEvent::Finished(result),
            ..
        } => Some(result),
        _ => None,
    })
    .await;
    assert!(result.unwrap_err().text.contains("one/file"));
    work.await.unwrap();
    assert!(!tmp.path().join("copies").exists());
}

#[cfg(debug_assertions)]
#[tokio::test]
async fn slow_tools_hold_back_diff_until_it_stops() {
    let tmp = tempfile::tempdir().unwrap();
    let root = std::fs::canonicalize(tmp.path()).unwrap();
    let (context, _runtime) = context_under(&root);
    let (done, _reports) = mpsc::unbounded_channel();
    let mut tasks = Tasks::start(context, done).await;
    tasks.slow_tools(Some(Duration::from_secs(3600)));
    let on_host = |name: &str| Location::Remote {
        host: "web".to_owned(),
        path: RemotePath::new(root.join(name).into_os_string().into_vec()),
    };
    let (host, asked) = host_running(None, None);
    let cancel = CancellationToken::new();
    tasks.run(vec![Effect::Diff(Box::new(DiffRequest {
        id: 7,
        left: on_host("a"),
        right: on_host("b"),
        host: Some(host),
        layout: Theme::terminal().diff_layout(false),
        copies: Vec::new(),
        names: None,
        cancel: cancel.clone(),
    }))]);
    assert!(
        tokio::time::timeout(Duration::from_millis(200), tasks.jobs.join_next())
            .await
            .is_err()
    );

    cancel.cancel();
    wait_for_job(&mut tasks).await;
    assert!(asked.await.unwrap().is_empty(), "diff never started");
}

/// The directories a host was asked to run a program in, and its arguments.
type Asked = Vec<(RemotePath, Vec<OsString>)>;

/// A host that starts each program it is asked to, `diff`, in the directory it is asked to,
/// here; or runs `script` in its place where there is one. And what it was asked, once its
/// handle goes.
fn host_running(
    fs: Option<Arc<SftpFs>>,
    script: Option<&'static str>,
) -> (HostHandle, tokio::task::JoinHandle<Asked>) {
    let (handle, mut requests) = HostHandle::channel();
    let asked = tokio::spawn(async move {
        let mut asked = Vec::new();
        while let Some(request) = requests.recv().await {
            if let HostRequest::Share(reply) = request {
                let _ = reply.send(Arc::clone(fs.as_ref().unwrap()));
                continue;
            }
            let HostRequest::Spawn {
                dir,
                program,
                args,
                reply,
            } = request
            else {
                panic!("unexpected host request");
            };
            assert_eq!(program, "diff");
            let script = script.unwrap_or(r#"exec "$0" "$@""#);
            let mut command = Command::new("/bin/sh");
            command.args(["-c", script, program]).args(&args);
            command.current_dir(dir.as_path());
            command.stdout(Stdio::piped()).stderr(Stdio::piped());
            let _ = reply.send(noc_process::spawn(&mut command).map_err(SshError::Io));
            asked.push((dir, args));
        }
        asked
    });
    (handle, asked)
}

#[tokio::test]
async fn on_one_host_only_a_paired_regular_file_starts_diff_and_can_require_a_download() {
    let tmp = tempfile::tempdir().unwrap();
    let root = std::fs::canonicalize(tmp.path()).unwrap();
    let roots = ["a", "b"].map(|name| {
        let path = root.join(name);
        std::fs::create_dir(&path).unwrap();
        std::fs::write(path.join("config"), format!("{name}\n")).unwrap();
        std::os::unix::fs::symlink(name, path.join("link")).unwrap();
        Location::Remote {
            host: "web".to_owned(),
            path: RemotePath::new(path.into_os_string().into_vec()),
        }
    });
    std::fs::write(root.join("a/only"), "left").unwrap();
    for script in [None, Some("exit 127")] {
        let Some((_server, fs)) = local_sftp(&root).await else {
            return;
        };
        let (handle, asked) = host_running(Some(Arc::new(fs)), script);
        let link = Relink::new(handle.clone()).link();
        drop(handle);
        let request = tree_request(
            roots.clone(),
            [Some(link.clone()), Some(link)],
            root.join("copies"),
        );
        let (view, result, prompts) = collect_tree(request, Diff::new(DIFF.into()), false).await;
        result.unwrap();
        assert_eq!(prompts, usize::from(script.is_some()));
        let text = std::str::from_utf8(view.shown().unwrap().unified.as_slice()).unwrap();
        assert!(text.contains("--- a/config\t"), "{text}");
        assert!(text.contains("--- a/link\n+++ b/link\n"), "{text}");
        assert!(text.contains("Only in a: only"), "{text}");
        assert!(!root.join("copies").exists());
        let asked = asked.await.unwrap();
        assert_eq!(asked.len(), 1);
        assert_eq!(asked[0].1, ["-u", "--", "a/config", "b/config"]);
    }
}

fn disconnected_at_spawn(fs: &Arc<SftpFs>, error: SshError) -> HostHandle {
    let (old, mut requests) = HostHandle::channel();
    let old_files = Arc::clone(fs);
    tokio::spawn(async move {
        while let Some(request) = requests.recv().await {
            match request {
                HostRequest::Share(reply) => {
                    let _ = reply.send(Arc::clone(&old_files));
                }
                HostRequest::Spawn { reply, .. } => {
                    let _ = reply.send(Err(error));
                    return;
                }
                _ => panic!("unexpected request"),
            }
        }
    });
    old
}

#[tokio::test]
async fn a_tree_retries_the_current_pair_through_the_new_connection_without_restarting() {
    use std::os::unix::process::ExitStatusExt as _;

    let tmp = tempfile::tempdir().unwrap();
    let root = std::fs::canonicalize(tmp.path()).unwrap();
    let Some((_server, fs)) = local_sftp(&root).await else {
        return;
    };
    let fs = Arc::new(fs);
    let roots = ["a", "b"].map(|name| {
        let path = root.join(name);
        std::fs::create_dir(&path).unwrap();
        std::fs::write(path.join("config"), name).unwrap();
        Location::Remote {
            host: "web".to_owned(),
            path: RemotePath::new(path.into_os_string().into_vec()),
        }
    });
    std::fs::create_dir(root.join("a/only")).unwrap();
    let old = disconnected_at_spawn(
        &fs,
        SshError::Disconnected {
            stderr: String::new(),
        },
    );
    let before_marker = disconnected_at_spawn(
        &fs,
        SshError::Exited {
            status: std::process::ExitStatus::from_raw(255 << 8),
            stderr: "connection lost".into(),
        },
    );
    let relink = Relink::new(old);
    let request = tree_request(
        roots,
        [Some(relink.link()), Some(relink.link())],
        root.join("unused"),
    );
    let (done, mut reports) = mpsc::unbounded_channel();
    let control = controls(request.cancel.clone());
    let work = tokio::spawn(diffing::run(
        request,
        control,
        Diff::new(DIFF.into()),
        done,
        Duration::ZERO,
    ));
    let (interrupted, tried) =
        host_running(Some(Arc::clone(&fs)), Some("echo incomplete; exit 255"));
    let (new, asked) = host_running(Some(fs), None);
    let mut replacements = [before_marker, interrupted, new].into_iter();
    let mut view = noc_diff::DiffView::new(false);
    let mut viewer = tree_viewer();
    loop {
        match next(&mut reports, Some).await {
            Done::Job {
                event: JobEvent::Failed { reply, .. },
                ..
            } => {
                // A restart would now see this one too.
                std::fs::create_dir_all(root.join("a/late")).unwrap();
                relink.connected(replacements.next().unwrap());
                reply
                    .send(Resolution::once(noc_ops::Decision::Retry))
                    .unwrap();
            }
            Done::Tree {
                event: TreeEvent::Progress(_),
                ..
            } => {}
            Done::Tree {
                event: TreeEvent::Chunk(chunk),
                ..
            } => view.append(&mut viewer, *chunk),
            Done::Tree {
                event: TreeEvent::Finished(Ok(())),
                ..
            } => break,
            other => panic!("unexpected result: {other:?}"),
        }
    }
    work.await.unwrap();
    let text = std::str::from_utf8(view.shown().unwrap().unified.as_slice()).unwrap();
    assert_eq!(text.matches("Only in a: only").count(), 1);
    assert!(
        !text.contains("late") && text.contains("--- a/config"),
        "{text}"
    );
    assert!(!text.contains("incomplete"), "{text}");
    assert_eq!(replacements.len(), 0);
    drop(relink);
    assert_eq!(tried.await.unwrap().len(), 1);
    assert_eq!(asked.await.unwrap().len(), 1);
}

#[tokio::test]
async fn reloading_files_on_one_host_rejects_a_directory_before_starting_diff() {
    let tmp = tempfile::tempdir().unwrap();
    let root = std::fs::canonicalize(tmp.path()).unwrap();
    let Some((_server, fs)) = local_sftp(&root).await else {
        return;
    };
    let (context, _runtime) = context_under(&root);
    let (done, mut reports) = mpsc::unbounded_channel();
    let mut tasks = Tasks::start(context, done).await;
    let (host, asked) = host_running(Some(Arc::new(fs)), None);
    let at = |name| Location::Remote {
        host: "web".to_owned(),
        path: RemotePath::new(root.join(name).into_os_string().into_vec()),
    };
    std::fs::write(root.join("a"), b"a").unwrap();
    std::os::unix::fs::symlink("a", root.join("b")).unwrap();
    for id in [1, 2] {
        if id == 2 {
            std::fs::remove_file(root.join("b")).unwrap();
            std::fs::create_dir(root.join("b")).unwrap();
            std::os::unix::fs::symlink("../a", root.join("b/a")).unwrap();
        }
        tasks.run(vec![Effect::Diff(Box::new(DiffRequest {
            id,
            left: at("a"),
            right: at("b"),
            host: Some(host.clone()),
            layout: Theme::terminal().diff_layout(false),
            copies: Vec::new(),
            names: None,
            cancel: CancellationToken::new(),
        }))]);
        let result = next(&mut reports, |done| match done {
            Done::Diffed { result, .. } => Some(result),
            _ => None,
        })
        .await;
        if id == 1 {
            assert!(result.unwrap().output.is_empty());
        } else {
            assert_eq!(result.unwrap_err().text, fl!("error-changed"));
        }
    }
    drop(host);
    assert_eq!(asked.await.unwrap().len(), 1);
}

#[tokio::test]
async fn a_comparison_on_a_host_runs_diff_there_or_says_that_it_has_none() {
    let tmp = tempfile::tempdir().unwrap();
    let root = std::fs::canonicalize(tmp.path()).unwrap();
    let (context, _runtime) = context_under(&root);
    let (done, mut reports) = mpsc::unbounded_channel();
    let mut tasks = Tasks::start(context, done).await;
    std::fs::write(root.join("a"), "one\n").unwrap();
    std::fs::write(root.join("b"), "two\n").unwrap();
    let on_host = |name: &str| Location::Remote {
        host: "web".to_owned(),
        path: RemotePath::new(root.join(name).into_os_string().into_vec()),
    };
    let request = |id, host| {
        Effect::Diff(Box::new(DiffRequest {
            id,
            left: on_host("a"),
            right: on_host("b"),
            host: Some(host),
            layout: Theme::terminal().diff_layout(false),
            copies: Vec::new(),
            names: None,
            cancel: CancellationToken::new(),
        }))
    };
    let Some((_server, fs)) = local_sftp(&root).await else {
        return;
    };
    let fs = Arc::new(fs);
    let run = |script| host_running(Some(Arc::clone(&fs)), script);
    let (host, asked) = run(None);
    tasks.run(vec![request(7, host)]);
    let (id, result) = next(&mut reports, |done| match done {
        Done::Diffed { id, result } => Some((id, result)),
        _ => None,
    })
    .await;
    assert_eq!(id, 7);
    let noc_diff::Output::Unified(text) = result.unwrap().output else {
        panic!("expected unified output");
    };
    let text = String::from_utf8(text.into_bytes()).unwrap();
    assert!(text.contains("one\n") && text.ends_with("two\n"), "{text}");
    // In the directory of both, which the output names them from.
    let args = ["-u", "--", "a", "b"].map(OsString::from).to_vec();
    let dir = RemotePath::new(root.clone().into_os_string().into_vec());
    assert_eq!(asked.await.unwrap(), [(dir, args)]);

    let (host, asked) = run(Some("echo 'sh: diff: not found' >&2; exit 127"));
    tasks.run(vec![request(8, host)]);
    let id = next(&mut reports, |done| match done {
        Done::NoDiffOnHost { id } => Some(id),
        _ => None,
    })
    .await;
    assert_eq!(id, 8);
    assert_eq!(asked.await.unwrap().len(), 1);

    // What went wrong after some of the differences comes with them, laid out.
    let (host, _asked) = run(Some("echo '-a'; echo 'denied: x' >&2; exit 2"));
    tasks.run(vec![request(9, host)]);
    let (id, result) = next(&mut reports, |done| match done {
        Done::Diffed { id, result } => Some((id, result)),
        _ => None,
    })
    .await;
    let shown = result.unwrap();
    assert_eq!((id, shown.unified.as_slice()), (9, &b"-a\n"[..]));
    assert_eq!(shown.trouble.as_deref(), Some("denied: x"));

    // A host that runs no programs, as one that serves SFTP alone, has no diff either.
    let (host, mut requests) = HostHandle::channel();
    tokio::spawn(async move {
        while let Some(request) = requests.recv().await {
            match request {
                HostRequest::Share(reply) => {
                    let _ = reply.send(Arc::clone(&fs));
                }
                HostRequest::Spawn { reply, .. } => {
                    let _ = reply.send(Err(SshError::NoPrograms));
                }
                _ => panic!("unexpected host request"),
            }
        }
    });
    tasks.run(vec![request(10, host)]);
    let id = next(&mut reports, |done| match done {
        Done::NoDiffOnHost { id } => Some(id),
        _ => None,
    })
    .await;
    assert_eq!(id, 10);
}

#[tokio::test]
async fn removing_diff_copies_leaves_other_entries_and_link_targets_alone() {
    let tmp = tempfile::tempdir().unwrap();
    let copies = tmp.path().join("diff-1-2-web");
    let copy = copies.join("notes");
    let mut dir = CopyDir::create(copies.clone()).await.unwrap();
    dir.file(copy.clone()).create().await.unwrap();
    std::fs::remove_file(&copy).unwrap();
    let outside = tmp.path().join("outside");
    std::fs::write(&outside, b"original").unwrap();
    std::os::unix::fs::symlink(&outside, &copy).unwrap();
    std::fs::write(copies.join("other"), b"keep").unwrap();
    assert_matches!(dir.remove().await, Err(VfsError::Changed(_)));
    assert!(copy.is_symlink());
    assert_eq!(std::fs::read(&outside).unwrap(), b"original");
    assert_eq!(std::fs::read(copies.join("other")).unwrap(), b"keep");
}

#[tokio::test]
async fn a_link_in_place_of_the_diff_directory_cannot_redirect_comparison_or_cleanup() {
    let tmp = tempfile::tempdir().unwrap();
    let path = tmp.path().join("diff-1-2-web");
    let copy = path.join("notes");
    let mut dir = CopyDir::create(path.clone()).await.unwrap();
    let moved = tmp.path().join("moved");
    std::fs::rename(&path, &moved).unwrap();
    std::fs::write(tmp.path().join("notes"), b"original").unwrap();
    std::os::unix::fs::symlink(tmp.path(), &path).unwrap();
    dir.file(copy.clone()).create().await.unwrap();
    assert!(moved.join("notes").exists());
    let files = [
        Location::Local(copy.clone()),
        Location::Local(tmp.path().join("notes")),
    ];
    let checked =
        diffing::check_files(files.each_ref(), None, &[path], std::slice::from_ref(&dir)).await;
    assert_eq!(checked.unwrap_err().text, fl!("error-changed"));
    assert_matches!(dir.remove().await, Err(VfsError::Changed(_)));
    assert!(!moved.join("notes").exists());
    assert_eq!(std::fs::read(&copy).unwrap(), b"original");
}

#[tokio::test]
async fn a_different_empty_directory_at_the_same_path_survives_diff_cleanup() {
    let tmp = tempfile::tempdir().unwrap();
    let path = tmp.path().join("diff-1-2-web");
    let dir = CopyDir::create(path.clone()).await.unwrap();
    std::fs::rename(&path, tmp.path().join("moved")).unwrap();
    std::fs::create_dir(&path).unwrap();
    assert_matches!(dir.remove().await, Err(VfsError::Changed(_)));
    assert!(path.is_dir());
}

#[tokio::test]
async fn a_save_leaves_unowned_names_alone_and_asks_about_a_taken_name() {
    let tmp = tempfile::tempdir().unwrap();
    let leftover = tmp.path().join(".SUMS.noc-1-1");
    std::fs::write(&leftover, b"part").unwrap();
    let mut left = Vec::new();
    let at = Location::Local(tmp.path().join("SUMS"));
    write_file(&at, b"x".to_vec(), (false, true), None, &mut left)
        .await
        .unwrap();
    assert_eq!(std::fs::read(leftover).unwrap(), b"part");
    assert!(left.is_empty());
    assert_eq!(std::fs::read(tmp.path().join("SUMS")).unwrap(), b"x");
    for atomic in [true, false] {
        let taken = write_file(&at, b"y".to_vec(), (false, atomic), None, &mut left).await;
        assert_matches!(taken, Err(Refused::Taken(_)), "atomic: {atomic}");
    }
    assert_eq!(std::fs::read(tmp.path().join("SUMS")).unwrap(), b"x");
}

#[test]
fn reports_of_progress_wait_for_their_batch() {
    let start = Instant::now();
    let at = |millis| start + Duration::from_millis(millis);
    let counts = |bytes| Counts {
        bytes_done: bytes,
        ..Counts::default()
    };
    let mut waiting = Waiting::new();
    assert_eq!(waiting.due(), None);
    // The first goes at once.
    assert!(waiting.take(at(0), ("a", Some("/to/a")), counts(1)));
    let batch = vec![(at(0), counts(1))];
    let at_a = ("a", Some("/to/a"));
    assert_eq!(waiting.send(at(0)), (None, Some((at_a, batch))));
    assert_eq!(waiting.due(), None, "none waits");
    // Those that come within BATCH wait for it.
    assert!(!waiting.take(at(5), ("a", Some("/to/a")), counts(2)));
    assert!(!waiting.take(at(15), ("b", Some("/to/b")), counts(3)));
    assert_eq!(waiting.due(), Some(at(20)));
    // One that comes after it goes with them, at its entry and where it goes.
    assert!(waiting.take(at(25), ("c", Some("/to/c")), counts(4)));
    let batch = vec![(at(5), counts(2)), (at(15), counts(3)), (at(25), counts(4))];
    let at_c = ("c", Some("/to/c"));
    assert_eq!(waiting.send(at(25)), (None, Some((at_c, batch))));
    // After a quiet spell, the next goes at once.
    assert!(waiting.take(at(100), ("d", Some("/to/d")), counts(5)));
}

#[test]
fn reports_of_counting_wait_for_their_batch_and_only_the_last_goes() {
    let start = Instant::now();
    let at = |millis| start + Duration::from_millis(millis);
    let mut waiting = Waiting::<&str>::new();
    let found = |items| Found {
        items,
        dirs: items / 2,
        bytes: items * 100,
        ..Found::default()
    };
    // The first goes at once.
    assert!(waiting.count(at(0), found(1)));
    assert_eq!(waiting.send(at(0)), (Some((at(0), found(1))), None));
    // Those that come within BATCH wait for it, the last in place of the others, with the
    // time of the first.
    assert!(!waiting.count(at(5), found(2)));
    assert!(!waiting.count(at(15), found(3)));
    assert!(!waiting.progress());
    assert_eq!(waiting.due(), Some(at(20)));
    assert_eq!(waiting.send(at(20)), (Some((at(5), found(3))), None));
    assert_eq!(waiting.due(), None, "none waits");
    // Progress that comes after a count goes after it.
    assert!(!waiting.count(at(25), found(4)));
    let counts = Counts::default();
    assert!(waiting.take(at(40), ("a", None), counts));
    let batch = vec![(at(40), counts)];
    assert_eq!(
        waiting.send(at(40)),
        (Some((at(25), found(4))), Some((("a", None), batch)))
    );
}

/// A report of a job's progress at `path`, which goes to the same in `/to`, with `bytes` of a
/// thousand done, as many of them of the file of a thousand at hand.
fn progress(path: &str, bytes: u64) -> Event<PathBuf> {
    let target = Path::new("/to").join(path.trim_start_matches('/'));
    transfer_progress(PathBuf::from(path), Some(target), bytes, 1000)
}

fn transfer_progress<P>(current: P, target: Option<P>, bytes: u64, total: u64) -> Event<P> {
    Event::Progress(noc_ops::Progress {
        current,
        target,
        items_done: 0,
        items_total: 1,
        dirs: Some(noc_ops::Tally::default()),
        skipped: 0,
        errors: 0,
        bytes_done: bytes,
        bytes_total: total,
        bytes_copied: bytes,
        file: Some(noc_ops::Tally { done: bytes, total }),
    })
}

#[tokio::test]
async fn tree_downloads_only_show_a_total_when_the_host_told_the_size() {
    let path = Location::parse("web:src/file");
    for size in [None, Some(1000)] {
        let mut initial = TreeProgress::new(&[path.clone(), path.clone()]);
        initial.stage = TreeStage::Downloading {
            done: 0,
            total: None,
        };
        let (status, shown) = watch::channel(initial);
        let (done, _reports) = mpsc::unbounded_channel();
        let (events, incoming) = mpsc::unbounded_channel();
        for bytes in [0, 100, 200] {
            let report = transfer_progress(path.clone(), None, bytes, size.unwrap_or(bytes));
            events.send(report).unwrap();
        }
        drop(events);
        batching::tree_reports(incoming, 1, &done, status).await;
        let stage = shown.borrow().stage;
        assert_matches!(stage, TreeStage::Downloading { done: 200, total } if total == size);
    }
}

#[tokio::test]
async fn a_partial_ownership_change_preserves_the_reason_and_errno_without_retry() {
    let (events, incoming) = mpsc::unbounded_channel();
    let (reply, mut decision) = oneshot::channel();
    let cause = VfsError::Io(std::io::Error::from_raw_os_error(13));
    events
        .send(Event::Failed {
            path: PathBuf::from("entry"),
            step: Step::SetAttributes,
            error: VfsError::OwnershipChanged(Box::new(cause)),
            reply,
        })
        .unwrap();
    drop(events);
    let (done, mut forwarded) = mpsc::unbounded_channel();
    let mut sending = pin!(forward(incoming, 7, &done, Location::Local));
    assert!(futures_util::poll!(&mut sending).is_pending());
    let JobEvent::Failed {
        retry,
        reason,
        reply,
        ..
    } = next_job_event(&mut forwarded, 7).await
    else {
        panic!("expected a partial failure");
    };
    assert!(!retry);
    assert_eq!(reason.code, Some(noc_vfs::Code::Os(13)));
    assert!(reason.text.starts_with("Ownership changed"));
    assert!(!reason.text.contains("os error 13"));
    let abort = Resolution::once(noc_ops::Decision::Abort);
    reply.send(abort).unwrap();
    sending.await;
    assert_eq!(decision.try_recv(), Ok(abort));
    assert!(forwarded.is_empty(), "the user already saw the failure");
}

#[tokio::test]
async fn abort_reports_changed_ownership_before_or_after_the_question_was_queued() {
    for queued in [false, true] {
        let (events, incoming) = mpsc::unbounded_channel();
        let cancel = CancellationToken::new();
        let mut reporter = controls(cancel.clone()).reporter(events);
        let mut job = pin!(async move {
            let cause = VfsError::PermissionDenied("entry".to_owned(), Some(noc_vfs::Code::Os(13)));
            let error = VfsError::OwnershipChanged(Box::new(cause));
            let path = PathBuf::from("/srv/entry");
            reporter.ask(path, Step::SetAttributes, error).await
        });
        let (done, mut forwarded) = mpsc::unbounded_channel();
        let mut sending = pin!(forward(incoming, 7, &done, Location::Local));
        if queued {
            assert!(futures_util::poll!(&mut job).is_pending());
            assert!(futures_util::poll!(&mut sending).is_pending());
        }
        cancel.cancel();
        // The UI has not taken anything from its queue yet.
        assert_eq!(job.now_or_never(), Some(noc_ops::Decision::Abort));
        assert!(sending.now_or_never().is_some());
        if queued {
            assert_matches!(
                forwarded.try_recv(),
                Ok(Done::Job {
                    event: JobEvent::Failed { retry: false, .. },
                    ..
                })
            );
        }
        let warning = unsaved(forwarded.try_recv().unwrap()).unwrap();
        assert!(warning.contains("/srv/entry"), "{warning}");
        assert!(warning.contains("Ownership changed"), "{warning}");
        assert!(
            warning.contains("Permission denied (errno 13)"),
            "{warning}"
        );
        assert!(forwarded.is_empty());
    }
}

#[tokio::test]
async fn changed_move_sources_and_permissions_cannot_be_retried() {
    let (events, incoming) = mpsc::unbounded_channel();
    for step in [Step::Remove, Step::SetAttributes] {
        let (reply, _decision) = oneshot::channel();
        events
            .send(Event::Failed {
                path: PathBuf::from("source"),
                step,
                error: VfsError::Changed("source".into()),
                reply,
            })
            .unwrap();
    }
    drop(events);
    let (done, mut forwarded) = mpsc::unbounded_channel();
    forward(incoming, 7, &done, Location::Local).await;
    for step in [Step::Remove, Step::SetAttributes] {
        assert_matches!(
            forwarded.try_recv(),
            Ok(Done::Job {
                event: JobEvent::Failed { retry: false, step: failed, .. },
                ..
            }) if failed == step
        );
    }
}

#[tokio::test]
async fn a_job_s_progress_goes_in_batches_before_what_it_reports_next() {
    let (events, incoming) = mpsc::unbounded_channel();
    for bytes in 1..=1000 {
        events.send(progress(&format!("/f{bytes}"), bytes)).unwrap();
    }
    let (reply, _decision) = oneshot::channel();
    let path = PathBuf::from("/f1000");
    let error = VfsError::Io(std::io::ErrorKind::PermissionDenied.into());
    let failed = Event::Failed {
        path,
        step: Step::Read,
        error,
        reply,
    };
    events.send(failed).unwrap();
    events.send(progress("/g", 1000)).unwrap();
    drop(events);
    let (done, mut forwarded) = mpsc::unbounded_channel();
    forward(incoming, 7, &done, Location::Local).await;

    let mut batches = Vec::new();
    let mut asked = None;
    while let Ok(Done::Job { id: 7, event }) = forwarded.try_recv() {
        match event {
            JobEvent::Progress {
                current,
                target,
                reports,
            } => batches.push(((current, target), reports)),
            JobEvent::Failed { .. } => asked = Some(batches.len()),
            other => panic!("{other:?}"),
        }
    }
    // The first goes at once; those that came right after it wait, and go before the
    // question; the last goes as the job ends.
    assert_eq!(batches[0].1.len(), 1);
    assert!(batches.len() < 10, "{} batches", batches.len());
    let before: usize = batches[..asked.unwrap()]
        .iter()
        .map(|batch| batch.1.len())
        .sum();
    assert_eq!(before, 1000);
    let to = |path: &str| Some(Location::Local(PathBuf::from(path)));
    assert_eq!(
        batches.last().unwrap().0,
        (Location::Local(PathBuf::from("/g")), to("/to/g"))
    );
    let reports: Vec<(Instant, Counts)> =
        batches.iter().flat_map(|batch| batch.1.clone()).collect();
    let bytes: Vec<u64> = reports.iter().map(|report| report.1.bytes_done).collect();
    let expected: Vec<u64> = (1..=1000).chain([1000]).collect();
    assert_eq!(bytes, expected, "every report, in order");
    let file = reports.iter().map(|report| report.1.file.unwrap().done);
    assert!(file.eq(expected), "with the bytes of its file");
    assert!(reports.array_windows().all(|[a, b]| a.0 <= b.0));
    for (at, reports) in &batches[..batches.len() - 1] {
        let last = reports.last().unwrap().1.bytes_done;
        let current = Location::Local(PathBuf::from(format!("/f{last}")));
        assert_eq!(*at, (current, to(&format!("/to/f{last}"))));
    }
}

#[tokio::test]
async fn where_a_move_placed_each_source_leaves_its_progress_in_batches() {
    // A move renames 1,000 files, each reported, then placed.
    let (events, incoming) = mpsc::unbounded_channel();
    for bytes in 1..=1000 {
        let name = format!("/f{bytes}");
        events.send(progress(&name, bytes)).unwrap();
        let placed = Event::Placed {
            source: PathBuf::from(&name),
            target: PathBuf::from(format!("/to{name}")),
        };
        events.send(placed).unwrap();
    }
    drop(events);
    let (done, mut forwarded) = mpsc::unbounded_channel();
    forward(incoming, 7, &done, Location::Local).await;

    let (mut batches, mut placed) = (0, Vec::new());
    while let Ok(Done::Job { id: 7, event }) = forwarded.try_recv() {
        match event {
            JobEvent::Progress { .. } => batches += 1,
            JobEvent::Placed { source, .. } => placed.push(source),
            other => panic!("{other:?}"),
        }
    }
    assert!(batches < 10, "{batches} batches");
    let sources = (1..=1000).map(|n| Location::Local(PathBuf::from(format!("/f{n}"))));
    assert!(placed.into_iter().eq(sources), "each, in order");
}

#[tokio::test]
async fn a_job_s_counting_goes_in_batches_in_order_with_its_progress() {
    // A move tries to rename, then counts 1,000 files one by one, then copies them.
    let (events, incoming) = mpsc::unbounded_channel();
    events.send(progress("/a", 0)).unwrap();
    for items in 1..=1000 {
        let (dirs, bytes, errors) = (items / 10, items * 10, items / 100);
        let scanning = Event::Scanning {
            items,
            dirs,
            bytes,
            skipped: errors * 2,
            errors,
        };
        events.send(scanning).unwrap();
    }
    events.send(progress("/b", 1)).unwrap();
    drop(events);
    let (done, mut forwarded) = mpsc::unbounded_channel();
    forward(incoming, 7, &done, Location::Local).await;

    let mut seen = Vec::new();
    while let Ok(Done::Job { id: 7, event }) = forwarded.try_recv() {
        seen.push(match event {
            JobEvent::Scanning { found, .. } => Some(found),
            JobEvent::Progress { .. } => None,
            other => panic!("{other:?}"),
        });
    }
    // The rename first, then a few counts, the last of all of them, then the copy.
    assert_eq!(seen.first(), Some(&None), "{seen:?}");
    assert_eq!(seen.last(), Some(&None), "{seen:?}");
    let counts: Vec<Found> = seen[1..seen.len() - 1]
        .iter()
        .map(|count| count.expect("a count"))
        .collect();
    assert!(counts.len() < 10, "{counts:?}");
    assert!(
        counts.array_windows().all(|[a, b]| a.items < b.items),
        "{counts:?}"
    );
    // The directories, the bytes, and what it left go with the entries they were found with.
    assert!(counts.iter().all(|found| {
        let (errors, left) = (found.items / 100, found.setbacks);
        (found.dirs, found.bytes) == (found.items / 10, found.items * 10)
            && (left.skipped, left.errors) == (errors * 2, errors)
    }));
    assert_eq!(counts.last().map(|found| found.items), Some(1000));
}

#[tokio::test]
async fn the_last_reports_of_a_job_go_once_it_is_quiet() {
    let (events, incoming) = mpsc::unbounded_channel();
    let (done, mut forwarded) = mpsc::unbounded_channel();
    let forwarding =
        tokio::spawn(async move { forward(incoming, 7, &done, Location::Local).await });
    events.send(progress("/a", 1)).unwrap();
    events.send(progress("/a", 2)).unwrap();
    let mut next = async || {
        let taken = tokio::time::timeout(Duration::from_secs(5), forwarded.recv()).await;
        match taken {
            Ok(Some(Done::Job {
                event: JobEvent::Progress { reports, .. },
                ..
            })) => reports
                .iter()
                .map(|report| report.1.bytes_done)
                .collect::<Vec<_>>(),
            _ => panic!("no batch"),
        }
    };
    assert_eq!(next().await, [1]);
    // The job goes on, and reports nothing more for now.
    assert_eq!(next().await, [2]);
    drop(events);
    forwarding.await.unwrap();
}
