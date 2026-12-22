use std::io;
use std::os::unix::ffi::{OsStrExt, OsStringExt};
use std::path::Path;
use std::sync::Arc;
use std::task::Poll;
use std::time::{Duration, Instant, SystemTime};

use bytes::{Bytes, BytesMut};
use futures_util::stream::FuturesUnordered;
use futures_util::{StreamExt, TryStreamExt, future, stream};
use openssh_sftp_client::error::SftpErrorKind;
use openssh_sftp_client::file::{File, OpenOptions};
use openssh_sftp_client::metadata::{MetaData, MetaDataBuilder, Permissions, RawFileType};
use openssh_sftp_client::{Error, Sftp, SftpOptions, UnixTimeStamp};
use tokio::io::{AsyncRead, AsyncSeekExt as _, AsyncWrite};

use crate::files::{Fetch, ReadPipeline};
use crate::traffic::{Counted, Traffic};
use crate::{
    Code, DirEntry, FileKind, FileReader, FileWriter, Metadata, RemotePath, Space, Vfs, VfsError,
};

/// Symlinks a listing resolves at a time, as many as the requests `sftp(1)` keeps in flight;
/// each sends two at once, a stat of its target and a read of the link.
const MAX_PENDING_STATS: usize = 64;

/// Bytes each read or write request of a file carries: what every server takes, and what
/// `sftp(1)` asks for. A server that takes less answers reads short, which the reader asks
/// again for, and the client splits writes.
const CHUNK: u32 = 32 * 1024;
/// Bytes of a file that reads and writes keep in flight: 64 requests, as `sftp(1)` does.
const IN_FLIGHT: u32 = 64 * CHUNK;

/// A remote file open for reading, with several reads in flight.
pub struct SftpReader {
    pipeline: ReadPipeline,
    metadata: Option<Metadata>,
}

impl std::fmt::Debug for SftpReader {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("SftpReader").finish_non_exhaustive()
    }
}

impl FileReader for SftpReader {
    async fn read(&mut self) -> Result<Option<Vec<u8>>, VfsError> {
        self.pipeline.read().await
    }

    fn metadata(&self) -> Option<&Metadata> {
        self.metadata.as_ref()
    }
}

/// A remote file open for writing, with several writes in flight.
#[derive(Debug)]
pub struct SftpWriter {
    file: File,
    path: RemotePath,
    /// Where the next write goes.
    offset: u64,
    /// Writes in flight, and their bytes.
    pending: FuturesUnordered<WriteFuture>,
    in_flight: u64,
    /// Bytes the server has taken.
    written: u64,
}

type WriteFuture = futures_util::future::BoxFuture<'static, (u64, Result<(), Error>)>;

impl SftpWriter {
    /// Waits for one write in flight.
    async fn settle_one(&mut self) -> Result<(), VfsError> {
        if let Some(answer) = self.pending.next().await {
            self.take(answer)?;
        }
        Ok(())
    }

    /// Sends the writes not sent yet, which go out only as they are polled, and takes the
    /// answers that have come, without waiting for more.
    async fn take_answers(&mut self) -> Result<(), VfsError> {
        future::poll_fn(|context| {
            while let Poll::Ready(Some(answer)) = self.pending.poll_next_unpin(context) {
                if let Err(err) = self.take(answer) {
                    return Poll::Ready(Err(err));
                }
            }
            Poll::Ready(Ok(()))
        })
        .await
    }

    /// Takes the server's answer to a write of `length` bytes.
    fn take(&mut self, (length, result): (u64, Result<(), Error>)) -> Result<(), VfsError> {
        self.in_flight -= length;
        result.map_err(|err| VfsError::remote(err, &self.path))?;
        self.written += length;
        Ok(())
    }
}

impl FileWriter for SftpWriter {
    async fn metadata(&mut self) -> Result<Metadata, VfsError> {
        self.file
            .metadata()
            .await
            .map(convert)
            .map_err(|error| VfsError::remote(error, &self.path))
    }

    async fn write(&mut self, data: Vec<u8>) -> Result<(), VfsError> {
        let data = Bytes::from(data);
        let mut start = 0;
        while start < data.len() {
            while self.in_flight >= u64::from(IN_FLIGHT) {
                self.settle_one().await?;
            }
            let end = data.len().min(start + CHUNK as usize);
            let part = data.slice(start..end);
            start = end;
            let mut file = self.file.clone();
            let offset = self.offset;
            let length = part.len() as u64;
            self.pending.push(Box::pin(async move {
                // `write_all` packs the data one byte at a time; this sends it as it is.
                let result = match file.seek(io::SeekFrom::Start(offset)).await {
                    Ok(_) => file.write_all_zero_copy(&mut [part]).await,
                    Err(err) => Err(Error::IOError(err)),
                };
                (length, result)
            }));
            self.offset += length;
            self.in_flight += length;
        }
        self.take_answers().await
    }

    fn written(&self) -> u64 {
        self.written
    }

    async fn settle(&mut self) -> Result<bool, VfsError> {
        if self.pending.is_empty() {
            return Ok(false);
        }
        self.settle_one().await?;
        self.take_answers().await?;
        Ok(true)
    }

    async fn set_attributes(
        &mut self,
        permissions: Option<u32>,
        modified: Option<SystemTime>,
    ) -> Result<(), VfsError> {
        while !self.pending.is_empty() {
            self.settle_one().await?;
        }
        let mut attributes = MetaDataBuilder::new();
        if let Some(mode) = permissions {
            attributes.permissions(permission_bits(mode));
        }
        if let Some(time) = modified {
            attributes.time(stamp(SystemTime::now())?, stamp(time)?);
        }
        self.file
            .set_metadata(attributes.create())
            .await
            .map_err(|err| VfsError::remote(err, &self.path))
    }

    async fn finish(mut self) -> Result<(), VfsError> {
        while !self.pending.is_empty() {
            self.settle_one().await?;
        }
        let path = self.path;
        self.file
            .close()
            .await
            .map_err(|err| VfsError::remote(err, &path))
    }
}

/// A file system on a remote host, reached through an SFTP channel.
///
/// Names must be valid UTF-8: the SFTP client refuses to send other paths, and a reply that
/// contains one ends the session.
#[derive(Debug)]
pub struct SftpFs {
    sftp: Sftp,
    traffic: Arc<Traffic>,
}

impl SftpFs {
    /// Starts an SFTP session over the pipes of an `ssh -s … sftp` process (or `sftp-server`).
    ///
    /// # Errors
    ///
    /// [`VfsError::Sftp`] if the session does not start: the pipes break, or what is at the
    /// other end does not answer as an SFTP server.
    pub async fn from_pipes<W, R>(stdin: W, stdout: R) -> Result<Self, VfsError>
    where
        W: AsyncWrite + Unpin + Send + 'static,
        R: AsyncRead + Unpin + Send + 'static,
    {
        let traffic = Traffic::new();
        let stdin = Counted::new(stdin, Arc::clone(&traffic));
        let stdout = Counted::new(stdout, Arc::clone(&traffic));
        let sftp = Sftp::new(stdin, stdout, SftpOptions::default())
            .await
            .map_err(VfsError::Sftp)?;
        Ok(Self { sftp, traffic })
    }

    /// Since when the requests that wait for the server have had no byte from it; `None` if
    /// none waits. The same instant for as long as it says nothing. A server that is slow sends
    /// something now and then; one that says nothing for long is stuck, or the connection to it
    /// is gone (ADR 0099).
    pub fn silent_since(&self) -> Option<Instant> {
        self.traffic.silent_since()
    }

    /// How long the session has been idle since the server's last answer; `None` while a
    /// request waits for it.
    pub fn idle(&self) -> Option<Duration> {
        self.traffic.idle()
    }

    /// The remote home directory: canonical form of `.`.
    ///
    /// # Errors
    ///
    /// [`VfsError::NotFound`] or [`VfsError::PermissionDenied`] if the server reports so for
    /// `.`, [`VfsError::Sftp`] for any other failure of the server or the session.
    pub async fn home(&self) -> Result<RemotePath, VfsError> {
        self.canonicalize(&RemotePath::from(".")).await
    }

    /// Closes the SFTP session. It waits for the readers and writers of its files to be
    /// dropped; drop them first.
    ///
    /// # Errors
    ///
    /// [`VfsError::Sftp`] if the session fails while it closes, such as when the pipes break.
    pub async fn close(self) -> Result<(), VfsError> {
        self.sftp.close().await.map_err(VfsError::Sftp)
    }

    /// The kind of the target of the symlink at `link`; `None` if it cannot be resolved.
    async fn target_kind(&self, link: &RemotePath) -> Result<Option<FileKind>, VfsError> {
        let mut fs = self.sftp.fs();
        match fs.metadata(link.as_path()).await {
            Ok(metadata) => Ok(Some(kind(metadata))),
            // Dangling, a loop, or an inaccessible target.
            Err(openssh_sftp_client::Error::SftpError(..)) => Ok(None),
            Err(err) => Err(VfsError::Sftp(err)),
        }
    }

    /// The target of the symlink at `link` as stored; `None` if the server does not tell it.
    async fn link_target(&self, link: &RemotePath) -> Result<Option<Vec<u8>>, VfsError> {
        let mut fs = self.sftp.fs();
        match fs.read_link(link.as_path()).await {
            Ok(target) => Ok(Some(target.into_os_string().into_vec())),
            Err(openssh_sftp_client::Error::SftpError(..)) => Ok(None),
            Err(err) => Err(VfsError::Sftp(err)),
        }
    }

    /// The error for a failure to give `path` a name: SFTP v3 has no code for a name that is
    /// taken, so a plain failure where something has that name means that.
    async fn naming_error(&self, err: Error, path: &RemotePath) -> VfsError {
        if matches!(err, Error::SftpError(SftpErrorKind::Failure, _))
            && self.symlink_metadata(path).await.is_ok()
        {
            return VfsError::AlreadyExists(path.display().into_owned(), Code::of_sftp(&err));
        }
        VfsError::remote(err, path)
    }

    /// A failed removal may have reached the server. Never roll back the last name of a file.
    async fn unlink_checked(
        &self,
        remove: &RemotePath,
        keep: &RemotePath,
        file: &Metadata,
    ) -> Result<(), VfsError> {
        // A symlink in place of a parent can make both paths lead to the only remaining name.
        let (kept, removed, kept_path, removed_path) = future::try_join4(
            self.symlink_metadata(keep),
            self.symlink_metadata(remove),
            self.canonicalize(keep),
            self.canonicalize(remove),
        )
        .await?;
        if kept != *file {
            return Err(VfsError::Changed(keep.display().into_owned()));
        }
        if removed != *file || kept_path == removed_path {
            return Err(VfsError::Changed(remove.display().into_owned()));
        }
        self.remove_file(remove).await
    }

    /// Link a file to a free name. `Some` identifies the two names for cleanup, `None` means
    /// the name was free but a rename is still needed.
    async fn link_new(
        &self,
        from: &RemotePath,
        to: &RemotePath,
        check: impl Fn() -> Result<(), VfsError> + Send,
    ) -> Result<Option<Metadata>, VfsError> {
        if self.sftp.support_hardlink()
            && let file @ Metadata {
                kind: FileKind::File,
                ..
            } = self.symlink_metadata(from).await?
        {
            if !file.can_check_file() {
                self.check_free(to).await?;
                return Err(VfsError::Changed(from.display().into_owned()));
            }
            // shortcut: SFTP has no inode or conditional unlink. Use the protocol's rename
            // once the client can send it even where the server offers posix-rename.
            check()?;
            match self.hard_link(from, to).await {
                Ok(()) => return Ok(Some(file)),
                Err(error @ VfsError::AlreadyExists(..)) => return Err(error),
                // A file system without links, or one that gives them only to the owner.
                Err(_) => {}
            }
        }
        // shortcut: a directory replaces only an empty one, but a symlink, or a file the server
        // does not link, replaces what takes the name in between; make symlinks anew if it matters.
        self.check_free(to).await?;
        Ok(None)
    }

    async fn check_free(&self, to: &RemotePath) -> Result<(), VfsError> {
        match self.symlink_metadata(to).await {
            Ok(_) => Err(VfsError::AlreadyExists(to.display().into_owned(), None)),
            Err(VfsError::NotFound(..)) => Ok(()),
            Err(error) => Err(error),
        }
    }

    /// The client uses posix-rename wherever available, which replaces an existing name.
    /// A link instead leaves the old name to remove after the new one is confirmed.
    async fn rename_or_link(
        &self,
        from: &RemotePath,
        to: &RemotePath,
        replace: bool,
        check: impl Fn() -> Result<(), VfsError> + Send + Sync,
    ) -> Result<Option<Metadata>, VfsError> {
        if !replace
            && self.sftp.support_posix_rename()
            && let Some(file) = self.link_new(from, to, &check).await?
        {
            return Ok(Some(file));
        }
        check()?;
        let result = self.sftp.fs().rename(wire_path(from), wire_path(to)).await;
        match result {
            Ok(()) => Ok(None),
            // A plain failure of posix-rename with replacement can mean another file system.
            Err(err @ Error::SftpError(SftpErrorKind::Failure, _))
                if !(replace && self.sftp.support_posix_rename()) =>
            {
                Err(self.naming_error(err, to).await)
            }
            Err(err) => Err(VfsError::remote(err, from)),
        }
    }
}

impl Vfs for SftpFs {
    type Path = RemotePath;
    type Reader = SftpReader;
    type Writer = SftpWriter;
    type Dir = RemotePath;

    async fn list_entries(&self, path: &RemotePath) -> Result<Vec<DirEntry>, VfsError> {
        let error = |err| VfsError::remote(err, path);
        let mut fs = self.sftp.fs();
        let dir_path = wire_path(path).to_owned();
        // If this future is dropped before the server replies, the task still receives the
        // handle and closes it, instead of leaking it on the server.
        let dir = tokio::spawn(async move { fs.open_dir(dir_path).await })
            .await
            .map_err(VfsError::task_failed)?
            .map_err(error)?;
        let listing: Vec<_> = dir.read_dir().try_collect().await.map_err(error)?;

        let mut entries = Vec::with_capacity(listing.len());
        for entry in listing {
            let name = entry.filename().as_os_str().as_bytes();
            if !is_entry_name(name) {
                if !matches!(name, b"." | b"..") {
                    tracing::warn!(
                        name = %String::from_utf8_lossy(name),
                        "skipping an invalid name in a directory listing"
                    );
                }
                continue;
            }
            entries.push(DirEntry {
                name: name.to_vec(),
                metadata: convert(entry.metadata()),
                target_kind: None,
                link_target: None,
            });
        }

        Ok(entries)
    }

    async fn list_dir(&self, path: &RemotePath) -> Result<Vec<DirEntry>, VfsError> {
        let mut entries = self.list_entries(path).await?;
        let links: Vec<_> = entries
            .iter()
            .enumerate()
            .filter(|(_, entry)| entry.metadata.kind == FileKind::Symlink)
            .map(|(index, entry)| (index, path.join(&entry.name)))
            .collect();
        let targets: Vec<_> = stream::iter(links)
            .map(|(index, link)| async move {
                let (kind, target) =
                    future::try_join(self.target_kind(&link), self.link_target(&link)).await?;
                Ok::<_, VfsError>((index, kind, target))
            })
            .buffer_unordered(MAX_PENDING_STATS)
            .try_collect()
            .await?;
        for (index, kind, target) in targets {
            entries[index].target_kind = kind;
            entries[index].link_target = target;
        }
        Ok(entries)
    }

    async fn metadata(&self, path: &RemotePath) -> Result<Metadata, VfsError> {
        let mut fs = self.sftp.fs();
        fs.metadata(wire_path(path))
            .await
            .map(convert)
            .map_err(|err| VfsError::remote(err, path))
    }

    async fn symlink_metadata(&self, path: &RemotePath) -> Result<Metadata, VfsError> {
        let mut fs = self.sftp.fs();
        fs.symlink_metadata(wire_path(path))
            .await
            .map(convert)
            .map_err(|err| VfsError::remote(err, path))
    }

    async fn space(&self, path: &RemotePath) -> Result<Option<Space>, VfsError> {
        if !self.sftp.support_statvfs() {
            return Ok(None);
        }
        let mut fs = self.sftp.fs();
        let stat = fs
            .statvfs(wire_path(path))
            .await
            .map_err(|err| VfsError::remote(err, path))?;
        let fragment = if stat.frsize == 0 {
            stat.bsize
        } else {
            stat.frsize
        };
        Ok(Some(Space {
            total: stat.blocks.saturating_mul(fragment),
            available: stat.bavail.saturating_mul(fragment),
        }))
    }

    async fn canonicalize(&self, path: &RemotePath) -> Result<RemotePath, VfsError> {
        let mut fs = self.sftp.fs();
        let canonical = fs
            .canonicalize(wire_path(path))
            .await
            .map_err(|err| VfsError::remote(err, path))?;
        Ok(RemotePath::new(canonical.into_os_string().into_vec()))
    }

    async fn create_dir(&self, path: &RemotePath) -> Result<(), VfsError> {
        let result = self.sftp.fs().create_dir(wire_path(path)).await;
        match result {
            Ok(()) => Ok(()),
            Err(err) => Err(self.naming_error(err, path).await),
        }
    }

    async fn remove_file(&self, path: &RemotePath) -> Result<(), VfsError> {
        let mut fs = self.sftp.fs();
        fs.remove_file(wire_path(path))
            .await
            .map_err(|err| VfsError::remote(err, path))
    }

    async fn remove_dir(&self, path: &RemotePath) -> Result<(), VfsError> {
        let mut fs = self.sftp.fs();
        fs.remove_dir(wire_path(path))
            .await
            .map_err(|err| VfsError::remote(err, path))
    }

    async fn open_dir(
        &self,
        _parent: Option<&RemotePath>,
        path: &RemotePath,
    ) -> Result<RemotePath, VfsError> {
        // shortcut: SFTP v3 removes only by path, so a directory swapped for a symlink after
        // this look has its removals go where the symlink leads; use handles once SFTP has them.
        if self.symlink_metadata(path).await?.kind != FileKind::Dir {
            return Err(VfsError::Io(io::ErrorKind::NotADirectory.into()));
        }
        Ok(path.clone())
    }

    async fn remove_in(
        &self,
        _dir: &RemotePath,
        path: &RemotePath,
        is_dir: bool,
    ) -> Result<(), VfsError> {
        if is_dir {
            self.remove_dir(path).await
        } else {
            self.remove_file(path).await
        }
    }

    async fn open_file_in(
        &self,
        _dir: &RemotePath,
        path: &RemotePath,
    ) -> Result<SftpReader, VfsError> {
        self.open_regular_file(path).await
    }

    async fn open_regular_file(&self, path: &RemotePath) -> Result<SftpReader, VfsError> {
        // shortcut: OpenSSH's server opens a FIFO that took the name with a blocking open(2), and
        // serves nothing else until a writer comes; look at the name first if that matters.
        self.reader(path, 0..u64::MAX, true).await
    }

    async fn set_dir_attributes(
        &self,
        _dir: &RemotePath,
        path: &RemotePath,
        permissions: Option<u32>,
        modified: Option<SystemTime>,
    ) -> Result<(), VfsError> {
        let mut attributes = MetaDataBuilder::new();
        if let Some(mode) = permissions {
            attributes.permissions(permission_bits(mode));
        }
        if let Some(time) = modified {
            attributes.time(stamp(SystemTime::now())?, stamp(time)?);
        }
        let mut fs = self.sftp.fs();
        fs.set_metadata(wire_path(path), attributes.create())
            .await
            .map_err(|err| VfsError::remote(err, path))
    }

    async fn read_link_in(
        &self,
        _dir: &RemotePath,
        path: &RemotePath,
    ) -> Result<Vec<u8>, VfsError> {
        self.read_link(path).await
    }

    async fn symlink_metadata_in(
        &self,
        _dir: &RemotePath,
        path: &RemotePath,
    ) -> Result<Metadata, VfsError> {
        self.symlink_metadata(path).await
    }

    async fn rename(
        &self,
        from: &RemotePath,
        to: &RemotePath,
        replace: bool,
    ) -> Result<(), VfsError> {
        let Some(file) = self.rename_or_link(from, to, replace, || Ok(())).await? else {
            return Ok(());
        };
        let removed = self.unlink_checked(from, to, &file).await;
        if let Err(error) = &removed
            && !matches!(error, VfsError::Changed(_) | VfsError::NotFound(..))
            && let Err(error) = self.unlink_checked(to, from, &file).await
        {
            tracing::warn!(path = %to.display(), ?error, "cannot roll back hard link");
        }
        removed
    }

    async fn publish_file(
        &self,
        from: &RemotePath,
        to: &RemotePath,
        check: impl Fn() -> Result<(), VfsError> + Send + Sync,
        published: impl FnOnce() + Send,
    ) -> Result<(), VfsError> {
        let linked = self.rename_or_link(from, to, false, check).await?;
        published();
        if let Some(file) = linked
            && let Err(error) = self.unlink_checked(from, to, &file).await
        {
            tracing::warn!(path = %from.display(), ?error, "cannot remove temporary name");
        }
        Ok(())
    }

    async fn read_link(&self, path: &RemotePath) -> Result<Vec<u8>, VfsError> {
        let mut fs = self.sftp.fs();
        fs.read_link(wire_path(path))
            .await
            .map(|target| target.into_os_string().into_vec())
            .map_err(|err| VfsError::remote(err, path))
    }

    async fn create_symlink(&self, target: &[u8], path: &RemotePath) -> Result<(), VfsError> {
        // The client sends only UTF-8 paths; others it would refuse anyway.
        let target = RemotePath::from(target);
        let result = self
            .sftp
            .fs()
            .symlink(target.as_path(), wire_path(path))
            .await;
        match result {
            Ok(()) => Ok(()),
            Err(err) => Err(self.naming_error(err, path).await),
        }
    }

    async fn hard_link(&self, from: &RemotePath, to: &RemotePath) -> Result<(), VfsError> {
        if !self.sftp.support_hardlink() {
            return Err(VfsError::Unsupported(to.display().into_owned()));
        }
        let linked = self
            .sftp
            .fs()
            .hard_link(wire_path(from), wire_path(to))
            .await;
        match linked {
            Ok(()) => Ok(()),
            Err(err) => Err(self.naming_error(err, to).await),
        }
    }

    async fn open_file_range(
        &self,
        path: &RemotePath,
        offset: u64,
        length: u64,
    ) -> Result<SftpReader, VfsError> {
        self.reader(path, offset..offset.saturating_add(length), false)
            .await
    }

    async fn create_file(
        &self,
        path: &RemotePath,
        replace: Option<&Metadata>,
    ) -> Result<SftpWriter, VfsError> {
        let mut options = self.sftp.options();
        // The client requires read access for FSTAT, even on a handle opened for writing.
        options.read(true).write(true).create_new(replace.is_none());
        let mut file = match open(options, path).await {
            Ok(file) => file,
            Err(error) if replace.is_some() => return Err(VfsError::remote(error, path)),
            Err(err) => return Err(self.naming_error(err, path).await),
        };
        if let Some(expected) = replace {
            let error = |error| VfsError::remote(error, path);
            let opened = convert(file.metadata().await.map_err(error)?);
            if opened.kind != FileKind::File
                || opened != *expected
                || self.symlink_metadata(path).await? != opened
            {
                return Err(VfsError::Changed(path.display().into_owned()));
            }
            file.set_len(0).await.map_err(error)?;
        }
        Ok(SftpWriter {
            file,
            path: path.clone(),
            offset: 0,
            pending: FuturesUnordered::new(),
            in_flight: 0,
            written: 0,
        })
    }

    async fn create_temporary(
        &self,
        path: &RemotePath,
        private: bool,
    ) -> Result<(SftpWriter, RemotePath), VfsError> {
        if !private {
            return Ok((self.create_file(path, None).await?, path.clone()));
        }
        // The client's OPEN sends no mode. Tightening it after OPEN would leave a readable handle.
        let created = self
            .sftp
            .fs()
            .dir_builder()
            .permissions(permission_bits(0o700))
            .create(wire_path(path))
            .await;
        if let Err(error) = created {
            return Err(self.naming_error(error, path).await);
        }
        let dir = self.symlink_metadata(path).await?;
        if dir.kind != FileKind::Dir || dir.permissions.is_none_or(|mode| mode & 0o077 != 0) {
            return Err(VfsError::Changed(path.display().into_owned()));
        }
        let file = path.join(b"data");
        let mut writer = match self.create_file(&file, None).await {
            Ok(writer) => writer,
            Err(VfsError::AlreadyExists(..)) => {
                return Err(VfsError::Changed(file.display().into_owned()));
            }
            Err(error) => {
                if self
                    .symlink_metadata(path)
                    .await
                    .is_ok_and(|now| now == dir)
                    && let Err(error) = self.remove_dir(path).await
                {
                    tracing::warn!(path = %path.display(), ?error, "cannot remove directory");
                }
                return Err(error);
            }
        };
        // OPEN follows directory links. Recheck the directory and its child before sending data.
        let now = self.symlink_metadata(path).await?;
        let opened = writer.metadata().await?;
        if now.kind != FileKind::Dir
            || now.permissions != dir.permissions
            || now.uid != dir.uid
            || now.gid != dir.gid
            || opened.uid != dir.uid
            || self.symlink_metadata(&file).await? != opened
        {
            return Err(VfsError::Changed(file.display().into_owned()));
        }
        Ok((writer, file))
    }
}

impl SftpFs {
    async fn reader(
        &self,
        path: &RemotePath,
        range: std::ops::Range<u64>,
        regular: bool,
    ) -> Result<SftpReader, VfsError> {
        let mut options = self.sftp.options();
        options.read(true);
        let mut file = open(options, path)
            .await
            .map_err(|err| VfsError::remote(err, path))?;
        let metadata = if regular {
            let opened = convert(
                file.metadata()
                    .await
                    .map_err(|err| VfsError::remote(err, path))?,
            );
            if opened.kind != FileKind::File {
                return Err(VfsError::Changed(path.display().into_owned()));
            }
            Some(opened)
        } else {
            None
        };
        let fetch: Fetch = Box::new(move |offset, length| {
            let mut file = file.clone();
            Box::pin(async move {
                file.seek(io::SeekFrom::Start(offset))
                    .await
                    .map_err(VfsError::Io)?;
                let data = file
                    .read(length, BytesMut::with_capacity(length as usize))
                    .await
                    .map_err(VfsError::Sftp)?;
                Ok(data.map(Vec::from))
            })
        });
        let depth = usize::try_from(IN_FLIGHT / CHUNK).unwrap_or(1);
        Ok(SftpReader {
            pipeline: ReadPipeline::new(fetch, range, CHUNK, depth),
            metadata,
        })
    }
}

/// The permission bits of `mode`, the lower twelve.
fn permission_bits(mode: u32) -> Permissions {
    Permissions::from(u16::try_from(mode & 0o7777).unwrap_or_else(|_| unreachable!()))
}

/// `time` as SFTP keeps it: whole seconds from 1970 to 2106.
fn stamp(time: SystemTime) -> Result<UnixTimeStamp, VfsError> {
    UnixTimeStamp::new(time)
        .map_err(|err| VfsError::Io(io::Error::new(io::ErrorKind::InvalidInput, err)))
}

/// Opens a file in a task of its own, so that if the caller drops the future before the
/// server answers, the task still receives the handle and closes it, instead of leaking it
/// on the server.
async fn open(options: OpenOptions, path: &RemotePath) -> Result<File, Error> {
    let path = wire_path(path).to_owned();
    match tokio::spawn(async move { options.open(path).await }).await {
        Ok(result) => result,
        Err(err) => Err(Error::IOError(io::Error::other(err))),
    }
}

/// Whether a name from the server names an entry of the directory: not `.` or `..`, and nothing
/// that, joined to the directory's path, could point elsewhere (the empty name, `/`, NUL).
fn is_entry_name(name: &[u8]) -> bool {
    !matches!(name, b"" | b"." | b"..") && !name.contains(&b'/') && !name.contains(&0)
}

/// The path to send for `path`: servers know the home directory as `.`, not as the empty path.
fn wire_path(path: &RemotePath) -> &Path {
    if path.as_bytes().is_empty() {
        Path::new(".")
    } else {
        path.as_path()
    }
}

fn convert(metadata: MetaData) -> Metadata {
    Metadata {
        kind: kind(metadata),
        size: metadata.len(),
        permissions: metadata
            .permissions()
            .map(|permissions| permissions.as_raw().bits() & 0o7777),
        modified: metadata.modified().map(UnixTimeStamp::as_system_time),
        uid: metadata.uid(),
        gid: metadata.gid(),
        // SFTP v3 has none.
        inode: None,
    }
}

fn kind(metadata: MetaData) -> FileKind {
    let Some(file_type) = metadata.file_type() else {
        return FileKind::Unknown;
    };
    match file_type.as_raw() {
        RawFileType::RegularFile => FileKind::File,
        RawFileType::Directory => FileKind::Dir,
        RawFileType::Symlink => FileKind::Symlink,
        RawFileType::FIFO => FileKind::Fifo,
        RawFileType::Socket => FileKind::Socket,
        RawFileType::BlockDevice => FileKind::BlockDevice,
        RawFileType::CharacterDevice => FileKind::CharDevice,
    }
}

#[cfg(test)]
mod tests {
    use std::assert_matches;
    use std::os::unix::fs::PermissionsExt as _;
    use std::path::PathBuf;
    use std::process::Stdio;
    use std::time::{Duration, SystemTime};

    use openssh_sftp_client::metadata::{MetaDataBuilder, Permissions};
    use tokio::process::{Child, ChildStdout, Command};

    use super::*;
    use crate::{LocalFs, fixture};

    /// `$SFTP_SERVER`, or the first `sftp-server` found in the usual places.
    fn sftp_server() -> Option<PathBuf> {
        if let Some(program) = std::env::var_os("SFTP_SERVER").filter(|p| !p.is_empty()) {
            return Some(program.into());
        }
        let found = [
            "/usr/libexec/sftp-server",
            "/usr/lib/openssh/sftp-server",
            "/usr/libexec/openssh/sftp-server",
            "/usr/lib/ssh/sftp-server",
        ]
        .into_iter()
        .map(PathBuf::from)
        .find(|path| path.exists());
        if found.is_none() {
            eprintln!("note: sftp-server not found, skipping; set SFTP_SERVER to its path");
        }
        found
    }

    /// A local `sftp-server` that starts in `dir`, and a session with it over pipes.
    struct Server {
        child: Child,
        fs: SftpFs,
    }

    impl Server {
        async fn start(dir: &Path) -> Option<Self> {
            let mut command = Command::new(sftp_server()?);
            command.arg("-e").arg("-d").arg(dir);
            Some(Self::connect(command).await)
        }

        /// Like [`Server::start`], but the server may have at most `limit` open files.
        async fn start_with_fd_limit(dir: &Path, limit: u32) -> Option<Self> {
            let mut command = Command::new("/bin/sh");
            command
                .arg("-c")
                .arg(r#"ulimit -n "$1" && exec "$2" -e -d "$3""#)
                .arg("sh")
                .arg(limit.to_string())
                .arg(sftp_server()?)
                .arg(dir);
            Some(Self::connect(command).await)
        }

        /// A server that refuses to write files beyond `blocks` of what the shell's `ulimit -f`
        /// counts in: 1 KiB, or 512 bytes in some shells.
        async fn start_with_file_limit(dir: &Path, blocks: u32) -> Option<Self> {
            let mut command = Command::new("/bin/sh");
            command
                .arg("-c")
                // Without the trap, the signal for a file too big ends the server.
                .arg(r#"trap '' XFSZ; ulimit -f "$1" && exec "$2" -e -d "$3""#)
                .arg("sh")
                .arg(blocks.to_string())
                .arg(sftp_server()?)
                .arg(dir);
            Some(Self::connect(command).await)
        }

        async fn connect(mut command: Command) -> Self {
            let mut child = command
                .stdin(Stdio::piped())
                .stdout(Stdio::piped())
                .stderr(Stdio::null())
                .kill_on_drop(true)
                .spawn()
                .unwrap();
            let stdin = child.stdin.take().unwrap();
            let stdout = child.stdout.take().unwrap();
            let fs = SftpFs::from_pipes(stdin, stdout).await.unwrap();
            Self { child, fs }
        }

        /// Closes the session; the server exits when its input ends.
        async fn stop(self) {
            let Self { mut child, fs } = self;
            fs.close().await.unwrap();
            let status = tokio::time::timeout(Duration::from_secs(10), child.wait())
                .await
                .unwrap()
                .unwrap();
            assert!(status.success(), "{status}");
        }
    }

    fn remote(path: &Path) -> RemotePath {
        RemotePath::new(path.as_os_str().as_bytes())
    }

    async fn signal(child: &Child, signal: &str) {
        let pid = child.id().unwrap().to_string();
        let status = Command::new("kill").args([signal, &pid]).status();
        assert!(status.await.unwrap().success());
    }

    #[tokio::test]
    async fn a_request_waits_in_silence_while_the_server_says_nothing() {
        let dir = tempfile::tempdir().unwrap();
        let Some(server) = Server::start(dir.path()).await else {
            return;
        };
        let path = RemotePath::from(".");
        server.fs.metadata(&path).await.unwrap();
        assert_eq!(server.fs.silent_since(), None, "all answered");

        signal(&server.child, "-STOP").await;
        let silent = async {
            tokio::time::sleep(Duration::from_millis(200)).await;
            let silence = server.fs.silent_since().map(|since| since.elapsed());
            signal(&server.child, "-CONT").await;
            silence
        };
        let (metadata, silence) = tokio::join!(server.fs.metadata(&path), silent);
        assert!(metadata.is_ok(), "{metadata:?}");
        let silence = silence.expect("the request waited");
        assert!(silence >= Duration::from_millis(100), "{silence:?}");
        assert_eq!(
            server.fs.silent_since(),
            None,
            "answered once the server went on"
        );
        server.stop().await;
    }

    #[tokio::test]
    async fn lists_a_directory() {
        let dir = fixture::tree();
        let Some(server) = Server::start(dir.path()).await else {
            return;
        };
        let root = std::fs::canonicalize(dir.path()).unwrap();

        let plain = server.fs.list_entries(&remote(&root)).await.unwrap();
        let link = fixture::entry(&plain, "link-dir");
        assert_eq!(link.metadata.kind, FileKind::Symlink);
        assert_eq!((link.target_kind, &link.link_target), (None, &None));
        let entries = server.fs.list_dir(&remote(&root)).await.unwrap();
        fixture::check_tree(&entries, &root);
        let entries = server.fs.list_dir(&RemotePath::default()).await.unwrap();
        fixture::check_tree(&entries, &root);
        let entries = server.fs.list_dir(&remote(dir.path())).await.unwrap();
        fixture::check_tree(&entries, &root);

        for path in ["dir", "link-dir", "./link-dir/"] {
            assert_eq!(
                fixture::names(&server.fs, &RemotePath::from(path)).await,
                ["inner.txt"],
                "{path}"
            );
        }
        server.stop().await;
    }

    #[tokio::test]
    async fn lists_special_files() {
        let dir = fixture::special_files();
        let Some(server) = Server::start(dir.path()).await else {
            return;
        };
        let entries = server.fs.list_dir(&RemotePath::default()).await.unwrap();
        fixture::check_special_files(&entries);
        server.stop().await;
    }

    #[tokio::test]
    async fn metadata_follows_symlinks() {
        let dir = fixture::tree();
        let Some(server) = Server::start(dir.path()).await else {
            return;
        };
        let root = std::fs::canonicalize(dir.path()).unwrap();

        let file = server.fs.metadata(&"link-file".into()).await.unwrap();
        assert_eq!(file.kind, FileKind::File);
        assert_eq!(file.size, Some(5));
        assert_eq!(file.permissions, Some(0o640));
        let sub = server.fs.metadata(&"link-dir".into()).await.unwrap();
        assert_eq!(sub.kind, FileKind::Dir);
        let home = server.fs.metadata(&RemotePath::default()).await.unwrap();
        assert_eq!(home.kind, FileKind::Dir);
        let sub = server
            .fs
            .metadata(&remote(&root.join("dir")))
            .await
            .unwrap();
        assert_eq!(sub.kind, FileKind::Dir);

        let err = server.fs.metadata(&"dangling".into()).await.unwrap_err();
        assert_matches!(&err, VfsError::NotFound(p, _) if p == "dangling");
        server.stop().await;
    }

    #[tokio::test]
    async fn changes_entries() {
        let dir = tempfile::tempdir().unwrap();
        let Some(server) = Server::start(dir.path()).await else {
            return;
        };
        assert!(server.fs.sftp.support_posix_rename(), "OpenSSH has it");
        fixture::check_changes(&server.fs, dir.path(), |name: &str| RemotePath::from(name)).await;
        server.stop().await;
    }

    #[tokio::test]
    async fn opens_directories_to_remove_in() {
        let dir = tempfile::tempdir().unwrap();
        let Some(server) = Server::start(dir.path()).await else {
            return;
        };
        fixture::check_open_dirs(&server.fs, dir.path(), |name: &str| RemotePath::from(name)).await;
        server.stop().await;
    }

    #[tokio::test]
    async fn a_rename_that_fails_to_replace_tells_of_no_taken_name() {
        let dir = tempfile::tempdir().unwrap();
        let Some(server) = Server::start(dir.path()).await else {
            return;
        };
        std::fs::write(dir.path().join("file"), "data").unwrap();
        std::fs::create_dir(dir.path().join("dir")).unwrap();
        let (file, sub) = (RemotePath::from("file"), RemotePath::from("dir"));
        // A plain failure of posix-rename, as across file systems.
        let err = server.fs.rename(&file, &sub, true).await.unwrap_err();
        assert!(err.is_cross_device(), "{err:?}");
        let err = server.fs.rename(&file, &sub, false).await.unwrap_err();
        assert_matches!(err, VfsError::AlreadyExists(..));
        assert!(dir.path().join("file").is_file());
        assert!(dir.path().join("dir").is_dir());
        server.stop().await;
    }

    #[tokio::test]
    async fn a_file_goes_to_a_free_name_as_a_link() {
        let dir = tempfile::tempdir().unwrap();
        let Some(server) = Server::start(dir.path()).await else {
            return;
        };
        assert!(server.fs.sftp.support_hardlink(), "OpenSSH has it");
        std::fs::write(dir.path().join("file"), "data").unwrap();
        std::fs::create_dir(dir.path().join("dir")).unwrap();
        let (file, moved) = (RemotePath::from("file"), RemotePath::from("moved"));
        server.fs.rename(&file, &moved, false).await.unwrap();
        assert!(!dir.path().join("file").exists());
        let moved = std::fs::read_to_string(dir.path().join("moved")).unwrap();
        assert_eq!(moved, "data");
        // A directory takes no link: it is still to rename.
        let (sub, other) = (RemotePath::from("dir"), RemotePath::from("other"));
        assert!(
            server
                .fs
                .link_new(&sub, &other, || Ok(()))
                .await
                .unwrap()
                .is_none()
        );
        assert!(dir.path().join("dir").is_dir());
        server.stop().await;
    }

    #[tokio::test]
    async fn publication_confirms_the_new_name_before_removing_the_old_one() {
        let dir = tempfile::tempdir().unwrap();
        let Some(server) = Server::start(dir.path()).await else {
            return;
        };
        let old = dir.path().join("old");
        let new = dir.path().join("new");
        std::fs::write(&old, "edit").unwrap();
        let stop = || Err(VfsError::Io(io::ErrorKind::Interrupted.into()));
        let stopped = server
            .fs
            .publish_file(&"old".into(), &"new".into(), stop, || panic!("published"))
            .await;
        assert_matches!(stopped, Err(VfsError::Io(e)) if e.kind() == io::ErrorKind::Interrupted);
        assert!(!new.exists());
        let published = || {
            assert_eq!(std::fs::read(&new).unwrap(), b"edit");
            std::fs::remove_file(&old).unwrap();
            std::fs::write(&old, "another").unwrap();
        };
        server
            .fs
            .publish_file(&"old".into(), &"new".into(), || Ok(()), published)
            .await
            .unwrap();
        assert_eq!(std::fs::read(&old).unwrap(), b"another");
        assert_eq!(std::fs::read(&new).unwrap(), b"edit");
        server.stop().await;
    }

    #[tokio::test]
    async fn cleanup_of_a_link_checks_both_names_even_on_rollback() {
        let dir = tempfile::tempdir().unwrap();
        let Some(server) = Server::start(dir.path()).await else {
            return;
        };
        let old = RemotePath::from("old");
        let new = RemotePath::from("new");
        let path = |name: &RemotePath| dir.path().join(name.as_path());
        std::fs::write(path(&old), "original").unwrap();
        let file = server.fs.symlink_metadata(&old).await.unwrap();
        std::fs::hard_link(path(&old), path(&new)).unwrap();
        // The server removed the old name, but the client did not get the reply.
        std::fs::remove_file(path(&old)).unwrap();
        assert_matches!(
            server.fs.unlink_checked(&new, &old, &file).await,
            Err(VfsError::NotFound(..))
        );
        std::fs::write(path(&old), "other").unwrap();
        for (remove, keep) in [(&new, &old), (&old, &new)] {
            assert_matches!(
                server.fs.unlink_checked(remove, keep, &file).await,
                Err(VfsError::Changed(_))
            );
        }
        assert_eq!(std::fs::read(path(&new)).unwrap(), b"original");
        assert_eq!(std::fs::read(path(&old)).unwrap(), b"other");
        server.stop().await;
    }

    #[tokio::test]
    async fn a_replaced_parent_cannot_turn_link_cleanup_into_removing_the_last_name() {
        let dir = tempfile::tempdir().unwrap();
        let Some(server) = Server::start(dir.path()).await else {
            return;
        };
        let src = dir.path().join("src");
        let dst = dir.path().join("dst");
        std::fs::create_dir(&src).unwrap();
        std::fs::create_dir(&dst).unwrap();
        std::fs::write(src.join("file"), "original").unwrap();
        let old = RemotePath::from("src/file");
        let new = RemotePath::from("dst/file");
        let file = server
            .fs
            .link_new(&old, &new, || Ok(()))
            .await
            .unwrap()
            .unwrap();
        std::fs::remove_file(dst.join("file")).unwrap();
        std::fs::remove_dir(&dst).unwrap();
        std::os::unix::fs::symlink(&src, &dst).unwrap();
        for (remove, keep) in [(&old, &new), (&new, &old)] {
            assert_matches!(
                server.fs.unlink_checked(remove, keep, &file).await,
                Err(VfsError::Changed(_))
            );
        }
        assert_eq!(std::fs::read(src.join("file")).unwrap(), b"original");
        server.stop().await;
    }

    #[tokio::test]
    async fn a_link_goes_again_if_the_old_name_stays() {
        let dir = tempfile::tempdir().unwrap();
        let src = dir.path().join("src");
        std::fs::create_dir(&src).unwrap();
        std::fs::write(src.join("file"), "data").unwrap();
        // Linked from, but nothing goes from it.
        std::fs::set_permissions(&src, std::fs::Permissions::from_mode(0o555)).unwrap();
        let root = std::fs::write(src.join("probe"), "").is_ok();
        let server = if root {
            None
        } else {
            Server::start(dir.path()).await
        };
        if let Some(server) = server {
            let from = RemotePath::from("src/file");
            let err = server.fs.rename(&from, &"moved".into(), false).await;
            assert_matches!(err, Err(VfsError::PermissionDenied(..)));
            assert_eq!(std::fs::read_to_string(src.join("file")).unwrap(), "data");
            assert!(!dir.path().join("moved").exists());
            server.stop().await;
        }
        std::fs::set_permissions(&src, std::fs::Permissions::from_mode(0o755)).unwrap();
    }

    #[tokio::test]
    async fn makes_and_reads_links() {
        let dir = tempfile::tempdir().unwrap();
        let Some(server) = Server::start(dir.path()).await else {
            return;
        };
        fixture::check_links(&server.fs, dir.path(), |name: &str| RemotePath::from(name)).await;
        server.stop().await;
    }

    #[tokio::test]
    async fn writes_and_reads_files() {
        let dir = tempfile::tempdir().unwrap();
        let Some(server) = Server::start(dir.path()).await else {
            return;
        };
        fixture::check_files(&server.fs, dir.path(), |name: &str| RemotePath::from(name)).await;
        server.stop().await;
    }

    #[tokio::test]
    async fn reads_a_range_from_the_middle_of_a_file() {
        let dir = tempfile::tempdir().unwrap();
        // More than the reads in flight hold.
        let size = 2 * IN_FLIGHT as usize + 17;
        let data = fixture::pattern(size);
        std::fs::write(dir.path().join("big"), &data).unwrap();
        let Some(server) = Server::start(dir.path()).await else {
            return;
        };
        let big = RemotePath::from("big");
        let chunk = CHUNK as usize;
        // Within a chunk, on and off the chunks, and more than the reads in flight.
        for (offset, length) in [
            (size / 2, 1),
            (size / 2, chunk),
            (3 * chunk, 8 * chunk),
            (5 * chunk + 3, 8 * chunk + 5),
            (chunk - 1, IN_FLIGHT as usize + 2),
            (0, size),
        ] {
            let read = fixture::read_range(&server.fs, &big, offset as u64, length as u64);
            assert!(
                read.await.unwrap() == data[offset..offset + length],
                "{length} from {offset}"
            );
        }
        let mut reader = server.fs.open_file_range(&big, 7, 0).await.unwrap();
        assert!(reader.read().await.unwrap().is_none(), "no bytes");
        drop(reader);
        server.stop().await;
    }

    #[tokio::test]
    async fn a_range_past_the_end_reads_what_there_is() {
        let dir = tempfile::tempdir().unwrap();
        let size = 5 * CHUNK as usize + 17;
        let data = fixture::pattern(size);
        std::fs::write(dir.path().join("file"), &data).unwrap();
        let Some(server) = Server::start(dir.path()).await else {
            return;
        };
        let file = RemotePath::from("file");
        for (offset, length) in [
            (0, size as u64 + 1),
            (size - 9, 100),
            (2 * CHUNK as usize + 5, u64::from(IN_FLIGHT)),
            (5, u64::MAX),
            (size, 100),
            (size + 5, 100),
        ] {
            let rest = data.get(offset..).unwrap_or_default();
            let read = fixture::read_range(&server.fs, &file, offset as u64, length);
            assert!(read.await.unwrap() == rest, "{length} from {offset}");
        }
        server.stop().await;
    }

    #[tokio::test]
    async fn writes_go_out_at_once_and_count_once_taken() {
        let dir = tempfile::tempdir().unwrap();
        let Some(server) = Server::start(dir.path()).await else {
            return;
        };
        let name = RemotePath::from("new");
        let mut writer = server.fs.create_file(&name, None).await.unwrap();
        // Far less than the writes kept in flight, so nothing waits for room: they go out all
        // the same, with nothing more asked of the writer.
        writer.write(vec![7; 100_000]).await.unwrap();
        let on_disk = dir.path().join("new");
        let mut tries = 0;
        while std::fs::metadata(&on_disk).unwrap().len() < 100_000 {
            assert!(tries < 500, "never sent");
            tries += 1;
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
        // They count as the writer takes the answers.
        assert!(writer.written() < 100_000, "not before");
        while writer.settle().await.unwrap() {}
        assert_eq!(writer.written(), 100_000);
        writer.finish().await.unwrap();
        server.stop().await;
    }

    #[tokio::test]
    async fn writes_refused_do_not_count() {
        let dir = tempfile::tempdir().unwrap();
        let Some(server) = Server::start_with_file_limit(dir.path(), 64).await else {
            return;
        };
        let name = RemotePath::from("new");
        let mut writer = server.fs.create_file(&name, None).await.unwrap();
        writer.write(vec![7; 300_000]).await.unwrap();
        // Writes beyond 64 KiB, or 32 in some shells, fail, and those before do not.
        let mut refused = 0;
        loop {
            match writer.settle().await {
                Ok(true) => {}
                Ok(false) => break,
                Err(_) => refused += 1,
            }
        }
        assert!(refused > 0);
        let on_disk = std::fs::metadata(dir.path().join("new")).unwrap().len();
        assert!(on_disk > 0 && on_disk < 300_000, "{on_disk}");
        assert_eq!(writer.written(), on_disk);
        drop(writer);
        server.stop().await;
    }

    #[tokio::test]
    async fn dropped_files_close_their_handles() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join("big"), fixture::pattern(4 * 1024 * 1024)).unwrap();
        // Every open file holds a descriptor in the server, so leaked handles soon make
        // `open` fail for good.
        let Some(server) = Server::start_with_fd_limit(dir.path(), 16).await else {
            return;
        };
        let big = RemotePath::from("big");
        for round in 0..40 {
            // Dropped while opening, after a read with more in flight, and while writing.
            let mut opening = Box::pin(server.fs.open_file(&big));
            assert!(futures_util::poll!(opening.as_mut()).is_pending());
            drop(opening);
            let mut reader = server.fs.open_file(&big).await.unwrap();
            assert!(reader.read().await.unwrap().is_some());
            drop(reader);
            let name = RemotePath::from(format!("new-{round}").as_str());
            let mut writer = server.fs.create_file(&name, None).await.unwrap();
            writer.write(vec![1; 1024 * 1024]).await.unwrap();
            drop(writer);
        }
        let mut attempts = 0;
        loop {
            match server.fs.open_file(&big).await {
                Ok(_) => break,
                Err(err) if attempts == 100 => panic!("handles leaked: {err:?}"),
                Err(_) => {
                    attempts += 1;
                    tokio::time::sleep(Duration::from_millis(10)).await;
                }
            }
        }
        server.stop().await;
    }

    #[tokio::test]
    async fn sets_attributes() {
        let dir = tempfile::tempdir().unwrap();
        let Some(server) = Server::start(dir.path()).await else {
            return;
        };
        fixture::check_attributes(&server.fs, dir.path(), |name: &str| RemotePath::from(name))
            .await;
        let before_1970 = SystemTime::UNIX_EPOCH - Duration::from_secs(1);
        let mut writer = server.fs.create_file(&"old".into(), None).await.unwrap();
        let err = writer
            .set_attributes(None, Some(before_1970))
            .await
            .unwrap_err();
        assert_matches!(&err, VfsError::Io(e) if e.kind() == io::ErrorKind::InvalidInput);
        writer.finish().await.unwrap();
        server.stop().await;
    }

    #[tokio::test]
    async fn symlink_metadata_does_not_follow() {
        let dir = fixture::tree();
        let Some(server) = Server::start(dir.path()).await else {
            return;
        };
        for name in ["link-dir", "link-file", "dangling"] {
            let link = server.fs.symlink_metadata(&name.into()).await.unwrap();
            assert_eq!(link.kind, FileKind::Symlink, "{name}");
        }
        let file = server
            .fs
            .symlink_metadata(&"file.txt".into())
            .await
            .unwrap();
        assert_eq!(file.kind, FileKind::File);
        server.stop().await;
    }

    #[tokio::test]
    async fn home_is_the_start_directory() {
        let dir = fixture::tree();
        let Some(server) = Server::start(dir.path()).await else {
            return;
        };
        let root = std::fs::canonicalize(dir.path()).unwrap();
        assert_eq!(server.fs.home().await.unwrap(), remote(&root));
        server.stop().await;
    }

    #[tokio::test]
    async fn tells_the_space_of_the_file_system() {
        let dir = fixture::tree();
        let Some(server) = Server::start(dir.path()).await else {
            return;
        };
        let local = LocalFs.space(&dir.path().to_path_buf()).await.unwrap();
        let space = server.fs.space(&remote(&dir.path().join("dir"))).await;
        let space = space.unwrap().expect("sftp-server has statvfs@openssh.com");
        let local = local.expect("the local space");
        assert_eq!(space.total, local.total, "the same file system");
        assert!(space.available <= space.total, "{space:?}");
        assert!(server.fs.space(&"".into()).await.unwrap().is_some(), "home");

        let err = server.fs.space(&"missing".into()).await.unwrap_err();
        assert_matches!(err, VfsError::NotFound(..));
        server.stop().await;
    }

    #[tokio::test]
    async fn canonicalizes() {
        let dir = fixture::tree();
        let Some(server) = Server::start(dir.path()).await else {
            return;
        };
        let root = std::fs::canonicalize(dir.path()).unwrap();
        let canonicalize = async |path: &str| server.fs.canonicalize(&path.into()).await;

        assert_eq!(canonicalize("").await.unwrap(), remote(&root));
        assert_eq!(
            canonicalize("link-dir").await.unwrap(),
            remote(&root.join("dir"))
        );
        assert_eq!(
            canonicalize("dir/../link-file").await.unwrap(),
            remote(&root.join("file.txt"))
        );
        assert_eq!(
            server.fs.canonicalize(&remote(dir.path())).await.unwrap(),
            remote(&root)
        );
        // Unlike the local file system, sftp-server accepts a missing last component.
        assert_eq!(
            canonicalize("missing").await.unwrap(),
            remote(&root.join("missing"))
        );
        server.stop().await;
    }

    #[tokio::test]
    async fn reports_errors() {
        let dir = fixture::tree();
        let locked = fixture::LockedDir::new(dir.path());
        let Some(server) = Server::start(dir.path()).await else {
            return;
        };

        let err = server.fs.list_dir(&"missing".into()).await.unwrap_err();
        assert_matches!(&err, VfsError::NotFound(p, _) if p == "missing");
        let err = server.fs.metadata(&"missing".into()).await.unwrap_err();
        assert_matches!(&err, VfsError::NotFound(p, _) if p == "missing");
        // sftp-server reports ENOTDIR as "no such file".
        let err = server.fs.list_dir(&"file.txt".into()).await.unwrap_err();
        assert_matches!(&err, VfsError::NotFound(p, _) if p == "file.txt");
        // ENAMETOOLONG is a "bad message".
        let long = RemotePath::new("a".repeat(300));
        let err = server.fs.list_dir(&long).await.unwrap_err();
        assert_matches!(
            err,
            VfsError::Sftp(openssh_sftp_client::Error::SftpError(..))
        );
        if let Some(locked) = &locked {
            let path = remote(&locked.path);
            let err = server.fs.list_dir(&path).await.unwrap_err();
            assert_matches!(&err, VfsError::PermissionDenied(p, _) if *p == path.display());
        }

        // The session survives errors.
        let root = std::fs::canonicalize(dir.path()).unwrap();
        let mut expected = fixture::TREE.to_vec();
        if locked.is_some() {
            expected.push("locked");
            expected.sort_unstable();
        }
        assert_eq!(fixture::names(&server.fs, &remote(&root)).await, expected);
        server.stop().await;
    }

    #[tokio::test]
    async fn dropped_listings_close_their_handles() {
        let dir = fixture::tree();
        // Every open directory handle holds a descriptor in the server, so leaked handles soon
        // make `opendir` fail for good.
        let Some(server) = Server::start_with_fd_limit(dir.path(), 16).await else {
            return;
        };
        let home = RemotePath::default();

        // Dropped before the server opens the directory.
        for _ in 0..50 {
            let mut listing = Box::pin(server.fs.list_dir(&home));
            assert!(futures_util::poll!(listing.as_mut()).is_pending());
        }
        // Dropped at various later points.
        for micros in [10, 100, 1000, 10_000] {
            let listing = server.fs.list_dir(&home);
            let _ = tokio::time::timeout(Duration::from_micros(micros), listing).await;
        }

        // Handles of dropped listings are closed after the server opened them.
        let mut attempts = 0;
        let entries = loop {
            match server.fs.list_dir(&home).await {
                Ok(entries) => break entries,
                Err(err) if attempts == 100 => panic!("handles leaked: {err:?}"),
                Err(_) => {
                    attempts += 1;
                    tokio::time::sleep(Duration::from_millis(10)).await;
                }
            }
        };
        let root = std::fs::canonicalize(dir.path()).unwrap();
        fixture::check_tree(&entries, &root);
        server.stop().await;
    }

    #[test]
    fn converts_partial_metadata() {
        let empty = convert(MetaDataBuilder::new().create());
        assert_eq!(empty, Metadata::of_kind(FileKind::Unknown));

        let mtime = UnixTimeStamp::from_raw(1_000_000).unwrap();
        let full = convert(
            MetaDataBuilder::new()
                .len(42)
                .id((501, 20))
                .permissions(Permissions::from(0o4755))
                .time(UnixTimeStamp::unix_epoch(), mtime)
                .create(),
        );
        assert_eq!(
            full,
            Metadata {
                // The builder cannot set the file type.
                kind: FileKind::Unknown,
                size: Some(42),
                permissions: Some(0o4755),
                modified: Some(SystemTime::UNIX_EPOCH + Duration::from_secs(1_000_000)),
                uid: Some(501),
                gid: Some(20),
                inode: None,
            }
        );
    }

    #[test]
    fn sends_the_home_directory_as_dot() {
        assert_eq!(wire_path(&RemotePath::default()), Path::new("."));
        assert_eq!(wire_path(&"a".into()), Path::new("a"));
        assert_eq!(wire_path(&RemotePath::root()), Path::new("/"));
    }

    #[test]
    fn keeps_only_names_of_entries() {
        for name in [&b"a"[..], b"...", b".hidden", b"a b", b"caf\xc3\xa9"] {
            assert!(is_entry_name(name), "{name:?}");
        }
        for name in [
            &b""[..],
            b".",
            b"..",
            b"/",
            b"../x",
            b"a/b",
            b"/etc",
            b"a\0b",
        ] {
            assert!(!is_entry_name(name), "{name:?}");
        }
    }

    #[test]
    fn futures_are_send() {
        fn assert_send<T: Send>(_: T) {}
        fn check(fs: SftpFs, stdin: tokio::process::ChildStdin, stdout: ChildStdout) {
            assert_send(SftpFs::from_pipes(stdin, stdout));
            assert_send(fs.home());
            assert_send(fs.list_dir(&RemotePath::root()));
            assert_send(fs.create_dir(&RemotePath::root()));
            assert_send(fs.rename(&RemotePath::root(), &RemotePath::root(), false));
            assert_send(fs.open_dir(None, &RemotePath::root()));
            assert_send(fs.close());
        }
        let _ = check;
    }
}
