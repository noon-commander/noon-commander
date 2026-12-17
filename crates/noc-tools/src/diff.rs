//! Compare a pair of files with `diff -u`, in the background, here or on a host.

use std::ffi::{OsStr, OsString};
use std::path::{Component, Path, PathBuf};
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
    /// SSH can exit with 255 after a partial write. Its caller must discard that pair.
    pub status: std::process::ExitStatus,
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
    /// As [`compare_by`](Self::compare_by), [`ToolError::Spawn`] where diff cannot be started,
    /// [`ToolError::Io`] where the directory it runs in is gone.
    pub async fn compare(&self, (left, right): (&Path, &Path)) -> Result<Compared, ToolError> {
        let here = |dir: PathBuf, args: Vec<OsString>| async move {
            let started = start(&self.program, &dir, &args);
            // A directory gone fails to start it as a program not installed does.
            if started.as_ref().is_err_and(ToolError::is_not_found) && !dir.as_os_str().is_empty() {
                tokio::fs::metadata(&dir).await?;
            }
            started
        };
        self.compare_by(here, (left.as_os_str(), right.as_os_str()))
            .await
    }

    /// Compares the files `left` and `right` with `diff -u`, which
    /// `run` starts with the arguments it is given in the directory it is given, here or on a
    /// host, and returns what it printed, without colors: nothing where they are the same, as
    /// its status 0 says. It runs in the deepest directory that holds both, so that what it
    /// prints names them from there ([`from_shared`]). It fails where nothing was printed and
    /// diff said otherwise. Dropping the future drops the child.
    ///
    /// # Errors
    ///
    /// What `run` fails with, [`ToolError::Failed`] with the last line of its stderr if diff
    /// failed without anything printed, or [`ToolError::Io`] if reading its output fails.
    pub async fn compare_by<E: From<ToolError>, F: Future<Output = Result<Child, E>>>(
        &self,
        run: impl Fn(PathBuf, Vec<OsString>) -> F,
        paths: (&OsStr, &OsStr),
    ) -> Result<Compared, E> {
        let (dir, [left, right]) = from_shared(paths);
        let output = run(dir, diff_args((left.as_os_str(), right.as_os_str())))
            .await?
            .wait_with_output()
            .await
            .map_err(ToolError::from)?;
        compared(&self.program, output).map_err(E::from)
    }
}

/// Only the caller walks directories: a symlink in a tree is never a file argument.
fn diff_args((left, right): (&OsStr, &OsStr)) -> Vec<OsString> {
    ["-u", "--"]
        .map(OsString::from)
        .into_iter()
        .chain([left.into(), right.into()])
        .collect()
}

/// Where `diff` runs for `left` and `right`, and their paths from there: the deepest directory
/// that holds both, such as `/p` for `/p/v1/src` and `/p/v2/src`, which leaves each a name of
/// its own, even where one holds the other. Where that is `/`, or they share nothing, the empty
/// path, which runs it where it would run anyway, and the paths as they are. Splits only between
/// components, so the paths lead where they did.
pub fn from_shared((left, right): (&OsStr, &OsStr)) -> (PathBuf, [PathBuf; 2]) {
    let (left, right) = (Path::new(left), Path::new(right));
    let [ones, twos] = [left, right].map(|path| path.components().collect::<Vec<_>>());
    let most = ones.len().min(twos.len()).saturating_sub(1);
    let shared = ones
        .iter()
        .zip(&twos)
        .take(most)
        .take_while(|(one, two)| one == two)
        .count();
    let dir: PathBuf = ones[..shared].iter().collect();
    let (dir, paths) = if dir.file_name().is_some() {
        let from_dir = |parts: &[Component<'_>]| parts[shared..].iter().collect();
        (dir, [from_dir(&ones), from_dir(&twos)])
    } else {
        (PathBuf::new(), [left, right].map(Path::to_path_buf))
    };
    // Even after `--`, a lone dash means stdin rather than the file of that name.
    let paths = paths.map(|path| {
        if path.as_os_str() == "-" {
            PathBuf::from("./-")
        } else {
            path
        }
    });
    (dir, paths)
}

/// Starts `program` with `args` in `dir`, unless it is empty, without input, its stdout and
/// stderr piped, killed when dropped.
fn start(program: &Path, dir: &Path, args: &[OsString]) -> Result<Child, ToolError> {
    let mut command = Command::new(program);
    if !dir.as_os_str().is_empty() {
        command.current_dir(dir);
    }
    noc_process::spawn(
        command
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
            status: output.status,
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
        let run = |dir: PathBuf, args: Vec<OsString>| std::future::ready(start(fake, &dir, &args));
        Diff::new(fake.to_path_buf())
            .compare_by(run, (OsStr::new("/a"), OsStr::new("/b")))
            .await
    }

    #[test]
    fn diff_compares_only_the_given_files_in_the_unified_format() {
        let paths = (OsStr::new("/a/-x"), OsStr::new("/b/y"));
        let args: Vec<String> = diff_args(paths)
            .iter()
            .map(|arg| arg.to_string_lossy().into_owned())
            .collect();
        assert_eq!(args, ["-u", "--", "/a/-x", "/b/y"]);
    }

    #[test]
    fn diff_runs_where_both_are_and_names_them_from_there() {
        let split = |left: &str, right: &str| {
            let (dir, [left, right]) = from_shared((OsStr::new(left), OsStr::new(right)));
            let text = |path: PathBuf| path.into_os_string().into_string().unwrap();
            (text(dir), text(left), text(right))
        };
        let owned = |(dir, left, right): (&str, &str, &str)| {
            (dir.to_owned(), left.to_owned(), right.to_owned())
        };
        let cases = [
            (("/p/v1/src", "/p/v2/src"), ("/p", "v1/src", "v2/src")),
            (("/p/a", "/p/-b"), ("/p", "a", "-b")),
            (("/p/-", "/p/b"), ("/p", "./-", "b")),
            (("/p/a", "/p/a"), ("/p", "a", "a")),
            (("/p/q", "/p/q/r"), ("/p", "q", "q/r")),
            (("/p//a/", "/p/./b"), ("/p", "a", "b")),
            // On a host, from its home directory.
            (("a/x", "a/y"), ("a", "x", "y")),
            // Nothing shorter than the paths themselves.
            (("/a", "/b"), ("", "/a", "/b")),
            (("/p", "/p/a"), ("", "/p", "/p/a")),
            (("x", "y"), ("", "x", "y")),
            (("/p/x", "p/y"), ("", "/p/x", "p/y")),
            (("/p/../x", "/p/../y"), ("", "/p/../x", "/p/../y")),
        ];
        for ((left, right), expected) in cases {
            assert_eq!(split(left, right), owned(expected), "{left} {right}");
        }
    }

    #[tokio::test]
    async fn the_same_print_nothing_and_what_differs_is_printed() {
        let dir = tempfile::tempdir().unwrap();
        let (a, b) = (dir.path().join("a"), dir.path().join("b"));
        std::fs::write(&a, "one\ntwo\n").unwrap();
        std::fs::write(&b, "one\nthree\n").unwrap();
        let diff = Diff::new(PathBuf::from(DIFF));
        let same = diff.compare((&a, &a)).await.unwrap();
        assert_eq!(same.output, b"");
        assert_eq!(same.trouble, None);
        let differ = diff.compare((&a, &b)).await.unwrap();
        let text = String::from_utf8(differ.output).unwrap();
        assert!(text.contains("-two\n+three\n"), "{text}");
        assert!(
            text.starts_with("--- a\t") && text.contains("\n+++ b\t"),
            "{text}"
        );
        assert_eq!(differ.trouble, None);
        let dash = dir.path().join("-");
        std::fs::copy(&a, &dash).unwrap();
        assert_eq!(diff.compare((&dash, &a)).await.unwrap(), same);
        // Where diff would run is gone, not diff.
        let gone = dir.path().join("gone");
        match diff.compare((&gone.join("a"), &gone.join("b"))).await {
            Err(ToolError::Io(error)) => assert_eq!(error.kind(), std::io::ErrorKind::NotFound),
            other => panic!("expected the directory gone, got {other:?}"),
        }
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
        assert_eq!(compared.output, b"-u|--|/a|/b|");
        // Why it could not be started is the starter's own.
        let gone = |_, _| std::future::ready(Err::<Child, _>(Started::Gone));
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
        assert_eq!(compared.output, b"-u|--|/a|/b|");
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
        let failed = program(dir.path(), "fails", "echo \"cannot reach $3\" >&2; exit 1");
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
