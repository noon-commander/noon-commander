//! The program of `f d`, which shows what differs between two files or two directories:
//! `diff -r -u` in color, or what it prints shown by
//! [delta](https://github.com/dandavison/delta). It runs in the background, and the viewer shows
//! what it printed.

use std::ffi::{OsStr, OsString};
use std::path::{Path, PathBuf};
use std::process::{Output, Stdio};
use std::time::Duration;

use noc_process::Child;
use tokio::process::Command;

use crate::{ToolError, process};

/// How long `--version` may take.
const VERSION_TIMEOUT: Duration = Duration::from_secs(5);

/// The programs an empty `[diff] program` looks for, the first first.
pub const NAMES: &[&str] = &["delta", "diff"];

/// The `diff` that compares for delta, as `PATH` finds it.
const DIFF: &str = "diff";

/// The program of `[diff] program`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Diff {
    /// A name looked up in `PATH`, or a path.
    program: PathBuf,
}

/// What the program printed, and what it said went wrong where it went on.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Compared {
    /// Empty where the two are the same.
    pub output: Vec<u8>,
    /// The last line of its stderr where it failed after it printed something, such as a file
    /// it could not read in a directory: what it printed is what it could compare.
    pub trouble: Option<String>,
}

impl Diff {
    pub fn new(program: PathBuf) -> Self {
        Self { program }
    }

    pub fn program(&self) -> &Path {
        &self.program
    }

    /// Whether it is delta, which its file is named; any other program takes the arguments of
    /// `diff`.
    fn is_delta(&self) -> bool {
        self.program.file_name() == Some(OsStr::new("delta"))
    }

    /// What it says it is, such as `delta 0.18.2` or `diff (GNU diffutils) 3.10`: the first line
    /// of `--version`. A program that is not there is [`ToolError::is_not_found`].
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

    /// Compares `left` and `right`, both files or both directories, without a shell or input,
    /// and returns what it printed: nothing where they are the same, as the status 0 of `diff`
    /// says. delta shows what `diff`, as `PATH` finds it, prints, its lines `width` cells wide.
    /// Another program runs as `diff`, in color; one that fails without a word on stdout runs
    /// again without `--color`, which older and smaller ones refuse. It fails where nothing was
    /// printed and a program said otherwise. Dropping the future kills them.
    ///
    /// # Errors
    ///
    /// [`ToolError::Spawn`] if a program cannot be started, [`ToolError::Failed`] with the last
    /// line of its stderr if one failed without anything printed, or [`ToolError::Io`] if
    /// reading their output fails.
    pub async fn compare(
        &self,
        left: &Path,
        right: &Path,
        width: u16,
    ) -> Result<Compared, ToolError> {
        if self.is_delta() {
            return self.through_delta((left, right), width).await;
        }
        let colored = diff_args((left, right), true);
        let mut output = start(&self.program, &colored, Stdio::null())?
            .wait_with_output()
            .await?;
        if !output.status.success() && output.stdout.is_empty() {
            let plain = diff_args((left, right), false);
            output = start(&self.program, &plain, Stdio::null())?
                .wait_with_output()
                .await?;
        }
        compared(&self.program, output)
    }

    /// `diff -r -u -- left right | delta --paging=never --width=N`, without a shell: what
    /// `diff` prints goes to delta through a pipe, which they alone hold, so that one that ends
    /// ends the other. The status and the stderr of `diff` tell how it went, unless delta fails.
    async fn through_delta(
        &self,
        paths: (&Path, &Path),
        width: u16,
    ) -> Result<Compared, ToolError> {
        let diff = Path::new(DIFF);
        let mut differ = start(diff, &diff_args(paths, false), Stdio::null())?;
        let pipe: Stdio = match differ.stdout.take() {
            Some(stdout) => stdout.try_into()?,
            None => Stdio::null(),
        };
        let args = ["--paging=never".into(), format!("--width={width}").into()];
        let delta = start(&self.program, &args, pipe)?;
        let (compared_by, shown) =
            tokio::try_join!(differ.wait_with_output(), delta.wait_with_output())?;
        if !shown.status.success() {
            return compared(&self.program, shown);
        }
        compared(
            diff,
            Output {
                stdout: shown.stdout,
                ..compared_by
            },
        )
    }
}

/// The arguments of `diff` for `left` and `right`: recursive, in the unified format, and in
/// color where `color`.
fn diff_args((left, right): (&Path, &Path), color: bool) -> Vec<OsString> {
    let mut args: Vec<OsString> = vec!["-r".into(), "-u".into()];
    if color {
        args.push("--color=always".into());
    }
    args.extend(["--".into(), left.into(), right.into()]);
    args
}

/// Starts `program` with `args` and `stdin`, its stdout and stderr piped, killed when dropped.
fn start(program: &Path, args: &[OsString], stdin: Stdio) -> Result<Child, ToolError> {
    noc_process::spawn(
        Command::new(program)
            .args(args)
            .stdin(stdin)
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

    /// A program in `dir` that runs `script` with the arguments it gets, written by a child:
    /// this process never has it open for writing, which a test in another thread could pass on
    /// to its child until that child's exec, and Linux runs no file open for writing (ETXTBSY).
    fn program(dir: &Path, name: &str, script: &str) -> Diff {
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
        Diff::new(path)
    }

    /// Two files that differ in their second line, `one`, then `two` or `three`.
    fn two_files(dir: &Path) -> (PathBuf, PathBuf) {
        let (a, b) = (dir.join("a"), dir.join("b"));
        std::fs::write(&a, "one\ntwo\n").unwrap();
        std::fs::write(&b, "one\nthree\n").unwrap();
        (a, b)
    }

    #[test]
    fn diff_compares_trees_in_the_unified_format_in_color_where_asked() {
        let paths = (Path::new("/a/-x"), Path::new("/b/y"));
        let strings = |args: Vec<OsString>| -> Vec<String> {
            args.iter()
                .map(|arg| arg.to_string_lossy().into_owned())
                .collect()
        };
        assert_eq!(
            strings(diff_args(paths, true)),
            ["-r", "-u", "--color=always", "--", "/a/-x", "/b/y"]
        );
        assert_eq!(
            strings(diff_args(paths, false)),
            ["-r", "-u", "--", "/a/-x", "/b/y"]
        );
        for (program, delta) in [
            ("/opt/bin/delta", true),
            ("colordiff", false),
            ("delta-old", false),
        ] {
            assert_eq!(
                Diff::new(PathBuf::from(program)).is_delta(),
                delta,
                "{program}"
            );
        }
    }

    #[tokio::test]
    async fn the_same_print_nothing_and_what_differs_is_printed() {
        let dir = tempfile::tempdir().unwrap();
        let (a, b) = two_files(dir.path());
        let diff = Diff::new(PathBuf::from("diff"));
        let same = diff.compare(&a, &a, 80).await.unwrap();
        assert_eq!((same.output.as_slice(), same.trouble), (&b""[..], None));
        let differ = diff.compare(&a, &b, 80).await.unwrap();
        let text = String::from_utf8(differ.output).unwrap();
        assert!(text.contains("-two") && text.contains("+three"), "{text}");
        assert_eq!(differ.trouble, None);
    }

    #[tokio::test]
    async fn delta_shows_what_diff_prints() {
        let dir = tempfile::tempdir().unwrap();
        let (a, b) = two_files(dir.path());
        let delta = program(
            dir.path(),
            "delta",
            r#"input=$(cat); [ -z "$input" ] || printf '%s|%s\n' "$*" "$input""#,
        );
        let same = delta.compare(&a, &a, 80).await.unwrap();
        assert_eq!(same.output, b"", "diff printed nothing");
        let text = String::from_utf8(delta.compare(&a, &b, 79).await.unwrap().output).unwrap();
        assert!(text.starts_with("--paging=never --width=79|"), "{text}");
        assert!(text.contains("-two\n+three\n"), "plain, for delta: {text}");
        // What diff says of a path it cannot reach, as diff says it.
        match delta.compare(&a, &dir.path().join("gone"), 80).await {
            Err(ToolError::Failed {
                program, stderr, ..
            }) => {
                assert_eq!(program, Path::new("diff"));
                assert!(stderr.contains("gone"), "{stderr}");
            }
            other => panic!("expected the failure of diff, got {other:?}"),
        }
        let broken = program(
            dir.path(),
            "delta",
            "cat >/dev/null; echo 'bad config' >&2; exit 1",
        );
        match broken.compare(&a, &b, 80).await {
            Err(ToolError::Failed {
                program, stderr, ..
            }) => {
                assert_eq!(
                    (program, stderr.as_str()),
                    (dir.path().join("delta"), "bad config")
                );
            }
            other => panic!("expected the failure of delta, got {other:?}"),
        }
    }

    #[tokio::test]
    async fn a_diff_that_refuses_color_runs_again_without_it() {
        let dir = tempfile::tempdir().unwrap();
        let old = program(
            dir.path(),
            "diff",
            r#"case " $* " in *" --color=always "*) echo 'unrecognized option' >&2; exit 1;; esac
printf '%s|' "$@"; exit 1"#,
        );
        let compared = old.compare(Path::new("/a"), Path::new("/b"), 80).await;
        assert_eq!(compared.unwrap().output, b"-r|-u|--|/a|/b|");
    }

    #[tokio::test]
    async fn a_failure_without_output_fails_and_one_after_it_is_trouble() {
        let dir = tempfile::tempdir().unwrap();
        let (a, b) = (Path::new("/a"), Path::new("/b"));
        let failed = program(dir.path(), "fails", "echo \"cannot reach $4\" >&2; exit 1");
        match failed.compare(a, b, 80).await.unwrap_err() {
            ToolError::Failed { status, stderr, .. } => {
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
        let compared = partly.compare(a, b, 80).await.unwrap();
        assert_eq!(compared.output, b"-a\n");
        assert_eq!(compared.trouble.as_deref(), Some("denied: x"));
        let quiet = program(dir.path(), "quiet", "echo '-a'; exit 1");
        assert_eq!(quiet.compare(a, b, 80).await.unwrap().trouble, None);
        let missing = Diff::new(dir.path().join("delta"));
        assert!(missing.compare(a, b, 80).await.unwrap_err().is_not_found());
    }

    #[tokio::test]
    async fn says_what_it_is_in_its_first_line() {
        let dir = tempfile::tempdir().unwrap();
        let delta = program(dir.path(), "delta", "echo 'delta 0.18.2'; echo more");
        assert_eq!(delta.version().await.unwrap(), "delta 0.18.2");
    }
}
