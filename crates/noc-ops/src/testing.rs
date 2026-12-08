//! What the tests of jobs share.

use std::io;
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::SystemTime;

use noc_vfs::{
    DirEntry, LocalDir, LocalFs, LocalReader, LocalWriter, Metadata, SftpFs, Space, Vfs, VfsError,
};

/// What another program does once, as a job gets to some step.
pub(crate) type Hook = Mutex<Option<Box<dyn FnOnce() + Send>>>;

/// The local file system, where another file takes the name the first rename that replaces
/// nothing goes to, just before it; `before_open_dir` runs just before the first directory is
/// opened, `after_open_file_in` just after the first file is opened in one, and
/// `after_remove_in` just after the first entry is removed in one.
#[derive(Default)]
pub(crate) struct Racing {
    taken: AtomicBool,
    pub(crate) before_open_dir: Hook,
    pub(crate) after_open_file_in: Hook,
    pub(crate) after_remove_in: Hook,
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
        run_once(&self.before_open_dir);
        LocalFs.open_dir(parent, path).await
    }
    async fn remove_in(
        &self,
        dir: &LocalDir,
        path: &PathBuf,
        is_dir: bool,
    ) -> Result<(), VfsError> {
        let removed = LocalFs.remove_in(dir, path, is_dir).await;
        run_once(&self.after_remove_in);
        removed
    }
    async fn open_file_in(&self, dir: &LocalDir, path: &PathBuf) -> Result<LocalReader, VfsError> {
        let opened = LocalFs.open_file_in(dir, path).await;
        run_once(&self.after_open_file_in);
        opened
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
    async fn inode_in(
        &self,
        dir: &LocalDir,
        path: &PathBuf,
    ) -> Result<Option<(u64, u64)>, VfsError> {
        LocalFs.inode_in(dir, path).await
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
    async fn create_file(&self, path: &PathBuf, replace: bool) -> Result<LocalWriter, VfsError> {
        LocalFs.create_file(path, replace).await
    }
}

/// The local file system as an SFTP server without `posix-rename`: a rename replaces nothing,
/// and a taken name is [`VfsError::AlreadyExists`] whether or not it is to be replaced. Each
/// rename to a `.noc-` name, which puts a target aside, takes the next list of `fail`, if any:
/// the renames after it fail with its errors in turn, as across file systems or with the
/// connection lost, until it runs out.
#[derive(Debug, Default)]
pub(crate) struct NoReplace {
    fail: Mutex<Vec<Vec<io::ErrorKind>>>,
    failing: Mutex<Vec<io::ErrorKind>>,
}

impl NoReplace {
    pub(crate) fn failing(fail: &[Vec<io::ErrorKind>]) -> Self {
        Self {
            fail: Mutex::new(fail.to_vec()),
            failing: Mutex::default(),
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
    async fn inode_in(
        &self,
        dir: &LocalDir,
        path: &PathBuf,
    ) -> Result<Option<(u64, u64)>, VfsError> {
        LocalFs.inode_in(dir, path).await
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
        LocalFs.rename(from, to, false).await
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
    async fn create_file(&self, path: &PathBuf, replace: bool) -> Result<LocalWriter, VfsError> {
        LocalFs.create_file(path, replace).await
    }
}

/// A local `sftp-server` that starts in `dir`, if there is one, and a session with it. The
/// server goes when the child is dropped.
pub(crate) async fn sftp_server(dir: &Path) -> Option<(tokio::process::Child, SftpFs)> {
    let mut command = tokio::process::Command::new(program()?);
    command.arg("-e").arg("-d").arg(dir);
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
