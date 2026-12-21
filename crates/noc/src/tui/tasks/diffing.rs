//! Directory comparisons: only paired directories are visited, and only paired regular files
//! are copied or passed to `diff`. All paths in the result name the originals.

use std::collections::BTreeMap;
use std::ffi::OsStr;
use std::fmt::Write as _;
use std::os::unix::ffi::OsStrExt as _;
use std::path::{Path, PathBuf};
use std::time::Duration;

use jiff::tz::TimeZone;
use noc_diff::{CopyNames, DiffChunk, Layout, StreamLayout};
use noc_ops::{Decision, Endpoint, Reporter, Step};
use noc_tools::diff::{Diff, from_shared};
use noc_vfs::{DirEntry, FileKind, LocalFs, Location, Vfs, VfsError, VfsPath as _};
use tokio::sync::{mpsc, oneshot, watch};
use tokio::time::Instant;
use tokio_util::sync::CancellationToken;

use super::{
    CompareFailure, Controls, DiffDir, Done, FIND_REPORTS, HostHandle, Rejoin, batching,
    compare_files, describe, jobs, share,
};
use crate::i18n::fl;
use crate::tui::app::TreeRequest;
use crate::tui::describe::Reason;
use crate::tui::panel::child;

#[derive(Debug)]
pub(crate) enum TreeEvent {
    Progress(TreeProgress),
    Permission(oneshot::Sender<()>),
    Chunk(Box<DiffChunk>),
    Finished(Result<(), Reason>),
    Aborted,
}

#[derive(Debug, Clone, Copy)]
pub(crate) enum TreeStage {
    Scanning,
    Downloading { done: u64, total: Option<u64> },
    Comparing,
    Formatting,
}

#[derive(Debug, Clone)]
pub(crate) struct TreeProgress {
    pub(crate) stage: TreeStage,
    pub(crate) path: Location,
    pub(crate) dirs: u64,
    pub(crate) files: u64,
    pub(crate) differences: u64,
}

impl TreeProgress {
    pub(crate) fn new(roots: &[Location; 2]) -> Self {
        let path = roots
            .iter()
            .find(|r| matches!(r, Location::Remote { .. }))
            .unwrap_or(&roots[0]);
        Self {
            stage: TreeStage::Scanning,
            path: path.clone(),
            dirs: 0,
            files: 0,
            differences: 0,
        }
    }
}

/// One complete pair or message. Names apply only to this pair, before joining batches.
struct Piece {
    bytes: Vec<u8>,
    names: Option<CopyNames>,
}

enum Stop {
    Aborted,
    Error(Reason),
}

impl From<VfsError> for Stop {
    fn from(error: VfsError) -> Self {
        Self::Error(describe::vfs_reason(&error))
    }
}

struct Tree<'a> {
    id: u64,
    sides: [Side; 2],
    labels: [PathBuf; 2],
    on_host: bool,
    diff: Diff,
    delay: Duration,
    dir: PathBuf,
    copies: Option<DiffDir>,
    cancel: CancellationToken,
    reporter: Reporter<Location>,
    done: &'a mpsc::UnboundedSender<Done>,
    status: watch::Sender<TreeProgress>,
    output: mpsc::Sender<Piece>,
    trouble: Option<Reason>,
}

/// The worker owns the directory until the last transfer has stopped, even if the viewer
/// closes. A bounded queue lets layout run during the next request without buffering a tree.
pub(super) async fn run(
    request: TreeRequest,
    controls: Controls,
    diff: Diff,
    done: mpsc::UnboundedSender<Done>,
    delay: Duration,
) {
    let TreeRequest {
        id,
        roots,
        hosts,
        dir,
        layout,
        cancel,
        ..
    } = request;
    let (status, updates) = watch::channel(TreeProgress::new(&roots));
    let (events, incoming) = mpsc::unbounded_channel();
    let (output, pieces) = mpsc::channel(16);
    let reports = batching::tree_reports(incoming, id, &done, status.clone());
    let progress = report_progress(id, updates, &done);
    let formatting = format_pieces(id, pieces, layout, &done, &cancel);
    let labels = labels(&roots);
    let on_host = matches!(
        &roots,
        [Location::Remote { host, .. }, Location::Remote { host: other, .. }] if host == other
    );
    let [a, b] = roots;
    let [first, second] = hosts;
    let sides = [(a, first), (b, second)].map(|(root, host)| Side {
        root,
        fs: host.map(Rejoin::new),
    });
    let tree = Tree {
        id,
        sides,
        labels,
        on_host,
        diff,
        delay,
        dir,
        copies: None,
        cancel: cancel.clone(),
        reporter: controls.reporter(events),
        done: &done,
        status,
        output,
        trouble: None,
    };
    let mut work = std::pin::pin!(async { tokio::join!(tree.run(), reports, formatting) });
    let (result, (), formatted) = tokio::select! {
        result = &mut work => result,
        () = progress => work.await,
    };
    let event = if cancel.is_cancelled() {
        TreeEvent::Aborted
    } else {
        match formatted.and(result) {
            Ok(()) => TreeEvent::Finished(Ok(())),
            Err(Stop::Aborted) => TreeEvent::Aborted,
            Err(Stop::Error(reason)) => TreeEvent::Finished(Err(reason)),
        }
    };
    let _ = done.send(Done::Tree { id, event });
}

async fn report_progress(
    id: u64,
    mut updates: watch::Receiver<TreeProgress>,
    done: &mpsc::UnboundedSender<Done>,
) {
    while updates.changed().await.is_ok() {
        let event = TreeEvent::Progress(updates.borrow_and_update().clone());
        if done.send(Done::Tree { id, event }).is_err() {
            break;
        }
        tokio::time::sleep(FIND_REPORTS).await;
    }
}

async fn format_pieces(
    id: u64,
    mut pieces: mpsc::Receiver<Piece>,
    layout: Layout,
    done: &mpsc::UnboundedSender<Done>,
    cancel: &CancellationToken,
) -> Result<(), Stop> {
    let mut stream = StreamLayout::new(layout);
    let mut next = Instant::now();
    while let Some(first) = pieces.recv().await {
        let mut size = first.bytes.len();
        let mut batch = vec![first];
        while size < 256 * 1024 && Instant::now() < next {
            let Ok(Some(piece)) = tokio::time::timeout_at(next, pieces.recv()).await else {
                break;
            };
            size += piece.bytes.len();
            batch.push(piece);
        }
        let token = cancel.clone();
        let render = move || {
            let mut unified = Vec::with_capacity(size);
            for Piece { bytes, names } in batch {
                if let Some(names) = names {
                    unified.extend(names.original(&bytes, &token)?);
                } else {
                    unified.extend(bytes);
                }
                if !unified.ends_with(b"\n") {
                    unified.push(b'\n');
                }
            }
            let chunk =
                stream.push(unified, &noc_locale::current(), &TimeZone::system(), &token)?;
            Some((stream, chunk))
        };
        let (updated, chunk) = tokio::task::spawn_blocking(render)
            .await
            .map_err(|error| Stop::Error(describe::reason(&error)))?
            .ok_or(Stop::Aborted)?;
        stream = updated;
        let event = TreeEvent::Chunk(Box::new(chunk));
        done.send(Done::Tree { id, event })
            .map_err(|_| Stop::Aborted)?;
        next = Instant::now() + FIND_REPORTS;
    }
    Ok(())
}

/// `R` reuses a selection that can have changed kind. A directly selected link may lead to a
/// file. A download must still be the file the worker created.
pub(super) async fn check_files(
    files: [&Location; 2],
    host: Option<&HostHandle>,
    copies: &[PathBuf],
    dirs: &[DiffDir],
) -> Result<(), Reason> {
    let Some(fs) = share(host.cloned()).await else {
        return Err(fl!("error-connection-closed").into());
    };
    for location in files {
        let metadata = match (location, &fs) {
            (Location::Local(path), _) => {
                if path
                    .as_path()
                    .parent()
                    .is_some_and(|p| copies.iter().any(|d| d == p))
                {
                    DiffDir::check_file(dirs, path)
                        .await
                        .map_err(|error| describe::vfs_reason(&error))?;
                    continue;
                }
                LocalFs.metadata(path).await
            }
            (Location::Remote { path, .. }, Some(fs)) => fs.metadata(path).await,
            _ => return Err(fl!("error-connection-closed").into()),
        };
        match metadata {
            Ok(metadata) if metadata.kind == FileKind::File => {}
            Ok(_) => return Err(fl!("error-changed").into()),
            Err(error) => return Err(describe::vfs_reason(&error)),
        }
    }
    Ok(())
}

fn path_of(at: &Location) -> &Path {
    match at {
        Location::Local(path) => path,
        Location::Remote { path, .. } => path.as_path(),
    }
}

fn labels(roots: &[Location; 2]) -> [PathBuf; 2] {
    let [a, b] = roots.each_ref().map(path_of);
    if matches!(roots, [Location::Local(_), Location::Local(_)])
        || matches!(roots, [Location::Remote { host, .. }, Location::Remote { host: other, .. }]
            if host == other)
    {
        return from_shared((a.as_os_str(), b.as_os_str())).1;
    }
    roots.each_ref().map(|root| {
        let mut name = match root {
            Location::Local(_) => std::ffi::OsString::new(),
            Location::Remote { host, .. } => format!("{host}:").into(),
        };
        name.push(path_of(root).file_name().unwrap_or_default());
        PathBuf::from(name)
    })
}

/// A name or link may itself contain a newline, a tab or bytes that are not UTF-8. Keep
/// distinct values distinct without letting them introduce lines or fields of unified text.
fn escaped(bytes: &[u8]) -> String {
    let mut text = String::new();
    for chunk in bytes.utf8_chunks() {
        for ch in chunk.valid().chars() {
            if ch == '\\' || noc_text::is_unsafe(ch) {
                text.extend(ch.escape_debug());
            } else {
                text.push(ch);
            }
        }
        for byte in chunk.invalid() {
            let _ = write!(text, "\\x{byte:02x}");
        }
    }
    text
}

struct Side {
    root: Location,
    fs: Option<Rejoin>,
}

impl Side {
    fn at(&self, relative: &Path) -> Location {
        if relative.as_os_str().is_empty() {
            self.root.clone()
        } else {
            child(&self.root, relative.as_os_str().as_bytes())
        }
    }

    async fn check_file(&self, file: &Location, dirs: &[DiffDir]) -> Result<(), VfsError> {
        match (&self.root, file, &self.fs) {
            (Location::Local(root), Location::Local(path), _) => LocalFs
                .check_entry(root, path, FileKind::File)
                .await
                .map(|_| ()),
            (Location::Remote { path: root, .. }, Location::Remote { path, .. }, Some(fs)) => {
                fs.check_entry(root, path, FileKind::File).await.map(|_| ())
            }
            (Location::Remote { .. }, Location::Local(copy), _) => {
                DiffDir::check_file(dirs, copy).await
            }
            _ => Err(VfsError::Io(std::io::ErrorKind::NotConnected.into())),
        }
    }

    async fn list(&self, relative: &Path) -> Result<Vec<DirEntry>, VfsError> {
        match (&self.root, &self.fs) {
            (Location::Local(root), _) => list(&LocalFs, root, relative).await,
            (Location::Remote { path, .. }, Some(fs)) => list(fs, path, relative).await,
            _ => Err(VfsError::Io(std::io::ErrorKind::NotConnected.into())),
        }
    }

    async fn link(&self, relative: &Path) -> Result<Vec<u8>, VfsError> {
        match (&self.root, &self.fs) {
            (Location::Local(root), _) => link(&LocalFs, root, relative).await,
            (Location::Remote { path, .. }, Some(fs)) => link(fs, path, relative).await,
            _ => Err(VfsError::Io(std::io::ErrorKind::NotConnected.into())),
        }
    }
}

async fn link<V: Vfs>(fs: &V, root: &V::Path, relative: &Path) -> Result<Vec<u8>, VfsError> {
    let path = root.join_name(relative.as_os_str().as_bytes());
    fs.check_entry(root, &path, FileKind::Symlink).await?;
    fs.read_link(&path).await
}

async fn list<V: Vfs>(fs: &V, root: &V::Path, relative: &Path) -> Result<Vec<DirEntry>, VfsError> {
    if relative.as_os_str().is_empty() {
        return fs.list_entries(root).await;
    }
    let path = root.join_name(relative.as_os_str().as_bytes());
    fs.check_entry(root, &path, FileKind::Dir).await?;
    fs.list_entries(&path).await
}

/// Work still to do after reporting what the directory listings already tell us.
enum Pair {
    Directory(PathBuf),
    Files(PathBuf),
}

impl Tree<'_> {
    fn names(&self, relative: &Path) -> [String; 2] {
        self.labels
            .each_ref()
            .map(|root| escaped(root.join(relative).as_os_str().as_bytes()))
    }

    fn stage(&self, stage: TreeStage, relative: &Path) {
        let side = usize::from(self.sides[0].fs.is_none() && self.sides[1].fs.is_some());
        self.status.send_modify(|progress| {
            progress.stage = stage;
            progress.path = self.sides[side].at(relative);
        });
    }

    async fn emit(&self, bytes: Vec<u8>, names: Option<CopyNames>) -> Result<(), Stop> {
        if !bytes.is_empty() {
            self.output
                .send(Piece { bytes, names })
                .await
                .map_err(|_| Stop::Aborted)?;
            self.status
                .send_modify(|progress| progress.differences += 1);
        }
        Ok(())
    }

    async fn retry(
        &mut self,
        index: usize,
        relative: &Path,
        step: Step,
        error: VfsError,
    ) -> Result<bool, Stop> {
        let reason = describe::vfs_reason(&error).one_line();
        let path = self.sides[index].at(relative);
        // Keep a failed subtree out of the results. A root or a lost session can be retried
        // with the same reporter as a transfer, including when a host reconnects.
        if relative.as_os_str().is_empty()
            || matches!(error, VfsError::Sftp(_))
            || matches!(&error, VfsError::Io(e) if e.kind() == std::io::ErrorKind::NotConnected)
        {
            match self.reporter.ask(path, step, error).await {
                Decision::Retry => return Ok(true),
                Decision::Abort => return Err(Stop::Aborted),
                Decision::Skip => {}
            }
        }
        let name = self.names(relative)[index].clone();
        self.trouble = Some(fl!("diff-tree-error", path = name, reason = reason).into());
        Ok(false)
    }

    async fn links(&mut self, relative: &Path) -> Result<(), Stop> {
        self.stage(TreeStage::Comparing, relative);
        loop {
            let (left, right) = tokio::select! {
                () = self.cancel.cancelled() => return Err(Stop::Aborted),
                links = async {
                    tokio::join!(self.sides[0].link(relative), self.sides[1].link(relative))
                } => links,
            };
            let (side, error) = match (left, right) {
                (Ok(a), Ok(b)) if a != b => {
                    let text = CopyNames::link_diff(
                        &self.names(relative),
                        &[escaped(&a), escaped(&b)],
                        &fl!("diff-symlink"),
                    );
                    return self.emit(text, None).await;
                }
                (Ok(_), Ok(_)) => return Ok(()),
                (Err(error), _) => (0, error),
                (_, Err(error)) => (1, error),
            };
            if !self.retry(side, relative, Step::Read, error).await? {
                return Ok(());
            }
        }
    }

    async fn unmatched(
        &mut self,
        relative: &Path,
        kinds: [Option<FileKind>; 2],
    ) -> Result<(), Stop> {
        let [left, right] = self.names(relative);
        let message = match kinds {
            [None, _] | [_, None] => {
                let index = usize::from(kinds[0].is_none());
                let full = self.labels[index].join(relative);
                let dir = escaped(
                    full.as_path()
                        .parent()
                        .unwrap_or(Path::new(""))
                        .as_os_str()
                        .as_bytes(),
                );
                let name = escaped(full.file_name().unwrap_or_default().as_bytes());
                fl!("diff-only-in", dir = dir, name = name)
            }
            [Some(a), Some(b)] if a != b && !kinds.contains(&Some(FileKind::Unknown)) => {
                fl!("diff-types", left = left, right = right)
            }
            _ => {
                self.trouble = Some(fl!("diff-special", left = left, right = right).into());
                return Ok(());
            }
        };
        self.emit(message.into_bytes(), None).await
    }

    async fn run(mut self) -> Result<(), Stop> {
        let result = self.walk().await;
        if let Some(dir) = self.copies {
            dir.remove().await?;
        }
        self.status.send_modify(|p| p.stage = TreeStage::Formatting);
        result?;
        self.trouble.map_or(Ok(()), |error| Err(Stop::Error(error)))
    }

    async fn walk(&mut self) -> Result<(), Stop> {
        let mut stack = vec![Pair::Directory(PathBuf::new())];
        while let Some(pair) = stack.pop() {
            if self.reporter.cancelled().await {
                return Err(Stop::Aborted);
            }
            match pair {
                Pair::Directory(dir) => self.directory(&dir, &mut stack).await?,
                Pair::Files(path) => self.files(&path).await?,
            }
        }
        Ok(())
    }

    async fn directory(&mut self, dir: &Path, stack: &mut Vec<Pair>) -> Result<(), Stop> {
        self.stage(TreeStage::Scanning, dir);
        let [left, right] = loop {
            let (a, b) = tokio::select! {
                () = self.cancel.cancelled() => return Err(Stop::Aborted),
                result = async {
                    tokio::join!(self.sides[0].list(dir), self.sides[1].list(dir))
                } => result,
            };
            let (index, error) = match (a, b) {
                (Ok(a), Ok(b)) => break [a, b],
                (Err(error), _) => (0, error),
                (_, Err(error)) => (1, error),
            };
            if !self.retry(index, dir, Step::List, error).await? {
                return Ok(());
            }
        };
        self.status.send_modify(|p| p.dirs += 1);
        let mut entries = BTreeMap::new();
        for (index, listing) in [left, right].into_iter().enumerate() {
            for entry in listing {
                if self.cancel.is_cancelled() {
                    return Err(Stop::Aborted);
                }
                entries.entry(entry.name).or_insert([None, None])[index] =
                    Some(entry.metadata.kind);
            }
        }
        // A slow first file must not hide structural differences in this directory.
        let first = stack.len();
        for (name, pair) in entries {
            if self.cancel.is_cancelled() {
                return Err(Stop::Aborted);
            }
            let path = dir.join(OsStr::from_bytes(&name));
            match pair {
                [Some(FileKind::Dir), Some(FileKind::Dir)] => stack.push(Pair::Directory(path)),
                [Some(FileKind::File), Some(FileKind::File)] => stack.push(Pair::Files(path)),
                [Some(FileKind::Symlink), Some(FileKind::Symlink)] => self.links(&path).await?,
                _ => self.unmatched(&path, pair).await?,
            }
        }
        stack[first..].reverse();
        Ok(())
    }

    async fn prepare(&mut self) -> Result<DiffDir, Stop> {
        let (reply, answer) = oneshot::channel();
        self.done
            .send(Done::Tree {
                id: self.id,
                event: TreeEvent::Permission(reply),
            })
            .map_err(|_| Stop::Aborted)?;
        tokio::select! {
            biased;
            () = self.cancel.cancelled() => return Err(Stop::Aborted),
            answer = answer => answer.map_err(|_| Stop::Aborted)?,
        }
        // Do not race cancellation against creation: a late success is ours to remove.
        Ok(DiffDir::create(self.dir.clone()).await?)
    }

    async fn download(&mut self, index: usize, relative: &Path) -> Result<Option<Location>, Stop> {
        let dir = if let Some(dir) = &mut self.copies {
            dir
        } else {
            let dir = self.prepare().await?;
            self.copies.insert(dir)
        };
        let copy = self.dir.join(["left", "right"][index]);
        self.status.send_modify(|progress| {
            progress.stage = TreeStage::Downloading {
                done: 0,
                total: None,
            };
            progress.path = self.sides[index].at(relative);
        });
        let side = &self.sides[index];
        let (Location::Remote { host, path: root }, Some(fs)) = (&side.root, &side.fs) else {
            return Err(Stop::Error(fl!("error-connection-closed").into()));
        };
        let path = root.join(relative.as_os_str().as_bytes());
        let there = jobs::remote_location(host.clone());
        let from = Endpoint {
            vfs: fs,
            report: &there,
        };
        let to = Endpoint {
            vfs: &LocalFs,
            // A write failure concerns this file's private copy, never the temporary name.
            report: &|_| side.at(relative),
        };
        let outcome = noc_ops::copy_for_diff(
            from,
            root.clone(),
            Some(path),
            to,
            dir.file(copy.clone()),
            &mut self.reporter,
        )
        .await;
        if outcome.aborted || self.cancel.is_cancelled() {
            return Err(Stop::Aborted);
        }
        if outcome.skipped != 0 {
            self.trouble =
                Some(fl!("diff-skipped", path = self.names(relative)[index].clone()).into());
            return Ok(None);
        }
        Ok(Some(Location::Local(copy)))
    }

    async fn remove_pair(&mut self) -> Result<(), Stop> {
        if let Some(dir) = &mut self.copies {
            dir.clear().await?;
        }
        Ok(())
    }

    async fn files(&mut self, relative: &Path) -> Result<(), Stop> {
        loop {
            let mut paths = self.sides.each_ref().map(|side| side.at(relative));
            // Download before checking local paths: the question or a large transfer may
            // leave them waiting a long time. Never use a temporary name as a source label.
            if !self.on_host {
                for (index, path) in paths.iter_mut().enumerate() {
                    if self.sides[index].fs.is_some() {
                        let Some(copy) = self.download(index, relative).await? else {
                            self.remove_pair().await?;
                            return Ok(());
                        };
                        *path = copy;
                    }
                }
            }
            self.stage(TreeStage::Comparing, relative);
            let cancel = self.cancel.clone();
            let result = tokio::select! {
                biased;
                () = cancel.cancelled() => return Err(Stop::Aborted),
                result = self.compare(relative, &paths) => result,
            };
            self.remove_pair().await?;
            if result? {
                return Ok(());
            }
        }
    }

    /// `false` retries the same pair after a reconnect or a switch to local copies.
    async fn compare(&mut self, relative: &Path, paths: &[Location; 2]) -> Result<bool, Stop> {
        if !self.delay.is_zero() {
            tokio::time::sleep(self.delay).await;
        }
        for (index, path) in paths.iter().enumerate() {
            if let Err(error) = self.sides[index]
                .check_file(path, self.copies.as_slice())
                .await
            {
                // Retry the whole pair: the other side can change during reconnection.
                return Ok(!self.retry(index, relative, Step::Inspect, error).await?);
            }
        }
        let [a, b] = paths.each_ref().map(|p| path_of(p).as_os_str());
        let names = CopyNames {
            printed: from_shared((a, b)).1,
            shown: self.names(relative),
        };
        let host = self.sides[0]
            .fs
            .as_ref()
            .filter(|_| self.on_host)
            .map(Rejoin::handle);
        match compare_files(&self.diff, paths.each_ref(), host.as_ref(), Some(&names)).await {
            Ok(compared) => {
                if let Some(reason) = compared.trouble {
                    self.trouble = Some(reason.into());
                }
                self.status.send_modify(|p| p.files += 1);
                self.emit(compared.output, Some(names)).await?;
            }
            Err(CompareFailure::NoDiffOnHost) => {
                self.on_host = false;
                return Ok(false);
            }
            Err(CompareFailure::CannotStart(reason)) => return Err(Stop::Error(reason)),
            Err(CompareFailure::Disconnected(reason)) => {
                let error = VfsError::Io(std::io::ErrorKind::NotConnected.into());
                match self.reporter.ask(paths[0].clone(), Step::Read, error).await {
                    Decision::Retry => return Ok(false),
                    Decision::Abort => return Err(Stop::Aborted),
                    Decision::Skip => self.trouble = Some(reason),
                }
            }
            Err(CompareFailure::Failed(reason)) => self.trouble = Some(reason),
        }
        Ok(true)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn a_replacement_regular_file_fails_the_check_before_a_tree_comparison() {
        let tmp = tempfile::tempdir().unwrap();
        let path = tmp.path().join("copies");
        let copy = path.join("right");
        let mut dir = DiffDir::create(path).await.unwrap();
        dir.file(copy.clone()).create().await.unwrap();
        std::fs::remove_file(&copy).unwrap();
        std::fs::write(&copy, b"unrelated").unwrap();
        let side = Side {
            root: Location::parse("web:tree"),
            fs: None,
        };
        let file = Location::Local(copy.clone());
        std::assert_matches!(
            side.check_file(&file, std::slice::from_ref(&dir)).await,
            Err(VfsError::Changed(_))
        );
        std::assert_matches!(dir.remove().await, Err(VfsError::Changed(_)));
        assert_eq!(std::fs::read(copy).unwrap(), b"unrelated");
    }

    #[tokio::test]
    async fn a_link_below_a_replaced_directory_is_not_read() {
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path().to_path_buf();
        let sub = root.join("sub");
        std::fs::create_dir(&sub).unwrap();
        std::os::unix::fs::symlink("original", sub.join("link")).unwrap();
        let relative = Path::new("sub/link");
        assert_eq!(link(&LocalFs, &root, relative).await.unwrap(), b"original");
        std::fs::rename(&sub, root.join("elsewhere")).unwrap();
        std::os::unix::fs::symlink("elsewhere", &sub).unwrap();
        std::assert_matches!(
            link(&LocalFs, &root, relative).await,
            Err(VfsError::Changed(_))
        );
    }
}
