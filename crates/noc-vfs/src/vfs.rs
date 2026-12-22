use std::ffi::OsStr;
use std::fmt;
use std::os::unix::ffi::OsStrExt as _;
use std::path::{Component, Path, PathBuf};
use std::time::SystemTime;

use crate::{DirEntry, FileKind, FileReader, FileWriter, Metadata, RemotePath, Space, VfsError};

/// What code that works on any backend needs from its paths. Equal paths are equal byte for
/// byte; a file system may still take two that are not for one entry.
pub trait VfsPath: Clone + PartialEq + fmt::Debug + Send + Sync + 'static {
    /// The entry `name`, as a directory listing names it, of the directory at this path.
    #[must_use]
    fn join_name(&self, name: &[u8]) -> Self;

    /// The last component; `None` for `/` and the empty path.
    fn name(&self) -> Option<&[u8]>;

    /// The path without its last component; `None` for `/` and the empty path.
    fn parent(&self) -> Option<Self>;

    /// The path for messages, with invalid UTF-8 replaced.
    fn display(&self) -> String;

    /// The path of these bytes, such as one a user typed.
    fn from_bytes(bytes: &[u8]) -> Self;

    /// The bytes of the path, as [`from_bytes`](Self::from_bytes) takes them.
    fn as_bytes(&self) -> &[u8];
}

impl VfsPath for PathBuf {
    fn join_name(&self, name: &[u8]) -> Self {
        self.join(OsStr::from_bytes(name))
    }

    fn name(&self) -> Option<&[u8]> {
        self.file_name().map(OsStr::as_bytes)
    }

    fn parent(&self) -> Option<Self> {
        self.as_path().parent().map(std::path::Path::to_path_buf)
    }

    fn display(&self) -> String {
        self.as_path().display().to_string()
    }

    fn from_bytes(bytes: &[u8]) -> Self {
        Self::from(OsStr::from_bytes(bytes))
    }

    fn as_bytes(&self) -> &[u8] {
        self.as_os_str().as_bytes()
    }
}

impl VfsPath for RemotePath {
    fn join_name(&self, name: &[u8]) -> Self {
        self.join(name)
    }

    fn name(&self) -> Option<&[u8]> {
        self.file_name()
    }

    fn parent(&self) -> Option<Self> {
        Self::parent(self)
    }

    fn display(&self) -> String {
        Self::display(self).into_owned()
    }

    fn from_bytes(bytes: &[u8]) -> Self {
        Self::new(bytes)
    }

    fn as_bytes(&self) -> &[u8] {
        Self::as_bytes(self)
    }
}

/// File system operations shared by the local and SFTP backends.
///
/// The futures are cancel-safe: dropping one stops waiting and leaks nothing. A change that was
/// already sent may still happen, so after a dropped change the file system is in one state or
/// the other; a rename over SFTP can stop in between (see [`Vfs::rename`]).
pub trait Vfs: Send + Sync {
    /// Owned path type: [`PathBuf`](std::path::PathBuf) for the local file system,
    /// [`RemotePath`](crate::RemotePath) for SFTP.
    type Path: VfsPath;
    type Reader: FileReader;
    type Writer: FileWriter;
    /// A directory open to read, remove, and set attributes in: [`LocalDir`](crate::LocalDir),
    /// the directory itself whatever takes its path later; over SFTP, which has no such handle,
    /// its path.
    type Dir: Clone + fmt::Debug + Send + Sync;

    /// Keep a reconnecting backend on one connection until the guard is dropped. The guard tells
    /// whether that connection is still current, so a move can leave its source on reconnect.
    fn hold_connection(&self) -> impl Fn() -> bool + Send + Sync {
        || true
    }

    /// A directory counted at the start of a job cannot be identified across connections.
    fn reconnected(&self) -> bool {
        false
    }

    /// Lists a directory without `.` and `..`, in no particular order.
    fn list_dir(
        &self,
        path: &Self::Path,
    ) -> impl Future<Output = Result<Vec<DirEntry>, VfsError>> + Send;

    /// Like `list_dir`, without reading symlinks or looking up their targets. A tree comparison
    /// reads the text of paired links only and must never need access to what they point to.
    fn list_entries(
        &self,
        path: &Self::Path,
    ) -> impl Future<Output = Result<Vec<DirEntry>, VfsError>> + Send {
        std::future::ready(Err(VfsError::Unsupported(path.display())))
    }

    /// Check a path from an earlier walk and return its current metadata. Only `root` itself
    /// may be a symlink. This cannot prevent a replacement after the check.
    fn check_entry(
        &self,
        root: &Self::Path,
        path: &Self::Path,
        kind: FileKind,
    ) -> impl Future<Output = Result<Metadata, VfsError>> + Send {
        async move {
            let relative = Path::new(OsStr::from_bytes(path.as_bytes()))
                .strip_prefix(OsStr::from_bytes(root.as_bytes()))
                .map_err(|_| VfsError::Changed(path.display()))?;
            let mut at = root.clone();
            let mut parts = relative.components().peekable();
            while let Some(Component::Normal(name)) = parts.next() {
                at = at.join_name(name.as_bytes());
                let expected = if parts.peek().is_some() {
                    FileKind::Dir
                } else {
                    kind
                };
                let metadata = self.symlink_metadata(&at).await?;
                if metadata.kind != expected {
                    return Err(VfsError::Changed(at.display()));
                }
                if parts.peek().is_none() {
                    return Ok(metadata);
                }
            }
            Err(VfsError::Changed(path.display()))
        }
    }

    /// Metadata of `path`, following symlinks.
    fn metadata(
        &self,
        path: &Self::Path,
    ) -> impl Future<Output = Result<Metadata, VfsError>> + Send;

    /// Metadata of `path` itself: a symlink is not followed.
    fn symlink_metadata(
        &self,
        path: &Self::Path,
    ) -> impl Future<Output = Result<Metadata, VfsError>> + Send;

    /// The size and free space of the file system that holds `path`; `None` when the backend
    /// cannot tell, as an SFTP server without `statvfs@openssh.com`. A dead network mount may
    /// never answer, so callers bound the wait.
    fn space(
        &self,
        path: &Self::Path,
    ) -> impl Future<Output = Result<Option<Space>, VfsError>> + Send;

    /// Absolute form of `path` with symlinks resolved.
    fn canonicalize(
        &self,
        path: &Self::Path,
    ) -> impl Future<Output = Result<Self::Path, VfsError>> + Send;

    /// Creates the directory `path` in an existing parent; [`VfsError::AlreadyExists`] if the
    /// name is taken.
    fn create_dir(&self, path: &Self::Path) -> impl Future<Output = Result<(), VfsError>> + Send;

    /// Removes a file, a symlink (not its target), or anything else but a directory.
    fn remove_file(&self, path: &Self::Path) -> impl Future<Output = Result<(), VfsError>> + Send;

    /// Removes an empty directory.
    fn remove_dir(&self, path: &Self::Path) -> impl Future<Output = Result<(), VfsError>> + Send;

    /// Opens the directory at `path`, without following a symlink there: the entry `path`
    /// names in `parent`, if given, which is the directory `path` is in. Over SFTP the
    /// directory is looked at now, and what has its path later is used.
    fn open_dir(
        &self,
        parent: Option<&Self::Dir>,
        path: &Self::Path,
    ) -> impl Future<Output = Result<Self::Dir, VfsError>> + Send;

    /// Removes the entry `path` names in `dir`, the directory it is in: as
    /// [`Vfs::remove_dir`] if `is_dir`, else as [`Vfs::remove_file`].
    fn remove_in(
        &self,
        dir: &Self::Dir,
        path: &Self::Path,
        is_dir: bool,
    ) -> impl Future<Output = Result<(), VfsError>> + Send;

    /// Opens the file that `path` names in `dir`, the directory it is in, for reading, without
    /// following a symlink there: [`VfsError::Changed`] if it is no regular file. Over SFTP it
    /// is opened by its path.
    fn open_file_in(
        &self,
        dir: &Self::Dir,
        path: &Self::Path,
    ) -> impl Future<Output = Result<Self::Reader, VfsError>> + Send;

    /// Opens the file at `path` for reading, following symlinks, as a job that found a regular
    /// file there does: [`VfsError::Changed`] if it is no regular file now, and a FIFO there
    /// opens without waiting for a writer. Over SFTP it is opened as [`Vfs::open_file`] does.
    fn open_regular_file(
        &self,
        path: &Self::Path,
    ) -> impl Future<Output = Result<Self::Reader, VfsError>> + Send;

    /// Gives `dir`, the directory opened at `path`, the permission bits (the lower twelve of
    /// `permissions`) and the modification time, where given, as
    /// [`FileWriter::set_attributes`](crate::FileWriter::set_attributes) does a file: locally
    /// through the directory opened, over SFTP by its path.
    fn set_dir_attributes(
        &self,
        dir: &Self::Dir,
        path: &Self::Path,
        permissions: Option<u32>,
        modified: Option<SystemTime>,
    ) -> impl Future<Output = Result<(), VfsError>> + Send;

    /// What the symlink that `path` names in `dir`, the directory it is in, points to, as
    /// [`Vfs::read_link`] tells it. Over SFTP it is read by its path.
    fn read_link_in(
        &self,
        dir: &Self::Dir,
        path: &Self::Path,
    ) -> impl Future<Output = Result<Vec<u8>, VfsError>> + Send;

    /// Metadata of the entry `path` names in `dir`, the directory it is in, without following
    /// a symlink, as [`Vfs::symlink_metadata`] tells it. Over SFTP it is asked by its path.
    fn symlink_metadata_in(
        &self,
        dir: &Self::Dir,
        path: &Self::Path,
    ) -> impl Future<Output = Result<Metadata, VfsError>> + Send;

    /// Renames `from` to `to` within this file system. If `replace`, an existing file at `to`
    /// is replaced where the backend can do that in one step: always locally, and over SFTP
    /// when the server has `posix-rename@openssh.com`, as OpenSSH does. Elsewhere it is
    /// [`VfsError::AlreadyExists`], and so is anything at `to` unless `replace`: in one step
    /// where the backend has one, locally `renameat2` or `renameatx_np`, over SFTP a link of a
    /// file to its new name and then the removal of the old one, which leaves both if
    /// dropped or cut off in between; elsewhere `to` is looked at first.
    fn rename(
        &self,
        from: &Self::Path,
        to: &Self::Path,
        replace: bool,
    ) -> impl Future<Output = Result<(), VfsError>> + Send;

    /// Publish a temporary file to a free name. Call `check` just before each request that
    /// could create the name. Once `published` runs, the new name is final, even if removing
    /// the temporary name takes longer than the cancellation deadline.
    fn publish_file(
        &self,
        from: &Self::Path,
        to: &Self::Path,
        check: impl Fn() -> Result<(), VfsError> + Send + Sync,
        published: impl FnOnce() + Send,
    ) -> impl Future<Output = Result<(), VfsError>> + Send {
        async move {
            check()?;
            self.rename(from, to, false).await?;
            published();
            Ok(())
        }
    }

    /// What the symlink at `path` points to, as stored: relative or absolute, never resolved.
    fn read_link(
        &self,
        path: &Self::Path,
    ) -> impl Future<Output = Result<Vec<u8>, VfsError>> + Send;

    /// Makes a symlink at `path` that points to `target`, stored as given;
    /// [`VfsError::AlreadyExists`] if the name is taken.
    fn create_symlink(
        &self,
        target: &[u8],
        path: &Self::Path,
    ) -> impl Future<Output = Result<(), VfsError>> + Send;

    /// Makes `to` another name of the entry at `from`, a hard link: locally of a symlink there
    /// itself, over SFTP through `hardlink@openssh.com`, as the server's `link` makes it.
    /// [`VfsError::AlreadyExists`] if the name is taken; [`VfsError::Unsupported`] where the
    /// backend makes none, as a server without that extension.
    fn hard_link(
        &self,
        from: &Self::Path,
        to: &Self::Path,
    ) -> impl Future<Output = Result<(), VfsError>> + Send {
        let _ = from;
        let error = VfsError::Unsupported(to.display());
        async { Err(error) }
    }

    /// Opens the file at `path` for reading, following symlinks.
    fn open_file(
        &self,
        path: &Self::Path,
    ) -> impl Future<Output = Result<Self::Reader, VfsError>> + Send {
        self.open_file_at(path, 0)
    }

    /// Opens the file at `path` for reading from byte `offset` on, following symlinks. An
    /// offset at or past the end reads nothing.
    fn open_file_at(
        &self,
        path: &Self::Path,
        offset: u64,
    ) -> impl Future<Output = Result<Self::Reader, VfsError>> + Send {
        self.open_file_range(path, offset, u64::MAX)
    }

    /// Opens the file at `path` for reading `length` bytes from byte `offset` on, following
    /// symlinks: the reader ends after them, or at the end of the file if that comes first, and
    /// asks for nothing past them. An offset at or past the end reads nothing.
    fn open_file_range(
        &self,
        path: &Self::Path,
        offset: u64,
        length: u64,
    ) -> impl Future<Output = Result<Self::Reader, VfsError>> + Send;

    /// Create a new file exclusively, or empty the regular file identified by `replace` after
    /// checking the opened handle. Without `replace`, a taken name is [`VfsError::AlreadyExists`].
    fn create_file(
        &self,
        path: &Self::Path,
        replace: Option<&Metadata>,
    ) -> impl Future<Output = Result<Self::Writer, VfsError>> + Send;

    /// Create exclusively at `path`, or in a new private directory there, returning the actual
    /// file path. When `private`, keep other users out from the first open until the caller sets
    /// the final mode. Only the caller removes a successfully returned file and its directory.
    fn create_temporary(
        &self,
        path: &Self::Path,
        private: bool,
    ) -> impl Future<Output = Result<(Self::Writer, Self::Path), VfsError>> + Send {
        async move {
            if private {
                return Err(VfsError::Unsupported(path.display()));
            }
            Ok((self.create_file(path, None).await?, path.clone()))
        }
    }
}
