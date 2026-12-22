//! Renaming one entry in its directory.

use std::io;

use noc_vfs::{FileKind, Metadata, Vfs, VfsError, VfsPath};
use tokio_util::sync::CancellationToken;

use crate::spelling::spelled_otherwise;
use crate::temporary::{Created, temporary_name, verify};

/// Why [`rename`] did not rename, or [`write`](crate::write) did not write: all is as it was,
/// but after [`RenameError::LeftAside`].
#[derive(Debug, thiserror::Error)]
pub enum RenameError {
    /// Another entry, of this kind, has the new name.
    #[error("the name is taken")]
    Exists(FileKind),
    /// The rename failed and restoring the original could not be confirmed. It may still be
    /// in the same directory under this name.
    #[error("the file replaced may be left aside")]
    LeftAside(#[source] VfsError, Vec<u8>),
    #[error(transparent)]
    Vfs(#[from] VfsError),
}

impl<P: VfsPath> From<Aside<P>> for RenameError {
    fn from(aside: Aside<P>) -> Self {
        match aside {
            Aside::Left(error, original) => {
                Self::LeftAside(error, original.at.name().unwrap_or_default().to_vec())
            }
            other => Self::Vfs(other.into()),
        }
    }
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
/// of `from` or `to`, to list their directory, to put the entry replaced aside, or to rename;
/// `from` that is not there is [`VfsError::NotFound`]. [`RenameError::LeftAside`] if the
/// entry replaced cannot go back after a failed rename.
pub async fn rename<V: Vfs>(
    vfs: &V,
    from: &V::Path,
    to: &V::Path,
    replace: bool,
) -> Result<(), RenameError> {
    let _connection = vfs.hold_connection();
    let source = vfs.symlink_metadata(from).await?;
    let (taken, respelled) = match vfs.symlink_metadata(to).await {
        Err(VfsError::NotFound(..)) => (None, false),
        Ok(existing) if spelled_otherwise(vfs, (from, &source), (to, &existing)).await? => {
            (None, true)
        }
        Ok(existing) => (Some(existing), false),
        Err(error) => return Err(error.into()),
    };
    if let Some(there) = &taken {
        if !replace || there.kind == FileKind::Dir {
            return Err(RenameError::Exists(there.kind));
        }
        // No rename puts a directory in a file's place.
        if source.kind == FileKind::Dir {
            return Ok(rename_aside(vfs, from, to, there).await?);
        }
    }
    // Spelled otherwise, the name is the entry's own.
    match (
        vfs.rename(from, to, taken.is_some() || respelled).await,
        taken,
    ) {
        // Without posix-rename the target goes aside.
        (Err(VfsError::AlreadyExists(..)), Some(there)) => {
            rename_aside(vfs, from, to, &there).await?;
        }
        // Taken since it was looked at.
        (Err(error @ VfsError::AlreadyExists(..)), _) if !respelled => {
            return Err(match vfs.symlink_metadata(to).await {
                Ok(existing) => RenameError::Exists(existing.kind),
                Err(_) => error.into(),
            });
        }
        (result, _) => result?,
    }
    Ok(())
}

/// Which rename of [`rename_aside`] failed.
#[derive(Debug)]
pub(crate) enum Aside<P> {
    /// That of what has the name, to put it aside: all is as it was.
    Target(VfsError),
    /// That of `from` to the name, after which what had it is back.
    Source(VfsError),
    /// That of `from` to the name, and that of what had it back from where it stays aside, as
    /// when the connection is lost.
    Left(VfsError, Box<Original<P>>),
}

/// What was at the destination before a two-step replacement.
#[derive(Debug, Clone)]
pub struct Original<P> {
    at: P,
    target: P,
    metadata: Metadata,
}

impl<P: VfsPath> Original<P> {
    /// Where the original may still be after an interrupted replacement.
    pub fn path(&self) -> &P {
        &self.at
    }

    async fn restore<V: Vfs<Path = P>>(&self, vfs: &V) -> Result<(), VfsError> {
        verify(vfs, &self.at, &self.metadata).await?;
        vfs.rename(&self.at, &self.target, false).await
    }

    pub(crate) async fn restore_edit<V: Vfs<Path = P>>(&self, vfs: &V) -> Result<(), VfsError> {
        match self.restore(vfs).await {
            // Either rename of the original could have lost its reply with the file in place.
            Err(VfsError::NotFound(..)) => verify(vfs, &self.target, &self.metadata).await,
            result => result,
        }
    }
}

impl<P> From<Aside<P>> for VfsError {
    fn from(aside: Aside<P>) -> Self {
        match aside {
            Aside::Target(error) | Aside::Source(error) | Aside::Left(error, _) => error,
        }
    }
}

/// The name beside `name` of what has it while it is aside, in sight: one left there, as when
/// the connection is lost, shows next to where it was.
fn aside_name(name: &[u8]) -> Vec<u8> {
    let temporary = temporary_name(name);
    // Without the dot that hides it; a name too long to keep leaves the suffix, whose dot goes.
    let start = if temporary[1..].starts_with(name) {
        1
    } else {
        2
    };
    temporary[start..].to_vec()
}

/// An edit can outlive the upload's cancellation deadline, including between the two renames.
pub(crate) struct Upload<'a, P> {
    pub(crate) cancel: &'a CancellationToken,
    pub(crate) published: &'a mut bool,
    pub(crate) aside: &'a mut Vec<Original<P>>,
}

pub(crate) fn check_stop(cancel: Option<&CancellationToken>) -> Result<(), VfsError> {
    if cancel.is_some_and(CancellationToken::is_cancelled) {
        return Err(VfsError::Io(io::ErrorKind::Interrupted.into()));
    }
    Ok(())
}

/// Recheck both names after the transfer and any question about the destination. A stop
/// prevents a new rename but still waits for the result of one already sent.
pub(crate) async fn replace<V: Vfs>(
    vfs: &V,
    created: &Created<V::Path>,
    to: &V::Path,
    there: &Metadata,
    upload: Option<Upload<'_, V::Path>>,
) -> Result<(), Aside<V::Path>> {
    let cancel = upload.as_ref().map(|edit| edit.cancel);
    created.check(vfs).await.map_err(Aside::Source)?;
    verify(vfs, to, there).await.map_err(Aside::Target)?;
    check_stop(cancel).map_err(Aside::Source)?;
    match vfs.rename(&created.path, to, true).await {
        Err(VfsError::AlreadyExists(..)) => {
            with_aside(vfs, to, there, upload, async {
                created.check(vfs).await?;
                check_stop(cancel)?;
                vfs.rename(&created.path, to, false).await
            })
            .await
        }
        result => {
            result.map_err(Aside::Source)?;
            if let Some(edit) = upload {
                *edit.published = true;
            }
            Ok(())
        }
    }
}

/// Renames `from` to `to`, which something other than a directory has, where the backend
/// does not replace in one step, as an SFTP server without `posix-rename`: what has the name
/// goes aside under another, back there if the rename fails, and away once it is done. So a
/// failure never loses it. A directory there, as one put there since it was looked at, is
/// [`VfsError::AlreadyExists`].
pub(crate) async fn rename_aside<V: Vfs>(
    vfs: &V,
    from: &V::Path,
    to: &V::Path,
    existing: &Metadata,
) -> Result<(), Aside<V::Path>> {
    with_aside(vfs, to, existing, None, vfs.rename(from, to, false)).await
}

/// Poll the second rename only once the original has moved out of the way.
async fn with_aside<V: Vfs>(
    vfs: &V,
    to: &V::Path,
    existing: &Metadata,
    mut upload: Option<Upload<'_, V::Path>>,
    rename: impl Future<Output = Result<(), VfsError>>,
) -> Result<(), Aside<V::Path>> {
    let (Some(dir), Some(name)) = (to.parent(), to.name()) else {
        return Err(Aside::Target(VfsError::Io(
            io::ErrorKind::InvalidInput.into(),
        )));
    };
    if existing.kind == FileKind::Dir {
        return Err(Aside::Target(VfsError::AlreadyExists(to.display(), None)));
    }
    if upload.is_some() && !existing.can_check_file() {
        return Err(Aside::Target(VfsError::Changed(to.display())));
    }
    verify(vfs, to, existing).await.map_err(Aside::Target)?;
    check_stop(upload.as_ref().map(|edit| edit.cancel)).map_err(Aside::Target)?;
    let original = Original {
        at: dir.join_name(&aside_name(name)),
        target: to.clone(),
        metadata: existing.clone(),
    };
    let mut midway = Midway(Some(original.at.display()));
    // The deadline can expire after the server moved the file but before its reply.
    if let Some(edit) = &mut upload {
        edit.aside.push(original.clone());
    }
    let failed = match vfs.rename(to, &original.at, false).await {
        Err(error) => {
            // A lost reply can mean the server moved the original. Never restore a collision.
            if matches!(error, VfsError::AlreadyExists(..))
                || verify(vfs, to, existing).await.is_ok()
            {
                if let Some(edit) = upload {
                    edit.aside.pop();
                }
                midway.0 = None;
                return Err(Aside::Target(error));
            }
            Aside::Target(error)
        }
        Ok(()) => match rename.await {
            Ok(()) => {
                if let Some(edit) = upload {
                    *edit.published = true;
                    edit.aside.pop();
                }
                let removed = async {
                    verify(vfs, &original.at, existing).await?;
                    vfs.remove_file(&original.at).await
                }
                .await;
                if let Err(error) = removed {
                    tracing::warn!(path = %original.at.display(), ?error, "cannot remove original");
                }
                midway.0 = None;
                return Ok(());
            }
            Err(error) => Aside::Source(error),
        },
    };
    let restored = original.restore(vfs).await;
    if let Some(edit) = upload {
        edit.aside.pop();
    }
    midway.0 = None;
    if let Err(error) = restored {
        tracing::warn!(
            path = %original.at.display(),
            target = %to.display(),
            ?error,
            "cannot confirm restoration of the original after a failed rename"
        );
        return Err(Aside::Left(failed.into(), Box::new(original)));
    }
    Err(failed)
}

/// Puts back `aside`, what a rename put aside under a name beside its own, with that name, as
/// [`Aside::Left`] tells, once its failure is answered. If that fails too, it stays in `aside`
/// for the next answer, unless it is gone or its name is taken, which the log tells.
pub(crate) async fn put_back<V: Vfs>(vfs: &V, aside: &mut Vec<Original<V::Path>>) {
    for original in std::mem::take(aside) {
        let _connection = vfs.hold_connection();
        if let Err(error) = original.restore(vfs).await {
            tracing::warn!(
                path = %original.at.display(),
                target = %original.target.display(),
                ?error,
                "cannot put back what a failed rename was to replace"
            );
            if !matches!(
                error,
                VfsError::NotFound(..) | VfsError::AlreadyExists(..) | VfsError::Changed(_)
            ) {
                aside.push(original);
            }
        }
    }
}

/// Logs where what a rename replaces may be, unless it is taken away first: the future of the
/// rename was dropped, as a cancelled job is after its grace, while that may be aside, where
/// it stays in sight beside its name.
struct Midway(Option<String>);

impl Drop for Midway {
    fn drop(&mut self) {
        if let Some(path) = &self.0 {
            tracing::warn!(
                path = %path,
                "a rename was dropped while what it replaces may be aside"
            );
        }
    }
}

#[cfg(test)]
mod tests {
    use std::assert_matches;
    use std::fs;
    use std::time::SystemTime;

    use noc_vfs::{LocalFs, RemotePath};

    use super::*;
    use crate::testing::{self, names};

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
        let racing = testing::Racing::default();
        let taken = rename(&racing, &dir.join("a"), &dir.join("b"), false).await;
        assert_matches!(taken, Err(RenameError::Exists(FileKind::File)));
        assert_eq!(fs::read_to_string(dir.join("a")).unwrap(), "a");
        assert_eq!(fs::read_to_string(dir.join("b")).unwrap(), "other");
    }

    #[tokio::test]
    async fn without_posix_rename_what_is_replaced_stays_if_the_rename_fails() {
        let root = tempfile::tempdir().unwrap();
        let dir = root.path();
        fs::write(dir.join("a"), "a").unwrap();
        fs::write(dir.join("b"), "b").unwrap();
        fs::create_dir(dir.join("d")).unwrap();
        let cut = io::ErrorKind::BrokenPipe;
        for from in ["a", "d"] {
            let vfs = testing::NoReplace::failing(&[vec![cut]]);
            let failed = rename(&vfs, &dir.join(from), &dir.join("b"), true).await;
            assert_matches!(
                failed,
                Err(RenameError::Vfs(VfsError::Io(e))) if e.kind() == cut,
                "{from}"
            );
            assert_eq!(names(dir), ["a", "b", "d"], "{from}");
            assert_eq!(fs::read_to_string(dir.join("b")).unwrap(), "b", "{from}");
        }

        // Nor can it go back: it stays in sight beside its name.
        let vfs = testing::NoReplace::failing(&[vec![cut, cut]]);
        let failed = rename(&vfs, &dir.join("a"), &dir.join("b"), true).await;
        let Err(RenameError::LeftAside(VfsError::Io(_), name)) = failed else {
            panic!("{failed:?}");
        };
        assert!(name.starts_with(b"b.noc-"), "{name:?}");
        let left = names(dir);
        assert_eq!(left[1].as_bytes(), name, "the name it tells");
        assert_matches!(
            left.as_slice(),
            [a, aside, d] if a == "a" && aside.starts_with("b.noc-") && d == "d"
        );
        assert_eq!(fs::read_to_string(dir.join(&left[1])).unwrap(), "b");
        fs::rename(dir.join(&left[1]), dir.join("b")).unwrap();

        let vfs = testing::NoReplace::default();
        rename(&vfs, &dir.join("a"), &dir.join("b"), true)
            .await
            .unwrap();
        assert_eq!(names(dir), ["b", "d"]);
        assert_eq!(fs::read_to_string(dir.join("b")).unwrap(), "a");
        rename(&vfs, &dir.join("d"), &dir.join("b"), true)
            .await
            .unwrap();
        assert_eq!(names(dir), ["b"]);
        assert!(dir.join("b").is_dir());
    }

    #[tokio::test]
    async fn a_lost_reply_to_the_first_rename_recovers_only_the_original() {
        let root = tempfile::tempdir().unwrap();
        let dir = root.path();
        let (a, b) = (dir.join("a"), dir.join("b"));
        fs::write(&a, "new").unwrap();
        fs::write(&b, "old").unwrap();
        let existing = LocalFs.symlink_metadata(&b).await.unwrap();
        let mut vfs = testing::NoReplace::default();
        vfs.lose_aside_reply = true;
        let failed = rename_aside(&vfs, &a, &b, &existing).await;
        assert_matches!(failed, Err(Aside::Target(VfsError::Io(_))));
        assert_eq!(fs::read_to_string(&b).unwrap(), "old");
        assert_eq!(names(dir), ["a", "b"]);

        let mut vfs = testing::NoReplace::failing(&[vec![io::ErrorKind::BrokenPipe]]);
        vfs.lose_aside_reply = true;
        let Err(Aside::Left(_, original)) = rename_aside(&vfs, &a, &b, &existing).await else {
            panic!("the lost reply must keep the recovery name");
        };
        fs::rename(&original.at, dir.join("saved")).unwrap();
        fs::write(&original.at, "other").unwrap();
        let path = original.at.clone();
        put_back(&vfs, &mut vec![*original]).await;
        assert!(!b.exists());
        assert_eq!(fs::read_to_string(&path).unwrap(), "other");
        assert_eq!(fs::read_to_string(dir.join("saved")).unwrap(), "old");
    }

    #[tokio::test]
    async fn a_directory_does_not_go_aside() {
        let root = tempfile::tempdir().unwrap();
        let dir = root.path();
        fs::write(dir.join("a"), "a").unwrap();
        fs::create_dir(dir.join("d")).unwrap();
        let there = LocalFs.symlink_metadata(&dir.join("d")).await.unwrap();
        let refused = rename_aside(&LocalFs, &dir.join("a"), &dir.join("d"), &there).await;
        assert_matches!(refused, Err(Aside::Target(VfsError::AlreadyExists(..))));
        assert_eq!(names(dir), ["a", "d"]);
    }

    #[test]
    fn what_goes_aside_stays_in_sight() {
        assert!(aside_name(b"b").starts_with(b"b.noc-"));
        assert!(
            aside_name(b".rc").starts_with(b".rc.noc-"),
            "hidden as it was"
        );
        assert!(
            aside_name(&[b'a'; 250]).starts_with(b"noc-"),
            "too long to keep"
        );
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
        // As without posix-rename: `b` goes aside, and away once `a` has its name.
        fs::write(root.path().join("a"), "new").unwrap();
        let there = sftp.symlink_metadata(&b).await.unwrap();
        rename_aside(&sftp, &a, &b, &there).await.unwrap();
        assert_eq!(names(root.path()), ["b"]);
        assert_eq!(fs::read_to_string(root.path().join("b")).unwrap(), "new");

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
            // Nor is another file alike in all its metadata, as two empty ones of one moment.
            let moment = fs::FileTimes::new().set_modified(SystemTime::UNIX_EPOCH);
            for name in ["empty", "blank"] {
                let file = fs::File::create(root.path().join(name)).unwrap();
                file.set_times(moment).unwrap();
            }
            let (empty, blank) = (RemotePath::from("empty"), RemotePath::from("BLANK"));
            let taken = rename(&sftp, &empty, &blank, false).await;
            assert_matches!(taken, Err(RenameError::Exists(FileKind::File)));
            assert_eq!(names(root.path()), ["B", "blank", "empty", "other"]);
        }
    }
}
