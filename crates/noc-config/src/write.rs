use std::fs::{self, File, OpenOptions};
use std::io::{self, Write as _};
use std::os::unix::fs::{OpenOptionsExt as _, PermissionsExt as _};
use std::path::{Path, PathBuf};

use crate::ConfigError;

/// The mode of a new file that may hold secrets.
pub(crate) const PRIVATE: u32 = 0o600;

/// The mode of a new file that holds none: what the umask allows, as for any program.
pub(crate) const BY_UMASK: u32 = 0o666;

/// Writes `contents` to a new file at `path`, creating parent directories, while it holds the
/// lock of [`lock`]. A new file gets the mode the umask allows.
///
/// Fails with [`ConfigError::AlreadyExists`] if `path` exists, unless `force` is set; then the
/// file is replaced atomically, as [`write_atomic`] does, so a write that fails leaves it whole.
pub(crate) fn write_new(path: &Path, contents: &str, force: bool) -> Result<(), ConfigError> {
    create_parent(path)?;
    let _lock = lock(path);
    if force {
        return write_atomic(path, contents.as_bytes(), BY_UMASK);
    }
    let write_error = |source| ConfigError::Write {
        path: path.to_path_buf(),
        source,
    };
    // Checks and creates in one step, so a file that appears meanwhile is not clobbered.
    let mut file = OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(path)
        .map_err(|error| {
            if error.kind() == io::ErrorKind::AlreadyExists {
                ConfigError::AlreadyExists {
                    path: path.to_path_buf(),
                }
            } else {
                write_error(error)
            }
        })?;
    file.write_all(contents.as_bytes()).map_err(write_error)
}

/// Replaces the file at `path` with `contents` atomically: through a temporary file in the
/// same directory, which takes the old file's permissions, then a rename. A symbolic link is
/// followed, so the file it points to is replaced and the link stays. Creates parent
/// directories if the file is new, and the file with `new_mode` less the umask: [`PRIVATE`] or
/// [`BY_UMASK`].
pub(crate) fn write_atomic(path: &Path, contents: &[u8], new_mode: u32) -> Result<(), ConfigError> {
    let target = fs::canonicalize(path).unwrap_or_else(|_| path.to_path_buf());
    create_parent(&target)?;
    let write_error = |source| ConfigError::Write {
        path: target.clone(),
        source,
    };
    let old_mode = fs::metadata(&target)
        .ok()
        .map(|metadata| metadata.permissions().mode());
    let temporary = temporary_path(&target);
    let written = OpenOptions::new()
        .write(true)
        .create_new(true)
        .mode(old_mode.map_or(new_mode, |_| PRIVATE))
        .open(&temporary)
        .and_then(|mut file| {
            file.write_all(contents)?;
            if let Some(mode) = old_mode {
                // The mode on creation is masked by the umask; the old file's mode is not.
                file.set_permissions(fs::Permissions::from_mode(mode & 0o7777))?;
            }
            file.sync_all()
        });
    let result = written.and_then(|()| fs::rename(&temporary, &target));
    if result.is_err() {
        let _ = fs::remove_file(&temporary);
    }
    result.map_err(write_error)
}

/// Locks the directory of the file at `path` until the lock is dropped, so that another process
/// that reads and writes a file there through this crate waits for it, and neither loses the
/// other's change; the directory, since writing replaces the file. A directory that cannot be
/// locked, as on some network file systems, or does not exist yet, gives no lock.
pub(crate) fn lock(path: &Path) -> Option<File> {
    let target = fs::canonicalize(path).unwrap_or_else(|_| path.to_path_buf());
    let dir = match target.parent() {
        Some(parent) if !parent.is_empty() => parent,
        _ => Path::new("."),
    };
    File::open(dir).ok().filter(|dir| dir.lock().is_ok())
}

/// A hidden name next to `path` that no other writer uses.
fn temporary_path(path: &Path) -> PathBuf {
    let name = path
        .file_name()
        .map_or_default(|name| name.to_string_lossy().into_owned());
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |elapsed| elapsed.subsec_nanos());
    path.with_file_name(format!(".{name}.{}.{nanos:x}.tmp", std::process::id()))
}

fn create_parent(path: &Path) -> Result<(), ConfigError> {
    if let Some(parent) = path.parent().filter(|parent| !parent.is_empty()) {
        fs::create_dir_all(parent).map_err(|source| ConfigError::Write {
            path: parent.to_path_buf(),
            source,
        })?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_new_file_takes_the_mode_it_is_given_less_the_umask() {
        let tmp = tempfile::tempdir().unwrap();
        let path = |name: &str| tmp.path().join(name);
        let mode = |name: &str| fs::metadata(path(name)).unwrap().permissions().mode() & 0o7777;
        fs::write(path("plain"), "").unwrap();
        write_new(&path("new"), "", false).unwrap();
        write_new(&path("forced"), "", true).unwrap();
        write_atomic(&path("shared"), b"", BY_UMASK).unwrap();
        write_atomic(&path("private"), b"", PRIVATE).unwrap();
        for name in ["new", "forced", "shared"] {
            assert_eq!(mode(name), mode("plain"), "{name}");
        }
        assert_eq!(mode("private"), 0o600);
    }

    #[test]
    fn writing_a_new_file_waits_for_the_lock() {
        let tmp = tempfile::tempdir().unwrap();
        let path = tmp.path().join("config.toml");
        fs::write(&path, "old").unwrap();
        let held = lock(&path).unwrap();
        std::thread::scope(|scope| {
            let writer = scope.spawn(|| write_new(&path, "new", true));
            std::thread::sleep(std::time::Duration::from_millis(100));
            assert_eq!(fs::read_to_string(&path).unwrap(), "old");
            drop(held);
            writer.join().unwrap().unwrap();
        });
        assert_eq!(fs::read_to_string(&path).unwrap(), "new");
    }
}
