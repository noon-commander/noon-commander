//! What `f d` shows what differs between two files or two directories with: `diff -r -u` in
//! color, or what it prints shown by [delta](https://github.com/dandavison/delta), one below
//! the other or side by side. They run in the background, `diff` here or on a host, and the
//! viewer shows what they printed.

use std::ffi::{OsStr, OsString};
use std::io;
use std::path::{Path, PathBuf};
use std::process::{Output, Stdio};
use std::time::Duration;

use noc_process::Child;
use tokio::io::AsyncWriteExt as _;
use tokio::process::Command;

use crate::{ToolError, process};

/// How long `--version` may take.
const VERSION_TIMEOUT: Duration = Duration::from_secs(5);

/// The program that compares, as `PATH` finds it, here or on a host.
pub const DIFF: &str = "diff";

/// The program that shows what `diff` printed, as `PATH` finds it.
pub const DELTA: &str = "delta";

/// What `f d` shows the differences with.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Diff {
    /// delta, which shows what `diff` prints; none, `diff` alone, in its colors.
    delta: Option<PathBuf>,
}

/// The background that a program's colors show on: delta's `--light` or `--dark`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Background {
    Light,
    Dark,
}

/// How delta shows what `diff` printed: side by side where `split`, else one below the other;
/// in colors for `background`, else as its config says; in 24-bit color where `true_color`,
/// else in the 256 of the terminal's palette; code in the colors of `syntax_theme`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Look {
    pub split: bool,
    pub background: Option<Background>,
    pub true_color: bool,
    pub syntax_theme: String,
}

/// What the program printed, and what it said went wrong where it went on.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Compared {
    /// Empty where the two are the same or delta omitted all the differences.
    pub output: Vec<u8>,
    /// The last line of stderr from `diff` after partial output, such as a file it could not read.
    pub trouble: Option<String>,
    /// A failure after partial output from this run of delta only.
    pub delta_trouble: Option<String>,
    /// What `diff -r -u` printed, which delta showed: [`Diff::show`] shows it again, the other
    /// way. None where it was not delta, or nothing differs.
    pub unified: Option<Vec<u8>>,
}

impl Diff {
    /// `diff`, and `delta` to show what it prints, where there is one.
    pub fn new(delta: Option<PathBuf>) -> Self {
        Self { delta }
    }

    /// The program that shows the differences: delta, or else `diff`.
    pub fn program(&self) -> &Path {
        self.delta.as_deref().unwrap_or(Path::new(DIFF))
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
        let output = process::output(self.program(), ["--version"], VERSION_TIMEOUT).await?;
        let text = String::from_utf8_lossy(&output);
        Ok(text.lines().next().unwrap_or_default().trim().to_owned())
    }

    /// Compares `left` and `right` here, with `diff` as `PATH` finds it, without a shell or
    /// input, as [`compare_by`](Self::compare_by) does.
    ///
    /// # Errors
    ///
    /// As [`compare_by`](Self::compare_by), [`ToolError::Spawn`] where `diff` cannot be started.
    pub async fn compare(
        &self,
        (left, right): (&Path, &Path),
        width: u16,
        look: Look,
    ) -> Result<Compared, ToolError> {
        let here =
            |args: Vec<OsString>| std::future::ready(start(Path::new(DIFF), &args, Stdio::null()));
        let paths = (left.as_os_str(), right.as_os_str());
        self.compare_by(here, paths, width, look).await
    }

    /// Compares `left` and `right`, both files or both directories, with `diff`, which `run`
    /// starts with the arguments it is given, here or on a host, and returns what it printed:
    /// nothing where they are the same, as its status 0 says. With delta, `diff -r -u` prints
    /// without colors, and delta shows it here, as [`show`](Self::show) does with `width` and
    /// `look`; the status and the stderr of `diff` tell how it went, unless delta fails. Without
    /// it, `diff` prints in color, and one that fails without a word on stdout runs again
    /// without `--color`, which older and smaller ones refuse. It fails where nothing was
    /// printed and a program said otherwise. Dropping the future drops the children.
    ///
    /// # Errors
    ///
    /// What `run` fails with, [`ToolError::Spawn`] if delta cannot be started,
    /// [`ToolError::Failed`] with the last line of its stderr if a program failed without
    /// anything printed, or [`ToolError::Io`] if reading their output, or writing to delta,
    /// fails.
    pub async fn compare_by<E: From<ToolError>, F: Future<Output = Result<Child, E>>>(
        &self,
        run: impl Fn(Vec<OsString>) -> F,
        paths: (&OsStr, &OsStr),
        width: u16,
        look: Look,
    ) -> Result<Compared, E> {
        let color = self.delta.is_none();
        let mut output = run(diff_args(paths, color))
            .await?
            .wait_with_output()
            .await
            .map_err(ToolError::from)?;
        if color && !output.status.success() && output.stdout.is_empty() {
            output = run(diff_args(paths, false))
                .await?
                .wait_with_output()
                .await
                .map_err(ToolError::from)?;
        }
        let by_diff = compared(Path::new(DIFF), output)?;
        if color || by_diff.output.is_empty() {
            return Ok(by_diff);
        }
        let shown = self.show(by_diff.output, width, look).await?;
        Ok(Compared {
            trouble: by_diff.trouble,
            ..shown
        })
    }

    /// Shows `unified`, what `diff -u` printed, with delta, as `PATH` finds it where there is
    /// none, its lines `width` cells wide, as `look` says. What delta says on stderr where it
    /// does not fail is no trouble. Dropping the future kills it.
    ///
    /// # Errors
    ///
    /// [`ToolError::Spawn`] if delta cannot be started, [`ToolError::Failed`] with the last line
    /// of its stderr if it failed without anything printed, or [`ToolError::Io`] if writing to it
    /// or reading its output fails.
    pub async fn show(
        &self,
        unified: Vec<u8>,
        width: u16,
        look: Look,
    ) -> Result<Compared, ToolError> {
        let program = self.delta.as_deref().unwrap_or(Path::new(DELTA));
        let mut delta = start(program, &delta_args(width, &look), Stdio::piped())?;
        let input = delta.stdin.take();
        let write = async {
            let Some(mut input) = input else {
                return Ok(());
            };
            // One that ends before it read it all tells why by its status.
            match input.write_all(&unified).await {
                Err(error) if error.kind() != io::ErrorKind::BrokenPipe => Err(error),
                _ => Ok(()),
            }
        };
        let ((), output) = tokio::try_join!(write, delta.wait_with_output())?;
        let failed = !output.status.success();
        let mut shown = compared(program, output)?;
        shown.delta_trouble = shown.trouble.take().filter(|_| failed);
        shown.unified = Some(unified);
        Ok(shown)
    }
}

/// The arguments of `diff` for `left` and `right`: recursive, in the unified format, and in
/// color where `color`.
fn diff_args((left, right): (&OsStr, &OsStr), color: bool) -> Vec<OsString> {
    let mut args: Vec<OsString> = vec!["-r".into(), "-u".into()];
    if color {
        args.push("--color=always".into());
    }
    args.extend(["--".into(), left.into(), right.into()]);
    args
}

/// The arguments of delta for lines `width` cells wide as `look` says: flags that override
/// what its git config says the other way.
fn delta_args(width: u16, look: &Look) -> Vec<OsString> {
    let true_color = if look.true_color { "always" } else { "never" };
    let mut args: Vec<OsString> = vec![
        "--paging=never".into(),
        format!("--width={width}").into(),
        format!("--true-color={true_color}").into(),
        format!("--syntax-theme={}", look.syntax_theme).into(),
    ];
    match look.background {
        Some(Background::Light) => args.push("--light".into()),
        Some(Background::Dark) => args.push("--dark".into()),
        None => {}
    }
    if look.split {
        args.push("--side-by-side".into());
    }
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
            delta_trouble: None,
            unified: None,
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

    /// Why a starter of `diff` could not start it, or what a program did.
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

    /// One below the other, as delta's config says, in 24-bit color, code in the terminal's.
    fn below() -> Look {
        Look {
            split: false,
            background: None,
            true_color: true,
            syntax_theme: "ansi".to_owned(),
        }
    }

    /// Side by side, for a dark background, in 256 colors, code in GitHub's colors.
    fn beside() -> Look {
        Look {
            split: true,
            background: Some(Background::Dark),
            true_color: false,
            syntax_theme: "GitHub".to_owned(),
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

    /// A delta in `dir` that runs `script`.
    fn fake_delta(dir: &Path, script: &str) -> Diff {
        Diff::new(Some(program(dir, "delta", script)))
    }

    /// What `diff`, here `fake` in its place, printed for `/a` and `/b`, as `compare_by` tells.
    async fn compared_by(fake: &Path) -> Result<Compared, ToolError> {
        let run = |args: Vec<OsString>| std::future::ready(start(fake, &args, Stdio::null()));
        let paths = (OsStr::new("/a"), OsStr::new("/b"));
        Diff::new(None).compare_by(run, paths, 80, below()).await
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
        let paths = (OsStr::new("/a/-x"), OsStr::new("/b/y"));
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
        assert_eq!(Diff::new(None).program(), Path::new("diff"));
        let delta = Diff::new(Some(PathBuf::from("/opt/bin/delta")));
        assert_eq!(delta.program(), Path::new("/opt/bin/delta"));
    }

    #[test]
    fn delta_draws_for_the_background_and_in_the_colors_it_is_given() {
        let strings = |look| -> Vec<String> {
            delta_args(60, &look)
                .iter()
                .map(|arg| arg.to_string_lossy().into_owned())
                .collect()
        };
        let light = Look {
            background: Some(Background::Light),
            syntax_theme: "Catppuccin Latte".to_owned(),
            ..below()
        };
        assert_eq!(
            strings(light),
            [
                "--paging=never",
                "--width=60",
                "--true-color=always",
                "--syntax-theme=Catppuccin Latte",
                "--light"
            ]
        );
        assert_eq!(
            strings(below()),
            [
                "--paging=never",
                "--width=60",
                "--true-color=always",
                "--syntax-theme=ansi"
            ]
        );
        assert_eq!(
            strings(beside()),
            [
                "--paging=never",
                "--width=60",
                "--true-color=never",
                "--syntax-theme=GitHub",
                "--dark",
                "--side-by-side"
            ]
        );
    }

    #[tokio::test]
    async fn the_same_print_nothing_and_what_differs_is_printed() {
        let dir = tempfile::tempdir().unwrap();
        let (a, b) = two_files(dir.path());
        let diff = Diff::new(None);
        let same = diff.compare((&a, &a), 80, below()).await.unwrap();
        assert_eq!((same.output.as_slice(), same.trouble), (&b""[..], None));
        let differ = diff.compare((&a, &b), 80, below()).await.unwrap();
        let text = String::from_utf8(differ.output).unwrap();
        assert!(text.contains("-two") && text.contains("+three"), "{text}");
        assert_eq!(differ.trouble, None);
    }

    #[tokio::test]
    async fn delta_shows_what_diff_prints() {
        let dir = tempfile::tempdir().unwrap();
        let (a, b) = two_files(dir.path());
        let delta = fake_delta(
            dir.path(),
            r#"input=$(cat); echo 'a warning' >&2; [ -z "$input" ] || printf '%s|%s\n' "$*" "$input""#,
        );
        let same = delta.compare((&a, &a), 80, below()).await.unwrap();
        assert_eq!(
            (same.output, same.unified),
            (Vec::new(), None),
            "diff printed nothing"
        );
        let shown = delta.compare((&a, &b), 79, below()).await.unwrap();
        let text = String::from_utf8(shown.output).unwrap();
        assert!(
            text.starts_with("--paging=never --width=79 --true-color=always --syntax-theme=ansi|"),
            "{text}"
        );
        assert!(text.contains("-two\n+three\n"), "plain, for delta: {text}");
        assert_eq!(shown.delta_trouble, None, "what delta says beside it");
        let unified = shown.unified.unwrap();
        assert!(text.ends_with(&format!("|{}", String::from_utf8_lossy(&unified))));
        let shown = delta.compare((&a, &b), 79, beside()).await.unwrap();
        assert_eq!(shown.unified.as_ref(), Some(&unified));
        let text = String::from_utf8(shown.output).unwrap();
        assert!(
            text.starts_with(
                "--paging=never --width=79 --true-color=never --syntax-theme=GitHub --dark \
                 --side-by-side|"
            ),
            "{text}"
        );
        // Shown again the other way, from what diff printed.
        let again = delta.show(unified.clone(), 51, below()).await.unwrap();
        let text = String::from_utf8(again.output).unwrap();
        assert!(
            text.starts_with("--paging=never --width=51 --true-color=always --syntax-theme=ansi|-"),
            "{text}"
        );
        assert_eq!((again.delta_trouble, again.unified), (None, Some(unified)));
        // What diff says of a path it cannot reach, as diff says it.
        match delta
            .compare((&a, &dir.path().join("gone")), 80, below())
            .await
        {
            Err(ToolError::Failed {
                program, stderr, ..
            }) => {
                assert_eq!(program, Path::new("diff"));
                assert!(stderr.contains("gone"), "{stderr}");
            }
            other => panic!("expected the failure of diff, got {other:?}"),
        }
        let broken = fake_delta(dir.path(), "cat >/dev/null; echo 'bad config' >&2; exit 1");
        match broken.compare((&a, &b), 80, below()).await {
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
        // One that does not read it all fails by its status, not by the pipe it left.
        let early = fake_delta(dir.path(), "echo 'bad option' >&2; exit 2");
        match early.show(vec![b'-'; 1 << 20], 80, beside()).await {
            Err(ToolError::Failed { stderr, .. }) => assert_eq!(stderr, "bad option"),
            other => panic!("expected the failure of delta, got {other:?}"),
        }
    }

    #[tokio::test]
    async fn diff_runs_as_it_is_started_and_again_without_color_where_it_refuses_it() {
        let dir = tempfile::tempdir().unwrap();
        let old = program(
            dir.path(),
            "diff",
            r#"case " $* " in *" --color=always "*) echo 'unrecognized option' >&2; exit 1;; esac
printf '%s|' "$@"; exit 1"#,
        );
        assert_eq!(compared_by(&old).await.unwrap().output, b"-r|-u|--|/a|/b|");
        // Why it could not be started is the starter's own.
        let gone = |_| std::future::ready(Err::<Child, _>(Started::Gone));
        let paths = (OsStr::new("/a"), OsStr::new("/b"));
        let compared = Diff::new(None).compare_by(gone, paths, 80, below()).await;
        assert_eq!(compared.unwrap_err(), Started::Gone);
    }

    #[tokio::test]
    async fn a_failure_without_output_fails_and_one_after_it_is_trouble() {
        let dir = tempfile::tempdir().unwrap();
        let failed = program(dir.path(), "fails", "echo \"cannot reach $4\" >&2; exit 1");
        match compared_by(&failed).await.unwrap_err() {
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
        let compared = compared_by(&partly).await.unwrap();
        assert_eq!(compared.output, b"-a\n");
        assert_eq!(compared.trouble.as_deref(), Some("denied: x"));
        let delta = fake_delta(dir.path(), "cat; echo 'bad format' >&2; exit 1");
        let run = |args: Vec<OsString>| std::future::ready(start(&partly, &args, Stdio::null()));
        let paths = (OsStr::new("/a"), OsStr::new("/b"));
        let shown = delta.compare_by(run, paths, 80, below()).await.unwrap();
        assert_eq!(shown.trouble.as_deref(), Some("denied: x"));
        assert_eq!(shown.delta_trouble.as_deref(), Some("bad format"));
        let quiet = program(dir.path(), "quiet", "echo '-a'; exit 1");
        assert_eq!(compared_by(&quiet).await.unwrap().trouble, None);
        // Started once diff printed something to show.
        let missing = Diff::new(Some(dir.path().join("missing")));
        let (a, b) = two_files(dir.path());
        assert!(
            missing
                .compare((&a, &b), 80, below())
                .await
                .unwrap_err()
                .is_not_found()
        );
    }

    #[tokio::test]
    async fn says_what_it_is_in_its_first_line() {
        let dir = tempfile::tempdir().unwrap();
        let delta = fake_delta(dir.path(), "echo 'delta 0.18.2'; echo more");
        assert_eq!(delta.version().await.unwrap(), "delta 0.18.2");
    }
}
