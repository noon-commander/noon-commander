//! Running jobs: copying, deleting, changing attributes, checksums, renaming, and writing files.

use std::path::PathBuf;
#[cfg(debug_assertions)]
use std::time::Duration;

use noc_ops::{
    Algorithm, Checksum, ChmodTarget, CopyOptions, Endpoint, Event, Files, LinkKind, RenameError,
    Reporter,
};
use noc_vfs::{
    FileKind, LocalFs, LocalTempFile, Location, Metadata, RemotePath, Vfs, VfsError, VfsPath as _,
};
use tokio::sync::{mpsc, watch};
use tokio_util::sync::CancellationToken;

use crate::i18n::fl;
use crate::tui::describe::{self, Reason};
use crate::tui::dialog::Chmod;

use super::copies::EditCopy;
use super::{
    Done, HostHandle, HostLink, JobEvent, Refused, Rejoin, TakenFile, finished, forward, share,
};

/// What stops a job and what holds it: a cancel, a pause, and in debug builds a wait before each
/// step (`--slow-jobs`).
pub(super) struct Controls {
    pub(super) cancel: CancellationToken,
    pub(super) pause: watch::Receiver<bool>,
    #[cfg(debug_assertions)]
    pub(super) slow: Option<Duration>,
}

impl Controls {
    /// The reporter of a job that sends its events to `events`.
    pub(super) fn reporter<P>(&self, events: mpsc::UnboundedSender<Event<P>>) -> Reporter<P> {
        let reporter = Reporter::new(events, self.cancel.clone());
        #[cfg(debug_assertions)]
        let reporter = reporter.paced_by(self.slow.unwrap_or_default());
        reporter.paused_by(self.pause.clone())
    }
}

/// Runs the delete job `id` on `targets` with `vfs`, passing its reports on to `done` with
/// paths made locations by `location`, and returns its end.
pub(super) async fn run_delete<V: Vfs>(
    vfs: &V,
    targets: Vec<V::Path>,
    controls: Controls,
    id: u64,
    done: &mpsc::UnboundedSender<Done>,
    location: impl Fn(V::Path) -> Location,
) -> Done {
    let (events, incoming) = mpsc::unbounded_channel();
    let reporter = controls.reporter(events);
    let work = async move {
        let mut reporter = reporter;
        noc_ops::delete(vfs, targets, &mut reporter).await
    };
    let work = noc_ops::in_time(&controls.cancel, work);
    let (outcome, ()) = tokio::join!(work, forward(incoming, id, done, location));
    finished(id, outcome)
}

/// Read each target once the user opts in. The job rechecks both identities before writing.
pub(super) async fn read_permissions(
    links: Vec<(PathBuf, Metadata)>,
) -> Vec<Result<ChmodTarget, Reason>> {
    let mut results = Vec::with_capacity(links.len());
    for (path, link) in links {
        results.push(link_permissions(path, link).await);
    }
    results
}

async fn link_permissions(path: PathBuf, link: Metadata) -> Result<ChmodTarget, Reason> {
    let actual = LocalFs
        .symlink_metadata(&path)
        .await
        .map_err(|error| describe::vfs_reason(&error))?;
    if actual.kind != FileKind::Symlink
        || !actual.same_object(&link)
        || !actual.same_attributes(&link)
    {
        return Err(fl!("error-changed").into());
    }
    let resolved = LocalFs
        .canonicalize(&path)
        .await
        .map_err(|error| describe::vfs_reason(&error))?;
    let metadata = LocalFs
        .symlink_metadata(&resolved)
        .await
        .map_err(|error| describe::vfs_reason(&error))?;
    if !matches!(metadata.kind, FileKind::File | FileKind::Dir) || metadata.permissions.is_none() {
        return Err(fl!("attributes-unsupported").into());
    }
    Ok(ChmodTarget {
        path,
        metadata,
        link: Some(link),
        resolved: Some(resolved),
    })
}

pub(super) async fn run_chmod(
    id: u64,
    targets: Vec<ChmodTarget>,
    change: Chmod,
    owner: noc_ops::Ownership,
    controls: Controls,
    done: &mpsc::UnboundedSender<Done>,
) -> Done {
    let (events, incoming) = mpsc::unbounded_channel();
    let mut reporter = controls.reporter(events);
    // Dropping a blocking operation cannot stop an attribute change already under way.
    let work = async move {
        match change {
            Chmod::Selection(change) => noc_ops::chmod(targets, change, owner, &mut reporter).await,
            // Without a tree the exact count is already known for the failure dialog.
            Chmod::Recursive(changes)
                if targets.iter().all(|t| t.metadata.kind != FileKind::Dir) =>
            {
                noc_ops::chmod(targets, changes.files, owner, &mut reporter).await
            }
            Chmod::Recursive(changes) => {
                let (outcome, inodes) =
                    noc_ops::chmod_recursive(targets, changes, owner, &mut reporter).await;
                let _ = done.send(Done::Job {
                    id,
                    event: JobEvent::Permissions(inodes),
                });
                outcome
            }
        }
    };
    let (outcome, ()) = tokio::join!(work, forward(incoming, id, done, Location::Local));
    finished(id, Some(outcome))
}

/// Runs the link job `id`, of `kind` to `sources` at `target` with `vfs`, passing its reports
/// on to `done` with paths made locations by `location`, and returns its end.
pub(super) async fn run_link<V: Vfs>(
    vfs: &V,
    (sources, target, kind): (Vec<V::Path>, V::Path, LinkKind),
    controls: Controls,
    id: u64,
    done: &mpsc::UnboundedSender<Done>,
    location: impl Fn(V::Path) -> Location,
) -> Done {
    let (events, incoming) = mpsc::unbounded_channel();
    let reporter = controls.reporter(events);
    let work = async move {
        let mut reporter = reporter;
        noc_ops::link(vfs, sources, target, kind, &mut reporter).await
    };
    let work = noc_ops::in_time(&controls.cancel, Box::pin(work));
    let (outcome, ()) = tokio::join!(work, forward(incoming, id, done, location));
    finished(id, outcome)
}

/// Files found for a checksum job, on the file system they are on.
pub(super) enum Found {
    Local(Files<PathBuf>),
    Remote(Rejoin, String, Files<RemotePath>),
}

/// Runs the checksum job `id` on `targets`, each group local or on the host of its handle:
/// counts the files of every group first, so that progress has one total, then hashes them.
pub(super) async fn run_checksum(
    id: u64,
    targets: Vec<(Vec<Location>, Option<HostLink>)>,
    algorithm: Algorithm,
    controls: Controls,
    done: &mpsc::UnboundedSender<Done>,
) -> Done {
    let sessions: Vec<_> = targets
        .into_iter()
        .map(|(group, link)| (group, link.map(Rejoin::new)))
        .collect();
    let (events, incoming) = mpsc::unbounded_channel();
    let reporter = controls.reporter(events);
    let work = async move {
        let mut reporter = reporter;
        let mut job = Checksum::new(algorithm, &mut reporter);
        let here = |path: &PathBuf| Location::Local(path.clone());
        let mut found = Vec::new();
        for (group, fs) in sessions {
            match fs {
                None => {
                    let paths = group
                        .into_iter()
                        .filter_map(|location| match location {
                            Location::Local(path) => Some(path),
                            Location::Remote { .. } => None,
                        })
                        .collect();
                    let side = Endpoint {
                        vfs: &LocalFs,
                        report: &here,
                    };
                    found.push(Found::Local(job.scan(&side, paths).await));
                }
                Some(fs) => {
                    let mut host = String::new();
                    let paths = group
                        .into_iter()
                        .filter_map(|location| match location {
                            Location::Remote { host: on, path } => {
                                host = on;
                                Some(path)
                            }
                            Location::Local(_) => None,
                        })
                        .collect();
                    let there = remote_location(host.clone());
                    let side = Endpoint {
                        vfs: &fs,
                        report: &there,
                    };
                    let files = job.scan(&side, paths).await;
                    found.push(Found::Remote(fs, host, files));
                }
            }
        }
        for files in found {
            match files {
                Found::Local(files) => {
                    let side = Endpoint {
                        vfs: &LocalFs,
                        report: &here,
                    };
                    job.hash(&side, files).await;
                }
                Found::Remote(fs, host, files) => {
                    let there = remote_location(host);
                    let side = Endpoint {
                        vfs: &fs,
                        report: &there,
                    };
                    job.hash(&side, files).await;
                }
            }
        }
        job.finish()
    };
    let work = noc_ops::in_time(&controls.cancel, work);
    let (ended, ()) = tokio::join!(work, forward(incoming, id, done, |path| path));
    let Some((outcome, sums)) = ended else {
        return finished(id, None);
    };
    if !outcome.aborted {
        let _ = done.send(Done::Job {
            id,
            event: JobEvent::Sums(sums),
        });
    }
    finished(id, Some(outcome))
}

/// How a remote path on `host` is reported.
pub(super) fn remote_location(host: String) -> impl Fn(&RemotePath) -> Location + Send + Sync {
    move |path| Location::Remote {
        host: host.clone(),
        path: path.clone(),
    }
}

/// Writes `bytes` to the file at `location`, over a file there only if `replace`: under a
/// temporary name first if `atomic` or replacing. `left` pins local files for a checked retry.
pub(super) async fn write_file(
    location: &Location,
    bytes: Vec<u8>,
    (replace, atomic): (bool, bool),
    host: Option<HostHandle>,
    left: &mut Vec<noc_ops::Unfinished>,
) -> Result<(), Refused> {
    match (location, share(host).await) {
        (Location::Local(path), _) => {
            write_all(&LocalFs, path, bytes, (replace, atomic), left).await
        }
        (Location::Remote { path, .. }, Some(Some(fs))) => {
            write_all(&*fs, path, bytes, (replace, atomic), left).await
        }
        _ => Err(Refused::Failed(fl!("error-connection-closed").into())),
    }
}

pub(super) async fn write_all<V: Vfs>(
    vfs: &V,
    path: &V::Path,
    bytes: Vec<u8>,
    (replace, atomic): (bool, bool),
    left: &mut Vec<noc_ops::Unfinished>,
) -> Result<(), Refused> {
    match noc_ops::write(vfs, path, bytes, (replace, atomic), left).await {
        Ok(()) => Ok(()),
        Err(error) => Err(refused(vfs, None, path, error).await),
    }
}

/// Renames `from` to `to`, in the same directory, over a file there only if `replace`.
pub(super) async fn rename(
    from: &Location,
    to: &Location,
    replace: bool,
    host: Option<HostHandle>,
) -> Result<(), Refused> {
    match (from, to, share(host).await) {
        (Location::Local(from), Location::Local(to), _) => {
            rename_on(&LocalFs, from, to, replace).await
        }
        (
            Location::Remote { path: from, .. },
            Location::Remote { path: to, .. },
            Some(Some(fs)),
        ) => rename_on(&*fs, from, to, replace).await,
        _ => Err(Refused::Failed(fl!("error-connection-closed").into())),
    }
}

pub(super) async fn rename_on<V: Vfs>(
    vfs: &V,
    from: &V::Path,
    to: &V::Path,
    replace: bool,
) -> Result<(), Refused> {
    match noc_ops::rename(vfs, from, to, replace).await {
        Ok(()) => Ok(()),
        Err(error) => Err(refused(vfs, Some(from), to, error).await),
    }
}

/// Makes the symlink at `location` hold `text`, through the session of `host` if it is remote.
pub(super) async fn retarget(
    location: &Location,
    text: &[u8],
    host: Option<HostHandle>,
) -> Result<(), Reason> {
    match (location, share(host).await) {
        (Location::Local(path), _) => retarget_on(&LocalFs, path, text).await,
        (Location::Remote { path, .. }, Some(Some(fs))) => retarget_on(&*fs, path, text).await,
        _ => Err(fl!("error-connection-closed").into()),
    }
}

async fn retarget_on<V: Vfs>(vfs: &V, path: &V::Path, text: &[u8]) -> Result<(), Reason> {
    match noc_ops::retarget(vfs, path, text).await {
        Ok(()) => Ok(()),
        Err(error) => Err(match refused(vfs, None, path, error).await {
            Refused::Failed(reason) => reason,
            // A rename that replaces is refused only by a directory, which `refused` words.
            Refused::Taken(_) => fl!("error-already-exists").into(),
        }),
    }
}

/// Why the rename of `from`, or a write if `None`, to `to` failed with `error`.
async fn refused<V: Vfs>(
    vfs: &V,
    from: Option<&V::Path>,
    to: &V::Path,
    error: RenameError,
) -> Refused {
    match error {
        RenameError::Exists(FileKind::Dir) => Refused::Failed(fl!("rename-dir-exists").into()),
        RenameError::Exists(_) => taken(vfs, from, to).await,
        RenameError::LeftAside(error, name) => {
            let reason = describe::vfs_reason(&error);
            // The reason keeps its line breaks when sanitized, so the name loses its own here.
            let name = crate::tui::cells::sanitize(&name);
            let text = fl!("rename-left-aside", reason = reason.text, name = name);
            Refused::Failed(describe::Reason { text, ..reason })
        }
        RenameError::Vfs(error) => Refused::Failed(describe::vfs_reason(&error)),
    }
}

/// What the question about the name of `target`, which a file has, shows: what `source`, the
/// entry renamed, if any, and that file are, and a name free beside it; or why it cannot be
/// told.
pub(super) async fn taken<V: Vfs>(vfs: &V, source: Option<&V::Path>, target: &V::Path) -> Refused {
    let found = async {
        let source = match source {
            Some(source) => Some(vfs.symlink_metadata(source).await?),
            None => None,
        };
        let metadata = vfs.symlink_metadata(target).await?;
        let free = match (target.parent(), target.name()) {
            (Some(dir), Some(name)) => {
                let free = noc_ops::free_name(vfs, &dir, name).await?;
                free.name().unwrap_or_default().to_vec()
            }
            _ => Vec::new(),
        };
        Ok::<_, VfsError>(TakenFile {
            source,
            target: metadata,
            free,
        })
    };
    match found.await {
        Ok(taken) => Refused::Taken(Box::new(taken)),
        Err(error) => Refused::Failed(describe::vfs_reason(&error)),
    }
}

/// How a side of a copy reports its paths.
pub(super) type Report<'a, P> = &'a (dyn Fn(&P) -> Location + Send + Sync);

/// A copy job, which runs in a task of its own with the sessions of the hosts at its ends.
pub(super) struct CopyJob<'a> {
    pub(super) id: u64,
    pub(super) options: CopyOptions,
    pub(super) controls: Controls,
    pub(super) done: &'a mpsc::UnboundedSender<Done>,
}

fn local_endpoint() -> Endpoint<'static, LocalFs, Location> {
    Endpoint {
        vfs: &LocalFs,
        report: &|path: &PathBuf| Location::Local(path.clone()),
    }
}

impl Controls {
    /// Fetch one regular file for F4 or a comparison.
    pub(super) async fn download(
        self,
        id: u64,
        done: &mpsc::UnboundedSender<Done>,
        source: Location,
        host: HostLink,
        copy: &mut LocalTempFile,
    ) -> Done {
        let Location::Remote { host: name, path } = source else {
            return finished(id, None);
        };
        let fs = Rejoin::new(host);
        let there = remote_location(name);
        let from = Endpoint {
            vfs: &fs,
            report: &there,
        };
        let to = local_endpoint();
        let (events, incoming) = mpsc::unbounded_channel();
        let reporter = self.reporter(events);
        let work = async move {
            let mut reporter = reporter;
            noc_ops::copy_private(from, path, None, to, copy, &mut reporter).await
        };
        let (outcome, ()) = tokio::join!(work, forward(incoming, id, done, |path| path));
        finished(id, Some(outcome))
    }

    /// Publish an edited copy on its host or at the local path chosen in Save as.
    pub(super) async fn send_back(
        self,
        id: u64,
        done: &mpsc::UnboundedSender<Done>,
        edit: &mut EditCopy,
        host: Option<HostLink>,
        target: Location,
    ) -> Done {
        let before = match self.cancel.run_until_cancelled(edit.sending()).await {
            Some(Ok(before)) => before,
            Some(Err(reason)) => {
                return Done::Job {
                    id,
                    event: JobEvent::EditFailed(reason),
                };
            }
            None => return finished(id, None),
        };
        let local = host.is_none();
        let (events, incoming) = mpsc::unbounded_channel();
        let reporter = self.reporter(events);
        let source = edit.path().clone();
        let expected = &before.metadata;
        let aside = &mut edit.aside;
        let work = async move {
            let mut reporter = reporter;
            let from = local_endpoint();
            let outcome = match (host, target) {
                (None, Location::Local(path)) => {
                    let to = local_endpoint();
                    noc_ops::copy_edited(from, source, expected, to, path, &mut None, &mut reporter)
                        .await
                }
                (Some(link), Location::Remote { host, path }) => {
                    let to = Endpoint {
                        vfs: &Rejoin::new(link),
                        report: &remote_location(host),
                    };
                    noc_ops::copy_edited(from, source, expected, to, path, aside, &mut reporter)
                        .await
                }
                _ => return None,
            };
            Some(outcome)
        };
        let (outcome, ()) = tokio::join!(work, forward(incoming, id, done, |path| path));
        if outcome.is_some_and(|outcome| !outcome.aborted && outcome.skipped == 0) {
            edit.sent(before, &self.cancel, local).await;
        } else if !local {
            edit.unconfirmed = true;
            let aside = edit.aside.as_ref().map(|original| original.path().clone());
            return Done::Job {
                id,
                event: JobEvent::UploadFailed { aside },
            };
        }
        finished(id, outcome)
    }
}

impl CopyJob<'_> {
    /// Copies `sources`, all local or all on one host, to `target`, or moves them if the
    /// options remove sources; `hosts` lead to the hosts of the sources and of the target, if
    /// they are remote.
    pub(super) async fn run(
        self,
        sources: Vec<Location>,
        target: Location,
        (from, to): (Option<HostLink>, Option<HostLink>),
    ) -> Done {
        let (from, to) = (from.map(Rejoin::new), to.map(Rejoin::new));
        let mut local: Vec<PathBuf> = Vec::new();
        let mut remote = Vec::new();
        let mut source_host = String::new();
        for source in sources {
            match source {
                Location::Local(path) => local.push(path),
                Location::Remote { host, path } => {
                    source_host = host;
                    remote.push(path);
                }
            }
        }
        let on_host = |host: String| {
            move |path: &RemotePath| Location::Remote {
                host: host.clone(),
                path: path.clone(),
            }
        };
        let here = |path: &PathBuf| Location::Local(path.clone());
        match (from, to, target) {
            // Within one file system, a move renames, and neither goes over its source under a
            // name spelled otherwise.
            (None, None, Location::Local(target)) => {
                self.within(&LocalFs, local, target, &here).await
            }
            (Some(from), Some(_), Location::Remote { host, path }) if host == source_host => {
                let there = on_host(host);
                self.within(&from, remote, path, &there).await
            }
            (None, Some(to), Location::Remote { host, path }) => {
                let there = on_host(host);
                self.copy((&LocalFs, local, &here), (&to, path, &there))
                    .await
            }
            (Some(from), None, Location::Local(target)) => {
                let there = on_host(source_host);
                self.copy((&from, remote, &there), (&LocalFs, target, &here))
                    .await
            }
            (Some(from), Some(to), Location::Remote { host, path }) => {
                let (source, target) = (on_host(source_host), on_host(host));
                self.copy((&from, remote, &source), (&to, path, &target))
                    .await
            }
            _ => finished(self.id, None),
        }
    }

    /// Copies, or moves if the options remove sources, within one file system.
    async fn within<V: Vfs>(
        &self,
        vfs: &V,
        sources: Vec<V::Path>,
        target: V::Path,
        report: Report<'_, V::Path>,
    ) -> Done {
        let (events, incoming) = mpsc::unbounded_channel();
        let reporter = self.controls.reporter(events);
        let options = self.options;
        let work = async move {
            let mut reporter = reporter;
            let side = Endpoint { vfs, report };
            if options.remove_sources {
                noc_ops::move_within(side, sources, target, options, &mut reporter).await
            } else {
                noc_ops::copy_within(side, sources, target, options, &mut reporter).await
            }
        };
        let work = noc_ops::in_time(&self.controls.cancel, Box::pin(work));
        let (outcome, ()) = tokio::join!(work, forward(incoming, self.id, self.done, |path| path));
        finished(self.id, outcome)
    }

    async fn copy<A: Vfs, B: Vfs>(
        &self,
        (from, sources, from_report): (&A, Vec<A::Path>, Report<'_, A::Path>),
        (to, target, to_report): (&B, B::Path, Report<'_, B::Path>),
    ) -> Done {
        let (events, incoming) = mpsc::unbounded_channel();
        let reporter = self.controls.reporter(events);
        let options = self.options;
        let work = async move {
            let mut reporter = reporter;
            let from = Endpoint {
                vfs: from,
                report: from_report,
            };
            let to = Endpoint {
                vfs: to,
                report: to_report,
            };
            noc_ops::copy(from, sources, to, target, options, &mut reporter).await
        };
        let work = noc_ops::in_time(&self.controls.cancel, Box::pin(work));
        let (outcome, ()) = tokio::join!(work, forward(incoming, self.id, self.done, |path| path));
        finished(self.id, outcome)
    }
}
