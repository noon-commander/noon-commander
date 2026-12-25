//! Changing permissions of selected local files and directories.

use std::cmp::Reverse;
use std::collections::HashMap;
use std::path::{Path, PathBuf};

use noc_vfs::{FileKind, LocalDir, LocalFs, Metadata, Vfs as _, VfsError};

use crate::job::{Decision, Event, Outcome, Progress, Reporter, Step, Tally};

mod recursive;

pub use recursive::{RecursiveChmod, chmod_recursive};

/// One selected path and what it named when its permissions were shown.
#[derive(Debug, Clone)]
pub struct ChmodTarget {
    /// The path as selected, even when following a link.
    pub path: PathBuf,
    /// The regular file or directory whose permissions may change.
    pub metadata: Metadata,
    /// The selected symlink itself, only when explicitly following it.
    pub link: Option<Metadata>,
    /// The name it resolved to at selection time, reserved against an overlapping walk.
    pub resolved: Option<PathBuf>,
}

/// Replace the permission bits in `mask` with those in `value`, keeping the others.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ModeChange {
    pub mask: u32,
    pub value: u32,
}

impl ModeChange {
    pub fn apply(self, mode: u32) -> u32 {
        ((mode & !self.mask) | (self.value & self.mask)) & 0o7777
    }
}

/// Change each inode once, without descending into directories. Each path that checks out with
/// the requested permissions counts as done, including aliases and entries already in that mode.
/// Skip special files and entries without a local identity or a known mode.
pub async fn chmod(
    mut targets: Vec<ChmodTarget>,
    change: ModeChange,
    reporter: &mut Reporter<PathBuf>,
) -> Outcome {
    let items_total = targets.len() as u64;
    let mut dirs = Tally {
        done: 0,
        total: targets
            .iter()
            .filter(|target| target.metadata.kind == FileKind::Dir)
            .count() as u64,
    };
    let mut outcome = Outcome::default();
    let mut handled = HashMap::new();
    if dirs.total > 0
        && change.mask & !change.value & 0o111 != 0
        && targets.iter().any(|t| t.link.is_some())
    {
        files_first(&mut targets, dirs.total, reporter).await;
    }
    for mut target in targets {
        if reporter.cancelled().await {
            outcome.aborted = true;
            break;
        }
        progress(reporter, &target.path, outcome, items_total, dirs);
        let metadata = &mut target.metadata;
        dirs.done += u64::from(metadata.kind == FileKind::Dir);
        let (FileKind::File | FileKind::Dir, Some(inode), Some(mode)) =
            (metadata.kind, metadata.inode, metadata.permissions)
        else {
            outcome.skipped += 1;
            continue;
        };
        let requested = change.apply(mode);
        match handled.get(&inode) {
            // Verify the alias against our own change, even if it made the file unreadable.
            Some(true) => metadata.permissions = Some(requested),
            Some(false) => {
                outcome.skipped += 1;
                continue;
            }
            None => {}
        }
        let Ok(done) = set(reporter, None, &target, requested).await else {
            outcome.aborted = true;
            break;
        };
        handled.entry(inode).or_insert(done);
        if done {
            outcome.done += 1;
        } else {
            outcome.skipped += 1;
        }
    }
    outcome
}

fn progress(
    reporter: &Reporter<PathBuf>,
    path: &Path,
    outcome: Outcome,
    items_total: u64,
    dirs: Tally,
) {
    reporter.report(Event::Progress(Progress {
        current: path.to_owned(),
        target: None,
        items_done: outcome.done + outcome.skipped,
        items_total,
        dirs: Some(dirs),
        skipped: outcome.skipped,
        errors: reporter.errors(),
        bytes_done: 0,
        bytes_total: 0,
        bytes_copied: 0,
        file: None,
    }));
}

struct Aborted;

async fn retry<T, F: Future<Output = Result<T, VfsError>>>(
    reporter: &mut Reporter<PathBuf>,
    path: &Path,
    step: Step,
    mut operation: impl FnMut() -> F,
) -> Result<Option<T>, Aborted> {
    loop {
        let error = match operation().await {
            Ok(value) => return Ok(Some(value)),
            Err(error) => error,
        };
        if !again(reporter, path, step, error).await? {
            return Ok(None);
        }
    }
}

async fn again(
    reporter: &mut Reporter<PathBuf>,
    path: &Path,
    step: Step,
    error: VfsError,
) -> Result<bool, Aborted> {
    if reporter.cancel.is_cancelled() {
        return Err(Aborted);
    }
    // A changed identity is a failed chmod precondition even on the way into a directory.
    let step = if matches!(error, VfsError::Changed(_)) {
        Step::SetAttributes
    } else {
        step
    };
    match reporter.ask(path.to_owned(), step, error).await {
        Decision::Retry if !reporter.cancelled().await => Ok(true),
        Decision::Skip => Ok(false),
        Decision::Retry | Decision::Abort => Err(Aborted),
    }
}

async fn set(
    reporter: &mut Reporter<PathBuf>,
    parent: Option<&LocalDir>,
    target: &ChmodTarget,
    requested: u32,
) -> Result<bool, Aborted> {
    let cancel = reporter.cancel.clone();
    let result = retry(reporter, &target.path, Step::SetAttributes, || {
        let cancel = cancel.clone();
        LocalFs.chmod_in(
            parent,
            &target.path,
            &target.metadata,
            target.link.as_ref(),
            requested,
            move || crate::rename::check_stop(Some(&cancel)),
        )
    })
    .await?;
    Ok(result.is_some())
}

/// A symlink can lead into another selected directory about to lose search permission. Use
/// resolved paths only for ordering. Each attempt still checks the original name and handle.
async fn files_first(targets: &mut [ChmodTarget], dirs: u64, reporter: &Reporter<PathBuf>) {
    let mut depths = HashMap::new();
    if dirs > 1 {
        for target in targets.iter().filter(|t| t.metadata.kind == FileKind::Dir) {
            if reporter.cancelled().await {
                return;
            }
            if let Some(inode) = target.metadata.inode
                && let Ok(path) = LocalFs.canonicalize(&target.path).await
            {
                depths.insert(inode, path.components().count());
            }
        }
    }
    targets.sort_by_key(|target| {
        let dir = target.metadata.kind == FileKind::Dir;
        let depth = target.metadata.inode.and_then(|id| depths.get(&id));
        // A link to a sibling can still pass through a directly selected directory.
        (dir, Reverse(depth), dir && target.link.is_none())
    });
}

#[cfg(test)]
mod tests {
    use std::assert_matches;
    use std::fs;
    use std::os::unix::fs::{PermissionsExt as _, symlink};
    use std::path::Path;
    use std::time::Duration;

    use noc_vfs::VfsError;
    use tokio::sync::{mpsc, watch};
    use tokio_util::sync::CancellationToken;

    use super::*;
    use crate::{Resolution, testing};

    mod recursive;

    const GROUP_READ: ModeChange = ModeChange {
        mask: 0o040,
        value: 0o040,
    };

    fn target(path: PathBuf) -> ChmodTarget {
        ChmodTarget {
            metadata: Metadata::from(&fs::symlink_metadata(&path).unwrap()),
            path,
            link: None,
            resolved: None,
        }
    }

    fn file(path: PathBuf, mode: u32) -> ChmodTarget {
        fs::write(&path, "contents").unwrap();
        fs::set_permissions(&path, fs::Permissions::from_mode(mode)).unwrap();
        target(path)
    }

    fn followed(path: PathBuf) -> ChmodTarget {
        let mut selected = target(path);
        selected.link = Some(selected.metadata);
        selected.resolved = Some(fs::canonicalize(&selected.path).unwrap());
        selected.metadata = Metadata::from(&fs::metadata(&selected.path).unwrap());
        selected
    }

    async fn run(
        targets: Vec<ChmodTarget>,
        change: ModeChange,
        mut answer: impl FnMut(&Path, VfsError) -> Decision,
    ) -> (Outcome, Vec<Progress<PathBuf>>) {
        let (events, incoming) = mpsc::unbounded_channel();
        let job = async move {
            let mut reporter = Reporter::new(events, CancellationToken::new());
            chmod(targets, change, &mut reporter).await
        };
        let reports = listen(incoming, |path, step, error| {
            assert_eq!(step, Step::SetAttributes);
            answer(path, error)
        });
        tokio::join!(job, reports)
    }

    async fn listen(
        mut incoming: mpsc::UnboundedReceiver<Event<PathBuf>>,
        mut answer: impl FnMut(&Path, Step, VfsError) -> Decision,
    ) -> Vec<Progress<PathBuf>> {
        let mut reports = Vec::new();
        while let Some(event) = incoming.recv().await {
            match event {
                Event::Progress(progress) => reports.push(progress),
                Event::Failed {
                    path,
                    step,
                    error,
                    reply,
                } => {
                    let decision = answer(&path, step, error);
                    reply.send(Resolution::once(decision)).unwrap();
                }
                other => panic!("unexpected event: {other:?}"),
            }
        }
        reports
    }

    #[test]
    fn only_the_masked_permission_bits_change() {
        let change = ModeChange {
            mask: 0o4100,
            value: 0o100_177,
        };
        assert_eq!(change.apply(0o106_640), 0o2740);
        let all = ModeChange {
            mask: u32::MAX,
            value: 0o107_641,
        };
        assert_eq!(all.apply(0), 0o7641);
    }

    #[tokio::test]
    async fn aliases_and_unchanged_modes_count_as_done_and_special_entries_are_skipped() {
        let root = tempfile::tempdir().unwrap();
        let path = |name: &str| root.path().join(name);
        let first = file(path("file"), 0o600);
        fs::hard_link(&first.path, path("hard")).unwrap();
        symlink("file", path("link")).unwrap();
        fs::create_dir(path("dir")).unwrap();
        fs::set_permissions(path("dir"), fs::Permissions::from_mode(0o700)).unwrap();
        testing::mkfifo(&path("fifo"));
        let targets = vec![
            first,
            target(path("hard")),
            followed(path("link")),
            target(path("dir")),
            target(path("fifo")),
            target(path("link")),
            file(path("ready"), 0o644),
        ];
        let (outcome, reports) = run(targets, GROUP_READ, |path, error| {
            panic!("{path:?}: {error}")
        })
        .await;
        assert_eq!(
            (outcome.done, outcome.skipped, outcome.aborted),
            (5, 2, false)
        );
        assert_eq!(target(path("file")).metadata.permissions, Some(0o640));
        assert_eq!(target(path("dir")).metadata.permissions, Some(0o740));
        assert_eq!(target(path("ready")).metadata.permissions, Some(0o644));
        assert_eq!(fs::read(path("hard")).unwrap(), b"contents");
        assert_eq!(reports.len(), 7);
        assert_eq!(reports[2].current, path("link"));
        let last = &reports[6];
        assert_eq!((last.items_done, last.items_total), (6, 7));
        assert_eq!(last.dirs, Some(Tally { done: 1, total: 1 }));
        assert_eq!((last.skipped, last.errors), (2, 0));
    }

    #[tokio::test]
    async fn files_and_nested_directory_aliases_go_before_removing_search_permission() {
        let root = tempfile::tempdir().unwrap();
        let path = |name: &str| root.path().join(name);
        for dir in ["dir", "dir/sub"] {
            fs::create_dir(path(dir)).unwrap();
            fs::set_permissions(path(dir), fs::Permissions::from_mode(0o700)).unwrap();
        }
        let file = file(path("dir/sub/file"), 0o700);
        symlink("dir", path("parent")).unwrap();
        symlink("dir/sub", path("child")).unwrap();
        symlink("dir/sub/file", path("link")).unwrap();
        let targets = vec![
            target(path("dir")),
            followed(path("parent")),
            followed(path("child")),
            followed(path("link")),
        ];
        let change = ModeChange {
            mask: 0o777,
            value: 0o600,
        };
        let (outcome, reports) = run(targets, change, |_, _| Decision::Skip).await;
        for dir in ["dir", "dir/sub"] {
            let mode = target(path(dir)).metadata.permissions;
            fs::set_permissions(path(dir), fs::Permissions::from_mode(0o700)).unwrap();
            assert_eq!(mode, Some(0o600));
        }
        assert_eq!(reports[0].current, path("link"));
        assert_eq!(reports[1].current, path("child"));
        assert_eq!(outcome.done, 4);
        assert_eq!(target(file.path).metadata.permissions, Some(0o600));
    }

    #[tokio::test]
    async fn a_link_through_a_sibling_directory_keeps_access_to_its_target() {
        let root = tempfile::tempdir().unwrap();
        let path = |name: &str| root.path().join(name);
        for dir in ["d", "e"] {
            fs::create_dir(path(dir)).unwrap();
            fs::set_permissions(path(dir), fs::Permissions::from_mode(0o700)).unwrap();
        }
        symlink("../e", path("d/next")).unwrap();
        symlink("d/next", path("link")).unwrap();
        let targets = vec![target(path("d")), followed(path("link"))];
        let change = ModeChange {
            mask: 0o111,
            value: 0,
        };
        let (outcome, reports) = run(targets, change, |_, _| Decision::Skip).await;
        fs::set_permissions(path("d"), fs::Permissions::from_mode(0o700)).unwrap();
        assert_eq!(reports[0].current, path("link"));
        assert_eq!(outcome.done, 2);
        assert_eq!(target(path("e")).metadata.permissions, Some(0o600));
    }

    #[tokio::test]
    async fn retry_rechecks_the_original_mode_skip_covers_aliases_and_abort_stops_the_job() {
        let root = tempfile::tempdir().unwrap();
        let path = |name: &str| root.path().join(name);
        let retry = file(path("retry"), 0o600);
        let skip = file(path("skip"), 0o600);
        fs::hard_link(&skip.path, path("alias")).unwrap();
        let targets = vec![
            retry,
            skip,
            target(path("alias")),
            file(path("abort"), 0o600),
            file(path("later"), 0o600),
        ];
        for name in ["retry", "skip"] {
            fs::set_permissions(path(name), fs::Permissions::from_mode(0o400)).unwrap();
        }
        fs::remove_file(path("abort")).unwrap();
        let (outcome, reports) = run(targets, GROUP_READ, |at, error| {
            if at == path("retry") {
                assert_matches!(error, VfsError::Changed(_));
                fs::set_permissions(at, fs::Permissions::from_mode(0o600)).unwrap();
                Decision::Retry
            } else if at == path("skip") {
                assert_matches!(error, VfsError::Changed(_));
                Decision::Skip
            } else {
                assert_eq!(at, path("abort"));
                assert_matches!(error, VfsError::NotFound(..));
                Decision::Abort
            }
        })
        .await;
        assert_eq!(
            (outcome.done, outcome.skipped, outcome.aborted),
            (1, 2, true)
        );
        assert_eq!(target(path("retry")).metadata.permissions, Some(0o640));
        assert_eq!(target(path("skip")).metadata.permissions, Some(0o400));
        assert_eq!(target(path("later")).metadata.permissions, Some(0o600));
        assert_eq!((reports[3].skipped, reports[3].errors), (2, 1));
    }

    #[tokio::test(start_paused = true)]
    async fn cancellation_while_paused_leaves_the_file_untouched() {
        let root = tempfile::tempdir().unwrap();
        let path = root.path().join("file");
        let targets = vec![file(path.clone(), 0o600)];
        let (events, _incoming) = mpsc::unbounded_channel();
        let (_pause, paused) = watch::channel(true);
        let cancel = CancellationToken::new();
        let mut reporter = Reporter::new(events, cancel.clone()).paused_by(paused);
        let mut job = std::pin::pin!(chmod(targets, GROUP_READ, &mut reporter));
        let held = tokio::time::timeout(Duration::from_secs(1), &mut job).await;
        assert!(held.is_err());
        cancel.cancel();
        assert!(job.await.aborted);
        assert_eq!(target(path).metadata.permissions, Some(0o600));
    }
}
