//! A permissions walk reads one name at a time and changes directories after their children.

use std::cmp::Reverse;
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};

use noc_vfs::{FileKind, LocalDir, LocalDirReader, LocalFs, Vfs as _};

use super::{Aborted, ChmodTarget, ModeChange, again, progress, retry, set};
use crate::{Outcome, Reporter, Step, Tally};

/// Independent edits for regular files and directories. A zero mask keeps the original bits.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RecursiveChmod {
    pub files: ModeChange,
    pub directories: ModeChange,
    /// Follow symlinks found during the walk, even outside the selected trees.
    pub follow_symlinks: bool,
    /// Otherwise stay on the device of each selected root, excluding mount points too.
    pub cross_filesystems: bool,
}

type Inode = (u64, u64);

/// Apply the edits in one pass, visiting directories after their contents. Explicitly followed
/// roots establish their own device. Progress has no totals. Even after an abort, return the
/// device and inode numbers of all objects that may need refreshing.
pub async fn chmod_recursive(
    targets: Vec<ChmodTarget>,
    changes: RecursiveChmod,
    reporter: &mut Reporter<PathBuf>,
) -> (Outcome, HashSet<(u64, u64)>) {
    let mut walk = Walk {
        changes,
        reporter,
        outcome: Outcome::default(),
        dirs: Tally::default(),
        visited: HashSet::new(),
        held: targets.iter().filter_map(|t| t.metadata.inode).collect(),
        selected: HashMap::new(),
        parents: HashSet::new(),
        deferred: Vec::new(),
    };
    if walk.roots(targets).await.is_err() || walk.finish_deferred().await.is_err() {
        walk.outcome.aborted = true;
    }
    (walk.outcome, walk.visited)
}

struct Walk<'a> {
    changes: RecursiveChmod,
    reporter: &'a mut Reporter<PathBuf>,
    outcome: Outcome,
    dirs: Tally,
    visited: HashSet<Inode>,
    /// Roots waiting for their own check, open ancestors, and objects skipped after a failure.
    held: HashSet<Inode>,
    /// Each selected name stays protected until all selections using it have checked out.
    selected: HashMap<PathBuf, usize>,
    /// A link can reach the parent of a selected name under a different spelling.
    parents: HashSet<Inode>,
    /// Removing search permission through a link to a parent could cut off a selected path.
    deferred: Vec<(Open, u64)>,
}

struct Open {
    target: ChmodTarget,
    reader: LocalDirReader,
    inode: Inode,
    requested: u32,
    /// The walk reached a physical ancestor of a directory still awaiting its change.
    ancestor: bool,
}

impl Walk<'_> {
    async fn roots(&mut self, targets: Vec<ChmodTarget>) -> Result<(), Aborted> {
        let overlap = targets.len() > 1 && targets.iter().any(|t| t.metadata.kind == FileKind::Dir);
        if !overlap && !self.changes.follow_symlinks {
            for root in targets {
                self.tree(root, None).await?;
            }
            return Ok(());
        }
        let links = targets.iter().any(|t| t.link.is_some());
        let mut roots = Vec::with_capacity(targets.len());
        for target in targets {
            if self.reporter.cancelled().await {
                return Err(Aborted);
            }
            let name = if links {
                resolved_name(&target).await
            } else {
                None
            }
            .unwrap_or_else(|| target.path.clone());
            if name != target.path {
                *self.selected.entry(target.path.clone()).or_default() += 1;
            }
            *self.selected.entry(name.clone()).or_default() += 1;
            roots.push((target, name));
        }
        if self.changes.follow_symlinks {
            let parents: HashSet<_> = self.selected.keys().filter_map(|p| p.parent()).collect();
            for path in parents {
                if self.reporter.cancelled().await {
                    return Err(Aborted);
                }
                if let Ok(parent) = LocalFs.metadata(&path.to_owned()).await
                    && let Some(inode) = parent.inode
                {
                    self.parents.insert(inode);
                }
            }
        }
        roots.sort_by_key(|(target, name)| {
            let dir = target.metadata.kind == FileKind::Dir;
            let depth = dir.then(|| name.components().count());
            (dir, Reverse(depth), dir && target.link.is_none())
        });
        for (root, name) in roots {
            let original = root.metadata.inode;
            let alias = (name != root.path).then(|| root.path.clone());
            let resolved = alias.as_ref().map(|_| name.as_path());
            self.tree(root, resolved).await?;
            let held = original.is_some_and(|id| self.held.contains(&id));
            for path in std::iter::once(name).chain(alias) {
                if held {
                    // Reserve a replacement on Skip before the walk reaches another of its names.
                    self.reserve(&path).await;
                } else if let Some(pending) = self.selected.get_mut(&path) {
                    *pending -= 1;
                }
            }
        }
        Ok(())
    }

    async fn reserve(&mut self, name: &PathBuf) {
        if let Ok(entry) = LocalFs.symlink_metadata(name).await
            && let Some(inode) = entry.inode
        {
            self.held.insert(inode);
        }
    }

    async fn replaces_selection(&self, inode: Inode) -> Result<bool, Aborted> {
        // A nested link may reach a selected name through another path, even before its turn.
        if !self.held.contains(&inode) && !self.visited.contains(&inode) {
            for (name, &pending) in &self.selected {
                if self.reporter.cancel.is_cancelled() {
                    return Err(Aborted);
                }
                if pending > 0
                    && let Ok(now) = LocalFs.metadata(name).await
                    && now.inode == Some(inode)
                {
                    return Ok(true);
                }
            }
        }
        Ok(false)
    }

    async fn tree(&mut self, root: ChmodTarget, resolved: Option<&Path>) -> Result<(), Aborted> {
        self.start(&root.path).await?;
        let Some(first) = self.visit(root, None).await? else {
            return Ok(());
        };
        let path = first.target.path.clone();
        let device = first.inode.0;
        let mut stack = vec![first];
        while let Some(mut dir) = stack.pop() {
            if self.reporter.cancelled().await {
                return Err(Aborted);
            }
            let cancel = self.reporter.cancel.clone();
            let check = move || crate::rename::check_stop(Some(&cancel));
            match dir.reader.next_name(check).await {
                Err(error) => {
                    if again(self.reporter, &dir.target.path, Step::List, error).await? {
                        stack.push(dir);
                    } else {
                        self.count(true, false);
                    }
                }
                Ok(None) => {
                    let path = &dir.target.path;
                    progress(self.reporter, path, self.outcome, 0, self.dirs);
                    let parent = if let Some(above) = stack.last_mut() {
                        if dir.ancestor && dir.target.link.is_none() {
                            above.ancestor = true;
                        }
                        let handle = retry(self.reporter, path, Step::SetAttributes, || {
                            above.reader.directory()
                        })
                        .await?;
                        if handle.is_none() {
                            self.count(true, false);
                            continue;
                        }
                        handle
                    } else {
                        None
                    };
                    self.finish_dir(dir, parent.as_ref()).await?;
                }
                Ok(Some(name)) => {
                    let child = dir.target.path.join(name);
                    let real = resolved.and_then(|root| {
                        child.strip_prefix(&path).ok().map(|tail| root.join(tail))
                    });
                    let opened = self.child(&mut dir, child, real.as_deref(), device).await?;
                    stack.push(dir);
                    stack.extend(opened);
                }
            }
        }
        Ok(())
    }

    async fn finish_dir(&mut self, dir: Open, parent: Option<&LocalDir>) -> Result<(), Aborted> {
        if dir.ancestor
            && let Some(mode) = dir.target.metadata.permissions
            && mode & !dir.requested & 0o111 != 0
        {
            // Verify the name now, while the link's parent still has search permission.
            if set(self.reporter, parent, &dir.target, mode).await? {
                self.deferred.push((dir, 1));
            } else {
                self.count(true, false);
            }
            return Ok(());
        }
        self.finish(&dir.target, parent, dir.inode, dir.requested)
            .await
    }

    async fn finish_deferred(&mut self) -> Result<(), Aborted> {
        for (dir, names) in std::mem::take(&mut self.deferred) {
            let path = &dir.target.path;
            self.start(path).await?;
            let cancel = self.reporter.cancel.clone();
            let result = retry(self.reporter, path, Step::SetAttributes, || {
                let cancel = cancel.clone();
                dir.reader
                    .chmod(path, &dir.target.metadata, dir.requested, move || {
                        crate::rename::check_stop(Some(&cancel))
                    })
            })
            .await?;
            for _ in 0..names {
                self.count(true, result.is_some());
            }
        }
        Ok(())
    }

    async fn start(&self, path: &Path) -> Result<(), Aborted> {
        if self.reporter.cancelled().await {
            return Err(Aborted);
        }
        progress(self.reporter, path, self.outcome, 0, self.dirs);
        Ok(())
    }

    async fn child(
        &mut self,
        dir: &mut Open,
        path: PathBuf,
        resolved: Option<&Path>,
        device: u64,
    ) -> Result<Option<Open>, Aborted> {
        self.start(&path).await?;
        let inspected = retry(self.reporter, &path, Step::Inspect, || async {
            let parent = dir.reader.directory().await?;
            let metadata = LocalFs.symlink_metadata_in(&parent, &path).await?;
            Ok((parent, metadata))
        })
        .await?;
        let Some((parent, metadata)) = inspected else {
            self.count(false, false);
            return Ok(None);
        };
        let selected = self.selected.contains_key(&path)
            || resolved.is_some_and(|name| self.selected.contains_key(name));
        let (metadata, link) = if metadata.kind == FileKind::Symlink
            && self.changes.follow_symlinks
            && !selected
            && !metadata.inode.is_some_and(|id| self.held.contains(&id))
        {
            // Retry the same link, even if its name was replaced while the question was open.
            let Some(Some(target)) = retry(self.reporter, &path, Step::Inspect, || {
                LocalFs.chmod_link_target(&parent, &path, &metadata)
            })
            .await?
            else {
                self.count(false, false);
                return Ok(None);
            };
            (target, Some(metadata))
        } else {
            (metadata, None)
        };
        if let Some(inode) = metadata.inode {
            if !self.changes.allows(device, inode) {
                self.count(metadata.kind == FileKind::Dir, false);
                return Ok(None);
            }
            if self.changes.follow_symlinks
                && link.is_none()
                && metadata.kind == FileKind::Dir
                && self.held.contains(&inode)
            {
                dir.ancestor = true;
            }
            let alias = link.is_some() || self.parents.contains(&dir.inode);
            if (selected && !self.visited.contains(&inode))
                || (alias && self.replaces_selection(inode).await?)
            {
                self.held.insert(inode);
            }
        }
        let target = ChmodTarget {
            path,
            metadata,
            link,
            resolved: None,
        };
        self.visit(target, Some(&parent)).await
    }

    async fn visit(
        &mut self,
        mut target: ChmodTarget,
        parent: Option<&LocalDir>,
    ) -> Result<Option<Open>, Aborted> {
        let metadata = &mut target.metadata;
        let dir = metadata.kind == FileKind::Dir;
        let (FileKind::File | FileKind::Dir, Some(inode), Some(mode)) =
            (metadata.kind, metadata.inode, metadata.permissions)
        else {
            self.count(dir, false);
            return Ok(None);
        };
        if self.held.contains(&inode) && (parent.is_some() || self.visited.contains(&inode)) {
            // Verify each name before losing search permission, but count it only after chmod.
            if parent.is_none()
                && dir
                && let Some((_, names)) = self.deferred.iter_mut().find(|(d, _)| d.inode == inode)
                && set(self.reporter, None, &target, mode).await?
            {
                *names += 1;
            } else {
                self.count(dir, false);
            }
            return Ok(None);
        }
        let requested = if dir {
            self.changes.directories.apply(mode)
        } else {
            self.changes.files.apply(mode)
        };
        if !self.visited.insert(inode) {
            // Check the alias against our change without opening or walking it again.
            metadata.permissions = Some(requested);
        } else if dir {
            self.held.insert(inode);
            let reader = retry(self.reporter, &target.path, Step::List, || {
                LocalFs.open_chmod_dir(parent, &target.path, &target.metadata, target.link.as_ref())
            })
            .await?;
            let Some(reader) = reader else {
                self.count(true, false);
                return Ok(None);
            };
            return Ok(Some(Open {
                target,
                reader,
                inode,
                requested,
                ancestor: self.parents.contains(&inode),
            }));
        }
        self.finish(&target, parent, inode, requested).await?;
        Ok(None)
    }

    async fn finish(
        &mut self,
        target: &ChmodTarget,
        parent: Option<&LocalDir>,
        inode: Inode,
        requested: u32,
    ) -> Result<(), Aborted> {
        let done = set(self.reporter, parent, target, requested).await?;
        if done {
            self.held.remove(&inode);
        } else {
            self.held.insert(inode);
        }
        self.count(target.metadata.kind == FileKind::Dir, done);
        Ok(())
    }

    fn count(&mut self, directory: bool, done: bool) {
        self.dirs.done += u64::from(directory);
        self.outcome.done += u64::from(done);
        self.outcome.skipped += u64::from(!done);
    }
}

impl RecursiveChmod {
    fn allows(self, device: u64, child: Inode) -> bool {
        self.cross_filesystems || device == child.0
    }
}

/// Only for ordering and excluding aliases. The selected path governs every open.
async fn resolved_name(target: &ChmodTarget) -> Option<PathBuf> {
    if target.link.is_some() {
        // The name must stay reserved even if the target has disappeared since the lookup.
        return target.resolved.clone();
    }
    let parent = target.path.parent()?.to_owned();
    let resolved = LocalFs.canonicalize(&parent).await.ok()?;
    Some(resolved.join(target.path.file_name()?))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_mount_point_needs_permission_to_cross_the_roots_device() {
        let keep = ModeChange { mask: 0, value: 0 };
        let mut changes = RecursiveChmod {
            files: keep,
            directories: keep,
            follow_symlinks: true,
            cross_filesystems: false,
        };
        assert!(changes.allows(1, (1, 25)));
        assert!(!changes.allows(1, (2, 25)));
        changes.cross_filesystems = true;
        assert!(changes.allows(1, (2, 25)));
    }
}
