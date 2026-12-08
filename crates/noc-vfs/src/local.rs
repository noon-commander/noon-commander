use std::ffi::OsStr;
use std::fs;
use std::io;
use std::os::fd::OwnedFd;
use std::os::unix::ffi::{OsStrExt as _, OsStringExt};
use std::os::unix::fs::{FileTypeExt, MetadataExt, PermissionsExt};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::SystemTime;

use rustix::fs::{AtFlags, CWD, Mode, OFlags, RenameFlags};
use rustix::io::Errno;
use tokio::io::{AsyncReadExt as _, AsyncSeekExt as _, AsyncWriteExt as _};

use crate::volumes::space_of;
use crate::{DirEntry, FileKind, FileReader, FileWriter, Metadata, Space, Vfs, VfsError};

/// Bytes each read of a local file asks for.
const CHUNK: usize = 256 * 1024;

/// The local file system.
///
/// Relative paths are relative to the current directory; the empty path is the current
/// directory, like the empty [`RemotePath`](crate::RemotePath) is the remote home directory.
#[derive(Debug, Clone, Copy, Default)]
pub struct LocalFs;

/// A local directory open to remove what is in it, which stays the one opened whatever takes
/// its path.
#[derive(Debug)]
pub struct LocalDir(Arc<OwnedFd>);

/// A local file open for reading.
#[derive(Debug)]
pub struct LocalReader {
    file: tokio::fs::File,
    path: PathBuf,
    /// Bytes of its range still to give.
    left: u64,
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
}

/// A local file open for writing.
#[derive(Debug)]
pub struct LocalWriter {
    file: tokio::fs::File,
    path: PathBuf,
    written: u64,
}

impl FileWriter for LocalWriter {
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

    fn settle(&mut self) -> impl Future<Output = Result<bool, VfsError>> + Send {
        std::future::ready(Ok(false))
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
        tokio::task::spawn_blocking(move || read_dir(&path))
            .await
            .map_err(VfsError::task_failed)?
    }

    async fn metadata(&self, path: &PathBuf) -> Result<Metadata, VfsError> {
        let metadata = tokio::fs::metadata(os_path(path))
            .await
            .map_err(|err| VfsError::local(err, path))?;
        Ok(convert(&metadata))
    }

    async fn symlink_metadata(&self, path: &PathBuf) -> Result<Metadata, VfsError> {
        let metadata = tokio::fs::symlink_metadata(os_path(path))
            .await
            .map_err(|err| VfsError::local(err, path))?;
        Ok(convert(&metadata))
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
        tokio::task::spawn_blocking(move || {
            let flags = OFlags::RDONLY | OFlags::DIRECTORY | OFlags::NOFOLLOW | OFlags::CLOEXEC;
            match parent {
                Some(dir) => rustix::fs::openat(&dir, name_of(&target)?, flags, Mode::empty()),
                None => rustix::fs::openat(CWD, os_path(&target), flags, Mode::empty()),
            }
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

    async fn set_permissions(&self, path: &PathBuf, mode: u32) -> Result<(), VfsError> {
        let permissions = fs::Permissions::from_mode(mode & 0o7777);
        tokio::fs::set_permissions(os_path(path), permissions)
            .await
            .map_err(|err| VfsError::local(err, path))
    }

    async fn open_file_range(
        &self,
        path: &PathBuf,
        offset: u64,
        length: u64,
    ) -> Result<LocalReader, VfsError> {
        let mut file = tokio::fs::File::open(path)
            .await
            .map_err(|err| VfsError::local(err, path))?;
        if offset > 0 {
            file.seek(io::SeekFrom::Start(offset))
                .await
                .map_err(|err| VfsError::local(err, path))?;
        }
        Ok(LocalReader {
            file,
            path: path.clone(),
            left: length,
        })
    }

    async fn create_file(&self, path: &PathBuf, replace: bool) -> Result<LocalWriter, VfsError> {
        let mut options = tokio::fs::OpenOptions::new();
        options.write(true);
        if replace {
            options.create(true).truncate(true);
        } else {
            options.create_new(true);
        }
        let file = options
            .open(path)
            .await
            .map_err(|err| VfsError::local(err, path))?;
        Ok(LocalWriter {
            file,
            path: path.clone(),
            written: 0,
        })
    }

    async fn set_modified(&self, path: &PathBuf, time: SystemTime) -> Result<(), VfsError> {
        let target = path.clone();
        tokio::task::spawn_blocking(move || {
            let times = fs::FileTimes::new()
                .set_accessed(SystemTime::now())
                .set_modified(time);
            // By path: opening a FIFO to set its times would wait for a writer.
            fs::set_times(os_path(&target), times)
        })
        .await
        .map_err(VfsError::task_failed)?
        .map_err(|err| VfsError::local(err, path))
    }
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

fn read_dir(path: &Path) -> Result<Vec<DirEntry>, VfsError> {
    let error = |err| VfsError::local(err, path);
    let mut entries = Vec::new();
    for entry in fs::read_dir(os_path(path)).map_err(error)? {
        let entry = entry.map_err(error)?;
        // `DirEntry::metadata` does not follow symlinks.
        let metadata = match entry.metadata() {
            Ok(metadata) => convert(&metadata),
            // Removed after the directory was read.
            Err(err) if err.kind() == io::ErrorKind::NotFound => continue,
            Err(_) => Metadata::of_kind(entry.file_type().map_or(FileKind::Unknown, kind_of)),
        };
        let (target_kind, link_target) = if metadata.kind == FileKind::Symlink {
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

fn convert(metadata: &fs::Metadata) -> Metadata {
    Metadata {
        kind: kind_of(metadata.file_type()),
        size: Some(metadata.len()),
        permissions: Some(metadata.mode() & 0o7777),
        modified: metadata.modified().ok(),
        uid: Some(metadata.uid()),
        gid: Some(metadata.gid()),
        inode: Some((metadata.dev(), metadata.ino())),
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
        let file = dir.path().join("file");
        for time in [
            UNIX_EPOCH + std::time::Duration::new(1_600_000_000, 123_456_789),
            UNIX_EPOCH - std::time::Duration::from_millis(1_500),
        ] {
            LocalFs.set_modified(&file, time).await.unwrap();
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
