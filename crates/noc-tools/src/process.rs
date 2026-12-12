//! Running a helper program in the background and reading what it prints.

use std::ffi::OsStr;
use std::os::unix::fs::PermissionsExt as _;
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::time::Duration;

use tokio::process::Command;

use crate::ToolError;

/// Runs `program` with `args`, without a shell and without input, and returns what it printed
/// on stdout. A failure carries the last line of its stderr. Dropping the future, or `timeout`
/// passing, kills the program.
pub(crate) async fn output<I, S>(
    program: &Path,
    args: I,
    timeout: Duration,
) -> Result<Vec<u8>, ToolError>
where
    I: IntoIterator<Item = S>,
    S: AsRef<OsStr>,
{
    let child = noc_process::spawn(
        Command::new(program)
            .args(args)
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .kill_on_drop(true),
    )
    .map_err(|source| ToolError::Spawn {
        program: program.to_path_buf(),
        source,
    })?;
    let output = tokio::time::timeout(timeout, child.wait_with_output())
        .await
        .map_err(|_| ToolError::Timeout {
            program: program.to_path_buf(),
        })??;
    if !output.status.success() {
        return Err(ToolError::Failed {
            program: program.to_path_buf(),
            status: output.status,
            stderr: last_line(&output.stderr),
        });
    }
    Ok(output.stdout)
}

/// Runs `program` with `args`, without a shell, input, or output, in a process group of its
/// own, and waits up to `timeout` for it to exit; one still running then counts as started.
/// Neither the timeout nor dropping the future kills it: it may wait for a program it started,
/// which must outlive it and Noon Commander. Its output goes nowhere rather than to a pipe, which
/// such a program would inherit and find closed; its own process group keeps it from the
/// Ctrl+c of a command that has the terminal.
pub(crate) async fn detached<I, S>(
    program: &Path,
    args: I,
    timeout: Duration,
) -> Result<(), ToolError>
where
    I: IntoIterator<Item = S>,
    S: AsRef<OsStr>,
{
    let mut child = noc_process::spawn(
        Command::new(program)
            .args(args)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .process_group(0),
    )
    .map_err(|source| ToolError::Spawn {
        program: program.to_path_buf(),
        source,
    })?;
    let Ok(status) = tokio::time::timeout(timeout, child.wait()).await else {
        return Ok(());
    };
    let status = status?;
    if !status.success() {
        return Err(ToolError::Failed {
            program: program.to_path_buf(),
            status,
            stderr: String::new(),
        });
    }
    Ok(())
}

/// Where `program` is, as running it would find it: a name in the first directory of `PATH`
/// that has it as a file with an execute bit, a path with a `/` as it is; links are not
/// followed. `None` if there is none. Blocks.
pub fn locate(program: &Path) -> Option<PathBuf> {
    find(program, std::env::var_os("PATH").as_deref())
}

/// The program that a setting names: `configured`, unless it is empty; then the first of `names`
/// that [`locate`] finds, or else the first of them, which then fails to run as missing. Blocks
/// where it looks, for more than one name.
pub fn resolve(configured: &Path, names: &[&str]) -> PathBuf {
    resolve_in(configured, names, std::env::var_os("PATH").as_deref())
}

/// [`resolve`] in the directories of `path`, a value of `PATH`.
fn resolve_in(configured: &Path, names: &[&str], path: Option<&OsStr>) -> PathBuf {
    if !configured.as_os_str().is_empty() {
        return configured.to_path_buf();
    }
    let name = match names {
        [] => "",
        [only] => only,
        [first, ..] => names
            .iter()
            .find(|name| find(Path::new(name), path).is_some())
            .unwrap_or(first),
    };
    PathBuf::from(name)
}

/// [`locate`] in the directories of `path`, a value of `PATH`.
fn find(program: &Path, path: Option<&OsStr>) -> Option<PathBuf> {
    // shortcut: any execute bit counts, not whether this user may run it, as for completion;
    // check with access(2) if a program this user cannot run ever shadows one in `PATH`.
    let runs = |file: &Path| {
        std::fs::metadata(file)
            .is_ok_and(|metadata| metadata.is_file() && metadata.permissions().mode() & 0o111 != 0)
    };
    if program.as_os_str().as_encoded_bytes().contains(&b'/') {
        return runs(program).then(|| program.to_path_buf());
    }
    // shortcut: without `PATH`, finds nothing where exec would search the default path of the
    // system; upgrade if anyone runs Noon Commander without one.
    std::env::split_paths(path?)
        .map(|dir| dir.join(program))
        .find(|file| runs(file))
}

/// The last line with text, trimmed: usually why a program gave up.
pub(crate) fn last_line(bytes: &[u8]) -> String {
    String::from_utf8_lossy(bytes)
        .lines()
        .map(str::trim)
        .rfind(|line| !line.is_empty())
        .unwrap_or_default()
        .to_owned()
}

#[cfg(test)]
mod tests {
    use std::assert_matches;

    use super::*;

    const SECOND: Duration = Duration::from_secs(1);

    fn sh(script: &str) -> [&str; 2] {
        ["-c", script]
    }

    #[test]
    fn finds_the_first_program_in_path_that_runs() {
        let dir = tempfile::tempdir().unwrap();
        let make = |sub: &str, mode: u32| {
            let sub = dir.path().join(sub);
            std::fs::create_dir_all(&sub).unwrap();
            let file = sub.join("tool");
            std::fs::write(&file, "").unwrap();
            std::fs::set_permissions(&file, std::fs::Permissions::from_mode(mode)).unwrap();
            sub
        };
        let plain = make("plain", 0o644);
        let first = make("first", 0o755);
        let second = make("second", 0o700);
        let named_dir = dir.path().join("named");
        std::fs::create_dir_all(named_dir.join("tool")).unwrap();
        // A link to a program, as Homebrew's, is where it was found, not where it leads.
        let linked = dir.path().join("linked");
        std::fs::create_dir_all(&linked).unwrap();
        std::os::unix::fs::symlink(second.join("tool"), linked.join("tool")).unwrap();
        let path = std::env::join_paths([&named_dir, &plain, &linked, &first]).unwrap();
        assert_eq!(
            find(Path::new("tool"), Some(&path)),
            Some(linked.join("tool"))
        );
        let path = std::env::join_paths([&named_dir, &plain, &first, &second]).unwrap();
        let found = |program: &str| find(Path::new(program), Some(&path));
        assert_eq!(found("tool"), Some(first.join("tool")));
        assert_eq!(found("missing"), None);
        assert_eq!(find(Path::new("tool"), None), None);
        // A path with a `/` is not looked up in `PATH`.
        let at = second.join("tool");
        assert_eq!(found(at.to_str().unwrap()), Some(at));
        assert_eq!(found(plain.join("tool").to_str().unwrap()), None);
        assert_eq!(found(named_dir.join("tool").to_str().unwrap()), None);
    }

    #[test]
    fn an_empty_setting_takes_the_first_name_in_path() {
        let dir = tempfile::tempdir().unwrap();
        let fdfind = dir.path().join("fdfind");
        std::fs::write(&fdfind, "").unwrap();
        std::fs::set_permissions(&fdfind, std::fs::Permissions::from_mode(0o755)).unwrap();
        let path = dir.path().as_os_str();
        let names = ["fd", "fdfind"];
        let resolve =
            |configured: &str, names: &[&str]| resolve_in(Path::new(configured), names, Some(path));
        assert_eq!(resolve("", &names), Path::new("fdfind"));
        assert_eq!(resolve("", &["rg"]), Path::new("rg"), "the one name");
        assert_eq!(
            resolve("", &["fd", "fd-find"]),
            Path::new("fd"),
            "none there"
        );
        // A program that is set is taken as it is.
        assert_eq!(resolve("fd", &names), Path::new("fd"));
        assert_eq!(resolve("/opt/fd", &names), Path::new("/opt/fd"));
    }

    #[tokio::test]
    async fn returns_stdout_and_passes_arguments_as_they_are() {
        let out = output(
            Path::new("/bin/sh"),
            ["-c", r#"printf '%s|' "$@""#, "sh", "a b", "-x", "$HOME"],
            SECOND,
        )
        .await
        .unwrap();
        assert_eq!(out, b"a b|-x|$HOME|");
    }

    #[tokio::test]
    async fn gives_no_input() {
        let out = output(Path::new("/bin/sh"), sh("cat; echo done"), SECOND)
            .await
            .unwrap();
        assert_eq!(out, b"done\n");
    }

    #[tokio::test]
    async fn a_failure_carries_the_last_line_of_stderr() {
        let error = output(
            Path::new("/bin/sh"),
            sh("echo first >&2; echo 'last words  ' >&2; echo >&2; exit 3"),
            SECOND,
        )
        .await
        .unwrap_err();
        match error {
            ToolError::Failed { status, stderr, .. } => {
                assert_eq!(status.code(), Some(3));
                assert_eq!(stderr, "last words");
            }
            other => panic!("expected a failure, got {other:?}"),
        }
    }

    #[tokio::test]
    async fn a_missing_program_is_not_found() {
        let error = output(Path::new("/nonexistent/zoxide"), [""; 0], SECOND)
            .await
            .unwrap_err();
        assert!(error.is_not_found(), "{error:?}");
        let error = output(Path::new("noc-no-such-program"), [""; 0], SECOND)
            .await
            .unwrap_err();
        assert!(error.is_not_found(), "{error:?}");
    }

    #[tokio::test]
    async fn a_program_that_hangs_times_out() {
        let start = std::time::Instant::now();
        let error = output(
            Path::new("/bin/sh"),
            sh("exec sleep 30"),
            Duration::from_millis(200),
        )
        .await
        .unwrap_err();
        assert_matches!(&error, ToolError::Timeout { program } if program == Path::new("/bin/sh"));
        assert!(start.elapsed() < Duration::from_secs(10));
    }

    /// Ends the process whose number `file` holds.
    fn kill(file: &Path) {
        let pid = std::fs::read_to_string(file).unwrap();
        std::process::Command::new("kill")
            .arg(pid.trim())
            .status()
            .unwrap();
    }

    #[tokio::test]
    async fn detached_returns_when_the_program_exits_and_leaves_what_it_started() {
        let dir = tempfile::tempdir().unwrap();
        let pid = dir.path().join("pid");
        let script = r#"sleep 30 & echo $! > "$0""#;
        let start = std::time::Instant::now();
        detached(
            Path::new("/bin/sh"),
            ["-c", script, pid.to_str().unwrap()],
            Duration::from_secs(20),
        )
        .await
        .unwrap();
        assert!(
            start.elapsed() < Duration::from_secs(10),
            "no pipe waits for the program it started"
        );
        let alive = std::process::Command::new("kill")
            .args(["-0", std::fs::read_to_string(&pid).unwrap().trim()])
            .status()
            .unwrap();
        assert!(alive.success(), "what it started runs on");
        kill(&pid);
    }

    #[tokio::test]
    async fn detached_counts_a_program_still_running_as_started_and_leaves_it() {
        let dir = tempfile::tempdir().unwrap();
        let pid = dir.path().join("pid");
        let start = std::time::Instant::now();
        detached(
            Path::new("/bin/sh"),
            [
                "-c",
                r#"echo $$ > "$0"; exec sleep 30"#,
                pid.to_str().unwrap(),
            ],
            Duration::from_millis(200),
        )
        .await
        .unwrap();
        assert!(start.elapsed() < Duration::from_secs(10));
        let alive = std::process::Command::new("kill")
            .args(["-0", std::fs::read_to_string(&pid).unwrap().trim()])
            .status()
            .unwrap();
        assert!(alive.success(), "not killed");
        kill(&pid);
    }

    #[tokio::test]
    async fn detached_reports_a_failure_and_a_missing_program() {
        let error = detached(Path::new("/bin/sh"), sh("echo why >&2; exit 4"), SECOND)
            .await
            .unwrap_err();
        match error {
            ToolError::Failed { status, stderr, .. } => {
                assert_eq!(status.code(), Some(4));
                assert_eq!(stderr, "", "its output goes nowhere");
            }
            other => panic!("expected a failure, got {other:?}"),
        }
        let error = detached(Path::new("noc-no-such-program"), [""; 0], SECOND)
            .await
            .unwrap_err();
        assert!(error.is_not_found(), "{error:?}");
    }
}
