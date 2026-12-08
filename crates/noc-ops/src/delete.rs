//! Deleting files and directory trees.

use noc_vfs::{FileKind, Vfs, VfsError, VfsPath as _};

use crate::job::{Decision, Event, Outcome, Progress, Reporter, Step, Tally, file_size};

/// An entry to remove, found while counting.
struct Item<P> {
    path: P,
    dir: bool,
    /// Its bytes, if it is a file.
    size: u64,
    /// The directory it is in, unless it is a target.
    parent: Option<usize>,
    /// Stays: it could not be read, or something in it stays.
    kept: bool,
}

/// Why counting or removing stopped early.
struct Aborted;

/// Deletes `targets`: files, symlinks (never what they point to), and directories with
/// everything in them. It counts the entries and the bytes of the files first, so that progress
/// has totals, then removes the deepest ones first, each in its directory opened from the
/// target down without following a symlink: a directory swapped for one meanwhile keeps what
/// that leads to. When an operation fails it asks `reporter` what to do; a directory that keeps
/// an entry is left alone. Entries that are already gone count as deleted.
pub async fn delete<V: Vfs>(
    vfs: &V,
    targets: Vec<V::Path>,
    reporter: &mut Reporter<V::Path>,
) -> Outcome {
    let mut outcome = Outcome::default();
    let mut items = Vec::new();
    if scan(vfs, targets, reporter, &mut items, &mut outcome)
        .await
        .is_err()
        || remove(vfs, reporter, &mut items, &mut outcome)
            .await
            .is_err()
    {
        outcome.aborted = true;
    }
    outcome
}

/// Lists the trees under `targets` into `items`, parents before what they hold, reporting how
/// many entries it has found, the directories among them, and their bytes, after each target and
/// each directory. Symlinks are entries of their own: listings report them without following
/// them.
async fn scan<V: Vfs>(
    vfs: &V,
    targets: Vec<V::Path>,
    reporter: &mut Reporter<V::Path>,
    items: &mut Vec<Item<V::Path>>,
    outcome: &mut Outcome,
) -> Result<(), Aborted> {
    let mut dirs = Vec::new();
    let (mut found_dirs, mut bytes) = (0, 0);
    for path in targets {
        let metadata = loop {
            if reporter.cancelled().await {
                return Err(Aborted);
            }
            match vfs.symlink_metadata(&path).await {
                Ok(metadata) => break Some(metadata),
                Err(VfsError::NotFound(..)) => break None,
                Err(error) => match reporter.ask(path.clone(), Step::Inspect, error).await {
                    Decision::Retry => {}
                    Decision::Skip => {
                        outcome.skipped += 1;
                        break None;
                    }
                    Decision::Abort => return Err(Aborted),
                },
            }
        };
        let Some(metadata) = metadata else { continue };
        let dir = metadata.kind == FileKind::Dir;
        if dir {
            dirs.push(items.len());
            found_dirs += 1;
        }
        let size = file_size(&metadata);
        bytes += size;
        items.push(Item {
            path,
            dir,
            size,
            parent: None,
            kept: false,
        });
        reporter.report(Event::Scanning {
            items: items.len() as u64,
            dirs: found_dirs,
            bytes,
            skipped: outcome.skipped,
            errors: reporter.errors(),
        });
        while let Some(index) = dirs.pop() {
            let entries = loop {
                if reporter.cancelled().await {
                    return Err(Aborted);
                }
                match vfs.list_dir(&items[index].path).await {
                    Ok(entries) => break entries,
                    // Gone already; removing it will find that out.
                    Err(VfsError::NotFound(..)) => break Vec::new(),
                    Err(error) => {
                        let path = items[index].path.clone();
                        match reporter.ask(path, Step::List, error).await {
                            Decision::Retry => {}
                            Decision::Skip => {
                                items[index].kept = true;
                                break Vec::new();
                            }
                            Decision::Abort => return Err(Aborted),
                        }
                    }
                }
            };
            for entry in entries {
                let dir = entry.metadata.kind == FileKind::Dir;
                if dir {
                    dirs.push(items.len());
                    found_dirs += 1;
                }
                let size = file_size(&entry.metadata);
                bytes += size;
                items.push(Item {
                    path: items[index].path.join_name(&entry.name),
                    dir,
                    size,
                    parent: Some(index),
                    kept: false,
                });
            }
            reporter.report(Event::Scanning {
                items: items.len() as u64,
                dirs: found_dirs,
                bytes,
                skipped: outcome.skipped,
                errors: reporter.errors(),
            });
        }
    }
    Ok(())
}

/// Removes `items` from the last to the first, so that a directory goes after what it holds.
/// Its bytes are those of the files removed or skipped: removing a file takes no longer for its
/// size, but they say how much has gone.
async fn remove<V: Vfs>(
    vfs: &V,
    reporter: &mut Reporter<V::Path>,
    items: &mut [Item<V::Path>],
    outcome: &mut Outcome,
) -> Result<(), Aborted> {
    let total = items.len() as u64 + outcome.skipped;
    let bytes_total = items.iter().map(|item| item.size).sum();
    let mut bytes_done = 0;
    let mut dirs = Tally {
        done: 0,
        total: items.iter().filter(|item| item.dir).count() as u64,
    };
    let mut open = Vec::new();
    for index in (0..items.len()).rev() {
        if reporter.cancelled().await {
            return Err(Aborted);
        }
        let mut removed = !items[index].kept;
        if removed {
            reporter.report(Event::Progress(Progress {
                current: items[index].path.clone(),
                target: None,
                items_done: outcome.done + outcome.skipped,
                items_total: total,
                dirs: Some(dirs),
                skipped: outcome.skipped,
                errors: reporter.errors(),
                bytes_done,
                bytes_total,
                bytes_copied: 0,
                file: None,
            }));
            removed = remove_one(vfs, reporter, items, index, &mut open).await?;
        }
        let item = &items[index];
        bytes_done += item.size;
        dirs.done += u64::from(item.dir);
        if removed {
            outcome.done += 1;
        } else {
            outcome.skipped += 1;
            if let Some(parent) = item.parent {
                items[parent].kept = true;
            }
        }
    }
    Ok(())
}

/// Removes `items[index]`: a target by its path, anything else in its directory, which `open`
/// opens on the way. `false` if it stays.
async fn remove_one<V: Vfs>(
    vfs: &V,
    reporter: &mut Reporter<V::Path>,
    items: &mut [Item<V::Path>],
    index: usize,
    open: &mut Vec<(usize, Option<V::Dir>)>,
) -> Result<bool, Aborted> {
    let within = if let Some(parent) = items[index].parent {
        reach(vfs, reporter, items, parent, open).await?;
        match open.last() {
            Some((_, Some(dir))) => Some(dir),
            // Gone with what was in it, or kept with it, as the user skipped it.
            last => return Ok(last.is_some_and(|&(at, _)| !items[at].kept)),
        }
    } else {
        open.clear();
        None
    };
    let item = &items[index];
    loop {
        let result = match within {
            Some(dir) => vfs.remove_in(dir, &item.path, item.dir).await,
            None if item.dir => vfs.remove_dir(&item.path).await,
            None => vfs.remove_file(&item.path).await,
        };
        match result {
            Ok(()) | Err(VfsError::NotFound(..)) => return Ok(true),
            Err(error) => match reporter.ask(item.path.clone(), Step::Remove, error).await {
                Decision::Retry => {}
                Decision::Skip => return Ok(false),
                Decision::Abort => return Err(Aborted),
            },
        }
    }
}

/// Makes `open`, the directories open from a target down, by their items, end with
/// `items[dir]`: it keeps those on the way there and opens the rest, each in the one above. One
/// that cannot be opened ends it as `None`: gone, or kept if the user skips it.
async fn reach<V: Vfs>(
    vfs: &V,
    reporter: &mut Reporter<V::Path>,
    items: &mut [Item<V::Path>],
    dir: usize,
    open: &mut Vec<(usize, Option<V::Dir>)>,
) -> Result<(), Aborted> {
    if open.last().is_some_and(|&(at, _)| at == dir) {
        return Ok(());
    }
    let mut way = vec![dir];
    let mut at = dir;
    while let Some(parent) = items[at].parent {
        way.push(parent);
        at = parent;
    }
    way.reverse();
    let kept = open
        .iter()
        .zip(&way)
        .take_while(|((at, _), want)| at == *want)
        .count();
    open.truncate(kept);
    for &at in &way[kept..] {
        let parent = match open.last() {
            Some((_, None)) => break,
            last => last.and_then(|(_, dir)| dir.as_ref()),
        };
        let opened = loop {
            match vfs.open_dir(parent, &items[at].path).await {
                Ok(opened) => break Some(opened),
                Err(VfsError::NotFound(..)) => break None,
                Err(error) => {
                    let path = items[at].path.clone();
                    match reporter.ask(path, Step::List, error).await {
                        Decision::Retry => {}
                        Decision::Skip => {
                            items[at].kept = true;
                            break None;
                        }
                        Decision::Abort => return Err(Aborted),
                    }
                }
            }
        };
        open.push((at, opened));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use std::fs;
    use std::os::unix::fs::{PermissionsExt as _, symlink};
    use std::path::{Path, PathBuf};

    use noc_vfs::{LocalFs, RemotePath};
    use tokio::sync::mpsc;
    use tokio_util::sync::CancellationToken;

    use super::*;
    use crate::job::{Later, Resolution};
    use crate::testing;

    /// Deletes `targets` with `vfs`, answering failures with `answers` in turn, and returns
    /// the outcome, the paths that failed with their steps, what progress reported (the
    /// entries in all, the directories, the bytes done, and the bytes in all), and the entries
    /// found as counting reported them, with the directories among them and their bytes.
    async fn run<V: Vfs>(
        vfs: &V,
        targets: Vec<V::Path>,
        answers: &[Resolution],
        cancel: CancellationToken,
    ) -> (
        Outcome,
        Vec<(V::Path, Step)>,
        Vec<(u64, Option<Tally>, u64, u64)>,
        Vec<(u64, u64, u64)>,
    ) {
        let (events, mut incoming) = mpsc::unbounded_channel();
        let mut reporter = Reporter::new(events, cancel);
        let job = async {
            let outcome = delete(vfs, targets, &mut reporter).await;
            drop(reporter);
            outcome
        };
        let listen = async {
            let (mut failed, mut totals, mut found) = (Vec::new(), Vec::new(), Vec::new());
            let mut answers = answers.iter();
            while let Some(event) = incoming.recv().await {
                match event {
                    Event::Scanning {
                        items, dirs, bytes, ..
                    } => found.push((items, dirs, bytes)),
                    Event::Progress(progress) => totals.push((
                        progress.items_total,
                        progress.dirs,
                        progress.bytes_done,
                        progress.bytes_total,
                    )),
                    Event::Failed {
                        path, step, reply, ..
                    } => {
                        failed.push((path, step));
                        let answer = *answers.next().expect("an answer for each failure");
                        let _ = reply.send(answer);
                    }
                    Event::Exists { .. } => panic!("deleting takes no names"),
                    Event::Placed { .. } => panic!("deleting places nothing"),
                }
            }
            (failed, totals, found)
        };
        let (outcome, (failed, totals, found)) = tokio::join!(job, listen);
        (outcome, failed, totals, found)
    }

    /// `dir/` with `a`, `sub/b`, `sub/deeper/c`, a link to a directory outside, and a link
    /// to nothing; the outside directory holds `keep`.
    fn tree(root: &Path) -> PathBuf {
        let outside = root.join("outside");
        fs::create_dir_all(&outside).unwrap();
        fs::write(outside.join("keep"), "keep").unwrap();
        let dir = root.join("dir");
        fs::create_dir_all(dir.join("sub/deeper")).unwrap();
        fs::write(dir.join("a"), "a").unwrap();
        fs::write(dir.join("sub/b"), "b").unwrap();
        fs::write(dir.join("sub/deeper/c"), "c").unwrap();
        symlink(&outside, dir.join("sub/out")).unwrap();
        symlink("missing", dir.join("dangling")).unwrap();
        dir
    }

    /// Makes `dir` read-only, so that nothing in it can be removed, unless the tests run as
    /// root, which ignores that: then `false`.
    fn lock(dir: &Path) -> bool {
        fs::set_permissions(dir, fs::Permissions::from_mode(0o555)).unwrap();
        let probe = dir.join(".probe");
        if fs::write(&probe, "").is_ok() {
            fs::remove_file(probe).unwrap();
            unlock(dir);
            return false;
        }
        true
    }

    fn unlock(dir: &Path) {
        fs::set_permissions(dir, fs::Permissions::from_mode(0o755)).unwrap();
    }

    #[tokio::test]
    async fn deletes_trees_without_following_links() {
        let root = tempfile::tempdir().unwrap();
        let dir = tree(root.path());
        fs::write(root.path().join("file"), "f").unwrap();
        let targets = vec![
            dir.clone(),
            root.path().join("file"),
            root.path().join("gone"),
        ];
        let (outcome, failed, totals, found) =
            run(&LocalFs, targets, &[], CancellationToken::new()).await;
        assert!(failed.is_empty(), "{failed:?}");
        // dir as it is found; each directory as it is listed: dir, sub, deeper; then file. The
        // bytes are those of a, b, c, and file, a byte each; links and directories have none.
        let counted = [(1, 1, 0), (4, 2, 1), (7, 3, 2), (8, 3, 3), (9, 3, 4)];
        assert_eq!(found, counted);
        // dir, a, dangling, sub, b, out, deeper, c, and file.
        assert_eq!(
            outcome,
            Outcome {
                done: 9,
                skipped: 0,
                aborted: false
            }
        );
        assert!(
            totals.iter().all(|&(items, dirs, _, bytes)| (
                items,
                dirs.map(|dirs| dirs.total),
                bytes
            ) == (9, Some(3), 4)),
            "{totals:?}"
        );
        assert_eq!(totals.len(), 9);
        // From none, as file goes first, to all of them, as dir goes last, after its files.
        let done: Vec<u64> = totals.iter().map(|&(_, _, done, _)| done).collect();
        assert!(done.is_sorted(), "{done:?}");
        assert_eq!((done[0], done[8]), (0, 4), "{done:?}");
        // The directories go after what they hold: deeper and sub are gone as dir starts.
        let dirs: Vec<u64> = totals
            .iter()
            .filter_map(|(_, dirs, ..)| *dirs)
            .map(|dirs| dirs.done)
            .collect();
        assert!(dirs.is_sorted(), "{dirs:?}");
        assert_eq!((dirs[0], dirs[8]), (0, 2), "{dirs:?}");
        assert!(!dir.exists());
        assert!(!root.path().join("file").exists());
        let keep = fs::read_to_string(root.path().join("outside/keep")).unwrap();
        assert_eq!(keep, "keep", "the link went, not its target");
    }

    #[tokio::test]
    async fn a_directory_swapped_for_a_link_keeps_what_the_link_leads_to() {
        let root = tempfile::tempdir().unwrap();
        let dir = tree(root.path());
        let outside = root.path().join("outside");
        fs::create_dir(outside.join("deeper")).unwrap();
        fs::write(outside.join("b"), "b").unwrap();
        fs::write(outside.join("deeper/c"), "c").unwrap();
        // Once counted, `sub` is a link to `outside`, which holds what `sub` held.
        let vfs = testing::Racing::default();
        *vfs.swap.lock().unwrap() = Some((dir.join("sub"), Some(outside.clone())));
        let (outcome, failed, ..) = run(
            &vfs,
            vec![dir.clone()],
            &[Resolution::once(Decision::Skip)],
            CancellationToken::new(),
        )
        .await;
        assert_eq!(failed, [(dir.join("sub"), Step::List)]);
        // a and dangling go; c, b, out, deeper, sub, and dir stay, and nothing is asked again.
        assert_eq!(
            outcome,
            Outcome {
                done: 2,
                skipped: 6,
                aborted: false
            }
        );
        for name in ["keep", "b", "deeper", "deeper/c"] {
            assert!(outside.join(name).exists(), "{name}");
        }
        assert!(!dir.join("a").exists());
    }

    #[tokio::test]
    async fn a_directory_gone_meanwhile_counts_as_deleted_and_its_sibling_goes() {
        let root = tempfile::tempdir().unwrap();
        let dir = root.path().join("dir");
        for name in ["a", "b", "c"] {
            fs::create_dir_all(dir.join(name)).unwrap();
            fs::write(dir.join(name).join("file"), name).unwrap();
        }
        // Whichever of `a` and `c` goes first, the other is opened after it, in `dir`.
        let vfs = testing::Racing::default();
        *vfs.swap.lock().unwrap() = Some((dir.join("b"), None));
        let (outcome, failed, ..) =
            run(&vfs, vec![dir.clone()], &[], CancellationToken::new()).await;
        assert!(failed.is_empty(), "{failed:?}");
        assert_eq!(
            outcome,
            Outcome {
                done: 7,
                skipped: 0,
                aborted: false
            }
        );
        assert!(!dir.exists());
    }

    #[tokio::test]
    async fn a_failure_keeps_the_directories_around_it() {
        let root = tempfile::tempdir().unwrap();
        let dir = tree(root.path());
        let deeper = dir.join("sub/deeper");
        if !lock(&deeper) {
            return;
        }
        let (outcome, failed, ..) = run(
            &LocalFs,
            vec![dir.clone()],
            &[Resolution::once(Decision::Skip)],
            CancellationToken::new(),
        )
        .await;
        unlock(&deeper);
        assert_eq!(failed, [(deeper.join("c"), Step::Remove)]);
        // c, deeper, sub, and dir stay.
        assert_eq!(
            outcome,
            Outcome {
                done: 4,
                skipped: 4,
                aborted: false
            }
        );
        assert!(deeper.join("c").exists());
        assert!(!dir.join("a").exists());
        assert!(!dir.join("sub/b").exists());
    }

    #[tokio::test]
    async fn retry_tries_again_and_skip_all_asks_no_more() {
        let root = tempfile::tempdir().unwrap();
        let dir = tree(root.path());
        let sub = dir.join("sub");
        if !lock(&sub) {
            return;
        }
        // Retry fails again while `sub` is locked; then skip that and everything after.
        let skip_all = Resolution {
            this: Decision::Skip,
            rest: Later::SkipAll,
        };
        let answers = [Resolution::once(Decision::Retry), skip_all];
        let (outcome, failed, ..) = run(
            &LocalFs,
            vec![dir.clone()],
            &answers,
            CancellationToken::new(),
        )
        .await;
        unlock(&sub);
        assert_eq!(failed.len(), 2, "{failed:?}");
        assert_eq!(failed[0], failed[1], "the same entry again");
        // c goes, as `deeper` is not locked; b, out, and deeper stay, and so do sub and dir.
        assert_eq!(
            outcome,
            Outcome {
                done: 3,
                skipped: 5,
                aborted: false
            }
        );
        assert!(!dir.join("a").exists());
        assert!(!dir.join("sub/deeper/c").exists());
        assert!(dir.join("sub/b").exists());
    }

    #[tokio::test]
    async fn abort_and_cancel_stop_the_job() {
        let root = tempfile::tempdir().unwrap();
        let dir = tree(root.path());
        let deeper = dir.join("sub/deeper");
        if !lock(&deeper) {
            return;
        }
        let (outcome, ..) = run(
            &LocalFs,
            vec![dir.clone()],
            &[Resolution::once(Decision::Abort)],
            CancellationToken::new(),
        )
        .await;
        unlock(&deeper);
        assert!(outcome.aborted);
        assert!(dir.join("a").exists(), "stopped before the rest");

        let cancel = CancellationToken::new();
        cancel.cancel();
        let (outcome, ..) = run(&LocalFs, vec![dir.clone()], &[], cancel).await;
        assert_eq!(
            outcome,
            Outcome {
                done: 0,
                skipped: 0,
                aborted: true
            }
        );
        assert!(dir.join("sub/deeper/c").exists());
    }

    #[tokio::test]
    async fn cancelling_stops_waiting_for_a_decision() {
        let root = tempfile::tempdir().unwrap();
        let dir = tree(root.path());
        let deeper = dir.join("sub/deeper");
        if !lock(&deeper) {
            return;
        }
        let (events, mut incoming) = mpsc::unbounded_channel();
        let cancel = CancellationToken::new();
        let mut reporter = Reporter::new(events, cancel.clone());
        let job = delete(&LocalFs, vec![dir.clone()], &mut reporter);
        let listen = async {
            let mut kept = Vec::new();
            while let Some(event) = incoming.recv().await {
                if let Event::Failed { reply, .. } = event {
                    // Keep the reply, so that only cancelling can end the wait.
                    kept.push(reply);
                    cancel.cancel();
                }
                if cancel.is_cancelled() {
                    break;
                }
            }
            kept
        };
        let (outcome, _kept) = tokio::join!(job, listen);
        unlock(&deeper);
        assert!(outcome.aborted);
    }

    #[tokio::test]
    async fn deletes_remote_trees_without_following_links() {
        let root = tempfile::tempdir().unwrap();
        let dir = tree(root.path());
        let Some((_server, fs)) = testing::sftp_server(root.path()).await else {
            return;
        };
        let targets = vec![RemotePath::from("dir")];
        let (outcome, failed, ..) = run(&fs, targets, &[], CancellationToken::new()).await;
        assert!(failed.is_empty(), "{failed:?}");
        assert_eq!(outcome.done, 8);
        assert!(!dir.exists());
        assert!(root.path().join("outside/keep").exists());
        fs.close().await.unwrap();
    }
}
