use std::collections::HashSet;
use std::ffi::OsString;
use std::os::fd::{AsFd as _, BorrowedFd, OwnedFd};
use std::os::unix::ffi::{OsStrExt as _, OsStringExt as _};
use std::path::{Path, PathBuf};
use std::sync::Arc;

use rustix::fs::{self, AtFlags, CWD, Mode, OFlags};
use rustix::io::Errno;
use tokio::sync::Mutex;

use super::{LocalDir, LocalFs, convert_stat, name_of, os_path, raw_stat};
use crate::{FileKind, Metadata, VfsError};

/// Replace the permission bits in `mask` with those in `value`, keeping the others.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct ModeChange {
    pub mask: u32,
    pub value: u32,
}

impl ModeChange {
    pub fn apply(self, mode: u32) -> u32 {
        ((mode & !self.mask) | (self.value & self.mask)) & 0o7777
    }
}

/// The new owner and group. Each absent ID keeps the object's own value.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Ownership {
    pub uid: Option<u32>,
    pub gid: Option<u32>,
}

/// Apply the permission mask after any change of ownership.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct AttributeChange {
    pub mode: ModeChange,
    pub owner: Ownership,
}

/// A checked directory and its position in a permissions walk.
#[derive(Debug)]
pub struct LocalDirReader(Arc<Mutex<Stream>>);

#[derive(Debug)]
struct Stream {
    entries: fs::Dir,
    delivered: HashSet<OsString>,
}

impl LocalDirReader {
    /// Take a handle for a child operation. Only the stream needs to stay open during descent.
    ///
    /// # Errors
    /// Returns the error duplicating the directory descriptor.
    pub async fn directory(&self) -> Result<LocalDir, VfsError> {
        let stream = self.0.lock().await;
        let fd = stream
            .entries
            .fd()
            .and_then(|fd| rustix::io::fcntl_dupfd_cloexec(fd, 0))
            .map_err(|err| VfsError::Io(err.into()))?;
        Ok(LocalDir(Arc::new(fd)))
    }

    /// Apply a deferred change to the directory already verified by [`LocalFs::open_chmod_dir`].
    /// Its name may no longer be reachable after removing search permission from its parent.
    ///
    /// # Errors
    /// Returns the same errors as [`LocalFs::change_attributes_in`].
    pub async fn change_attributes(
        &self,
        path: &Path,
        expected: &Metadata,
        change: AttributeChange,
        check: impl FnOnce() -> Result<(), VfsError> + Send + 'static,
    ) -> Result<u32, VfsError> {
        let entry = Entry::new(None, path, expected, None);
        let stream = Arc::clone(&self.0).lock_owned().await;
        tokio::task::spawn_blocking(move || {
            let fd = stream.entries.fd().map_err(|err| entry.error(err))?;
            entry.change(Some(fd), change, check)
        })
        .await
        .map_err(VfsError::task_failed)?
    }

    /// Read each name once, excluding `.` and `..`, even when retrying after a read error.
    /// Check for cancellation while passing over the names already delivered.
    ///
    /// # Errors
    /// Returns the error reading the stream or checking for cancellation.
    pub async fn next_name(
        &mut self,
        check: impl Fn() -> Result<(), VfsError> + Send + 'static,
    ) -> Result<Option<OsString>, VfsError> {
        let mut stream = Arc::clone(&self.0).lock_owned().await;
        tokio::task::spawn_blocking(move || {
            loop {
                check()?;
                let entry = stream.entries.read().transpose().map_err(|err| {
                    // rustix reports EOF after a read error until the stream is rewound.
                    stream.entries.rewind();
                    VfsError::Io(err.into())
                })?;
                let Some(entry) = entry else {
                    return Ok(None);
                };
                let name = entry.file_name().to_bytes();
                if name == b"." || name == b".." {
                    continue;
                }
                let name = OsString::from_vec(name.to_vec());
                if stream.delivered.insert(name.clone()) {
                    return Ok(Some(name));
                }
            }
        })
        .await
        .map_err(VfsError::task_failed)?
    }
}

impl LocalDir {
    /// Apply a change through a directory handle retained by [`LocalFs::pin_chmod_dir`].
    ///
    /// # Errors
    /// Returns the same errors as [`LocalFs::change_attributes_in`].
    pub async fn change_attributes(
        &self,
        path: &Path,
        expected: &Metadata,
        change: AttributeChange,
        check: impl FnOnce() -> Result<(), VfsError> + Send + 'static,
    ) -> Result<u32, VfsError> {
        let entry = Entry::new(None, path, expected, None);
        let dir = self.clone();
        tokio::task::spawn_blocking(move || entry.change(Some(dir.0.as_fd()), change, check))
            .await
            .map_err(VfsError::task_failed)?
    }
}

impl LocalFs {
    /// Open a selected directory before another change can make its name inaccessible.
    ///
    /// # Errors
    /// Returns the error opening the directory or verifying its original name and attributes.
    pub async fn pin_chmod_dir(
        self,
        path: &Path,
        expected: &Metadata,
        link: Option<&Metadata>,
    ) -> Result<LocalDir, VfsError> {
        let entry = Entry::new(None, path, expected, link);
        tokio::task::spawn_blocking(move || {
            if entry.expected.kind != FileKind::Dir {
                return Err(entry.changed());
            }
            Ok(LocalDir(Arc::new(entry.open_for_change()?)))
        })
        .await
        .map_err(VfsError::task_failed)?
    }

    /// Directories needed to resolve a name, for ordering changes that may remove search access.
    /// These identities never authorize a change. The caller still verifies the name and target.
    ///
    /// # Errors
    /// Returns the error inspecting a link or a component of its stored path.
    pub async fn chmod_parents(
        self,
        parent: Option<&LocalDir>,
        path: &Path,
        expected: &Metadata,
    ) -> Result<Vec<(u64, u64)>, VfsError> {
        let entry = Entry::new(parent, path, expected, None);
        tokio::task::spawn_blocking(move || {
            if entry.expected.kind == FileKind::Symlink {
                entry.check_link(&entry.expected)?;
            }
            let (at, name) = entry.at()?;
            let mut parents = Vec::new();
            resolve(at, name.to_owned(), |id| parents.push(id)).map_err(|err| entry.error(err))?;
            Ok(parents)
        })
        .await
        .map_err(VfsError::task_failed)?
    }

    /// Resolve the last name of `path` in `parent` while it still matches `link`. A dangling
    /// link or a chain the system refuses to follow because of its length or a loop gives `None`.
    ///
    /// # Errors
    /// Returns [`VfsError::Changed`] for a replacement or altered link, or the error inspecting
    /// the link or its target.
    pub async fn chmod_link_target(
        self,
        parent: &LocalDir,
        path: &Path,
        link: &Metadata,
    ) -> Result<Option<Metadata>, VfsError> {
        let entry = Entry::new(Some(parent), path, link, None);
        tokio::task::spawn_blocking(move || {
            entry.link_target(|parent, name| fs::statat(parent, name, AtFlags::empty()))
        })
        .await
        .map_err(VfsError::task_failed)?
    }

    /// Open a directory for a walk, checking the name, mode and ownership.
    /// With `parent`, use only the last component of `path` in that directory.
    ///
    /// # Errors
    /// Returns [`VfsError::Changed`] for a replacement or changed attributes, or the error
    /// inspecting or opening the directory.
    pub async fn open_chmod_dir(
        self,
        parent: Option<&LocalDir>,
        path: &Path,
        expected: &Metadata,
        link: Option<&Metadata>,
    ) -> Result<LocalDirReader, VfsError> {
        let entry = Entry::new(parent, path, expected, link);
        tokio::task::spawn_blocking(move || {
            if entry.expected.kind != FileKind::Dir {
                return Err(entry.changed());
            }
            let fd = entry.open(OFlags::RDONLY)?;
            // Reopening "." would require search permission even to list an empty directory.
            let entries = fs::Dir::new(fd).map_err(|err| entry.error(err))?;
            Ok(LocalDirReader(Arc::new(Mutex::new(Stream {
                entries,
                delivered: HashSet::new(),
            }))))
        })
        .await
        .map_err(VfsError::task_failed)?
    }

    /// Change attributes and return the final permission bits. With `parent`, use only the last
    /// name in `path`. Follow a symlink only when `link` describes it and `expected` describes its
    /// target. A symlink itself can change ownership only. On macOS special files are checked by
    /// name in an open directory; a concurrent replacement can still take the change.
    /// Call `check` when the worker starts and immediately before the first write.
    ///
    /// # Errors
    /// Returns [`VfsError::Changed`] for a replacement or a change of mode or ownership,
    /// [`VfsError::ModeNotSet`] if the system dropped bits, or the error inspecting, opening
    /// or changing the entry. [`VfsError::OwnershipChanged`] wraps failures after a successful
    /// ownership change. A failure of `check` stops the change.
    pub async fn change_attributes_in(
        self,
        parent: Option<&LocalDir>,
        path: &Path,
        expected: &Metadata,
        link: Option<&Metadata>,
        change: AttributeChange,
        check: impl Fn() -> Result<(), VfsError> + Send + 'static,
    ) -> Result<u32, VfsError> {
        let entry = Entry::new(parent, path, expected, link);
        tokio::task::spawn_blocking(move || {
            check()?;
            entry.change(None, change, check)
        })
        .await
        .map_err(VfsError::task_failed)?
    }
}

fn resolve(
    at: BorrowedFd<'_>,
    mut target: PathBuf,
    mut parent: impl FnMut((u64, u64)),
) -> Result<PathBuf, Errno> {
    let mut name = PathBuf::new();
    let mut search_target = false;
    // Bound a changing or cyclic chain even if the kernel could resolve it at selection time.
    'links: for _ in 0..=40 {
        // Components drops a final "/.", but the kernel still needs search access for it,
        // including when the preceding name is itself a link.
        search_target |= target
            .as_os_str()
            .as_bytes()
            .rsplit(|&byte| byte == b'/')
            .find(|part| !part.is_empty())
            .is_some_and(|part| part == b".");
        let mut parts = target.components();
        while let Some(part) = parts.next() {
            name.push(part);
            let stat = fs::statat(at, &name, AtFlags::SYMLINK_NOFOLLOW)?;
            if fs::FileType::from_raw_mode(stat.st_mode) == fs::FileType::Symlink {
                let text = fs::readlinkat(at, &name, Vec::new())?;
                target = PathBuf::from(OsString::from_vec(text.into_bytes())).join(parts.as_path());
                name.pop();
                continue 'links;
            }
            if search_target || !parts.as_path().is_empty() {
                parent((raw_stat(&stat).0, stat.st_ino));
            }
        }
        return Ok(name);
    }
    Err(Errno::LOOP)
}

struct Entry {
    parent: Option<LocalDir>,
    path: PathBuf,
    expected: Metadata,
    link: Option<Metadata>,
}

#[derive(Clone, Copy)]
enum Handle<'a> {
    Open(BorrowedFd<'a>),
    #[cfg(target_os = "macos")]
    Special(BorrowedFd<'a>, &'a std::ffi::OsStr),
}

impl Entry {
    fn new(
        parent: Option<&LocalDir>,
        path: &Path,
        expected: &Metadata,
        link: Option<&Metadata>,
    ) -> Self {
        // A trailing slash would turn the last symlink into an intermediate component.
        let path = os_path(path);
        let path = if matches!(expected.kind, FileKind::Dir | FileKind::Symlink) {
            path.components().as_path()
        } else {
            path
        };
        Self {
            parent: parent.cloned(),
            path: path.to_owned(),
            expected: expected.clone(),
            link: link.cloned(),
        }
    }

    fn at(&self) -> Result<(BorrowedFd<'_>, &Path), VfsError> {
        match &self.parent {
            Some(dir) => {
                let name = name_of(&self.path).map_err(|err| self.error(err))?;
                Ok((dir.0.as_fd(), Path::new(name)))
            }
            None => Ok((CWD, &self.path)),
        }
    }

    fn error(&self, err: Errno) -> VfsError {
        VfsError::local(err.into(), &self.path)
    }

    fn changed(&self) -> VfsError {
        VfsError::Changed(self.path.display().to_string())
    }

    fn check_link(&self, link: &Metadata) -> Result<(), VfsError> {
        let (parent, name) = self.at()?;
        let actual =
            fs::statat(parent, name, AtFlags::SYMLINK_NOFOLLOW).map_err(|err| self.error(err))?;
        if link.kind != FileKind::Symlink || convert_stat(&actual) != *link {
            return Err(self.changed());
        }
        Ok(())
    }

    fn link_target(
        &self,
        lookup: impl FnOnce(BorrowedFd<'_>, &Path) -> Result<fs::Stat, Errno>,
    ) -> Result<Option<Metadata>, VfsError> {
        let (parent, name) = self.at()?;
        self.check_link(&self.expected)?;
        let target = lookup(parent, name);
        // A missing link itself must not look like a dangling target.
        self.check_link(&self.expected)?;
        match target {
            Ok(stat) => Ok(Some(convert_stat(&stat))),
            Err(Errno::NOENT | Errno::NOTDIR | Errno::LOOP) => Ok(None),
            Err(err) => Err(self.error(err)),
        }
    }

    fn check_target(&self, stat: &fs::Stat) -> Result<(), VfsError> {
        let actual = convert_stat(stat);
        if !actual.same_object(&self.expected)
            || actual.kind != self.expected.kind
            || actual.permissions != self.expected.permissions
            || actual.uid != self.expected.uid
            || actual.gid != self.expected.gid
            || (actual.kind == FileKind::Symlink && actual != self.expected)
        {
            return Err(self.changed());
        }
        Ok(())
    }

    fn check_name(&self) -> Result<(), VfsError> {
        let (parent, name) = self.at()?;
        let flags = if let Some(link) = &self.link {
            self.check_link(link)?;
            AtFlags::empty()
        } else {
            AtFlags::SYMLINK_NOFOLLOW
        };
        let named = fs::statat(parent, name, flags).map_err(|err| self.error(err))?;
        self.check_target(&named)
    }

    // Darwin cannot open a socket by name. Opening a FIFO or device can affect other processes.
    #[cfg(target_os = "macos")]
    fn special_at(&self) -> Result<(LocalDir, OsString), VfsError> {
        // Darwin's sys/fcntl.h defines O_SEARCH as O_EXEC | O_DIRECTORY. rustix lacks O_EXEC.
        const O_SEARCH: OFlags = OFlags::from_bits_retain(0x4000_0000 | OFlags::DIRECTORY.bits());

        self.check_name()?;
        let (at, path) = self.at()?;
        let resolved;
        let path = if self.link.is_some() {
            resolved = resolve(at, path.to_owned(), |_| {}).map_err(|err| self.error(err))?;
            &resolved
        } else {
            path
        };
        let name = name_of(path).map_err(|err| self.error(err))?.to_owned();
        let dir = path.parent().ok_or_else(|| self.changed())?;
        if dir.as_os_str().is_empty()
            && let Some(parent) = &self.parent
        {
            return Ok((parent.clone(), name));
        }
        let fd = fs::openat(at, os_path(dir), O_SEARCH | OFlags::CLOEXEC, Mode::empty())
            .map_err(|err| self.error(err))?;
        Ok((LocalDir(Arc::new(fd)), name))
    }

    #[cfg(target_os = "macos")]
    fn special_stat(
        &self,
        dir: BorrowedFd<'_>,
        name: &std::ffi::OsStr,
    ) -> Result<fs::Stat, VfsError> {
        if let Some(link) = &self.link {
            let (at, path) = self.at()?;
            self.check_link(link)?;
            let target = fs::statat(at, path, AtFlags::empty()).map_err(|err| self.error(err))?;
            if !convert_stat(&target).same_object(&self.expected) {
                return Err(self.changed());
            }
        }
        let stat =
            fs::statat(dir, name, AtFlags::SYMLINK_NOFOLLOW).map_err(|err| self.error(err))?;
        let actual = convert_stat(&stat);
        if !actual.same_object(&self.expected) || actual.kind != self.expected.kind {
            return Err(self.changed());
        }
        Ok(stat)
    }

    fn open(&self, access: OFlags) -> Result<OwnedFd, VfsError> {
        let mut flags = OFlags::CLOEXEC | access;
        if self.expected.kind == FileKind::Dir {
            flags |= OFlags::DIRECTORY;
        }
        if self.link.is_none() {
            #[cfg(target_os = "linux")]
            let nofollow = OFlags::NOFOLLOW;
            #[cfg(target_os = "macos")]
            let nofollow = if self.expected.kind == FileKind::Symlink {
                OFlags::SYMLINK
            } else {
                OFlags::NOFOLLOW
            };
            flags |= nofollow;
        }
        // Avoid opening a device; a FIFO that takes its place later must not wait for a writer.
        self.check_name()?;
        let (parent, name) = self.at()?;
        let fd = fs::openat(parent, name, flags, Mode::empty()).map_err(|err| self.error(err))?;
        if let Some(link) = &self.link {
            self.check_link(link)?;
        }
        self.check_target(&fs::fstat(&fd).map_err(|err| self.error(err))?)?;
        Ok(fd)
    }

    fn change(
        &self,
        deferred: Option<BorrowedFd<'_>>,
        mut change: AttributeChange,
        check: impl FnOnce() -> Result<(), VfsError>,
    ) -> Result<u32, VfsError> {
        match self.expected.kind {
            kind if kind.supports_chmod() => {}
            FileKind::Symlink if self.link.is_none() => change.mode = ModeChange::default(),
            _ => return Err(VfsError::Unsupported(self.path.display().to_string())),
        }
        let current = self.expected.permissions.ok_or_else(|| self.changed())?;
        if change.owner.uid == Some(u32::MAX) || change.owner.gid == Some(u32::MAX) {
            return Err(self.error(Errno::INVAL));
        }
        // Even a redundant chown can clear privilege bits.
        if change.owner.uid == self.expected.uid {
            change.owner.uid = None;
        }
        if change.owner.gid == self.expected.gid {
            change.owner.gid = None;
        }
        if deferred.is_none()
            && change.owner == Ownership::default()
            && change.mode.apply(current) == current
        {
            self.check_name()?;
            return Ok(current);
        }

        #[cfg(target_os = "macos")]
        if self.expected.kind.is_special() && deferred.is_none() {
            let (parent, name) = self.special_at()?;
            let dir = parent.0.as_fd();
            return self.write(
                Handle::Special(dir, &name),
                current,
                change,
                check,
                |mode| fs::chmodat(dir, &name, mode, AtFlags::SYMLINK_NOFOLLOW),
            );
        }

        let opened;
        let fd = if let Some(fd) = deferred {
            self.check_target(&fs::fstat(fd).map_err(|err| self.error(err))?)?;
            fd
        } else {
            // O_PATH also keeps a FIFO or device out of the data path even for a mode change.
            #[cfg(target_os = "linux")]
            let handle = if change.mode.mask == 0 || self.expected.kind.is_special() {
                self.open(OFlags::PATH)?
            } else {
                self.open_for_change()?
            };
            #[cfg(target_os = "macos")]
            let handle = self.open_for_change()?;
            opened = handle;
            opened.as_fd()
        };
        #[cfg(target_os = "linux")]
        if change.mode.mask != 0
            && fs::fcntl_getfl(fd)
                .map_err(|err| self.error(err))?
                .contains(OFlags::PATH)
        {
            // Establish the safe chmod route before changing ownership.
            let (dir, name) = proc_fd(fd).map_err(|err| self.error(err))?;
            return self.write(Handle::Open(fd), current, change, check, |mode| {
                fs::chmodat(dir, name.as_c_str(), mode, AtFlags::empty())
            });
        }
        self.write(Handle::Open(fd), current, change, check, |mode| {
            fs::fchmod(fd, mode)
        })
    }

    fn open_for_change(&self) -> Result<OwnedFd, VfsError> {
        let access = OFlags::NONBLOCK | OFlags::NOCTTY;
        match self.open(access | OFlags::RDONLY) {
            #[cfg(target_os = "macos")]
            Err(VfsError::PermissionDenied(..)) if self.expected.kind == FileKind::File => {
                self.open(access | OFlags::WRONLY)
            }
            #[cfg(target_os = "linux")]
            Err(VfsError::PermissionDenied(..)) => self.open(OFlags::PATH),
            result => result,
        }
    }

    fn write(
        &self,
        handle: Handle<'_>,
        current: u32,
        change: AttributeChange,
        check: impl FnOnce() -> Result<(), VfsError>,
        chmod: impl FnOnce(Mode) -> Result<(), Errno>,
    ) -> Result<u32, VfsError> {
        #[cfg(target_os = "macos")]
        if let Handle::Special(dir, name) = handle {
            self.check_target(&self.special_stat(dir, name)?)?;
        }
        check()?;
        if change.owner == Ownership::default() {
            return self.set_mode(handle, current, change, chmod);
        }
        let uid = change.owner.uid.map(fs::Uid::from_raw);
        let gid = change.owner.gid.map(fs::Gid::from_raw);
        match handle {
            #[cfg(target_os = "macos")]
            Handle::Open(fd) => fs::fchown(fd, uid, gid),
            #[cfg(target_os = "macos")]
            Handle::Special(dir, name) => {
                fs::chownat(dir, name, uid, gid, AtFlags::SYMLINK_NOFOLLOW)
            }
            #[cfg(target_os = "linux")]
            Handle::Open(fd) => fs::chownat(
                fd,
                "",
                uid,
                gid,
                AtFlags::EMPTY_PATH | AtFlags::SYMLINK_NOFOLLOW,
            ),
        }
        .map_err(|err| self.error(err))?;

        self.read_mode(handle, change.owner)
            .and_then(|mode| {
                // Only setuid and setgid can disappear as a consequence of chown.
                if mode | (current & 0o6000) != current {
                    return Err(self.changed());
                }
                self.set_mode(handle, mode, change, chmod)
            })
            .map_err(|error| VfsError::OwnershipChanged(Box::new(error)))
    }

    fn set_mode(
        &self,
        handle: Handle<'_>,
        current: u32,
        change: AttributeChange,
        chmod: impl FnOnce(Mode) -> Result<(), Errno>,
    ) -> Result<u32, VfsError> {
        let requested = change.mode.apply(current);
        if requested == current {
            return Ok(current);
        }
        #[cfg(target_os = "macos")]
        let bits = u16::try_from(requested).map_err(|_| self.error(Errno::INVAL))?;
        #[cfg(target_os = "linux")]
        let bits = requested;
        chmod(Mode::from_raw_mode(bits)).map_err(|err| self.error(err))?;
        let actual = self.read_mode(handle, change.owner)?;
        if actual != requested {
            return Err(VfsError::ModeNotSet { requested, actual });
        }
        Ok(actual)
    }

    fn read_mode(&self, handle: Handle<'_>, owner: Ownership) -> Result<u32, VfsError> {
        let stat = match handle {
            Handle::Open(fd) => fs::fstat(fd).map_err(|err| self.error(err))?,
            #[cfg(target_os = "macos")]
            Handle::Special(dir, name) => match self.special_stat(dir, name) {
                // The write succeeded. A broken path must not offer a retry on a new entry.
                Err(VfsError::NotFound(..)) => return Err(self.changed()),
                Err(VfsError::Io(err))
                    if matches!(
                        Errno::from_io_error(&err),
                        Some(Errno::NOTDIR | Errno::LOOP)
                    ) =>
                {
                    return Err(self.changed());
                }
                result => result?,
            },
        };
        if Some(stat.st_uid) != owner.uid.or(self.expected.uid)
            || Some(stat.st_gid) != owner.gid.or(self.expected.gid)
        {
            return Err(self.changed());
        }
        Ok(raw_stat(&stat).1 & 0o7777)
    }
}

// O_PATH handles cannot take fchmod, and rustix rejects AT_EMPTY_PATH for chmodat. Pin the
// process's own fd directory on procfs, refusing mounts over any part of the path below /proc.
#[cfg(target_os = "linux")]
fn proc_fd(fd: BorrowedFd<'_>) -> Result<(OwnedFd, rustix::path::DecInt), Errno> {
    use fs::ResolveFlags;

    let flags = OFlags::PATH | OFlags::DIRECTORY | OFlags::CLOEXEC | OFlags::NOFOLLOW;
    let root = fs::open("/proc", flags, Mode::empty())?;
    if fs::fstatfs(&root)?.f_type != fs::PROC_SUPER_MAGIC {
        return Err(Errno::OPNOTSUPP);
    }
    let resolve = ResolveFlags::BENEATH | ResolveFlags::NO_XDEV;
    let dir = fs::openat2(root, "self/fd", flags, Mode::empty(), resolve)?;
    let name = rustix::path::DecInt::from_fd(fd);
    let named = fs::statat(&dir, name.as_c_str(), AtFlags::empty())?;
    if !super::same_object(&named, &fs::fstat(fd)?) {
        return Err(Errno::OPNOTSUPP);
    }
    Ok((dir, name))
}

#[cfg(test)]
mod tests {
    use std::assert_matches;
    use std::fs;
    use std::io::ErrorKind;
    use std::os::unix::fs::{MetadataExt as _, PermissionsExt as _, symlink};

    use super::*;
    use crate::{Vfs as _, fixture};

    fn mode(path: &Path) -> u32 {
        fs::metadata(path).unwrap().mode() & 0o7777
    }

    fn permissions(value: u32) -> AttributeChange {
        AttributeChange {
            mode: ModeChange {
                mask: 0o7777,
                value,
            },
            owner: Ownership::default(),
        }
    }

    impl LocalFs {
        async fn chmod(
            self,
            path: &Path,
            expected: &Metadata,
            link: Option<&Metadata>,
            mode: u32,
            check: impl Fn() -> Result<(), VfsError> + Send + 'static,
        ) -> Result<u32, VfsError> {
            self.change_attributes_in(None, path, expected, link, permissions(mode), check)
                .await
        }
    }

    fn other_group(metadata: &Metadata) -> Option<u32> {
        rustix::process::getgroups()
            .unwrap()
            .into_iter()
            .chain([rustix::process::getegid()])
            .map(rustix::fs::Gid::as_raw)
            .find(|&gid| gid != u32::MAX && Some(gid) != metadata.gid)
    }

    #[tokio::test]
    async fn unchanged_ids_and_link_modes_only_verify_the_name_and_attributes() {
        let root = fixture::tree();
        for name in ["file.txt", "link-file", "dangling"] {
            let path = root.path().join(name);
            let expected = LocalFs.symlink_metadata(&path).await.unwrap();
            let change = AttributeChange {
                owner: Ownership {
                    uid: expected.uid,
                    gid: expected.gid,
                },
                mode: if expected.kind == FileKind::Symlink {
                    permissions(0).mode
                } else {
                    ModeChange::default()
                },
            };
            let started = std::cell::Cell::new(false);
            let result = LocalFs
                .change_attributes_in(None, &path, &expected, None, change, move || {
                    assert!(!started.replace(true), "attempted a write");
                    Ok(())
                })
                .await
                .unwrap();
            assert_eq!(Some(result), expected.permissions);

            let mut stale = expected.clone();
            stale.uid = Some(expected.uid.unwrap() ^ 1);
            let mut other = expected.clone();
            other.gid = Some(expected.gid.unwrap() ^ 1);
            for old in [stale, other] {
                let keep = AttributeChange::default();
                assert_matches!(
                    LocalFs
                        .change_attributes_in(None, &path, &old, None, keep, || Ok(()))
                        .await,
                    Err(VfsError::Changed(_))
                );
            }
            assert_eq!(LocalFs.symlink_metadata(&path).await.unwrap(), expected);
        }
    }

    #[tokio::test]
    async fn reserved_ids_are_rejected_before_changing_anything() {
        let root = fixture::tree();
        let path = root.path().join("file.txt");
        let expected = LocalFs.metadata(&path).await.unwrap();
        for (uid, gid) in [(Some(u32::MAX), None), (None, Some(u32::MAX))] {
            let mut change = permissions(0o600);
            change.owner = Ownership { uid, gid };
            assert_matches!(
                LocalFs
                    .change_attributes_in(None, &path, &expected, None, change, || Ok(()))
                    .await,
                Err(VfsError::Io(error)) if error.kind() == ErrorKind::InvalidInput
            );
        }
        assert_eq!(LocalFs.metadata(&path).await.unwrap(), expected);
    }

    #[tokio::test]
    async fn a_group_change_stays_with_the_open_link_even_when_dangling_or_replaced() {
        let root = fixture::tree();
        let top = root.path().to_owned();
        let parent = LocalFs.open_dir(None, &top).await.unwrap();
        let file = top.join("file.txt");
        let target = LocalFs.metadata(&file).await.unwrap();
        for name in ["link-file", "dangling"] {
            let path = top.join(name);
            let link = LocalFs.symlink_metadata_in(&parent, &path).await.unwrap();
            let Some(gid) = other_group(&link) else {
                return;
            };
            let mut change = permissions(0);
            change.owner.gid = Some(gid);
            let old = path.with_extension("old");
            let selected = path.clone();
            let started = std::cell::Cell::new(false);
            let check = move || {
                if started.replace(true) {
                    fs::rename(&selected, selected.with_extension("old")).unwrap();
                    symlink("file.txt", &selected).unwrap();
                }
                Ok(())
            };
            let result = LocalFs
                .change_attributes_in(Some(&parent), &path, &link, None, change, check)
                .await
                .unwrap();
            assert_eq!(Some(result), link.permissions);
            let actual = LocalFs.symlink_metadata(&old).await.unwrap();
            assert!(actual.same_object(&link));
            assert_eq!(actual.permissions, link.permissions);
            assert_eq!((actual.uid, actual.gid), (link.uid, Some(gid)));
            assert_eq!(LocalFs.symlink_metadata(&path).await.unwrap().gid, link.gid);
            assert_eq!(LocalFs.metadata(&file).await.unwrap(), target);
            let keep = AttributeChange::default();
            assert_matches!(
                LocalFs
                    .change_attributes_in(None, &path, &link, None, keep, || Ok(()))
                    .await,
                Err(VfsError::Changed(_))
            );
        }
    }

    #[tokio::test]
    async fn following_a_link_changes_only_the_verified_targets_group_and_mode() {
        let root = fixture::tree();
        let path = root.path().join("link-file");
        let link = LocalFs.symlink_metadata(&path).await.unwrap();
        let target = LocalFs.metadata(&path).await.unwrap();
        let Some(gid) = other_group(&target) else {
            return;
        };
        let change = AttributeChange {
            mode: ModeChange {
                mask: 0o100,
                value: 0o100,
            },
            owner: Ownership {
                uid: target.uid,
                gid: Some(gid),
            },
        };
        let result = LocalFs
            .change_attributes_in(None, &path, &target, Some(&link), change, || Ok(()))
            .await
            .unwrap();
        assert_eq!(result, 0o740);
        let actual = LocalFs.metadata(&path).await.unwrap();
        assert_eq!(actual.permissions, Some(result));
        assert_eq!((actual.uid, actual.gid), (target.uid, Some(gid)));
        assert_eq!(LocalFs.symlink_metadata(&path).await.unwrap(), link);
    }

    #[tokio::test]
    async fn only_an_explicit_link_changes_its_target_and_keeps_its_contents() {
        let root = fixture::tree();
        let path = |name: &str| root.path().join(name);
        let inner = path("dir/inner.txt");
        let original = mode(&inner);
        for (name, requested) in [("link-file", 0o600), ("link-dir", 0o1700)] {
            let selected = path(name);
            let expected = LocalFs.metadata(&selected).await.unwrap();
            let link = LocalFs.symlink_metadata(&selected).await.unwrap();
            assert_matches!(
                LocalFs
                    .chmod(&selected, &expected, None, requested, || Ok(()))
                    .await,
                Err(VfsError::Changed(_))
            );
            LocalFs
                .chmod(&selected, &expected, Some(&link), requested, || Ok(()))
                .await
                .unwrap();
            assert_eq!(mode(&selected), requested);
        }
        let selected = path("link-dir/");
        let expected = LocalFs.metadata(&selected).await.unwrap();
        assert_matches!(
            LocalFs
                .chmod(&selected, &expected, None, 0o700, || Ok(()))
                .await,
            Err(VfsError::Changed(_))
        );
        assert_eq!(mode(&inner), original);
        assert_eq!(fs::read(path("file.txt")).unwrap(), b"hello");
    }

    #[tokio::test]
    async fn a_permissions_walk_can_restore_search_permission_on_an_empty_directory() {
        let root = tempfile::tempdir().unwrap();
        let dir = root.path().to_owned();
        fs::set_permissions(&dir, fs::Permissions::from_mode(0o600)).unwrap();
        let expected = LocalFs.symlink_metadata(&dir).await.unwrap();
        let mut reader = LocalFs
            .open_chmod_dir(None, &dir, &expected, None)
            .await
            .unwrap();
        assert_eq!(reader.next_name(|| Ok(())).await.unwrap(), None);
        LocalFs
            .chmod(&dir, &expected, None, 0o700, || Ok(()))
            .await
            .unwrap();
        assert_eq!(mode(&dir), 0o700);
    }

    #[tokio::test]
    async fn a_deferred_change_rechecks_the_open_directory_and_honors_cancellation() {
        let root = fixture::tree();
        let dir = root.path().join("dir");
        let aside = root.path().join("aside");
        fs::set_permissions(&dir, fs::Permissions::from_mode(0o700)).unwrap();
        let expected = LocalFs.symlink_metadata(&dir).await.unwrap();
        let reader = LocalFs
            .open_chmod_dir(None, &dir, &expected, None)
            .await
            .unwrap();
        fs::rename(&dir, &aside).unwrap();
        fs::create_dir(&dir).unwrap();
        let replacement_mode = mode(&dir);
        assert_matches!(
            reader
                .change_attributes(&dir, &expected, permissions(0o750), || {
                    Err(VfsError::Io(ErrorKind::Interrupted.into()))
                })
                .await,
            Err(VfsError::Io(e)) if e.kind() == ErrorKind::Interrupted
        );
        assert_eq!(mode(&aside), 0o700);
        reader
            .change_attributes(&dir, &expected, permissions(0o750), || Ok(()))
            .await
            .unwrap();
        assert_eq!(mode(&aside), 0o750);
        assert_eq!(mode(&dir), replacement_mode);
        assert_matches!(
            reader
                .change_attributes(&dir, &expected, permissions(0o770), || Ok(()))
                .await,
            Err(VfsError::Changed(_))
        );
        assert_eq!(mode(&aside), 0o750);
    }

    #[tokio::test]
    async fn a_deferred_group_change_rechecks_and_updates_the_open_directory() {
        let root = fixture::tree();
        let dir = root.path().join("dir");
        let aside = root.path().join("aside");
        let expected = LocalFs.metadata(&dir).await.unwrap();
        let Some(gid) = other_group(&expected) else {
            return;
        };
        let reader = LocalFs
            .open_chmod_dir(None, &dir, &expected, None)
            .await
            .unwrap();
        fs::rename(&dir, &aside).unwrap();
        fs::create_dir(&dir).unwrap();
        let replacement = LocalFs.metadata(&dir).await.unwrap();
        let mut change = permissions(0o700);
        change.owner.gid = Some(gid);
        let mut stale = expected.clone();
        stale.gid = Some(gid);
        assert_matches!(
            reader
                .change_attributes(&dir, &stale, change, || Ok(()))
                .await,
            Err(VfsError::Changed(_))
        );
        let result = reader
            .change_attributes(&dir, &expected, change, || Ok(()))
            .await
            .unwrap();
        assert_eq!(result, 0o700);
        assert_eq!(LocalFs.metadata(&aside).await.unwrap().gid, Some(gid));
        assert_eq!(LocalFs.metadata(&dir).await.unwrap(), replacement);
    }

    #[tokio::test]
    async fn retrying_a_directory_read_never_repeats_a_name_even_after_replacement() {
        let root = tempfile::tempdir().unwrap();
        let dir = root.path().to_owned();
        for name in ["first", "second"] {
            fs::write(dir.join(name), "original").unwrap();
        }
        let expected = LocalFs.symlink_metadata(&dir).await.unwrap();
        let mut reader = LocalFs
            .open_chmod_dir(None, &dir, &expected, None)
            .await
            .unwrap();
        let skipped = reader.next_name(|| Ok(())).await.unwrap().unwrap();
        fs::remove_file(dir.join(&skipped)).unwrap();
        fs::write(dir.join(&skipped), "replacement").unwrap();
        reader.0.lock().await.entries.rewind();

        let next = reader.next_name(|| Ok(())).await.unwrap().unwrap();
        assert_ne!(next, skipped);
        assert_eq!(reader.next_name(|| Ok(())).await.unwrap(), None);

        reader.0.lock().await.entries.rewind();
        let started = std::cell::Cell::new(false);
        let result = reader
            .next_name(move || {
                if started.replace(true) {
                    Err(VfsError::Io(ErrorKind::Interrupted.into()))
                } else {
                    Ok(())
                }
            })
            .await;
        assert_matches!(result, Err(VfsError::Io(e)) if e.kind() == ErrorKind::Interrupted);
        assert_eq!(reader.next_name(|| Ok(())).await.unwrap(), None);
    }

    #[tokio::test]
    async fn a_permissions_walk_stays_in_the_directory_it_opened() {
        let root = fixture::tree();
        let path = |name: &str| root.path().join(name);
        let dir = path("dir");
        let child = path("dir/inner.txt");
        let expected = LocalFs.symlink_metadata(&dir).await.unwrap();
        let mut reader = LocalFs
            .open_chmod_dir(None, &dir, &expected, None)
            .await
            .unwrap();
        fs::rename(&dir, path("aside")).unwrap();
        fs::create_dir(path("outside")).unwrap();
        symlink("outside", &dir).unwrap();
        fs::write(&child, "replacement").unwrap();
        fs::set_permissions(&child, fs::Permissions::from_mode(0o600)).unwrap();
        fs::write(path("outside/extra"), "outside").unwrap();

        assert_eq!(
            reader.next_name(|| Ok(())).await.unwrap().unwrap(),
            "inner.txt"
        );
        assert_eq!(reader.next_name(|| Ok(())).await.unwrap(), None);
        let parent = reader.directory().await.unwrap();
        let inner = LocalFs.symlink_metadata_in(&parent, &child).await.unwrap();
        LocalFs
            .change_attributes_in(
                Some(&parent),
                &child,
                &inner,
                None,
                permissions(0o700),
                || Ok(()),
            )
            .await
            .unwrap();
        assert_eq!(mode(&path("aside/inner.txt")), 0o700);
        assert_eq!(mode(&child), 0o600);
        assert_matches!(
            LocalFs.chmod(&dir, &expected, None, 0o700, || Ok(())).await,
            Err(VfsError::Changed(_))
        );
    }

    #[tokio::test]
    async fn a_walk_refuses_replaced_children_and_follows_only_a_verified_directory_link() {
        let root = fixture::tree();
        let path = |name: &str| root.path().join(name);
        let top = root.path().to_owned();
        let parent = LocalFs.open_dir(None, &top).await.unwrap();
        let dir = path("dir");
        let expected = LocalFs.symlink_metadata_in(&parent, &dir).await.unwrap();
        assert_matches!(
            LocalFs.chmod_link_target(&parent, &dir, &expected).await,
            Err(VfsError::Changed(_))
        );
        fs::rename(&dir, path("aside")).unwrap();
        symlink("aside", &dir).unwrap();
        let link = LocalFs.symlink_metadata_in(&parent, &dir).await.unwrap();
        let mut stale = link.clone();
        stale.size = None;
        for supplied in [None, Some(&stale)] {
            assert_matches!(
                LocalFs
                    .open_chmod_dir(Some(&parent), &dir, &expected, supplied)
                    .await,
                Err(VfsError::Changed(_))
            );
            assert_matches!(
                LocalFs
                    .change_attributes_in(
                        Some(&parent),
                        &dir,
                        &expected,
                        supplied,
                        permissions(0o700),
                        || Ok(())
                    )
                    .await,
                Err(VfsError::Changed(_))
            );
        }
        let target = LocalFs
            .chmod_link_target(&parent, &dir, &link)
            .await
            .unwrap()
            .unwrap();
        assert!(target.same_object(&expected));
        let mut reader = LocalFs
            .open_chmod_dir(Some(&parent), &dir, &target, Some(&link))
            .await
            .unwrap();
        assert_eq!(
            reader.next_name(|| Ok(())).await.unwrap().unwrap(),
            "inner.txt"
        );
        LocalFs
            .change_attributes_in(
                Some(&parent),
                &dir,
                &target,
                Some(&link),
                permissions(0o1700),
                || Ok(()),
            )
            .await
            .unwrap();
        assert_eq!(mode(&path("aside")), 0o1700);
        fs::remove_file(&dir).unwrap();
        fs::create_dir(&dir).unwrap();
        assert_matches!(
            LocalFs
                .open_chmod_dir(Some(&parent), &dir, &expected, None)
                .await,
            Err(VfsError::Changed(_))
        );
    }

    #[tokio::test]
    async fn a_walk_rechecks_both_the_directory_link_and_its_target_before_opening() {
        let root = fixture::tree();
        let path = |name: &str| root.path().join(name);
        let top = root.path().to_owned();
        let parent = LocalFs.open_dir(None, &top).await.unwrap();
        let selected = path("link-dir");
        let link = LocalFs.symlink_metadata(&selected).await.unwrap();
        let target = LocalFs.metadata(&selected).await.unwrap();
        fs::rename(&selected, path("old-link")).unwrap();
        symlink("dir", &selected).unwrap();
        for base in [None, Some(&parent)] {
            assert_matches!(
                LocalFs
                    .open_chmod_dir(base, &selected, &target, Some(&link))
                    .await,
                Err(VfsError::Changed(_))
            );
        }
        fs::rename(path("old-link"), &selected).unwrap();
        fs::rename(path("dir"), path("aside")).unwrap();
        fs::create_dir(path("dir")).unwrap();
        assert_matches!(
            LocalFs
                .open_chmod_dir(Some(&parent), &selected, &target, Some(&link))
                .await,
            Err(VfsError::Changed(_))
        );
        assert_matches!(
            LocalFs
                .change_attributes_in(
                    Some(&parent),
                    &selected,
                    &target,
                    Some(&link),
                    permissions(0o1700),
                    || Ok(())
                )
                .await,
            Err(VfsError::Changed(_))
        );
    }

    #[tokio::test]
    async fn a_relative_link_chain_uses_the_open_parent_even_after_a_rename() {
        let root = fixture::tree();
        let path = |name: &str| root.path().join(name);
        let dir = path("dir");
        let child = dir.join("child");
        symlink("../link-file", &child).unwrap();
        let parent = LocalFs.open_dir(None, &dir).await.unwrap();
        let link = LocalFs.symlink_metadata_in(&parent, &child).await.unwrap();
        fs::rename(&dir, path("aside")).unwrap();
        fs::create_dir(&dir).unwrap();
        symlink("../aside/inner.txt", &child).unwrap();
        let original = mode(&child);

        let file = path("file.txt");
        let parents = LocalFs
            .chmod_parents(Some(&parent), &child, &link)
            .await
            .unwrap();
        assert_eq!(
            parents,
            [LocalFs.metadata(&path("")).await.unwrap().inode.unwrap()]
        );
        let target = LocalFs
            .chmod_link_target(&parent, &child, &link)
            .await
            .unwrap()
            .unwrap();
        assert_eq!(target, LocalFs.metadata(&file).await.unwrap());
        assert_matches!(
            LocalFs
                .change_attributes_in(
                    Some(&parent),
                    &child,
                    &target,
                    None,
                    permissions(0o600),
                    || Ok(())
                )
                .await,
            Err(VfsError::Changed(_))
        );
        LocalFs
            .change_attributes_in(
                Some(&parent),
                &child,
                &target,
                Some(&link),
                permissions(0o600),
                || Ok(()),
            )
            .await
            .unwrap();
        assert_eq!(mode(&file), 0o600);
        assert_eq!(mode(&child), original);
    }

    #[tokio::test]
    async fn only_dangling_links_and_loops_have_no_target() {
        let root = fixture::tree();
        let top = root.path().to_owned();
        let parent = LocalFs.open_dir(None, &top).await.unwrap();
        symlink("file.txt/child", top.join("through-file")).unwrap();
        symlink("loop", top.join("loop")).unwrap();
        for name in ["dangling", "through-file", "loop"] {
            let path = top.join(name);
            let link = LocalFs.symlink_metadata_in(&parent, &path).await.unwrap();
            assert_matches!(
                LocalFs.chmod_link_target(&parent, &path, &link).await,
                Ok(None)
            );
            fs::remove_file(&path).unwrap();
            assert_matches!(
                LocalFs.chmod_link_target(&parent, &path, &link).await,
                Err(VfsError::NotFound(..))
            );
        }
    }

    #[tokio::test]
    async fn a_link_replaced_during_lookup_is_an_error_even_when_its_target_is_missing() {
        let root = fixture::tree();
        let top = root.path().to_owned();
        let parent = LocalFs.open_dir(None, &top).await.unwrap();
        for name in ["link-file", "dangling"] {
            let path = top.join(name);
            let link = LocalFs.symlink_metadata_in(&parent, &path).await.unwrap();
            let entry = Entry::new(Some(&parent), &path, &link, None);
            let result = entry.link_target(|fd, name| {
                let target = rustix::fs::statat(fd, name, AtFlags::empty());
                fs::rename(&path, path.with_extension("old")).unwrap();
                symlink("file.txt", &path).unwrap();
                target
            });
            assert_matches!(result, Err(VfsError::Changed(_)));
            assert_matches!(
                entry.link_target(|_, _| panic!("followed a replacement link")),
                Err(VfsError::Changed(_))
            );
        }
    }

    #[tokio::test]
    async fn a_link_into_an_inaccessible_directory_reports_the_access_error() {
        let root = tempfile::tempdir().unwrap();
        let top = root.path().to_owned();
        let Some(locked) = fixture::LockedDir::new(&top) else {
            return;
        };
        let path = top.join("link");
        symlink(locked.path.join("child"), &path).unwrap();
        let parent = LocalFs.open_dir(None, &top).await.unwrap();
        let link = LocalFs.symlink_metadata_in(&parent, &path).await.unwrap();
        assert_matches!(
            LocalFs.chmod_link_target(&parent, &path, &link).await,
            Err(VfsError::PermissionDenied(..))
        );
    }

    #[tokio::test]
    async fn cancellation_after_opening_keeps_both_owner_and_mode() {
        let root = fixture::tree();
        for name in ["file.txt", "link-file", "dangling"] {
            let path = root.path().join(name);
            let expected = LocalFs.symlink_metadata(&path).await.unwrap();
            let mut change = permissions(0o600);
            change.owner.uid = Some(expected.uid.unwrap() ^ 1);
            let started = std::cell::Cell::new(false);
            let check = move || {
                if started.replace(true) {
                    Err(VfsError::Io(ErrorKind::Interrupted.into()))
                } else {
                    Ok(())
                }
            };
            let result = LocalFs
                .change_attributes_in(None, &path, &expected, None, change, check)
                .await;
            assert_matches!(result, Err(VfsError::Io(e)) if e.kind() == ErrorKind::Interrupted);
            assert_eq!(LocalFs.symlink_metadata(&path).await.unwrap(), expected);
        }
    }

    #[tokio::test]
    async fn a_replacement_link_is_refused_even_when_it_leads_to_the_same_file() {
        let root = fixture::tree();
        let selected = root.path().join("link-file");
        let link = LocalFs.symlink_metadata(&selected).await.unwrap();
        let expected = LocalFs.metadata(&selected).await.unwrap();
        fs::rename(&selected, root.path().join("aside")).unwrap();
        symlink("file.txt", &selected).unwrap();
        let change = LocalFs.chmod(&selected, &expected, Some(&link), 0o600, || Ok(()));
        assert_matches!(change.await, Err(VfsError::Changed(_)));
        assert_eq!(mode(&selected), 0o640);
    }

    #[tokio::test]
    async fn neither_a_retargeted_link_nor_a_replaced_target_gets_the_change() {
        let root = fixture::tree();
        let path = |name: &str| root.path().join(name);
        let selected = path("link-file");
        let link = LocalFs.symlink_metadata(&selected).await.unwrap();
        let expected = LocalFs.metadata(&selected).await.unwrap();
        let change = || LocalFs.chmod(&selected, &expected, Some(&link), 0o600, || Ok(()));
        fs::write(path("other"), "other").unwrap();
        fs::set_permissions(path("other"), fs::Permissions::from_mode(0o640)).unwrap();
        fs::rename(&selected, path("aside")).unwrap();
        symlink("other", &selected).unwrap();
        assert_matches!(change().await, Err(VfsError::Changed(_)));
        assert_eq!(mode(&selected), 0o640);
        fs::rename(path("aside"), &selected).unwrap();
        fs::rename(path("other"), path("file.txt")).unwrap();
        assert_matches!(change().await, Err(VfsError::Changed(_)));
        assert_eq!(mode(&selected), 0o640);
    }

    #[tokio::test]
    async fn changing_a_fifo_does_not_make_the_job_a_reader() {
        let root = fixture::special_files();
        let path = root.path().join("fifo");
        fs::set_permissions(&path, fs::Permissions::from_mode(0o600)).unwrap();
        let expected = LocalFs.metadata(&path).await.unwrap();
        let fifo = path.clone();
        let check = move || {
            let flags = OFlags::WRONLY | OFlags::NONBLOCK | OFlags::CLOEXEC;
            assert_matches!(
                rustix::fs::open(&fifo, flags, Mode::empty()),
                Err(Errno::NXIO)
            );
            Ok(())
        };
        LocalFs
            .chmod(&path, &expected, None, 0o640, check)
            .await
            .unwrap();
        assert_eq!(mode(&path), 0o640);
    }

    #[tokio::test]
    async fn a_link_in_a_renamed_parent_reaches_a_socket_in_a_search_only_directory() {
        let root = fixture::special_files();
        let path = |name: &str| root.path().join(name);
        fs::create_dir(path("dir")).unwrap();
        symlink("../next", path("dir/link")).unwrap();
        symlink("socket", path("next")).unwrap();
        fs::set_permissions(path("socket"), fs::Permissions::from_mode(0o600)).unwrap();
        let selected = path("dir/link");
        let parent = LocalFs.open_dir(None, &path("dir")).await.unwrap();
        let link = LocalFs
            .symlink_metadata_in(&parent, &selected)
            .await
            .unwrap();
        let expected = LocalFs.metadata(&selected).await.unwrap();
        fs::rename(path("dir"), path("moved")).unwrap();
        fs::create_dir(path("dir")).unwrap();
        symlink("../fifo", &selected).unwrap();
        let other = LocalFs.metadata(&selected).await.unwrap();
        fs::set_permissions(root.path(), fs::Permissions::from_mode(0o111)).unwrap();
        let result = LocalFs
            .change_attributes_in(
                Some(&parent),
                &selected,
                &expected,
                Some(&link),
                permissions(0o640),
                || Ok(()),
            )
            .await;
        fs::set_permissions(root.path(), fs::Permissions::from_mode(0o700)).unwrap();
        result.unwrap();
        assert_eq!(mode(&path("socket")), 0o640);
        assert_eq!(LocalFs.metadata(&selected).await.unwrap(), other);
        assert_eq!(
            LocalFs
                .symlink_metadata_in(&parent, &selected)
                .await
                .unwrap(),
            link
        );
    }

    #[tokio::test]
    async fn special_files_take_group_and_permission_changes_together() {
        let root = fixture::special_files();
        for name in ["socket", "fifo"] {
            let path = root.path().join(name);
            fs::set_permissions(&path, fs::Permissions::from_mode(0o600)).unwrap();
            let expected = LocalFs.metadata(&path).await.unwrap();
            let Some(gid) = other_group(&expected) else {
                return;
            };
            let mut change = permissions(0o640);
            change.owner.gid = Some(gid);
            LocalFs
                .change_attributes_in(None, &path, &expected, None, change, || Ok(()))
                .await
                .unwrap();
            let actual = LocalFs.metadata(&path).await.unwrap();
            assert!(actual.same_object(&expected));
            assert_eq!(actual.permissions, Some(0o640));
            assert_eq!((actual.uid, actual.gid), (expected.uid, Some(gid)));
        }
    }

    #[tokio::test]
    async fn a_symlink_replacing_a_socket_before_the_write_cannot_redirect_a_change() {
        let root = fixture::special_files();
        let path = root.path().join("socket");
        let aside = root.path().join("aside");
        let fifo = root.path().join("fifo");
        fs::set_permissions(&path, fs::Permissions::from_mode(0o600)).unwrap();
        fs::set_permissions(&fifo, fs::Permissions::from_mode(0o600)).unwrap();
        let expected = LocalFs.metadata(&path).await.unwrap();
        let selected = path.clone();
        let started = std::cell::Cell::new(false);
        let check = move || {
            if started.replace(true) {
                fs::rename(&selected, selected.with_file_name("aside")).unwrap();
                symlink("fifo", &selected).unwrap();
            }
            Ok(())
        };
        let result = LocalFs.chmod(&path, &expected, None, 0o640, check).await;
        assert_eq!(mode(&fifo), 0o600);
        #[cfg(target_os = "linux")]
        {
            assert_eq!(result.unwrap(), 0o640);
            assert_eq!(mode(&aside), 0o640);
        }
        #[cfg(target_os = "macos")]
        {
            assert_matches!(result, Err(VfsError::Changed(_)));
            assert_eq!(mode(&aside), 0o600);
        }
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn a_special_file_is_verified_before_the_last_cancellation_check() {
        let root = fixture::special_files();
        let path = root.path().join("fifo");
        fs::set_permissions(&path, fs::Permissions::from_mode(0o600)).unwrap();
        let expected = Metadata::from(&fs::metadata(&path).unwrap());
        let entry = Entry::new(None, &path, &expected, None);
        let (dir, name) = entry.special_at().unwrap();
        let write = || {
            entry.write(
                Handle::Special(dir.0.as_fd(), &name),
                0o600,
                permissions(0o640),
                || Err(VfsError::Io(ErrorKind::Interrupted.into())),
                |_| panic!("wrote after cancellation"),
            )
        };
        assert_matches!(write(), Err(VfsError::Io(e)) if e.kind() == ErrorKind::Interrupted);
        fs::set_permissions(&path, fs::Permissions::from_mode(0o400)).unwrap();
        assert_matches!(write(), Err(VfsError::Changed(_)));
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn a_special_file_and_its_link_must_still_match_after_chmod() {
        for replace in ["loop", "not-dir", "socket", "link", "remove"] {
            let root = fixture::special_files();
            let path = |name: &str| root.path().join(name);
            symlink(".", path("next")).unwrap();
            symlink("next/socket", path("link")).unwrap();
            fs::set_permissions(path("socket"), fs::Permissions::from_mode(0o600)).unwrap();
            let link = Metadata::from(&fs::symlink_metadata(path("link")).unwrap());
            let expected = Metadata::from(&fs::metadata(path("link")).unwrap());
            let entry = Entry::new(None, &path("link"), &expected, Some(&link));
            let (dir, name) = entry.special_at().unwrap();
            let handle = Handle::Special(dir.0.as_fd(), &name);
            let result = entry.set_mode(handle, 0o600, permissions(0o640), |mode| {
                rustix::fs::chmodat(dir.0.as_fd(), &name, mode, AtFlags::SYMLINK_NOFOLLOW)?;
                match replace {
                    "loop" | "not-dir" => {
                        fs::remove_file(path("next")).unwrap();
                        let target = if replace == "loop" { "next" } else { "fifo" };
                        symlink(target, path("next")).unwrap();
                    }
                    "link" => {
                        fs::rename(path("link"), path("old")).unwrap();
                        symlink("next/socket", path("link")).unwrap();
                    }
                    "socket" => {
                        fs::rename(path("socket"), path("old")).unwrap();
                        drop(std::os::unix::net::UnixListener::bind(path("socket")).unwrap());
                        fs::set_permissions(path("socket"), fs::Permissions::from_mode(0o640))
                            .unwrap();
                    }
                    _ => fs::remove_file(path("socket")).unwrap(),
                }
                Ok(())
            });
            assert_matches!(result, Err(VfsError::Changed(_)));
        }
    }

    #[tokio::test]
    async fn a_fifo_cannot_take_a_regular_files_place() {
        let root = fixture::special_files();
        let file = root.path().join("file");
        fs::write(&file, "file").unwrap();
        let expected = LocalFs.metadata(&file).await.unwrap();
        let fifo = root.path().join("fifo");
        let special = LocalFs.metadata(&fifo).await.unwrap();
        fs::rename(&fifo, &file).unwrap();
        assert_matches!(
            LocalFs
                .chmod(&file, &expected, None, 0o700, || Ok(()))
                .await,
            Err(VfsError::Changed(_))
        );
        assert_eq!(LocalFs.metadata(&file).await.unwrap(), special);
    }

    #[tokio::test]
    async fn a_directory_without_read_access_needs_a_safe_handle() {
        let root = tempfile::tempdir().unwrap();
        let Some(locked) = fixture::LockedDir::new(root.path()) else {
            return;
        };
        let expected = LocalFs.metadata(&locked.path).await.unwrap();
        LocalFs
            .chmod(&locked.path, &expected, None, 0, || Ok(()))
            .await
            .unwrap();
        let result = LocalFs
            .chmod(&locked.path, &expected, None, 0o700, || Ok(()))
            .await;
        #[cfg(target_os = "linux")]
        {
            result.unwrap();
            assert_eq!(mode(&locked.path), 0o700);
        }
        #[cfg(target_os = "macos")]
        {
            assert_matches!(result, Err(VfsError::PermissionDenied(..)));
            assert_eq!(mode(&locked.path), 0);
        }
    }

    #[cfg(target_os = "macos")]
    #[tokio::test]
    async fn a_write_only_file_keeps_its_contents_and_a_locked_file_stays_locked() {
        let root = fixture::tree();
        let file = root.path().join("file.txt");
        fs::set_permissions(&file, fs::Permissions::from_mode(0o200)).unwrap();
        let expected = LocalFs.metadata(&file).await.unwrap();
        LocalFs
            .chmod(&file, &expected, None, 0o600, || Ok(()))
            .await
            .unwrap();
        assert_eq!(fs::read(&file).unwrap(), b"hello");
        fs::set_permissions(&file, fs::Permissions::from_mode(0o000)).unwrap();
        if fs::File::open(&file).is_ok() {
            return; // Root can still open the file.
        }
        let expected = LocalFs.metadata(&file).await.unwrap();
        let result = LocalFs
            .chmod(&file, &expected, None, 0o600, || Ok(()))
            .await;
        assert_matches!(result, Err(VfsError::PermissionDenied(..)));
        assert_eq!(mode(&file), 0);
    }

    #[cfg(target_os = "linux")]
    #[tokio::test]
    async fn a_path_handle_still_changes_the_opened_file_after_replacement() {
        let root = fixture::tree();
        let top = root.path().to_owned();
        let path = top.join("file.txt");
        let old = top.join("aside");
        let selected = top.join("link-file");
        let parent = LocalFs.open_dir(None, &top).await.unwrap();
        let link = LocalFs
            .symlink_metadata_in(&parent, &selected)
            .await
            .unwrap();
        let expected = LocalFs.metadata(&path).await.unwrap();
        let entry = Entry::new(Some(&parent), &selected, &expected, Some(&link));
        let fd = entry.open(OFlags::PATH).unwrap();
        fs::rename(&path, &old).unwrap();
        fs::write(&path, "other").unwrap();
        let before = mode(&path);
        assert_matches!(entry.open(OFlags::PATH), Err(VfsError::Changed(_)));
        let (dir, name) = proc_fd(fd.as_fd()).unwrap();
        rustix::fs::chmodat(
            dir,
            name.as_c_str(),
            Mode::RWXU,
            rustix::fs::AtFlags::empty(),
        )
        .unwrap();
        assert_eq!(mode(&old), 0o700);
        assert_eq!(mode(&path), before);
    }

    #[test]
    fn after_chown_only_explicitly_requested_privilege_bits_are_restored() {
        let root = fixture::tree();
        let path = root.path().join("file.txt");
        let file = fs::File::open(&path).unwrap();
        let metadata = Metadata::from(&file.metadata().unwrap());
        let entry = Entry::new(None, &path, &metadata, None);
        for (mask, expected) in [(0o777, Mode::RWXU), (0o4777, Mode::RWXU | Mode::SUID)] {
            let change = AttributeChange {
                mode: ModeChange {
                    mask,
                    value: 0o4700,
                },
                owner: Ownership {
                    uid: None,
                    gid: Some(rustix::process::getegid().as_raw()),
                },
            };
            // Simulate the system clearing both bits even on a file system that keeps them.
            let result = entry.write(
                Handle::Open(file.as_fd()),
                0o6640,
                change,
                || Ok(()),
                |requested| {
                    assert_eq!(requested, expected);
                    Err(Errno::PERM)
                },
            );
            assert_matches!(
                result,
                Err(VfsError::OwnershipChanged(error))
                    if matches!(*error, VfsError::PermissionDenied(..))
            );
        }
    }

    #[test]
    fn unexpected_ids_or_ordinary_bits_after_chown_stop_before_chmod() {
        let root = fixture::tree();
        let path = root.path().join("file.txt");
        let file = fs::File::open(&path).unwrap();
        let metadata = Metadata::from(&file.metadata().unwrap());
        let mut change = permissions(0o700);
        change.owner.gid = Some(rustix::process::getegid().as_raw());
        let mut stale = metadata.clone();
        stale.uid = Some(metadata.uid.unwrap() ^ 1);
        for (expected, before) in [(&stale, 0o640), (&metadata, 0o600)] {
            let entry = Entry::new(None, &path, expected, None);
            let result = entry.write(
                Handle::Open(file.as_fd()),
                before,
                change,
                || Ok(()),
                |_| panic!("overwrote a concurrent change"),
            );
            assert_matches!(
                result,
                Err(VfsError::OwnershipChanged(error)) if matches!(*error, VfsError::Changed(_))
            );
        }
        assert_eq!(mode(&path), 0o640);
    }

    #[test]
    fn a_silently_dropped_bit_reports_both_modes() {
        let root = fixture::tree();
        let path = root.path().join("file.txt");
        let file = fs::File::open(&path).unwrap();
        let metadata = Metadata::from(&file.metadata().unwrap());
        let entry = Entry::new(None, &path, &metadata, None);
        assert_matches!(
            entry.set_mode(
                Handle::Open(file.as_fd()),
                0o640,
                permissions(0o2640),
                |_| Ok(())
            ),
            Err(VfsError::ModeNotSet {
                requested: 0o2640,
                actual: 0o640
            })
        );
    }
}
