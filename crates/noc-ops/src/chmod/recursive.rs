//! Read one name at a time and change directory attributes after the children.

use std::cmp::Reverse;
use std::collections::{HashMap, HashSet, VecDeque};
use std::path::{Path, PathBuf};

use noc_vfs::{AttributeChange, FileKind, LocalDir, LocalDirReader, LocalFs, Vfs as _};

use super::{Aborted, Applied, At, ChmodTarget, Inode, again, progress, retry, set};
use crate::{ModeChange, Outcome, Ownership, Reporter, Step, Tally};

/// Independent permission edits for files and directories. A zero mask skips chmod.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RecursiveChmod {
    /// Regular files, FIFOs, sockets and device nodes.
    pub files: ModeChange,
    pub directories: ModeChange,
    /// Follow symlinks found during the walk, even outside the selected trees.
    pub follow_symlinks: bool,
    /// Otherwise stay on the device of each selected root, excluding mount points too.
    pub cross_filesystems: bool,
}

/// Apply one ownership change throughout the walk, visiting directories after their contents.
/// Explicitly followed roots establish their own device. Progress has no totals. Even after an
/// abort, return the device and inode numbers of all objects that may need refreshing.
pub async fn chmod_recursive(
    targets: Vec<ChmodTarget>,
    changes: RecursiveChmod,
    owner: Ownership,
    reporter: &mut Reporter<PathBuf>,
) -> (Outcome, HashSet<(u64, u64)>) {
    let mut walk = Walk {
        changes,
        owner,
        reporter,
        outcome: Outcome::default(),
        dirs: Tally::default(),
        visited: HashMap::new(),
        held: targets.iter().filter_map(|t| t.metadata.inode).collect(),
        selected: HashMap::new(),
        parents: HashSet::new(),
        deferred: Vec::new(),
    };
    if walk.roots(targets).await.is_err() || walk.finish_deferred().await.is_err() {
        walk.outcome.aborted = true;
    }
    (walk.outcome, walk.visited.into_keys().collect())
}

struct Walk<'a> {
    changes: RecursiveChmod,
    owner: Ownership,
    reporter: &'a mut Reporter<PathBuf>,
    outcome: Outcome,
    dirs: Tally,
    /// Keep even pending and failed attempts for refresh, and the result for later aliases.
    visited: HashMap<Inode, Option<Applied>>,
    /// Roots waiting for their own check, open ancestors, and objects skipped after a failure.
    held: HashSet<Inode>,
    /// Each selected name stays protected until all selections using it have checked out.
    selected: HashMap<PathBuf, usize>,
    /// Directories needed to resolve selected names or intermediate links.
    parents: HashSet<Inode>,
    /// Changing access through a link to a parent could cut off a selected path.
    deferred: Vec<(Open, u64)>,
}

struct Open {
    target: ChmodTarget,
    reader: LocalDirReader,
    inode: Inode,
    change: AttributeChange,
    /// With follow enabled, a later sibling link can still need a directory in this branch.
    children: VecDeque<ChmodTarget>,
    /// Zero while reading names, then the one-based index of the child being visited.
    current: usize,
    last_use: HashMap<Inode, usize>,
    deferred: HashMap<usize, Vec<Open>>,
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
            if target.link.is_some() && target.metadata.kind == FileKind::Dir {
                let via = self.via(None, &target).await;
                self.parents.extend(via);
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
                    // The panel itself may have been entered through a chain of links.
                    if let Ok(via) = LocalFs.chmod_parents(None, path, &parent).await {
                        self.parents.extend(via);
                    }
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

    fn can_lose_access(&self) -> bool {
        let mode = self.changes.directories;
        self.owner != Ownership::default() || mode.mask & !mode.value & 0o111 != 0
    }

    async fn via(&self, parent: Option<&LocalDir>, target: &ChmodTarget) -> Vec<Inode> {
        if self.can_lose_access()
            && let Some(link) = &target.link
            && let Ok(parents) = LocalFs.chmod_parents(parent, &target.path, link).await
        {
            return parents;
        }
        Vec::new()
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
            if dir.current == 0 {
                let cancel = self.reporter.cancel.clone();
                let check = move || crate::rename::check_stop(Some(&cancel));
                match dir.reader.next_name(check).await {
                    Ok(Some(name)) => {
                        let child = dir.target.path.join(name);
                        let real = resolved.and_then(|root| {
                            child.strip_prefix(&path).ok().map(|tail| root.join(tail))
                        });
                        let opened = self.child(&mut dir, child, real.as_deref(), device).await?;
                        stack.push(dir);
                        stack.extend(opened);
                        continue;
                    }
                    Err(error) => {
                        if again(self.reporter, &dir.target.path, Step::List, error).await? {
                            stack.push(dir);
                        } else {
                            self.count(true, false);
                        }
                        continue;
                    }
                    Ok(None) => {}
                }
            } else if let Some(deferred) = dir.deferred.remove(&dir.current) {
                for held in deferred {
                    self.start(&held.target.path).await?;
                    self.finish(
                        &held.target,
                        At::Open(&held.reader),
                        held.inode,
                        held.change,
                    )
                    .await?;
                }
            }
            let Some(child) = dir.children.pop_front() else {
                self.finish_dir(dir, &mut stack).await?;
                continue;
            };
            dir.current += 1;
            let parent = retry(self.reporter, &child.path, Step::List, || {
                dir.reader.directory()
            })
            .await?;
            let opened = if let Some(parent) = parent {
                self.visit(child, Some(&parent)).await?
            } else {
                self.count(true, false);
                None
            };
            // A queued alias may have moved to a protected name while another branch
            // ran or an open waited for Retry. Keep it held without entering it.
            if let Some(open) = &opened
                && (open.target.link.is_some() || self.parents.contains(&dir.inode))
                && self.replaces_selection(open.inode).await?
            {
                self.count(true, false);
                stack.push(dir);
                continue;
            }
            stack.push(dir);
            stack.extend(opened);
        }
        Ok(())
    }

    async fn finish_dir(&mut self, dir: Open, stack: &mut [Open]) -> Result<(), Aborted> {
        let path = &dir.target.path;
        progress(self.reporter, path, self.outcome, 0, self.dirs);
        let parent = if let Some(above) = stack.last() {
            let handle = retry(self.reporter, path, Step::SetAttributes, || {
                above.reader.directory()
            })
            .await?;
            if handle.is_none() {
                self.count(true, false);
                return Ok(());
            }
            handle
        } else {
            None
        };
        let at = At::Name(parent.as_ref());
        let selected = self.parents.contains(&dir.inode);
        let branch = stack.iter_mut().find_map(|open| {
            let &last = open.last_use.get(&dir.inode)?;
            (last >= open.current).then_some((open, last))
        });
        if (selected || branch.is_some())
            && let Some(mode) = dir.target.metadata.permissions
            && (self.owner != Ownership::default()
                || mode & !dir.change.mode.apply(mode) & 0o111 != 0)
        {
            // Verify the name now, while the link's parent still has search permission.
            if set(self.reporter, at, &dir.target, AttributeChange::default())
                .await?
                .is_none()
            {
                self.count(true, false);
            } else if selected {
                self.deferred.push((dir, 1));
            } else if let Some((open, last)) = branch {
                open.deferred.entry(last).or_default().push(dir);
            }
            return Ok(());
        }
        self.finish(&dir.target, at, dir.inode, dir.change).await
    }

    async fn finish_deferred(&mut self) -> Result<(), Aborted> {
        for (dir, names) in std::mem::take(&mut self.deferred) {
            let path = &dir.target.path;
            self.start(path).await?;
            let result = set(
                self.reporter,
                At::Open(&dir.reader),
                &dir.target,
                dir.change,
            )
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
            let alias = link.is_some() || self.parents.contains(&dir.inode);
            if !self.visited.contains_key(&inode)
                && !self.held.contains(&inode)
                && (selected || (alias && self.replaces_selection(inode).await?))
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
        // Read this level only once. Files can change immediately, but before descending
        // we need to know which sibling will be the last to pass through each directory.
        if target.metadata.kind == FileKind::Dir
            && self.changes.follow_symlinks
            && self.can_lose_access()
        {
            for id in self.via(Some(&parent), &target).await {
                dir.last_use.insert(id, dir.children.len() + 1);
            }
            dir.children.push_back(target);
            return Ok(None);
        }
        self.visit(target, Some(&parent)).await
    }

    async fn visit(
        &mut self,
        mut target: ChmodTarget,
        parent: Option<&LocalDir>,
    ) -> Result<Option<Open>, Aborted> {
        let dir = target.metadata.kind == FileKind::Dir;
        let mode = if dir {
            self.changes.directories
        } else {
            self.changes.files
        };
        let Some((inode, mut change)) =
            target.change(mode, self.owner, self.changes.follow_symlinks)
        else {
            self.count(dir, false);
            return Ok(None);
        };
        if self.held.contains(&inode) && (parent.is_some() || self.visited.contains_key(&inode)) {
            // Count each verified name only once the deferred change has a result.
            if parent.is_none()
                && dir
                && let Some((_, names)) = self.deferred.iter_mut().find(|(d, _)| d.inode == inode)
                && set(
                    self.reporter,
                    At::Name(None),
                    &target,
                    AttributeChange::default(),
                )
                .await?
                .is_some()
            {
                *names += 1;
            } else {
                self.count(dir, false);
            }
            return Ok(None);
        }
        if let Some(applied) = *self.visited.entry(inode).or_default() {
            change = target.check_alias(applied);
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
                change,
                children: VecDeque::new(),
                current: 0,
                last_use: HashMap::new(),
                deferred: HashMap::new(),
            }));
        }
        self.finish(&target, At::Name(parent), inode, change)
            .await?;
        Ok(None)
    }

    async fn finish(
        &mut self,
        target: &ChmodTarget,
        at: At<'_>,
        inode: Inode,
        change: AttributeChange,
    ) -> Result<(), Aborted> {
        let result = set(self.reporter, at, target, change).await?;
        if result.is_some() {
            self.visited.insert(inode, result);
            self.held.remove(&inode);
        } else {
            self.held.insert(inode);
        }
        self.count(target.metadata.kind == FileKind::Dir, result.is_some());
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
