//! Assembly of ssh command lines.
//!
//! The order is fixed (AGENTS.md): program → forced options → `-F` and `ssh.args` → role
//! options → `--` → destination → remote command. ssh keeps the first value it sees for an option, so `-o`
//! values in user arguments cannot override forced options.

use std::ffi::{OsStr, OsString};
use std::os::unix::ffi::OsStrExt as _;
use std::path::{Path, PathBuf};
use std::process::Stdio;

use noc_vars::{Piece, Template};
use tokio::process::Command;

use crate::askpass::AskpassEnv;
use crate::error::SshError;
use crate::policy;

/// Settings shared by every ssh invocation.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SshSettings {
    /// The ssh binary: a name looked up in `PATH`, or a path.
    pub program: PathBuf,
    /// Passed as `-F`; replaces `~/.ssh/config` and `/etc/ssh/ssh_config`.
    pub config_file: Option<PathBuf>,
    /// Extra arguments for every invocation (`ssh.args`).
    pub args: Vec<String>,
    /// One `ControlMaster` connection per host instead of one connection per channel.
    pub multiplex: bool,
    /// The working directory of every ssh process; `None` keeps the one of this process. A
    /// long-lived master or channel holds its directory, whose volume then cannot be unmounted.
    pub work_dir: Option<PathBuf>,
}

impl Default for SshSettings {
    fn default() -> Self {
        Self {
            program: PathBuf::from("ssh"),
            config_file: None,
            args: Vec::new(),
            multiplex: true,
            work_dir: None,
        }
    }
}

/// A host to talk to: an ssh destination, normally an `ssh_config` alias. Per-host options
/// belong in `ssh_config`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Target {
    pub destination: String,
}

impl Target {
    pub fn new(destination: impl Into<String>) -> Self {
        Self {
            destination: destination.into(),
        }
    }

    /// Checks the destination and the user-supplied arguments of `settings`.
    ///
    /// # Errors
    ///
    /// [`SshError::InvalidDestination`] if the destination is empty or starts with `-`,
    /// [`SshError::Args`] if the policy refuses the arguments.
    pub fn validate(&self, settings: &SshSettings) -> Result<(), SshError> {
        if self.destination.is_empty() || self.destination.starts_with('-') {
            return Err(SshError::InvalidDestination(self.destination.clone()));
        }
        crate::args::validate(&settings.args)?;
        Ok(())
    }
}

/// What a session-related ssh process is started for.
#[derive(Debug, Clone, Copy)]
pub(crate) enum Role<'a> {
    /// `ssh -G`: print the effective configuration.
    Resolve,
    /// The `ControlMaster` connection.
    Master { control_path: &'a Path },
    /// An SFTP channel multiplexed over the master.
    MuxSftp { control_path: &'a Path },
    /// An SFTP channel with its own connection.
    DirectSftp,
    /// A command of the command line, with the terminal, over the master if there is one.
    Command {
        control_path: Option<&'a Path>,
        command: &'a OsStr,
    },
    /// A program without a terminal whose output Noon Commander reads, over the master if
    /// there is one (ADR 0028).
    Exec {
        control_path: Option<&'a Path>,
        command: &'a OsStr,
    },
}

pub(crate) fn arguments(settings: &SshSettings, target: &Target, role: Role<'_>) -> Vec<OsString> {
    let mut argv = Vec::new();
    for (key, value) in forced_options(role) {
        argv.push(OsString::from("-o"));
        argv.push(OsString::from(format!("{key}={value}")));
    }
    if let Some(file) = &settings.config_file {
        argv.push("-F".into());
        argv.push(file.into());
    }
    argv.extend(settings.args.iter().map(OsString::from));
    match role {
        Role::Resolve => argv.push("-G".into()),
        Role::Master { control_path } => {
            argv.extend(["-M", "-N", "-S"].map(OsString::from));
            argv.push(control_path.into());
            argv.extend(["-o", "ControlPersist=no"].map(OsString::from));
        }
        Role::MuxSftp { control_path } => {
            argv.push("-S".into());
            argv.push(control_path.into());
            argv.extend(["-T", "-s"].map(OsString::from));
        }
        Role::DirectSftp => argv.extend(["-T", "-s"].map(OsString::from)),
        Role::Command { control_path, .. } | Role::Exec { control_path, .. } => {
            if let Some(control_path) = control_path {
                argv.push("-S".into());
                argv.push(control_path.into());
            }
        }
    }
    argv.push("--".into());
    argv.push((&target.destination).into());
    match role {
        Role::MuxSftp { .. } | Role::DirectSftp => argv.push("sftp".into()),
        Role::Command { command, .. } | Role::Exec { command, .. } => argv.push(command.into()),
        Role::Resolve | Role::Master { .. } => {}
    }
    argv
}

fn forced_options(role: Role<'_>) -> Vec<(&'static str, &'static str)> {
    let groups: &[&[(&'static str, &'static str)]] = match role {
        Role::Resolve => return Vec::new(),
        Role::Master { .. } => &[policy::MASTER_OPTIONS, policy::PROCESS_OPTIONS],
        Role::MuxSftp { .. } => &[
            policy::SFTP_CHANNEL_OPTIONS,
            policy::PROCESS_OPTIONS,
            policy::MUX_CHANNEL_OPTIONS,
        ],
        Role::DirectSftp => &[policy::SFTP_CHANNEL_OPTIONS, policy::PROCESS_OPTIONS],
        Role::Command { .. } => &[policy::COMMAND_OPTIONS, policy::PROCESS_OPTIONS],
        Role::Exec {
            control_path: Some(_),
            ..
        } => &[
            policy::EXEC_OPTIONS,
            policy::PROCESS_OPTIONS,
            policy::MUX_CHANNEL_OPTIONS,
        ],
        Role::Exec {
            control_path: None, ..
        } => &[policy::EXEC_OPTIONS, policy::PROCESS_OPTIONS],
    };
    let mut options: Vec<(&'static str, &'static str)> = Vec::new();
    // Every role that may connect to a host, over a master too, which ssh may bypass, never
    // forwards (ADR 0062).
    for &(key, value) in groups
        .iter()
        .copied()
        .flatten()
        .chain(policy::SESSION_OPTIONS)
    {
        // ssh keeps the first value of an option, so a repeated key would be dead weight.
        if !options
            .iter()
            .any(|(existing, _)| existing.eq_ignore_ascii_case(key))
        {
            options.push((key, value));
        }
    }
    options
}

/// Command for a master, an SFTP channel, a program without a terminal, or `ssh -G`.
pub(crate) fn session_command(
    settings: &SshSettings,
    target: &Target,
    role: Role<'_>,
    askpass: Option<&AskpassEnv>,
) -> Command {
    let mut command = base_command(settings);
    command.args(arguments(settings, target, role));
    match role {
        Role::Resolve | Role::Exec { .. } => {
            command.stdout(Stdio::piped());
        }
        Role::Master { .. } | Role::Command { .. } => {}
        Role::MuxSftp { .. } | Role::DirectSftp => {
            command.stdin(Stdio::piped()).stdout(Stdio::piped());
        }
    }
    if let Some(askpass) = askpass {
        askpass.apply(&mut command);
    }
    command
}

/// `ssh` running a command of the command line: unlike every other ssh child it keeps this
/// process's terminal, which the caller hands over, since the command needs it; ssh asks there
/// too, if it has to (ADR 0019).
pub(crate) fn command_command(
    settings: &SshSettings,
    target: &Target,
    control_path: Option<&Path>,
    remote: &OsStr,
) -> Command {
    let mut command = Command::new(&settings.program);
    let role = Role::Command {
        control_path,
        command: remote,
    };
    command
        .args(arguments(settings, target, role))
        .kill_on_drop(true);
    if let Some(dir) = &settings.work_dir {
        command.current_dir(dir);
    }
    command
}

/// What the host's shell runs for `command` in `dir`: a `cd` to the directory quoted for a
/// POSIX shell, unless it is empty, the home directory where ssh starts; then, on a line of its
/// own, so that a failed `cd` runs none of it, `exec` and the words of `run` and the command as
/// typed, as one more word (ADR 0054). Text in the words, and the command, is quoted, and each
/// variable is left to the host's shell as `"$NAME"`, which fish reads too.
pub(crate) fn remote_command(dir: &[u8], run: &[Template], command: &str) -> OsString {
    let mut text = change_dir(dir);
    text.extend_from_slice(b"exec");
    for word in run {
        text.push(b' ');
        push_word(&mut text, word);
    }
    text.push(b' ');
    push_quoted(&mut text, command.as_bytes());
    OsStr::from_bytes(&text).to_owned()
}

/// Appends `word` for a POSIX shell to expand its variables, and nothing else, in.
fn push_word(text: &mut Vec<u8>, word: &Template) {
    if word.pieces().is_empty() {
        text.extend_from_slice(b"''");
    }
    for piece in word.pieces() {
        match piece {
            Piece::Text(part) => push_quoted(text, part.as_bytes()),
            Piece::Var(name) => {
                text.extend_from_slice(b"\"$");
                text.extend_from_slice(name.as_bytes());
                text.push(b'"');
            }
        }
    }
}

/// What starts the line that the remote command of a program prints first, before its random
/// marker.
pub(crate) const MARKER_PREFIX: &[u8] = b"noc-";

/// What the host's shell runs for `program` with `args` in `dir`: a line that prints
/// [`MARKER_PREFIX`] and `marker`, as two words, so that a host that echoes the command prints
/// no such line; then the `cd` of [`remote_command`], then `exec` and every word quoted, so that
/// the shell reads nothing in them as syntax (ADR 0028, ADR 0178).
pub(crate) fn exec_command(dir: &[u8], marker: &str, program: &str, args: &[OsString]) -> OsString {
    let mut text = b"printf ".to_vec();
    push_quoted(&mut text, br"%s%s\n");
    text.push(b' ');
    push_quoted(&mut text, MARKER_PREFIX);
    text.push(b' ');
    push_quoted(&mut text, marker.as_bytes());
    text.push(b'\n');
    text.extend(change_dir(dir));
    text.extend_from_slice(b"exec ");
    push_quoted(&mut text, program.as_bytes());
    for arg in args {
        text.push(b' ');
        push_quoted(&mut text, arg.as_bytes());
    }
    OsStr::from_bytes(&text).to_owned()
}

fn change_dir(dir: &[u8]) -> Vec<u8> {
    let mut text = Vec::new();
    if !dir.is_empty() {
        text.extend_from_slice(b"cd -- ");
        push_quoted(&mut text, dir);
        text.extend_from_slice(b" || exit\n");
    }
    text
}

/// Appends `word` in single quotes, inside which a POSIX shell takes only `'` as special, and
/// fish also `\` before `\` or `'`. Each of the two goes outside the quotes, after a `\`,
/// which both read as the character itself: `'it'\''s'`, `'a'\\'b'`.
fn push_quoted(text: &mut Vec<u8>, word: &[u8]) {
    text.push(b'\'');
    for &byte in word {
        match byte {
            b'\'' => text.extend_from_slice(b"'\\''"),
            b'\\' => text.extend_from_slice(b"'\\\\'"),
            _ => text.push(byte),
        }
    }
    text.push(b'\'');
}

/// `ssh -V`.
pub(crate) fn version_command(settings: &SshSettings) -> Command {
    let mut command = base_command(settings);
    command.arg("-V").stdout(Stdio::piped());
    command
}

/// `ssh -O <operation>` for a control socket. `-F /dev/null` keeps ssh from evaluating any
/// config, and so from running `Match exec`, for a command that only talks to the socket.
pub(crate) fn control_command(
    settings: &SshSettings,
    control_path: &Path,
    operation: &str,
) -> Command {
    let mut command = base_command(settings);
    command
        .args(["-F", "/dev/null", "-S"])
        .arg(control_path)
        .args(["-O", operation, "--", "noc"]);
    command
}

fn base_command(settings: &SshSettings) -> Command {
    let mut command = Command::new(&settings.program);
    command
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::piped())
        .kill_on_drop(true);
    if let Some(dir) = &settings.work_dir {
        command.current_dir(dir);
    }
    detach_from_terminal(&mut command);
    command
}

/// Starts the child in a new session without a controlling terminal, so ssh can neither read
/// from nor draw on the TUI's terminal; prompts go through the askpass bridge (ADR 0003).
#[expect(
    unsafe_code,
    reason = "setsid in `pre_exec`, an exception to the ban on unsafe (ADR 0003)"
)]
fn detach_from_terminal(command: &mut Command) {
    // SAFETY: the hook runs in the forked child before `exec` and only calls setsid(2), which
    // is async-signal-safe; converting its error code does not allocate.
    unsafe {
        command.pre_exec(|| {
            rustix::process::setsid()
                .map(drop)
                .map_err(std::io::Error::from)
        });
    }
}

#[cfg(test)]
mod tests {
    use std::assert_matches;

    use super::*;

    fn strings(argv: &[OsString]) -> Vec<String> {
        argv.iter()
            .map(|arg| arg.to_string_lossy().into_owned())
            .collect()
    }

    fn options(options: &[(&str, &str)]) -> Vec<String> {
        options
            .iter()
            .flat_map(|(key, value)| ["-o".to_owned(), format!("{key}={value}")])
            .collect()
    }

    fn settings() -> SshSettings {
        SshSettings {
            config_file: Some(PathBuf::from("/cfg")),
            args: vec!["-v".to_owned()],
            ..SshSettings::default()
        }
    }

    fn target() -> Target {
        Target::new("web")
    }

    fn tail(rest: &[&str]) -> Vec<String> {
        ["-F", "/cfg", "-v"]
            .iter()
            .chain(rest)
            .map(|arg| (*arg).to_owned())
            .collect()
    }

    #[test]
    fn resolve_has_no_forced_options() {
        let argv = strings(&arguments(&settings(), &target(), Role::Resolve));
        assert_eq!(argv, tail(&["-G", "--", "web"]));
    }

    #[test]
    fn master_starts_with_forced_options() {
        let path = Path::new("/run/1/abcd");
        let argv = strings(&arguments(
            &settings(),
            &target(),
            Role::Master { control_path: path },
        ));
        let mut expected = options(policy::MASTER_OPTIONS);
        expected.extend(options(policy::PROCESS_OPTIONS));
        expected.extend(options(policy::SESSION_OPTIONS));
        expected.extend(tail(&[
            "-M",
            "-N",
            "-S",
            "/run/1/abcd",
            "-o",
            "ControlPersist=no",
            "--",
            "web",
        ]));
        assert_eq!(argv, expected);
    }

    #[test]
    fn mux_channel_uses_sftp_options_and_never_forwards_on_fallback() {
        let path = Path::new("/run/1/abcd");
        let argv = strings(&arguments(
            &settings(),
            &target(),
            Role::MuxSftp { control_path: path },
        ));
        let mut expected = options(policy::SFTP_CHANNEL_OPTIONS);
        expected.extend(options(policy::PROCESS_OPTIONS));
        expected.extend(options(policy::MUX_CHANNEL_OPTIONS));
        // What SESSION_OPTIONS adds for the direct connection ssh makes once the master is gone.
        expected.extend(options(&[
            ("Tunnel", "no"),
            ("GSSAPIDelegateCredentials", "no"),
        ]));
        expected.extend(tail(&[
            "-S",
            "/run/1/abcd",
            "-T",
            "-s",
            "--",
            "web",
            "sftp",
        ]));
        assert_eq!(argv, expected);
    }

    #[test]
    fn direct_channel_adds_session_options_once() {
        let argv = strings(&arguments(&settings(), &target(), Role::DirectSftp));
        let forced: Vec<_> = argv
            .chunks(2)
            .take_while(|pair| pair[0] == "-o")
            .map(|pair| pair[1].split('=').next().unwrap_or_default().to_owned())
            .collect();
        let mut unique = forced.clone();
        unique.sort();
        unique.dedup();
        assert_eq!(
            forced.len(),
            unique.len(),
            "duplicate forced options: {forced:?}"
        );
        for (key, _) in policy::SESSION_OPTIONS {
            assert!(forced.iter().any(|forced| forced == key), "{key} missing");
        }
        assert!(argv.ends_with(&tail(&["-T", "-s", "--", "web", "sftp"])));
    }

    #[test]
    fn a_command_keeps_its_text_after_the_destination() {
        let path = Path::new("/run/1/abcd");
        let remote = OsStr::new("ls -l");
        let argv = strings(&arguments(
            &settings(),
            &target(),
            Role::Command {
                control_path: Some(path),
                command: remote,
            },
        ));
        let mut expected = options(policy::COMMAND_OPTIONS);
        expected.extend(options(policy::PROCESS_OPTIONS));
        expected.extend(options(policy::SESSION_OPTIONS));
        expected.extend(tail(&["-S", "/run/1/abcd", "--", "web", "ls -l"]));
        assert_eq!(argv, expected);
        let direct = strings(&arguments(
            &settings(),
            &target(),
            Role::Command {
                control_path: None,
                command: remote,
            },
        ));
        assert!(direct.ends_with(&tail(&["--", "web", "ls -l"])));
        assert!(!direct.iter().any(|arg| arg == "-S"));
    }

    fn words(texts: &[&str]) -> Vec<Template> {
        texts
            .iter()
            .map(|text| Template::parse(text).unwrap())
            .collect()
    }

    #[test]
    fn the_remote_command_changes_to_the_quoted_directory_first() {
        let run = words(&["$SHELL", "-i", "-c"]);
        assert_eq!(
            remote_command(b"/srv/it's here", &run, "make\nls"),
            OsStr::new("cd -- '/srv/it'\\''s here' || exit\nexec \"$SHELL\" '-i' '-c' 'make\nls'")
        );
        assert_eq!(
            remote_command(b"", &run, "uptime"),
            OsStr::new("exec \"$SHELL\" '-i' '-c' 'uptime'")
        );
        assert_eq!(
            remote_command(b"caf\xe9", &run, "ls").as_bytes(),
            b"cd -- 'caf\xe9' || exit\nexec \"$SHELL\" '-i' '-c' 'ls'"
        );
    }

    #[test]
    fn the_host_expands_the_variables_of_run_and_nothing_else() {
        let run = words(&["${HOME}/bin/my shell", "-$$c", "a${B}c", "*", ""]);
        assert_eq!(
            remote_command(b"", &run, "echo 'it''s' $HOME"),
            OsStr::new(
                "exec \"$HOME\"'/bin/my shell' '-$c' 'a'\"$B\"'c' '*' '' \
                 'echo '\\''it'\\'''\\''s'\\'' $HOME'"
            )
        );
    }

    #[test]
    fn a_program_without_a_terminal_over_the_master_never_prompts() {
        let path = Path::new("/run/1/abcd");
        let remote = OsStr::new("exec 'rg'");
        let argv = strings(&arguments(
            &settings(),
            &target(),
            Role::Exec {
                control_path: Some(path),
                command: remote,
            },
        ));
        let mut expected = options(policy::EXEC_OPTIONS);
        expected.extend(options(policy::PROCESS_OPTIONS));
        expected.extend(options(policy::MUX_CHANNEL_OPTIONS));
        expected.extend(options(policy::SESSION_OPTIONS));
        expected.extend(tail(&["-S", "/run/1/abcd", "--", "web", "exec 'rg'"]));
        assert_eq!(argv, expected);
    }

    #[test]
    fn a_program_without_a_terminal_and_a_master_connects_on_its_own() {
        let remote = OsStr::new("exec 'rg'");
        let argv = strings(&arguments(
            &settings(),
            &target(),
            Role::Exec {
                control_path: None,
                command: remote,
            },
        ));
        let mut expected = options(policy::EXEC_OPTIONS);
        expected.extend(options(policy::PROCESS_OPTIONS));
        expected.extend(options(policy::SESSION_OPTIONS));
        expected.extend(tail(&["--", "web", "exec 'rg'"]));
        assert_eq!(argv, expected);
    }

    #[test]
    fn the_program_and_its_arguments_are_quoted_word_by_word() {
        let args = [
            OsString::from("a b"),
            OsString::from("$HOME"),
            OsString::from("*"),
            OsString::from("x\ny"),
            OsString::from("-x"),
            OsString::new(),
            OsString::from("it's"),
            OsStr::from_bytes(b"caf\xe9").to_owned(),
            // fish takes `\\` and `\'` inside single quotes for `\` and `'`.
            OsString::from(r"a\\b\'c\"),
        ];
        assert_eq!(
            exec_command(b"/srv/it's here", "0f1e", "rg", &args).as_bytes(),
            b"printf '%s%s'\\\\'n' 'noc-' '0f1e'\n\
              cd -- '/srv/it'\\''s here' || exit\n\
              exec 'rg' 'a b' '$HOME' '*' 'x\ny' '-x' '' 'it'\\''s' 'caf\xe9' \
              'a'\\\\''\\\\'b'\\\\''\\''c'\\\\''"
        );
        assert_eq!(
            exec_command(b"", "0f1e", "rg", &[]),
            OsStr::new("printf '%s%s'\\\\'n' 'noc-' '0f1e'\nexec 'rg'")
        );
    }

    #[test]
    fn destinations_starting_with_a_dash_are_rejected() {
        let settings = SshSettings::default();
        assert_matches!(
            Target::new("-oProxyCommand=x").validate(&settings),
            Err(SshError::InvalidDestination(_))
        );
        assert_matches!(
            Target::new("").validate(&settings),
            Err(SshError::InvalidDestination(_))
        );
        assert!(Target::new("web").validate(&settings).is_ok());
    }

    #[test]
    fn ssh_runs_in_the_work_dir_if_there_is_one() {
        let path = Path::new("/run/1/abcd");
        let inherited = control_command(&SshSettings::default(), path, "exit");
        assert_eq!(inherited.as_std().get_current_dir(), None);

        let settings = SshSettings {
            work_dir: Some(PathBuf::from("/home/me")),
            ..settings()
        };
        let commands = [
            session_command(&settings, &target(), Role::Resolve, None),
            session_command(&settings, &target(), Role::DirectSftp, None),
            control_command(&settings, path, "exit"),
            version_command(&settings),
        ];
        for command in commands {
            assert_eq!(
                command.as_std().get_current_dir(),
                Some(Path::new("/home/me"))
            );
        }
    }
}
