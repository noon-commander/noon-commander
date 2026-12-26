use std::ffi::OsStr;
use std::fs;
use std::io;
use std::os::fd::{AsFd, OwnedFd};
use std::os::unix::ffi::{OsStrExt as _, OsStringExt};
use std::os::unix::fs::{FileTypeExt, MetadataExt, PermissionsExt};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use rustix::fs::{AtFlags, CWD, Mode, OFlags, RenameFlags};
use rustix::io::Errno;
use tokio::io::{AsyncReadExt as _, AsyncSeekExt as _, AsyncWriteExt as _};

use crate::volumes::space_of;
use crate::{DirEntry, FileKind, FileReader, FileWriter, Metadata, Space, Vfs, VfsError};

mod chmod;

pub use chmod::{AttributeChange, LocalDirReader, ModeChange, Ownership};

/// Bytes each read of a local file asks for.
const CHUNK: usize = 256 * 1024;

/// The local file system.
///
/// Relative paths are relative to the current directory; the empty path is the current
/// directory, like the empty [`RemotePath`](crate::RemotePath) is the remote home directory.
#[derive(Debug, Clone, Copy, Default)]
pub struct LocalFs;

/// A local directory open to read, remove, and set attributes in, which stays the one opened
/// whatever takes its path.
#[derive(Debug, Clone)]
pub struct LocalDir(Arc<OwnedFd>);

impl LocalDir {
    /// Create and open a private directory under the last component of `path` in this directory.
    ///
    /// # Errors
    /// Returns [`VfsError::Changed`] if the directory changed before opening, or the error
    /// creating, inspecting or opening it.
    pub async fn create_private(&self, path: &Path) -> Result<Self, VfsError> {
        let (parent, target) = (self.clone(), path.to_owned());
        let opened = tokio::task::spawn_blocking(move || {
            let name = name_of(&target)?;
            // mkdirat returns no handle. Take the first identity without yielding to the runtime.
            rustix::fs::mkdirat(&parent.0, name, Mode::RWXU)?;
            let created = rustix::fs::statat(&parent.0, name, AtFlags::SYMLINK_NOFOLLOW)?;
            parent.finish_create(name, &created, open_dir_at(&parent.0, name))
        })
        .await
        .map_err(VfsError::task_failed)?
        .map_err(|err| VfsError::local(err.into(), path))?;
        opened
            .map(|fd| Self(Arc::new(fd)))
            .ok_or_else(|| VfsError::Changed(path.display().to_string()))
    }

    fn finish_create(
        &self,
        name: &OsStr,
        created: &rustix::fs::Stat,
        opened: Result<OwnedFd, Errno>,
    ) -> Result<Option<OwnedFd>, Errno> {
        let result = opened.and_then(|fd| {
            let stat = rustix::fs::fstat(&fd)?;
            Ok(same_object(created, &stat).then_some(fd))
        });
        // Even without a spare descriptor we can check the name and remove an empty directory.
        if result.is_err()
            && let Ok(now) = rustix::fs::statat(&self.0, name, AtFlags::SYMLINK_NOFOLLOW)
            && same_object(created, &now)
        {
            let _ = rustix::fs::unlinkat(&self.0, name, AtFlags::REMOVEDIR);
        }
        result
    }

    /// A temporary file to create under the last component of `path` in this directory.
    pub fn temporary_file(&self, path: PathBuf) -> LocalTempFile {
        LocalTempFile {
            dir: self.clone(),
            path,
            opened: None,
        }
    }

    /// Remove this directory if it is empty and still at `path`. A missing path is harmless.
    ///
    /// # Errors
    /// Returns [`VfsError::Changed`] for a replacement, or the error inspecting or removing it.
    pub async fn remove_empty_in(&self, parent: &Self, path: &Path) -> Result<(), VfsError> {
        remove_opened(parent, path, &self.0, AtFlags::REMOVEDIR, None).await
    }
}

/// A temporary file in an open directory. Call [`Self::remove`] to clean up. Keeping the file
/// open until then prevents reuse of its inode if the name changes hands.
#[derive(Debug)]
pub struct LocalTempFile {
    dir: LocalDir,
    path: PathBuf,
    opened: Option<Arc<OwnedFd>>,
}

impl LocalTempFile {
    /// The path supplied to [`LocalDir::temporary_file`], for progress and error reports.
    pub fn path(&self) -> &PathBuf {
        &self.path
    }

    /// Create a new private file. Await creation even on cancellation so cleanup sees the result.
    ///
    /// # Errors
    /// Returns [`VfsError::AlreadyExists`] for a taken name, or the error opening the file or
    /// duplicating its handle for the writer.
    pub async fn create(&mut self) -> Result<LocalWriter, VfsError> {
        let (dir, path) = (self.dir.clone(), self.path.clone());
        let fd = tokio::task::spawn_blocking(move || {
            let flags = OFlags::WRONLY | OFlags::CREATE | OFlags::EXCL | OFlags::CLOEXEC;
            rustix::fs::openat(&dir.0, name_of(&path)?, flags, Mode::RUSR | Mode::WUSR)
        })
        .await
        .map_err(VfsError::task_failed)?
        .map_err(|err| VfsError::local(err.into(), &self.path))?;
        let file = self.opened.insert(Arc::new(fd));
        let writer = file
            .try_clone()
            .map_err(|err| VfsError::local(err, &self.path))?;
        Ok(LocalWriter {
            file: tokio::fs::File::from_std(writer.into()),
            path: self.path.clone(),
            written: 0,
        })
    }

    /// Verify the directory and file before giving their path to another program.
    ///
    /// # Errors
    /// Returns [`VfsError::Changed`] for an uncreated file or a replacement, or the error
    /// inspecting or opening the entries.
    pub async fn check(&self) -> Result<(), VfsError> {
        self.open_owned().await.map(drop)
    }

    /// Open the copy for a blocking reader, without following a replacement even for one read.
    ///
    /// # Errors
    /// Returns [`VfsError::Changed`] for a replacement, or the error inspecting or opening it.
    pub async fn open_owned(&self) -> Result<fs::File, VfsError> {
        self.reopen(false).await
    }

    /// Accept a save by rename after the editor exits. Only the single regular file at the
    /// original name becomes ours; a backup the editor made of the old inode stays untouched.
    ///
    /// # Errors
    /// Returns [`VfsError::Changed`] for a replacement we cannot adopt, or an I/O error.
    pub async fn accept_edit(&mut self) -> Result<(), VfsError> {
        let file = self.reopen(true).await?;
        self.opened = Some(Arc::new(file.into()));
        Ok(())
    }

    async fn reopen(&self, saved: bool) -> Result<fs::File, VfsError> {
        let changed = || VfsError::Changed(self.path.display().to_string());
        let previous = self.opened.clone().ok_or_else(changed)?;
        let reader = LocalFs.open_file_in(&self.dir, &self.path).await?;
        let file = reader.file.into_std().await;
        let (dir, path) = (self.dir.clone(), self.path.clone());
        tokio::task::spawn_blocking(move || {
            let parent = path.parent().ok_or(Errno::INVAL)?;
            let fd = OwnedFd::from(file);
            let stat = rustix::fs::fstat(&fd)?;
            if !matches_handle(CWD, parent.as_os_str(), &dir.0)?
                || !matches_handle(&dir.0, name_of(&path)?, &fd)?
                || (!saved && !same_object(&stat, &rustix::fs::fstat(&previous)?))
                || stat.st_uid != rustix::process::geteuid().as_raw()
                || stat.st_nlink != 1
            {
                return Ok(None);
            }
            let private = Mode::RUSR | Mode::WUSR;
            if Mode::from_raw_mode(stat.st_mode) != private {
                if !saved {
                    return Ok(None);
                }
                rustix::fs::fchmod(&fd, private)?;
            }
            Ok::<_, Errno>(Some(fs::File::from(fd)))
        })
        .await
        .map_err(VfsError::task_failed)?
        .map_err(|err| VfsError::local(err.into(), &self.path))?
        .ok_or_else(changed)
    }

    /// Remove the file if created and still present. A retry can reuse a removed name.
    ///
    /// # Errors
    /// Returns [`VfsError::Changed`] for a replacement, or the error inspecting or removing it.
    pub async fn remove(&mut self) -> Result<(), VfsError> {
        self.remove_checked(None).await
    }

    /// Remove an editor copy only if its metadata and change time still match the last read.
    ///
    /// # Errors
    /// Returns [`VfsError::Changed`] for a replacement or a later edit, or an I/O error.
    pub async fn remove_unchanged(
        &mut self,
        expected: Metadata,
        changed: (i64, i64),
    ) -> Result<(), VfsError> {
        self.remove_checked(Some((expected, changed))).await
    }

    async fn remove_checked(
        &mut self,
        expected: Option<(Metadata, (i64, i64))>,
    ) -> Result<(), VfsError> {
        if let Some(file) = &self.opened {
            remove_opened(&self.dir, &self.path, file, AtFlags::empty(), expected).await?;
            self.opened = None;
        }
        Ok(())
    }
}

fn open_dir_at(parent: impl AsFd, name: &OsStr) -> Result<OwnedFd, Errno> {
    let flags = OFlags::RDONLY | OFlags::DIRECTORY | OFlags::NOFOLLOW | OFlags::CLOEXEC;
    rustix::fs::openat(parent, name, flags, Mode::empty())
}

fn same_object(first: &rustix::fs::Stat, second: &rustix::fs::Stat) -> bool {
    (first.st_dev, first.st_ino) == (second.st_dev, second.st_ino)
}

fn matches_handle(parent: impl AsFd, name: &OsStr, fd: &OwnedFd) -> Result<bool, Errno> {
    let opened = rustix::fs::fstat(fd)?;
    let named = rustix::fs::statat(parent, name, AtFlags::SYMLINK_NOFOLLOW)?;
    Ok(same_object(&named, &opened))
}

/// Compare through the open handle immediately before unlinking, without following a replacement
/// symlink. POSIX has no single call to check the inode and unlink its name.
async fn remove_opened(
    parent: &LocalDir,
    path: &Path,
    opened: &Arc<OwnedFd>,
    flags: AtFlags,
    expected: Option<(Metadata, (i64, i64))>,
) -> Result<(), VfsError> {
    let (parent, file, target) = (parent.clone(), Arc::clone(opened), path.to_owned());
    let removed = tokio::task::spawn_blocking(move || {
        let name = name_of(&target)?;
        let opened = rustix::fs::fstat(&file)?;
        let named = rustix::fs::statat(&parent.0, name, AtFlags::SYMLINK_NOFOLLOW)?;
        if !same_object(&named, &opened) {
            return Ok(false);
        }
        if let Some((metadata, (secs, nanos))) = expected
            && (convert_stat(&named) != metadata
                || named.st_ctime != secs
                || i128::from(named.st_ctime_nsec) != i128::from(nanos))
        {
            return Ok(false);
        }
        rustix::fs::unlinkat(&parent.0, name, flags)?;
        Ok::<_, Errno>(true)
    })
    .await
    .map_err(VfsError::task_failed)?;
    match removed {
        Ok(true) | Err(Errno::NOENT) => Ok(()),
        Ok(false) => Err(VfsError::Changed(path.display().to_string())),
        Err(error) => Err(VfsError::local(error.into(), path)),
    }
}

/// A local file open for reading.
#[derive(Debug)]
pub struct LocalReader {
    file: tokio::fs::File,
    path: PathBuf,
    /// Bytes of its range still to give.
    left: u64,
    /// What it was as it opened.
    metadata: Metadata,
}

impl FileReader for LocalReader {
    async fn read(&mut self) -> Result<Option<Vec<u8>>, VfsError> {
        let want = usize::try_from(self.left).map_or(CHUNK, |left| left.min(CHUNK));
        if want == 0 {
            return Ok(None);
        }
        let mut buffer = vec![0; want];
        let read = self
            .file
            .read(&mut buffer)
            .await
            .map_err(|err| VfsError::local(err, &self.path))?;
        if read == 0 {
            return Ok(None);
        }
        buffer.truncate(read);
        self.left -= read as u64;
        Ok(Some(buffer))
    }

    fn metadata(&self) -> Option<&Metadata> {
        Some(&self.metadata)
    }
}

/// A local file open for writing.
#[derive(Debug)]
pub struct LocalWriter {
    file: tokio::fs::File,
    path: PathBuf,
    written: u64,
}

impl FileWriter for LocalWriter {
    async fn metadata(&mut self) -> Result<Metadata, VfsError> {
        self.file
            .metadata()
            .await
            .map(|meta| Metadata::from(&meta))
            .map_err(|error| VfsError::local(error, &self.path))
    }

    fn local_file(&mut self) -> Option<&mut tokio::fs::File> {
        Some(&mut self.file)
    }

    async fn write(&mut self, data: Vec<u8>) -> Result<(), VfsError> {
        self.file
            .write_all(&data)
            .await
            .map_err(|err| VfsError::local(err, &self.path))?;
        self.written += data.len() as u64;
        Ok(())
    }

    fn written(&self) -> u64 {
        self.written
    }

    async fn settle(&mut self) -> Result<bool, VfsError> {
        // The last write lands only now, and a full disk says so here, as writing.
        self.file
            .flush()
            .await
            .map_err(|err| VfsError::local(err, &self.path))?;
        Ok(false)
    }

    async fn set_attributes(
        &mut self,
        permissions: Option<u32>,
        modified: Option<SystemTime>,
    ) -> Result<(), VfsError> {
        let error = |err| VfsError::local(err, &self.path);
        // A write still on its way would change the time after.
        self.file.flush().await.map_err(error)?;
        let file = self.file.try_clone().await.map_err(error)?.into_std().await;
        tokio::task::spawn_blocking(move || set_attributes(&file, permissions, modified))
            .await
            .map_err(VfsError::task_failed)?
            .map_err(error)
    }

    async fn finish(mut self) -> Result<(), VfsError> {
        self.file
            .flush()
            .await
            .map_err(|err| VfsError::local(err, &self.path))
    }
}

impl Vfs for LocalFs {
    type Path = PathBuf;
    type Reader = LocalReader;
    type Writer = LocalWriter;
    type Dir = LocalDir;

    async fn list_dir(&self, path: &PathBuf) -> Result<Vec<DirEntry>, VfsError> {
        let path = path.clone();
        tokio::task::spawn_blocking(move || read_dir(&path, true))
            .await
            .map_err(VfsError::task_failed)?
    }

    async fn list_entries(&self, path: &PathBuf) -> Result<Vec<DirEntry>, VfsError> {
        let path = path.clone();
        tokio::task::spawn_blocking(move || read_dir(&path, false))
            .await
            .map_err(VfsError::task_failed)?
    }

    async fn metadata(&self, path: &PathBuf) -> Result<Metadata, VfsError> {
        let metadata = tokio::fs::metadata(os_path(path))
            .await
            .map_err(|err| VfsError::local(err, path))?;
        Ok(Metadata::from(&metadata))
    }

    async fn symlink_metadata(&self, path: &PathBuf) -> Result<Metadata, VfsError> {
        let metadata = tokio::fs::symlink_metadata(os_path(path))
            .await
            .map_err(|err| VfsError::local(err, path))?;
        Ok(Metadata::from(&metadata))
    }

    async fn space(&self, path: &PathBuf) -> Result<Option<Space>, VfsError> {
        let target = os_path(path).to_path_buf();
        tokio::task::spawn_blocking(move || space_of(&target))
            .await
            .map_err(VfsError::task_failed)?
            .map(Some)
            .map_err(|err| VfsError::local(err, path))
    }

    async fn canonicalize(&self, path: &PathBuf) -> Result<PathBuf, VfsError> {
        tokio::fs::canonicalize(os_path(path))
            .await
            .map_err(|err| VfsError::local(err, path))
    }

    async fn create_dir(&self, path: &PathBuf) -> Result<(), VfsError> {
        tokio::fs::create_dir(path)
            .await
            .map_err(|err| VfsError::local(err, path))
    }

    async fn remove_file(&self, path: &PathBuf) -> Result<(), VfsError> {
        tokio::fs::remove_file(path)
            .await
            .map_err(|err| VfsError::local(err, path))
    }

    async fn remove_dir(&self, path: &PathBuf) -> Result<(), VfsError> {
        tokio::fs::remove_dir(path)
            .await
            .map_err(|err| VfsError::local(err, path))
    }

    async fn open_dir(
        &self,
        parent: Option<&LocalDir>,
        path: &PathBuf,
    ) -> Result<LocalDir, VfsError> {
        let (parent, target) = (parent.map(|dir| Arc::clone(&dir.0)), path.clone());
        tokio::task::spawn_blocking(move || match parent {
            Some(dir) => open_dir_at(&dir, name_of(&target)?),
            None => open_dir_at(CWD, os_path(&target).as_os_str()),
        })
        .await
        .map_err(VfsError::task_failed)?
        .map(|fd| LocalDir(Arc::new(fd)))
        .map_err(|err| VfsError::local(err.into(), path))
    }

    async fn remove_in(
        &self,
        dir: &LocalDir,
        path: &PathBuf,
        is_dir: bool,
    ) -> Result<(), VfsError> {
        let (dir, target) = (Arc::clone(&dir.0), path.clone());
        let flags = if is_dir {
            AtFlags::REMOVEDIR
        } else {
            AtFlags::empty()
        };
        tokio::task::spawn_blocking(move || rustix::fs::unlinkat(&dir, name_of(&target)?, flags))
            .await
            .map_err(VfsError::task_failed)?
            .map_err(|err| VfsError::local(err.into(), path))
    }

    async fn open_file_in(&self, dir: &LocalDir, path: &PathBuf) -> Result<LocalReader, VfsError> {
        open_regular(Some(Arc::clone(&dir.0)), path).await
    }

    async fn open_regular_file(&self, path: &PathBuf) -> Result<LocalReader, VfsError> {
        open_regular(None, path).await
    }

    async fn read_link_in(&self, dir: &LocalDir, path: &PathBuf) -> Result<Vec<u8>, VfsError> {
        let (dir, target) = (Arc::clone(&dir.0), path.clone());
        tokio::task::spawn_blocking(move || {
            rustix::fs::readlinkat(&dir, name_of(&target)?, Vec::new())
        })
        .await
        .map_err(VfsError::task_failed)?
        .map(std::ffi::CString::into_bytes)
        .map_err(|err| VfsError::local(err.into(), path))
    }

    async fn set_dir_attributes(
        &self,
        dir: &LocalDir,
        path: &PathBuf,
        permissions: Option<u32>,
        modified: Option<SystemTime>,
    ) -> Result<(), VfsError> {
        let dir = Arc::clone(&dir.0);
        tokio::task::spawn_blocking(move || {
            set_attributes(&fs::File::from(dir.try_clone()?), permissions, modified)
        })
        .await
        .map_err(VfsError::task_failed)?
        .map_err(|err| VfsError::local(err, path))
    }

    async fn symlink_metadata_in(
        &self,
        dir: &LocalDir,
        path: &PathBuf,
    ) -> Result<Metadata, VfsError> {
        let (dir, target) = (Arc::clone(&dir.0), path.clone());
        tokio::task::spawn_blocking(move || {
            rustix::fs::statat(&dir, name_of(&target)?, AtFlags::SYMLINK_NOFOLLOW)
        })
        .await
        .map_err(VfsError::task_failed)?
        .map(|stat| convert_stat(&stat))
        .map_err(|err| VfsError::local(err.into(), path))
    }

    async fn rename(&self, from: &PathBuf, to: &PathBuf, replace: bool) -> Result<(), VfsError> {
        let result = if replace {
            tokio::fs::rename(from, to).await
        } else {
            let (source, target) = (from.clone(), to.clone());
            tokio::task::spawn_blocking(move || rename_new(&source, &target))
                .await
                .map_err(VfsError::task_failed)?
        };
        result.map_err(|err| {
            // The name that is taken is the target; any other trouble is the source's.
            let path = if err.kind() == io::ErrorKind::AlreadyExists {
                to
            } else {
                from
            };
            VfsError::local(err, path)
        })
    }

    async fn read_link(&self, path: &PathBuf) -> Result<Vec<u8>, VfsError> {
        tokio::fs::read_link(path)
            .await
            .map(|target| target.into_os_string().into_vec())
            .map_err(|err| VfsError::local(err, path))
    }

    async fn create_symlink(&self, target: &[u8], path: &PathBuf) -> Result<(), VfsError> {
        tokio::fs::symlink(OsStr::from_bytes(target), path)
            .await
            .map_err(|err| VfsError::local(err, path))
    }

    async fn hard_link(&self, from: &PathBuf, to: &PathBuf) -> Result<(), VfsError> {
        // `linkat` without `AT_SYMLINK_FOLLOW`, on Linux and macOS alike.
        tokio::fs::hard_link(from, to)
            .await
            .map_err(|err| VfsError::local(err, to))
    }

    async fn open_file_range(
        &self,
        path: &PathBuf,
        offset: u64,
        length: u64,
    ) -> Result<LocalReader, VfsError> {
        let target = path.clone();
        let opened = tokio::task::spawn_blocking(move || {
            let file = fs::File::open(target)?;
            let metadata = file.metadata()?;
            Ok::<_, io::Error>((file, Metadata::from(&metadata)))
        })
        .await
        .map_err(VfsError::task_failed)?
        .map_err(|err| VfsError::local(err, path))?;
        let (file, metadata) = opened;
        let mut file = tokio::fs::File::from_std(file);
        if offset > 0 {
            file.seek(io::SeekFrom::Start(offset))
                .await
                .map_err(|err| VfsError::local(err, path))?;
        }
        Ok(LocalReader {
            file,
            path: path.clone(),
            left: length,
            metadata,
        })
    }

    async fn create_file(
        &self,
        path: &PathBuf,
        replace: Option<&Metadata>,
    ) -> Result<LocalWriter, VfsError> {
        create_file(path, replace, 0o666).await
    }

    async fn create_temporary(
        &self,
        path: &PathBuf,
        private: bool,
    ) -> Result<(LocalWriter, PathBuf), VfsError> {
        let mode = if private { 0o600 } else { 0o666 };
        Ok((create_file(path, None, mode).await?, path.clone()))
    }
}

async fn create_file(
    path: &Path,
    replace: Option<&Metadata>,
    mode: u32,
) -> Result<LocalWriter, VfsError> {
    let mut options = tokio::fs::OpenOptions::new();
    options.write(true).mode(mode);
    if replace.is_some() {
        let flags = OFlags::NOFOLLOW | OFlags::NONBLOCK;
        options.custom_flags(flags.bits().cast_signed());
    } else {
        options.create_new(true);
    }
    let file = options
        .open(path)
        .await
        .map_err(|err| VfsError::local(err, path))?;
    if let Some(expected) = replace {
        let meta = file.metadata().await.map_err(VfsError::Io)?;
        if !meta.is_file() || Metadata::from(&meta) != *expected {
            return Err(VfsError::Changed(path.display().to_string()));
        }
        file.set_len(0)
            .await
            .map_err(|error| VfsError::local(error, path))?;
    }
    Ok(LocalWriter {
        file,
        path: path.to_owned(),
        written: 0,
    })
}

/// Opens the regular file that `path` names for reading: in `dir`, the directory it is in,
/// without following a symlink there, or else by its path; [`VfsError::Changed`] if it is no
/// regular file.
async fn open_regular(dir: Option<Arc<OwnedFd>>, path: &Path) -> Result<LocalReader, VfsError> {
    let target = path.to_path_buf();
    let opened = tokio::task::spawn_blocking(move || {
        // Not to wait for a writer, should a FIFO have taken the name.
        // shortcut: a file under a lease (NFS, SMB oplocks) fails with EAGAIN rather than wait
        // for it, which the failure frees; try the same open again after a while, if needed.
        let flags = OFlags::RDONLY | OFlags::NONBLOCK | OFlags::CLOEXEC;
        let fd = match &dir {
            Some(dir) => {
                let flags = flags | OFlags::NOFOLLOW;
                rustix::fs::openat(dir, name_of(&target)?, flags, Mode::empty())
            }
            None => rustix::fs::openat(CWD, os_path(&target), flags, Mode::empty()),
        };
        let fd = match fd {
            // A symlink O_NOFOLLOW refuses, or a loop of them; a socket or a device that opens not.
            Err(Errno::LOOP | Errno::NXIO | Errno::OPNOTSUPP) => return Ok(None),
            fd => fd?,
        };
        let file = fs::File::from(fd);
        let metadata = file.metadata()?;
        Ok::<_, io::Error>(metadata.is_file().then_some((file, metadata)))
    })
    .await
    .map_err(VfsError::task_failed)?
    .map_err(|err| VfsError::local(err, path))?;
    let Some((file, metadata)) = opened else {
        return Err(VfsError::Changed(path.display().to_string()));
    };
    Ok(LocalReader {
        file: tokio::fs::File::from_std(file),
        path: path.to_path_buf(),
        left: u64::MAX,
        metadata: Metadata::from(&metadata),
    })
}

/// Renames `from` to `to` unless something has that name, in one step where the file system
/// can.
fn rename_new(from: &Path, to: &Path) -> io::Result<()> {
    match rustix::fs::renameat_with(CWD, from, CWD, to, RenameFlags::NOREPLACE) {
        // shortcut: where the file system cannot (NFS, SMB, some FUSE), `to` is looked at first,
        // and a name taken in between is replaced; link and unlink there if that matters.
        Err(Errno::INVAL | Errno::NOTSUP | Errno::NOSYS) => {
            if fs::symlink_metadata(to).is_ok() {
                return Err(io::ErrorKind::AlreadyExists.into());
            }
            fs::rename(from, to)
        }
        result => Ok(result?),
    }
}

/// Gives the open `file` the permission bits of `permissions` and the modification time, where
/// given; the access time becomes the current time.
fn set_attributes(
    file: &fs::File,
    permissions: Option<u32>,
    modified: Option<SystemTime>,
) -> io::Result<()> {
    if let Some(mode) = permissions {
        file.set_permissions(fs::Permissions::from_mode(mode & 0o7777))?;
    }
    if let Some(time) = modified {
        let times = fs::FileTimes::new()
            .set_accessed(SystemTime::now())
            .set_modified(time);
        file.set_times(times)?;
    }
    Ok(())
}

/// Metadata of what `stat` tells, as [`convert`] has it of what std tells.
fn convert_stat(stat: &rustix::fs::Stat) -> Metadata {
    let (dev, mode, nanos) = raw_stat(stat);
    let kind = match rustix::fs::FileType::from_raw_mode(stat.st_mode) {
        rustix::fs::FileType::RegularFile => FileKind::File,
        rustix::fs::FileType::Directory => FileKind::Dir,
        rustix::fs::FileType::Symlink => FileKind::Symlink,
        rustix::fs::FileType::Fifo => FileKind::Fifo,
        rustix::fs::FileType::Socket => FileKind::Socket,
        rustix::fs::FileType::CharacterDevice => FileKind::CharDevice,
        rustix::fs::FileType::BlockDevice => FileKind::BlockDevice,
        rustix::fs::FileType::Unknown => FileKind::Unknown,
    };
    Metadata {
        kind,
        size: Some(stat.st_size.cast_unsigned()),
        permissions: Some(mode & 0o7777),
        modified: time_of(stat.st_mtime, nanos),
        uid: Some(stat.st_uid),
        gid: Some(stat.st_gid),
        inode: Some((dev, stat.st_ino)),
    }
}

/// The device number, the mode, and the nanoseconds of the modification time of `stat`, as
/// std reads them.
#[cfg(target_os = "macos")]
fn raw_stat(stat: &rustix::fs::Stat) -> (u64, u32, i64) {
    let dev = i64::from(stat.st_dev).cast_unsigned();
    (dev, u32::from(stat.st_mode), stat.st_mtime_nsec)
}

/// The device number, the mode, and the nanoseconds of the modification time of `stat`, as
/// std reads them.
#[cfg(target_os = "linux")]
fn raw_stat(stat: &rustix::fs::Stat) -> (u64, u32, i64) {
    (stat.st_dev, stat.st_mode, stat.st_mtime_nsec.cast_signed())
}

/// The time `secs` and `nanos` after 1970, as std makes it of a `stat`; `None` where std has
/// none either.
fn time_of(secs: i64, nanos: i64) -> Option<SystemTime> {
    let nanos = u64::try_from(nanos)
        .ok()
        .filter(|&nanos| nanos < 1_000_000_000)?;
    let whole = Duration::from_secs(secs.unsigned_abs());
    let start = if secs < 0 {
        UNIX_EPOCH.checked_sub(whole)
    } else {
        UNIX_EPOCH.checked_add(whole)
    };
    start?.checked_add(Duration::from_nanos(nanos))
}

/// The name of the entry at `path` in the directory it is in.
fn name_of(path: &Path) -> Result<&OsStr, Errno> {
    path.file_name().ok_or(Errno::INVAL)
}

/// The path to pass to the OS, which rejects the empty path.
fn os_path(path: &Path) -> &Path {
    if path.is_empty() {
        Path::new(".")
    } else {
        path
    }
}

fn read_dir(path: &Path, resolve_links: bool) -> Result<Vec<DirEntry>, VfsError> {
    let error = |err| VfsError::local(err, path);
    let mut entries = Vec::new();
    for entry in fs::read_dir(os_path(path)).map_err(error)? {
        let entry = entry.map_err(error)?;
        // `DirEntry::metadata` does not follow symlinks.
        let metadata = match entry.metadata() {
            Ok(metadata) => Metadata::from(&metadata),
            // Removed after the directory was read.
            Err(err) if err.kind() == io::ErrorKind::NotFound => continue,
            Err(_) => Metadata::of_kind(entry.file_type().map_or(FileKind::Unknown, kind_of)),
        };
        let (target_kind, link_target) = if resolve_links && metadata.kind == FileKind::Symlink {
            let path = entry.path();
            let kind = fs::metadata(&path)
                .ok()
                .map(|target| kind_of(target.file_type()));
            let target = fs::read_link(&path)
                .ok()
                .map(|target| target.into_os_string().into_vec());
            (kind, target)
        } else {
            (None, None)
        };
        entries.push(DirEntry {
            name: entry.file_name().into_vec(),
            metadata,
            target_kind,
            link_target,
        });
    }
    Ok(entries)
}

impl From<&fs::Metadata> for Metadata {
    fn from(metadata: &fs::Metadata) -> Self {
        Self {
            kind: kind_of(metadata.file_type()),
            size: Some(metadata.len()),
            permissions: Some(metadata.mode() & 0o7777),
            modified: metadata.modified().ok(),
            uid: Some(metadata.uid()),
            gid: Some(metadata.gid()),
            inode: Some((metadata.dev(), metadata.ino())),
        }
    }
}

fn kind_of(file_type: fs::FileType) -> FileKind {
    if file_type.is_file() {
        FileKind::File
    } else if file_type.is_dir() {
        FileKind::Dir
    } else if file_type.is_symlink() {
        FileKind::Symlink
    } else if file_type.is_fifo() {
        FileKind::Fifo
    } else if file_type.is_socket() {
        FileKind::Socket
    } else if file_type.is_block_device() {
        FileKind::BlockDevice
    } else if file_type.is_char_device() {
        FileKind::CharDevice
    } else {
        FileKind::Unknown
    }
}

#[cfg(test)]
mod tests {
    use std::assert_matches;
    use std::time::UNIX_EPOCH;

    use super::*;
    use crate::fixture;

    #[tokio::test]
    async fn lists_a_directory() {
        let dir = fixture::tree();
        let plain = LocalFs
            .list_entries(&dir.path().to_path_buf())
            .await
            .unwrap();
        let link = fixture::entry(&plain, "link-dir");
        assert_eq!(link.metadata.kind, FileKind::Symlink);
        assert_eq!((link.target_kind, &link.link_target), (None, &None));
        let entries = LocalFs.list_dir(&dir.path().to_path_buf()).await.unwrap();
        fixture::check_tree(&entries, dir.path());

        let file = fixture::entry(&entries, "file.txt");
        let local = fs::metadata(dir.path().join("file.txt")).unwrap();
        assert_eq!(file.metadata.modified, Some(local.modified().unwrap()));

        for name in ["dir", "link-dir"] {
            let names = fixture::names(&LocalFs, &dir.path().join(name)).await;
            assert_eq!(names, ["inner.txt"], "{name}");
        }
    }

    #[tokio::test]
    async fn lists_special_files() {
        let dir = fixture::special_files();
        let entries = LocalFs.list_dir(&dir.path().to_path_buf()).await.unwrap();
        fixture::check_special_files(&entries);
    }

    #[tokio::test]
    async fn metadata_follows_symlinks() {
        let dir = fixture::tree();
        let path = |name: &str| dir.path().join(name);

        let file = LocalFs.metadata(&path("link-file")).await.unwrap();
        assert_eq!(file.kind, FileKind::File);
        assert_eq!(file.size, Some(5));
        assert_eq!(file.permissions, Some(0o640));
        let sub = LocalFs.metadata(&path("link-dir")).await.unwrap();
        assert_eq!(sub.kind, FileKind::Dir);

        let err = LocalFs.metadata(&path("dangling")).await.unwrap_err();
        assert_matches!(
            &err,
            VfsError::NotFound(p, _) if *p == path("dangling").display().to_string(),
        );
    }

    #[tokio::test]
    async fn tells_the_space_of_the_file_system() {
        let dir = tempfile::tempdir().unwrap();
        let space = LocalFs.space(&dir.path().to_path_buf()).await.unwrap();
        let space = space.expect("a local file system tells its space");
        assert!(
            space.total > 0 && space.available <= space.total,
            "{space:?}"
        );

        let missing = dir.path().join("missing");
        let err = LocalFs.space(&missing).await.unwrap_err();
        assert_matches!(err, VfsError::NotFound(..));
    }

    #[tokio::test]
    async fn changes_entries() {
        let dir = tempfile::tempdir().unwrap();
        fixture::check_changes(&LocalFs, dir.path(), |name| dir.path().join(name)).await;
    }

    #[tokio::test]
    async fn opens_directories_to_remove_in() {
        let dir = tempfile::tempdir().unwrap();
        fixture::check_open_dirs(&LocalFs, dir.path(), |name| dir.path().join(name)).await;
    }

    #[tokio::test]
    async fn opens_only_files_in_a_directory_without_following_links() {
        let root = fixture::special_files();
        let path = |name: &str| root.path().join(name);
        fs::create_dir(path("sub")).unwrap();
        let dir = LocalFs
            .open_dir(None, &root.path().to_path_buf())
            .await
            .unwrap();
        // `null` is a link to /dev/null, and a socket does not open; the FIFO opens without
        // waiting for a writer.
        for name in ["null", "socket", "sub", "fifo"] {
            let err = LocalFs.open_file_in(&dir, &path(name)).await.unwrap_err();
            assert_matches!(err, VfsError::Changed(..), "{name}");
            let there = LocalFs
                .symlink_metadata_in(&dir, &path(name))
                .await
                .unwrap();
            assert_eq!(
                there,
                Metadata::from(&fs::symlink_metadata(path(name)).unwrap()),
                "{name}"
            );
        }
    }

    #[tokio::test]
    async fn opens_only_regular_files_by_path_following_links() {
        let root = fixture::special_files();
        let path = |name: &str| root.path().join(name);
        fs::create_dir(path("sub")).unwrap();
        fs::write(path("file"), "file").unwrap();
        std::os::unix::fs::symlink("file", path("link")).unwrap();
        // `null` is a link to /dev/null; the FIFO opens without waiting for a writer.
        for name in ["null", "socket", "sub", "fifo"] {
            let err = LocalFs.open_regular_file(&path(name)).await.unwrap_err();
            assert_matches!(err, VfsError::Changed(..), "{name}");
        }
        let mut reader = LocalFs.open_regular_file(&path("link")).await.unwrap();
        assert_eq!(reader.read().await.unwrap().as_deref(), Some(&b"file"[..]));
        let missing = LocalFs.open_regular_file(&path("missing")).await;
        assert_matches!(missing, Err(VfsError::NotFound(..)));
    }

    #[tokio::test]
    async fn sets_attributes_through_what_is_open_whatever_takes_its_path() {
        let root = tempfile::tempdir().unwrap();
        let path = |name: &str| root.path().join(name);
        let mode = |name: &str| fs::metadata(path(name)).unwrap().mode() & 0o7777;
        fs::create_dir(path("dir")).unwrap();
        fs::create_dir(path("other-dir")).unwrap();
        fs::write(path("other"), "other").unwrap();
        for name in ["dir", "other-dir", "other"] {
            fs::set_permissions(path(name), fs::Permissions::from_mode(0o700)).unwrap();
        }
        let mut writer = LocalFs.create_file(&path("file"), None).await.unwrap();
        writer.write(b"x".to_vec()).await.unwrap();
        let dir = LocalFs.open_dir(None, &path("dir")).await.unwrap();
        // Each goes aside, and a symlink to another takes its name.
        for (name, other) in [("file", "other"), ("dir", "other-dir")] {
            fs::rename(path(name), path(&format!("{name}-aside"))).unwrap();
            std::os::unix::fs::symlink(path(other), path(name)).unwrap();
        }
        writer.set_attributes(Some(0o644), None).await.unwrap();
        writer.finish().await.unwrap();
        LocalFs
            .set_dir_attributes(&dir, &path("dir"), Some(0o755), None)
            .await
            .unwrap();
        assert_eq!((mode("file-aside"), mode("dir-aside")), (0o644, 0o755));
        assert_eq!((mode("other"), mode("other-dir")), (0o700, 0o700));
    }

    #[tokio::test]
    async fn creates_and_removes_a_private_directory_in_the_parent_it_opened() {
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path().join("runtime");
        let moved = tmp.path().join("moved");
        let path = root.join("copies");
        fs::create_dir(&root).unwrap();
        let parent = LocalFs.open_dir(None, &root).await.unwrap();
        fs::rename(&root, &moved).unwrap();
        fs::create_dir_all(&path).unwrap();
        let private = parent.create_private(&path).await.unwrap();
        let created = moved.join("copies");
        assert_eq!(fs::metadata(&created).unwrap().mode() & 0o777, 0o700);
        private.remove_empty_in(&parent, &path).await.unwrap();
        assert!(!created.exists());
        assert!(path.is_dir());
    }

    #[tokio::test]
    async fn a_failed_open_removes_only_the_empty_directory_just_created() {
        let tmp = tempfile::tempdir().unwrap();
        let parent = LocalFs
            .open_dir(None, &tmp.path().to_owned())
            .await
            .unwrap();
        let path = tmp.path().join("copies");
        let name = path.file_name().unwrap();
        fs::create_dir(&path).unwrap();
        let created = rustix::fs::statat(&parent.0, name, AtFlags::SYMLINK_NOFOLLOW).unwrap();
        let fail = || {
            let result = parent.finish_create(name, &created, Err(Errno::MFILE));
            assert_matches!(result, Err(Errno::MFILE));
        };
        let moved = tmp.path().join("moved");
        fs::rename(&path, &moved).unwrap();
        fs::create_dir(&path).unwrap();
        fail();
        assert!(path.is_dir());
        fs::remove_dir(&path).unwrap();
        fs::rename(moved, &path).unwrap();
        let backup = path.join("notes~");
        fs::write(&backup, "keep").unwrap();
        fail();
        assert_eq!(fs::read(&backup).unwrap(), b"keep");
        fs::remove_file(backup).unwrap();
        fail();
        assert!(!path.exists());
    }

    #[tokio::test]
    async fn only_an_editor_save_can_replace_a_temporary_file() {
        let tmp = tempfile::tempdir().unwrap();
        let dir = LocalFs
            .open_dir(None, &tmp.path().to_owned())
            .await
            .unwrap();
        let path = tmp.path().join("notes");
        let backup = tmp.path().join("notes~");
        let mut copy = dir.temporary_file(path.clone());
        copy.create().await.unwrap();
        fs::write(&path, "original").unwrap();
        fs::hard_link(&path, &backup).unwrap();
        assert_matches!(copy.check().await, Err(VfsError::Changed(_)));
        fs::remove_file(&backup).unwrap();
        copy.check().await.unwrap();
        fs::rename(&path, &backup).unwrap();
        fs::write(&path, "edited").unwrap();
        fs::set_permissions(&path, fs::Permissions::from_mode(0o644)).unwrap();
        assert_matches!(copy.open_owned().await, Err(VfsError::Changed(_)));
        assert_matches!(copy.remove().await, Err(VfsError::Changed(_)));
        copy.accept_edit().await.unwrap();
        assert_eq!(
            copy.open_owned().await.unwrap().metadata().unwrap().len(),
            6
        );
        assert_eq!(fs::metadata(&path).unwrap().mode() & 0o777, 0o600);
        copy.remove().await.unwrap();
        assert!(!path.exists());
        assert_eq!(fs::read(backup).unwrap(), b"original");
    }

    #[tokio::test]
    async fn an_edit_after_the_last_read_prevents_removal_even_on_the_same_inode() {
        let tmp = tempfile::tempdir().unwrap();
        let dir = LocalFs
            .open_dir(None, &tmp.path().to_owned())
            .await
            .unwrap();
        let path = tmp.path().join("notes");
        let mut copy = dir.temporary_file(path.clone());
        copy.create().await.unwrap();
        let file = copy.open_owned().await.unwrap();
        let before = Metadata::from(&file.metadata().unwrap());
        fs::write(&path, "edited").unwrap();
        let now = file.metadata().unwrap();
        let changed = (now.ctime(), now.ctime_nsec());
        assert_matches!(
            copy.remove_unchanged(before, changed).await,
            Err(VfsError::Changed(_))
        );
        let mut old_time = Metadata::from(&now);
        old_time.modified = Some(UNIX_EPOCH);
        assert_matches!(
            copy.remove_unchanged(old_time, changed).await,
            Err(VfsError::Changed(_))
        );
        // A save can restore both the length and mtime. Only ctime then tells the revisions apart.
        let earlier = (changed.0 - 1, changed.1);
        assert_matches!(
            copy.remove_unchanged(Metadata::from(&now), earlier).await,
            Err(VfsError::Changed(_))
        );
        assert_eq!(fs::read(&path).unwrap(), b"edited");
        copy.remove_unchanged(Metadata::from(&now), changed)
            .await
            .unwrap();
        assert!(!path.exists());
    }

    #[tokio::test]
    async fn an_edited_copy_cannot_adopt_a_link_a_directory_or_a_file_in_a_replaced_parent() {
        let tmp = tempfile::tempdir().unwrap();
        let runtime = LocalFs
            .open_dir(None, &tmp.path().to_owned())
            .await
            .unwrap();
        let dir = tmp.path().join("edit");
        let private = runtime.create_private(&dir).await.unwrap();
        let path = dir.join("notes");
        let mut copy = private.temporary_file(path.clone());
        copy.create().await.unwrap();
        fs::remove_file(&path).unwrap();
        let other = tmp.path().join("notes");
        fs::write(&other, "outside").unwrap();
        fs::set_permissions(&other, fs::Permissions::from_mode(0o644)).unwrap();
        std::os::unix::fs::symlink(&other, &path).unwrap();
        assert_matches!(copy.accept_edit().await, Err(VfsError::Changed(_)));
        fs::remove_file(&path).unwrap();
        fs::hard_link(&other, &path).unwrap();
        assert_matches!(copy.accept_edit().await, Err(VfsError::Changed(_)));
        fs::remove_file(&path).unwrap();
        fs::create_dir(&path).unwrap();
        assert_matches!(copy.accept_edit().await, Err(VfsError::Changed(_)));
        fs::remove_dir(&path).unwrap();
        fs::write(&path, "unclaimed").unwrap();
        fs::rename(&dir, tmp.path().join("moved")).unwrap();
        std::os::unix::fs::symlink(tmp.path(), &dir).unwrap();
        assert_matches!(copy.accept_edit().await, Err(VfsError::Changed(_)));
        assert_matches!(copy.remove().await, Err(VfsError::Changed(_)));
        assert_eq!(fs::metadata(&other).unwrap().mode() & 0o777, 0o644);
        assert_eq!(fs::read(&other).unwrap(), b"outside");
    }

    #[tokio::test]
    async fn removes_in_the_directory_opened_whatever_takes_its_path() {
        let root = tempfile::tempdir().unwrap();
        let path = |name: &str| root.path().join(name);
        fs::create_dir_all(path("dir")).unwrap();
        fs::create_dir_all(path("outside")).unwrap();
        fs::write(path("dir/file"), "x").unwrap();
        fs::write(path("outside/file"), "keep").unwrap();
        let dir = LocalFs.open_dir(None, &path("dir")).await.unwrap();
        fs::rename(path("dir"), path("moved")).unwrap();
        std::os::unix::fs::symlink(path("outside"), path("dir")).unwrap();
        LocalFs
            .remove_in(&dir, &path("dir/file"), false)
            .await
            .unwrap();
        assert!(!path("moved/file").exists());
        assert!(path("outside/file").exists());
    }

    #[tokio::test]
    async fn makes_and_reads_links() {
        let dir = tempfile::tempdir().unwrap();
        fixture::check_links(&LocalFs, dir.path(), |name| dir.path().join(name)).await;
    }

    #[tokio::test]
    async fn writes_and_reads_files() {
        let dir = tempfile::tempdir().unwrap();
        fixture::check_files(&LocalFs, dir.path(), |name| dir.path().join(name)).await;
    }

    #[tokio::test]
    async fn reads_a_range_of_a_file() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("file");
        let size = 3 * CHUNK + 17;
        let data = fixture::pattern(size);
        fs::write(&file, &data).unwrap();
        // Within a chunk, over several, and to the end of the file.
        for (offset, length) in [
            (0, 1),
            (0, CHUNK),
            (5, CHUNK + 1),
            (CHUNK - 1, 2 * CHUNK + 2),
            (size - 9, 9),
            (0, size),
        ] {
            let read = fixture::read_range(&LocalFs, &file, offset as u64, length as u64);
            assert!(
                read.await.unwrap() == data[offset..offset + length],
                "{length} from {offset}"
            );
        }
    }

    #[tokio::test]
    async fn a_range_past_the_end_reads_what_there_is() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("file");
        let size = CHUNK + 17;
        let data = fixture::pattern(size);
        fs::write(&file, &data).unwrap();
        for (offset, length) in [
            (0, size as u64 + 1),
            (size - 9, 100),
            (5, u64::MAX),
            (size, 100),
            (size + 5, 100),
        ] {
            let rest = data.get(offset..).unwrap_or_default();
            let read = fixture::read_range(&LocalFs, &file, offset as u64, length);
            assert!(read.await.unwrap() == rest, "{length} from {offset}");
        }
    }

    #[tokio::test]
    async fn a_range_of_no_bytes_reads_nothing() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("file");
        fs::write(&file, "hello").unwrap();
        for offset in [0, 2, 5, 9] {
            let mut reader = LocalFs.open_file_range(&file, offset, 0).await.unwrap();
            assert!(reader.read().await.unwrap().is_none(), "from {offset}");
        }
        // The file is opened all the same.
        let missing = dir.path().join("missing");
        let err = LocalFs.open_file_range(&missing, 0, 0).await.unwrap_err();
        assert_matches!(err, VfsError::NotFound(..));
    }

    #[tokio::test]
    async fn sets_attributes() {
        let dir = tempfile::tempdir().unwrap();
        fixture::check_attributes(&LocalFs, dir.path(), |name| dir.path().join(name)).await;

        // The nanoseconds, and times before 1970.
        let file = dir.path().join("times");
        for time in [
            UNIX_EPOCH + std::time::Duration::new(1_600_000_000, 123_456_789),
            UNIX_EPOCH - std::time::Duration::from_millis(1_500),
        ] {
            let existing = LocalFs.symlink_metadata(&file).await.ok();
            let mut writer = LocalFs.create_file(&file, existing.as_ref()).await.unwrap();
            writer.set_attributes(None, Some(time)).await.unwrap();
            writer.finish().await.unwrap();
            assert_eq!(fs::metadata(&file).unwrap().modified().unwrap(), time);
        }
    }

    #[tokio::test]
    async fn symlink_metadata_does_not_follow() {
        let dir = fixture::tree();
        let path = |name: &str| dir.path().join(name);
        for name in ["link-dir", "link-file", "dangling"] {
            let link = LocalFs.symlink_metadata(&path(name)).await.unwrap();
            assert_eq!(link.kind, FileKind::Symlink, "{name}");
        }
        let file = LocalFs.symlink_metadata(&path("file.txt")).await.unwrap();
        assert_eq!(file.kind, FileKind::File);
    }

    #[tokio::test]
    async fn tells_paths_to_one_object() {
        let dir = fixture::tree();
        let path = |name: &str| dir.path().join(name);
        fs::hard_link(path("file.txt"), path("hard")).unwrap();
        let file = LocalFs.symlink_metadata(&path("file.txt")).await.unwrap();
        let hard = LocalFs.symlink_metadata(&path("hard")).await.unwrap();
        assert!(file.same_object(&hard), "a hard link is the file");
        let link = LocalFs.symlink_metadata(&path("link-file")).await.unwrap();
        assert!(
            !file.same_object(&link),
            "a symlink is an object of its own"
        );
        let target = LocalFs.metadata(&path("link-file")).await.unwrap();
        assert!(file.same_object(&target), "followed, it is the file");
        let listed = LocalFs.list_dir(&dir.path().to_path_buf()).await.unwrap();
        let entry = fixture::entry(&listed, "file.txt");
        assert!(entry.metadata.same_object(&file), "listings tell the same");
    }

    #[tokio::test]
    async fn canonicalizes() {
        let dir = fixture::tree();
        let root = fs::canonicalize(dir.path()).unwrap();
        let canonical = LocalFs
            .canonicalize(&dir.path().join("link-dir/../file.txt"))
            .await
            .unwrap();
        assert_eq!(canonical, root.join("file.txt"));
        let canonical = LocalFs
            .canonicalize(&dir.path().join("link-dir"))
            .await
            .unwrap();
        assert_eq!(canonical, root.join("dir"));
    }

    #[tokio::test]
    async fn reports_missing_paths() {
        let dir = fixture::tree();
        let missing = dir.path().join("missing");
        let expected = missing.display().to_string();

        let err = LocalFs.list_dir(&missing).await.unwrap_err();
        assert_matches!(&err, VfsError::NotFound(p, _) if *p == expected);
        let err = LocalFs.metadata(&missing).await.unwrap_err();
        assert_matches!(&err, VfsError::NotFound(p, _) if *p == expected);
        let err = LocalFs.canonicalize(&missing).await.unwrap_err();
        assert_matches!(&err, VfsError::NotFound(p, _) if *p == expected);
    }

    #[tokio::test]
    async fn reports_permission_denied() {
        let dir = tempfile::tempdir().unwrap();
        let Some(locked) = fixture::LockedDir::new(dir.path()) else {
            return;
        };
        let err = LocalFs.list_dir(&locked.path).await.unwrap_err();
        let expected = locked.path.display().to_string();
        assert_matches!(&err, VfsError::PermissionDenied(p, _) if *p == expected);
    }

    #[tokio::test]
    async fn the_empty_path_is_the_current_directory() {
        let empty = PathBuf::new();
        let current = std::env::current_dir().unwrap();
        assert_eq!(
            LocalFs.canonicalize(&empty).await.unwrap(),
            fs::canonicalize(&current).unwrap()
        );
        assert_eq!(LocalFs.metadata(&empty).await.unwrap().kind, FileKind::Dir);
        assert_eq!(
            fixture::names(&LocalFs, &empty).await,
            fixture::names(&LocalFs, &current).await
        );
    }

    #[tokio::test]
    async fn listing_a_file_is_an_io_error() {
        let dir = fixture::tree();
        let err = LocalFs
            .list_dir(&dir.path().join("file.txt"))
            .await
            .unwrap_err();
        assert_matches!(err, VfsError::Io(_));
    }

    #[cfg(target_os = "linux")]
    #[tokio::test]
    async fn keeps_non_utf8_names() {
        use std::ffi::OsStr;
        use std::os::unix::ffi::OsStrExt;

        let dir = tempfile::tempdir().unwrap();
        fs::write(dir.path().join(OsStr::from_bytes(b"caf\xe9")), "").unwrap();
        let entries = LocalFs.list_dir(&dir.path().to_path_buf()).await.unwrap();
        assert_eq!(entries.len(), 1);
        assert_eq!(entries[0].name, b"caf\xe9");
        assert_eq!(entries[0].display_name(), "caf\u{fffd}");
    }
}
