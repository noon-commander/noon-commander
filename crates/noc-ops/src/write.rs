//! Writing a whole file at once, as a save does.

use noc_vfs::{FileKind, FileWriter as _, Vfs, VfsError};

use crate::rename::{self, RenameError};
use crate::temporary::{self, Unfinished};

/// Writes `bytes` to the file at `to`. An atomic save or a replacement goes under a temporary
/// name beside it so that a failure leaves what is there whole. Only with `replace` does it go
/// over a file there, whose permission bits it takes but setuid, setgid, and sticky; never
/// over a directory. `leftovers` keeps local files open for a checked retry of their removal.
/// A lost connection can leave a remote file. SFTP cannot identify it on the next connection.
///
/// # Errors
///
/// [`RenameError::Exists`] if something has the name and is a directory or `replace` is not
/// set, or took the name since it was looked at. [`RenameError::LeftAside`] if a server
/// without `posix-rename` put the file there aside and could not put it back, as [`crate::rename`]
/// tells. [`RenameError::Vfs`] if `vfs` fails otherwise.
pub async fn write<V: Vfs>(
    vfs: &V,
    to: &V::Path,
    bytes: Vec<u8>,
    (replace, atomic): (bool, bool),
    leftovers: &mut Vec<Unfinished>,
) -> Result<(), RenameError> {
    let _connection = vfs.hold_connection();
    temporary::retry(vfs, leftovers).await;
    let existing = match vfs.symlink_metadata(to).await {
        Err(VfsError::NotFound(..)) => None,
        Ok(there) if !replace || there.kind == FileKind::Dir => {
            return Err(RenameError::Exists(there.kind));
        }
        Ok(there) => Some(there),
        Err(error) => return Err(error.into()),
    };
    let permissions = existing.as_ref().and_then(temporary::replacement_mode);
    let (mut writer, mut created) = if atomic || existing.is_some() {
        temporary::file(vfs, to, permissions.is_some()).await?
    } else {
        match temporary::direct(vfs, to, None).await {
            Err(VfsError::AlreadyExists(..)) => {
                return Err(RenameError::Exists(vfs.symlink_metadata(to).await?.kind));
            }
            result => result?,
        }
    };
    let data = async {
        writer.write(bytes).await?;
        if permissions.is_some() {
            writer.set_attributes(permissions, None).await?;
        } else {
            while writer.settle().await? {}
        }
        Ok::<_, VfsError>(())
    }
    .await;
    let written = async {
        let recorded = created.record(&mut writer, data.is_ok()).await;
        data.and(recorded)?;
        // shortcut: a local file is flushed, not synced, so a network file system that tells of
        // a full quota only as the file closes goes unseen; sync it here if that matters.
        writer.finish().await?;
        if let Some(there) = &existing {
            rename::replace(vfs, &created, to, there, || {}).await?;
        } else {
            created.check(vfs).await?;
            if atomic {
                rename::rename(vfs, &created.path, to, false).await?;
            }
        }
        Ok::<_, RenameError>(())
    };
    let result = written.await;
    if result.is_ok() {
        created.remove_dir(vfs).await;
    } else {
        leftovers.extend(created.discard(vfs).await);
    }
    result
}

#[cfg(test)]
mod tests {
    use std::assert_matches;
    use std::os::unix::fs::{PermissionsExt as _, symlink};
    use std::{fs, io};

    use noc_vfs::{LocalFs, RemotePath};

    use super::*;
    use crate::testing::{self, names};

    #[tokio::test]
    async fn writes_a_new_file_and_over_one_only_if_asked() {
        let root = tempfile::tempdir().unwrap();
        let dir = root.path();
        let file = dir.join("SUMS");
        let mut left = Vec::new();
        write(&LocalFs, &file, b"new".to_vec(), (false, true), &mut left)
            .await
            .unwrap();
        assert_eq!(fs::read(&file).unwrap(), b"new");
        let taken = write(&LocalFs, &file, b"other".to_vec(), (false, true), &mut left).await;
        assert_matches!(taken, Err(RenameError::Exists(FileKind::File)));
        assert_eq!(fs::read(&file).unwrap(), b"new");

        // Over it, with its permission bits.
        fs::set_permissions(&file, fs::Permissions::from_mode(0o600)).unwrap();
        write(&LocalFs, &file, b"other".to_vec(), (true, true), &mut left)
            .await
            .unwrap();
        assert_eq!(fs::read(&file).unwrap(), b"other");
        let mode = fs::metadata(&file).unwrap().permissions().mode();
        assert_eq!(mode & 0o7777, 0o600);

        // A symlink there is replaced, not what it leads to.
        symlink("SUMS", dir.join("link")).unwrap();
        write(
            &LocalFs,
            &dir.join("link"),
            b"link".to_vec(),
            (true, false),
            &mut left,
        )
        .await
        .unwrap();
        assert!(!dir.join("link").is_symlink());
        assert_eq!(fs::read(dir.join("link")).unwrap(), b"link");
        assert_eq!(fs::read(&file).unwrap(), b"other");

        // Never over a directory.
        fs::create_dir(dir.join("d")).unwrap();
        let taken = write(
            &LocalFs,
            &dir.join("d"),
            b"x".to_vec(),
            (true, true),
            &mut left,
        )
        .await;
        assert_matches!(taken, Err(RenameError::Exists(FileKind::Dir)));
        assert_eq!(names(dir), ["SUMS", "d", "link"]);
        assert!(left.is_empty());
    }

    #[tokio::test]
    async fn a_write_that_fails_leaves_the_file_there_whole() {
        let root = tempfile::tempdir().unwrap();
        // A host that takes 64 KiB of a file, or 32, and refuses the rest.
        let Some((_server, sftp)) = testing::sftp_server_with_file_limit(root.path(), 64).await
        else {
            return;
        };
        fs::write(root.path().join("SUMS"), "old").unwrap();
        let mut left = Vec::new();
        let to = RemotePath::from("SUMS");
        let failed = write(&sftp, &to, vec![7; 300_000], (true, true), &mut left).await;
        assert_matches!(failed, Err(RenameError::Vfs(_)));
        assert_eq!(fs::read_to_string(root.path().join("SUMS")).unwrap(), "old");
        assert_eq!(names(root.path()), ["SUMS"]);
        assert!(left.is_empty());
    }

    #[tokio::test]
    async fn a_rename_that_fails_keeps_what_is_there_and_removes_what_was_written() {
        let root = tempfile::tempdir().unwrap();
        let dir = root.path();
        let file = dir.join("SUMS");
        let mut left = Vec::new();
        // Taken since it was free: what took it stays.
        let racing = testing::Racing::default();
        let taken = write(&racing, &file, b"new".to_vec(), (false, true), &mut left).await;
        assert_matches!(taken, Err(RenameError::Exists(FileKind::File)));
        assert_eq!(fs::read_to_string(&file).unwrap(), "other");
        assert_eq!(names(dir), ["SUMS"]);

        // Without posix-rename, what is there goes aside, and stays in sight if it cannot go
        // back, as when the connection is lost.
        let cut = io::ErrorKind::BrokenPipe;
        let vfs = testing::NoReplace::failing(&[vec![cut, cut]]);
        let failed = write(&vfs, &file, b"new".to_vec(), (true, true), &mut left).await;
        let Err(RenameError::LeftAside(_, aside)) = failed else {
            panic!("{failed:?}");
        };
        let aside = String::from_utf8(aside).unwrap();
        assert_eq!(fs::read_to_string(dir.join(&aside)).unwrap(), "other");
        assert_eq!(names(dir), [aside]);
        assert!(left.is_empty());
    }

    #[tokio::test]
    async fn a_replacement_after_the_first_rename_keeps_the_original_and_the_foreign_file() {
        let root = tempfile::tempdir().unwrap();
        let dir = root.path();
        let file = dir.join("SUMS");
        fs::write(&file, "old").unwrap();
        let vfs = testing::NoReplace::default();
        let path = dir.to_owned();
        *vfs.after_aside.lock().unwrap() = Some(Box::new(move || {
            let name = names(&path)
                .into_iter()
                .find(|name| name.starts_with('.'))
                .unwrap();
            let staged = path.join(name);
            fs::remove_file(&staged).unwrap();
            fs::write(staged, "other").unwrap();
        }));
        let result = write(&vfs, &file, vec![1], (true, true), &mut Vec::new()).await;
        assert_matches!(result, Err(RenameError::Vfs(VfsError::Changed(_))));
        assert_eq!(fs::read_to_string(&file).unwrap(), "old");
        let entries = names(dir);
        assert_eq!(entries.len(), 2);
        assert_eq!(fs::read_to_string(dir.join(&entries[0])).unwrap(), "other");
    }

    #[tokio::test]
    async fn what_a_lost_connection_left_goes_with_the_next_write() {
        let root = tempfile::tempdir().unwrap();
        let dir = root.path();
        let file = dir.join("SUMS");
        fs::write(&file, "old").unwrap();
        let lost = testing::Lost::default();
        let mut left = Vec::new();
        let failed = write(&lost, &file, b"new".to_vec(), (true, true), &mut left).await;
        assert_matches!(failed, Err(RenameError::Vfs(VfsError::Io(_))));
        assert_eq!(fs::read_to_string(&file).unwrap(), "old");
        assert_eq!(left.len(), 1);
        assert_eq!(names(dir).len(), 2);

        // The connection is back: the next write there takes it away.
        write(&lost, &file, b"new".to_vec(), (true, true), &mut left)
            .await
            .unwrap();
        assert_eq!(fs::read_to_string(&file).unwrap(), "new");
        assert_eq!(names(dir), ["SUMS"]);
        assert!(left.is_empty());
    }

    #[tokio::test]
    async fn an_unconfirmed_create_is_never_retried_as_a_removal() {
        let root = tempfile::tempdir().unwrap();
        let to = root.path().join("SUMS");
        let racing = testing::Racing::default();
        racing
            .lose_create_reply
            .store(true, std::sync::atomic::Ordering::Relaxed);
        let mut left = Vec::new();
        let failed = write(&racing, &to, vec![1], (false, true), &mut left).await;
        assert_matches!(failed, Err(RenameError::Vfs(VfsError::Io(_))));
        assert!(left.is_empty());
        let foreign = fs::read_dir(root.path())
            .unwrap()
            .next()
            .unwrap()
            .unwrap()
            .path();
        write(&LocalFs, &to, vec![2], (false, true), &mut left)
            .await
            .unwrap();
        assert_eq!(fs::read_to_string(foreign).unwrap(), "other");
    }

    #[tokio::test]
    async fn a_failed_direct_save_keeps_a_file_edited_in_place_before_retry() {
        let root = tempfile::tempdir().unwrap();
        let to = root.path().join("SUMS");
        let lost = testing::Lost::default();
        let mut left = Vec::new();
        assert!(
            write(&lost, &to, vec![1], (false, false), &mut left)
                .await
                .is_err()
        );
        assert_eq!(left.len(), 1);
        fs::write(&to, "other contents").unwrap();
        let result = write(&lost, &to, vec![2], (false, false), &mut left).await;
        assert_matches!(result, Err(RenameError::Exists(FileKind::File)));
        assert_eq!(fs::read_to_string(&to).unwrap(), "other contents");
        assert_eq!(left.len(), 0);
    }

    #[tokio::test]
    async fn a_save_never_removes_another_file_under_a_leftover_name() {
        let root = tempfile::tempdir().unwrap();
        let to = root.path().join("SUMS");
        let lost = testing::Lost::default();
        let mut left = Vec::new();
        assert!(
            write(&lost, &to, vec![1], (false, true), &mut left)
                .await
                .is_err()
        );
        let path = fs::read_dir(root.path())
            .unwrap()
            .next()
            .unwrap()
            .unwrap()
            .path();
        fs::remove_file(&path).unwrap();
        fs::write(&path, "other").unwrap();
        write(&lost, &to, vec![2], (false, true), &mut left)
            .await
            .unwrap();
        assert_eq!(fs::read_to_string(path).unwrap(), "other");
        assert!(left.is_empty());
    }
}
