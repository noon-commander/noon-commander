//! End-to-end tests of the `noc` binary. ssh is the fake from
//! `crates/noc-ssh/tests/support/fake-ssh`, which serves SFTP with the local `sftp-server`.
//! Every test gets its own home and XDG directories.

#![expect(
    clippy::unwrap_used,
    reason = "the helpers, which `allow-unwrap-in-tests` leaves out"
)]

use std::fmt::Write as _;
use std::io::Write as _;
use std::path::{Path, PathBuf};
use std::process::{Command, Output, Stdio};
use std::time::Duration;

use noc_ssh::askpass::{AskpassEvent, AskpassServer};
use rustix::process::{Pid, Signal, kill_process};
use secrecy::SecretString;
use tokio::time::{sleep, timeout};

const BINARY: &str = env!("CARGO_BIN_EXE_noc");
const FAKE_SSH: &str = concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/../noc-ssh/tests/support/fake-ssh"
);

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
fn write_executable(path: &Path, script: &str) {
    let mut writer = Command::new("/bin/sh")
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

/// A home directory, XDG directories, a remote root, and a fake ssh.
struct Sandbox {
    dir: tempfile::TempDir,
    /// Short, so socket paths stay far below the `sun_path` limit.
    runtime: tempfile::TempDir,
}

impl Sandbox {
    fn new(fake_ssh_vars: &[(&str, &str)]) -> Self {
        let dir = tempfile::tempdir().unwrap();
        let runtime = tempfile::Builder::new()
            .prefix("st")
            .tempdir_in("/tmp")
            .unwrap();
        let sandbox = Self { dir, runtime };
        for sub in ["home/.ssh", "config/noc", "root"] {
            std::fs::create_dir_all(sandbox.path(sub)).unwrap();
        }
        let server = sftp_server().unwrap_or_else(|| PathBuf::from("/nonexistent/sftp-server"));
        let mut script = String::from("#!/bin/sh\n");
        let root = sandbox.path("root");
        let defaults = [
            ("FAKE_SSH_ROOT", root.to_str().unwrap()),
            ("FAKE_SSH_SFTP_SERVER", server.to_str().unwrap()),
        ];
        for (name, value) in defaults.iter().chain(fake_ssh_vars) {
            writeln!(script, "{name}={}; export {name}", quote(value)).unwrap();
        }
        writeln!(script, "exec {} \"$@\"", quote(FAKE_SSH)).unwrap();
        write_executable(&sandbox.path("ssh"), &script);
        sandbox.write_config("");
        sandbox
    }

    fn path(&self, relative: &str) -> PathBuf {
        self.dir.path().join(relative)
    }

    /// Writes `config.toml`: the fake ssh, an `ssh_config` in the sandbox, and `extra`.
    fn write_config(&self, extra: &str) {
        let config = format!(
            "[ssh]\nprogram = {}\nconfig_file = {}\n{extra}",
            quote(self.path("ssh").to_str().unwrap()),
            quote(self.path("ssh_config").to_str().unwrap()),
        );
        std::fs::write(self.path("config/noc/config.toml"), config).unwrap();
    }

    fn command(&self) -> Command {
        let mut command = Command::new(BINARY);
        command
            .env("HOME", self.path("home"))
            .env("XDG_CONFIG_HOME", self.path("config"))
            .env("XDG_STATE_HOME", self.path("state"))
            .env("XDG_CACHE_HOME", self.path("cache"))
            .env("XDG_DATA_HOME", self.path("data"))
            .env("XDG_RUNTIME_DIR", self.runtime.path())
            .env_remove("NOC_ASKPASS_SOCKET")
            .env_remove("NOC_ASKPASS_TOKEN")
            .stdin(Stdio::null());
        command
    }

    fn run(&self, args: &[&str]) -> Output {
        self.command().args(args).output().unwrap()
    }

    fn runtime_entries(&self) -> Vec<String> {
        let dir = self.runtime.path().join("noc");
        let Ok(entries) = std::fs::read_dir(dir) else {
            return Vec::new();
        };
        entries
            .map(|entry| entry.unwrap().file_name().to_string_lossy().into_owned())
            .collect()
    }
}

fn stdout(output: &Output) -> String {
    String::from_utf8_lossy(&output.stdout).into_owned()
}

fn stderr(output: &Output) -> String {
    String::from_utf8_lossy(&output.stderr).into_owned()
}

#[test]
fn version_is_the_name_and_the_version() {
    let sandbox = Sandbox::new(&[]);
    for flag in ["-V", "--version"] {
        let output = sandbox.run(&[flag]);
        assert!(output.status.success());
        assert_eq!(
            stdout(&output),
            format!("noc {}\n", env!("CARGO_PKG_VERSION"))
        );
    }
}

#[test]
fn hosts_and_ls_are_only_debug_commands() {
    let sandbox = Sandbox::new(&[]);
    for command in ["hosts", "ls"] {
        let output = sandbox.run(&[command]);
        assert_eq!(output.status.code(), Some(2), "{}", stderr(&output));
        assert!(
            stderr(&output).contains("unrecognized subcommand"),
            "{}",
            stderr(&output)
        );
    }
}

#[test]
fn debug_version_has_one_line_per_key() {
    let sandbox = Sandbox::new(&[]);
    let fake_zoxide = concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../noc-tools/tests/support/fake-zoxide"
    );
    let fake_rg = sandbox.path("rg");
    write_executable(
        &fake_rg,
        "#!/bin/sh\necho 'ripgrep 15.2.0-fake'\necho\necho 'features:+pcre2'\n",
    );
    let fake_fd = sandbox.path("fd");
    write_executable(&fake_fd, "#!/bin/sh\necho 'fd 10.5.0-fake'\n");
    // By a name that PATH, beside the editor, does not look for.
    let fake_diff = sandbox.path("gdiff");
    write_executable(
        &fake_diff,
        "#!/bin/sh\necho 'diff (GNU diffutils) 3.10-fake'\n",
    );
    let fake_editor = sandbox.path("edit");
    write_executable(&fake_editor, "#!/bin/sh\n");
    sandbox.write_config(&format!(
        "[ui]\nformats = \"iso\"\n[zoxide]\nprogram = {}\n[search]\nprogram = {}\nfd = {}\n\
         [diff]\nprogram = {}\n",
        quote(fake_zoxide),
        quote(fake_rg.to_str().unwrap()),
        quote(fake_fd.to_str().unwrap()),
        quote(fake_diff.to_str().unwrap()),
    ));
    let output = sandbox
        .command()
        .args(["debug", "version"])
        .env("VISUAL", "edit -w")
        .env("PATH", fake_editor.parent().unwrap())
        .output()
        .unwrap();
    assert!(output.status.success());
    let text = stdout(&output);
    let fields: Vec<(&str, &str)> = text
        .lines()
        .map(|line| {
            let (key, value) = line.split_once(' ').unwrap();
            (key, value.trim_start())
        })
        .collect();
    let keys: Vec<&str> = fields.iter().map(|&(key, _)| key).collect();
    assert_eq!(
        keys,
        [
            "name",
            "version",
            "commit",
            "dirty",
            "commit-time",
            "target",
            "profile",
            "os",
            "kernel",
            "arch",
            "terminal",
            "term",
            "multiplexer",
            "colors",
            "keyboard",
            "editor",
            "zoxide",
            "ripgrep",
            "fd",
            "language",
            "formats",
            "editor-path",
            "zoxide-path",
            "ripgrep-path",
            "fd-path",
            "diff",
            "diff-path",
        ],
        "{text}"
    );
    let value = |key: &str| fields.iter().find(|&&(k, _)| k == key).unwrap().1;
    assert_eq!(value("name"), "Noon Commander");
    assert_eq!(value("version"), env!("CARGO_PKG_VERSION"));
    // stdin is not a terminal, so the terminal is not asked.
    assert_eq!(value("keyboard"), "unchecked");
    assert_eq!(value("editor"), "edit -w");
    assert_eq!(value("zoxide"), "zoxide 0.9.8-fake");
    assert_eq!(value("ripgrep"), "ripgrep 15.2.0-fake", "its first line");
    assert_eq!(value("fd"), "fd 10.5.0-fake");
    assert_eq!(value("language"), "en-US", "the only one so far");
    assert_eq!(value("formats"), "iso");
    assert_eq!(
        value("editor-path"),
        fake_editor.to_str().unwrap(),
        "found in PATH"
    );
    assert_eq!(value("zoxide-path"), fake_zoxide);
    assert_eq!(value("ripgrep-path"), fake_rg.to_str().unwrap());
    assert_eq!(value("fd-path"), fake_fd.to_str().unwrap());
    assert_eq!(value("diff"), "diff (GNU diffutils) 3.10-fake");
    assert_eq!(value("diff-path"), fake_diff.to_str().unwrap());
}

#[test]
fn debug_version_says_which_programs_are_not_found() {
    let sandbox = Sandbox::new(&[]);
    sandbox.write_config(
        "[zoxide]\nprogram = '/nonexistent/zoxide'\n\
         [search]\nprogram = '/nonexistent/rg'\nfd = '/nonexistent/fd'\n",
    );
    let output = sandbox
        .command()
        .args(["debug", "version"])
        .env("PATH", sandbox.path("nothing"))
        .output()
        .unwrap();
    let text = stdout(&output);
    assert!(
        text.contains(
            "zoxide        not found\nripgrep       not found\nfd            not found\n"
        ),
        "{text}"
    );
    assert!(
        text.ends_with(
            "zoxide-path   not found\nripgrep-path  not found\nfd-path       not found\n\
             diff          not found\ndiff-path     not found\n"
        ),
        "{text}"
    );
}

#[test]
fn debug_version_finds_the_programs_that_the_settings_leave_empty() {
    let sandbox = Sandbox::new(&[]);
    let bin = sandbox.path("bin");
    std::fs::create_dir_all(&bin).unwrap();
    // As Debian names fd; and an editor where $VISUAL names none that PATH has.
    write_executable(&bin.join("fdfind"), "#!/bin/sh\necho 'fdfind 8.7.0'\n");
    write_executable(&bin.join("nano"), "#!/bin/sh\n");
    let output = sandbox
        .command()
        .args(["debug", "version"])
        .env("VISUAL", "code -w")
        .env_remove("EDITOR")
        .env("PATH", &bin)
        .output()
        .unwrap();
    let text = stdout(&output);
    let value = |key: &str| {
        text.lines()
            .find_map(|line| line.strip_prefix(key)?.strip_prefix(' '))
            .unwrap()
            .trim_start()
    };
    assert_eq!(value("editor"), "nano", "{text}");
    assert_eq!(value("editor-path"), bin.join("nano").to_str().unwrap());
    assert_eq!(value("fd"), "fdfind 8.7.0");
    assert_eq!(value("fd-path"), bin.join("fdfind").to_str().unwrap());
    assert_eq!(value("ripgrep-path"), "not found");
}

#[test]
fn the_tui_needs_a_terminal() {
    let sandbox = Sandbox::new(&[]);
    let output = sandbox.run(&[]);
    assert_eq!(output.status.code(), Some(1));
    assert!(
        stderr(&output).contains("the TUI needs a terminal"),
        "{}",
        stderr(&output)
    );
    assert!(
        output.stdout.is_empty(),
        "no escape codes without a terminal"
    );
    assert!(!sandbox.path("state/noc/logs").exists(), "nor a log");
}

#[test]
fn rejects_an_invalid_filter_of_the_log() {
    let sandbox = Sandbox::new(&[]);
    sandbox.write_config("[log]\nfilter = \"noc_ssh=loud\"\n");
    let output = sandbox.run(&[]);
    assert_eq!(output.status.code(), Some(1));
    assert!(
        stderr(&output).contains("invalid `log.filter`"),
        "{}",
        stderr(&output)
    );
}

#[test]
fn the_subcommands_write_no_log() {
    let sandbox = Sandbox::new(&[]);
    sandbox.write_config("[log]\nlevel = \"trace\"\n");
    std::fs::write(sandbox.path("ssh_config"), "Host web\n").unwrap();
    for args in [
        &["debug", "hosts"][..],
        &["debug", "ls"],
        &["config", "paths"],
    ] {
        let output = sandbox.run(args);
        assert!(output.status.success(), "{args:?}: {}", stderr(&output));
    }
    assert!(!sandbox.path("state/noc/logs").exists());
}

#[test]
fn rejects_an_invalid_language() {
    let sandbox = Sandbox::new(&[]);
    sandbox.write_config("[ui]\nlanguage = \"not a tag\"\n");
    let output = sandbox.run(&[]);
    assert_eq!(output.status.code(), Some(1));
    assert!(
        stderr(&output).contains("invalid `ui.language`"),
        "{}",
        stderr(&output)
    );
}

#[test]
fn rejects_an_unknown_theme() {
    let sandbox = Sandbox::new(&[]);
    sandbox.write_config("[ui]\ntheme = \"solarized\"\n");
    let output = sandbox.run(&[]);
    assert_eq!(output.status.code(), Some(1));
    assert!(
        stderr(&output).contains("invalid `ui.theme`")
            && stderr(&output).contains(
                "mc-classic, terminal, noon-dark, noon-light, catppuccin-mocha, catppuccin-latte"
            ),
        "{}",
        stderr(&output)
    );
}

#[test]
fn config_init_writes_the_defaults_once() {
    let sandbox = Sandbox::new(&[]);
    let file = sandbox.path("config/noc/config.toml");
    std::fs::remove_file(&file).unwrap();

    let output = sandbox.run(&["config", "init"]);
    assert!(output.status.success(), "{}", stderr(&output));
    assert_eq!(
        std::fs::read_to_string(&file).unwrap(),
        noc_config::DEFAULT_CONFIG
    );

    let output = sandbox.run(&["config", "init"]);
    assert_eq!(output.status.code(), Some(1));
    assert!(
        stderr(&output).contains("already exists"),
        "{}",
        stderr(&output)
    );
    assert!(sandbox.run(&["config", "init", "--force"]).status.success());
}

#[test]
fn config_init_writes_the_hosts_template_once() {
    let sandbox = Sandbox::new(&[]);
    std::fs::remove_file(sandbox.path("config/noc/config.toml")).unwrap();
    let hosts = sandbox.path("config/noc/hosts.toml");
    std::fs::write(&hosts, "# mine\n").unwrap();
    let output = sandbox.run(&["config", "init"]);
    assert!(output.status.success(), "{}", stderr(&output));
    assert_eq!(std::fs::read_to_string(&hosts).unwrap(), "# mine\n");

    std::fs::remove_file(&hosts).unwrap();
    assert!(sandbox.run(&["config", "init", "--force"]).status.success());
    assert_eq!(
        std::fs::read_to_string(&hosts).unwrap(),
        noc_config::DEFAULT_HOSTS
    );
}

#[test]
fn hosts_in_config_toml_point_to_hosts_toml() {
    let sandbox = Sandbox::new(&[]);
    sandbox.write_config("[hosts.nas]\nlabel = \"Storage\"\n");
    let output = sandbox.run(&["debug", "hosts"]);
    assert_eq!(output.status.code(), Some(1));
    assert!(
        stderr(&output).contains("hosts.toml"),
        "{}",
        stderr(&output)
    );
}

#[test]
fn config_paths_follow_xdg_variables() {
    let sandbox = Sandbox::new(&[]);
    let output = sandbox.run(&["config", "paths"]);
    assert!(output.status.success());
    let text = stdout(&output);
    assert!(text.contains(sandbox.path("config/noc/config.toml").to_str().unwrap()));
    assert!(text.contains(sandbox.path("config/noc/hosts.toml").to_str().unwrap()));
    assert!(text.contains(sandbox.path("data/noc/workspaces.toml").to_str().unwrap()));
    assert!(text.contains(sandbox.runtime.path().join("noc").to_str().unwrap()));
}

#[test]
fn rejects_an_invalid_config() {
    let sandbox = Sandbox::new(&[]);
    sandbox.write_config("unknown = 1\n");
    let output = sandbox.run(&["debug", "hosts"]);
    assert_eq!(output.status.code(), Some(1));
    assert!(
        stderr(&output).contains("invalid config"),
        "{}",
        stderr(&output)
    );

    // The keymap is vim's; `ui.keymap` is gone.
    sandbox.write_config("[ui]\nkeymap = \"vim\"\n");
    let output = sandbox.run(&["debug", "hosts"]);
    assert_eq!(output.status.code(), Some(1));
    assert!(stderr(&output).contains("keymap"), "{}", stderr(&output));

    sandbox.write_config("args = [\"-L\", \"8080:localhost:80\"]\n");
    let output = sandbox.run(&["debug", "hosts"]);
    assert_eq!(output.status.code(), Some(1));
    assert!(
        stderr(&output).contains("forwarding"),
        "{}",
        stderr(&output)
    );
}

#[test]
fn debug_hosts_lists_ssh_config_hosts() {
    let sandbox = Sandbox::new(&[("FAKE_SSH_PORT", "2222")]);
    std::fs::create_dir_all(sandbox.path("conf.d")).unwrap();
    std::fs::write(
        sandbox.path("ssh_config"),
        format!(
            "Host prod-web prod-web.example.com\n  User deploy\n\nHost github.com\n\n\
             Include {}/conf.d/*\n\nHost *\n  ServerAliveInterval 30\n",
            sandbox.dir.path().display()
        ),
    )
    .unwrap();
    std::fs::write(sandbox.path("conf.d/work"), "Host nas\n").unwrap();
    std::fs::write(
        sandbox.path("config/noc/hosts.toml"),
        "[nas]\ntype = \"sftp\"\nstart_dir = \"/volume1\"\n",
    )
    .unwrap();

    let output = sandbox.run(&["debug", "hosts"]);
    assert!(output.status.success(), "{}", stderr(&output));
    let lines: Vec<String> = stdout(&output)
        .lines()
        .map(|line| line.split_whitespace().collect::<Vec<_>>().join(" "))
        .collect();
    assert_eq!(
        lines,
        [
            "prod-web tester@prod-web.example:2222 (also prod-web.example.com)",
            "nas tester@nas.example:2222"
        ]
    );

    // Hosts are named by their alias alone.
    std::fs::write(
        sandbox.path("config/noc/hosts.toml"),
        "[nas]\ntype = \"sftp\"\nlabel = \"Storage\"\n",
    )
    .unwrap();
    let output = sandbox.run(&["debug", "hosts"]);
    assert_eq!(output.status.code(), Some(1));
    assert!(stderr(&output).contains("label"), "{}", stderr(&output));
}

#[test]
fn debug_hosts_runs_ssh_g_each_time_and_keeps_nothing() {
    let sandbox = Sandbox::new(&[("FAKE_SSH_PORT", "2222")]);
    let ssh_config = sandbox.path("home/.ssh/config");
    std::fs::write(&ssh_config, "Host web\n").unwrap();
    std::fs::write(
        sandbox.path("config/noc/config.toml"),
        format!(
            "[ssh]\nprogram = {}\nconfig_file = {}\n",
            quote(sandbox.path("ssh").to_str().unwrap()),
            quote(ssh_config.to_str().unwrap()),
        ),
    )
    .unwrap();
    let resolved = sandbox.run(&["debug", "hosts"]);
    assert!(resolved.status.success(), "{}", stderr(&resolved));
    assert_eq!(stdout(&resolved), "web  tester@web.example:2222\n");
    assert!(!sandbox.path("cache/noc").exists(), "nothing cached");

    // Without ssh, no address of an earlier run stands in.
    std::fs::remove_file(sandbox.path("ssh")).unwrap();
    let failed = sandbox.run(&["debug", "hosts"]);
    assert!(failed.status.success(), "{}", stderr(&failed));
    assert!(
        stdout(&failed).starts_with("web  error: "),
        "{}",
        stdout(&failed)
    );
}

#[test]
fn debug_ls_lists_the_virtual_root_and_local_directories() {
    let sandbox = Sandbox::new(&[]);
    std::fs::write(sandbox.path("ssh_config"), "Host web\nHost db\n").unwrap();
    let output = sandbox.run(&["debug", "ls"]);
    assert!(output.status.success(), "{}", stderr(&output));
    // The mount points of the volumes, which depend on the machine, the system volume first,
    // then the hosts.
    let text = stdout(&output);
    let lines: Vec<&str> = text.lines().collect();
    assert_eq!(lines.first(), Some(&"/"), "{text}");
    assert!(lines.ends_with(&["web:", "db:"]), "{text}");
    assert!(
        lines[..lines.len() - 2]
            .iter()
            .all(|line| line.starts_with('/')),
        "{text}"
    );

    std::fs::write(sandbox.path("root/notes.txt"), b"x").unwrap();
    std::fs::create_dir(sandbox.path("root/docs")).unwrap();
    let output = sandbox.run(&["debug", "ls", sandbox.path("root").to_str().unwrap()]);
    assert!(output.status.success(), "{}", stderr(&output));
    let text = stdout(&output);
    let names: Vec<&str> = text
        .lines()
        .map(|line| line.rsplit(' ').next().unwrap())
        .collect();
    assert_eq!(names, ["docs/", "notes.txt"]);

    // A name cannot drive the terminal.
    std::fs::write(sandbox.path("root/evil\x1b]0;x\x07"), b"x").unwrap();
    let output = sandbox.run(&["debug", "ls", sandbox.path("root").to_str().unwrap()]);
    let text = stdout(&output);
    assert!(text.contains("evil?]0;x?"), "{text:?}");
    assert!(!text.contains('\x1b'), "{text:?}");
}

#[test]
fn debug_ls_lists_a_remote_directory_over_sftp() {
    if sftp_server().is_none() {
        return;
    }
    let sandbox = Sandbox::new(&[]);
    std::fs::write(sandbox.path("root/hello.txt"), b"hello").unwrap();
    std::fs::create_dir(sandbox.path("root/www")).unwrap();
    std::fs::write(sandbox.path("root/www/index.html"), b"<html>").unwrap();

    let output = sandbox.run(&["debug", "ls", "web:"]);
    assert!(output.status.success(), "{}", stderr(&output));
    let text = stdout(&output);
    assert!(text.contains("www/"), "{text}");
    assert!(text.contains("hello.txt"), "{text}");

    let output = sandbox.run(&["debug", "ls", "web:www"]);
    assert!(output.status.success(), "{}", stderr(&output));
    assert!(
        stdout(&output).contains("index.html"),
        "{}",
        stdout(&output)
    );
    assert!(
        sandbox.runtime_entries().is_empty(),
        "leftover sockets: {:?}",
        sandbox.runtime_entries()
    );
}

/// Wait for SFTP startup so the master is ready and `debug ls` is handling Ctrl+c.
async fn blocked_debug_ls(sandbox: &Sandbox) -> tokio::process::Child {
    let log = sandbox.path("ssh.log");
    let mut child = tokio::process::Command::from(sandbox.command())
        .args(["debug", "ls", "web:"])
        .env("FAKE_SSH_LOG", &log)
        .env("FAKE_SSH_SFTP_HANG", "1")
        .stderr(Stdio::piped())
        .kill_on_drop(true)
        .spawn()
        .unwrap();
    timeout(Duration::from_secs(10), async {
        while !std::fs::read_to_string(&log)
            .unwrap_or_default()
            .contains("\n-s\n")
        {
            assert!(child.try_wait().unwrap().is_none());
            sleep(Duration::from_millis(10)).await;
        }
    })
    .await
    .unwrap();
    child
}

#[tokio::test]
async fn debug_ls_interrupt_cleans_up_even_when_the_exit_request_hangs() {
    let sandbox = Sandbox::new(&[("FAKE_SSH_EXIT", "hang")]);
    let child = blocked_debug_ls(&sandbox).await;
    let pid = Pid::from_raw(i32::try_from(child.id().unwrap()).unwrap()).unwrap();
    kill_process(pid, Signal::INT).unwrap();
    let output = timeout(Duration::from_secs(5), child.wait_with_output())
        .await
        .unwrap()
        .unwrap();
    assert_eq!(output.status.code(), Some(130), "{}", stderr(&output));
    let log = std::fs::read_to_string(sandbox.path("ssh.log")).unwrap();
    assert!(log.contains("\n-O\nexit\n"), "{log}");
    assert_eq!(sandbox.runtime_entries(), [] as [String; 0]);
}

#[tokio::test]
async fn the_fake_master_exits_when_debug_ls_is_killed() {
    let sandbox = Sandbox::new(&[("FAKE_SSH_UNLINK", "1")]);
    let mut child = blocked_debug_ls(&sandbox).await;
    let name = sandbox
        .runtime_entries()
        .into_iter()
        .find(|name| name.starts_with("cm-"))
        .unwrap();
    // An idle client must not keep the master from noticing its parent's exit.
    let path = sandbox.runtime.path().join("noc").join(&name);
    let _idle = tokio::net::UnixStream::connect(path).await.unwrap();
    child.kill().await.unwrap();
    timeout(Duration::from_secs(5), async {
        while sandbox.runtime_entries().contains(&name) {
            sleep(Duration::from_millis(20)).await;
        }
    })
    .await
    .unwrap();
}

#[test]
fn debug_ls_reports_connection_failures() {
    let sandbox = Sandbox::new(&[(
        "FAKE_SSH_FAIL",
        "deploy@web: Permission denied (publickey).",
    )]);
    let output = sandbox.run(&["debug", "ls", "web:"]);
    assert_eq!(output.status.code(), Some(1));
    let text = stderr(&output);
    assert!(text.contains("cannot connect to web"), "{text}");
    assert!(text.contains("Permission denied (publickey)"), "{text}");
    assert_eq!(sandbox.runtime_entries(), [] as [String; 0]);
}

#[test]
fn debug_ls_declines_prompts_without_a_terminal() {
    if std::fs::File::open("/dev/tty").is_ok() {
        eprintln!("note: running with a controlling terminal, skipping");
        return;
    }
    let sandbox = Sandbox::new(&[("FAKE_SSH_PASSWORD", "hunter2")]);
    let output = sandbox.run(&["debug", "ls", "web:"]);
    assert_eq!(output.status.code(), Some(1));
    assert!(
        stderr(&output).contains("Permission denied (password)"),
        "{}",
        stderr(&output)
    );
}

#[tokio::test]
async fn askpass_mode_relays_the_prompt_and_answer() {
    let runtime = tempfile::Builder::new()
        .prefix("st")
        .tempdir_in("/tmp")
        .unwrap();
    let (server, mut events) = AskpassServer::bind(runtime.path(), PathBuf::from(BINARY)).unwrap();
    let env = server.env("web");
    let child = tokio::process::Command::new(BINARY)
        .arg("deploy@web's password: ")
        .envs(env.vars())
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    let Some(AskpassEvent::Prompt(prompt)) = events.recv().await else {
        panic!("no prompt");
    };
    assert_eq!(prompt.context, "web");
    assert_eq!(prompt.message, "deploy@web's password: ");
    prompt.answer(SecretString::from("hunter2"));
    let output = child.wait_with_output().await.unwrap();
    assert!(output.status.success());
    assert_eq!(output.stdout, b"hunter2\n");

    let child = tokio::process::Command::new(BINARY)
        .arg("Password: ")
        .envs(env.vars())
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    let Some(AskpassEvent::Prompt(prompt)) = events.recv().await else {
        panic!("no prompt");
    };
    prompt.cancel();
    let output = child.wait_with_output().await.unwrap();
    assert_eq!(output.status.code(), Some(1));
    assert_eq!(output.stdout, b"");
}
