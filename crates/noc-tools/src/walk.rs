//! How ripgrep and fd walk the tree they search, past what each leaves out by default: the
//! arguments they share, by the same names.

/// Where the walk differs from fd's and ripgrep's defaults, all off.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
#[expect(
    clippy::struct_excessive_bools,
    reason = "each is an argument of its own, as on the command line"
)]
pub struct Walk {
    /// `--hidden`: entries whose names start with a dot.
    pub hidden: bool,
    /// `--no-ignore`: what ignore files (`.gitignore`, `.ignore`, `.rgignore`, `.fdignore`)
    /// leave out.
    pub no_ignore: bool,
    /// `--follow`: the directories that symbolic links point to.
    pub follow: bool,
    /// `--one-file-system`: the walk stays on the file system it starts on, not going into
    /// those mounted under it.
    pub one_file_system: bool,
}

impl Walk {
    /// The arguments of the flags that are on, the same for ripgrep and fd.
    pub fn args(self) -> impl Iterator<Item = &'static str> {
        [
            (self.hidden, "--hidden"),
            (self.no_ignore, "--no-ignore"),
            (self.follow, "--follow"),
            (self.one_file_system, "--one-file-system"),
        ]
        .into_iter()
        .filter_map(|(on, arg)| on.then_some(arg))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn gives_an_argument_for_each_flag_that_is_on() {
        assert_eq!(Walk::default().args().count(), 0, "the defaults");
        let every = Walk {
            hidden: true,
            no_ignore: true,
            follow: true,
            one_file_system: true,
        };
        let args: Vec<_> = every.args().collect();
        assert_eq!(
            args,
            ["--hidden", "--no-ignore", "--follow", "--one-file-system"]
        );
        let follow = Walk {
            follow: true,
            ..Walk::default()
        };
        assert_eq!(follow.args().collect::<Vec<_>>(), ["--follow"]);
    }
}
