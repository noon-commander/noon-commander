//! Short-lived entries beside a target. Only a successful exclusive create grants cleanup.

use std::io;
use std::os::unix::fs::MetadataExt as _;
use std::sync::atomic::{AtomicU64, Ordering};

use noc_vfs::{FileKind, FileWriter, Metadata, Vfs, VfsError, VfsPath};
use tokio::fs::File;
use tokio::io::AsyncWriteExt as _;

pub(crate) fn temporary_name(name: &[u8]) -> Vec<u8> {
    static NEXT: AtomicU64 = AtomicU64::new(0);
    let number = NEXT.fetch_add(1, Ordering::Relaxed);
    let suffix = format!(".noc-{}-{number}", std::process::id());
    let mut temporary = b".".to_vec();
    if name.len() + suffix.len() < 250 {
        temporary.extend_from_slice(name);
    }
    temporary.extend_from_slice(suffix.as_bytes());
    temporary
}

fn beside<P: VfsPath>(target: &P) -> Result<P, VfsError> {
    let (Some(dir), Some(name)) = (target.parent(), target.name()) else {
        return Err(VfsError::Io(io::ErrorKind::InvalidInput.into()));
    };
    Ok(dir.join_name(&temporary_name(name)))
}

pub(crate) async fn verify<V: Vfs>(
    vfs: &V,
    path: &V::Path,
    expected: &Metadata,
) -> Result<(), VfsError> {
    if vfs.symlink_metadata(path).await? == *expected {
        Ok(())
    } else {
        Err(VfsError::Changed(path.display()))
    }
}

pub(crate) fn replacement_mode(there: &Metadata) -> Option<u32> {
    there
        .permissions
        .filter(|_| there.kind == FileKind::File)
        .map(|mode| mode & 0o777)
}

/// A move looks for this empty directory at another path before deciding which sources can go.
pub(crate) async fn remove_probe<V: Vfs>(
    vfs: &V,
    path: &V::Path,
    made: Result<Metadata, VfsError>,
) -> Result<(), VfsError> {
    let made = made?;
    if made.kind != FileKind::Dir {
        return Err(VfsError::Changed(path.display()));
    }
    verify(vfs, path, &made).await?;
    vfs.remove_dir(path).await
}

/// A failed local write whose open file still identifies what may be removed on retry.
#[derive(Debug)]
pub struct Unfinished {
    path: Vec<u8>,
    file: File,
    version: Version,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Version {
    size: u64,
    changed: (i64, i64),
}

impl From<&std::fs::Metadata> for Version {
    fn from(file: &std::fs::Metadata) -> Self {
        Self {
            size: file.len(),
            changed: (file.ctime(), file.ctime_nsec()),
        }
    }
}

pub(crate) async fn retry<V: Vfs>(vfs: &V, pending: &mut Vec<Unfinished>) {
    for left in std::mem::take(pending) {
        let path = V::Path::from_bytes(&left.path);
        let entry = Created {
            probe: path.clone(),
            path,
            identity: Identity::Local(left.file, Some(left.version)),
        };
        if let Some(left) = entry.discard(vfs).await {
            pending.push(left);
        }
    }
}

enum Identity<P> {
    Local(File, Option<Version>),
    /// Only the open handle can tell what was written on a host. Never trust a name alone.
    Pending,
    Entry(Metadata),
    Hard(Metadata, P),
    Symlink(Metadata, Vec<u8>),
}

pub(crate) struct Created<P> {
    pub(crate) path: P,
    /// What shows beside the target, also where the file is in a private directory on a host.
    pub(crate) probe: P,
    identity: Identity<P>,
}

impl<P: VfsPath> Created<P> {
    async fn file<V: Vfs<Path = P>>(
        vfs: &V,
        writer: &mut V::Writer,
        path: P,
        probe: P,
        exclusive: bool,
    ) -> Result<Self, VfsError> {
        let identity = match writer.local_file() {
            Some(file) => match file.try_clone().await {
                Ok(held) => Identity::Local(held, None),
                Err(error) => {
                    if exclusive
                        && let Ok(meta) = writer.metadata().await
                        && verify(vfs, &path, &meta).await.is_ok()
                        && let Err(error) = vfs.remove_file(&path).await
                    {
                        tracing::warn!(path = %path.display(), ?error, "cannot remove file");
                    }
                    return Err(VfsError::Io(error));
                }
            },
            None => Identity::Pending,
        };
        Ok(Self {
            path,
            probe,
            identity,
        })
    }

    /// Record the last write before closing the file. A late conflict can wait indefinitely.
    pub(crate) async fn record(
        &mut self,
        writer: &mut impl FileWriter,
        complete: bool,
    ) -> Result<(), VfsError> {
        let size = if let Identity::Local(file, version) = &mut self.identity {
            // A cancelled or failed write can still have local bytes in flight.
            if let Some(writer) = writer.local_file() {
                writer.flush().await.map_err(VfsError::Io)?;
            }
            let now = Version::from(&file.metadata().await.map_err(VfsError::Io)?);
            *version = Some(now);
            Some(now.size)
        } else {
            let meta = writer.metadata().await?;
            if meta.kind != FileKind::File || meta.size.is_none() || meta.modified.is_none() {
                return Err(VfsError::Changed(self.path.display()));
            }
            let size = meta.size;
            self.identity = Identity::Entry(meta);
            size
        };
        // A short write can be ours on failure. After success it signals another writer.
        if complete && size != Some(writer.written()) {
            self.identity = Identity::Pending;
            return Err(VfsError::Changed(self.path.display()));
        }
        Ok(())
    }

    async fn check_dir<V: Vfs<Path = P>>(&self, vfs: &V) -> Result<(), VfsError> {
        let dir = vfs.symlink_metadata(&self.probe).await?;
        if dir.kind != FileKind::Dir
            || dir.permissions.is_none_or(|mode| mode & 0o077 != 0)
            || !matches!(&self.identity, Identity::Entry(file) if file.uid == dir.uid)
        {
            return Err(VfsError::Changed(self.probe.display()));
        }
        Ok(())
    }

    /// A file kept open cannot have its inode reused. SFTP has no such proof across reconnects.
    pub(crate) async fn check<V: Vfs<Path = P>>(&self, vfs: &V) -> Result<(), VfsError> {
        if self.path != self.probe {
            self.check_dir(vfs).await?;
        }
        let expected = match &self.identity {
            Identity::Local(file, version) => {
                let meta = file.metadata().await.map_err(VfsError::Io)?;
                if version.is_some_and(|stamp| stamp != Version::from(&meta)) {
                    return Err(VfsError::Changed(self.path.display()));
                }
                Some((meta.dev(), meta.ino()))
            }
            Identity::Pending => return Err(VfsError::Changed(self.path.display())),
            Identity::Entry(meta) | Identity::Hard(meta, _) => {
                return verify(vfs, &self.path, meta).await;
            }
            Identity::Symlink(meta, text) => {
                verify(vfs, &self.path, meta).await?;
                if meta.kind != FileKind::Symlink || vfs.read_link(&self.path).await? != *text {
                    return Err(VfsError::Changed(self.path.display()));
                }
                return Ok(());
            }
        };
        let named = vfs.symlink_metadata(&self.path).await?;
        if named.kind == FileKind::File && named.inode == expected {
            Ok(())
        } else {
            Err(VfsError::Changed(self.path.display()))
        }
    }

    pub(crate) async fn remove_dir<V: Vfs<Path = P>>(&self, vfs: &V) {
        if self.path == self.probe {
            return;
        }
        let result = async {
            self.check_dir(vfs).await?;
            vfs.remove_dir(&self.probe).await
        };
        if let Err(error) = result.await
            && !matches!(error, VfsError::NotFound(..))
        {
            tracing::warn!(path = %self.probe.display(), ?error, "cannot remove staging directory");
        }
    }

    pub(crate) async fn discard<V: Vfs<Path = P>>(self, vfs: &V) -> Option<Unfinished> {
        let result = match self.check(vfs).await {
            Ok(()) => vfs.remove_file(&self.path).await,
            // Writing through either name changes both. Leave the source with its other name.
            Err(VfsError::Changed(_))
                if let Identity::Hard(original, source) = &self.identity
                    && vfs
                        .symlink_metadata(source)
                        .await
                        .is_ok_and(|m| m.same_object(original))
                    && vfs
                        .symlink_metadata(&self.path)
                        .await
                        .is_ok_and(|m| m.same_object(original)) =>
            {
                vfs.remove_file(&self.path).await
            }
            Err(error) => Err(error),
        };
        match result {
            Ok(()) => self.remove_dir(vfs).await,
            Err(VfsError::NotFound(..)) => {}
            Err(error) => {
                tracing::warn!(path = %self.path.display(), ?error, "cannot remove entry");
                if !matches!(error, VfsError::Changed(_))
                    && let Identity::Local(file, Some(version)) = self.identity
                {
                    return Some(Unfinished {
                        path: self.path.as_bytes().to_vec(),
                        file,
                        version,
                    });
                }
            }
        }
        None
    }
}

pub(crate) async fn direct<V: Vfs>(
    vfs: &V,
    target: &V::Path,
    replace: Option<&Metadata>,
) -> Result<(V::Writer, Created<V::Path>), VfsError> {
    let mut writer = vfs.create_file(target, replace).await?;
    let created = Created::file(
        vfs,
        &mut writer,
        target.clone(),
        target.clone(),
        replace.is_none(),
    )
    .await?;
    Ok((writer, created))
}

/// Cancellation waits for the reply, bounded by the job's grace. An unanswered request is
/// never permission to unlink the requested name.
pub(crate) async fn file<V: Vfs>(
    vfs: &V,
    target: &V::Path,
    private: bool,
) -> Result<(V::Writer, Created<V::Path>), VfsError> {
    loop {
        let probe = beside(target)?;
        let mut pending = Creating(Some(probe.display()));
        match vfs.create_temporary(&probe, private).await {
            Ok((mut writer, path)) => {
                let created = Created::file(vfs, &mut writer, path, probe, true).await?;
                pending.0 = None;
                return Ok((writer, created));
            }
            Err(VfsError::AlreadyExists(..)) => pending.0 = None,
            Err(error) => return Err(error),
        }
    }
}

struct Creating(Option<String>);

impl Drop for Creating {
    fn drop(&mut self) {
        if let Some(path) = &self.0 {
            tracing::warn!(path, "temporary file creation was not confirmed");
        }
    }
}

pub(crate) enum Link<'a, P> {
    Symbolic(&'a [u8]),
    Hard(&'a P, &'a Metadata),
}

pub(crate) async fn link<V: Vfs>(
    vfs: &V,
    target: &V::Path,
    link: Link<'_, V::Path>,
) -> Result<Created<V::Path>, VfsError> {
    let path = loop {
        let path = beside(target)?;
        let mut pending = Creating(Some(path.display()));
        let made = match link {
            Link::Symbolic(text) => vfs.create_symlink(text, &path).await,
            Link::Hard(source, expected) => {
                verify(vfs, source, expected).await?;
                vfs.hard_link(source, &path).await
            }
        };
        match made {
            Ok(()) => {
                pending.0 = None;
                break path;
            }
            Err(VfsError::AlreadyExists(..)) => pending.0 = None,
            Err(error) => return Err(error),
        }
    };
    let created = |identity| Created {
        probe: path.clone(),
        path: path.clone(),
        identity,
    };
    match link {
        Link::Hard(path, source) => Ok(created(Identity::Hard(source.clone(), path.clone()))),
        Link::Symbolic(text) => {
            let inspect = async || {
                let meta = vfs.symlink_metadata(&path).await?;
                Ok::<_, VfsError>(created(Identity::Symlink(meta, text.to_vec())))
            };
            match inspect().await {
                Ok(link) => Ok(link),
                Err(error) => {
                    // A transient failure still leaves a confirmed creation to clean.
                    if let Ok(link) = inspect().await {
                        link.discard(vfs).await;
                    } else {
                        tracing::warn!(path = %path.display(), ?error, "cannot inspect link");
                    }
                    Err(error)
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use std::fs;
    use std::os::unix::fs::PermissionsExt as _;

    use noc_vfs::{LocalFs, RemotePath};

    use super::*;
    use crate::testing;

    #[tokio::test]
    async fn a_file_shortened_after_the_writes_settled_cannot_be_published() {
        let tmp = tempfile::tempdir().unwrap();
        let target = tmp.path().join("target");
        let (mut writer, mut created) = file(&LocalFs, &target, true).await.unwrap();
        writer.write(b"original".to_vec()).await.unwrap();
        while writer.settle().await.unwrap() {}
        fs::write(&created.path, "new").unwrap();
        assert!(matches!(
            created.record(&mut writer, true).await,
            Err(VfsError::Changed(_))
        ));
        let path = created.path.clone();
        created.discard(&LocalFs).await;
        assert_eq!(fs::read_to_string(path).unwrap(), "new");
    }

    #[tokio::test]
    async fn a_move_keeps_an_empty_directory_that_replaced_its_probe() {
        let tmp = tempfile::tempdir().unwrap();
        let path = tmp.path().join("probe");
        fs::create_dir(&path).unwrap();
        let made = LocalFs.symlink_metadata(&path).await;
        fs::rename(&path, tmp.path().join("away")).unwrap();
        fs::create_dir(&path).unwrap();
        assert!(matches!(
            remove_probe(&LocalFs, &path, made).await,
            Err(VfsError::Changed(_))
        ));
        assert!(path.is_dir());
    }

    #[tokio::test]
    async fn a_remote_staging_directory_is_checked_again_after_publication() {
        let tmp = tempfile::tempdir().unwrap();
        let Some((_server, sftp)) = testing::sftp_server(tmp.path()).await else {
            return;
        };
        let target = RemotePath::from("file");
        let (mut writer, mut created) = file(&sftp, &target, true).await.unwrap();
        created.record(&mut writer, true).await.unwrap();
        writer.finish().await.unwrap();
        sftp.rename(&created.path, &target, false).await.unwrap();
        let path = tmp.path().join(created.probe.as_path());
        fs::rename(&path, tmp.path().join("away")).unwrap();
        fs::create_dir(&path).unwrap();
        fs::set_permissions(&path, fs::Permissions::from_mode(0o755)).unwrap();
        created.remove_dir(&sftp).await;
        assert!(path.is_dir());
        sftp.close().await.unwrap();
    }

    #[tokio::test]
    async fn a_stale_hard_link_request_leaves_no_temporary_name() {
        let tmp = tempfile::tempdir().unwrap();
        let source = tmp.path().join("source");
        fs::write(&source, "a").unwrap();
        let expected = LocalFs.symlink_metadata(&source).await.unwrap();
        fs::write(&source, "changed").unwrap();
        let hard = Link::Hard(&source, &expected);
        let result = link(&LocalFs, &tmp.path().join("target"), hard).await;
        assert!(matches!(result, Err(VfsError::Changed(_))));
        assert_eq!(testing::names(tmp.path()), ["source"]);
    }

    #[tokio::test]
    async fn cleaning_a_changed_hard_link_requires_both_names_of_the_original() {
        for replaced in [false, true] {
            let tmp = tempfile::tempdir().unwrap();
            let source = tmp.path().join("source");
            fs::write(&source, "a").unwrap();
            let expected = LocalFs.symlink_metadata(&source).await.unwrap();
            let hard = Link::Hard(&source, &expected);
            let created = link(&LocalFs, &tmp.path().join("target"), hard)
                .await
                .unwrap();
            let path = created.path.clone();
            fs::write(&source, "changed").unwrap();
            if replaced {
                fs::remove_file(&source).unwrap();
                fs::write(&source, "another").unwrap();
            }
            assert!(matches!(
                created.check(&LocalFs).await,
                Err(VfsError::Changed(_))
            ));
            created.discard(&LocalFs).await;
            assert_eq!(path.exists(), replaced);
            let remaining = if replaced { path } else { source };
            assert_eq!(fs::read_to_string(remaining).unwrap(), "changed");
        }
    }

    #[tokio::test]
    async fn a_failed_inspection_cleans_only_a_link_with_the_expected_text() {
        let tmp = tempfile::tempdir().unwrap();
        let target = tmp.path().join("link");
        let fs = testing::Racing::default();
        fs.fail_inspection.store(true, Ordering::Relaxed);
        assert!(link(&fs, &target, Link::Symbolic(b"one")).await.is_err());
        assert_eq!(testing::names(tmp.path()), Vec::<String>::new());

        let created = link(&fs, &target, Link::Symbolic(b"one")).await.unwrap();
        let path = created.path.clone();
        fs::remove_file(&path).unwrap();
        std::os::unix::fs::symlink("two", &path).unwrap();
        created.discard(&fs).await;
        assert_eq!(fs::read_link(path).unwrap(), std::path::Path::new("two"));
    }

    #[tokio::test]
    async fn a_remote_handle_detects_a_replacement_before_publication_or_cleanup() {
        let tmp = tempfile::tempdir().unwrap();
        let Some((_server, sftp)) = testing::sftp_server(tmp.path()).await else {
            return;
        };
        let target = RemotePath::from("file");
        for staged in [false, true] {
            let (mut writer, mut created) = if staged {
                file(&sftp, &target, true).await.unwrap()
            } else {
                direct(&sftp, &target, None).await.unwrap()
            };
            let path = tmp.path().join(created.path.as_path());
            writer.write(vec![1]).await.unwrap();
            fs::remove_file(&path).unwrap();
            fs::write(&path, "other contents").unwrap();
            while writer.settle().await.unwrap() {}
            created.record(&mut writer, true).await.unwrap();
            writer.finish().await.unwrap();
            assert!(matches!(
                created.check(&sftp).await,
                Err(VfsError::Changed(_))
            ));
            created.discard(&sftp).await;
            assert_eq!(fs::read_to_string(path).unwrap(), "other contents");
        }
        sftp.close().await.unwrap();
    }

    #[tokio::test]
    async fn private_files_are_protected_before_the_first_write() {
        let tmp = tempfile::tempdir().unwrap();
        let dir = tmp.path();
        let mode = |path| fs::metadata(path).unwrap().permissions().mode() & 0o777;
        let (writer, created) = file(&LocalFs, &dir.join("file"), true).await.unwrap();
        assert_eq!(mode(created.path.clone()), 0o600);
        drop(writer);
        created.discard(&LocalFs).await;
        assert_eq!(testing::names(dir), Vec::<String>::new());

        let Some((_server, sftp)) = testing::sftp_server(dir).await else {
            return;
        };
        let (mut writer, mut created) = file(&sftp, &RemotePath::from("file"), true).await.unwrap();
        assert_eq!(mode(dir.join(created.probe.as_path())), 0o700);
        assert!(dir.join(created.path.as_path()).is_file());
        created.record(&mut writer, true).await.unwrap();
        drop(writer);
        created.discard(&sftp).await;
        assert_eq!(testing::names(dir), Vec::<String>::new());
        sftp.close().await.unwrap();
    }
}
