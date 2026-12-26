//! Changing permissions and ownership of selected local entries.

use std::cmp::Reverse;
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};

use noc_vfs::{
    AttributeChange, FileKind, LocalDir, LocalDirReader, LocalFs, Metadata, Vfs as _, VfsError,
};

use crate::job::{Decision, Event, Outcome, Progress, Reporter, Step, Tally};
use crate::{ModeChange, Ownership};

mod recursive;

pub use recursive::{RecursiveChmod, chmod_recursive};

type Inode = (u64, u64);

/// One selected path and what it named when its attributes were shown.
#[derive(Debug, Clone)]
pub struct ChmodTarget {
    /// The path as selected, even when following a link.
    pub path: PathBuf,
    /// The file, directory or unfollowed link whose attributes may change.
    pub metadata: Metadata,
    /// The selected symlink itself, only when explicitly following it.
    pub link: Option<Metadata>,
    /// The name it resolved to at selection time, reserved against an overlapping walk.
    pub resolved: Option<PathBuf>,
}

#[derive(Clone, Copy)]
struct Applied {
    mode: u32,
    owner: Ownership,
}

impl ChmodTarget {
    fn change(
        &self,
        mode: ModeChange,
        owner: Ownership,
        follow_symlinks: bool,
    ) -> Option<(Inode, AttributeChange)> {
        let inode = self.metadata.inode?;
        self.metadata.permissions?;
        let mode = match self.metadata.kind {
            kind if kind.supports_chmod() => mode,
            FileKind::Symlink if !follow_symlinks && owner != Ownership::default() => {
                ModeChange::default()
            }
            _ => return None,
        };
        Some((inode, AttributeChange { mode, owner }))
    }

    // A change of ownership can clear special bits. Verify the result we read back, even
    // when the alias was discovered later and already shows another process's changes.
    fn check_alias(&mut self, applied: Applied) -> AttributeChange {
        self.metadata.permissions = Some(applied.mode);
        self.metadata.uid = applied.owner.uid;
        self.metadata.gid = applied.owner.gid;
        AttributeChange::default()
    }
}

/// Change each inode once, without descending into directories. Each path that checks out with
/// the resulting attributes counts as done, including aliases. Unfollowed links take only
/// ownership changes. Skip entries without a known type, local identity or mode.
pub async fn chmod(
    mut targets: Vec<ChmodTarget>,
    change: ModeChange,
    owner: Ownership,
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
    let mut opened = HashMap::new();
    let order = dirs.total > 0
        && (owner != Ownership::default() || change.mask & !change.value & 0o111 != 0)
        && targets
            .iter()
            .any(|t| t.link.is_some() || t.metadata.kind == FileKind::Symlink);
    if order
        && files_first(&mut targets, dirs.total, reporter, &mut opened)
            .await
            .is_err()
    {
        outcome.aborted = true;
        return outcome;
    }
    for (index, mut target) in targets.into_iter().enumerate() {
        if reporter.cancelled().await {
            outcome.aborted = true;
            break;
        }
        progress(reporter, &target.path, outcome, items_total, dirs);
        dirs.done += u64::from(target.metadata.kind == FileKind::Dir);
        let Some((inode, mut request)) = target.change(change, owner, target.link.is_some()) else {
            outcome.skipped += 1;
            continue;
        };
        match handled.get(&inode) {
            Some(Some(applied)) => request = target.check_alias(*applied),
            Some(None) => {
                outcome.skipped += 1;
                continue;
            }
            None => {}
        }
        let attempt = match opened.remove(&index) {
            None => set(reporter, At::Name(None), &target, request).await,
            Some(Some(dir)) => set(reporter, At::Pinned(&dir), &target, request).await,
            Some(None) => Ok(None),
        };
        let Ok(result) = attempt else {
            outcome.aborted = true;
            break;
        };
        handled.entry(inode).or_insert(result);
        if result.is_some() {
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
    // A completed chown still needs reporting if Abort arrived during the write.
    let retryable = !matches!(error, VfsError::OwnershipChanged(_));
    if retryable && reporter.cancel.is_cancelled() {
        return Err(Aborted);
    }
    // A changed identity fails the attribute check even on the way into a directory.
    let step = if matches!(error, VfsError::Changed(_)) {
        Step::SetAttributes
    } else {
        step
    };
    match reporter.ask(path.to_owned(), step, error).await {
        Decision::Retry if retryable && !reporter.cancelled().await => Ok(true),
        Decision::Skip => Ok(false),
        Decision::Retry | Decision::Abort => Err(Aborted),
    }
}

enum At<'a> {
    Name(Option<&'a LocalDir>),
    Pinned(&'a LocalDir),
    Open(&'a LocalDirReader),
}

async fn set(
    reporter: &mut Reporter<PathBuf>,
    at: At<'_>,
    target: &ChmodTarget,
    change: AttributeChange,
) -> Result<Option<Applied>, Aborted> {
    let cancel = reporter.cancel.clone();
    let result = retry(reporter, &target.path, Step::SetAttributes, || async {
        let cancel = cancel.clone();
        let check = move || crate::rename::check_stop(Some(&cancel));
        match at {
            At::Name(parent) => {
                LocalFs
                    .change_attributes_in(
                        parent,
                        &target.path,
                        &target.metadata,
                        target.link.as_ref(),
                        change,
                        check,
                    )
                    .await
            }
            At::Pinned(dir) => {
                dir.change_attributes(&target.path, &target.metadata, change, check)
                    .await
            }
            At::Open(dir) => {
                dir.change_attributes(&target.path, &target.metadata, change, check)
                    .await
            }
        }
    })
    .await?;
    Ok(result.map(|mode| Applied {
        mode,
        owner: Ownership {
            uid: change.owner.uid.or(target.metadata.uid),
            gid: change.owner.gid.or(target.metadata.gid),
        },
    }))
}

/// A symlink can pass through another selected directory about to lose search permission.
/// Use resolved paths only for ordering. Check every original name before changing its target.
async fn files_first(
    targets: &mut [ChmodTarget],
    dirs: u64,
    reporter: &mut Reporter<PathBuf>,
    opened: &mut HashMap<usize, Option<LocalDir>>,
) -> Result<(), Aborted> {
    let mut depths = HashMap::new();
    let mut via = HashMap::new();
    let mut parents = HashSet::new();
    if dirs > 1 {
        for target in targets.iter().filter(|t| t.metadata.kind == FileKind::Dir) {
            if reporter.cancelled().await {
                return Err(Aborted);
            }
            let expected = target.link.as_ref().unwrap_or(&target.metadata);
            if let Ok(ids) = LocalFs.chmod_parents(None, &target.path, expected).await
                && !ids.is_empty()
            {
                parents.extend(ids.iter().copied());
                via.insert(target.path.clone(), ids);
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
        let parent = dir
            && target
                .metadata
                .inode
                .is_some_and(|id| parents.contains(&id));
        (dir, parent, Reverse(depth), dir && target.link.is_none())
    });
    if via.is_empty() {
        return Ok(());
    }
    // Two links can pass through each other's targets. Open only the names at risk.
    let mut earlier = HashSet::new();
    let mut pinned: HashMap<Inode, LocalDir> = HashMap::new();
    for (index, target) in targets.iter().enumerate() {
        let (FileKind::Dir, Some(inode)) = (target.metadata.kind, target.metadata.inode) else {
            continue;
        };
        if let Some(ids) = via.get(&target.path)
            && ids.iter().any(|id| earlier.contains(id))
        {
            if reporter.cancelled().await {
                return Err(Aborted);
            }
            let dir = match pinned.entry(inode) {
                std::collections::hash_map::Entry::Occupied(entry) => {
                    set(reporter, At::Name(None), target, AttributeChange::default())
                        .await?
                        .map(|_| entry.get().clone())
                }
                std::collections::hash_map::Entry::Vacant(entry) => {
                    retry(reporter, &target.path, Step::SetAttributes, || {
                        LocalFs.pin_chmod_dir(&target.path, &target.metadata, target.link.as_ref())
                    })
                    .await?
                    .map(|dir| entry.insert(dir).clone())
                }
            };
            opened.insert(index, dir);
        }
        earlier.insert(inode);
    }
    Ok(())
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
        owner: Ownership,
        mut answer: impl FnMut(&Path, VfsError) -> Decision,
    ) -> (Outcome, Vec<Progress<PathBuf>>) {
        let (events, incoming) = mpsc::unbounded_channel();
        let job = async move {
            let mut reporter = Reporter::new(events, CancellationToken::new());
            chmod(targets, change, owner, &mut reporter).await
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
    async fn aliases_unchanged_modes_and_fifos_count_as_done_but_unfollowed_links_are_skipped() {
        let root = tempfile::tempdir().unwrap();
        let path = |name: &str| root.path().join(name);
        let first = file(path("file"), 0o600);
        fs::hard_link(&first.path, path("hard")).unwrap();
        symlink("file", path("link")).unwrap();
        fs::create_dir(path("dir")).unwrap();
        fs::set_permissions(path("dir"), fs::Permissions::from_mode(0o700)).unwrap();
        testing::mkfifo(&path("fifo"));
        fs::set_permissions(path("fifo"), fs::Permissions::from_mode(0o600)).unwrap();
        let targets = vec![
            first,
            target(path("hard")),
            followed(path("link")),
            target(path("dir")),
            target(path("fifo")),
            target(path("link")),
            file(path("ready"), 0o644),
        ];
        let (outcome, reports) = run(targets, GROUP_READ, Ownership::default(), |path, error| {
            panic!("{path:?}: {error}")
        })
        .await;
        assert_eq!(
            (outcome.done, outcome.skipped, outcome.aborted),
            (6, 1, false)
        );
        assert_eq!(target(path("file")).metadata.permissions, Some(0o640));
        assert_eq!(target(path("dir")).metadata.permissions, Some(0o740));
        assert_eq!(target(path("fifo")).metadata.permissions, Some(0o640));
        assert_eq!(target(path("ready")).metadata.permissions, Some(0o644));
        assert_eq!(fs::read(path("hard")).unwrap(), b"contents");
        assert_eq!(reports.len(), 7);
        assert_eq!(reports[2].current, path("link"));
        let last = &reports[6];
        assert_eq!((last.items_done, last.items_total), (6, 7));
        assert_eq!(last.dirs, Some(Tally { done: 1, total: 1 }));
        assert_eq!((last.skipped, last.errors), (1, 0));
    }

    #[tokio::test]
    async fn ownership_only_checks_file_aliases_before_directories_with_the_final_attributes() {
        let root = tempfile::tempdir().unwrap();
        let path = |name: &str| root.path().join(name);
        fs::create_dir(path("dir")).unwrap();
        let first = file(path("dir/file"), 0o600);
        symlink("dir/file", path("alias")).unwrap();
        let mut alias = followed(path("alias"));
        let owner = Ownership {
            uid: first.metadata.uid,
            gid: first.metadata.gid,
        };
        // Simulate a pre-chown snapshot with setuid still set, without needing root.
        alias.metadata.permissions = Some(0o4600);
        alias.metadata.uid = owner.uid.map(|uid| uid ^ 1);
        alias.metadata.gid = owner.gid.map(|gid| gid ^ 1);
        let targets = vec![target(path("dir")), first, alias];
        let (outcome, reports) = run(targets, ModeChange::default(), owner, |path, error| {
            panic!("{path:?}: {error}")
        })
        .await;
        assert_eq!((outcome.done, outcome.skipped), (3, 0));
        assert_eq!(reports[2].current, path("dir"));
        assert_eq!(target(path("dir/file")).metadata.permissions, Some(0o600));
    }

    #[tokio::test]
    async fn unfollowed_links_take_only_ownership_even_when_dangling_and_reject_replacements() {
        let root = tempfile::tempdir().unwrap();
        let path = |name: &str| root.path().join(name);
        let outside = file(path("outside"), 0o600);
        symlink("outside", path("link")).unwrap();
        symlink("missing", path("broken")).unwrap();
        symlink("outside", path("replaced")).unwrap();
        let link = target(path("link"));
        let mode = link.metadata.permissions;
        let owner = Ownership {
            uid: None,
            gid: link.metadata.gid,
        };
        let change = ModeChange {
            mask: 0o777,
            value: 0o640,
        };
        let targets = vec![link, target(path("broken")), target(path("replaced"))];
        fs::rename(path("replaced"), path("old")).unwrap();
        symlink("outside", path("replaced")).unwrap();
        let (outcome, _) = run(targets, change, owner, |at, error| {
            assert_eq!(at, path("replaced"));
            assert_matches!(error, VfsError::Changed(_));
            Decision::Skip
        })
        .await;
        assert_eq!((outcome.done, outcome.skipped), (2, 1));
        assert_eq!(target(path("link")).metadata.permissions, mode);
        assert_eq!(target(outside.path).metadata.permissions, Some(0o600));
    }

    #[tokio::test]
    async fn a_retry_after_a_partial_ownership_change_stops_the_job() {
        let (events, incoming) = mpsc::unbounded_channel();
        let job = async move {
            let mut reporter = Reporter::new(events, CancellationToken::new());
            let denied = VfsError::PermissionDenied("file".to_owned(), None);
            again(
                &mut reporter,
                Path::new("file"),
                Step::SetAttributes,
                VfsError::OwnershipChanged(Box::new(denied)),
            )
            .await
        };
        let replies = listen(incoming, |_, step, error| {
            assert_eq!(step, Step::SetAttributes);
            assert_matches!(error, VfsError::OwnershipChanged(_));
            Decision::Retry
        });
        assert!(tokio::join!(job, replies).0.is_err());
    }

    #[tokio::test(start_paused = true)]
    async fn abort_during_a_write_reports_changed_ownership_without_waiting_for_an_answer() {
        let (events, mut incoming) = mpsc::unbounded_channel();
        let cancel = CancellationToken::new();
        let mut reporter = Reporter::new(events, cancel.clone());
        let path = Path::new("entry");
        let write = retry(&mut reporter, path, Step::SetAttributes, || async {
            cancel.cancel();
            let cause = VfsError::Io(std::io::Error::from_raw_os_error(13));
            Err::<(), _>(VfsError::OwnershipChanged(Box::new(cause)))
        });
        let result = tokio::time::timeout(Duration::from_secs(1), write).await;
        assert!(result.unwrap().is_err());
        let Event::Failed {
            path: changed,
            step,
            error,
            reply,
        } = incoming.try_recv().unwrap()
        else {
            panic!("expected the partial change");
        };
        assert_eq!(changed, path);
        assert_eq!(step, Step::SetAttributes);
        assert_eq!(error.code(), Some(noc_vfs::Code::Os(13)));
        assert_matches!(error, VfsError::OwnershipChanged(_));
        assert!(reply.is_closed());
        assert!(incoming.is_empty());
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
        let (outcome, reports) =
            run(targets, change, Ownership::default(), |_, _| Decision::Skip).await;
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
        let (outcome, reports) =
            run(targets, change, Ownership::default(), |_, _| Decision::Skip).await;
        fs::set_permissions(path("d"), fs::Permissions::from_mode(0o700)).unwrap();
        assert_eq!(reports[0].current, path("link"));
        assert_eq!(outcome.done, 2);
        assert_eq!(target(path("e")).metadata.permissions, Some(0o600));
    }

    #[tokio::test]
    async fn selected_links_can_pass_through_another_target_even_in_both_directions() {
        for mutual in [false, true] {
            let root = tempfile::tempdir().unwrap();
            let path = |name: &str| root.path().join(name);
            for name in ["gate", "tree"] {
                fs::create_dir(path(name)).unwrap();
                fs::set_permissions(path(name), fs::Permissions::from_mode(0o700)).unwrap();
            }
            symlink("../tree", path("gate/next")).unwrap();
            symlink("../gate", path("tree/back")).unwrap();
            symlink(if mutual { "tree/back" } else { "gate" }, path("a")).unwrap();
            symlink("gate/next", path("b")).unwrap();
            let targets = vec![followed(path("a")), followed(path("b"))];
            let change = ModeChange {
                mask: 0o111,
                value: 0,
            };
            let (outcome, _) =
                run(targets, change, Ownership::default(), |_, _| Decision::Skip).await;
            let modes = ["gate", "tree"].map(|name| {
                let mode = target(path(name)).metadata.permissions;
                fs::set_permissions(path(name), fs::Permissions::from_mode(0o700)).unwrap();
                mode
            });
            assert_eq!((outcome.done, outcome.skipped), (2, 0), "mutual: {mutual}");
            assert_eq!(modes, [Some(0o600); 2]);
        }
    }

    #[tokio::test]
    async fn an_alias_ending_in_dot_still_needs_search_permission_on_its_target() {
        let root = tempfile::tempdir().unwrap();
        let path = |name: &str| root.path().join(name);
        fs::create_dir(path("tree")).unwrap();
        fs::set_permissions(path("tree"), fs::Permissions::from_mode(0o700)).unwrap();
        symlink("tree", path("a")).unwrap();
        symlink("tree/.", path("b")).unwrap();
        symlink("a/./", path("c")).unwrap();
        let targets = ["a", "b", "c"].map(|name| followed(path(name)));
        let change = ModeChange {
            mask: 0o111,
            value: 0,
        };
        let (outcome, _) = run(targets.into(), change, Ownership::default(), |_, _| {
            Decision::Skip
        })
        .await;
        let mode = target(path("tree")).metadata.permissions;
        fs::set_permissions(path("tree"), fs::Permissions::from_mode(0o700)).unwrap();
        assert_eq!((outcome.done, outcome.skipped), (3, 0));
        assert_eq!(mode, Some(0o600));
    }

    #[tokio::test]
    async fn mutually_dependent_names_share_one_pinned_handle_for_each_directory() {
        let root = tempfile::tempdir().unwrap();
        let path = |name: &str| root.path().join(name);
        fs::create_dir(path("gate")).unwrap();
        fs::create_dir(path("tree")).unwrap();
        symlink("../tree", path("gate/next")).unwrap();
        symlink("../gate", path("tree/back")).unwrap();
        symlink("tree/back", path("a")).unwrap();
        let mut targets = vec![followed(path("a"))];
        for i in 0..100 {
            let alias = path(&format!("b{i}"));
            symlink("gate/next", &alias).unwrap();
            targets.push(followed(alias));
        }
        let change = ModeChange {
            mask: 0o111,
            value: 0,
        };
        let (outcome, _) = run(targets, change, Ownership::default(), |_, _| Decision::Skip).await;
        for dir in ["gate", "tree"] {
            fs::set_permissions(path(dir), fs::Permissions::from_mode(0o700)).unwrap();
        }
        assert_eq!((outcome.done, outcome.skipped), (101, 0));
    }

    #[cfg(target_os = "linux")]
    #[tokio::test]
    async fn selection_can_pin_a_searchable_directory_without_read_permission() {
        let root = tempfile::tempdir().unwrap();
        let path = |name: &str| root.path().join(name);
        fs::create_dir(path("gate")).unwrap();
        fs::create_dir(path("tree")).unwrap();
        symlink("../tree", path("gate/next")).unwrap();
        symlink("../gate", path("tree/back")).unwrap();
        symlink("tree/back", path("a")).unwrap();
        symlink("gate/next", path("b")).unwrap();
        let unreadable = path("tree");
        fs::set_permissions(&unreadable, fs::Permissions::from_mode(0o111)).unwrap();
        let targets = vec![followed(path("a")), followed(path("b"))];
        let change = ModeChange {
            mask: 0o777,
            value: 0o600,
        };
        let (outcome, _) = run(targets, change, Ownership::default(), |_, _| Decision::Skip).await;
        let mode = target(unreadable.clone()).metadata.permissions;
        for dir in ["gate", "tree"] {
            fs::set_permissions(path(dir), fs::Permissions::from_mode(0o700)).unwrap();
        }
        assert_eq!(outcome.done, 2);
        assert_eq!(mode, Some(0o600));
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
        let (outcome, reports) = run(targets, GROUP_READ, Ownership::default(), |at, error| {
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
        let mut job = std::pin::pin!(chmod(
            targets,
            GROUP_READ,
            Ownership::default(),
            &mut reporter
        ));
        let held = tokio::time::timeout(Duration::from_secs(1), &mut job).await;
        assert!(held.is_err());
        cancel.cancel();
        assert!(job.await.aborted);
        assert_eq!(target(path).metadata.permissions, Some(0o600));
    }
}
