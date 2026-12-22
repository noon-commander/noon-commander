//! Private local copies for F4 and `f c`. Only a copy handed to the editor can be saved by rename.

use std::io::{self, Read as _};
use std::os::unix::fs::MetadataExt as _;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use noc_ops::{Algorithm, Hasher, Original};
use noc_vfs::{
    LocalDir, LocalFs, LocalTempFile, Location, Metadata, RemotePath, Vfs as _, VfsError,
    VfsPath as _,
};
use noc_viewer::Stamp;
use tokio_util::sync::CancellationToken;

use crate::i18n::fl;
use crate::tui::describe::{self, Reason};
use crate::tui::places;

use super::{Done, Tasks};

/// Only remove known copies in the directory we created, even if a link takes its place.
pub(super) struct CopyDir {
    path: PathBuf,
    parent: LocalDir,
    opened: LocalDir,
    files: Vec<LocalTempFile>,
}

impl CopyDir {
    pub(super) async fn create(path: PathBuf) -> Result<Self, VfsError> {
        let runtime = path
            .parent()
            .ok_or_else(|| VfsError::Io(io::ErrorKind::InvalidInput.into()))?;
        let parent = LocalFs.open_dir(None, &runtime).await?;
        let opened = parent.create_private(&path).await?;
        Ok(Self {
            path,
            parent,
            opened,
            files: Vec::new(),
        })
    }

    pub(super) fn file(&mut self, copy: PathBuf) -> &mut LocalTempFile {
        self.files.push_mut(self.opened.temporary_file(copy))
    }

    pub(super) async fn check_file(dirs: &[Self], path: &Path) -> Result<(), VfsError> {
        let file = dirs
            .iter()
            .flat_map(|dir| &dir.files)
            .find(|file| file.path() == path)
            .ok_or_else(|| VfsError::Changed(path.display().to_string()))?;
        file.check().await
    }

    /// An incomplete transfer may already have removed its file. Try both even if one fails.
    pub(super) async fn clear(&mut self) -> Result<(), VfsError> {
        let mut result = Ok(());
        for file in &mut self.files {
            if let Err(error) = file.remove().await {
                result = Err(error);
            }
        }
        result?;
        self.files.clear();
        Ok(())
    }

    pub(super) async fn remove(mut self) -> Result<(), VfsError> {
        self.clear().await?;
        self.opened.remove_empty_in(&self.parent, &self.path).await
    }
}

/// A download may finish before the app takes its last report, even as the event loop ends.
#[derive(Default)]
pub(super) struct Copies {
    pending: Mutex<Vec<CopyDir>>,
    pub(super) quit: CancellationToken,
}

impl Copies {
    fn pending(&self) -> MutexGuard<'_, Vec<CopyDir>> {
        self.pending.lock().unwrap_or_else(PoisonError::into_inner)
    }

    pub(super) async fn keep(&self, dir: CopyDir, cancel: &CancellationToken) {
        {
            // Disconnect can take the job away before its last report. Check under the same
            // lock as take: either the app finds the copy, or the worker still owns cleanup.
            let mut pending = self.pending();
            if !self.quit.is_cancelled() && !cancel.is_cancelled() {
                pending.push(dir);
                return;
            }
        }
        remove_copies(vec![dir]).await;
    }

    pub(super) fn take(&self, paths: &[PathBuf]) -> Vec<CopyDir> {
        self.pending()
            .extract_if(.., |dir| paths.contains(&dir.path))
            .collect()
    }

    fn take_file(&self, path: &Path) -> Option<CopyDir> {
        let mut pending = self.pending();
        let index = pending
            .iter()
            .position(|dir| matches!(&dir.files[..], [file] if file.path() == path))?;
        Some(pending.swap_remove(index))
    }

    pub(super) fn stop(&self) -> Vec<CopyDir> {
        self.quit.cancel();
        std::mem::take(&mut *self.pending())
    }
}

pub(super) async fn remove_copies(dirs: Vec<CopyDir>) {
    for dir in dirs {
        let path = dir.path.clone();
        if let Err(error) = dir.remove().await {
            tracing::warn!(path = %path.display(), %error, "cannot remove");
        }
    }
}

#[derive(PartialEq, Eq)]
pub(super) struct Revision {
    pub(super) metadata: Metadata,
    digest: Vec<u8>,
    changed: (i64, i64),
}

impl Revision {
    fn stamp(&self) -> Stamp {
        Stamp {
            size: self.metadata.size,
            modified: self.metadata.modified,
        }
    }

    fn read(file: std::fs::File, mut cancelled: impl FnMut() -> bool) -> io::Result<Self> {
        let times = |meta: &std::fs::Metadata| (meta.ctime(), meta.ctime_nsec());
        let before = file.metadata()?;
        // A writer still appending must not keep shutdown waiting for EOF.
        let mut reader = file.take(before.len());
        let mut hash = Hasher::new(Algorithm::Blake3);
        let mut buffer = vec![0; 256 * 1024];
        loop {
            if cancelled() {
                return Err(io::ErrorKind::Interrupted.into());
            }
            let read = reader.read(&mut buffer)?;
            if read == 0 {
                break;
            }
            hash.update(&buffer[..read]);
        }
        let changed = times(&before);
        let after = reader.get_ref().metadata()?;
        if reader.limit() != 0 || before.len() != after.len() || changed != times(&after) {
            return Err(io::ErrorKind::InvalidData.into());
        }
        Ok(Self {
            metadata: Metadata::from(&before),
            digest: hash.finalize(),
            changed,
        })
    }
}

/// The editor and a save can outlive the UI request that started them. Only a verified unchanged
/// or successfully saved revision is disposable, including at shutdown.
pub(in crate::tui) struct EditCopy {
    dir: CopyDir,
    original: Option<Revision>,
    /// A lost reply can leave the host with the submitted edit, even after a local revert.
    pub(super) unconfirmed: bool,
    /// Only retrying the remote upload can restore an original moved aside on its host.
    pub(super) aside: Option<Original<RemotePath>>,
    state: EditState,
}

enum EditState {
    Unsent,
    Keep(Reason),
    Clean(Revision),
}

impl EditCopy {
    pub(super) fn path(&self) -> &PathBuf {
        self.dir.files[0].path()
    }

    async fn revision(&self) -> Result<Revision, Reason> {
        let copy = &self.dir.files[0];
        let file = copy
            .open_owned()
            .await
            .map_err(|error| describe::vfs_reason(&error))?;
        // Dropping a blocking task's handle alone would leave it hashing to EOF.
        let cancel = CancellationToken::new();
        let _stop = cancel.clone().drop_guard();
        let revision =
            tokio::task::spawn_blocking(move || Revision::read(file, || cancel.is_cancelled()))
                .await
                .map_err(|error| describe::reason(&error))?
                .map_err(|error| describe::reason(&error))?;
        copy.check()
            .await
            .map_err(|error| describe::vfs_reason(&error))?;
        Ok(revision)
    }

    /// Edit and Retry start on the last save and still compare against the original download.
    pub(in crate::tui) async fn before(&mut self) -> Result<(), Reason> {
        // The upload failure has already been reported. Shutdown during review needs the path too.
        self.state = self.aside.as_ref().map_or(EditState::Unsent, |original| {
            EditState::Keep(describe::original_aside(original.path()).into())
        });
        if self.original.is_none() {
            self.original = Some(self.revision().await?);
        } else {
            self.dir.files[0]
                .check()
                .await
                .map_err(|error| describe::vfs_reason(&error))?;
        }
        Ok(())
    }

    pub(in crate::tui) async fn after(&mut self, ran: bool) -> Result<Option<Stamp>, Reason> {
        if ran {
            self.dir.files[0]
                .accept_edit()
                .await
                .map_err(|error| describe::vfs_reason(&error))?;
        }
        let now = self.revision().await?;
        let original = self.original.as_ref().ok_or_else(|| fl!("error-changed"))?;
        if !self.unconfirmed && now.stamp() == original.stamp() && now.digest == original.digest {
            self.state = EditState::Clean(now);
            return Ok(None);
        }
        Ok(Some(original.stamp()))
    }

    pub(super) async fn sending(&mut self) -> Result<Revision, Reason> {
        self.state = EditState::Unsent;
        self.revision().await
    }

    /// The destination is final. Retain an unverified copy and report it on discard, including
    /// at shutdown. Offering another transfer could overwrite a later edit at the destination.
    pub(super) async fn sent(&mut self, before: Revision, cancel: &CancellationToken, local: bool) {
        self.state = match cancel.run_until_cancelled(self.revision()).await {
            Some(Ok(now)) if now == before => EditState::Clean(before),
            Some(Ok(_)) if local => EditState::Keep(fl!("edit-save-changed").into()),
            Some(Ok(_)) => EditState::Keep(fl!("edit-copy-changed").into()),
            Some(Err(reason)) => EditState::Keep(reason),
            None if local => EditState::Keep(fl!("edit-save-unchecked").into()),
            None => EditState::Keep(fl!("edit-copy-unchecked").into()),
        };
    }

    /// Return the directory only if cleanup removed it. An editor backup can keep it in use.
    async fn discard(&mut self) -> Result<Option<Location>, Option<Reason>> {
        let clean = match std::mem::replace(&mut self.state, EditState::Unsent) {
            EditState::Clean(clean) => clean,
            EditState::Keep(reason) => return Err(Some(reason)),
            EditState::Unsent => return Err(None),
        };
        // A report may wait in the queue while another program changes the file again.
        if self.revision().await? != clean {
            return Err(Some(fl!("error-changed").into()));
        }
        self.dir.files[0]
            .remove_unchanged(clean.metadata, clean.changed)
            .await
            .map_err(|error| describe::vfs_reason(&error))?;
        let dir = &self.dir;
        if let Err(error) = dir.opened.remove_empty_in(&dir.parent, &dir.path).await {
            tracing::debug!(path = %dir.path.display(), %error, "cannot remove");
            return Ok(None);
        }
        Ok(Some(Location::Local(dir.path.clone())))
    }
}

pub(in crate::tui) type EditHandle = Arc<tokio::sync::Mutex<EditCopy>>;

impl Tasks {
    pub(super) fn check_edits(&self, id: u64, paths: Vec<PathBuf>) {
        let done = self.done.clone();
        tokio::spawn(async move {
            let mut missing = Vec::new();
            let check = async {
                for path in paths {
                    if let Err(error) = tokio::fs::symlink_metadata(&path).await
                        && matches!(
                            error.kind(),
                            io::ErrorKind::NotFound | io::ErrorKind::NotADirectory
                        )
                    {
                        missing.push(path);
                    }
                }
            };
            // A slow or inaccessible runtime directory must not prevent quitting or hide edits.
            let _ = tokio::time::timeout(places::VOLUME_TIMEOUT, check).await;
            let _ = done.send(Done::EditsChecked { id, missing });
        });
    }

    pub(in crate::tui) fn edit_copy(&mut self, path: &Path) -> Result<EditHandle, Reason> {
        if let Some(copy) = self.edits.get(path) {
            return Ok(Arc::clone(copy));
        }
        let dir = self
            .copies
            .take_file(path)
            .ok_or_else(|| fl!("error-changed"))?;
        let copy = Arc::new(tokio::sync::Mutex::new(EditCopy {
            dir,
            original: None,
            unconfirmed: false,
            aside: None,
            state: EditState::Unsent,
        }));
        self.edits.insert(path.to_owned(), Arc::clone(&copy));
        Ok(copy)
    }

    pub(super) fn discard(&mut self, path: PathBuf) {
        self.reap_jobs();
        if let Some(edit) = self.edits.remove(&path) {
            let done = self.done.clone();
            self.jobs.spawn(async move {
                let report = match edit.lock().await.discard().await {
                    Ok(Some(dir)) => Done::CopyDirRemoved(dir),
                    Ok(None) => return,
                    Err(reason) => Done::CopyKept { path, reason },
                };
                let _ = done.send(report);
            });
        } else if let Some(dir) = self.copies.take_file(&path) {
            self.jobs.spawn(remove_copies(vec![dir]));
        }
    }
}

#[cfg(test)]
mod tests {
    use std::io::Seek as _;

    use super::*;

    #[test]
    fn cancellation_stops_reading_a_sparse_copy_between_chunks() {
        let file = tempfile::tempfile().unwrap();
        file.set_len(1024 * 1024).unwrap();
        let mut progress = file.try_clone().unwrap();
        let result = Revision::read(file, || progress.stream_position().unwrap() > 0);
        assert!(matches!(result, Err(error) if error.kind() == io::ErrorKind::Interrupted));
        assert!(progress.stream_position().unwrap() < progress.metadata().unwrap().len());
    }
}
