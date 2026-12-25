use std::collections::HashSet;
use std::ffi::OsString;
use std::os::fd::{AsFd as _, BorrowedFd, OwnedFd};
use std::os::unix::ffi::OsStringExt as _;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use rustix::fs::{self, AtFlags, CWD, Mode, OFlags};
use rustix::io::Errno;
use tokio::sync::Mutex;

use super::{LocalDir, LocalFs, convert_stat, name_of, os_path, raw_stat};
use crate::{FileKind, Metadata, VfsError};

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
    /// Returns [`VfsError::Changed`] for a different object or mode, or the error inspecting,
    /// changing or checking the directory.
    pub async fn chmod(
        &self,
        path: &Path,
        expected: &Metadata,
        mode: u32,
        check: impl FnOnce() -> Result<(), VfsError> + Send + 'static,
    ) -> Result<(), VfsError> {
        let entry = Entry::new(None, path, expected, None);
        let stream = Arc::clone(&self.0).lock_owned().await;
        tokio::task::spawn_blocking(move || {
            let fd = stream.entries.fd().map_err(|err| entry.error(err))?;
            entry.check_target(&fs::fstat(fd).map_err(|err| entry.error(err))?)?;
            entry.set_open_mode(fd, mode & 0o7777, check)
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

impl LocalFs {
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

    /// Open a directory for a permissions walk, checking the same name and mode as [`Self::chmod`].
    /// With `parent`, use only the last component of `path` in that directory.
    ///
    /// # Errors
    /// Returns [`VfsError::Changed`] for a replacement or a changed mode, or the error inspecting
    /// or opening the directory.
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

    /// Set the permission bits of the selected file or directory through a checked handle.
    /// Follow a symlink only when `link` describes it and `expected` describes its target.
    /// Call `check` when the worker starts and immediately before changing permissions.
    ///
    /// # Errors
    /// Returns [`VfsError::Changed`] for a replacement or a change of permissions,
    /// [`VfsError::ModeNotSet`] if the system dropped bits, or the error inspecting, opening
    /// or changing the entry. A failure of `check` stops the change.
    pub async fn chmod(
        self,
        path: &Path,
        expected: &Metadata,
        link: Option<&Metadata>,
        mode: u32,
        check: impl Fn() -> Result<(), VfsError> + Send + 'static,
    ) -> Result<(), VfsError> {
        self.chmod_in(None, path, expected, link, mode, check).await
    }

    /// Like [`Self::chmod`], using only the final name in `parent` when given.
    ///
    /// # Errors
    /// Returns the same errors as [`Self::chmod`].
    pub async fn chmod_in(
        self,
        parent: Option<&LocalDir>,
        path: &Path,
        expected: &Metadata,
        link: Option<&Metadata>,
        mode: u32,
        check: impl Fn() -> Result<(), VfsError> + Send + 'static,
    ) -> Result<(), VfsError> {
        let entry = Entry::new(parent, path, expected, link);
        tokio::task::spawn_blocking(move || {
            check()?;
            set_mode(&entry, mode & 0o7777, check)
        })
        .await
        .map_err(VfsError::task_failed)?
    }
}

struct Entry {
    parent: Option<LocalDir>,
    path: PathBuf,
    expected: Metadata,
    link: Option<Metadata>,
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
        let path = if expected.kind == FileKind::Dir {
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

    fn open(&self, access: OFlags) -> Result<OwnedFd, VfsError> {
        let mut flags = OFlags::CLOEXEC | access;
        if self.expected.kind == FileKind::Dir {
            flags |= OFlags::DIRECTORY;
        }
        if self.link.is_none() {
            flags |= OFlags::NOFOLLOW;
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

    fn set_open_mode(
        &self,
        fd: BorrowedFd<'_>,
        requested: u32,
        check: impl FnOnce() -> Result<(), VfsError>,
    ) -> Result<(), VfsError> {
        #[cfg(target_os = "macos")]
        let bits = u16::try_from(requested).map_err(|_| self.error(Errno::INVAL))?;
        #[cfg(target_os = "linux")]
        let bits = requested;
        check()?;
        fs::fchmod(fd, Mode::from_raw_mode(bits)).map_err(|err| self.error(err))?;
        check_mode(fd, requested)
    }
}

fn set_mode(
    entry: &Entry,
    requested: u32,
    check: impl FnOnce() -> Result<(), VfsError>,
) -> Result<(), VfsError> {
    if !matches!(entry.expected.kind, FileKind::File | FileKind::Dir) {
        return Err(VfsError::Unsupported(entry.path.display().to_string()));
    }
    if entry.expected.permissions == Some(requested) {
        return entry.check_name();
    }
    let access = OFlags::NONBLOCK | OFlags::NOCTTY;
    let opened = entry.open(access | OFlags::RDONLY);
    #[cfg(target_os = "macos")]
    let opened = match opened {
        Err(VfsError::PermissionDenied(..)) if entry.expected.kind == FileKind::File => {
            entry.open(access | OFlags::WRONLY)
        }
        result => result,
    };
    #[cfg(target_os = "linux")]
    if matches!(opened, Err(VfsError::PermissionDenied(..))) {
        let error = |err| entry.error(err);
        let mode = Mode::from_raw_mode(requested);
        let fd = entry.open(OFlags::PATH)?;
        let (dir, name) = proc_fd(&fd).map_err(error)?;
        check()?;
        fs::chmodat(dir, name.as_c_str(), mode, fs::AtFlags::empty()).map_err(error)?;
        return check_mode(fd.as_fd(), requested);
    }
    let fd = opened?;
    entry.set_open_mode(fd.as_fd(), requested, check)
}

// O_PATH handles cannot take fchmod, and rustix rejects AT_EMPTY_PATH for chmodat. Pin the
// process's own fd directory on procfs, refusing mounts over any part of the path below /proc.
#[cfg(target_os = "linux")]
fn proc_fd(fd: &OwnedFd) -> Result<(OwnedFd, rustix::path::DecInt), Errno> {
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

fn check_mode(fd: BorrowedFd<'_>, requested: u32) -> Result<(), VfsError> {
    let stat = fs::fstat(fd).map_err(|err| VfsError::Io(err.into()))?;
    let actual = raw_stat(&stat).1 & 0o7777;
    if actual != requested {
        return Err(VfsError::ModeNotSet { requested, actual });
    }
    Ok(())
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
                .chmod(&dir, &expected, 0o750, || Err(VfsError::Io(ErrorKind::Interrupted.into())))
                .await,
            Err(VfsError::Io(e)) if e.kind() == ErrorKind::Interrupted
        );
        assert_eq!(mode(&aside), 0o700);
        reader
            .chmod(&dir, &expected, 0o750, || Ok(()))
            .await
            .unwrap();
        assert_eq!(mode(&aside), 0o750);
        assert_eq!(mode(&dir), replacement_mode);
        assert_matches!(
            reader.chmod(&dir, &expected, 0o770, || Ok(())).await,
            Err(VfsError::Changed(_))
        );
        assert_eq!(mode(&aside), 0o750);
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
            .chmod_in(Some(&parent), &child, &inner, None, 0o700, || Ok(()))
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
                    .chmod_in(Some(&parent), &dir, &expected, supplied, 0o700, || Ok(()))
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
            .chmod_in(Some(&parent), &dir, &target, Some(&link), 0o1700, || Ok(()))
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
                .chmod_in(
                    Some(&parent),
                    &selected,
                    &target,
                    Some(&link),
                    0o1700,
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
        let target = LocalFs
            .chmod_link_target(&parent, &child, &link)
            .await
            .unwrap()
            .unwrap();
        assert_eq!(target, LocalFs.metadata(&file).await.unwrap());
        assert_matches!(
            LocalFs
                .chmod_in(Some(&parent), &child, &target, None, 0o600, || Ok(()))
                .await,
            Err(VfsError::Changed(_))
        );
        LocalFs
            .chmod_in(
                Some(&parent),
                &child,
                &target,
                Some(&link),
                0o600,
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
    async fn cancellation_after_opening_keeps_the_mode() {
        let root = fixture::tree();
        let path = root.path().join("file.txt");
        let expected = LocalFs.metadata(&path).await.unwrap();
        let started = std::cell::Cell::new(false);
        let check = move || {
            if started.replace(true) {
                Err(VfsError::Io(ErrorKind::Interrupted.into()))
            } else {
                Ok(())
            }
        };
        let result = LocalFs.chmod(&path, &expected, None, 0o600, check).await;
        assert_matches!(result, Err(VfsError::Io(e)) if e.kind() == ErrorKind::Interrupted);
        assert_eq!(mode(&path), 0o640);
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
    async fn special_files_are_refused_even_when_they_take_a_regular_files_name() {
        let root = fixture::special_files();
        let file = root.path().join("file");
        fs::write(&file, "file").unwrap();
        let expected = LocalFs.metadata(&file).await.unwrap();
        let fifo = root.path().join("fifo");
        let special = LocalFs.metadata(&fifo).await.unwrap();
        assert_matches!(
            LocalFs.chmod(&fifo, &special, None, 0o700, || Ok(())).await,
            Err(VfsError::Unsupported(_))
        );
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
        let (dir, name) = proc_fd(&fd).unwrap();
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
    fn a_silently_dropped_bit_reports_both_modes() {
        let root = fixture::tree();
        let file = fs::File::open(root.path().join("file.txt")).unwrap();
        assert_matches!(
            check_mode(file.as_fd(), 0o2640),
            Err(VfsError::ModeNotSet {
                requested: 0o2640,
                actual: 0o640
            })
        );
    }
}
