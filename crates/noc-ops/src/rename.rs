//! Renaming one entry in its directory.

use noc_vfs::{FileKind, Vfs, VfsError};

use crate::spelling::spelled_otherwise;

/// Why [`rename`] left everything as it was.
#[derive(Debug, thiserror::Error)]
pub enum RenameError {
    /// Another entry, of this kind, has the new name.
    #[error("the name is taken")]
    Exists(FileKind),
    #[error(transparent)]
    Vfs(#[from] VfsError),
}

/// Renames `from` to `to`, a new name in the same directory. A name that another entry has is
/// [`RenameError::Exists`] unless `replace`, and a directory is never replaced. A name that
/// differs only in case or Unicode normalization, on a file system that does not tell them
/// apart, is the entry itself, which takes the new spelling; but where it leads to another
/// entry, that one has the name.
///
/// # Errors
///
/// [`RenameError::Exists`] if another entry has the name and is a directory or `replace` is
/// not set, or took the name since it was free. [`RenameError::Vfs`] if `vfs` fails to tell
/// of `from` or `to`, to list their directory, to remove the entry replaced, or to rename;
/// `from` that is not there is [`VfsError::NotFound`].
pub async fn rename<V: Vfs>(
    vfs: &V,
    from: &V::Path,
    to: &V::Path,
    replace: bool,
) -> Result<(), RenameError> {
    let source = vfs.symlink_metadata(from).await?;
    let (taken, respelled) = match vfs.symlink_metadata(to).await {
        Err(VfsError::NotFound(..)) => (None, false),
        Ok(existing) if spelled_otherwise(vfs, (from, &source), (to, &existing)).await? => {
            (None, true)
        }
        Ok(existing) => (Some(existing.kind), false),
        Err(error) => return Err(error.into()),
    };
    match taken {
        Some(kind) if !replace || kind == FileKind::Dir => return Err(RenameError::Exists(kind)),
        // No rename puts a directory in a file's place.
        Some(_) if source.kind == FileKind::Dir => vfs.remove_file(to).await?,
        Some(_) | None => {}
    }
    // Spelled otherwise, the name is the entry's own.
    match vfs.rename(from, to, taken.is_some() || respelled).await {
        // Without posix-rename the target goes first.
        Err(VfsError::AlreadyExists(..)) if taken.is_some() => {
            vfs.remove_file(to).await?;
            vfs.rename(from, to, false).await?;
        }
        // Taken since it was looked at.
        Err(error @ VfsError::AlreadyExists(..)) if !respelled => {
            return Err(match vfs.symlink_metadata(to).await {
                Ok(existing) => RenameError::Exists(existing.kind),
                Err(_) => error.into(),
            });
        }
        result => result?,
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use std::assert_matches;
    use std::fs;
    use std::path::{Path, PathBuf};
    use std::time::SystemTime;

    use noc_vfs::{DirEntry, LocalFs, LocalReader, LocalWriter, Metadata, RemotePath, Space};

    use super::*;
    use crate::testing;

    /// The local file system, where another file takes the name a rename goes to just before
    /// it, if the rename replaces nothing.
    struct Racing;

    impl Vfs for Racing {
        type Path = PathBuf;
        type Reader = LocalReader;
        type Writer = LocalWriter;

        async fn list_dir(&self, path: &PathBuf) -> Result<Vec<DirEntry>, VfsError> {
            LocalFs.list_dir(path).await
        }
        async fn metadata(&self, path: &PathBuf) -> Result<Metadata, VfsError> {
            LocalFs.metadata(path).await
        }
        async fn symlink_metadata(&self, path: &PathBuf) -> Result<Metadata, VfsError> {
            LocalFs.symlink_metadata(path).await
        }
        async fn space(&self, path: &PathBuf) -> Result<Option<Space>, VfsError> {
            LocalFs.space(path).await
        }
        async fn canonicalize(&self, path: &PathBuf) -> Result<PathBuf, VfsError> {
            LocalFs.canonicalize(path).await
        }
        async fn create_dir(&self, path: &PathBuf) -> Result<(), VfsError> {
            LocalFs.create_dir(path).await
        }
        async fn remove_file(&self, path: &PathBuf) -> Result<(), VfsError> {
            LocalFs.remove_file(path).await
        }
        async fn remove_dir(&self, path: &PathBuf) -> Result<(), VfsError> {
            LocalFs.remove_dir(path).await
        }
        async fn rename(
            &self,
            from: &PathBuf,
            to: &PathBuf,
            replace: bool,
        ) -> Result<(), VfsError> {
            if !replace {
                fs::write(to, "other").unwrap();
            }
            LocalFs.rename(from, to, replace).await
        }
        async fn read_link(&self, path: &PathBuf) -> Result<Vec<u8>, VfsError> {
            LocalFs.read_link(path).await
        }
        async fn create_symlink(&self, target: &[u8], path: &PathBuf) -> Result<(), VfsError> {
            LocalFs.create_symlink(target, path).await
        }
        async fn set_permissions(&self, path: &PathBuf, mode: u32) -> Result<(), VfsError> {
            LocalFs.set_permissions(path, mode).await
        }
        async fn set_modified(&self, path: &PathBuf, time: SystemTime) -> Result<(), VfsError> {
            LocalFs.set_modified(path, time).await
        }
        async fn open_file_range(
            &self,
            path: &PathBuf,
            offset: u64,
            length: u64,
        ) -> Result<LocalReader, VfsError> {
            LocalFs.open_file_range(path, offset, length).await
        }
        async fn create_file(
            &self,
            path: &PathBuf,
            replace: bool,
        ) -> Result<LocalWriter, VfsError> {
            LocalFs.create_file(path, replace).await
        }
    }

    fn names(dir: &Path) -> Vec<String> {
        let mut names: Vec<String> = fs::read_dir(dir)
            .unwrap()
            .map(|entry| entry.unwrap().file_name().to_string_lossy().into_owned())
            .collect();
        names.sort();
        names
    }

    #[tokio::test]
    async fn renames_to_a_free_name() {
        let root = tempfile::tempdir().unwrap();
        let dir = root.path();
        fs::write(dir.join("a.txt"), "a").unwrap();
        fs::create_dir(dir.join("d")).unwrap();
        rename(&LocalFs, &dir.join("a.txt"), &dir.join("b.txt"), false)
            .await
            .unwrap();
        rename(&LocalFs, &dir.join("d"), &dir.join("e"), false)
            .await
            .unwrap();
        assert_eq!(names(dir), ["b.txt", "e"]);
        assert_eq!(fs::read_to_string(dir.join("b.txt")).unwrap(), "a");
    }

    #[tokio::test]
    async fn a_taken_name_needs_replace_and_a_directory_stays() {
        let root = tempfile::tempdir().unwrap();
        let dir = root.path();
        fs::write(dir.join("a"), "a").unwrap();
        fs::write(dir.join("b"), "b").unwrap();
        fs::create_dir(dir.join("d")).unwrap();
        let taken = rename(&LocalFs, &dir.join("a"), &dir.join("b"), false).await;
        assert_matches!(taken, Err(RenameError::Exists(FileKind::File)));
        let taken = rename(&LocalFs, &dir.join("a"), &dir.join("d"), true).await;
        assert_matches!(taken, Err(RenameError::Exists(FileKind::Dir)));
        assert_eq!(names(dir), ["a", "b", "d"]);

        rename(&LocalFs, &dir.join("a"), &dir.join("b"), true)
            .await
            .unwrap();
        assert_eq!(names(dir), ["b", "d"]);
        assert_eq!(fs::read_to_string(dir.join("b")).unwrap(), "a");

        // A directory takes the place of a file too.
        rename(&LocalFs, &dir.join("d"), &dir.join("b"), true)
            .await
            .unwrap();
        assert_eq!(names(dir), ["b"]);
        assert!(dir.join("b").is_dir());
    }

    #[tokio::test]
    async fn a_name_taken_since_it_was_free_is_taken() {
        let root = tempfile::tempdir().unwrap();
        let dir = root.path();
        fs::write(dir.join("a"), "a").unwrap();
        let taken = rename(&Racing, &dir.join("a"), &dir.join("b"), false).await;
        assert_matches!(taken, Err(RenameError::Exists(FileKind::File)));
        assert_eq!(fs::read_to_string(dir.join("a")).unwrap(), "a");
        assert_eq!(fs::read_to_string(dir.join("b")).unwrap(), "other");
    }

    #[tokio::test]
    async fn a_new_case_renames_the_entry_itself() {
        let root = tempfile::tempdir().unwrap();
        let dir = root.path();
        fs::write(dir.join("name"), "x").unwrap();
        if dir.join("NAME").exists() {
            // The file system ignores case: `NAME` is `name`.
            rename(&LocalFs, &dir.join("name"), &dir.join("Name"), false)
                .await
                .unwrap();
            assert_eq!(names(dir), ["Name"]);
            // And `OTHER` is `other`, which keeps it.
            fs::write(dir.join("other"), "y").unwrap();
            let taken = rename(&LocalFs, &dir.join("Name"), &dir.join("OTHER"), false).await;
            assert_matches!(taken, Err(RenameError::Exists(FileKind::File)));
            assert_eq!(names(dir), ["Name", "other"]);
            assert_eq!(fs::read_to_string(dir.join("other")).unwrap(), "y");
        } else {
            // It tells them apart: `Name` is another file.
            fs::write(dir.join("Name"), "y").unwrap();
            let taken = rename(&LocalFs, &dir.join("name"), &dir.join("Name"), false).await;
            assert_matches!(taken, Err(RenameError::Exists(FileKind::File)));
        }
    }

    #[tokio::test]
    async fn renames_over_sftp() {
        let root = tempfile::tempdir().unwrap();
        let Some((_server, sftp)) = testing::sftp_server(root.path()).await else {
            return;
        };
        fs::write(root.path().join("a"), "a").unwrap();
        fs::write(root.path().join("b"), "b").unwrap();
        let (a, b, c) = (
            RemotePath::from("a"),
            RemotePath::from("b"),
            RemotePath::from("c"),
        );
        let taken = rename(&sftp, &a, &b, false).await;
        assert_matches!(taken, Err(RenameError::Exists(FileKind::File)));
        rename(&sftp, &a, &c, false).await.unwrap();
        rename(&sftp, &c, &b, true).await.unwrap();
        assert_eq!(names(root.path()), ["b"]);
        assert_eq!(fs::read_to_string(root.path().join("b")).unwrap(), "a");

        if root.path().join("B").exists() {
            // The file system ignores case, and SFTP tells no inodes: `B` is `b` all the same.
            rename(&sftp, &b, &RemotePath::from("B"), false)
                .await
                .unwrap();
            assert_eq!(names(root.path()), ["B"]);
            fs::write(root.path().join("other"), "other").unwrap();
            let other = RemotePath::from("OTHER");
            let taken = rename(&sftp, &RemotePath::from("B"), &other, false).await;
            assert_matches!(taken, Err(RenameError::Exists(FileKind::File)));
        }
    }
}
