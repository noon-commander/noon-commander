//! Writing the state files: config, hosts, workspaces, history, recent.
//!
//! One task for each file makes its changes in turn, in `saving`, which quitting waits for once
//! the senders are gone. While quitting, the reports are read only once the waits are over, so
//! failures go to the log too.

use std::path::{Path, PathBuf};
use std::sync::Arc;

use noc_config::{
    Config, ConfigError, History, HostConfig, Recent, Workspaces, add_command, remove_command,
    remove_workspace, rename_workspace, save_config, save_host, save_workspace,
};
use tokio::sync::mpsc;
use tokio::task::JoinSet;

use crate::context::Context;
use crate::tui::app::{HistoryChange, RecentChange, WorkspaceChange};
use crate::tui::describe;

use super::Done;

/// Starts the task, in `saving`, that writes changes to the config file at `path`, one after
/// another, and reports each, with `~` for the home directory `home`; returns where to send them.
pub(super) fn save_configs(
    (path, home): (PathBuf, PathBuf),
    done: mpsc::UnboundedSender<Done>,
    saving: &mut JoinSet<()>,
) -> mpsc::UnboundedSender<(Config, Config)> {
    let (sender, mut changes) = mpsc::unbounded_channel::<(Config, Config)>();
    saving.spawn(async move {
        while let Some((old, new)) = changes.recv().await {
            let path = path.clone();
            let (old, new) = (Box::new(old), Box::new(new));
            let (from, to) = (old.clone(), new.clone());
            let saved = tokio::task::spawn_blocking(move || save_config(&path, &from, &to)).await;
            let result = match saved {
                Ok(result) => result.map_err(|error| describe::config_reason(error, &home)),
                Err(error) => Err(error.to_string().into()),
            };
            if let Err(reason) = &result {
                let reason = reason.one_line();
                tracing::warn!(%reason, "cannot save the settings");
            }
            if done.send(Done::ConfigSaved { old, new, result }).is_err() {
                break;
            }
        }
    });
    sender
}

/// Starts the task, in `saving`, that writes the settings of hosts to the hosts file of
/// `context`, one after another, reads them all again after each, and reports each; returns
/// where to send them.
pub(super) fn save_hosts(
    context: Arc<Context>,
    done: mpsc::UnboundedSender<Done>,
    saving: &mut JoinSet<()>,
) -> mpsc::UnboundedSender<(String, Option<HostConfig>)> {
    let (sender, mut changes) = mpsc::unbounded_channel::<(String, Option<HostConfig>)>();
    saving.spawn(async move {
        while let Some((name, host)) = changes.recv().await {
            let writer = Arc::clone(&context);
            let (saving, config) = (name.clone(), host.clone());
            let saved = tokio::task::spawn_blocking(move || {
                save_host(&writer.hosts_file, &saving, config.as_ref())?;
                writer.reload_hosts()?;
                Ok::<_, ConfigError>(writer.hosts())
            })
            .await;
            let result = match saved {
                Ok(result) => {
                    result.map_err(|error| describe::config_reason(error, &context.paths.home))
                }
                Err(error) => Err(error.to_string().into()),
            };
            if let Err(reason) = &result {
                let reason = reason.one_line();
                tracing::warn!(host = %name, %reason, "cannot save the settings of a host");
            }
            if done.send(Done::HostSaved { name, host, result }).is_err() {
                break;
            }
        }
    });
    sender
}

/// Starts the task, in `saving`, that reads and changes `workspaces.toml` at `path`, in the
/// order the changes come, and reports each to `done`, with `~` for the home directory `home`.
pub(super) fn change_workspaces(
    (path, home): (PathBuf, PathBuf),
    done: mpsc::UnboundedSender<Done>,
    saving: &mut JoinSet<()>,
) -> mpsc::UnboundedSender<WorkspaceChange> {
    let (sender, mut receiver) = mpsc::unbounded_channel::<WorkspaceChange>();
    saving.spawn(async move {
        while let Some(change) = receiver.recv().await {
            let path = path.clone();
            let asked = change.clone();
            let result = tokio::task::spawn_blocking(move || match asked {
                WorkspaceChange::Load => Workspaces::load(&path),
                WorkspaceChange::Save(workspace) => save_workspace(&path, &workspace),
                WorkspaceChange::Remove(name) => remove_workspace(&path, &name),
                WorkspaceChange::Rename { from, to } => rename_workspace(&path, &from, &to),
            })
            .await;
            let result = match result {
                Ok(result) => result.map_err(|error| describe::config_reason(error, &home)),
                Err(error) => Err(error.to_string().into()),
            };
            if let Err(reason) = &result {
                let reason = reason.one_line();
                tracing::warn!(%reason, "cannot read or change the workspaces");
            }
            if done.send(Done::Workspaces { change, result }).is_err() {
                break;
            }
        }
    });
    sender
}

/// Starts the task, in `saving`, that reads and changes `history.toml` at `path`, in the order
/// the changes come, and reports each to `done`, with `~` for the home directory `home`.
pub(super) fn change_history(
    (path, home): (PathBuf, PathBuf),
    done: mpsc::UnboundedSender<Done>,
    saving: &mut JoinSet<()>,
) -> mpsc::UnboundedSender<HistoryChange> {
    let (sender, mut receiver) = mpsc::unbounded_channel::<HistoryChange>();
    saving.spawn(async move {
        while let Some(change) = receiver.recv().await {
            let path = path.clone();
            let asked = change.clone();
            let result = tokio::task::spawn_blocking(move || match asked {
                HistoryChange::Load => History::load(&path),
                HistoryChange::Add { entry, size } => add_command(&path, &entry, size),
                HistoryChange::Remove { host, command } => {
                    remove_command(&path, host.as_deref(), &command)
                }
            })
            .await;
            let result = match result {
                Ok(result) => result
                    .map(|history| history.commands)
                    .map_err(|error| describe::config_reason(error, &home)),
                Err(error) => Err(error.to_string().into()),
            };
            if let Err(reason) = &result {
                let reason = reason.one_line();
                tracing::warn!(%reason, "cannot read or change the command history");
            }
            if done.send(Done::History { change, result }).is_err() {
                break;
            }
        }
    });
    sender
}

/// Starts the task, in `saving`, that reads and writes `recent.toml` at `path`, in the order
/// the changes come, and reports what it read to `done`; a failed write only goes to the log.
pub(super) fn change_recent(
    path: PathBuf,
    done: mpsc::UnboundedSender<Done>,
    saving: &mut JoinSet<()>,
) -> mpsc::UnboundedSender<RecentChange> {
    let (sender, mut receiver) = mpsc::unbounded_channel::<RecentChange>();
    saving.spawn(async move {
        while let Some(change) = receiver.recv().await {
            let path = path.clone();
            let result = tokio::task::spawn_blocking(move || match change {
                RecentChange::Load => Recent::load(&path).map(Some),
                RecentChange::Save(recent) => recent.save(&path).map(|()| None),
            })
            .await;
            let result = match result {
                Ok(Ok(None)) => continue,
                Ok(Ok(Some(recent))) => Ok(recent),
                Ok(Err(error)) => Err(describe::chain(&error)),
                Err(error) => Err(error.to_string()),
            };
            if let Err(reason) = &result {
                tracing::warn!(%reason, "cannot read or write the recent places");
            }
            if done.send(Done::Recent(result)).is_err() {
                break;
            }
        }
    });
    sender
}

/// Removes `copy`, a copy that F4 made, in a task of its own: see [`remove_copy`].
pub(super) fn discard(copy: PathBuf) {
    tokio::spawn(async move { remove_copy(&copy).await });
}

/// Removes `copy`, if it is there, and then its directory, if nothing else is left in it: a
/// backup the editor left keeps it.
pub(super) async fn remove_copy(copy: &Path) {
    if let Err(error) = tokio::fs::remove_file(copy).await {
        tracing::debug!(path = %copy.display(), %error, "cannot remove");
    }
    let Some(dir) = copy.parent() else {
        return;
    };
    if let Err(error) = tokio::fs::remove_dir(dir).await {
        tracing::debug!(path = %dir.display(), %error, "cannot remove");
    }
}

/// Removes `dirs`, of the copies that `f d` compared, with all in them, in a blocking task.
pub(super) async fn remove_copies(dirs: Vec<PathBuf>) {
    let _ = tokio::task::spawn_blocking(move || {
        for dir in dirs {
            if let Err(error) = remove_tree(&dir) {
                tracing::warn!(path = %dir.display(), %error, "cannot remove");
            }
        }
    })
    .await;
}

/// Reuse the same two names only after the previous pair is gone. An incomplete transfer
/// may already have removed its file.
pub(super) async fn remove_pair(dir: &Path) -> std::io::Result<()> {
    for name in ["left", "right"] {
        if let Err(error) = tokio::fs::remove_file(dir.join(name)).await
            && error.kind() != std::io::ErrorKind::NotFound
        {
            return Err(error);
        }
    }
    Ok(())
}

/// Removes `dir` with all in it, the directories of it that a copy kept read-only, as their
/// sources were, opened up first.
fn remove_tree(dir: &Path) -> std::io::Result<()> {
    if std::fs::remove_dir_all(dir).is_ok() {
        return Ok(());
    }
    open_up(dir);
    std::fs::remove_dir_all(dir)
}

/// Lets this user change `dir` and every directory in it, symlinks not followed.
fn open_up(dir: &Path) {
    use std::os::unix::fs::PermissionsExt as _;

    let _ = std::fs::set_permissions(dir, std::fs::Permissions::from_mode(0o700));
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        if entry.file_type().is_ok_and(|kind| kind.is_dir()) {
            open_up(&entry.path());
        }
    }
}

/// Never put a comparison's files in a directory left over from an earlier run.
pub(super) async fn make_private_dir(dir: &Path) -> std::io::Result<()> {
    tokio::fs::DirBuilder::new().mode(0o700).create(dir).await
}
