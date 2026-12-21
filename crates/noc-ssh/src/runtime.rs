//! Files in the runtime directory: control sockets and askpass sockets.
//!
//! Names carry the owner's pid (`cm-<pid>-<hex>`, `ap-<pid>-<hex>`) so that a later instance
//! can tell leftovers of a crashed instance from sockets of a running one.

use std::fmt::Write as _;
use std::fs::{self, Metadata};
use std::io;
use std::os::unix::fs::{FileTypeExt as _, MetadataExt as _};
use std::path::{Path, PathBuf};
use std::time::Duration;

use rustix::process::{Pid, test_kill_process};
use tokio::net::UnixStream;
use tokio::time::timeout;

use crate::command::{SshSettings, control_command};

/// Prefix of control socket names.
pub(crate) const CONTROL_PREFIX: &str = "cm";
/// Prefix of askpass socket names.
pub(crate) const ASKPASS_PREFIX: &str = "ap";

/// Size of `sockaddr_un::sun_path`, including the terminating NUL.
const SUN_PATH_LEN: usize = if cfg!(target_os = "linux") { 108 } else { 104 };

/// Characters ssh appends to the control path for its temporary socket (`.` + 16 random).
const SSH_TEMP_SUFFIX_LEN: usize = 17;

/// Longest control path ssh can still bind on this platform.
pub(crate) const MAX_CONTROL_PATH_LEN: usize = SUN_PATH_LEN - 1 - SSH_TEMP_SUFFIX_LEN;

/// Longest path for a socket we bind ourselves.
pub(crate) const MAX_SOCKET_PATH_LEN: usize = SUN_PATH_LEN - 1;

/// A fresh socket name for this process, e.g. `cm-4242-9f3a01bc`.
pub(crate) fn socket_name(prefix: &str) -> io::Result<String> {
    let random = getrandom::u32()
        .map_err(|error| io::Error::other(format!("random number generator: {error}")))?;
    Ok(format!("{prefix}-{}-{random:08x}", std::process::id()))
}

/// `count` random bytes as lowercase hex.
pub(crate) fn random_hex(count: usize) -> io::Result<String> {
    let mut bytes = vec![0; count];
    getrandom::fill(&mut bytes)
        .map_err(|error| io::Error::other(format!("random number generator: {error}")))?;
    let mut hex = String::with_capacity(count * 2);
    for byte in bytes {
        let _ = write!(hex, "{byte:02x}");
    }
    Ok(hex)
}

fn owner_pid(name: &str) -> Option<(&str, i32)> {
    let (prefix, rest) = name.split_once('-')?;
    let (pid, random) = rest.split_once('-')?;
    if !matches!(prefix, CONTROL_PREFIX | ASKPASS_PREFIX)
        || !matches!(pid.as_bytes().first(), Some(b'1'..=b'9'))
    {
        return None;
    }
    let hex = match random.split_once('.') {
        Some((hex, suffix)) => {
            if prefix != CONTROL_PREFIX
                || suffix.len() + 1 != SSH_TEMP_SUFFIX_LEN
                || !suffix.bytes().all(|byte| byte.is_ascii_alphanumeric())
            {
                return None;
            }
            hex
        }
        None => random,
    };
    if hex.len() != 8
        || !hex
            .bytes()
            .all(|byte| matches!(byte, b'0'..=b'9' | b'a'..=b'f'))
    {
        return None;
    }
    Some((prefix, pid.parse().ok()?))
}

fn is_running(pid: i32) -> bool {
    let Some(pid) = Pid::from_raw(pid) else {
        return false;
    };
    // EPERM means the process exists but belongs to someone else.
    !matches!(test_kill_process(pid), Err(rustix::io::Errno::SRCH))
}

/// A socket may disappear and its name be taken again while we wait for ssh.
#[derive(Debug, Clone)]
pub(crate) struct Socket {
    pub(crate) path: PathBuf,
    id: (u64, u64),
}

fn socket_id(metadata: &Metadata) -> Option<(u64, u64)> {
    (metadata.file_type().is_socket() && metadata.uid() == rustix::process::getuid().as_raw())
        .then_some((metadata.dev(), metadata.ino()))
}

impl Socket {
    pub(crate) fn new(path: PathBuf, metadata: &Metadata) -> io::Result<Self> {
        let id = socket_id(metadata)
            .ok_or_else(|| io::Error::other(format!("not our socket: {}", path.display())))?;
        Ok(Self { path, id })
    }

    pub(crate) async fn still_here(&self) -> io::Result<bool> {
        let metadata = tokio::fs::symlink_metadata(&self.path).await?;
        Ok(socket_id(&metadata) == Some(self.id))
    }

    /// A successful request still says nothing about whether the master has exited.
    pub(crate) async fn request_exit(&self, settings: &SshSettings) -> bool {
        if !matches!(self.still_here().await, Ok(true)) {
            return false;
        }
        let mut command = control_command(settings, &self.path, "exit");
        let Ok(child) = noc_process::spawn(&mut command) else {
            return false;
        };
        child
            .wait_with_output()
            .await
            .is_ok_and(|output| output.status.success())
    }

    /// Only a refused connection confirms a stale socket, whatever `-O exit` reported.
    pub(crate) async fn remove_if_unused(self) {
        if matches!(self.still_here().await, Ok(true))
            && matches!(
                timeout(Duration::from_millis(250), UnixStream::connect(&self.path)).await,
                Ok(Err(error)) if error.kind() == io::ErrorKind::ConnectionRefused
            )
        {
            let _ = tokio::task::spawn_blocking(move || self.remove()).await;
        }
    }

    pub(crate) fn remove(&self) {
        if fs::symlink_metadata(&self.path)
            .is_ok_and(|metadata| socket_id(&metadata) == Some(self.id))
        {
            match fs::remove_file(&self.path) {
                Ok(()) => tracing::debug!(path = %self.path.display(), "removed socket"),
                Err(error) if error.kind() == io::ErrorKind::NotFound => {}
                Err(error) => {
                    tracing::warn!(path = %self.path.display(), %error, "cannot remove socket");
                }
            }
        }
    }
}

/// Asks orphaned masters to exit and removes stale sockets of instances no longer running.
pub async fn cleanup_stale(runtime_dir: &Path, settings: &SshSettings) {
    let Ok(mut entries) = tokio::fs::read_dir(runtime_dir).await else {
        return;
    };
    let own_pid = std::process::id();
    while let Ok(Some(entry)) = entries.next_entry().await {
        let name = entry.file_name();
        let Some((prefix, pid)) = name.to_str().and_then(owner_pid) else {
            continue;
        };
        if u32::try_from(pid) == Ok(own_pid) || is_running(pid) {
            continue;
        }
        let Ok(metadata) = entry.metadata().await else {
            continue;
        };
        let Ok(socket) = Socket::new(entry.path(), &metadata) else {
            continue;
        };
        // A second name could belong to a running instance.
        if prefix == CONTROL_PREFIX && metadata.nlink() == 1 {
            let _ = timeout(Duration::from_secs(5), socket.request_exit(settings)).await;
        }
        socket.remove_if_unused().await;
    }
}

#[cfg(test)]
mod tests {
    use std::os::unix::fs::symlink;
    use std::os::unix::net::UnixListener;

    use super::*;

    #[test]
    fn socket_names_carry_the_pid() {
        let name = socket_name(CONTROL_PREFIX).unwrap();
        let (prefix, pid) = owner_pid(&name).unwrap();
        assert_eq!(prefix, CONTROL_PREFIX);
        assert_eq!(u32::try_from(pid).unwrap(), std::process::id());
        assert_eq!(name.len(), "cm-".len() + pid.to_string().len() + 1 + 8);
        assert_ne!(name, socket_name(CONTROL_PREFIX).unwrap());
    }

    #[test]
    fn parses_owner_pids() {
        assert_eq!(owner_pid("cm-42-0badf00d"), Some(("cm", 42)));
        assert_eq!(owner_pid("ap-7-00000000"), Some(("ap", 7)));
        assert_eq!(
            owner_pid("cm-42-0badf00d.0123456789AbCdEf"),
            Some(("cm", 42))
        );
        for name in [
            "README",
            "cm-42",
            "cm-x-0badf00d",
            "cm-0-0badf00d",
            "cm-+42-0badf00d",
            "cm-042-0badf00d",
            "cm-2147483648-0badf00d",
            "cm-42-",
            "cm-42-deadbee",
            "cm-42-deadbeef0",
            "cm-42-deadbeeg",
            "cm-42-deadbeef.new",
            "cm-42-deadbeef.0123456789abcde_",
            "cm-42-deadbeef.0123456789abcdef0",
            "ap-42-deadbeef.0123456789abcdef",
            "xx-42-deadbeef",
        ] {
            assert_eq!(owner_pid(name), None, "{name}");
        }
    }

    #[test]
    fn random_hex_has_the_requested_length() {
        let hex = random_hex(16).unwrap();
        assert_eq!(hex.len(), 32);
        assert!(hex.bytes().all(|byte| byte.is_ascii_hexdigit()));
    }

    #[test]
    fn detects_running_processes() {
        assert!(is_running(i32::try_from(std::process::id()).unwrap()));
        assert!(!is_running(0));
    }

    #[tokio::test]
    async fn removes_only_stale_askpass_sockets() {
        let dir = tempfile::tempdir_in("/tmp").unwrap();
        let live = dir.path().join(socket_name(ASKPASS_PREFIX).unwrap());
        let stale = dir.path().join("ap-999999999-00000000");
        let listening = dir.path().join("ap-999999999-deadbeef");
        let file = dir.path().join("ap-999999999-00000001");
        let link = dir.path().join("ap-999999999-00000002");
        let unrelated = dir.path().join("ap-999999999-notes");
        for path in [&live, &stale, &unrelated] {
            drop(UnixListener::bind(path).unwrap());
        }
        let _listener = UnixListener::bind(&listening).unwrap();
        fs::write(&file, "keep").unwrap();
        symlink(&live, &link).unwrap();
        // A concurrent fork can hold the listener open until exec, even after our drop.
        let error = timeout(Duration::from_secs(5), async {
            loop {
                if let Err(error) = UnixStream::connect(&stale).await {
                    return error;
                }
                tokio::time::sleep(Duration::from_millis(1)).await;
            }
        })
        .await
        .unwrap();
        assert_eq!(error.kind(), io::ErrorKind::ConnectionRefused);
        cleanup_stale(dir.path(), &SshSettings::default()).await;
        assert!(live.exists());
        assert!(!stale.exists());
        assert!(listening.exists());
        assert_eq!(fs::read_to_string(file).unwrap(), "keep");
        assert!(link.is_symlink());
        assert!(unrelated.exists());
    }
}
