//! The editor of F4: `edit.editor`, else the first of `$VISUAL`, `$EDITOR`, `editor`, `vi`, and
//! `nano` that `PATH` has.

use std::ffi::{OsStr, OsString};
use std::path::{Path, PathBuf};

use tokio::process::Command;

use crate::job::{self, Running};
use crate::{ToolError, locate};

/// The programs tried after the variables: Debian's choice of an editor, then vi, then nano.
const FALLBACKS: [&str; 3] = ["editor", "vi", "nano"];

/// An editor command, such as `code -w`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Editor {
    program: PathBuf,
    args: Vec<String>,
}

impl Editor {
    /// The editor of `words`, `edit.editor`: its program, then its arguments. With none, the
    /// first of `$VISUAL`, `$EDITOR`, `editor`, `vi`, and `nano` whose program [`locate`]
    /// finds, or else `$VISUAL` or `$EDITOR`, or else `vi`, which then fails to run as missing.
    /// A variable is split at whitespace, so `code -w` works; quotes are not read. Blocks where
    /// it looks.
    pub fn resolve(words: &[String]) -> Self {
        Self::pick(
            words,
            |name| std::env::var(name).ok(),
            |program| locate(program).is_some(),
        )
    }

    /// [`Editor::resolve`] with the variables of `var`, where `found` says whether a program is
    /// there.
    fn pick(
        words: &[String],
        var: impl Fn(&str) -> Option<String>,
        found: impl Fn(&Path) -> bool,
    ) -> Self {
        if let [program, args @ ..] = words {
            return Self {
                program: PathBuf::from(program),
                args: args.to_vec(),
            };
        }
        let named: Vec<Vec<String>> = ["VISUAL", "EDITOR"]
            .iter()
            .filter_map(|name| var(name))
            .map(|value| value.split_whitespace().map(str::to_owned).collect())
            .filter(|words: &Vec<String>| !words.is_empty())
            .collect();
        let fallback = named
            .first()
            .cloned()
            .unwrap_or_else(|| vec!["vi".to_owned()]);
        let mut words = named
            .into_iter()
            .chain(FALLBACKS.map(|name| vec![name.to_owned()]))
            .find(|words| found(Path::new(&words[0])))
            .unwrap_or(fallback);
        let program = PathBuf::from(words.remove(0));
        Self {
            program,
            args: words,
        }
    }

    pub fn program(&self) -> &Path {
        &self.program
    }

    /// The words after the program, such as the `-w` of `code -w`.
    pub fn args(&self) -> &[String] {
        &self.args
    }

    /// Starts the editor on `file`, with the cursor on `line` (1-based) if there is one, with
    /// this process's terminal, which the caller has handed over, as a job where this process's
    /// group has the terminal, so that Ctrl+z in the editor stops it alone (ADR 0054). `file` is
    /// absolute, so no editor takes it for an option.
    ///
    /// # Errors
    ///
    /// [`ToolError::Spawn`] if the editor cannot be started.
    pub fn start(&self, file: &Path, line: Option<u64>) -> Result<Running, ToolError> {
        debug_assert!(file.is_absolute());
        let mut command = Command::new(&self.program);
        command.args(&self.args).args(self.file_args(file, line));
        job::start(command, &self.program)
    }
}

impl Editor {
    /// How the editor takes `file` and the `line` it starts at: `+N file`, as vi, vim, Neovim,
    /// nano, Emacs, micro, and kak do; `-g file:N` for VS Code and its kin; `file:N` for Helix,
    /// Sublime Text, and Zed.
    fn file_args(&self, file: &Path, line: Option<u64>) -> Vec<OsString> {
        let Some(line) = line else {
            return vec![file.into()];
        };
        let name = self
            .program
            .file_name()
            .and_then(OsStr::to_str)
            .unwrap_or_default();
        let at = || {
            let mut at = file.as_os_str().to_owned();
            at.push(format!(":{line}"));
            at
        };
        match name {
            "code" | "code-insiders" | "codium" | "cursor" | "windsurf" => {
                vec!["-g".into(), at()]
            }
            "hx" | "helix" | "subl" | "zed" => vec![at()],
            _ => vec![format!("+{line}").into(), file.into()],
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::job::Waited;

    fn words(command: &str) -> Vec<String> {
        command.split_whitespace().map(str::to_owned).collect()
    }

    /// The editor of `edit.editor` set to `command`, with the variables of `vars`, where
    /// `programs` are there.
    fn editor(command: &str, vars: &[(&str, &str)], programs: &[&str]) -> Editor {
        Editor::pick(
            &words(command),
            |name| {
                vars.iter()
                    .find(|(key, _)| *key == name)
                    .map(|(_, value)| (*value).to_owned())
            },
            |program| programs.iter().any(|there| program == Path::new(there)),
        )
    }

    #[test]
    fn the_setting_comes_first_then_visual_editor_and_what_path_has() {
        let set = editor("hx --vsplit", &[("VISUAL", "code -w")], &["code", "vi"]);
        assert_eq!(
            (set.program(), set.args()),
            (Path::new("hx"), &words("--vsplit")[..])
        );
        let vars = [("VISUAL", "code -w"), ("EDITOR", "nano")];
        let both = editor("", &vars, &["code", "nano"]);
        assert_eq!(
            (both.program(), both.args()),
            (Path::new("code"), &words("-w")[..])
        );
        let blank = editor("", &[("VISUAL", "  "), ("EDITOR", "nano")], &["nano"]);
        assert_eq!(blank.program(), Path::new("nano"));
        assert_eq!(blank.args, [] as [String; 0]);
        assert_eq!(editor("", &vars, &["nano"]).program(), Path::new("nano"));
        assert_eq!(editor("", &vars, &["vi"]).program(), Path::new("vi"));
        assert_eq!(
            editor("", &[], &["editor", "vi"]).program(),
            Path::new("editor")
        );
        assert_eq!(editor("", &[], &["nano"]).program(), Path::new("nano"));
        // Where none is there, the variables, else vi, say what is missing.
        let missing = editor("", &vars, &[]);
        assert_eq!(
            (missing.program(), missing.args()),
            (Path::new("code"), &words("-w")[..])
        );
        assert_eq!(editor("", &[], &[]).program(), Path::new("vi"));
    }

    #[test]
    fn a_line_goes_as_each_editor_takes_it() {
        let file = Path::new("/tmp/a b.rs");
        let args = |command: &str, line| -> Vec<String> {
            editor(command, &[], &[])
                .file_args(file, line)
                .iter()
                .map(|arg| arg.to_string_lossy().into_owned())
                .collect()
        };
        assert_eq!(args("nvim", None), ["/tmp/a b.rs"]);
        assert_eq!(args("/usr/bin/vim", Some(7)), ["+7", "/tmp/a b.rs"]);
        assert_eq!(args("code -w", Some(7)), ["-g", "/tmp/a b.rs:7"]);
        assert_eq!(args("hx", Some(7)), ["/tmp/a b.rs:7"]);
    }

    #[tokio::test]
    async fn runs_with_the_file_last() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("notes.txt");
        let script = r#"printf '%s|' "$@" > "$0.args""#;
        let editor = Editor {
            program: PathBuf::from("/bin/sh"),
            args: vec![
                "-c".to_owned(),
                script.to_owned(),
                file.to_string_lossy().into_owned(),
                "-w".to_owned(),
            ],
        };
        let waited = editor.start(&file, None).unwrap().wait().await.unwrap();
        let Waited::Ended(status) = waited else {
            panic!("stopped");
        };
        assert!(status.success());
        let args = std::fs::read_to_string(dir.path().join("notes.txt.args")).unwrap();
        assert_eq!(args, format!("-w|{}|", file.display()));
        let missing = Editor {
            program: PathBuf::from("/nonexistent/editor"),
            args: Vec::new(),
        };
        assert!(missing.start(&file, None).unwrap_err().is_not_found());
    }
}
