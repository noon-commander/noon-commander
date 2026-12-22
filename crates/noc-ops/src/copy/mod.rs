//! Copying files, symlinks, and directory trees between any two backends.

use std::collections::HashMap;
use std::io;
use std::path::PathBuf;
use std::time::SystemTime;

use noc_vfs::{
    FileKind, FileReader as _, FileWriter as _, LocalFs, LocalTempFile, Metadata, Vfs, VfsError,
    VfsPath,
};

use crate::free_name::{free_name, numbered};
use crate::job::{
    Choice, Conflict, Decision, Event, Outcome, Progress, Reporter, Rest, Step, Tally, file_size,
};
use crate::open_dirs::{Held, OpenDirs};
use crate::rename::{self, Aside, Original, put_back, rename_aside};
use crate::spelling::{alike_names, spelled_otherwise};
use crate::temporary::{self, Created, Unfinished, temporary_name};

/// How to copy.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[expect(
    clippy::struct_excessive_bools,
    reason = "independent switches, like the options of cp"
)]
pub struct CopyOptions {
    /// Give copies the modification times and permission bits of their sources.
    pub preserve: bool,
    /// Write each file under a temporary name next to its target, then rename it to the
    /// target, so that the target never holds part of a file. Off, a file that replaces one
    /// that may be its source or needs restricted access still goes so.
    pub atomic: bool,
    /// Remove each source once all of it is copied, which moves it.
    pub remove_sources: bool,
    /// Replace what has a target's name without asking.
    pub overwrite: bool,
}

/// One side of a copy: a file system, and how its paths are reported.
pub struct Endpoint<'a, V: Vfs, L> {
    pub vfs: &'a V,
    pub report: &'a (dyn Fn(&V::Path) -> L + Send + Sync),
}

/// An entry to copy, found while counting.
struct Item<P> {
    source: P,
    /// The directory it is in, unless it is one of the sources.
    parent: Option<usize>,
    name: Vec<u8>,
    metadata: Metadata,
    /// Not copied: its directory could not be read.
    skip: bool,
}

/// The bytes of `item` that its copy has `counted`, of its size, which takes those beyond it;
/// `None` for an entry with no data to move.
fn data<P>(item: &Item<P>, counted: u64) -> Option<Tally> {
    matches!(item.metadata.kind, FileKind::File | FileKind::Unknown).then(|| Tally {
        done: counted,
        total: file_size(&item.metadata).max(counted),
    })
}

impl<V: Vfs, L> Job<'_, '_, V, V, L> {
    async fn run_move(
        &mut self,
        sources: Vec<V::Path>,
        target: V::Path,
        count: usize,
    ) -> Result<(), Aborted> {
        self.renaming = true;
        // One source to its own name spelled otherwise: the rename gives it that spelling.
        if let [source] = sources.as_slice() {
            match self.respelled(source, &target).await? {
                None => {
                    self.outcome.skipped = 1;
                    return Ok(());
                }
                Some(true) => {
                    self.progress(source, &target, None);
                    match self.rename_one(source, &target, true).await? {
                        Renamed::Done { .. } => self.outcome.done += 1,
                        Renamed::Skipped { .. } | Renamed::Copy(_) => self.outcome.skipped += 1,
                    }
                    return Ok(());
                }
                Some(false) => {}
            }
        }
        let Some(destination) = self.destination(target, count).await? else {
            self.outcome.skipped = count as u64;
            return Ok(());
        };
        let sources = self.outside(sources, &destination).await?;
        let mut left = Vec::new();
        for source in sources {
            if self.reporter.cancelled().await {
                return Err(Aborted);
            }
            let target = destination.path(source.name().unwrap_or_default());
            self.progress(&source, &target, None);
            match self.rename_one(&source, &target, false).await? {
                Renamed::Done { dir } => {
                    self.outcome.done += 1;
                    self.count_dir(dir);
                }
                Renamed::Skipped { dir } => {
                    self.outcome.skipped += 1;
                    self.count_dir(dir);
                }
                Renamed::Copy(answered) => {
                    if let Some(answered) = answered {
                        self.answered.push((source.clone(), answered));
                    }
                    left.push(source);
                }
            }
        }
        if left.is_empty() {
            return Ok(());
        }
        // Counting is reported even where it lists no directory, as for files alone: the copy
        // that follows has totals of its own, and the renames tell nothing of its pace.
        self.reporter.report(Event::Scanning {
            items: 0,
            dirs: 0,
            bytes: self.bytes_total,
            skipped: self.outcome.skipped,
            errors: self.reporter.errors(),
        });
        self.renaming = false;
        let items = self.scan(left).await?;
        self.copy_items(&items, &destination).await
    }

    /// Copies within one file system: one source to its own name spelled otherwise is a
    /// failure, as a copy cannot go over its source.
    async fn run_copy(&mut self, sources: Vec<V::Path>, target: V::Path) -> Result<(), Aborted> {
        if let [source] = sources.as_slice() {
            loop {
                match self.respelled(source, &target).await? {
                    None => {
                        self.outcome.skipped = 1;
                        return Ok(());
                    }
                    Some(false) => break,
                    Some(true) => {
                        let error = VfsError::SameFile(target.display());
                        let path = (self.to.report)(&target);
                        match self.reporter.ask(path, Step::Create, error).await {
                            Decision::Retry => {}
                            Decision::Skip => {
                                self.outcome.skipped = 1;
                                return Ok(());
                            }
                            Decision::Abort => return Err(Aborted),
                        }
                    }
                }
            }
        }
        let count = sources.len();
        let Some(destination) = self.destination(target, count).await? else {
            self.outcome.skipped = count as u64;
            return Ok(());
        };
        let sources = self.outside(sources, &destination).await?;
        let items = self.scan(sources).await?;
        self.copy_items(&items, &destination).await
    }

    /// The sources that may go to `destination`: one that the target is, as where their paths
    /// lead tells, or is in, as that, or their inodes, or where none tell, names spelled
    /// otherwise tell, fails, and a skip leaves it. The job keeps where the others are, and the
    /// target, as [`Job::copy_dir`] asks; a skip of the target leaves all.
    // shortcut: on a host whose realpath resolves no symlinks, as Go's pkg/sftp, nothing shows
    // a target in a source through a symlink; compare listings if such servers matter.
    async fn outside(
        &mut self,
        sources: Vec<V::Path>,
        destination: &Destination<V::Path>,
    ) -> Result<Vec<V::Path>, Aborted> {
        let (Destination::Into(dir) | Destination::As { dir, .. }) = destination;
        let there = loop {
            let error = match self.to.vfs.canonicalize(dir).await {
                Ok(there) => break there,
                // Nowhere to go, as the copy finds.
                Err(VfsError::NotFound(..)) => return Ok(sources),
                Err(error) => error,
            };
            let path = (self.to.report)(dir);
            match self.reporter.ask(path, Step::Inspect, error).await {
                Decision::Retry => {}
                Decision::Skip => {
                    self.outcome.skipped += sources.len() as u64;
                    return Ok(Vec::new());
                }
                Decision::Abort => return Err(Aborted),
            }
        };
        let up = inodes_up(self.to.vfs, &there).await;
        // Where the directories of the sources lead, once asked: often the target's, as for a
        // rename in place.
        let mut known = vec![(dir.clone(), there.clone())];
        let mut kept = Vec::with_capacity(sources.len());
        for source in sources {
            loop {
                match self
                    .real_source(&source, destination, (&there, &up), &mut known)
                    .await
                {
                    Ok(real) => {
                        if let Some(real) = real {
                            self.real_sources.push((source.clone(), real));
                        }
                        kept.push(source);
                        break;
                    }
                    Err(Stop::Aborted) => return Err(Aborted),
                    Err(Stop::Failed(path, step, error)) => {
                        match self.reporter.ask(path, step, error).await {
                            Decision::Retry => {}
                            Decision::Skip => {
                                self.outcome.skipped += 1;
                                break;
                            }
                            Decision::Abort => return Err(Aborted),
                        }
                    }
                }
            }
        }
        self.real_target = Some((dir.clone(), there));
        Ok(kept)
    }

    /// Where `source`, which goes to `destination`, whose directory is at `there`, is, with
    /// the symlinks on the way resolved; `None` if nothing is there to tell. A failure if the
    /// target is the source itself, as where their paths lead tells, or in it, as that tells,
    /// or `up`, the inodes of that directory and of those it is in, or where none tell, names
    /// spelled otherwise.
    async fn real_source(
        &self,
        source: &V::Path,
        destination: &Destination<V::Path>,
        (there, up): (&V::Path, &[(u64, u64)]),
        known: &mut Vec<(V::Path, V::Path)>,
    ) -> Result<Option<V::Path>, Stop<L>> {
        let (Some(parent), Some(name)) = (source.parent(), source.name()) else {
            return Ok(None);
        };
        let here = real(self.from.vfs, &parent, known).await;
        let here = here.map_err(|error| self.at_source(source, Step::Inspect, error))?;
        let Some(here) = here else {
            return Ok(None);
        };
        // A source that is a symlink goes itself, not what it leads to.
        let here = here.join_name(name);
        let target = destination.path(name);
        let named = there.join_name(target.name().unwrap_or_default());
        // Where no inode tells, as on a host, a name spelled otherwise may lead to the source.
        let spelled = if up.is_empty() {
            let spelled = spelled_within(self.to.vfs, &here, there, &mut Vec::new()).await;
            spelled.map_err(|error| self.at_target(&target, Step::Inspect, error))?
        } else {
            None
        };
        let into = within(&here, there) || spelled.is_some() || self.holds(source, up).await?;
        // A target named otherwise than its source is told as it is copied: by its directory,
        // or by the question about its name.
        let error = if into {
            VfsError::IntoItself(source.display())
        } else if named == here {
            VfsError::SameFile(target.display())
        } else {
            return Ok(Some(here));
        };
        Err(self.at_target(&target, Step::Create, error))
    }

    /// Whether `source` is a directory of `up`, by its inode, as the directory the target is
    /// in and those that one is in have them; `false` where nothing is there.
    async fn holds(&self, source: &V::Path, up: &[(u64, u64)]) -> Result<bool, Stop<L>> {
        if up.is_empty() {
            return Ok(false);
        }
        match self.from.vfs.symlink_metadata(source).await {
            Ok(here) => Ok(here.inode.is_some_and(|inode| up.contains(&inode))),
            Err(VfsError::NotFound(..)) => Ok(false),
            Err(error) => Err(self.at_source(source, Step::Inspect, error)),
        }
    }

    /// Whether `target`, where the only source goes, is `source` under its name spelled
    /// otherwise; `None` if the source is skipped.
    async fn respelled(
        &mut self,
        source: &V::Path,
        target: &V::Path,
    ) -> Result<Option<bool>, Aborted> {
        let vfs = self.to.vfs;
        loop {
            let error = match vfs.symlink_metadata(target).await {
                Err(VfsError::NotFound(..)) => return Ok(Some(false)),
                Err(error) => error,
                Ok(there) => match vfs.symlink_metadata(source).await {
                    Err(error) => error,
                    Ok(here) => {
                        match spelled_otherwise(vfs, (source, &here), (target, &there)).await {
                            Ok(respelled) => return Ok(Some(respelled)),
                            Err(error) => error,
                        }
                    }
                },
            };
            let path = (self.from.report)(source);
            match self.reporter.ask(path, Step::Inspect, error).await {
                Decision::Retry => {}
                Decision::Skip => return Ok(None),
                Decision::Abort => return Err(Aborted),
            }
        }
    }

    async fn rename_one(
        &mut self,
        source: &V::Path,
        target: &V::Path,
        respelled: bool,
    ) -> Result<Renamed<V::Path>, Aborted> {
        loop {
            match self.try_rename(source, target, respelled).await {
                Ok(renamed) => return Ok(renamed),
                Err(Stop::Aborted) => return Err(Aborted),
                Err(Stop::Failed(path, step, error)) => {
                    let decision = self.reporter.ask(path, step, error).await;
                    self.recover().await;
                    match decision {
                        Decision::Retry => {}
                        Decision::Skip => return Ok(Renamed::Skipped { dir: false }),
                        Decision::Abort => return Err(Aborted),
                    }
                }
            }
        }
    }

    /// Renames `source` to `target`, asking first if the name is taken by something a rename
    /// would replace. If `respelled`, the target is the source under its name spelled
    /// otherwise, which the rename gives it: nothing is replaced, or copied.
    async fn try_rename(
        &mut self,
        source: &V::Path,
        target: &V::Path,
        respelled: bool,
    ) -> Result<Renamed<V::Path>, Stop<L>> {
        let vfs = self.to.vfs;
        let _connection = vfs.hold_connection();
        if respelled {
            vfs.rename(source, target, true)
                .await
                .map_err(|error| self.at_source(source, Step::Rename, error))?;
            self.placed(source, target);
            return Ok(Renamed::Done { dir: false });
        }
        let metadata = vfs
            .symlink_metadata(source)
            .await
            .map_err(|error| self.at_source(source, Step::Inspect, error))?;
        let dir = metadata.kind == FileKind::Dir;
        let item = Item {
            source: source.clone(),
            parent: None,
            name: Vec::new(),
            metadata,
            skip: false,
        };
        let mut target = target.clone();
        loop {
            let there = vfs.symlink_metadata(&target).await;
            // Through a symlink too, as a copy goes into what it points to, where inodes tell
            // that is not the source; a host, which tells none, asks about the symlink instead.
            let into_dir = match &there {
                Ok(existing) if dir && existing.kind == FileKind::Symlink => {
                    item.metadata.inode.is_some()
                        && vfs
                            .metadata(&target)
                            .await
                            .is_ok_and(|metadata| metadata.kind == FileKind::Dir)
                }
                Ok(existing) => dir && existing.kind == FileKind::Dir,
                Err(_) => false,
            };
            let existing = match there {
                Err(VfsError::NotFound(..)) => None,
                // A hard link, or a directory on the way spelled otherwise: a rename would do
                // nothing.
                Ok(existing) if existing.same_object(&item.metadata) => {
                    let error = VfsError::SameFile(target.display());
                    return Err(self.at_target(&target, Step::Create, error));
                }
                // Merged where it goes, which a question may have renamed; the copy fails where
                // that is a source or in one, through a symlinked directory on the way too.
                Ok(_) if into_dir => {
                    let answered = Answered {
                        target,
                        replace: None,
                    };
                    return Ok(Renamed::Copy(Some(answered)));
                }
                Ok(_) => match self.plan(&item, &mut target).await? {
                    Plan::New => None,
                    Plan::Skip => return Ok(Renamed::Skipped { dir }),
                    Plan::Replace(existing) => Some(existing),
                },
                Err(error) => return Err(self.at_target(&target, Step::Inspect, error)),
            };
            let renamed = if let Some(there) = &existing {
                temporary::verify(vfs, &target, there)
                    .await
                    .map_err(|error| self.at_target(&target, Step::Inspect, error))?;
                // No rename puts a directory in a file's place.
                if dir {
                    rename_aside(vfs, source, &target, there).await
                } else {
                    match vfs.rename(source, &target, true).await {
                        Err(VfsError::AlreadyExists(..)) => {
                            rename_aside(vfs, source, &target, there).await
                        }
                        renamed => renamed.map_err(Aside::Source),
                    }
                }
            } else {
                match vfs.rename(source, &target, false).await {
                    // Taken since it was looked at, which asks about it.
                    Err(VfsError::AlreadyExists(..)) => continue,
                    renamed => renamed.map_err(Aside::Source),
                }
            };
            return match renamed {
                Ok(()) => {
                    self.placed(source, &target);
                    Ok(Renamed::Done { dir })
                }
                // Not for a directory in the place of something else, where a copy could only
                // fail, or on a host go into what a symlink there leads to: maybe the source.
                Err(Aside::Source(error))
                    if error.is_cross_device() && !(existing.is_some() && dir) =>
                {
                    let answered = Answered {
                        target,
                        replace: existing,
                    };
                    Ok(Renamed::Copy(Some(answered)))
                }
                Err(Aside::Source(error)) => Err(self.at_source(source, Step::Rename, error)),
                Err(Aside::Left(error, aside)) => {
                    self.aside.push(*aside);
                    Err(self.at_source(source, Step::Rename, error))
                }
                Err(Aside::Target(error)) => Err(self.at_target(&target, Step::Rename, error)),
            };
        }
    }
}

/// Where the sources go.
enum Destination<Q> {
    /// Into this directory, under their own names.
    Into(Q),
    /// The only source, to this name in this directory.
    As { dir: Q, name: Vec<u8> },
}

impl<Q: VfsPath> Destination<Q> {
    /// Where the source called `name` goes.
    fn path(&self, name: &[u8]) -> Q {
        match self {
            Self::Into(dir) => dir.join_name(name),
            Self::As { dir, name } => dir.join_name(name),
        }
    }
}

/// Where `path` leads on `vfs`, symlinks resolved, as `known` says if it has it, or else as
/// `known` then keeps; `None` if nothing is there.
async fn real<V: Vfs>(
    vfs: &V,
    path: &V::Path,
    known: &mut Vec<(V::Path, V::Path)>,
) -> Result<Option<V::Path>, VfsError> {
    if let Some((_, real)) = known.iter().find(|(at, _)| at == path) {
        return Ok(Some(real.clone()));
    }
    match vfs.canonicalize(path).await {
        Ok(real) => {
            known.push((path.clone(), real.clone()));
            Ok(Some(real))
        }
        Err(VfsError::NotFound(..)) => Ok(None),
        Err(error) => Err(error),
    }
}

/// Whether `inner` is `outer` or in it, by their components.
fn within<P: VfsPath>(outer: &P, inner: &P) -> bool {
    std::iter::successors(Some(inner.clone()), VfsPath::parent).any(|path| path == *outer)
}

/// `path` and each directory it is in, the deepest first.
fn up_from<P: VfsPath>(path: &P) -> Vec<P> {
    std::iter::successors(Some(path.clone()), VfsPath::parent).collect()
}

/// How many of `path` and the directories it is in there are.
fn depth<P: VfsPath>(path: &P) -> usize {
    std::iter::successors(Some(path.clone()), VfsPath::parent).count()
}

/// The device and inode numbers of `dir` and of each directory it is in, on `vfs`, which names
/// spelled otherwise or a bind mount do not hide; none where the backend tells none, as over
/// SFTP, and none from the first it cannot look at.
async fn inodes_up<V: Vfs>(vfs: &V, dir: &V::Path) -> Vec<(u64, u64)> {
    let mut inodes = Vec::new();
    for path in up_from(dir) {
        match vfs.metadata(&path).await {
            Ok(Metadata {
                inode: Some(inode), ..
            }) => inodes.push(inode),
            _ => break,
        }
    }
    inodes
}

/// Where `inner` is `outer`, or in it, under names spelled otherwise, which a file system that
/// ignores case or Unicode form takes for the same: the directory of `inner` there, or `inner`,
/// if both are there and the directory of each name spelled otherwise does not list both
/// spellings, as one that minds case does. `apart` keeps the names in a directory found two
/// entries so, as a merge goes into many directories below the same two.
// shortcut: a file system that folds names otherwise than Unicode does shows nothing so; ask
// the server how it compares names if that matters.
async fn spelled_within<V: Vfs>(
    vfs: &V,
    outer: &V::Path,
    inner: &V::Path,
    apart: &mut Vec<(V::Path, Vec<u8>, Vec<u8>)>,
) -> Result<Option<V::Path>, VfsError> {
    let (outer_up, inner_up) = (up_from(outer), up_from(inner));
    let Some(deeper) = inner_up.len().checked_sub(outer_up.len()) else {
        return Ok(None);
    };
    let at = &inner_up[deeper..];
    let mut spelled = Vec::new();
    for (a, b) in outer_up.iter().zip(at) {
        match (a.parent(), a.name(), b.name()) {
            (_, Some(x), Some(y)) if x == y => {}
            (Some(dir), Some(x), Some(y)) if alike_names(x, y) => spelled.push((dir, x, y)),
            (_, None, None) if a == b => {}
            _ => return Ok(None),
        }
    }
    if spelled.is_empty() {
        return Ok(Some(at[0].clone()));
    }
    let found = |(dir, x, y): &(V::Path, &[u8], &[u8])| {
        (apart.iter()).any(|(at, a, b)| at == dir && a.as_slice() == *x && b.as_slice() == *y)
    };
    if spelled.iter().any(found) {
        return Ok(None);
    }
    match tokio::join!(vfs.symlink_metadata(outer), vfs.symlink_metadata(&at[0])) {
        (Ok(_), Ok(_)) => {}
        (Err(VfsError::NotFound(..)), _) | (_, Err(VfsError::NotFound(..))) => return Ok(None),
        (Err(error), _) | (_, Err(error)) => return Err(error),
    }
    for (dir, x, y) in spelled {
        let entries = match vfs.list_dir(&dir).await {
            Ok(entries) => entries,
            Err(VfsError::NotFound(..)) => return Ok(None),
            Err(error) => return Err(error),
        };
        let listed = |name: &[u8]| entries.iter().any(|entry| entry.name == name);
        if listed(x) && listed(y) {
            apart.push((dir, x.to_vec(), y.to_vec()));
            return Ok(None);
        }
    }
    Ok(Some(at[0].clone()))
}

/// For each of `items`, the index of the last entry within it, at any depth, or its own if it
/// holds none. Each entry comes after the directory it is in, so once the copy is past that
/// index, all within the directory is done.
fn last_within<P>(items: &[Item<P>]) -> Vec<usize> {
    let mut last: Vec<usize> = (0..items.len()).collect();
    for index in (0..items.len()).rev() {
        if let Some(parent) = items[index].parent {
            last[parent] = last[parent].max(last[index]);
        }
    }
    last
}

/// Marks the source of `items[index]` and the directories it is in as staying.
fn keep<P>(kept: &mut [bool], items: &[Item<P>], mut index: usize) {
    loop {
        kept[index] = true;
        match items[index].parent {
            Some(parent) if !kept[parent] => index = parent,
            _ => return,
        }
    }
}

/// Why one attempt at an entry did not work.
enum Stop<L> {
    Failed(L, Step, VfsError),
    /// Cancelled, or Abort.
    Aborted,
}

/// What to do about the name of a copy.
enum Plan {
    /// It is free.
    New,
    /// Replace what is there, as it was found.
    Replace(Metadata),
    /// Leave what is there, and the source with it.
    Skip,
}

impl Plan {
    fn existing(&self) -> Option<&Metadata> {
        match self {
            Self::Replace(there) => Some(there),
            _ => None,
        }
    }
}

/// What every later taken name gets, after an answer for all of them.
#[derive(Debug, Clone)]
enum Policy<Q> {
    OverwriteAll,
    SkipAll,
    /// A free name in this directory.
    RenameAll(Q),
    OverwriteOlder,
    OverwriteSmaller,
    OverwriteLarger,
    OverwriteSizeDiffers,
}

impl<Q: VfsPath> Policy<Q> {
    /// What `rest` makes of the answer `this`, given for a target renamed to `renamed`, if it
    /// was.
    fn of(this: &Choice, rest: Rest, renamed: Option<&Q>) -> Option<Self> {
        match rest {
            Rest::Ask => None,
            Rest::Same => match this {
                Choice::Overwrite => Some(Self::OverwriteAll),
                Choice::Skip => Some(Self::SkipAll),
                Choice::Rename(_) => renamed.and_then(VfsPath::parent).map(Self::RenameAll),
                Choice::Abort => None,
            },
            Rest::OverwriteOlder => Some(Self::OverwriteOlder),
            Rest::OverwriteSmaller => Some(Self::OverwriteSmaller),
            Rest::OverwriteLarger => Some(Self::OverwriteLarger),
            Rest::OverwriteSizeDiffers => Some(Self::OverwriteSizeDiffers),
        }
    }
}

/// What to do about a taken name, after a question or by a policy.
enum Next<Q> {
    Plan(Plan),
    /// Go to this path instead.
    To(Q),
}

/// Why the job stopped early.
struct Aborted;

/// Copies `sources` from one side to `target` on the other. If `target` is a directory, the
/// sources go into it under their own names; otherwise a single source becomes `target`, and
/// several make it a directory to go into. Directories are copied with everything in them,
/// into a directory of the same name if there is one; symlinks are copied as symlinks, and
/// other special files fail. The job counts entries and bytes first, so that progress has
/// totals. When something fails, or a name is taken, it asks `reporter` what to do. Cleanup
/// removes only files the job can identify. A direct overwrite can leave a partial file.
pub async fn copy<A: Vfs, B: Vfs, L>(
    from: Endpoint<'_, A, L>,
    sources: Vec<A::Path>,
    to: Endpoint<'_, B, L>,
    target: B::Path,
    options: CopyOptions,
    reporter: &mut Reporter<L>,
) -> Outcome {
    let mut job = Job::new(from, to, options, reporter);
    let count = sources.len();
    if job.run(sources, target, count).await.is_err() {
        job.outcome.aborted = true;
    }
    job.outcome
}

/// Sends one edited regular file back to its exact name. Check it against the revision read
/// through the private copy's handle. Keep the host's mode, or 0600 for a new file. Pass
/// `original` back on each retry of this edit on the same host, initially `None`.
pub async fn copy_edited<B: Vfs, L>(
    from: Endpoint<'_, LocalFs, L>,
    source: PathBuf,
    expected: &Metadata,
    to: Endpoint<'_, B, L>,
    target: B::Path,
    original: &mut Option<Original<B::Path>>,
    reporter: &mut Reporter<L>,
) -> Outcome {
    let options = CopyOptions {
        preserve: false,
        atomic: true,
        remove_sources: false,
        overwrite: false,
    };
    let cancel = reporter.cancel.clone();
    let mut job = Job::new(from, to, options, reporter);
    job.edited = Some(expected);
    job.aside.extend(original.take());
    // Keep the result outside the cancellation deadline. Only cleanup can still be waiting
    // after the host confirmed the rename, and offering to upload again could lose later edits.
    let result = crate::in_time(&cancel, Box::pin(job.run(vec![source], target, 1))).await;
    *original = job.aside.pop();
    if !matches!(result, Some(Ok(()))) {
        job.outcome.done = u64::from(job.published);
        job.outcome.aborted = !job.published;
    }
    job.outcome
}

/// Copies one regular file for editing or comparison to a new `target` in a private directory. With
/// `item`, `source` is the selected root and `item` is the file found below it. Without it,
/// `source` is the selected file with any link already resolved. A taken name is a failure.
pub async fn copy_private<A: Vfs, L>(
    from: Endpoint<'_, A, L>,
    source: A::Path,
    item: Option<A::Path>,
    to: Endpoint<'_, LocalFs, L>,
    target: &mut LocalTempFile,
    reporter: &mut Reporter<L>,
) -> Outcome {
    let options = CopyOptions {
        preserve: true,
        atomic: false,
        remove_sources: false,
        overwrite: false,
    };
    let mut job = Job::new(from, to, options, reporter);
    job.items_total = 1;
    while !job.reporter.cancelled().await {
        let Err(failure) = job.download(&source, item.as_ref(), target).await else {
            job.outcome.done = 1;
            return job.outcome;
        };
        // Free the name before Retry. The owner tries again on final cleanup if this fails.
        let _ = target.remove().await;
        let Stop::Failed(path, step, error) = failure else {
            break;
        };
        match job.reporter.ask(path, step, error).await {
            Decision::Retry => {}
            Decision::Skip => {
                job.outcome.skipped = 1;
                return job.outcome;
            }
            Decision::Abort => break,
        }
    }
    job.outcome.aborted = true;
    job.outcome
}

/// Copies `sources` to `target` within one file system, as [`copy`] does. A copy never goes
/// over its source: one source to its own name spelled otherwise, which a file system that
/// ignores case or Unicode normalization takes for its name, is a failure, as is a target
/// that is a source by device and inode, or by where its path leads. A target in a source, or a
/// symlink in the target that leads to a source or into one, fails too: a copy never goes into
/// itself.
pub async fn copy_within<V: Vfs, L>(
    side: Endpoint<'_, V, L>,
    sources: Vec<V::Path>,
    target: V::Path,
    options: CopyOptions,
    reporter: &mut Reporter<L>,
) -> Outcome {
    let from = Endpoint {
        vfs: side.vfs,
        report: side.report,
    };
    let mut job = Job::new(from, side, options, reporter);
    if job.run_copy(sources, target).await.is_err() {
        job.outcome.aborted = true;
    }
    job.outcome
}

/// Moves `sources` to `target` within one file system, as [`copy`] places them: renames each
/// source where it can, asking first when its name is taken, and copies and removes it where
/// it cannot: into a directory of the same name, which merges, or across file systems.
/// Copies that remove their sources keep times and permissions, and the copy options
/// otherwise apply. One source to its own name spelled otherwise, which a file system that
/// ignores case or Unicode normalization takes for its name, takes that spelling. A directory
/// goes into a symlink to a directory where inodes tell it is not the source, and on a host
/// replaces it, as asked; one that would go into itself, through a symlink too, fails, and so
/// does one that is to replace something across file systems, which no copy can.
pub async fn move_within<V: Vfs, L>(
    side: Endpoint<'_, V, L>,
    sources: Vec<V::Path>,
    target: V::Path,
    options: CopyOptions,
    reporter: &mut Reporter<L>,
) -> Outcome {
    let options = CopyOptions {
        preserve: true,
        remove_sources: true,
        ..options
    };
    let from = Endpoint {
        vfs: side.vfs,
        report: side.report,
    };
    let mut job = Job::new(from, side, options, reporter);
    job.items_total = sources.len() as u64;
    let count = sources.len();
    if job.run_move(sources, target, count).await.is_err() {
        job.outcome.aborted = true;
    }
    job.outcome
}

/// What a rename did, and whether its source is a directory, as far as the job knows: it does
/// not look at the only source it respells, the last of the job, nor at one whose rename it
/// skips after a failure.
enum Renamed<Q> {
    Done {
        dir: bool,
    },
    Skipped {
        dir: bool,
    },
    /// It cannot rename this one; a copy has to move it, where the question about a taken name
    /// said, if it asked.
    Copy(Option<Answered<Q>>),
}

/// Where a source goes after a failed rename, and which entry the user agreed to replace.
#[derive(Debug, Clone)]
struct Answered<Q> {
    target: Q,
    replace: Option<Metadata>,
}

struct Job<'a, 'r, A: Vfs, B: Vfs, L> {
    from: Endpoint<'a, A, L>,
    to: Endpoint<'a, B, L>,
    options: CopyOptions,
    reporter: &'r mut Reporter<L>,
    /// A private working copy has the edited time but not the permissions to publish.
    edited: Option<&'a Metadata>,
    /// Whether the upload reached its name, even if cleanup has yet to finish.
    published: bool,
    outcome: Outcome,
    items_total: u64,
    /// The directories among the entries, those a move renamed or left among them.
    dirs: Tally,
    /// While a move renames what it was given, whose kinds it learns only as it renames each.
    renaming: bool,
    bytes_done: u64,
    bytes_total: u64,
    /// Bytes that arrived where they were written, for speeds: unlike `bytes_done`, it neither
    /// jumps on a skip nor goes back on a retry.
    bytes_copied: u64,
    policy: Option<Policy<B::Path>>,
    /// Sources a move could not rename, with what the question about their taken names said.
    answered: Vec<(A::Path, Answered<B::Path>)>,
    /// The sources the job was given on the target's file system, each with where it is, the
    /// symlinks on the way resolved, which no directory of the target may lead to or into.
    real_sources: Vec<(A::Path, B::Path)>,
    /// The directory the sources go into, as given, and where it is, so resolved, there.
    real_target: Option<(B::Path, B::Path)>,
    /// For each entry being copied, where the directory it put things in is, so resolved, as
    /// far as the job tells.
    real_dirs: Vec<Option<B::Path>>,
    /// Within one file system, the directories that the sources hold, by device and inode, with
    /// the index of each among the entries being copied.
    source_dirs: HashMap<(u64, u64), usize>,
    /// Names spelled otherwise that a directory of the target's file system lists both of, as
    /// two entries.
    apart: Vec<(B::Path, Vec<u8>, Vec<u8>)>,
    /// The target that the entry being copied may replace without asking, as answered.
    granted: Option<(B::Path, Metadata)>,
    /// Only files still held open can be identified on retry.
    leftovers: Vec<Unfinished>,
    /// What a rename that failed put aside and could not put back, and the name it goes back
    /// to once the failure is answered.
    aside: Vec<Original<B::Path>>,
    /// The directories within the sources, open to read and remove in.
    open: OpenDirs<A>,
    /// What the file read last was as it opened, which a move removes only while its name
    /// still leads to it so.
    read: Option<Metadata>,
}

impl<'a, 'r, A: Vfs, B: Vfs, L> Job<'a, 'r, A, B, L> {
    fn new(
        from: Endpoint<'a, A, L>,
        to: Endpoint<'a, B, L>,
        options: CopyOptions,
        reporter: &'r mut Reporter<L>,
    ) -> Self {
        Self {
            from,
            to,
            options,
            reporter,
            edited: None,
            published: false,
            outcome: Outcome::default(),
            items_total: 0,
            dirs: Tally::default(),
            renaming: false,
            bytes_done: 0,
            bytes_total: 0,
            bytes_copied: 0,
            policy: options.overwrite.then_some(Policy::OverwriteAll),
            answered: Vec::new(),
            real_sources: Vec::new(),
            real_target: None,
            real_dirs: Vec::new(),
            source_dirs: HashMap::new(),
            apart: Vec::new(),
            granted: None,
            leftovers: Vec::new(),
            aside: Vec::new(),
            open: OpenDirs::new(),
            read: None,
        }
    }

    async fn run(
        &mut self,
        sources: Vec<A::Path>,
        target: B::Path,
        count: usize,
    ) -> Result<(), Aborted> {
        let Some(destination) = self.destination(target, count).await? else {
            self.outcome.skipped = count as u64;
            return Ok(());
        };
        let items = self.scan(sources).await?;
        self.copy_items(&items, &destination).await
    }

    /// Copies `items`, as counted, to `destination`; when moving, removes each source once
    /// all of it is copied, and reports where each source it was given went once it is gone. A
    /// directory is finished once all in it is done: the copy gets the attributes of its
    /// source, and a move removes the source.
    async fn copy_items(
        &mut self,
        items: &[Item<A::Path>],
        destination: &Destination<B::Path>,
    ) -> Result<(), Aborted> {
        self.items_total = self.outcome.done + self.outcome.skipped + items.len() as u64;
        let last = last_within(items);
        let mut targets: Vec<Option<B::Path>> = Vec::with_capacity(items.len());
        // Sources that stay: not copied, or holding something that was not.
        let mut kept = vec![false; items.len()];
        // Directories this copy made, rather than went into.
        let mut made = vec![false; items.len()];
        self.know_dirs(items);
        for (index, item) in items.iter().enumerate() {
            if self.reporter.cancelled().await {
                return Err(Aborted);
            }
            let target = self.item_target(item, destination, &targets);
            let size = file_size(&item.metadata);
            let dir = item.metadata.kind == FileKind::Dir;
            // An entry within a source is read in its directory, held open (ADR 0136).
            let within = match (&target, item.parent) {
                (Some(_), Some(parent)) if !item.skip => {
                    Some(self.source_dir(items, parent).await?)
                }
                _ => None,
            };
            let kept_dir = matches!(within, Some(Held::Kept));
            let Some(target) = target.filter(|_| !item.skip && !kept_dir) else {
                self.outcome.skipped += 1;
                self.dirs.done += u64::from(dir);
                self.bytes_done += size;
                keep(&mut kept, items, index);
                targets.push(None);
                self.finish_dirs(items, index, &last, (&targets, &made), &mut kept)
                    .await?;
                continue;
            };
            self.progress(&item.source, &target, data(item, 0));
            let (before, total) = (self.bytes_done, self.bytes_total);
            let placed = loop {
                // Only the connection that supplied the bytes may remove a move's source.
                let connection = self.from.vfs.hold_connection();
                let attempt = match item.metadata.kind {
                    FileKind::Dir => {
                        self.copy_dir(items, index, &target, (&mut made, &mut kept))
                            .await
                    }
                    FileKind::Symlink => self.copy_link(item, &target, within.as_ref()).await,
                    FileKind::File | FileKind::Unknown => {
                        self.copy_file(item, &target, within.as_ref()).await
                    }
                    FileKind::Fifo
                    | FileKind::Socket
                    | FileKind::BlockDevice
                    | FileKind::CharDevice => Err(self.at_source(
                        &item.source,
                        Step::Read,
                        VfsError::Io(io::ErrorKind::Unsupported.into()),
                    )),
                };
                match attempt {
                    Ok(placed) => break placed.map(|path| (path, connection)),
                    Err(Stop::Aborted) => return Err(Aborted),
                    Err(Stop::Failed(path, step, error)) => {
                        drop(connection);
                        (self.bytes_done, self.bytes_total) = (before, total);
                        let decision = self.reporter.ask(path, step, error).await;
                        self.recover().await;
                        match decision {
                            Decision::Retry => {}
                            Decision::Skip => break None,
                            Decision::Abort => return Err(Aborted),
                        }
                    }
                }
            };
            self.dirs.done += u64::from(dir);
            if let Some((target, connection)) = placed {
                self.outcome.done += 1;
                // A file that shrank since it was counted held less than the total said; one
                // that grew has added to it as its bytes arrived.
                let moved = self.bytes_done - before;
                self.bytes_total -= size.saturating_sub(moved);
                if self.options.remove_sources && !dir {
                    if !self.remove_source(items, index, connection).await? {
                        keep(&mut kept, items, index);
                    } else if item.parent.is_none() {
                        self.placed(&item.source, &target);
                    }
                }
                // Only directories have entries to go into them.
                targets.push(dir.then_some(target));
            } else {
                self.outcome.skipped += 1;
                // Skipped after its bytes, a file that grew has added to the total.
                (self.bytes_done, self.bytes_total) = (before + size, total);
                keep(&mut kept, items, index);
                targets.push(None);
            }
            self.finish_dirs(items, index, &last, (&targets, &made), &mut kept)
                .await?;
        }
        Ok(())
    }

    /// Children follow their parent. A move that could not rename a source keeps the answer
    /// about its taken name, including which file it may replace without asking again.
    fn item_target(
        &mut self,
        item: &Item<A::Path>,
        destination: &Destination<B::Path>,
        targets: &[Option<B::Path>],
    ) -> Option<B::Path> {
        self.granted = None;
        if let Some(parent) = item.parent {
            return targets[parent]
                .as_ref()
                .map(|dir| dir.join_name(&item.name));
        }
        let Some(index) = self
            .answered
            .iter()
            .position(|(source, _)| *source == item.source)
        else {
            return Some(destination.path(&item.name));
        };
        let (_, answered) = self.answered.swap_remove(index);
        self.granted = answered
            .replace
            .filter(Metadata::can_check_file)
            .map(|entry| (answered.target.clone(), entry));
        Some(answered.target)
    }

    /// Finishes the directories whose `last` entry is `items[index]`, now done: the deepest
    /// first, each empty of anything to come by its turn. Writing into a directory changes its
    /// time, so a copy that `made` it gives it the attributes of its source only then, at its
    /// `targets`; a move removes the source, unless it is `kept`. So this work is done among the
    /// entries, where the time left of the job counts it, and an aborted copy keeps it.
    async fn finish_dirs(
        &mut self,
        items: &[Item<A::Path>],
        index: usize,
        last: &[usize],
        (targets, made): (&[Option<B::Path>], &[bool]),
        kept: &mut [bool],
    ) -> Result<(), Aborted> {
        let mut dir = if items[index].metadata.kind == FileKind::Dir {
            Some(index)
        } else {
            items[index].parent
        };
        while let Some(at) = dir.filter(|&at| last[at] == index) {
            let item = &items[at];
            if self.options.preserve
                && made[at]
                && let Some(target) = &targets[at]
            {
                self.attributes(target, &item.metadata).await?;
            }
            if self.options.remove_sources && !kept[at] {
                let connection = self.from.vfs.hold_connection();
                if !self.remove_source(items, at, connection).await? {
                    keep(kept, items, at);
                } else if item.parent.is_none()
                    && let Some(target) = &targets[at]
                {
                    self.placed(&item.source, target);
                }
            }
            dir = item.parent;
        }
        Ok(())
    }

    /// The open directory of the sources within `items[dir]`, as [`OpenDirs::reach`] gets
    /// there.
    async fn source_dir(
        &mut self,
        items: &[Item<A::Path>],
        dir: usize,
    ) -> Result<Held<A::Dir>, Aborted> {
        let reached = self.open.reach(
            self.from.vfs,
            self.reporter,
            self.from.report,
            dir,
            |at| items[at].parent,
            |at| &items[at].source,
        );
        reached.await.cloned().ok_or(Aborted)
    }

    /// Removes the source of `items[index]`, which is copied: one the job was given by its
    /// path, anything else in its directory, which the job holds open (ADR 0136); `false` if it
    /// stays. A file goes only while its name leads to the file the copy read, as it was then,
    /// and a symlink to the one counted: else it is not what was copied, as a file an editor
    /// saved anew or wrote to since, which is a failure.
    async fn remove_source(
        &mut self,
        items: &[Item<A::Path>],
        index: usize,
        current: impl Fn() -> bool + Send,
    ) -> Result<bool, Aborted> {
        let (from, item) = (self.from.vfs, &items[index]);
        let dir = item.metadata.kind == FileKind::Dir;
        let copied = match item.metadata.kind {
            FileKind::File | FileKind::Unknown => self.read.take(),
            _ => Some(item.metadata.clone()),
        };
        let within = if let Some(parent) = item.parent {
            match self.source_dir(items, parent).await? {
                Held::Open(within) => Some(within),
                Held::Gone => return Ok(true),
                Held::Kept => return Ok(false),
            }
        } else {
            self.open.clear();
            None
        };
        loop {
            let unchanged = if current() && !(dir && from.reconnected()) {
                leads_to(from, within.as_ref(), &item.source, copied.as_ref()).await
            } else {
                Ok(false)
            };
            let result = match unchanged {
                Ok(true) => match &within {
                    Some(within) => from.remove_in(within, &item.source, dir).await,
                    None if dir => from.remove_dir(&item.source).await,
                    None => from.remove_file(&item.source).await,
                },
                Ok(false) => Err(VfsError::Changed(item.source.display())),
                Err(error) => Err(error),
            };
            let error = match result {
                Ok(()) | Err(VfsError::NotFound(..)) => return Ok(true),
                Err(error) => error,
            };
            let path = (self.from.report)(&item.source);
            match self.reporter.ask(path, Step::Remove, error).await {
                Decision::Retry => {}
                Decision::Skip => return Ok(false),
                Decision::Abort => return Err(Aborted),
            }
        }
    }

    /// Where the sources go; `None` if the target is skipped.
    async fn destination(
        &mut self,
        target: B::Path,
        count: usize,
    ) -> Result<Option<Destination<B::Path>>, Aborted> {
        let to = self.to.vfs;
        // Rename may have put a different file aside. Restore it even if `target` now fails.
        while self.edited.is_some() && !self.aside.is_empty() {
            if self.reporter.cancelled().await {
                return Err(Aborted);
            }
            let Err(error) = self.restore_edit().await else {
                break;
            };
            let path = (self.to.report)(&target);
            match self.reporter.ask(path, Step::Rename, error).await {
                Decision::Retry => {}
                Decision::Skip => return Ok(None),
                Decision::Abort => return Err(Aborted),
            }
        }
        loop {
            let (step, error) = match to.metadata(&target).await {
                Ok(metadata) if self.edited.is_some() && metadata.kind != FileKind::File => {
                    (Step::Inspect, VfsError::Changed(target.display()))
                }
                Ok(metadata) if metadata.kind == FileKind::Dir => {
                    return Ok(Some(Destination::Into(target)));
                }
                Ok(_) | Err(VfsError::NotFound(..)) if count == 1 => {
                    return Ok(Some(match (target.parent(), target.name()) {
                        (Some(dir), Some(name)) => Destination::As {
                            name: name.to_vec(),
                            dir,
                        },
                        _ => Destination::Into(target),
                    }));
                }
                Err(VfsError::NotFound(..)) => match to.create_dir(&target).await {
                    Ok(()) => return Ok(Some(Destination::Into(target))),
                    Err(error) => (Step::Create, error),
                },
                Ok(_) => (
                    Step::Create,
                    VfsError::AlreadyExists(target.display(), None),
                ),
                Err(error) => (Step::Inspect, error),
            };
            match self
                .reporter
                .ask((self.to.report)(&target), step, error)
                .await
            {
                Decision::Retry => {}
                Decision::Skip => return Ok(None),
                Decision::Abort => return Err(Aborted),
            }
        }
    }

    /// Lists the trees under `sources`, parents before what they hold, and counts their
    /// bytes, reporting how many entries it has found, and the directories among them, after
    /// each source and each directory. Listings report symlinks without following them.
    async fn scan(&mut self, sources: Vec<A::Path>) -> Result<Vec<Item<A::Path>>, Aborted> {
        let from = self.from.vfs;
        let mut items: Vec<Item<A::Path>> = Vec::new();
        let mut dirs = Vec::new();
        // Those a move renamed come before.
        let before = self.dirs.total;
        for source in sources {
            let metadata = loop {
                if self.reporter.cancelled().await {
                    return Err(Aborted);
                }
                let inspected = from.symlink_metadata(&source).await.and_then(|metadata| {
                    if let Some(expected) = self.edited
                        && (metadata.kind != FileKind::File || *expected != metadata)
                    {
                        Err(VfsError::Changed(source.display()))
                    } else {
                        Ok(metadata)
                    }
                });
                match inspected {
                    Ok(metadata) => break Some(metadata),
                    Err(error) => {
                        let path = (self.from.report)(&source);
                        match self.reporter.ask(path, Step::Inspect, error).await {
                            Decision::Retry => {}
                            Decision::Skip => break None,
                            Decision::Abort => return Err(Aborted),
                        }
                    }
                }
            };
            let Some(metadata) = metadata else {
                self.outcome.skipped += 1;
                continue;
            };
            let name = source.name().unwrap_or_default().to_vec();
            self.add(&mut items, &mut dirs, source, None, name, metadata);
            self.reporter.report(Event::Scanning {
                items: items.len() as u64,
                dirs: self.dirs.total - before,
                bytes: self.bytes_total,
                skipped: self.outcome.skipped,
                errors: self.reporter.errors(),
            });
            while let Some(index) = dirs.pop() {
                let entries = loop {
                    if self.reporter.cancelled().await {
                        return Err(Aborted);
                    }
                    let dir: &Item<A::Path> = &items[index];
                    match from.list_dir(&dir.source).await {
                        Ok(entries) => break entries,
                        Err(error) => {
                            let path = (self.from.report)(&dir.source);
                            match self.reporter.ask(path, Step::List, error).await {
                                Decision::Retry => {}
                                Decision::Skip => {
                                    items[index].skip = true;
                                    break Vec::new();
                                }
                                Decision::Abort => return Err(Aborted),
                            }
                        }
                    }
                };
                for entry in entries {
                    let source = items[index].source.join_name(&entry.name);
                    let (name, metadata) = (entry.name, entry.metadata);
                    self.add(&mut items, &mut dirs, source, Some(index), name, metadata);
                }
                self.reporter.report(Event::Scanning {
                    items: items.len() as u64,
                    dirs: self.dirs.total - before,
                    bytes: self.bytes_total,
                    skipped: self.outcome.skipped,
                    errors: self.reporter.errors(),
                });
            }
        }
        Ok(items)
    }

    fn add(
        &mut self,
        items: &mut Vec<Item<A::Path>>,
        dirs: &mut Vec<usize>,
        source: A::Path,
        parent: Option<usize>,
        name: Vec<u8>,
        metadata: Metadata,
    ) {
        if metadata.kind == FileKind::Dir {
            dirs.push(items.len());
            self.dirs.total += 1;
        }
        let item = Item {
            source,
            parent,
            name,
            metadata,
            skip: false,
        };
        self.bytes_total += file_size(&item.metadata);
        items.push(item);
    }

    /// Reports that the job is at `current`, which goes to `target`, with the bytes of its
    /// `file` done.
    fn progress(&self, current: &A::Path, target: &B::Path, file: Option<Tally>) {
        self.reporter.report(Event::Progress(Progress {
            current: (self.from.report)(current),
            target: Some((self.to.report)(target)),
            items_done: self.outcome.done + self.outcome.skipped,
            items_total: self.items_total,
            dirs: (!self.renaming).then_some(self.dirs),
            skipped: self.outcome.skipped,
            errors: self.reporter.errors(),
            bytes_done: self.bytes_done,
            bytes_total: self.bytes_total,
            bytes_copied: self.bytes_copied,
            file,
        }));
    }

    /// Reports that `source`, one the job was given, is now at `target`.
    fn placed(&self, source: &A::Path, target: &B::Path) {
        self.reporter.report(Event::Placed {
            source: (self.from.report)(source),
            target: (self.to.report)(target),
        });
    }

    /// Counts an entry a move renamed or left as it renames them, if it is a directory.
    fn count_dir(&mut self, dir: bool) {
        self.dirs.done += u64::from(dir);
        self.dirs.total += u64::from(dir);
    }

    fn at_source(&self, path: &A::Path, step: Step, error: VfsError) -> Stop<L> {
        Stop::Failed((self.from.report)(path), step, error)
    }

    fn at_target(&self, path: &B::Path, step: Step, error: VfsError) -> Stop<L> {
        Stop::Failed((self.to.report)(path), step, error)
    }

    /// Makes the directory `target` for `items[index]`, or goes into one that is there, unless
    /// that is a source or in one, the source itself by its inode too; where it went, `made` if
    /// it made it. Where it is, from where the directory it is in is, the job keeps for what goes
    /// into it. A move keeps its source, as `kept`, where nothing tells that one there is not it.
    async fn copy_dir(
        &mut self,
        items: &[Item<A::Path>],
        index: usize,
        target: &B::Path,
        (made, kept): (&mut [bool], &mut [bool]),
    ) -> Result<Option<B::Path>, Stop<L>> {
        let (to, item) = (self.to.vfs, &items[index]);
        let parent = match item.parent {
            Some(parent) => self.real_dirs[parent].as_ref(),
            None => self
                .real_target
                .as_ref()
                .filter(|(dir, _)| target.parent().as_ref() == Some(dir))
                .map(|(_, real)| real),
        };
        let real = parent.map(|parent| parent.join_name(target.name().unwrap_or_default()));
        let (name, code) = match to.create_dir(target).await {
            Ok(()) => {
                self.real_dirs[index] = real;
                made[index] = true;
                return Ok(Some(target.clone()));
            }
            Err(VfsError::AlreadyExists(name, code)) => (name, code),
            Err(error) => return Err(self.at_target(target, Step::Create, error)),
        };
        let there = match to.symlink_metadata(target).await {
            Ok(link) if link.kind == FileKind::Symlink => {
                to.metadata(target).await.map(|there| (there, true))
            }
            there => there.map(|there| (there, false)),
        };
        match there {
            Ok((there, _)) if there.same_object(&item.metadata) => {
                Err(self.at_target(target, Step::Create, VfsError::SameFile(name)))
            }
            Ok((there, linked)) if there.kind == FileKind::Dir => {
                let unchecked = self.options.remove_sources
                    && unsure(item, &there)
                    && !self.dir_not_itself(item, target).await?;
                self.not_a_source_dir(items, &there, target)?;
                let (real, spelled) = (real.filter(|_| !linked), there.inode.is_none());
                self.real_dirs[index] = self.outside_sources(target, real, spelled).await?;
                if unchecked {
                    keep(kept, items, index);
                }
                Ok(Some(target.clone()))
            }
            _ => {
                let error = VfsError::AlreadyExists(name, code);
                Err(self.at_target(target, Step::Create, error))
            }
        }
    }

    /// Fails if `target`, a directory there that a move of the directory `item` goes into, is
    /// that source itself, where no inode tells, as through another alias of its host: an empty
    /// directory made in the target under a temporary name shows in the source. The target
    /// takes it, whose time a move changes, so that the source keeps its own where nothing
    /// moves; the source only where the target refuses it, as another user's, since the move
    /// may still remove what is in the source. Where neither takes it, as on a full disk or
    /// between a folder that only hands out files and one that only takes them, nothing shows:
    /// `false`, and each file within is looked at as it is copied.
    async fn dir_not_itself(
        &self,
        item: &Item<A::Path>,
        target: &B::Path,
    ) -> Result<bool, Stop<L>> {
        let (from, to) = (self.from.vfs, self.to.vfs);
        let _connections = (from.hold_connection(), to.hold_connection());
        let name = target.name().unwrap_or_default();
        let probe = temporary_name(name);
        let there = target.join_name(&probe);
        let (seen, removed) = match to.create_dir(&there).await {
            Ok(()) => {
                let made = to.symlink_metadata(&there).await;
                let seen = shows(from.symlink_metadata(&item.source.join_name(&probe)).await);
                let seen = seen.map_err(|error| self.at_source(&item.source, Step::Inspect, error));
                let removed = temporary::remove_probe(to, &there, made).await;
                (seen, removed.map_err(|error| (there.display(), error)))
            }
            Err(refused) => {
                // A name refused may be there all the same, as an NFS server tells of a retry.
                let probe = temporary_name(name);
                let (here, there) = (item.source.join_name(&probe), target.join_name(&probe));
                if let Err(error) = from.create_dir(&here).await {
                    let path = target.display();
                    tracing::warn!(
                        path,
                        ?refused,
                        ?error,
                        "cannot look whether a move goes into itself; its directories stay"
                    );
                    return Ok(false);
                }
                let made = from.symlink_metadata(&here).await;
                let seen = shows(to.symlink_metadata(&there).await);
                let seen = seen.map_err(|error| self.at_target(target, Step::Inspect, error));
                let removed = temporary::remove_probe(from, &here, made).await;
                (seen, removed.map_err(|error| (here.display(), error)))
            }
        };
        let confirmed = removed.is_ok();
        if let Err((path, error)) = removed {
            tracing::warn!(path, ?error, "cannot remove a directory made to look");
        }
        if !seen? {
            return Ok(confirmed);
        }
        let error = VfsError::SameFile(target.display());
        Err(self.at_target(target, Step::Create, error))
    }

    /// Where `target`, a directory there, is: at `real` if the job tells, else where its path
    /// leads, as a symlink's does; a failure if that is a source or in one, under names spelled
    /// otherwise too if `spelled`, where no inode tells. `None` where no source is on the
    /// target's file system.
    async fn outside_sources(
        &mut self,
        target: &B::Path,
        real: Option<B::Path>,
        spelled: bool,
    ) -> Result<Option<B::Path>, Stop<L>> {
        if self.real_sources.is_empty() {
            return Ok(None);
        }
        // Where it is told from the directory it is in, which was told so as the copy went
        // into it, names spelled otherwise matter only as deep as a source.
        let told = real.is_some();
        let there = if let Some(real) = real {
            real
        } else {
            let there = self.to.vfs.canonicalize(target).await;
            there.map_err(|error| self.at_target(target, Step::Inspect, error))?
        };
        let mut found = (self.real_sources.iter())
            .position(|(_, real)| within(real, &there))
            .map(|index| (index, self.real_sources[index].1 == there));
        if spelled && found.is_none() {
            let deep = depth(&there);
            for (index, (_, real)) in self.real_sources.iter().enumerate() {
                if told && depth(real) != deep {
                    continue;
                }
                let at = spelled_within(self.to.vfs, real, &there, &mut self.apart).await;
                if let Some(at) =
                    at.map_err(|error| self.at_target(target, Step::Inspect, error))?
                {
                    found = Some((index, at == there));
                    break;
                }
            }
        }
        let Some((index, itself)) = found else {
            return Ok(Some(there));
        };
        let error = if itself {
            VfsError::SameFile(target.display())
        } else {
            VfsError::IntoItself(self.real_sources[index].0.display())
        };
        Err(self.at_target(target, Step::Create, error))
    }

    /// Fails if `there`, the directory at `target` that a copy goes into, is one of the
    /// directories in `items`, which the sources hold, by its inode: the source itself if it is
    /// one the job was given.
    fn not_a_source_dir(
        &self,
        items: &[Item<A::Path>],
        there: &Metadata,
        target: &B::Path,
    ) -> Result<(), Stop<L>> {
        let Some(&at) = there.inode.and_then(|inode| self.source_dirs.get(&inode)) else {
            return Ok(());
        };
        let mut top = at;
        while let Some(parent) = items[top].parent {
            top = parent;
        }
        let error = if top == at {
            VfsError::SameFile(target.display())
        } else {
            VfsError::IntoItself(items[top].source.display())
        };
        Err(self.at_target(target, Step::Create, error))
    }

    /// Readies what [`Job::copy_dir`] knows of `items`, about to be copied: where the
    /// directories it goes into are, as it learns, and within one file system, the directories
    /// the sources hold, by their inodes.
    fn know_dirs(&mut self, items: &[Item<A::Path>]) {
        self.real_dirs = vec![None; items.len()];
        self.source_dirs.clear();
        if self.real_target.is_none() {
            return;
        }
        for (index, item) in items.iter().enumerate() {
            if let (FileKind::Dir, Some(inode)) = (item.metadata.kind, item.metadata.inode) {
                self.source_dirs.insert(inode, index);
            }
        }
    }

    /// What to do about the name `target` of a copy of `item`: free, or taken by something
    /// that the answer to a question, or an earlier answer for it or for all, says to replace or
    /// keep, or to leave for another name, which `target` becomes. A directory there is a
    /// failure: a file does not replace one; so is the source itself, which a copy would empty.
    async fn plan(&mut self, item: &Item<A::Path>, target: &mut B::Path) -> Result<Plan, Stop<L>> {
        loop {
            let existing = match self.to.vfs.symlink_metadata(target).await {
                Ok(existing) => existing,
                Err(VfsError::NotFound(..)) => return Ok(Plan::New),
                Err(error) => return Err(self.at_target(target, Step::Inspect, error)),
            };
            if existing.same_object(&item.metadata) {
                let error = VfsError::SameFile(target.display());
                return Err(self.at_target(target, Step::Create, error));
            }
            if self.edited.is_some() && existing.kind != FileKind::File {
                return Err(self.at_target(
                    target,
                    Step::Inspect,
                    VfsError::Changed(target.display()),
                ));
            }
            if existing.kind == FileKind::Dir {
                let error = VfsError::AlreadyExists(target.display(), None);
                return Err(self.at_target(target, Step::Create, error));
            }
            if self
                .granted
                .as_ref()
                .is_some_and(|(path, meta)| path == target && meta == &existing)
            {
                return Ok(Plan::Replace(existing));
            }
            let next = match self.policy.clone() {
                Some(policy) => self.by_policy(policy, item, target, &existing).await?,
                None => self.ask_taken(item, target, &existing).await?,
            };
            match next {
                Next::Plan(plan) => return Ok(plan),
                Next::To(path) => {
                    *target = path;
                    // Until its first bytes arrive, if any, nothing else says the new name.
                    self.progress(&item.source, target, data(item, 0));
                }
            }
        }
    }

    /// Asks what to do about `existing`, the entry at `target` that a copy of `item` would
    /// replace, and keeps the answer for the rest.
    async fn ask_taken(
        &mut self,
        item: &Item<A::Path>,
        target: &B::Path,
        existing: &Metadata,
    ) -> Result<Next<B::Path>, Stop<L>> {
        let name = target.name().unwrap_or_default();
        let free = match target.parent() {
            Some(dir) => free_name(self.to.vfs, &dir, name).await.ok(),
            None => None,
        };
        let free = free
            .as_ref()
            .and_then(VfsPath::name)
            .map_or_else(|| numbered(name, 2), <[u8]>::to_vec);
        let source = (self.from.report)(&item.source);
        let reported = (self.to.report)(target);
        let (source_metadata, target_metadata) = (item.metadata.clone(), existing.clone());
        let answer = self
            .reporter
            .question(|reply| Event::Exists {
                source,
                target: reported,
                source_metadata,
                target_metadata,
                free,
                reply,
            })
            .await;
        let Conflict { this, rest } = answer.unwrap_or(Conflict::once(Choice::Abort));
        let renamed = match &this {
            Choice::Rename(path) => Some(B::Path::from_bytes(path)),
            _ => None,
        };
        self.policy = Policy::of(&this, rest, renamed.as_ref());
        match (this, renamed) {
            (Choice::Overwrite, _) => Ok(Next::Plan(Plan::Replace(existing.clone()))),
            (Choice::Skip, _) => Ok(Next::Plan(Plan::Skip)),
            (Choice::Rename(_), Some(path)) => Ok(Next::To(path)),
            (Choice::Rename(_) | Choice::Abort, _) => Err(Stop::Aborted),
        }
    }

    /// What an earlier answer for all says to do about `existing`, the entry at `target` that a
    /// copy of `item` would replace.
    async fn by_policy(
        &self,
        policy: Policy<B::Path>,
        item: &Item<A::Path>,
        target: &B::Path,
        existing: &Metadata,
    ) -> Result<Next<B::Path>, Stop<L>> {
        let (there, source) = (existing, &item.metadata);
        let replace = match policy {
            Policy::OverwriteAll => true,
            Policy::SkipAll => false,
            Policy::RenameAll(dir) => {
                let name = target.name().unwrap_or_default();
                return match free_name(self.to.vfs, &dir, name).await {
                    Ok(path) => Ok(Next::To(path)),
                    Err(error) => Err(self.at_target(target, Step::Inspect, error)),
                };
            }
            // A directory that a move would put in a file's place has no size or time to weigh
            // against the file's, which keeps it.
            _ if source.kind == FileKind::Dir => false,
            // Unknown times keep the target.
            Policy::OverwriteOlder => matches!(
                (there.modified, source.modified),
                (Some(there), Some(source)) if there < source
            ),
            Policy::OverwriteSmaller => matches!(
                (there.size, source.size),
                (Some(there), Some(source)) if there < source
            ),
            Policy::OverwriteLarger => matches!(
                (there.size, source.size),
                (Some(there), Some(source)) if there > source
            ),
            Policy::OverwriteSizeDiffers => matches!(
                (there.size, source.size),
                (Some(there), Some(source)) if there != source
            ),
        };
        Ok(Next::Plan(if replace {
            Plan::Replace(existing.clone())
        } else {
            Plan::Skip
        }))
    }

    /// Copies a symlink, as a symlink; where it went, or `None` if the name is taken and stays.
    /// What it replaces stays until a link made under a temporary name takes its place.
    async fn copy_link(
        &mut self,
        item: &Item<A::Path>,
        target: &B::Path,
        within: Option<&Held<A::Dir>>,
    ) -> Result<Option<B::Path>, Stop<L>> {
        let (from, to) = (self.from.vfs, self.to.vfs);
        let _connection = to.hold_connection();
        let mut target = target.clone();
        let plan = self.plan(item, &mut target).await?;
        if matches!(plan, Plan::Skip) {
            return Ok(None);
        }
        let read = match within {
            None => from.read_link(&item.source).await,
            Some(Held::Open(dir)) => from.read_link_in(dir, &item.source).await,
            Some(Held::Gone | Held::Kept) => Err(VfsError::NotFound(item.source.display(), None)),
        };
        let link = read.map_err(|error| self.at_source(&item.source, Step::Read, error))?;
        // A move removes its source once the link is made: made under a temporary name first, it
        // shows whether the target is that source, where no inode tells.
        if let Plan::Replace(there) = &plan {
            return self
                .link_over((item, open(within)), there, &link, target)
                .await;
        }
        to.create_symlink(&link, &target)
            .await
            .map_err(|error| self.at_target(&target, Step::Create, error))?;
        Ok(Some(target))
    }

    /// Makes a symlink to `link` under a temporary name beside `target`, and renames it over
    /// `there`, what is there, as [`Self::replace`] does a file, unless that is the source;
    /// where it went, or `None` if skipped.
    async fn link_over(
        &mut self,
        (item, within): (&Item<A::Path>, Option<&A::Dir>),
        there: &Metadata,
        link: &[u8],
        target: B::Path,
    ) -> Result<Option<B::Path>, Stop<L>> {
        let to = self.to.vfs;
        let temporary = temporary::link(to, &target, temporary::Link::Symbolic(link))
            .await
            .map_err(|error| self.at_target(&target, Step::Create, error))?;
        let result = match self
            .not_itself((item, within), there, &temporary.path, &target)
            .await
        {
            Ok(()) => self.replace(&temporary, &target, there).await,
            Err(stop) => Err(stop),
        };
        if result.is_err() {
            temporary.discard(to).await;
        }
        result.map(|()| Some(target))
    }
}

impl<A: Vfs, L> Job<'_, '_, A, LocalFs, L> {
    /// Recheck the file and every directory below the selected root on each attempt. Only the
    /// selected root itself may be a symlink.
    async fn download(
        &mut self,
        source: &A::Path,
        item: Option<&A::Path>,
        target: &mut LocalTempFile,
    ) -> Result<(), Stop<L>> {
        let from = self.from.vfs;
        let _connection = from.hold_connection();
        let path = item.unwrap_or(source);
        let inspect = async {
            match item {
                Some(path) => from.check_entry(source, path, FileKind::File).await,
                None => from.symlink_metadata(source).await,
            }
        };
        let metadata = self
            .reporter
            .unless_cancelled(inspect)
            .await
            .ok_or(Stop::Aborted)?
            .map_err(|error| self.at_source(path, Step::Inspect, error))?;
        if metadata.kind != FileKind::File {
            return Err(self.at_source(path, Step::Inspect, VfsError::Changed(path.display())));
        }
        let item = Item {
            source: path.clone(),
            parent: None,
            name: Vec::new(),
            metadata,
            skip: false,
        };
        self.bytes_done = 0;
        self.bytes_total = file_size(&item.metadata);
        self.progress(path, target.path(), data(&item, 0));
        let mut reader = self
            .reporter
            .unless_cancelled(from.open_regular_file(path))
            .await
            .ok_or(Stop::Aborted)?
            .map_err(|error| self.at_source(path, Step::Read, error))?;
        if reader
            .metadata()
            .is_some_and(|opened| *opened != item.metadata)
        {
            return Err(self.at_source(path, Step::Read, VfsError::Changed(path.display())));
        }
        let unchanged = || temporary::verify(from, path, &item.metadata);
        self.reporter
            .unless_cancelled(unchanged())
            .await
            .ok_or(Stop::Aborted)?
            .map_err(|error| self.at_source(path, Step::Inspect, error))?;
        // Wait for creation even on cancellation: the owner must know whether it has a file.
        let mut writer = target
            .create()
            .await
            .map_err(|error| self.at_target(target.path(), Step::Create, error))?;
        self.transfer(&item, &mut reader, &mut writer, target.path(), Some(0o600))
            .await?;
        self.reporter
            .unless_cancelled(writer.finish())
            .await
            .ok_or(Stop::Aborted)?
            .map_err(|error| self.at_target(target.path(), Step::Write, error))?;
        self.reporter
            .unless_cancelled(unchanged())
            .await
            .ok_or(Stop::Aborted)?
            .map_err(|error| self.at_source(path, Step::Inspect, error))
    }
}

impl<A: Vfs, B: Vfs, L> Job<'_, '_, A, B, L> {
    /// Copies a file to `target`, through a temporary name if the copy is atomic, or if it
    /// replaces a file that may be its source; where it went, or `None` if the name is taken
    /// and stays. What it wrote goes again if it does not finish.
    async fn copy_file(
        &mut self,
        item: &Item<A::Path>,
        target: &B::Path,
        within: Option<&Held<A::Dir>>,
    ) -> Result<Option<B::Path>, Stop<L>> {
        let _connection = self.to.vfs.hold_connection();
        if self.edited.is_some() {
            self.restore_edit()
                .await
                .map_err(|error| self.at_target(target, Step::Rename, error))?;
        }
        let mut target = target.clone();
        let mut plan = self.plan(item, &mut target).await?;
        let before = (self.bytes_done, self.bytes_total);
        while !matches!(plan, Plan::Skip) {
            let (mut reader, opened) = self.open_source(item, within).await?;
            if let Plan::Replace(there) = &plan
                && opened.same_object(there)
            {
                return Err(self.at_target(
                    &target,
                    Step::Create,
                    VfsError::SameFile(target.display()),
                ));
            }
            let existing = plan.existing();
            let mode = if self.options.preserve {
                opened.permissions
            } else if self.edited.is_some() {
                Some(
                    existing
                        .and_then(temporary::replacement_mode)
                        .unwrap_or(0o600),
                )
            } else {
                existing.and_then(temporary::replacement_mode)
            };
            let (mut writer, mut created, atomic) =
                self.open_copy(&opened, &target, existing, mode).await?;
            self.read = Some(opened);
            let moved = async {
                if atomic && let Plan::Replace(there) = &plan {
                    self.not_itself((item, open(within)), there, &created.probe, &target)
                        .await?;
                }
                let set_mode = mode.filter(|_| atomic || self.options.preserve);
                self.transfer(item, &mut reader, &mut writer, &target, set_mode)
                    .await
            }
            .await;
            let result = async {
                let recorded = created
                    .record(&mut writer, moved.is_ok())
                    .await
                    .map_err(|error| self.at_target(&target, Step::Inspect, error));
                moved.and(recorded)?;
                self.reporter
                    .unless_cancelled(writer.finish())
                    .await
                    .ok_or(Stop::Aborted)?
                    .map_err(|error| self.at_target(&target, Step::Write, error))?;
                if !atomic {
                    created
                        .check(self.to.vfs)
                        .await
                        .map_err(|error| self.at_target(&target, Step::Inspect, error))?;
                    return Ok(None);
                }
                if let Some(expected) = self.edited {
                    temporary::verify(self.from.vfs, &item.source, expected)
                        .await
                        .map_err(|error| self.at_source(&item.source, Step::Inspect, error))?;
                }
                self.publish((item, open(within)), &created, &mut target, &plan)
                    .await
            }
            .await;
            if matches!(result, Ok(None)) {
                created.remove_dir(self.to.vfs).await;
                return Ok(Some(target));
            }
            if atomic || matches!(plan, Plan::New) {
                self.leftovers.extend(created.discard(self.to.vfs).await);
            }
            let Some(next) = result? else { break };
            plan = next;
            (self.bytes_done, self.bytes_total) = before;
        }
        Ok(None)
    }

    async fn open_source(
        &self,
        item: &Item<A::Path>,
        within: Option<&Held<A::Dir>>,
    ) -> Result<(A::Reader, Metadata), Stop<L>> {
        let from = self.from.vfs;
        let opened = match within {
            None => from.open_regular_file(&item.source).await,
            Some(Held::Open(dir)) => from.open_file_in(dir, &item.source).await,
            Some(Held::Gone | Held::Kept) => Err(VfsError::NotFound(item.source.display(), None)),
        };
        let reader = opened.map_err(|error| self.at_source(&item.source, Step::Read, error))?;
        let opened = match reader.metadata() {
            Some(opened) => opened.clone(),
            None => look(from, open(within), &item.source)
                .await
                .map_err(|error| self.at_source(&item.source, Step::Inspect, error))?,
        };
        if self.edited.is_some_and(|expected| opened != *expected) {
            return Err(self.at_source(
                &item.source,
                Step::Read,
                VfsError::Changed(item.source.display()),
            ));
        }
        if within.is_none() || opened.inode.is_none() {
            temporary::verify(from, &item.source, &opened)
                .await
                .map_err(|error| self.at_source(&item.source, Step::Read, error))?;
        }
        Ok((reader, opened))
    }

    async fn open_copy(
        &self,
        opened: &Metadata,
        target: &B::Path,
        existing: Option<&Metadata>,
        mode: Option<u32>,
    ) -> Result<(B::Writer, Created<B::Path>, bool), Stop<L>> {
        let to = self.to.vfs;
        let atomic = self.options.atomic
            || mode.is_some_and(|mode| mode & 0o044 != 0o044)
            || existing
                .is_some_and(|there| there.kind != FileKind::File || may_be_source(opened, there));
        if atomic {
            let (writer, created) = temporary::file(to, target, mode.is_some())
                .await
                .map_err(|error| self.at_target(target, Step::Create, error))?;
            return Ok((writer, created, true));
        }
        let (writer, created) = temporary::direct(to, target, existing)
            .await
            .map_err(|error| self.at_target(target, Step::Create, error))?;
        Ok((writer, created, false))
    }

    /// Fails if `there`, at `target`, which a copy of `item` is to replace by `temporary`, made
    /// beside it, is the source itself, where no inode tells: `temporary` shows in the source's
    /// directory, and the name of the target there leads to the source, as through another
    /// alias of its host, or from the local file system that reaches the host's files. A hard
    /// link of the source is not the source, and the copy replaces it.
    async fn not_itself(
        &self,
        (item, within): (&Item<A::Path>, Option<&A::Dir>),
        there: &Metadata,
        temporary: &B::Path,
        target: &B::Path,
    ) -> Result<(), Stop<L>> {
        let from = self.from.vfs;
        let (Some(dir), Some(probe), Some(name)) =
            (item.source.parent(), temporary.name(), target.name())
        else {
            return Ok(());
        };
        if !unsure(item, there) {
            return Ok(());
        }
        let inspect = |error: VfsError| self.at_source(&item.source, Step::Inspect, error);
        match look(from, within, &dir.join_name(probe)).await {
            Ok(_) => {}
            Err(VfsError::NotFound(..)) => return Ok(()),
            Err(error) => return Err(inspect(error)),
        }
        // The target is in the source's directory.
        let itself = if item.source.name() == Some(name) {
            true
        } else {
            let other = dir.join_name(name);
            let here = look(from, within, &item.source).await.map_err(inspect)?;
            let there = look(from, within, &other).await.map_err(inspect)?;
            let respelled = spelled_otherwise(from, (&item.source, &here), (&other, &there));
            respelled.await.map_err(inspect)?
        };
        if !itself {
            return Ok(());
        }
        let error = VfsError::SameFile(target.display());
        Err(self.at_target(target, Step::Create, error))
    }

    /// A late conflict may change the directory or the permissions needed from the first byte.
    /// In either case return the new plan to start over with a suitable temporary file.
    async fn publish(
        &mut self,
        (item, within): (&Item<A::Path>, Option<&A::Dir>),
        created: &Created<B::Path>,
        target: &mut B::Path,
        plan: &Plan,
    ) -> Result<Option<Plan>, Stop<L>> {
        let to = self.to.vfs;
        if let Plan::Replace(there) = plan {
            self.replace(created, target, there).await?;
            return Ok(None);
        }
        loop {
            created
                .check(to)
                .await
                .map_err(|error| self.at_target(target, Step::Inspect, error))?;
            let renamed = if self.edited.is_some() {
                let check = || rename::check_stop(Some(&self.reporter.cancel));
                to.publish_file(&created.path, target, check, || self.published = true)
                    .await
            } else {
                to.rename(&created.path, target, false).await
            };
            match renamed {
                Ok(()) => return Ok(None),
                Err(_) if self.edited.is_some() && self.reporter.cancel.is_cancelled() => {
                    return Err(Stop::Aborted);
                }
                Err(VfsError::AlreadyExists(..)) => {}
                Err(error) => return Err(self.at_target(target, Step::Rename, error)),
            }
            let next = self.plan(item, target).await?;
            if target.parent() != created.probe.parent() {
                return Ok(Some(next));
            }
            match &next {
                Plan::New => {}
                Plan::Replace(there) if self.options.preserve => {
                    if self
                        .read
                        .as_ref()
                        .is_some_and(|opened| opened.same_object(there))
                    {
                        return Err(self.at_target(
                            target,
                            Step::Create,
                            VfsError::SameFile(target.display()),
                        ));
                    }
                    self.not_itself((item, within), there, &created.probe, target)
                        .await?;
                    self.replace(created, target, there).await?;
                    return Ok(None);
                }
                Plan::Replace(_) | Plan::Skip => return Ok(Some(next)),
            }
        }
    }

    async fn replace(
        &mut self,
        created: &Created<B::Path>,
        target: &B::Path,
        there: &Metadata,
    ) -> Result<(), Stop<L>> {
        let upload = self.edited.map(|_| rename::Upload {
            cancel: &self.reporter.cancel,
            published: &mut self.published,
            aside: &mut self.aside,
        });
        match rename::replace(self.to.vfs, created, target, there, upload).await {
            Ok(()) => Ok(()),
            Err(Aside::Left(error, aside)) => {
                let stop = self.at_target(target, Step::Rename, error);
                self.aside.push(*aside);
                Err(stop)
            }
            Err(_) if self.edited.is_some() && self.reporter.cancel.is_cancelled() => {
                Err(Stop::Aborted)
            }
            Err(error) => Err(self.at_target(target, Step::Rename, error.into())),
        }
    }

    /// An edit has one destination. Keep the record through a timeout or conflict: treating
    /// the missing destination as a new file would lose its permissions on the next attempt.
    async fn restore_edit(&mut self) -> Result<(), VfsError> {
        if let Some(original) = self.aside.last() {
            let _connection = self.to.vfs.hold_connection();
            original.restore_edit(self.to.vfs).await?;
            self.aside.pop();
        }
        Ok(())
    }

    /// Puts back what a rename put aside and could not put back itself, as when the connection
    /// was lost, once its failure is answered: a retry finds it where it was, and a skip leaves
    /// it so. If that fails too, it stays aside for the next answer, unless it is gone or its
    /// name is taken.
    async fn recover(&mut self) {
        if self.edited.is_some() {
            let _ = self.restore_edit().await;
        } else {
            put_back(self.to.vfs, &mut self.aside).await;
        }
        temporary::retry(self.to.vfs, &mut self.leftovers).await;
    }

    /// Moves the data of `item` from `reader` to `writer`, which writes for `target`, and gives
    /// it the attributes of `item` if the copy preserves them. Bytes count as they arrive, which
    /// on a host is when the server has taken them. Failures name `target`, not a temporary
    /// name the user never sees. A cancel stops the waits for data.
    async fn transfer(
        &mut self,
        item: &Item<A::Path>,
        reader: &mut A::Reader,
        writer: &mut B::Writer,
        target: &B::Path,
        permissions: Option<u32>,
    ) -> Result<(), Stop<L>> {
        let mut counted = 0;
        loop {
            if self.reporter.cancelled().await {
                return Err(Stop::Aborted);
            }
            let chunk = self
                .reporter
                .unless_cancelled(reader.read())
                .await
                .ok_or(Stop::Aborted)?
                .map_err(|error| self.at_source(&item.source, Step::Read, error))?;
            let Some(chunk) = chunk else { break };
            let wrote = self.reporter.unless_cancelled(writer.write(chunk)).await;
            // What the server took before a write it refused still counts.
            self.arrived((item, target), writer, &mut counted);
            wrote
                .ok_or(Stop::Aborted)?
                .map_err(|error| self.at_target(target, Step::Write, error))?;
        }
        loop {
            let more = self.reporter.unless_cancelled(writer.settle()).await;
            self.arrived((item, target), writer, &mut counted);
            let more = more
                .ok_or(Stop::Aborted)?
                .map_err(|error| self.at_target(target, Step::Write, error))?;
            if !more {
                break;
            }
            if self.reporter.cancelled().await {
                return Err(Stop::Aborted);
            }
        }
        // Through the file open, which another program cannot swap for a symlink to its own.
        let modified = reader
            .metadata()
            .unwrap_or(&item.metadata)
            .modified
            .filter(|_| self.options.preserve || self.edited.is_some());
        if permissions.is_some() || modified.is_some() {
            self.reporter
                .unless_cancelled(writer.set_attributes(permissions, modified))
                .await
                .ok_or(Stop::Aborted)?
                .map_err(|error| self.at_target(target, Step::SetAttributes, error))?;
        }
        Ok(())
    }

    /// Counts what has arrived through `writer` beyond the `counted` bytes of `item`, and
    /// reports it if there is any, at `target`. Bytes beyond the size the file had when it was
    /// counted add to the total, so that the bytes done never go past it.
    fn arrived(
        &mut self,
        (item, target): (&Item<A::Path>, &B::Path),
        writer: &B::Writer,
        counted: &mut u64,
    ) {
        let new = writer.written().saturating_sub(*counted);
        if new > 0 {
            let size = file_size(&item.metadata);
            let beyond = |bytes: u64| bytes.saturating_sub(size);
            self.bytes_total += beyond(*counted + new) - beyond(*counted);
            *counted += new;
            self.bytes_done += new;
            self.bytes_copied += new;
            self.progress(&item.source, target, data(item, *counted));
        }
    }

    /// Gives a directory made by the copy the attributes of its source, through the directory
    /// opened without following a symlink that may have taken its name.
    async fn attributes(&mut self, dir: &B::Path, metadata: &Metadata) -> Result<(), Aborted> {
        let to = self.to.vfs;
        loop {
            let set = match to.open_dir(None, dir).await {
                Ok(opened) => {
                    let (permissions, modified) = (metadata.permissions, metadata.modified);
                    to.set_dir_attributes(&opened, dir, permissions, modified)
                        .await
                }
                Err(error) => Err(error),
            };
            let Err(error) = set else {
                return Ok(());
            };
            match self
                .reporter
                .ask((self.to.report)(dir), Step::SetAttributes, error)
                .await
            {
                Decision::Retry => {}
                Decision::Skip => return Ok(()),
                Decision::Abort => return Err(Aborted),
            }
        }
    }
}

/// Whether `path`, in `within` if given, else from where it is named, still leads to the object
/// `copied`, as it was then. A directory changes as its children leave.
// shortcut: the name can still change between this look and the removal, a step apart, and a
// write in place of the same size within the tick of the clock that stamped the last one shows
// no change; remove by handle, and compare the change time too, if that matters.
async fn leads_to<V: Vfs>(
    vfs: &V,
    within: Option<&V::Dir>,
    path: &V::Path,
    copied: Option<&Metadata>,
) -> Result<bool, VfsError> {
    let Some(copied) = copied else {
        return Ok(false);
    };
    if copied.kind == FileKind::Dir {
        let now = look(vfs, within, path).await?;
        return Ok(now.kind == FileKind::Dir && now.inode == copied.inode);
    }
    if !copied.can_check_file() {
        return Ok(false);
    }
    let now = look(vfs, within, path).await?;
    Ok(now == *copied)
}

/// The metadata of `path`, in `within` if given, else from where it is named, without following
/// a symlink.
async fn look<V: Vfs>(
    vfs: &V,
    within: Option<&V::Dir>,
    path: &V::Path,
) -> Result<Metadata, VfsError> {
    match within {
        Some(within) => vfs.symlink_metadata_in(within, path).await,
        None => vfs.symlink_metadata(path).await,
    }
}

/// The directory that a job holds open, if it does.
fn open<D>(within: Option<&Held<D>>) -> Option<&D> {
    match within {
        Some(Held::Open(dir)) => Some(dir),
        _ => None,
    }
}

/// Whether no inode rules out that `there`, what a copy of `item` replaces, is its source.
fn unsure<P>(item: &Item<P>, there: &Metadata) -> bool {
    item.metadata.inode.is_none() || there.inode.is_none()
}

/// Two hosts may alias one another. A host and a local disk may share a file through NFS.
fn may_be_source(opened: &Metadata, there: &Metadata) -> bool {
    match (opened.inode, there.inode) {
        (None, None) => true,
        (Some(_), Some(_)) => false,
        _ => alike(opened, there),
    }
}

/// Whether `seen`, a look at a name, found something there.
fn shows(seen: Result<Metadata, VfsError>) -> Result<bool, VfsError> {
    match seen {
        Ok(_) => Ok(true),
        Err(VfsError::NotFound(..)) => Ok(false),
        Err(error) => Err(error),
    }
}

/// Whether `a` and `b` may be one file, as their sizes and their times tell, to the second, as
/// SFTP keeps them; what is not known may be.
fn alike(a: &Metadata, b: &Metadata) -> bool {
    let seconds = |time: Option<SystemTime>| {
        let since = time.and_then(|time| time.duration_since(SystemTime::UNIX_EPOCH).ok());
        since.map(|since| since.as_secs())
    };
    let agree = |a: Option<u64>, b: Option<u64>| a.zip(b).is_none_or(|(a, b)| a == b);
    agree(a.size, b.size) && agree(seconds(a.modified), seconds(b.modified))
}

#[cfg(test)]
mod tests;
