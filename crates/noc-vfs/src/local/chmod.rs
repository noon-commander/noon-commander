use std::os::fd::OwnedFd;
use std::path::Path;

use rustix::fs::{self, Mode, OFlags};
use rustix::io::Errno;

use super::{LocalFs, convert_stat, os_path, raw_stat};
use crate::{FileKind, Metadata, VfsError};

impl LocalFs {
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
        let (path, expected, link) = (path.to_owned(), expected.clone(), link.cloned());
        tokio::task::spawn_blocking(move || {
            check()?;
            set_mode(
                os_path(&path),
                &expected,
                link.as_ref(),
                mode & 0o7777,
                check,
            )
        })
        .await
        .map_err(VfsError::task_failed)?
    }
}

fn set_mode(
    path: &Path,
    expected: &Metadata,
    link: Option<&Metadata>,
    requested: u32,
    check: impl FnOnce() -> Result<(), VfsError>,
) -> Result<(), VfsError> {
    let mut flags = OFlags::CLOEXEC;
    match expected.kind {
        FileKind::File => {}
        FileKind::Dir => flags |= OFlags::DIRECTORY,
        _ => return Err(VfsError::Unsupported(path.display().to_string())),
    }
    if link.is_none() {
        flags |= OFlags::NOFOLLOW;
    }
    // A trailing slash would make the last symlink an intermediate component even with NOFOLLOW.
    let path = if expected.kind == FileKind::Dir {
        path.components().as_path()
    } else {
        path
    };
    let error = |err: Errno| VfsError::local(err.into(), path);
    let changed = || VfsError::Changed(path.display().to_string());
    let check_link = || {
        if let Some(link) = link
            && (link.kind != FileKind::Symlink
                || convert_stat(&fs::lstat(path).map_err(error)?) != *link)
        {
            return Err(changed());
        }
        Ok(())
    };
    let check_target = |stat: &fs::Stat| {
        let actual = convert_stat(stat);
        if !actual.same_object(expected)
            || actual.kind != expected.kind
            || actual.permissions != expected.permissions
        {
            return Err(changed());
        }
        Ok(())
    };
    let check_name = || {
        check_link()?;
        let named = if link.is_some() {
            fs::stat(path)
        } else {
            fs::lstat(path)
        };
        check_target(&named.map_err(error)?)
    };
    if expected.permissions == Some(requested) {
        return check_name();
    }

    let open = |access| {
        // Avoid opening a device; a FIFO that takes its place later must not wait for a writer.
        check_name()?;
        let fd = fs::open(path, flags | access, Mode::empty()).map_err(error)?;
        check_link()?;
        check_target(&fs::fstat(&fd).map_err(error)?)?;
        Ok(fd)
    };
    let access = OFlags::NONBLOCK | OFlags::NOCTTY;
    let opened = open(access | OFlags::RDONLY);
    #[cfg(target_os = "macos")]
    let opened = match opened {
        Err(VfsError::PermissionDenied(..)) if expected.kind == FileKind::File => {
            open(access | OFlags::WRONLY)
        }
        result => result,
    };
    #[cfg(target_os = "macos")]
    let mode = Mode::from_raw_mode(u16::try_from(requested).map_err(|_| error(Errno::INVAL))?);
    #[cfg(target_os = "linux")]
    let mode = Mode::from_raw_mode(requested);
    #[cfg(target_os = "linux")]
    if matches!(opened, Err(VfsError::PermissionDenied(..))) {
        let fd = open(OFlags::PATH)?;
        let (dir, name) = proc_fd(&fd).map_err(error)?;
        check()?;
        fs::chmodat(dir, name.as_c_str(), mode, fs::AtFlags::empty()).map_err(error)?;
        return check_mode(&fd, requested);
    }
    let fd = opened?;
    check()?;
    fs::fchmod(&fd, mode).map_err(error)?;
    check_mode(&fd, requested)
}

// O_PATH handles cannot take fchmod, and rustix rejects AT_EMPTY_PATH for chmodat. Pin the
// process's own fd directory on procfs, refusing mounts over any part of the path below /proc.
#[cfg(target_os = "linux")]
fn proc_fd(fd: &OwnedFd) -> Result<(OwnedFd, rustix::path::DecInt), Errno> {
    use fs::{AtFlags, ResolveFlags};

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

fn check_mode(fd: &OwnedFd, requested: u32) -> Result<(), VfsError> {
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
    #[test]
    fn a_path_handle_still_changes_the_opened_file_after_replacement() {
        let root = fixture::tree();
        let path = root.path().join("file.txt");
        let old = root.path().join("aside");
        let fd = rustix::fs::open(&path, OFlags::PATH | OFlags::NOFOLLOW, Mode::empty()).unwrap();
        fs::rename(&path, &old).unwrap();
        fs::write(&path, "other").unwrap();
        let before = mode(&path);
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
            check_mode(&file.into(), 0o2640),
            Err(VfsError::ModeNotSet {
                requested: 0o2640,
                actual: 0o640
            })
        );
    }
}
