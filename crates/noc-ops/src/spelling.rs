//! Names spelled otherwise. A file system that ignores case takes `Name` for `name`, and one
//! that ignores Unicode normalization `é` for `e` and a combining accent, as macOS's do by
//! default, so such a name leads to an entry that its directory lists under another.

use noc_vfs::{Metadata, Vfs, VfsError, VfsPath as _};

/// Whether `other`, whose metadata is `there`, leads to `entry`, whose metadata is `here`,
/// under a name spelled otherwise: its directory does not list it byte for byte, and it is
/// the same object, by device and inode. Where the backend does not report them, as over SFTP,
/// it is an entry of the same directory with the same metadata, whose name is one with
/// `entry`'s spelled otherwise, and the directory lists one entry alone that has that name so.
/// Metadata alone would take for it another file that agrees in all of it, as an empty one.
// shortcut: a file system that folds names otherwise than `noc_pattern::fold`, as exFAT takes
// `ı` for `i`, can fool this either way; ask the server how it compares names if that matters.
pub(crate) async fn spelled_otherwise<V: Vfs>(
    vfs: &V,
    (entry, here): (&V::Path, &Metadata),
    (other, there): (&V::Path, &Metadata),
) -> Result<bool, VfsError> {
    if here.inode.is_some() && there.inode.is_some() {
        return Ok(here.same_object(there) && !is_listed(vfs, other).await?);
    }
    let (Some(dir), Some(name), Some(own)) = (other.parent(), other.name(), entry.name()) else {
        return Ok(false);
    };
    if entry.parent().as_ref() != Some(&dir)
        || !alike_names(own, name)
        || !here.same_attributes(there)
    {
        return Ok(false);
    }
    let entries = vfs.list_dir(&dir).await?;
    let mut alike = entries
        .iter()
        .filter(|listed| alike_names(&listed.name, name));
    Ok(alike.next().is_some_and(|only| only.name != name) && alike.next().is_none())
}

/// Whether two names are one, or one spelled otherwise: in another case or Unicode form.
pub(crate) fn alike_names(a: &[u8], b: &[u8]) -> bool {
    a == b
        || matches!(
            (std::str::from_utf8(a), std::str::from_utf8(b)),
            (Ok(a), Ok(b)) if noc_pattern::fold(a) == noc_pattern::fold(b)
        )
}

/// Whether the directory of `path` lists its name byte for byte, not only a name that the file
/// system takes for the same.
async fn is_listed<V: Vfs>(vfs: &V, path: &V::Path) -> Result<bool, VfsError> {
    let (Some(dir), Some(name)) = (path.parent(), path.name()) else {
        return Ok(true);
    };
    let entries = vfs.list_dir(&dir).await?;
    Ok(entries.iter().any(|entry| entry.name == name))
}

#[cfg(test)]
mod tests {
    use std::fs;
    use std::path::{Path, PathBuf};
    use std::time::SystemTime;

    use noc_vfs::{LocalFs, RemotePath};

    use super::*;
    use crate::testing;

    /// Whether `b` is `a` spelled otherwise, on `vfs`.
    async fn respelled<V: Vfs>(vfs: &V, a: &V::Path, b: &V::Path) -> bool {
        let here = vfs.symlink_metadata(a).await.unwrap();
        let there = vfs.symlink_metadata(b).await.unwrap();
        spelled_otherwise(vfs, (a, &here), (b, &there))
            .await
            .unwrap()
    }

    /// Whether the file system of `dir` ignores case.
    fn ignores_case(dir: &Path) -> bool {
        fs::write(dir.join("probe"), "").unwrap();
        let ignores = dir.join("PROBE").exists();
        fs::remove_file(dir.join("probe")).unwrap();
        ignores
    }

    #[tokio::test]
    async fn another_case_is_the_entry_where_the_file_system_ignores_case() {
        let root = tempfile::tempdir().unwrap();
        let dir = root.path();
        if !ignores_case(dir) {
            return;
        }
        fs::write(dir.join("name"), "x").unwrap();
        fs::write(dir.join("other"), "y").unwrap();
        fs::hard_link(dir.join("name"), dir.join("hard")).unwrap();
        let path = |name: &str| dir.join(name);
        assert!(respelled(&LocalFs, &path("name"), &path("Name")).await);
        assert!(respelled(&LocalFs, &path("name"), &path("NAME")).await);
        assert!(
            !respelled(&LocalFs, &path("name"), &path("name")).await,
            "listed: the same name"
        );
        assert!(
            !respelled(&LocalFs, &path("name"), &path("hard")).await,
            "listed: a hard link"
        );
        assert!(
            !respelled(&LocalFs, &path("name"), &path("OTHER")).await,
            "another entry"
        );
        // A directory spelled otherwise on the way: the same object.
        let upper: PathBuf = dir
            .parent()
            .unwrap()
            .join(dir.file_name().unwrap().to_string_lossy().to_uppercase());
        assert!(respelled(&LocalFs, &path("name"), &upper.join("Name")).await);
    }

    #[tokio::test]
    async fn another_case_over_sftp_is_an_entry_alike_in_the_same_directory() {
        let root = tempfile::tempdir().unwrap();
        if !ignores_case(root.path()) {
            return;
        }
        let Some((_server, sftp)) = testing::sftp_server(root.path()).await else {
            return;
        };
        fs::write(root.path().join("name"), "x").unwrap();
        fs::write(root.path().join("other"), "yy").unwrap();
        fs::create_dir(root.path().join("dir")).unwrap();
        let path = RemotePath::from;
        assert!(respelled(&sftp, &path("name"), &path("Name")).await);
        assert!(!respelled(&sftp, &path("name"), &path("name")).await);
        assert!(
            !respelled(&sftp, &path("name"), &path("OTHER")).await,
            "not alike"
        );
        // Alike in all their metadata, as two empty files of one moment: names tell them apart.
        let moment = fs::FileTimes::new().set_modified(SystemTime::UNIX_EPOCH);
        for name in ["empty", "blank"] {
            let file = fs::File::create(root.path().join(name)).unwrap();
            file.set_times(moment).unwrap();
        }
        assert!(respelled(&sftp, &path("empty"), &path("Empty")).await);
        assert!(
            !respelled(&sftp, &path("empty"), &path("BLANK")).await,
            "another entry alike"
        );
        assert!(
            !respelled(&sftp, &path("name"), &path("dir/../Name")).await,
            "not in the same directory, as far as the paths tell"
        );
        sftp.close().await.unwrap();
    }

    #[tokio::test]
    async fn over_sftp_a_name_that_two_entries_fold_to_is_neither() {
        // As on a host that ignores case but not Unicode form, with both forms of a name there.
        let root = tempfile::tempdir().unwrap();
        if ignores_case(root.path()) {
            return;
        }
        let Some((_server, sftp)) = testing::sftp_server(root.path()).await else {
            return;
        };
        let moment = fs::FileTimes::new().set_modified(SystemTime::UNIX_EPOCH);
        for name in ["name", "Name"] {
            let file = fs::File::create(root.path().join(name)).unwrap();
            file.set_times(moment).unwrap();
        }
        let (name, other) = (RemotePath::from("name"), RemotePath::from("NAME"));
        let here = sftp.symlink_metadata(&name).await.unwrap();
        let there = sftp
            .symlink_metadata(&RemotePath::from("Name"))
            .await
            .unwrap();
        let spelled = spelled_otherwise(&sftp, (&name, &here), (&other, &there)).await;
        assert!(!spelled.unwrap(), "listed both: neither is `NAME`");
        sftp.close().await.unwrap();
    }
}
