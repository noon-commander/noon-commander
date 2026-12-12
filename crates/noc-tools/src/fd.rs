//! [fd](https://github.com/sharkdp/fd), which lists the files and directories under a directory
//! whose names match a pattern. The search window builds its arguments here and reads what it
//! prints with [`Entries`], whether `fd` runs here ([`Fd::spawn`]) or on a remote host through
//! ssh. Ignore files (`.gitignore` in a git repository, `.ignore`, `.fdignore`) apply as they do
//! in a shell, but with `--no-ignore`.
//!
//! fd matches its pattern against the name of each entry, or with `--full-path` its absolute
//! path: as it is, as a regular expression, or as a glob that the whole matches; and leaves out
//! what each glob of the Exclude field matches (`--exclude`), a directory with all below it. Case
//! always counts in those, as fd has no `--exclude` that ignores it. [`Names`] shows where a name
//! matches, with the regex engine fd uses.

use std::ffi::OsString;
use std::ops::Range;
use std::path::{Path, PathBuf};
use std::process::{ExitStatus, Stdio};
use std::time::Duration;

use regex::bytes::Regex;
use tokio::io::AsyncRead;
use tokio::process::Command;

use noc_pattern::{Case, PatternError};
use noc_process::Child;

use crate::ripgrep::{Ended, Hit, Hits};
use crate::walk::Walk;
use crate::{ToolError, process};

/// How long `fd --version` may take.
const VERSION_TIMEOUT: Duration = Duration::from_secs(5);

/// The names fd goes by, the first first: Debian and Ubuntu name it `fdfind`.
pub const NAMES: &[&str] = &["fd", "fdfind"];

/// What to look for.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Query {
    /// What a name must match; empty matches every name.
    pub pattern: String,
    /// How the pattern matches.
    pub syntax: Syntax,
    /// The globs of the Exclude field, split at whitespace by the caller: each an `--exclude`.
    pub exclude: Vec<String>,
    /// Smart case, fd's default: case counts only once the pattern has a capital letter;
    /// `--ignore-case`; or `--case-sensitive`.
    pub case: Case,
    /// How it walks the tree.
    pub walk: Walk,
    /// `--full-path`: the pattern matches the absolute path, not the name.
    pub full_path: bool,
}

/// How fd takes the pattern.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Syntax {
    /// As it is, anywhere in the name: `--fixed-strings`.
    Fixed,
    /// A regular expression, fd's default: `--regex`.
    Regex,
    /// A glob that the whole name matches: `--glob`.
    Glob,
}

impl Query {
    /// The arguments that say how fd takes the pattern, in the order [`Query::args`] gives
    /// them: its syntax always, `--regex` too, fd's default; then its case, but for smart case,
    /// fd's default, for which fd has no argument.
    pub fn pattern_flags(&self) -> impl Iterator<Item = &'static str> {
        let syntax = match self.syntax {
            Syntax::Fixed => "--fixed-strings",
            Syntax::Regex => "--regex",
            Syntax::Glob => "--glob",
        };
        let case = match self.case {
            Case::Smart => None,
            Case::Ignore => Some("--ignore-case"),
            Case::Match => Some("--case-sensitive"),
        };
        std::iter::once(syntax).chain(case)
    }

    /// fd's arguments, program excluded, searching `.` (the working directory): every kind of
    /// entry, each ended by NUL, unreadable directories reported on stderr.
    pub fn args(&self) -> Vec<OsString> {
        let mut args: Vec<OsString> = ["--print0", "--color", "never", "--show-errors"]
            .map(OsString::from)
            .into();
        args.extend(self.walk.args().map(OsString::from));
        if self.full_path {
            args.push("--full-path".into());
        }
        args.extend(self.pattern_flags().map(OsString::from));
        for glob in &self.exclude {
            args.push("--exclude".into());
            args.push(glob.into());
        }
        args.push("--".into());
        args.push((&self.pattern).into());
        args.push(".".into());
        args
    }

    /// What finds where a name matches the pattern, or why the pattern is not a regular
    /// expression. A glob, which the whole name matches, marks no place, nor a pattern that
    /// matches the absolute path, which no row shows; fd says what is wrong with a glob.
    ///
    /// # Errors
    ///
    /// [`PatternError`] if the regex engine refuses the pattern.
    pub fn names(&self) -> Result<Names, PatternError> {
        if self.pattern.is_empty() || self.syntax == Syntax::Glob {
            return Ok(Names { pattern: None });
        }
        let options = noc_pattern::Options {
            regex: self.syntax == Syntax::Regex,
            case: self.case,
        };
        let pattern = noc_pattern::bytes(&self.pattern, options)?;
        Ok(Names {
            pattern: (!self.full_path).then_some(pattern),
        })
    }
}

/// Where names match a query: [`Query::names`].
#[derive(Debug, Clone)]
pub struct Names {
    pattern: Option<Regex>,
}

impl Names {
    /// Where `name` matches the pattern, as byte ranges, each place it does; none without a
    /// pattern, or with a glob.
    pub fn found(&self, name: &[u8]) -> Vec<Range<usize>> {
        self.pattern.as_ref().map_or_else(Vec::new, |pattern| {
            pattern
                .find_iter(name)
                .map(|found| found.range())
                .filter(|range| !range.is_empty())
                .collect()
        })
    }
}

/// An entry that fd listed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Entry {
    /// Relative to the directory searched, without a leading `./` or a trailing `/`, raw
    /// bytes.
    pub path: Vec<u8>,
    /// A directory, which fd 8.3 and later print with a `/` at the end; a link to one is not.
    pub dir: bool,
}

/// Reads what fd prints, entry by entry. Dropping the future of [`Entries::next`] loses
/// nothing: the next call goes on where it stopped.
pub struct Entries<R> {
    paths: Hits<R>,
}

impl<R: AsyncRead + Unpin> Entries<R> {
    /// Reads fd's stdout.
    pub fn new(stdout: R) -> Self {
        Self {
            paths: Hits::new(stdout, true),
        }
    }

    /// The next entry, or `None` at the end.
    ///
    /// # Errors
    ///
    /// [`ToolError::Io`] if reading fd's output fails.
    pub async fn next(&mut self) -> Result<Option<Entry>, ToolError> {
        while let Some(hit) = self.paths.next().await? {
            let Hit::File(mut path) = hit else {
                continue;
            };
            let dir = path.ends_with(b"/");
            while path.ends_with(b"/") {
                path.pop();
            }
            if !path.is_empty() {
                return Ok(Some(Entry { path, dir }));
            }
        }
        Ok(None)
    }
}

/// The fd program of `[search] fd`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Fd {
    /// A name looked up in `PATH`, or a path.
    program: PathBuf,
}

impl Fd {
    pub fn new(program: PathBuf) -> Self {
        Self { program }
    }

    pub fn program(&self) -> &Path {
        &self.program
    }

    /// What fd says it is, such as `fd 10.5.0`: `fd --version`, its first line. A program
    /// that is not there is [`ToolError::is_not_found`].
    ///
    /// # Errors
    ///
    /// [`ToolError::Spawn`] if fd cannot be started, [`ToolError::Failed`] if it exits
    /// unsuccessfully, [`ToolError::Timeout`] if it takes more than 5 seconds, or
    /// [`ToolError::Io`] if reading its output fails.
    pub async fn version(&self) -> Result<String, ToolError> {
        let output = process::output(&self.program, ["--version"], VERSION_TIMEOUT).await?;
        let text = String::from_utf8_lossy(&output);
        Ok(text.lines().next().unwrap_or_default().trim().to_owned())
    }

    /// Starts fd for `query` in `dir`, which is absolute, without a shell, stdin null, stdout
    /// and stderr piped, killed when the child is dropped. Read stderr while reading stdout:
    /// fd stops when either pipe is full. A `dir` that is gone also reads as
    /// [`ToolError::is_not_found`].
    ///
    /// # Errors
    ///
    /// [`ToolError::Spawn`] if fd cannot be started.
    pub fn spawn(&self, dir: &Path, query: &Query) -> Result<Child, ToolError> {
        noc_process::spawn(
            Command::new(&self.program)
                .args(query.args())
                .current_dir(dir)
                .stdin(Stdio::null())
                .stdout(Stdio::piped())
                .stderr(Stdio::piped())
                .kill_on_drop(true),
        )
        .map_err(|source| ToolError::Spawn {
            program: self.program.clone(),
            source,
        })
    }
}

/// How fd ended, from its exit `status` and its whole `stderr`: 0 is Ok, and so is 1, an
/// error such as a pattern it could not parse; `errors` counts its errors, the directories
/// it could not read among them, and `last_error` is the last, without fd's prefix and the
/// note after it. Any other status (127 when a remote shell has no fd, a signal) is
/// [`ToolError::Failed`] with `program` and the last line of stderr.
///
/// # Errors
///
/// [`ToolError::Failed`] if `status` is other than 0 or 1, or a signal.
pub fn ended(program: &Path, status: ExitStatus, stderr: &[u8]) -> Result<Ended, ToolError> {
    if !matches!(status.code(), Some(0 | 1)) {
        return Err(ToolError::Failed {
            program: program.to_path_buf(),
            status,
            stderr: process::last_line(stderr),
        });
    }
    let text = String::from_utf8_lossy(stderr);
    let mut ended = Ended::default();
    // An error starts with fd's prefix; the lines after it show where, then say what is wrong,
    // until a note.
    let mut noted = false;
    for line in text.lines().map(str::trim).filter(|line| !line.is_empty()) {
        if let Some(error) = line.strip_prefix("[fd error]:") {
            ended.errors += 1;
            ended.last_error = Some(error.trim().to_owned());
            noted = false;
        } else if line.starts_with("Note:") || line.starts_with("[fd warning]:") {
            noted = true;
        } else if ended.errors > 0 && !noted {
            ended.last_error = Some(line.to_owned());
        }
    }
    Ok(ended)
}

#[cfg(test)]
#[expect(
    clippy::single_range_in_vec_init,
    reason = "matches are ranges; one is common"
)]
mod tests {
    use std::assert_matches;
    use std::os::unix::process::ExitStatusExt as _;

    use tokio::io::AsyncReadExt as _;

    use super::*;

    fn query(pattern: &str) -> Query {
        Query {
            pattern: pattern.to_owned(),
            syntax: Syntax::Fixed,
            exclude: Vec::new(),
            case: Case::Smart,
            walk: Walk::default(),
            full_path: false,
        }
    }

    fn strings(args: &[OsString]) -> Vec<&str> {
        args.iter().map(|arg| arg.to_str().unwrap()).collect()
    }

    fn entry(path: &str, dir: bool) -> Entry {
        Entry {
            path: path.as_bytes().to_vec(),
            dir,
        }
    }

    #[test]
    fn looks_for_names_as_they_are_with_smart_case() {
        assert_eq!(
            strings(&query("-x").args()),
            [
                "--print0",
                "--color",
                "never",
                "--show-errors",
                "--fixed-strings",
                "--",
                "-x",
                "."
            ]
        );
    }

    #[test]
    fn looks_with_every_option_and_leaves_out_each_excluded_glob() {
        let every = Query {
            exclude: vec!["target".to_owned(), "!x".to_owned()],
            syntax: Syntax::Regex,
            case: Case::Match,
            walk: Walk {
                hidden: true,
                no_ignore: true,
                follow: true,
                one_file_system: true,
            },
            full_path: true,
            ..query("^ma.n$")
        };
        assert_eq!(
            strings(&every.args()),
            [
                "--print0",
                "--color",
                "never",
                "--show-errors",
                "--hidden",
                "--no-ignore",
                "--follow",
                "--one-file-system",
                "--full-path",
                "--regex",
                "--case-sensitive",
                "--exclude",
                "target",
                "--exclude",
                "!x",
                "--",
                "^ma.n$",
                "."
            ]
        );
        assert_eq!(
            strings(&query("").args())[4..],
            ["--fixed-strings", "--", "", "."],
            "every name"
        );
        let ignore = Query {
            case: Case::Ignore,
            ..query("x")
        };
        assert_eq!(strings(&ignore.args())[5], "--ignore-case");
        let glob = Query {
            syntax: Syntax::Glob,
            ..query("*.rs")
        };
        assert_eq!(strings(&glob.args())[4..], ["--glob", "--", "*.rs", "."]);
        let defaults = Query {
            syntax: Syntax::Regex,
            ..query("x")
        };
        assert_eq!(
            defaults.pattern_flags().collect::<Vec<_>>(),
            ["--regex"],
            "fd's defaults, smart case without an argument"
        );
    }

    #[test]
    fn shows_where_a_name_matches_as_fd_matches_it() {
        let found = |query: Query, name: &str| query.names().unwrap().found(name.as_bytes());
        assert_eq!(found(query("ab"), "cAb-ab.AB"), [1..3, 4..6, 7..9]);
        assert_eq!(found(query("Ab"), "cAb-ab.AB"), [1..3], "smart case");
        let exact = Query {
            case: Case::Match,
            ..query("ab")
        };
        assert_eq!(found(exact, "cAb-ab"), [4..6]);
        let ignore = Query {
            case: Case::Ignore,
            ..query("Ab")
        };
        assert_eq!(found(ignore, "cAb-ab"), [1..3, 4..6], "case ignored");
        assert_eq!(found(query("a.b"), "axb a.b"), [4..7], "as it is");
        let regex = |pattern| Query {
            syntax: Syntax::Regex,
            ..query(pattern)
        };
        assert_eq!(found(regex("a.b"), "axb a.b"), [0..3, 4..7]);
        assert_eq!(found(regex(r"\Sb"), "AB"), [0..2], "\\S is no capital");
        let none: Vec<Range<usize>> = Vec::new();
        assert_eq!(found(query(""), "anything"), none);
        assert_eq!(found(regex("^"), "a"), none, "nothing to show");
        let glob = Query {
            syntax: Syntax::Glob,
            ..query("a*")
        };
        assert_eq!(found(glob, "ab"), none, "the whole name");
        let path = Query {
            full_path: true,
            ..query("ab")
        };
        assert_eq!(found(path, "ab"), none, "the absolute path");
    }

    #[test]
    fn says_what_is_wrong_with_a_pattern() {
        let regex = Query {
            syntax: Syntax::Regex,
            ..query("(")
        };
        let error = regex.names().unwrap_err();
        assert_eq!(error.to_string(), "error: unclosed group");
        assert!(query("(").names().is_ok(), "as it is");
        let glob = Query {
            syntax: Syntax::Glob,
            ..query("[")
        };
        assert!(glob.names().is_ok(), "fd says what is wrong with a glob");
        let path = Query {
            full_path: true,
            ..regex
        };
        assert!(path.names().is_err(), "matched against the path too");
    }

    #[tokio::test]
    async fn reads_entries_and_tells_directories() {
        let output = b"./a/\0./a/x.rs\0b\0./link\0\0./\0";
        let mut entries = Entries::new(&output[..]);
        let mut all = Vec::new();
        while let Some(entry) = entries.next().await.unwrap() {
            all.push(entry);
        }
        assert_eq!(
            all,
            [
                entry("a", true),
                entry("a/x.rs", false),
                entry("b", false),
                entry("link", false),
            ]
        );
    }

    #[test]
    fn errors_are_counted_and_the_last_says_what_is_wrong() {
        let program = Path::new("fd");
        let status = |code: i32| ExitStatus::from_raw(code << 8);
        assert_eq!(ended(program, status(0), b"").unwrap(), Ended::default());
        let denied = b"[fd error]: ./a: Permission denied (os error 13)\n\
            [fd error]: ./b: Permission denied (os error 13)\n";
        let end = ended(program, status(0), denied).unwrap();
        assert_eq!(end.errors, 2);
        assert_eq!(
            end.last_error.as_deref(),
            Some("./b: Permission denied (os error 13)")
        );
        let regex = b"[fd error]: regex parse error:\n    (\n    ^\nerror: unclosed group\n\n\
            Note: You can search for literal substrings with '--fixed-strings'.\n";
        let end = ended(program, status(1), regex).unwrap();
        assert_eq!(end.errors, 1);
        assert_eq!(end.last_error.as_deref(), Some("error: unclosed group"));
        let missing = ended(program, status(127), b"sh: fd: command not found\n").unwrap_err();
        assert_matches!(
            missing,
            ToolError::Failed { ref stderr, .. } if stderr.contains("not found"),
        );
    }

    #[tokio::test]
    async fn a_missing_program_is_not_found() {
        let dir = tempfile::tempdir().unwrap();
        let fd = Fd::new("/nonexistent/fd".into());
        let error = fd.spawn(dir.path(), &query("x")).unwrap_err();
        assert!(error.is_not_found(), "{error:?}");
    }

    /// Runs fd in `dir` and returns its entries, sorted, and how it ended, or `None` without
    /// fd.
    async fn run(dir: &Path, query: &Query) -> Option<(Vec<Entry>, Ended)> {
        let fd = Fd::new("fd".into());
        let mut child = match fd.spawn(dir, query) {
            Ok(child) => child,
            Err(error) if error.is_not_found() => return None,
            Err(error) => panic!("{error:?}"),
        };
        let mut entries = Entries::new(child.stdout.take().unwrap());
        let mut stderr = child.stderr.take().unwrap();
        let read_entries = async {
            let mut all = Vec::new();
            while let Some(entry) = entries.next().await.unwrap() {
                all.push(entry);
            }
            all
        };
        let mut errors = Vec::new();
        let (mut all, read) = tokio::join!(read_entries, stderr.read_to_end(&mut errors));
        read.unwrap();
        all.sort_by(|a, b| a.path.cmp(&b.path));
        let status = child.wait().await.unwrap();
        Some((all, ended(fd.program(), status, &errors).unwrap()))
    }

    #[tokio::test]
    async fn runs_fd() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        std::fs::create_dir_all(root.join("src/deep")).unwrap();
        std::fs::create_dir_all(root.join("empty")).unwrap();
        std::fs::write(root.join("src/main.rs"), "").unwrap();
        std::fs::write(root.join("src/deep/Main.md"), "").unwrap();
        std::fs::write(root.join(".hidden"), "").unwrap();
        std::fs::write(root.join("ignored.txt"), "").unwrap();
        std::fs::write(root.join(".ignore"), "ignored.txt\n").unwrap();

        let Some((all, end)) = run(root, &query("")).await else {
            return;
        };
        let version = Fd::new("fd".into()).version().await.unwrap();
        assert!(version.starts_with("fd"), "{version}");
        assert_eq!(end, Ended::default());
        assert_eq!(
            all,
            [
                entry("empty", true),
                entry("src", true),
                entry("src/deep", true),
                entry("src/deep/Main.md", false),
                entry("src/main.rs", false),
            ]
        );

        let (all, _) = run(root, &query("main")).await.unwrap();
        let paths: Vec<_> = all.iter().map(|entry| entry.path.as_slice()).collect();
        assert_eq!(paths, [&b"src/deep/Main.md"[..], b"src/main.rs"]);

        let walk = |walk: Walk, pattern| Query {
            walk,
            ..query(pattern)
        };
        let hidden = Walk {
            hidden: true,
            ..Walk::default()
        };
        let exact = Query {
            case: Case::Match,
            exclude: vec!["deep".to_owned()],
            ..walk(hidden, "main")
        };
        let (all, _) = run(root, &exact).await.unwrap();
        assert_eq!(all, [entry("src/main.rs", false)]);

        let (all, _) = run(root, &walk(hidden, ".hid")).await.unwrap();
        assert_eq!(all, [entry(".hidden", false)]);
        let no_ignore = Walk {
            no_ignore: true,
            ..Walk::default()
        };
        let (all, _) = run(root, &walk(no_ignore, "ignored")).await.unwrap();
        assert_eq!(all, [entry("ignored.txt", false)]);

        let glob = |pattern: &str| Query {
            syntax: Syntax::Glob,
            ..query(pattern)
        };
        let (all, _) = run(root, &glob("*.rs")).await.unwrap();
        assert_eq!(all, [entry("src/main.rs", false)]);
        let (all, _) = run(root, &glob("ain*")).await.unwrap();
        assert_eq!(all, [], "the whole name");
        let (all, _) = run(root, &glob("**/deep/*")).await.unwrap();
        assert_eq!(all, [], "no path");
        let path = Query {
            full_path: true,
            ..glob("**/deep/*")
        };
        let (all, _) = run(root, &path).await.unwrap();
        assert_eq!(all, [entry("src/deep/Main.md", false)], "the path");

        let bad = Query {
            syntax: Syntax::Regex,
            ..query("(")
        };
        let (all, end) = run(root, &bad).await.unwrap();
        assert_eq!(all, []);
        assert_eq!(end.last_error.as_deref(), Some("error: unclosed group"));
        let (all, end) = run(root, &glob("[")).await.unwrap();
        assert_eq!(all, []);
        assert!(
            end.last_error.is_some_and(|error| error.contains("glob")),
            "fd says what is wrong"
        );
    }
}
