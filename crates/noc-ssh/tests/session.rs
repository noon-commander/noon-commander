//! Session tests against `tests/support/fake-ssh`, which serves SFTP with the local
//! `sftp-server`. No network, no real ssh.

#![expect(
    clippy::unwrap_used,
    reason = "the helpers, which `allow-unwrap-in-tests` leaves out"
)]

use std::assert_matches;
use std::ffi::OsString;
use std::fmt::Write as _;
use std::io::Write as _;
use std::os::unix::fs::{PermissionsExt, symlink};
use std::os::unix::net::UnixListener;
use std::os::unix::process::ExitStatusExt as _;
use std::path::{Path, PathBuf};
use std::process::{ExitStatus, Stdio};
use std::time::Duration;

use noc_ssh::askpass::AskpassServer;
use noc_ssh::resolve::resolve;
use noc_ssh::version::{OpenSshVersion, check_version};
use noc_ssh::{Session, SftpChannel, SshError, SshSettings, Target, cleanup_stale};
use noc_vars::Template;
use openssh_sftp_client::{Sftp, SftpOptions};
use rustix::process::{Pid, Signal, kill_process, test_kill_process};
use tokio_util::sync::CancellationToken;

const FAKE_SSH: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/support/fake-ssh");

fn sftp_server() -> Option<PathBuf> {
    let found = std::env::var_os("SFTP_SERVER")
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
            .find(|path| path.is_file())
        });
    if found.is_none() {
        eprintln!("note: sftp-server not found, skipping; set SFTP_SERVER to run this test");
    }
    found
}

fn quote(value: &str) -> String {
    format!("'{}'", value.replace('\'', r"'\''"))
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
    stdin.write_all(script.as_bytes()).unwrap();
    drop(stdin);
    assert!(writer.wait().unwrap().success());
}

/// A wrapper around the fake ssh with its environment baked in, plus scratch directories.
struct Fake {
    dir: tempfile::TempDir,
    root: tempfile::TempDir,
    /// Short, so control socket paths stay far below the `sun_path` limit.
    runtime: tempfile::TempDir,
    settings: SshSettings,
}

impl Fake {
    fn new(vars: &[(&str, &str)]) -> Self {
        let dir = tempfile::tempdir().unwrap();
        let root = tempfile::tempdir().unwrap();
        let runtime = tempfile::Builder::new()
            .prefix("st")
            .tempdir_in("/tmp")
            .unwrap();
        let server = sftp_server().unwrap_or_else(|| PathBuf::from("/nonexistent/sftp-server"));
        let mut script = String::from("#!/bin/sh\n");
        let defaults = [
            ("FAKE_SSH_LOG", dir.path().join("log")),
            ("FAKE_SSH_PIDS", dir.path().join("pids")),
            ("FAKE_SSH_ROOT", root.path().to_path_buf()),
            ("FAKE_SSH_SFTP_SERVER", server),
        ];
        let defaults = defaults
            .iter()
            .map(|(name, path)| (*name, path.to_str().unwrap()));
        for (name, value) in defaults.chain(vars.iter().copied()) {
            writeln!(script, "{name}={}; export {name}", quote(value)).unwrap();
        }
        writeln!(script, "exec {} \"$@\"", quote(FAKE_SSH)).unwrap();
        let program = dir.path().join("ssh");
        write_program(&program, &script);
        let settings = SshSettings {
            program,
            ..SshSettings::default()
        };
        Self {
            dir,
            root,
            runtime,
            settings,
        }
    }

    /// Every command line the fake ssh was started with, in order.
    fn invocations(&self) -> Vec<Vec<String>> {
        let log = std::fs::read_to_string(self.dir.path().join("log")).unwrap_or_default();
        let mut invocations = Vec::new();
        let mut current = Vec::new();
        for line in log.lines() {
            if line == "--end--" {
                invocations.push(std::mem::take(&mut current));
            } else {
                current.push(line.to_owned());
            }
        }
        invocations
    }

    fn pids(&self) -> Vec<Pid> {
        std::fs::read_to_string(self.dir.path().join("pids"))
            .unwrap_or_default()
            .lines()
            .filter_map(|line| line.parse().ok().and_then(Pid::from_raw))
            .collect()
    }

    fn runtime_entries(&self) -> Vec<PathBuf> {
        std::fs::read_dir(self.runtime.path())
            .unwrap()
            .map(|entry| entry.unwrap().path())
            .collect()
    }

    async fn connect(&self, settings: &SshSettings) -> Result<Session, SshError> {
        let cancel = CancellationToken::new();
        Session::connect(
            settings,
            &Target::new("web"),
            self.runtime.path(),
            None,
            &cancel,
        )
        .await
    }
}

fn contains_pair(args: &[String], first: &str, second: &str) -> bool {
    args.array_windows().any(|[a, b]| a == first && b == second)
}

fn value_after<'a>(args: &'a [String], flag: &str) -> Option<&'a str> {
    let index = args.iter().position(|arg| arg == flag)?;
    args.get(index + 1).map(String::as_str)
}

async fn read_file(channel: SftpChannel, path: &str) -> (Vec<u8>, ExitStatus) {
    let SftpChannel {
        stdin,
        stdout,
        process,
    } = channel;
    let sftp = Sftp::new(stdin, stdout, SftpOptions::default())
        .await
        .unwrap();
    let mut fs = sftp.fs();
    let data = fs.read(path).await.unwrap().to_vec();
    drop(fs);
    sftp.close().await.unwrap();
    let status = process.finish().await.unwrap();
    (data, status)
}

fn is_gone(pid: Pid) -> bool {
    matches!(test_kill_process(pid), Err(rustix::io::Errno::SRCH))
}

#[tokio::test]
async fn checks_the_openssh_version() {
    let fake = Fake::new(&[]);
    assert_eq!(
        check_version(&fake.settings).await.unwrap(),
        OpenSshVersion { major: 9, minor: 9 }
    );
    let old = Fake::new(&[("FAKE_SSH_BANNER", "OpenSSH_8.2p1 Ubuntu-4ubuntu0.5")]);
    assert_matches!(
        check_version(&old.settings).await,
        Err(SshError::TooOld { .. })
    );
    let other = Fake::new(&[("FAKE_SSH_BANNER", "Dropbear v2022.83")]);
    assert_matches!(
        check_version(&other.settings).await,
        Err(SshError::NotOpenSsh { .. })
    );
    let missing = SshSettings {
        program: PathBuf::from("/nonexistent/ssh"),
        ..SshSettings::default()
    };
    assert_matches!(check_version(&missing).await, Err(SshError::Spawn { .. }));
}

#[tokio::test]
async fn resolves_effective_settings() {
    let fake = Fake::new(&[
        ("FAKE_SSH_USER", "deploy"),
        ("FAKE_SSH_HOSTNAME", "10.0.0.5"),
        ("FAKE_SSH_PORT", "2222"),
    ]);
    let settings = SshSettings {
        args: vec!["-v".to_owned()],
        ..fake.settings.clone()
    };
    let host = resolve(&settings, &Target::new("web")).await.unwrap();
    assert_eq!(host.address(), "deploy@10.0.0.5:2222");
    assert_eq!(fake.invocations(), [["-v", "-G", "--", "web"]]);
}

#[tokio::test]
async fn multiplexes_sftp_channels_over_one_master() {
    if sftp_server().is_none() {
        return;
    }
    let fake = Fake::new(&[]);
    std::fs::write(fake.root.path().join("hello.txt"), b"hello").unwrap();
    let session = fake.connect(&fake.settings).await.unwrap();
    assert!(session.is_multiplexed());
    assert!(!session.is_closed());

    let first = session.open_sftp().unwrap();
    let second = session.open_sftp().unwrap();
    let (a, b) = tokio::join!(
        read_file(first, "hello.txt"),
        read_file(second, "hello.txt")
    );
    for (data, status) in [a, b] {
        assert_eq!(data, b"hello");
        assert!(status.success());
    }

    let invocations = fake.invocations();
    assert_eq!(invocations.len(), 3);
    let master = &invocations[0];
    assert!(master.iter().any(|arg| arg == "-M"));
    assert!(contains_pair(master, "-o", "ControlPersist=no"));
    assert!(master.ends_with(&["--".to_owned(), "web".to_owned()]));
    let control_path = value_after(master, "-S").unwrap();
    assert!(control_path.starts_with(fake.runtime.path().to_str().unwrap()));
    for channel in &invocations[1..] {
        assert_eq!(value_after(channel, "-S"), Some(control_path));
        assert!(contains_pair(channel, "-o", "BatchMode=yes"));
        assert!(contains_pair(channel, "-o", "ControlMaster=no"));
        assert!(channel.ends_with(&["--", "web", "sftp"].map(String::from)));
    }

    session.close().await;
    assert!(
        fake.runtime_entries().is_empty(),
        "the control socket is left"
    );
    assert_eq!(fake.invocations().last().unwrap()[..2], ["-F", "/dev/null"]);
    assert!(fake.pids().into_iter().all(is_gone));
}

fn run_with(words: &[&str]) -> Vec<Template> {
    words
        .iter()
        .map(|word| Template::parse(word).unwrap())
        .collect()
}

#[tokio::test]
async fn runs_a_command_in_a_directory_over_the_master() {
    // The variable is the host's: only the fake ssh has it.
    let fake = Fake::new(&[("NOC_TEST_SHELL", "/bin/sh")]);
    let dir = fake.root.path().join("it's here");
    std::fs::create_dir(&dir).unwrap();
    let session = fake.connect(&fake.settings).await.unwrap();
    let run = run_with(&["$NOC_TEST_SHELL", "-c"]);
    let mut command = session
        .command_in(b"it's here", &run, "pwd -P > out\necho done >> out")
        .unwrap();
    let status = command.stdin(Stdio::null()).status().await.unwrap();
    assert!(status.success());
    let out = std::fs::read_to_string(dir.join("out")).unwrap();
    let real = dir.canonicalize().unwrap();
    assert_eq!(out, format!("{}\ndone\n", real.display()));

    let invocations = fake.invocations();
    let control_path = value_after(&invocations[0], "-S").unwrap();
    let ran = &invocations[1];
    assert_eq!(value_after(ran, "-S"), Some(control_path));
    for option in ["RequestTTY=yes", "RemoteCommand=none", "ControlMaster=no"] {
        assert!(contains_pair(ran, "-o", option), "{option}");
    }
    // The log has a line for each line of the remote command.
    let tail = [
        "--",
        "web",
        "cd -- 'it'\\''s here' || exit",
        "exec \"$NOC_TEST_SHELL\" '-c' 'pwd -P > out",
        "echo done >> out'",
    ];
    assert!(ran.ends_with(&tail.map(String::from)), "{ran:?}");

    // A failed cd runs nothing; the home directory needs none.
    let mut missing = session.command_in(b"gone", &run, "touch made").unwrap();
    let status = missing.stdin(Stdio::null()).status().await.unwrap();
    assert!(!status.success());
    assert!(!fake.root.path().join("made").exists());
    let mut home = session.command_in(b"", &run, "touch made").unwrap();
    assert!(home.status().await.unwrap().success());
    assert!(fake.root.path().join("made").exists());

    // The command comes after the words of run, as one word, whatever is in it; `sh -c`
    // gives the word after its script as `$0`, and the command as `$1`.
    let script = "printf '%s|' \"$1\" \"$#\" \"$0\" > args";
    let printf = run_with(&["/bin/sh", "-c", script, "${NOC_TEST_SHELL}x"]);
    let mut args = session.command_in(b"", &printf, "it's $HOME *").unwrap();
    assert!(args.status().await.unwrap().success());
    let printed = std::fs::read_to_string(fake.root.path().join("args")).unwrap();
    assert_eq!(printed, "it's $HOME *|1|/bin/shx|");
    session.close().await;
    assert_matches!(
        session_after_close(&fake)
            .await
            .command_in(b"", &run, "true"),
        Err(SshError::Disconnected { .. })
    );
}

fn os_args(args: &[&str]) -> Vec<OsString> {
    args.iter().map(OsString::from).collect()
}

#[tokio::test]
async fn spawns_a_program_without_a_terminal_and_reads_its_output() {
    let fake = Fake::new(&[]);
    let dir = fake.root.path().join("it's here");
    std::fs::create_dir(&dir).unwrap();
    // A word the shell expanded would print this name instead of `*`.
    std::fs::write(dir.join("file"), b"").unwrap();
    let session = fake.connect(&fake.settings).await.unwrap();
    let args = os_args(&["%s|", "a b", "$HOME", "*", "-x", "it's", r"a\\b\'c\"]);
    let child = session
        .spawn_in(b"it's here", "printf", &args)
        .await
        .unwrap();
    let output = child.wait_with_output().await.unwrap();
    assert!(output.status.success(), "{output:?}");
    assert_eq!(
        output.stdout, br"a b|$HOME|*|-x|it's|a\\b\'c\|",
        "without the marker"
    );

    let invocations = fake.invocations();
    let control_path = value_after(&invocations[0], "-S").unwrap();
    let ran = &invocations[1];
    assert_eq!(value_after(ran, "-S"), Some(control_path));
    for option in [
        "RequestTTY=no",
        "RemoteCommand=none",
        "ControlMaster=no",
        "BatchMode=yes",
    ] {
        assert!(contains_pair(ran, "-o", option), "{option}");
    }
    let tail = [
        "cd -- 'it'\\''s here' || exit",
        r"exec 'printf' '%s|' 'a b' '$HOME' '*' '-x' 'it'\''s' 'a'\\''\\'b'\\''\''c'\\''",
    ];
    assert!(ran.ends_with(&tail.map(String::from)), "{ran:?}");
    let [.., dash, web, marker, _, _] = &ran[..] else {
        panic!("{ran:?}");
    };
    assert_eq!([dash, web], ["--", "web"]);
    assert_marker(marker);

    // A failed cd runs nothing.
    let child = session
        .spawn_in(b"gone", "printf", &os_args(&["ran"]))
        .await
        .unwrap();
    let output = child.wait_with_output().await.unwrap();
    assert!(!output.status.success());
    assert!(output.stdout.is_empty(), "{output:?}");
    // The marker comes before the program, so that 127 still says the host has none.
    let child = session
        .spawn_in(b"", "noc-no-such-program", &[])
        .await
        .unwrap();
    let output = child.wait_with_output().await.unwrap();
    assert_eq!(output.status.code(), Some(127), "{output:?}");
    assert!(output.stdout.is_empty(), "{output:?}");
    session.close().await;
    assert_matches!(
        session_after_close(&fake)
            .await
            .spawn_in(b"", "true", &[])
            .await,
        Err(SshError::Disconnected { .. })
    );
}

/// `line`, of the remote command, prints `noc-` and a random marker of 16 hex digits.
fn assert_marker(line: &str) {
    let marker = line
        .strip_prefix(r"printf '%s%s'\\'n' 'noc-' '")
        .and_then(|rest| rest.strip_suffix('\''));
    assert!(
        marker.is_some_and(
            |marker| marker.len() == 16 && marker.bytes().all(|byte| byte.is_ascii_hexdigit())
        ),
        "{line}"
    );
}

#[tokio::test]
async fn a_shell_can_print_before_the_marker_with_or_without_a_newline() {
    for preamble in ["Welcome!\n", "x", "Hello\nnoc-"] {
        let fake = Fake::new(&[("FAKE_SSH_PREAMBLE", preamble)]);
        for multiplex in [true, false] {
            let settings = SshSettings {
                multiplex,
                ..fake.settings.clone()
            };
            let session = fake.connect(&settings).await.unwrap();
            let args = os_args(&[r"\000one\ntwo"]);
            let child = session.spawn_in(b"", "printf", &args).await.unwrap();
            let output = child.wait_with_output().await.unwrap();
            assert!(output.status.success(), "{output:?}");
            assert_eq!(output.stdout, b"\0one\ntwo");
            session.close().await;
        }
    }
}

#[tokio::test]
async fn a_program_runs_however_much_ssh_says_before_it() {
    // More than a pipe holds, as `-vvv` may say while it connects.
    let said = "debug3: ".repeat(10_000);
    let fake = Fake::new(&[("FAKE_SSH_GREETING", &said)]);
    let settings = SshSettings {
        multiplex: false,
        ..fake.settings.clone()
    };
    let session = fake.connect(&settings).await.unwrap();
    let args = os_args(&["ran"]);
    let started = session.spawn_in(b"", "printf", &args);
    let child = tokio::time::timeout(Duration::from_secs(10), started)
        .await
        .unwrap()
        .unwrap();
    let output = child.wait_with_output().await.unwrap();
    assert_eq!(output.stdout, b"ran");
}

#[tokio::test]
async fn a_host_that_runs_no_programs_says_so_and_one_that_cannot_connect_why() {
    let fake = Fake::new(&[(
        "FAKE_SSH_REFUSE",
        "This account is currently not available.",
    )]);
    for multiplex in [true, false] {
        let settings = SshSettings {
            multiplex,
            ..fake.settings.clone()
        };
        let session = fake.connect(&settings).await.unwrap();
        assert_matches!(
            session.spawn_in(b"", "true", &[]).await,
            Err(SshError::NoPrograms),
            "multiplex: {multiplex}"
        );
        session.close().await;
    }
    // One that prints nothing, as `ForceCommand internal-sftp` without input.
    let silent = fake.dir.path().join("silent");
    write_program(&silent, "#!/bin/sh\nexit 0\n");
    let settings = SshSettings {
        program: silent,
        multiplex: false,
        ..fake.settings.clone()
    };
    let session = fake.connect(&settings).await.unwrap();
    assert_matches!(
        session.spawn_in(b"", "true", &[]).await,
        Err(SshError::NoPrograms)
    );
    // Without multiplexing each program connects on its own, which may fail.
    let fake = Fake::new(&[("FAKE_SSH_FAIL", "Permission denied (publickey).")]);
    let settings = SshSettings {
        multiplex: false,
        ..fake.settings.clone()
    };
    let session = fake.connect(&settings).await.unwrap();
    assert_matches!(
        session.spawn_in(b"", "true", &[]).await,
        Err(SshError::Exited { stderr, .. }) if stderr == "Permission denied (publickey)."
    );
}

#[tokio::test]
async fn spawns_a_program_with_a_connection_of_its_own_without_multiplexing() {
    let fake = Fake::new(&[]);
    let settings = SshSettings {
        multiplex: false,
        ..fake.settings.clone()
    };
    let session = fake.connect(&settings).await.unwrap();
    let child = session.spawn_in(b"", "pwd", &[]).await.unwrap();
    let output = child.wait_with_output().await.unwrap();
    assert!(output.status.success(), "{output:?}");
    let real = fake.root.path().canonicalize().unwrap();
    let printed = PathBuf::from(String::from_utf8(output.stdout).unwrap().trim_end())
        .canonicalize()
        .unwrap();
    assert_eq!(printed, real);
    let ran = &fake.invocations()[0];
    assert!(!ran.iter().any(|arg| arg == "-S"));
    assert!(contains_pair(ran, "-o", "RequestTTY=no"));
    assert!(!contains_pair(ran, "-o", "BatchMode=yes"));
    let [.., dash, web, marker, exec] = &ran[..] else {
        panic!("{ran:?}");
    };
    assert_eq!([dash, web, exec], ["--", "web", "exec 'pwd'"]);
    assert_marker(marker);
    session.close().await;
}

/// A session whose master has gone away.
async fn session_after_close(fake: &Fake) -> Session {
    let session = fake.connect(&fake.settings).await.unwrap();
    kill_process(master_pid(fake), Signal::TERM).unwrap();
    tokio::time::timeout(Duration::from_secs(10), session.closed())
        .await
        .unwrap();
    session
}

#[tokio::test]
async fn opens_direct_channels_without_multiplexing() {
    if sftp_server().is_none() {
        return;
    }
    let fake = Fake::new(&[]);
    std::fs::write(fake.root.path().join("hello.txt"), b"direct").unwrap();
    let settings = SshSettings {
        multiplex: false,
        ..fake.settings.clone()
    };
    let session = fake.connect(&settings).await.unwrap();
    assert!(!session.is_multiplexed());
    assert!(
        fake.invocations().is_empty(),
        "no master without multiplexing"
    );

    let (data, status) = read_file(session.open_sftp().unwrap(), "hello.txt").await;
    assert_eq!(data, b"direct");
    assert!(status.success());
    let channel = &fake.invocations()[0];
    assert!(!channel.iter().any(|arg| arg == "-S" || arg == "-M"));
    assert!(contains_pair(channel, "-o", "Tunnel=no"));
    session.close().await;
}

#[tokio::test]
async fn reports_authentication_failures() {
    let fake = Fake::new(&[(
        "FAKE_SSH_FAIL",
        "deploy@web: Permission denied (publickey).",
    )]);
    match fake.connect(&fake.settings).await {
        Err(SshError::Exited { status, stderr }) => {
            assert_eq!(status.code(), Some(255));
            assert!(stderr.contains("Permission denied (publickey)"), "{stderr}");
        }
        other => panic!("expected an exit error, got {other:?}"),
    }
    assert_eq!(fake.runtime_entries(), [] as [PathBuf; 0]);
}

#[tokio::test]
async fn cancels_a_pending_connection() {
    let fake = Fake::new(&[("FAKE_SSH_HANG", "1")]);
    let cancel = CancellationToken::new();
    let target = Target::new("web");
    let connect = Session::connect(&fake.settings, &target, fake.runtime.path(), None, &cancel);
    let canceller = async {
        // Cancel only once the master is running, however slow process startup is.
        while fake.pids().is_empty() {
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
        cancel.cancel();
    };
    let (result, ()) = tokio::join!(connect, canceller);
    assert_matches!(result, Err(SshError::Cancelled));
    let pids = fake.pids();
    assert_eq!(pids.len(), 1);
    assert!(is_gone(pids[0]), "the master is still running");
}

#[tokio::test]
async fn a_symlink_to_a_socket_does_not_make_the_master_ready() {
    let fake = Fake::new(&[("FAKE_SSH_HANG", "1")]);
    let other = fake.runtime.path().join("other");
    let _listener = UnixListener::bind(&other).unwrap();
    let link = async {
        while fake.pids().is_empty() {
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
        let path = PathBuf::from(value_after(&fake.invocations()[0], "-S").unwrap());
        symlink(other, &path).unwrap();
        path
    };
    let (result, path) = tokio::time::timeout(Duration::from_secs(10), async {
        tokio::join!(fake.connect(&fake.settings), link)
    })
    .await
    .unwrap();
    assert_matches!(result, Err(SshError::Io(_)));
    assert!(is_gone(master_pid(&fake)));
    assert!(path.is_symlink());
}

#[tokio::test]
async fn notices_when_the_master_goes_away() {
    if sftp_server().is_none() {
        return;
    }
    let fake = Fake::new(&[]);
    let session = fake.connect(&fake.settings).await.unwrap();
    kill_process(master_pid(&fake), Signal::TERM).unwrap();

    tokio::time::timeout(Duration::from_secs(5), session.closed())
        .await
        .expect("the session did not notice that the master exited");
    assert!(session.is_closed());
    assert!(session.exit_status().is_some_and(|status| status.success()));
    assert_matches!(session.open_sftp(), Err(SshError::Disconnected { .. }));
    session.close().await;
}

/// Called just after connecting, before the first channel or control command.
fn master_pid(fake: &Fake) -> Pid {
    *fake.pids().last().unwrap()
}

#[tokio::test]
async fn dropping_close_while_exit_hangs_stops_the_master_and_removes_its_socket() {
    let fake = Fake::new(&[("FAKE_SSH_EXIT", "hang")]);
    let session = fake.connect(&fake.settings).await.unwrap();
    let pid = master_pid(&fake);
    tokio::time::timeout(Duration::from_secs(10), async {
        tokio::select! {
            () = session.close() => panic!("the exit request should still be pending"),
            () = async {
                while fake.pids().len() < 2 {
                    tokio::time::sleep(Duration::from_millis(10)).await;
                }
            } => {}
        }
        while !is_gone(pid) || !fake.runtime_entries().is_empty() {
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
    })
    .await
    .unwrap();
}

#[tokio::test]
async fn an_acknowledged_exit_still_waits_for_the_master_to_stop() {
    let fake = Fake::new(&[("FAKE_SSH_EXIT", "acknowledge")]);
    let session = fake.connect(&fake.settings).await.unwrap();
    let pid = master_pid(&fake);
    tokio::time::timeout(Duration::from_secs(10), session.close())
        .await
        .unwrap();
    assert!(is_gone(pid));
    assert_eq!(fake.runtime_entries(), [] as [PathBuf; 0]);
}

#[tokio::test]
async fn close_neither_talks_to_nor_removes_a_replacement() {
    let fake = Fake::new(&[("FAKE_SSH_UNLINK", "1")]);
    let session = fake.connect(&fake.settings).await.unwrap();
    let pid = master_pid(&fake);
    let path = &fake.runtime_entries()[0];
    let moved = path.with_extension("moved");
    std::fs::rename(path, &moved).unwrap();
    symlink(&moved, path).unwrap();
    session.close().await;
    assert!(is_gone(pid));
    assert_eq!(fake.invocations().len(), 1);
    assert!(path.is_symlink());
}

#[tokio::test]
async fn keeps_only_what_the_master_says_once_connected() {
    let greeting = "+----[SHA256]-----+";
    let fake = Fake::new(&[
        ("FAKE_SSH_GREETING", greeting),
        (
            "FAKE_SSH_LAST_WORDS",
            "Connection to web closed by remote host.",
        ),
    ]);
    let session = fake.connect(&fake.settings).await.unwrap();
    kill_process(master_pid(&fake), Signal::TERM).unwrap();
    tokio::time::timeout(Duration::from_secs(5), session.closed())
        .await
        .unwrap();
    assert_eq!(session.stderr(), "Connection to web closed by remote host.");
    session.close().await;

    // Killed, ssh says nothing, and the greeting is no reason.
    let fake = Fake::new(&[("FAKE_SSH_GREETING", greeting)]);
    let session = fake.connect(&fake.settings).await.unwrap();
    kill_process(master_pid(&fake), Signal::KILL).unwrap();
    tokio::time::timeout(Duration::from_secs(5), session.closed())
        .await
        .unwrap();
    assert_eq!(session.stderr(), "");
    assert_eq!(
        session.exit_status().and_then(|status| status.signal()),
        Some(9)
    );
    session.close().await;
}

#[tokio::test]
async fn notices_when_a_channel_ends() {
    if sftp_server().is_none() {
        return;
    }
    let fake = Fake::new(&[]);
    let settings = SshSettings {
        multiplex: false,
        ..fake.settings.clone()
    };
    let session = fake.connect(&settings).await.unwrap();
    let SftpChannel {
        stdin,
        stdout,
        mut process,
    } = session.open_sftp().unwrap();
    let sftp = Sftp::new(stdin, stdout, SftpOptions::default())
        .await
        .unwrap();
    let pid = Pid::from_raw(i32::try_from(process.id().unwrap()).unwrap()).unwrap();
    let wait = tokio::time::timeout(Duration::from_millis(200), process.wait()).await;
    assert!(wait.is_err(), "the channel is still open");

    // Without multiplexing the channel is the connection, so this is a lost connection.
    kill_process(pid, Signal::TERM).unwrap();
    tokio::time::timeout(Duration::from_secs(5), process.wait())
        .await
        .expect("the channel's end went unnoticed");
    drop(sftp);
    session.close().await;
}

#[tokio::test]
async fn passes_prompts_to_the_askpass_program() {
    if sftp_server().is_none() {
        return;
    }
    let fake = Fake::new(&[("FAKE_SSH_PASSWORD", "hunter2")]);
    // Without askpass, ssh cannot prompt and authentication fails.
    assert_matches!(
        fake.connect(&fake.settings).await,
        Err(SshError::Exited { .. })
    );

    let askpass = fake.dir.path().join("askpass");
    write_program(&askpass, "#!/bin/sh\nprintf '%s\\n' hunter2\n");
    let (server, _events) = AskpassServer::bind(fake.runtime.path(), askpass).unwrap();
    let session = Session::connect(
        &fake.settings,
        &Target::new("web"),
        fake.runtime.path(),
        Some(server.env("web")),
        &CancellationToken::new(),
    )
    .await
    .unwrap();
    assert!(!session.is_closed());
    session.close().await;
}

#[tokio::test]
async fn cleans_up_after_dead_instances_only() {
    let fake = Fake::new(&[]);
    let stale = fake.runtime.path().join("cm-999999999-0badf00d");
    let temporary = stale.with_extension("aBcDeF0123456789");
    let live = fake
        .runtime
        .path()
        .join(format!("cm-{}-0badf00d", std::process::id()));
    let creating = live.with_extension("aBcDeF0123456789");
    let file = fake.runtime.path().join("cm-999999999-abcdef12");
    let link = fake.runtime.path().join("cm-999999999-abcdef13");
    for path in [&stale, &temporary, &live, &creating] {
        drop(UnixListener::bind(path).unwrap());
    }
    std::fs::write(&file, "keep").unwrap();
    symlink(&live, &link).unwrap();
    cleanup_stale(fake.runtime.path(), &fake.settings).await;
    assert!(!stale.exists());
    assert!(!temporary.exists());
    assert!(live.exists());
    assert!(creating.exists());
    assert_eq!(std::fs::read_to_string(file).unwrap(), "keep");
    assert!(link.is_symlink());
    let invocations = fake.invocations();
    assert_eq!(invocations.len(), 2);
    for path in [&stale, &temporary] {
        assert!(invocations.iter().any(|args| {
            contains_pair(args, "-O", "exit") && value_after(args, "-S") == path.to_str()
        }));
    }
}

#[tokio::test]
async fn cleanup_stops_an_orphaned_master_through_its_socket() {
    let fake = Fake::new(&[]);
    let session = fake.connect(&fake.settings).await.unwrap();
    let orphan = fake.runtime.path().join("cm-999999999-0badf00d");
    std::fs::rename(&fake.runtime_entries()[0], &orphan).unwrap();
    cleanup_stale(fake.runtime.path(), &fake.settings).await;
    tokio::time::timeout(Duration::from_secs(5), session.closed())
        .await
        .unwrap();
    assert!(!orphan.exists());
    session.close().await;
}

#[tokio::test]
async fn cleanup_keeps_a_listening_socket_whatever_the_exit_reply() {
    for reply in ["fail", "acknowledge"] {
        let fake = Fake::new(&[("FAKE_SSH_EXIT", reply)]);
        let path = fake.runtime.path().join("cm-999999999-0badf00d");
        let _listener = UnixListener::bind(&path).unwrap();
        cleanup_stale(fake.runtime.path(), &fake.settings).await;
        assert!(path.exists(), "{reply}");
        assert_eq!(fake.invocations().len(), 1);
    }
}

#[tokio::test]
async fn cleanup_leaves_a_socket_replaced_during_the_exit_request() {
    let fake = Fake::new(&[]);
    let path = fake.runtime.path().join("cm-999999999-0badf00d");
    let listener = tokio::net::UnixListener::bind(&path).unwrap();
    let replace = async {
        let _client = listener.accept().await.unwrap();
        std::fs::rename(&path, path.with_extension("old")).unwrap();
        drop(UnixListener::bind(&path).unwrap());
    };
    tokio::time::timeout(Duration::from_secs(10), async {
        tokio::join!(cleanup_stale(fake.runtime.path(), &fake.settings), replace)
    })
    .await
    .unwrap();
    assert!(path.exists());
}

#[tokio::test]
async fn cleanup_does_not_stop_a_live_master_through_another_name() {
    let fake = Fake::new(&[]);
    let session = fake.connect(&fake.settings).await.unwrap();
    let alias = fake.runtime.path().join("cm-999999999-0badf00d");
    std::fs::hard_link(&fake.runtime_entries()[0], &alias).unwrap();
    cleanup_stale(fake.runtime.path(), &fake.settings).await;
    assert_eq!(fake.invocations().len(), 1);
    assert!(alias.exists());
    session.close().await;
}

#[test]
fn fake_ssh_is_executable() {
    let mode = std::fs::metadata(Path::new(FAKE_SSH))
        .unwrap()
        .permissions()
        .mode();
    assert_ne!(mode & 0o111, 0, "chmod +x {FAKE_SSH}");
}
