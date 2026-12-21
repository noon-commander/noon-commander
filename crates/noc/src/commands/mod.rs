//! The command-line subcommands.

mod config;
mod debug;

use std::ffi::OsString;
use std::os::unix::fs::MetadataExt as _;
use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::{fs, io};

use color_eyre::eyre::{Result, WrapErr as _};
use nix::unistd::{Uid, User};
use noc_config::{ConfigError, Paths};

use crate::cli::{Cli, Command, ConfigCommand};
use crate::context::Context;

pub(crate) async fn run(cli: Cli) -> Result<ExitCode> {
    let paths = tokio::task::spawn_blocking(paths).await??;
    let config_path = cli.config.unwrap_or_else(|| paths.config_file());
    match cli.command {
        None => {
            let (context, start) =
                tokio::task::spawn_blocking(move || tui_context(paths, &config_path)).await??;
            crate::tui::check_terminal()?;
            // Only the TUI logs: the subcommands have the terminal to say what they do.
            let (paths, config) = (context.paths.clone(), context.config());
            let log =
                tokio::task::spawn_blocking(move || crate::logging::start(&paths, &config.log))
                    .await?;
            crate::i18n::select(&context.config().ui.language);
            let ran = Box::pin(crate::tui::run(
                context,
                start,
                &log.file,
                #[cfg(debug_assertions)]
                crate::tui::DebugOptions {
                    slow_tasks: cli.slow_tasks,
                    slow_connections: cli.slow_connections,
                    slow_volumes: cli.slow_volumes,
                    slow_jobs: cli.slow_jobs,
                    slow_tools: cli.slow_tools,
                    slow_windows: cli.slow_windows,
                    show_sizes: cli.show_sizes,
                    host_name: cli.host_name,
                    space: cli.space,
                },
            ))
            .await;
            // Ending the log waits for the last lines to reach the file.
            let _ = tokio::task::spawn_blocking(move || drop(log)).await;
            ran
        }
        Some(Command::Config(ConfigCommand::Init { force })) => {
            tokio::task::spawn_blocking(move || config::init(&config_path, force)).await?
        }
        Some(Command::Config(ConfigCommand::Paths)) => Ok(config::paths(&paths, &config_path)),
        Some(Command::Debug(command)) => debug::run(command, paths, &config_path).await,
    }
}

fn tui_context(paths: Paths, config_path: &Path) -> Result<(Context, PathBuf)> {
    let start = std::env::current_dir().wrap_err("cannot read the current directory")?;
    // The working directory follows the active panel. Keep hosts.toml beside the link the user
    // named even when the config file itself lives elsewhere.
    let context = Context::load(paths, &start.join(config_path))?;
    Ok((context, start))
}

/// The directories of whoever runs Noon Commander. Root goes by its own: `sudo` may leave it
/// the `HOME`, `XDG_*`, and `TMPDIR` of the user who ran it, where the files root wrote would
/// then be closed to that user (ADR 0134).
///
/// Blocking: root reads the metadata of those directories and may ask the user database.
fn paths() -> Result<Paths, ConfigError> {
    if !rustix::process::geteuid().is_root() {
        return Paths::from_env();
    }
    let database = || {
        User::from_uid(Uid::effective())
            .ok()
            .flatten()
            .map(|user| user.dir)
    };
    root_paths(&|name| std::env::var_os(name), &owner, database).ok_or(ConfigError::NoHomeDir)
}

/// Root's directories: from `HOME`, `XDG_*`, and `TMPDIR` where `owner` says that root owns the
/// directory each names, the others as if unset, with the home directory from `database` then,
/// which ssh goes by too. `None` without an absolute home directory. `env` looks up environment
/// variables.
fn root_paths(
    env: &dyn Fn(&str) -> Option<OsString>,
    owner: &dyn Fn(&Path) -> Option<u32>,
    database: impl FnOnce() -> Option<PathBuf>,
) -> Option<Paths> {
    let own = |name: &str| env(name).filter(|dir| owner(Path::new(dir)) == Some(0));
    let home = own("HOME")
        .map(PathBuf::from)
        .filter(|home| home.is_absolute())
        .or_else(database)
        .filter(|home| home.is_absolute())?;
    Some(Paths::resolve(&home, 0, &own))
}

/// The owner of `path`, or of the nearest directory above it that exists, which a new directory
/// there would be created in; `None` where one cannot be read, as a mount closed to root.
fn owner(path: &Path) -> Option<u32> {
    for dir in path.ancestors() {
        match fs::metadata(dir) {
            Ok(metadata) => return Some(metadata.uid()),
            Err(error) if error.kind() == io::ErrorKind::NotFound => {}
            Err(_) => return None,
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use std::ffi::OsString;
    use std::fs;
    use std::os::unix::fs::PermissionsExt as _;
    use std::path::{Path, PathBuf};

    use noc_config::Paths;

    use super::{owner, root_paths, tui_context};

    #[test]
    fn a_relative_config_keeps_both_paths_at_start_and_hosts_beside_the_link() {
        let tmp = tempfile::tempdir().unwrap();
        let paths = Paths::resolve(tmp.path(), 501, &|_| None);
        let dotfiles = tmp.path().join("dotfiles");
        fs::create_dir(&dotfiles).unwrap();
        fs::write(dotfiles.join("settings"), "[ui]\nicons = false\n").unwrap();
        let link = tmp.path().join("local.toml");
        std::os::unix::fs::symlink("dotfiles/settings", &link).unwrap();
        fs::write(tmp.path().join("hosts.toml"), "[web]\ntype = 'sftp'\n").unwrap();

        // Reach the sandbox by a relative path without changing the test process's directory.
        let cwd = std::env::current_dir().unwrap();
        let root: PathBuf = cwd.ancestors().skip(1).map(|_| "..").collect();
        let relative = root.join(link.strip_prefix("/").unwrap());
        let (context, start) = tui_context(paths, &relative).unwrap();
        assert_eq!(start, cwd);
        let config = start.join(relative);
        assert_eq!(context.config_file, config);
        assert_eq!(context.hosts_file, config.with_file_name("hosts.toml"));
        assert!(!context.config().ui.icons);
        assert!(context.hosts().get("web").is_some());
    }

    /// `/home/u` and `/run/user/1000` are the user's, uid 1000; `/mnt/closed` cannot be read; the
    /// rest is root's.
    fn owner_of(path: &Path) -> Option<u32> {
        if path.starts_with("/home/u") || path.starts_with("/run/user/1000") {
            Some(1000)
        } else {
            (!path.starts_with("/mnt/closed")).then_some(0)
        }
    }

    fn env<'a>(vars: &'a [(&str, &str)]) -> impl Fn(&str) -> Option<OsString> + 'a {
        |name| {
            vars.iter()
                .find(|(key, _)| *key == name)
                .map(|(_, value)| OsString::from(*value))
        }
    }

    fn root_paths_with(vars: &[(&str, &str)], database: Option<&str>) -> Option<Paths> {
        root_paths(&env(vars), &owner_of, || database.map(PathBuf::from))
    }

    #[test]
    fn root_leaves_out_the_directories_of_another_user() {
        let vars = [
            ("HOME", "/home/u"),
            ("XDG_STATE_HOME", "/home/u/.local/state"),
            ("XDG_RUNTIME_DIR", "/run/user/1000"),
            ("TMPDIR", "/home/u/tmp"),
            ("XDG_DATA_HOME", "/mnt/closed/data"),
            ("XDG_CONFIG_HOME", "/etc/root-config"),
        ];
        let kept = [("XDG_CONFIG_HOME", "/etc/root-config")];
        assert_eq!(
            root_paths_with(&vars, Some("/root")),
            Some(Paths::resolve(Path::new("/root"), 0, &env(&kept)))
        );
    }

    #[test]
    fn root_keeps_a_home_of_its_own() {
        let vars = [("HOME", "/srv/admin"), ("XDG_RUNTIME_DIR", "/run/user/0")];
        assert_eq!(
            root_paths_with(&vars, Some("/root")),
            Some(Paths::resolve(Path::new("/srv/admin"), 0, &env(&vars)))
        );
    }

    #[test]
    fn root_with_a_relative_home_takes_it_from_the_database() {
        assert_eq!(
            root_paths_with(&[("HOME", "relative")], Some("/root")),
            Some(Paths::resolve(Path::new("/root"), 0, &|_| None))
        );
    }

    #[test]
    fn root_without_an_absolute_home_has_no_paths() {
        assert_eq!(root_paths_with(&[("HOME", "/home/u")], None), None);
        assert_eq!(
            root_paths_with(&[("HOME", "relative")], Some("relative")),
            None
        );
        assert_eq!(root_paths_with(&[], Some("")), None);
    }

    #[test]
    fn a_missing_directory_belongs_to_the_owner_of_the_nearest_above_it() {
        let tmp = tempfile::tempdir().unwrap();
        let expected = owner(tmp.path());
        assert!(expected.is_some());
        assert_eq!(owner(&tmp.path().join("missing/deeper")), expected);
        assert_eq!(owner(Path::new("")), None);
    }

    #[test]
    fn a_directory_that_cannot_be_read_has_no_owner() {
        // Root reads every directory.
        if rustix::process::geteuid().is_root() {
            return;
        }
        let tmp = tempfile::tempdir().unwrap();
        let closed = tmp.path().join("closed");
        fs::create_dir(&closed).unwrap();
        fs::set_permissions(&closed, fs::Permissions::from_mode(0o000)).unwrap();
        let found = owner(&closed.join("inside"));
        fs::set_permissions(&closed, fs::Permissions::from_mode(0o700)).unwrap();
        assert_eq!(found, None);
    }
}
