//! What `f d` shows what differs between two files or two directories with: `diff -r -u`, in
//! the background, here or on a host; the caller shows what it printed.

use std::ffi::{OsStr, OsString};
use std::path::{Path, PathBuf};
use std::process::{Output, Stdio};
use std::time::Duration;

use noc_process::Child;
use tokio::process::Command;

use crate::{ToolError, process};

/// How long `--version` may take.
const VERSION_TIMEOUT: Duration = Duration::from_secs(5);

/// The program that compares on a host, as its `PATH` finds it.
pub const DIFF: &str = "diff";

/// The names diff goes by.
pub const NAMES: &[&str] = &[DIFF];

/// What `diff` printed, and what it said went wrong where it went on.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Compared {
    /// Empty where the two are the same.
    pub output: Vec<u8>,
    /// The last line of stderr after partial output, such as a file it could not read.
    pub trouble: Option<String>,
}

/// The diff program of `[diff] program`, or [`DIFF`] on a host.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Diff {
    /// A name looked up in `PATH`, or a path.
    program: PathBuf,
}

impl Diff {
    pub fn new(program: PathBuf) -> Self {
        Self { program }
    }

    pub fn program(&self) -> &Path {
        &self.program
    }

    /// What diff says it is, such as `diff (GNU diffutils) 3.10`: the first line of
    /// `--version`. One that is not there is [`ToolError::is_not_found`].
    ///
    /// # Errors
    ///
    /// [`ToolError::Spawn`] if it cannot be started, [`ToolError::Failed`] if it exits
    /// unsuccessfully, as a `diff` without `--version` does, [`ToolError::Timeout`] if it takes
    /// more than 5 seconds, or [`ToolError::Io`] if reading its output fails.
    pub async fn version(&self) -> Result<String, ToolError> {
        let output = process::output(&self.program, ["--version"], VERSION_TIMEOUT).await?;
        let text = String::from_utf8_lossy(&output);
        Ok(text.lines().next().unwrap_or_default().trim().to_owned())
    }

    /// Compares `left` and `right` here, without a shell or input, as
    /// [`compare_by`](Self::compare_by) does.
    ///
    /// # Errors
    ///
    /// As [`compare_by`](Self::compare_by), [`ToolError::Spawn`] where diff cannot be started.
    pub async fn compare(&self, (left, right): (&Path, &Path)) -> Result<Compared, ToolError> {
        let here = |args: Vec<OsString>| std::future::ready(start(&self.program, &args));
        self.compare_by(here, (left.as_os_str(), right.as_os_str()))
            .await
    }

    /// Compares `left` and `right`, both files or both directories, with `diff -r -u`, which
    /// `run` starts with the arguments it is given, here or on a host, and returns what it
    /// printed, without colors: nothing where they are the same, as its status 0 says. It fails
    /// where nothing was printed and diff said otherwise. Dropping the future drops the child.
    ///
    /// # Errors
    ///
    /// What `run` fails with, [`ToolError::Failed`] with the last line of its stderr if diff
    /// failed without anything printed, or [`ToolError::Io`] if reading its output fails.
    pub async fn compare_by<E: From<ToolError>, F: Future<Output = Result<Child, E>>>(
        &self,
        run: impl Fn(Vec<OsString>) -> F,
        paths: (&OsStr, &OsStr),
    ) -> Result<Compared, E> {
        let output = run(diff_args(paths))
            .await?
            .wait_with_output()
            .await
            .map_err(ToolError::from)?;
        compared(&self.program, output).map_err(E::from)
    }
}

/// The arguments of `diff` for `left` and `right`: recursive, in the unified format.
fn diff_args((left, right): (&OsStr, &OsStr)) -> Vec<OsString> {
    ["-r", "-u", "--"]
        .map(OsString::from)
        .into_iter()
        .chain([left.into(), right.into()])
        .collect()
}

/// Starts `program` with `args`, without input, its stdout and stderr piped, killed when
/// dropped.
fn start(program: &Path, args: &[OsString]) -> Result<Child, ToolError> {
    noc_process::spawn(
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
    })
}

/// What `output` of `program` says: what it printed, and the last line of its stderr as trouble
/// where it printed something; else, where it failed, the failure.
fn compared(program: &Path, output: Output) -> Result<Compared, ToolError> {
    let stderr = process::last_line(&output.stderr);
    // Not by the status alone: a failure may come after some of the differences.
    if output.status.success() || !output.stdout.is_empty() {
        let trouble = (!output.stdout.is_empty() && !stderr.is_empty()).then_some(stderr);
        return Ok(Compared {
            output: output.stdout,
            trouble,
        });
    }
    Err(ToolError::Failed {
        program: program.to_path_buf(),
        status: output.status,
        stderr,
    })
}

#[cfg(test)]
mod tests {
    use std::io::Write as _;

    use super::*;

    /// Why a starter of `diff` could not start it, or what it did.
    #[derive(Debug, PartialEq)]
    enum Started {
        Gone,
        Tool,
    }

    impl From<ToolError> for Started {
        fn from(_: ToolError) -> Self {
            Self::Tool
        }
    }

    /// A program `name` in `dir` that runs `script` with the arguments it gets, written by a
    /// child: this process never has it open for writing, which a test in another thread could
    /// pass on to its child until that child's exec, and Linux runs no file open for writing
    /// (ETXTBSY).
    fn program(dir: &Path, name: &str, script: &str) -> PathBuf {
        let path = dir.join(name);
        let mut writer = std::process::Command::new("/bin/sh")
            .args(["-c", r#"cat > "$1" && chmod 755 "$1""#, "sh"])
            .arg(&path)
            .stdin(Stdio::piped())
            .spawn()
            .unwrap();
        let mut stdin = writer.stdin.take().unwrap();
        stdin
            .write_all(format!("#!/bin/sh\n{script}\n").as_bytes())
            .unwrap();
        drop(stdin);
        assert!(writer.wait().unwrap().success());
        path
    }

    /// What `diff`, here `fake` in its place, printed for `/a` and `/b`, as `compare_by` tells.
    async fn compared_by(fake: &Path) -> Result<Compared, ToolError> {
        let run = |args: Vec<OsString>| std::future::ready(start(fake, &args));
        Diff::new(fake.to_path_buf())
            .compare_by(run, (OsStr::new("/a"), OsStr::new("/b")))
            .await
    }

    #[test]
    fn diff_compares_trees_in_the_unified_format() {
        let paths = (OsStr::new("/a/-x"), OsStr::new("/b/y"));
        let args: Vec<String> = diff_args(paths)
            .iter()
            .map(|arg| arg.to_string_lossy().into_owned())
            .collect();
        assert_eq!(args, ["-r", "-u", "--", "/a/-x", "/b/y"]);
    }

    #[tokio::test]
    async fn the_same_print_nothing_and_what_differs_is_printed() {
        let dir = tempfile::tempdir().unwrap();
        let (a, b) = (dir.path().join("a"), dir.path().join("b"));
        std::fs::write(&a, "one\ntwo\n").unwrap();
        std::fs::write(&b, "one\nthree\n").unwrap();
        let diff = Diff::new(PathBuf::from(DIFF));
        let same = diff.compare((&a, &a)).await.unwrap();
        assert_eq!((same.output.as_slice(), same.trouble), (&b""[..], None));
        let differ = diff.compare((&a, &b)).await.unwrap();
        let text = String::from_utf8(differ.output).unwrap();
        assert!(text.contains("-two\n+three\n"), "{text}");
        assert_eq!(differ.trouble, None);
        // What diff says of a path it cannot reach, as diff says it.
        match diff.compare((&a, &dir.path().join("gone"))).await {
            Err(ToolError::Failed {
                program, stderr, ..
            }) => {
                assert_eq!(program, Path::new("diff"));
                assert!(stderr.contains("gone"), "{stderr}");
            }
            other => panic!("expected the failure of diff, got {other:?}"),
        }
    }

    #[tokio::test]
    async fn diff_runs_as_it_is_started_and_prints_for_the_caller_to_show() {
        let dir = tempfile::tempdir().unwrap();
        let fake = program(dir.path(), "diff", r#"printf '%s|' "$@"; exit 1"#);
        let compared = compared_by(&fake).await.unwrap();
        assert_eq!(compared.output, b"-r|-u|--|/a|/b|");
        // Why it could not be started is the starter's own.
        let gone = |_| std::future::ready(Err::<Child, _>(Started::Gone));
        let compared = Diff::new(PathBuf::from(DIFF))
            .compare_by(gone, (OsStr::new("/a"), OsStr::new("/b")))
            .await;
        assert_eq!(compared.unwrap_err(), Started::Gone);
    }

    #[tokio::test]
    async fn the_program_set_compares_here_and_says_what_it_is() {
        let dir = tempfile::tempdir().unwrap();
        let fake = program(
            dir.path(),
            "gdiff",
            r#"[ "$1" = --version ] && { echo 'diff (GNU diffutils) 3.10'; exit; }
printf '%s|' "$@"; exit 1"#,
        );
        let diff = Diff::new(fake);
        assert_eq!(diff.version().await.unwrap(), "diff (GNU diffutils) 3.10");
        let compared = diff
            .compare((Path::new("/a"), Path::new("/b")))
            .await
            .unwrap();
        assert_eq!(compared.output, b"-r|-u|--|/a|/b|");
        let missing = Diff::new(dir.path().join("none"));
        assert!(missing.version().await.unwrap_err().is_not_found());
        let error = missing
            .compare((Path::new("/a"), Path::new("/b")))
            .await
            .unwrap_err();
        assert!(error.is_not_found(), "{error:?}");
    }

    #[tokio::test]
    async fn a_failure_without_output_fails_and_one_after_it_is_trouble() {
        let dir = tempfile::tempdir().unwrap();
        let failed = program(dir.path(), "fails", "echo \"cannot reach $4\" >&2; exit 1");
        match compared_by(&failed).await.unwrap_err() {
            ToolError::Failed {
                program,
                status,
                stderr,
            } => {
                assert_eq!(program, failed, "named as it was set");
                assert_eq!(
                    (status.code(), stderr.as_str()),
                    (Some(1), "cannot reach /a")
                );
            }
            other => panic!("expected a failure, got {other:?}"),
        }
        let partly = program(
            dir.path(),
            "partly",
            "echo '-a'; echo 'denied: x' >&2; exit 2",
        );
        let compared = compared_by(&partly).await.unwrap();
        assert_eq!(compared.output, b"-a\n");
        assert_eq!(compared.trouble.as_deref(), Some("denied: x"));
        let quiet = program(dir.path(), "quiet", "echo '-a'; exit 1");
        assert_eq!(compared_by(&quiet).await.unwrap().trouble, None);
    }
}
