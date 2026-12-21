//! What the tests of jobs share.

use std::io;
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::SystemTime;

use noc_vfs::{
    DirEntry, FileWriter, LocalDir, LocalFs, LocalReader, LocalWriter, Metadata, SftpFs, Space,
    Vfs, VfsError,
};

/// What another program does once, as a job gets to some step.
pub(crate) type Hook = Mutex<Option<Box<dyn FnOnce() + Send>>>;

/// The local file system, where another file takes the name the first rename that replaces
/// nothing goes to, just before it; and where each hook runs once, the first time: just before a
/// directory is opened, just after, just before a file is opened by its path, and just after one
/// is opened in a directory.
#[derive(Default)]
pub(crate) struct Racing {
    taken: AtomicBool,
    pub(crate) reconnected: AtomicBool,
    pub(crate) lose_create_reply: AtomicBool,
    pub(crate) fail_inspection: AtomicBool,
    pub(crate) before_open_dir: Hook,
    pub(crate) after_open_dir: Hook,
    pub(crate) before_open_file: Hook,
    pub(crate) after_open_file_in: Hook,
}

/// Runs `hook`, if it has not run yet.
fn run_once(hook: &Hook) {
    let hook = hook.lock().unwrap().take();
    if let Some(hook) = hook {
        hook();
    }
}

impl Vfs for Racing {
    type Path = PathBuf;
    type Reader = LocalReader;
    type Writer = LocalWriter;
    type Dir = LocalDir;

    fn hold_connection(&self) -> impl Fn() -> bool + Send + Sync {
        let current = self.reconnected();
        move || self.reconnected() == current
    }

    fn reconnected(&self) -> bool {
        self.reconnected.load(Ordering::Relaxed)
    }

    async fn list_dir(&self, path: &PathBuf) -> Result<Vec<DirEntry>, VfsError> {
        LocalFs.list_dir(path).await
    }
    async fn metadata(&self, path: &PathBuf) -> Result<Metadata, VfsError> {
        LocalFs.metadata(path).await
    }
    async fn symlink_metadata(&self, path: &PathBuf) -> Result<Metadata, VfsError> {
        if self.fail_inspection.swap(false, Ordering::Relaxed) {
            return Err(VfsError::Io(io::ErrorKind::Interrupted.into()));
        }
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
    async fn open_dir(
        &self,
        parent: Option<&LocalDir>,
        path: &PathBuf,
    ) -> Result<LocalDir, VfsError> {
        run_once(&self.before_open_dir);
        let opened = LocalFs.open_dir(parent, path).await;
        run_once(&self.after_open_dir);
        opened
    }
    async fn remove_in(
        &self,
        dir: &LocalDir,
        path: &PathBuf,
        is_dir: bool,
    ) -> Result<(), VfsError> {
        LocalFs.remove_in(dir, path, is_dir).await
    }
    async fn open_file_in(&self, dir: &LocalDir, path: &PathBuf) -> Result<LocalReader, VfsError> {
        let opened = LocalFs.open_file_in(dir, path).await;
        run_once(&self.after_open_file_in);
        opened
    }
    async fn open_regular_file(&self, path: &PathBuf) -> Result<LocalReader, VfsError> {
        run_once(&self.before_open_file);
        LocalFs.open_regular_file(path).await
    }
    async fn set_dir_attributes(
        &self,
        dir: &LocalDir,
        path: &PathBuf,
        permissions: Option<u32>,
        modified: Option<SystemTime>,
    ) -> Result<(), VfsError> {
        LocalFs
            .set_dir_attributes(dir, path, permissions, modified)
            .await
    }
    async fn read_link_in(&self, dir: &LocalDir, path: &PathBuf) -> Result<Vec<u8>, VfsError> {
        LocalFs.read_link_in(dir, path).await
    }
    async fn symlink_metadata_in(
        &self,
        dir: &LocalDir,
        path: &PathBuf,
    ) -> Result<Metadata, VfsError> {
        LocalFs.symlink_metadata_in(dir, path).await
    }
    async fn rename(&self, from: &PathBuf, to: &PathBuf, replace: bool) -> Result<(), VfsError> {
        if !replace && !self.taken.swap(true, Ordering::Relaxed) {
            std::fs::write(to, "other").unwrap();
        }
        LocalFs.rename(from, to, replace).await
    }
    async fn read_link(&self, path: &PathBuf) -> Result<Vec<u8>, VfsError> {
        LocalFs.read_link(path).await
    }
    async fn create_symlink(&self, target: &[u8], path: &PathBuf) -> Result<(), VfsError> {
        LocalFs.create_symlink(target, path).await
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
        replace: Option<&Metadata>,
    ) -> Result<LocalWriter, VfsError> {
        LocalFs.create_file(path, replace).await
    }

    async fn create_temporary(
        &self,
        path: &PathBuf,
        private: bool,
    ) -> Result<(LocalWriter, PathBuf), VfsError> {
        if self.lose_create_reply.swap(false, Ordering::Relaxed) {
            std::fs::write(path, "other").unwrap();
            return Err(VfsError::Io(io::ErrorKind::BrokenPipe.into()));
        }
        LocalFs.create_temporary(path, private).await
    }
}

/// The local file system as an SFTP server without `posix-rename`: a rename replaces nothing,
/// and a taken name is [`VfsError::AlreadyExists`] whether or not it is to be replaced. Each
/// rename to a `.noc-` name, which puts a target aside, takes the next list of `fail`, if any:
/// the renames after it fail with its errors in turn, as across file systems or with the
/// connection lost, until it runs out.
#[derive(Default)]
pub(crate) struct NoReplace {
    pub(crate) lose_aside_reply: bool,
    pub(crate) after_aside: Hook,
    fail: Mutex<Vec<Vec<io::ErrorKind>>>,
    failing: Mutex<Vec<io::ErrorKind>>,
}

impl NoReplace {
    pub(crate) fn failing(fail: &[Vec<io::ErrorKind>]) -> Self {
        Self {
            fail: Mutex::new(fail.to_vec()),
            ..Self::default()
        }
    }
}

impl Vfs for NoReplace {
    type Path = PathBuf;
    type Reader = LocalReader;
    type Writer = LocalWriter;
    type Dir = LocalDir;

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
    async fn open_dir(
        &self,
        parent: Option<&LocalDir>,
        path: &PathBuf,
    ) -> Result<LocalDir, VfsError> {
        LocalFs.open_dir(parent, path).await
    }
    async fn remove_in(
        &self,
        dir: &LocalDir,
        path: &PathBuf,
        is_dir: bool,
    ) -> Result<(), VfsError> {
        LocalFs.remove_in(dir, path, is_dir).await
    }
    async fn open_file_in(&self, dir: &LocalDir, path: &PathBuf) -> Result<LocalReader, VfsError> {
        LocalFs.open_file_in(dir, path).await
    }
    async fn open_regular_file(&self, path: &PathBuf) -> Result<LocalReader, VfsError> {
        LocalFs.open_regular_file(path).await
    }
    async fn set_dir_attributes(
        &self,
        dir: &LocalDir,
        path: &PathBuf,
        permissions: Option<u32>,
        modified: Option<SystemTime>,
    ) -> Result<(), VfsError> {
        LocalFs
            .set_dir_attributes(dir, path, permissions, modified)
            .await
    }
    async fn read_link_in(&self, dir: &LocalDir, path: &PathBuf) -> Result<Vec<u8>, VfsError> {
        LocalFs.read_link_in(dir, path).await
    }
    async fn symlink_metadata_in(
        &self,
        dir: &LocalDir,
        path: &PathBuf,
    ) -> Result<Metadata, VfsError> {
        LocalFs.symlink_metadata_in(dir, path).await
    }
    async fn rename(&self, from: &PathBuf, to: &PathBuf, _replace: bool) -> Result<(), VfsError> {
        if std::fs::symlink_metadata(to).is_ok() {
            return Err(VfsError::AlreadyExists(to.display().to_string(), None));
        }
        if to.to_string_lossy().contains(".noc-") {
            let mut fail = self.fail.lock().unwrap();
            *self.failing.lock().unwrap() = if fail.is_empty() {
                Vec::new()
            } else {
                fail.remove(0)
            };
        } else {
            let mut failing = self.failing.lock().unwrap();
            if !failing.is_empty() {
                return Err(VfsError::Io(failing.remove(0).into()));
            }
        }
        LocalFs.rename(from, to, false).await?;
        if to.to_string_lossy().contains(".noc-") {
            run_once(&self.after_aside);
            if self.lose_aside_reply {
                return Err(VfsError::Io(io::ErrorKind::BrokenPipe.into()));
            }
        }
        Ok(())
    }
    async fn read_link(&self, path: &PathBuf) -> Result<Vec<u8>, VfsError> {
        LocalFs.read_link(path).await
    }
    async fn create_symlink(&self, target: &[u8], path: &PathBuf) -> Result<(), VfsError> {
        LocalFs.create_symlink(target, path).await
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
        replace: Option<&Metadata>,
    ) -> Result<LocalWriter, VfsError> {
        LocalFs.create_file(path, replace).await
    }

    async fn create_temporary(
        &self,
        path: &PathBuf,
        private: bool,
    ) -> Result<(LocalWriter, PathBuf), VfsError> {
        LocalFs.create_temporary(path, private).await
    }
}

/// The names in `dir`, sorted.
pub(crate) fn names(dir: &Path) -> Vec<String> {
    let mut names: Vec<String> = std::fs::read_dir(dir)
        .unwrap()
        .map(|entry| entry.unwrap().file_name().to_string_lossy().into_owned())
        .collect();
    names.sort();
    names
}

/// Makes a FIFO at `path`.
pub(crate) fn mkfifo(path: &Path) {
    let status = std::process::Command::new("mkfifo")
        .arg(path)
        .status()
        .unwrap();
    assert!(status.success(), "mkfifo: {status}");
}

/// A local `sftp-server` that starts in `dir`, if there is one, and a session with it. The
/// server goes when the child is dropped.
pub(crate) async fn sftp_server(dir: &Path) -> Option<(tokio::process::Child, SftpFs)> {
    let mut command = tokio::process::Command::new(program()?);
    command.arg("-e").arg("-d").arg(dir);
    Some(connect(command).await)
}

/// The same, but a server that refuses the `requests` it is given, as `mkdir,rmdir`.
pub(crate) async fn sftp_server_refusing(
    dir: &Path,
    requests: &str,
) -> Option<(tokio::process::Child, SftpFs)> {
    let mut command = tokio::process::Command::new(program()?);
    command.arg("-e").arg("-P").arg(requests).arg("-d").arg(dir);
    Some(connect(command).await)
}

/// The same, but a server that refuses to write files beyond `blocks` of what the shell's
/// `ulimit -f` counts in: 1 KiB, or 512 bytes in some shells.
pub(crate) async fn sftp_server_with_file_limit(
    dir: &Path,
    blocks: u32,
) -> Option<(tokio::process::Child, SftpFs)> {
    let mut command = tokio::process::Command::new("/bin/sh");
    command
        .arg("-c")
        // Without the trap, the signal for a file too big ends the server.
        .arg(r#"trap '' XFSZ; ulimit -f "$1" && exec "$2" -e -d "$3""#)
        .arg("sh")
        .arg(blocks.to_string())
        .arg(program()?)
        .arg(dir);
    Some(connect(command).await)
}

/// `$SFTP_SERVER`, or the first `sftp-server` found in the usual places.
fn program() -> Option<PathBuf> {
    if let Some(program) = std::env::var_os("SFTP_SERVER").filter(|p| !p.is_empty()) {
        return Some(program.into());
    }
    [
        "/usr/libexec/sftp-server",
        "/usr/lib/openssh/sftp-server",
        "/usr/libexec/openssh/sftp-server",
        "/usr/lib/ssh/sftp-server",
    ]
    .into_iter()
    .map(PathBuf::from)
    .find(|path| path.exists())
}

async fn connect(mut command: tokio::process::Command) -> (tokio::process::Child, SftpFs) {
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
    (child, fs)
}

/// The local file system as a host whose connection is lost while the first file is
/// written, and back once the job has tried to clean up: the write fails, and so does the
/// removal of what it left.
#[derive(Debug, Default)]
pub(crate) struct Lost {
    /// Whether the connection was lost already, and whether it is lost now.
    state: Arc<Mutex<(bool, bool)>>,
}

/// A local file whose first write loses the connection, if `lost` is the state of one
/// still there.
#[derive(Debug)]
pub(crate) struct Cut {
    writer: LocalWriter,
    lost: Option<Arc<Mutex<(bool, bool)>>>,
}

impl FileWriter for Cut {
    async fn metadata(&mut self) -> Result<Metadata, VfsError> {
        self.writer.metadata().await
    }

    fn local_file(&mut self) -> Option<&mut tokio::fs::File> {
        self.writer.local_file()
    }

    async fn write(&mut self, data: Vec<u8>) -> Result<(), VfsError> {
        self.writer.write(data).await?;
        match self.lost.take() {
            Some(lost) => {
                *lost.lock().unwrap() = (true, true);
                Err(VfsError::Io(io::ErrorKind::BrokenPipe.into()))
            }
            None => Ok(()),
        }
    }

    fn written(&self) -> u64 {
        self.writer.written()
    }

    async fn settle(&mut self) -> Result<bool, VfsError> {
        self.writer.settle().await
    }

    async fn set_attributes(
        &mut self,
        permissions: Option<u32>,
        modified: Option<SystemTime>,
    ) -> Result<(), VfsError> {
        self.writer.set_attributes(permissions, modified).await
    }

    async fn finish(self) -> Result<(), VfsError> {
        self.writer.finish().await
    }
}

impl Vfs for Lost {
    type Path = PathBuf;
    type Reader = LocalReader;
    type Writer = Cut;
    type Dir = LocalDir;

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
        // The first removal after the loss fails, and the connection is back then.
        let down = std::mem::replace(&mut self.state.lock().unwrap().1, false);
        if down {
            return Err(VfsError::Io(io::ErrorKind::BrokenPipe.into()));
        }
        LocalFs.remove_file(path).await
    }
    async fn remove_dir(&self, path: &PathBuf) -> Result<(), VfsError> {
        LocalFs.remove_dir(path).await
    }
    async fn open_dir(
        &self,
        parent: Option<&LocalDir>,
        path: &PathBuf,
    ) -> Result<LocalDir, VfsError> {
        LocalFs.open_dir(parent, path).await
    }
    async fn remove_in(
        &self,
        dir: &LocalDir,
        path: &PathBuf,
        is_dir: bool,
    ) -> Result<(), VfsError> {
        LocalFs.remove_in(dir, path, is_dir).await
    }
    async fn open_file_in(&self, dir: &LocalDir, path: &PathBuf) -> Result<Self::Reader, VfsError> {
        LocalFs.open_file_in(dir, path).await
    }
    async fn open_regular_file(&self, path: &PathBuf) -> Result<Self::Reader, VfsError> {
        LocalFs.open_regular_file(path).await
    }
    async fn set_dir_attributes(
        &self,
        dir: &LocalDir,
        path: &PathBuf,
        permissions: Option<u32>,
        modified: Option<SystemTime>,
    ) -> Result<(), VfsError> {
        LocalFs
            .set_dir_attributes(dir, path, permissions, modified)
            .await
    }
    async fn read_link_in(&self, dir: &LocalDir, path: &PathBuf) -> Result<Vec<u8>, VfsError> {
        LocalFs.read_link_in(dir, path).await
    }
    async fn symlink_metadata_in(
        &self,
        dir: &LocalDir,
        path: &PathBuf,
    ) -> Result<Metadata, VfsError> {
        LocalFs.symlink_metadata_in(dir, path).await
    }
    async fn rename(&self, from: &PathBuf, to: &PathBuf, replace: bool) -> Result<(), VfsError> {
        LocalFs.rename(from, to, replace).await
    }
    async fn read_link(&self, path: &PathBuf) -> Result<Vec<u8>, VfsError> {
        LocalFs.read_link(path).await
    }
    async fn create_symlink(&self, target: &[u8], path: &PathBuf) -> Result<(), VfsError> {
        LocalFs.create_symlink(target, path).await
    }
    async fn open_file_range(
        &self,
        path: &PathBuf,
        offset: u64,
        length: u64,
    ) -> Result<Self::Reader, VfsError> {
        LocalFs.open_file_range(path, offset, length).await
    }
    async fn create_file(
        &self,
        path: &PathBuf,
        replace: Option<&Metadata>,
    ) -> Result<Self::Writer, VfsError> {
        let writer = LocalFs.create_file(path, replace).await?;
        Ok(self.cut(writer))
    }

    async fn create_temporary(
        &self,
        path: &PathBuf,
        private: bool,
    ) -> Result<(Cut, PathBuf), VfsError> {
        let (writer, path) = LocalFs.create_temporary(path, private).await?;
        Ok((self.cut(writer), path))
    }
}

impl Lost {
    fn cut(&self, writer: LocalWriter) -> Cut {
        let lost = !self.state.lock().unwrap().0;
        Cut {
            writer,
            lost: lost.then(|| Arc::clone(&self.state)),
        }
    }
}
