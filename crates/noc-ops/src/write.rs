//! Writing a whole file at once, as a save does.

use std::io;

use noc_vfs::{FileKind, FileWriter as _, Vfs, VfsError, VfsPath as _};

use crate::copy::temporary_name;
use crate::rename::{RenameError, rename};

/// Writes `bytes` to the file at `to` under a hidden temporary name beside it, then renames
/// that to `to`, so that a failure leaves what is there whole. Only with `replace` does it go
/// over a file there, whose permission bits it takes but setuid, setgid, and sticky; never
/// over a directory. `leftovers` are the names of temporary files beside `to` that earlier
/// writes to it could not remove, as on a host whose connection was lost: they go first, and
/// those that stay remain in it, with this one's own if it fails and may stay too.
///
/// # Errors
///
/// [`RenameError::Exists`] if something has the name and is a directory or `replace` is not
/// set, or took the name since it was looked at. [`RenameError::LeftAside`] if a server
/// without `posix-rename` put the file there aside and could not put it back, as [`rename`]
/// tells. [`RenameError::Vfs`] if `vfs` fails otherwise.
pub async fn write<V: Vfs>(
    vfs: &V,
    to: &V::Path,
    bytes: Vec<u8>,
    replace: bool,
    leftovers: &mut Vec<Vec<u8>>,
) -> Result<(), RenameError> {
    let (Some(dir), Some(name)) = (to.parent(), to.name()) else {
        return Err(VfsError::Io(io::ErrorKind::InvalidInput.into()).into());
    };
    for left in std::mem::take(leftovers) {
        if !removed(vfs, &dir.join_name(&left)).await {
            leftovers.push(left);
        }
    }
    let permissions = match vfs.symlink_metadata(to).await {
        Err(VfsError::NotFound(..)) => None,
        Ok(there) if !replace || there.kind == FileKind::Dir => {
            return Err(RenameError::Exists(there.kind));
        }
        Ok(there) => there
            .permissions
            .filter(|_| there.kind == FileKind::File)
            .map(|mode| mode & 0o777),
        Err(error) => return Err(error.into()),
    };
    let mut temporary = temporary_name(name);
    let mut writer = loop {
        match vfs.create_file(&dir.join_name(&temporary), false).await {
            Ok(writer) => break writer,
            Err(VfsError::AlreadyExists(..)) => temporary = temporary_name(name),
            // A host makes the file once asked, even if its answer is lost.
            Err(error) => {
                leftovers.push(temporary);
                return Err(error.into());
            }
        }
    };
    let path = dir.join_name(&temporary);
    let written = async {
        // shortcut: the file is made with the default mode and narrowed before any byte goes
        // in, so another user may open it in between; make it with its mode if that matters.
        if permissions.is_some() {
            writer.set_attributes(permissions, None).await?;
        }
        writer.write(bytes).await?;
        // shortcut: a local file is flushed, not synced, so a network file system that tells of
        // a full quota only as the file closes goes unseen; sync it here if that matters.
        writer.finish().await
    };
    let result = match written.await {
        Ok(()) => rename(vfs, &path, to, replace).await,
        Err(error) => Err(error.into()),
    };
    if result.is_err() && !removed(vfs, &path).await {
        leftovers.push(temporary);
    }
    result
}

/// Whether the unfinished file at `path` is gone: removed now, or not there.
async fn removed<V: Vfs>(vfs: &V, path: &V::Path) -> bool {
    match vfs.remove_file(path).await {
        Ok(()) | Err(VfsError::NotFound(..)) => true,
        Err(error) => {
            tracing::warn!(path = %path.display(), ?error, "cannot remove an unfinished file");
            false
        }
    }
}

#[cfg(test)]
mod tests {
    use std::assert_matches;
    use std::fs;
    use std::os::unix::fs::{PermissionsExt as _, symlink};

    use noc_vfs::{LocalFs, RemotePath};

    use super::*;
    use crate::testing::{self, names};

    #[tokio::test]
    async fn writes_a_new_file_and_over_one_only_if_asked() {
        let root = tempfile::tempdir().unwrap();
        let dir = root.path();
        let file = dir.join("SUMS");
        let mut left = Vec::new();
        write(&LocalFs, &file, b"new".to_vec(), false, &mut left)
            .await
            .unwrap();
        assert_eq!(fs::read(&file).unwrap(), b"new");
        let taken = write(&LocalFs, &file, b"other".to_vec(), false, &mut left).await;
        assert_matches!(taken, Err(RenameError::Exists(FileKind::File)));
        assert_eq!(fs::read(&file).unwrap(), b"new");

        // Over it, with its permission bits.
        fs::set_permissions(&file, fs::Permissions::from_mode(0o600)).unwrap();
        write(&LocalFs, &file, b"other".to_vec(), true, &mut left)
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
            true,
            &mut left,
        )
        .await
        .unwrap();
        assert!(!dir.join("link").is_symlink());
        assert_eq!(fs::read(dir.join("link")).unwrap(), b"link");
        assert_eq!(fs::read(&file).unwrap(), b"other");

        // Never over a directory.
        fs::create_dir(dir.join("d")).unwrap();
        let taken = write(&LocalFs, &dir.join("d"), b"x".to_vec(), true, &mut left).await;
        assert_matches!(taken, Err(RenameError::Exists(FileKind::Dir)));
        assert_eq!(names(dir), ["SUMS", "d", "link"]);
        assert_eq!(left, Vec::<Vec<u8>>::new());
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
        let failed = write(&sftp, &to, vec![7; 300_000], true, &mut left).await;
        assert_matches!(failed, Err(RenameError::Vfs(_)));
        assert_eq!(fs::read_to_string(root.path().join("SUMS")).unwrap(), "old");
        assert_eq!(names(root.path()), ["SUMS"]);
        assert_eq!(left, Vec::<Vec<u8>>::new());
    }

    #[tokio::test]
    async fn a_rename_that_fails_keeps_what_is_there_and_removes_what_was_written() {
        let root = tempfile::tempdir().unwrap();
        let dir = root.path();
        let file = dir.join("SUMS");
        let mut left = Vec::new();
        // Taken since it was free: what took it stays.
        let racing = testing::Racing::default();
        let taken = write(&racing, &file, b"new".to_vec(), false, &mut left).await;
        assert_matches!(taken, Err(RenameError::Exists(FileKind::File)));
        assert_eq!(fs::read_to_string(&file).unwrap(), "other");
        assert_eq!(names(dir), ["SUMS"]);

        // Without posix-rename, what is there goes aside, and stays in sight if it cannot go
        // back, as when the connection is lost.
        let cut = io::ErrorKind::BrokenPipe;
        let vfs = testing::NoReplace::failing(&[vec![cut, cut]]);
        let failed = write(&vfs, &file, b"new".to_vec(), true, &mut left).await;
        let Err(RenameError::LeftAside(_, aside)) = failed else {
            panic!("{failed:?}");
        };
        let aside = String::from_utf8(aside).unwrap();
        assert_eq!(fs::read_to_string(dir.join(&aside)).unwrap(), "other");
        assert_eq!(names(dir), [aside]);
        assert_eq!(left, Vec::<Vec<u8>>::new());
    }

    #[tokio::test]
    async fn what_a_lost_connection_left_goes_with_the_next_write() {
        let root = tempfile::tempdir().unwrap();
        let dir = root.path();
        let file = dir.join("SUMS");
        fs::write(&file, "old").unwrap();
        let lost = testing::Lost::default();
        let mut left = Vec::new();
        let failed = write(&lost, &file, b"new".to_vec(), true, &mut left).await;
        assert_matches!(failed, Err(RenameError::Vfs(VfsError::Io(_))));
        assert_eq!(fs::read_to_string(&file).unwrap(), "old");
        let [name] = left.as_slice() else {
            panic!("{left:?}");
        };
        assert!(names(dir).iter().any(|there| there.as_bytes() == name));

        // The connection is back: the next write there takes it away.
        write(&lost, &file, b"new".to_vec(), true, &mut left)
            .await
            .unwrap();
        assert_eq!(fs::read_to_string(&file).unwrap(), "new");
        assert_eq!(names(dir), ["SUMS"]);
        assert_eq!(left, Vec::<Vec<u8>>::new());
    }
}
