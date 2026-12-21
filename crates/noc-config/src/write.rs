use std::fs::{self, File, OpenOptions};
use std::io::{self, Write as _};
use std::os::unix::fs::{MetadataExt as _, OpenOptionsExt as _, PermissionsExt as _};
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
/// file is replaced atomically, so a write that fails leaves it whole.
pub(crate) fn write_new(path: &Path, contents: &str, force: bool) -> Result<(), ConfigError> {
    if force {
        return lock(path)?.write_atomic(contents, BY_UMASK);
    }
    // Exclusive creation must see the entry itself, even a dangling or looping link.
    let entry = lock_entry(path)?;
    create(entry.path(), BY_UMASK, None, |file| {
        file.write_all(contents.as_bytes())
    })
    .map_err(|source| {
        let path = path.to_path_buf();
        if source.kind() == io::ErrorKind::AlreadyExists {
            ConfigError::AlreadyExists { path }
        } else {
            ConfigError::Write { path, source }
        }
    })
}

/// Keep the resolved path with the lock: a link may point elsewhere by the time we write.
pub(crate) struct Locked {
    path: PathBuf,
    _directory: Option<File>,
    original: Option<fs::Metadata>,
}

impl Locked {
    fn new(path: PathBuf) -> Result<Self, ConfigError> {
        // A rename replaces the file, so lock its directory where the file system permits it.
        let directory = File::open(parent(&path))
            .ok()
            .filter(|dir| dir.lock().is_ok());
        let original = existing(&path, fs::symlink_metadata(&path))?;
        Ok(Self {
            path,
            _directory: directory,
            original,
        })
    }

    pub(crate) fn path(&self) -> &Path {
        &self.path
    }

    fn checked_entry(&self) -> io::Result<Option<&fs::Metadata>> {
        let current = optional(fs::symlink_metadata(&self.path))?;
        if current.as_ref().map(identity) != self.original.as_ref().map(identity) {
            return Err(io::Error::other("file changed while locked"));
        }
        // Only a dangling link can remain at the resolved name. It counts as missing (ADR 0139).
        if self.original.as_ref().is_some_and(fs::Metadata::is_symlink) {
            if self.path.try_exists()? {
                return Err(io::Error::other("unexpected symlink at resolved path"));
            }
            return Ok(None);
        }
        Ok(self.original.as_ref())
    }

    fn read(&self) -> io::Result<Option<String>> {
        let Some(original) = self.checked_entry()? else {
            return Ok(None);
        };
        if !original.is_file() {
            return Err(io::Error::other("expected a regular file"));
        }
        let file = File::open(&self.path)?;
        // The name may have changed between the lookup and open. Check before reading any bytes.
        if identity(&file.metadata()?) != identity(original) {
            return Err(io::Error::other("file changed while opening"));
        }
        self.checked_entry()?;
        io::read_to_string(file).map(Some)
    }

    pub(crate) fn load<T: Default>(
        &self,
        parse: impl FnOnce(&str, &Path) -> Result<T, ConfigError>,
    ) -> Result<T, ConfigError> {
        let text = self.read().map_err(|source| ConfigError::Read {
            path: self.path.clone(),
            source,
        })?;
        match text {
            Some(text) => parse(&text, self.path()),
            None => Ok(T::default()),
        }
    }

    /// Replace the file through a temporary file beside it, keeping the old permissions. A new
    /// file gets `new_mode` less the umask: [`PRIVATE`] or [`BY_UMASK`].
    pub(crate) fn write_atomic(&self, contents: &str, new_mode: u32) -> Result<(), ConfigError> {
        let path = self.path();
        let write_error = |source| ConfigError::Write {
            path: self.path.clone(),
            source,
        };
        let original = self.checked_entry().map_err(write_error)?;
        let temporary = temporary_path(path);
        let mode = original.map_or(new_mode, |_| PRIVATE);
        create(&temporary, mode, Some(self), |file| {
            file.write_all(contents.as_bytes())?;
            if let Some(metadata) = self.checked_entry()? {
                // The mode on creation is masked by the umask; the old file's mode is not.
                file.set_permissions(fs::Permissions::from_mode(metadata.mode() & 0o7777))?;
            }
            Ok(())
        })
        .map_err(write_error)
    }
}

fn identity(metadata: &fs::Metadata) -> (u64, u64, u32) {
    (metadata.dev(), metadata.ino(), metadata.mode())
}

/// Creates `path` exclusively and removes it on failure. Keep the file open through the rename
/// or cleanup so its inode cannot be reused if someone else takes the name.
fn create(
    path: &Path,
    mode: u32,
    rename_to: Option<&Locked>,
    write: impl FnOnce(&mut File) -> io::Result<()>,
) -> io::Result<()> {
    let mut file = OpenOptions::new()
        .write(true)
        .create_new(true)
        .mode(mode)
        .open(path)?;
    let result = write(&mut file).and_then(|()| {
        file.sync_all()?;
        if let Some(target) = rename_to {
            target.checked_entry()?;
        }
        check_name(&file, path)?;
        if let Some(target) = rename_to {
            fs::rename(path, target.path())?;
        }
        Ok(())
    });
    if result.is_err() && check_name(&file, path).is_ok() {
        let _ = fs::remove_file(path);
    }
    result
}

fn check_name(file: &File, path: &Path) -> io::Result<()> {
    let opened = file.metadata()?;
    let named = fs::symlink_metadata(path)?;
    if (opened.dev(), opened.ino()) != (named.dev(), named.ino()) {
        return Err(io::Error::other("file replaced while writing"));
    }
    Ok(())
}

fn existing<T>(path: &Path, result: io::Result<T>) -> Result<Option<T>, ConfigError> {
    optional(result).map_err(|source| ConfigError::Write {
        path: path.to_path_buf(),
        source,
    })
}

fn optional<T>(result: io::Result<T>) -> io::Result<Option<T>> {
    match result {
        Ok(value) => Ok(Some(value)),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(None),
        Err(error) => Err(error),
    }
}

/// Even a removal must wait for a first save that holds the lock but has no file yet.
pub(crate) fn missing_parent(path: &Path) -> Result<bool, ConfigError> {
    let dir = parent(path);
    Ok(existing(dir, fs::metadata(dir))?.is_none())
}

pub(crate) fn lock(path: &Path) -> Result<Locked, ConfigError> {
    match existing(path, fs::canonicalize(path))? {
        Some(target) => Locked::new(target),
        None => lock_entry(path),
    }
}

/// For a missing file or exclusive creation, resolve only the directory.
fn lock_entry(path: &Path) -> Result<Locked, ConfigError> {
    let dir = parent(path);
    let resolved = fs::create_dir_all(dir)
        .and_then(|()| fs::canonicalize(dir))
        .map_err(|source| ConfigError::Write {
            path: dir.to_path_buf(),
            source,
        })?;
    // `file_name` drops a trailing slash or `/.`, which would turn a directory into a file.
    let bytes = path.as_os_str().as_encoded_bytes();
    let target = match path.file_name() {
        Some(name) if bytes.ends_with(name.as_encoded_bytes()) => resolved.join(name),
        _ => path.to_path_buf(),
    };
    Locked::new(target)
}

/// A candidate for a hidden name next to `path`; exclusive creation decides whether it is free.
fn temporary_path(path: &Path) -> PathBuf {
    let name = path
        .file_name()
        .map_or_default(|name| name.to_string_lossy().into_owned());
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |elapsed| elapsed.subsec_nanos());
    path.with_file_name(format!(".{name}.{}.{nanos:x}.tmp", std::process::id()))
}

fn parent(path: &Path) -> &Path {
    path.parent()
        .filter(|dir| !dir.is_empty())
        .unwrap_or_else(|| Path::new("."))
}

#[cfg(test)]
mod tests {
    use std::assert_matches;
    use std::os::unix::fs::symlink;

    use super::*;

    #[test]
    fn a_taken_temporary_name_is_left_alone() {
        let tmp = tempfile::tempdir().unwrap();
        let target = tmp.path().join("config.toml");
        let temporary = temporary_path(&target);
        fs::write(&temporary, "someone else").unwrap();
        let destination = lock(&target).unwrap();
        let result = create(&temporary, PRIVATE, Some(&destination), |_| Ok(()));
        assert_eq!(result.unwrap_err().kind(), io::ErrorKind::AlreadyExists);
        assert_eq!(fs::read_to_string(&temporary).unwrap(), "someone else");
        assert!(!target.exists());
    }

    #[test]
    fn a_failed_write_removes_only_the_incomplete_file() {
        let tmp = tempfile::tempdir().unwrap();
        let path = tmp.path().join("config.toml");
        let fail = |file: &mut File| {
            file.write_all(b"partial")?;
            Err(io::Error::from(io::ErrorKind::StorageFull))
        };
        let result = create(&path, BY_UMASK, None, fail);
        assert_eq!(result.unwrap_err().kind(), io::ErrorKind::StorageFull);
        assert!(!path.exists());

        fs::write(&path, "original").unwrap();
        let temporary = temporary_path(&path);
        let destination = lock(&path).unwrap();
        let result = create(&temporary, PRIVATE, Some(&destination), fail);
        assert_eq!(result.unwrap_err().kind(), io::ErrorKind::StorageFull);
        assert!(!temporary.exists());
        assert_eq!(fs::read_to_string(&path).unwrap(), "original");
    }

    #[test]
    fn a_link_substituted_for_the_temporary_file_is_neither_renamed_nor_removed() {
        let tmp = tempfile::tempdir().unwrap();
        let target = tmp.path().join("config.toml");
        let temporary = temporary_path(&target);
        let moved = tmp.path().join("moved");
        fs::write(&target, "original").unwrap();
        let destination = lock(&target).unwrap();
        let result = create(&temporary, PRIVATE, Some(&destination), |file| {
            file.write_all(b"new")?;
            fs::rename(&temporary, &moved)?;
            symlink(&moved, &temporary)
        });
        assert!(result.is_err());
        assert_eq!(fs::read_link(&temporary).unwrap(), moved);
        assert_eq!(fs::read_to_string(&target).unwrap(), "original");
    }

    #[test]
    fn a_failed_initial_write_keeps_a_file_that_took_its_name() {
        let tmp = tempfile::tempdir().unwrap();
        let path = tmp.path().join("config.toml");
        let result = create(&path, BY_UMASK, None, |_| {
            fs::remove_file(&path)?;
            fs::write(&path, "replacement")?;
            Err(io::ErrorKind::StorageFull.into())
        });
        assert_eq!(result.unwrap_err().kind(), io::ErrorKind::StorageFull);
        assert_eq!(fs::read_to_string(&path).unwrap(), "replacement");
    }

    #[test]
    fn init_refuses_a_link_without_force_and_follows_it_with_force() {
        let tmp = tempfile::tempdir().unwrap();
        let path = tmp.path().join("config.toml");
        let real = tmp.path().join("real");
        symlink("real", &path).unwrap();
        assert_matches!(
            write_new(&path, "new", false),
            Err(ConfigError::AlreadyExists { .. })
        );
        assert!(!real.exists());
        fs::write(&real, "old").unwrap();
        write_new(&path, "new", true).unwrap();
        assert_eq!(fs::read_link(&path).unwrap(), Path::new("real"));
        assert_eq!(fs::read_to_string(&real).unwrap(), "new");
    }

    #[test]
    fn forced_init_replaces_a_dangling_link_at_its_own_name() {
        let tmp = tempfile::tempdir().unwrap();
        let path = tmp.path().join("config.toml");
        symlink("missing", &path).unwrap();
        write_new(&path, "new", true).unwrap();
        assert_eq!(fs::read_to_string(&path).unwrap(), "new");
        assert!(!tmp.path().join("missing").exists());
    }

    #[test]
    fn changing_a_link_after_reading_keeps_the_write_in_the_locked_directory() {
        let tmp = tempfile::tempdir().unwrap();
        let dir = tmp.path().join("settings");
        fs::create_dir(&dir).unwrap();
        let first = dir.join("config.toml");
        let second = tmp.path().join("other.toml");
        let link = tmp.path().join("config.toml");
        fs::write(&first, "# first\n").unwrap();
        fs::write(&second, "# second\n").unwrap();
        symlink("settings/config.toml", &link).unwrap();

        let file = lock(&link).unwrap();
        let other = File::open(&dir).unwrap();
        assert_matches!(other.try_lock(), Err(fs::TryLockError::WouldBlock));
        let mut text = file.read().unwrap().unwrap();
        fs::remove_file(&link).unwrap();
        symlink("other.toml", &link).unwrap();
        text.push_str("[ui]\nicons = false\n");
        file.write_atomic(&text, BY_UMASK).unwrap();

        assert_eq!(
            fs::read_to_string(&first).unwrap(),
            "# first\n[ui]\nicons = false\n"
        );
        assert_eq!(fs::read_link(&link).unwrap(), Path::new("other.toml"));
        assert_eq!(fs::read_to_string(&second).unwrap(), "# second\n");
    }

    #[test]
    fn a_first_save_keeps_the_directory_it_locked_through_a_link() {
        let tmp = tempfile::tempdir().unwrap();
        let link = tmp.path().join("state");
        fs::create_dir(tmp.path().join("first")).unwrap();
        fs::create_dir(tmp.path().join("second")).unwrap();
        symlink("first", &link).unwrap();
        let file = lock(&link.join("history.toml")).unwrap();
        fs::remove_file(&link).unwrap();
        symlink("second", &link).unwrap();
        file.write_atomic("command", PRIVATE).unwrap();
        assert!(tmp.path().join("first/history.toml").is_file());
        assert!(!tmp.path().join("second/history.toml").exists());
    }

    #[test]
    fn a_link_substituted_at_the_locked_name_is_not_read_even_if_it_points_to_the_original() {
        let tmp = tempfile::tempdir().unwrap();
        let path = tmp.path().join("history.toml");
        let moved = tmp.path().join("moved");
        fs::write(&path, "[[command]]\ncommand = 'ls'\ntime = 1\n").unwrap();
        let file = lock(&path).unwrap();
        fs::rename(&path, &moved).unwrap();
        symlink(&moved, &path).unwrap();
        assert_matches!(
            file.load(crate::History::from_toml),
            Err(ConfigError::Read { .. })
        );
    }

    #[test]
    fn a_link_substituted_after_reading_cannot_make_history_public() {
        let tmp = tempfile::tempdir().unwrap();
        let path = tmp.path().join("history.toml");
        let alias = tmp.path().join("alias");
        let public = tmp.path().join("public");
        fs::write(&path, "private").unwrap();
        fs::set_permissions(&path, fs::Permissions::from_mode(PRIVATE)).unwrap();
        symlink(&path, &alias).unwrap();
        fs::write(&public, "other").unwrap();
        fs::set_permissions(&public, fs::Permissions::from_mode(0o644)).unwrap();

        let file = lock(&alias).unwrap();
        let text = file.read().unwrap().unwrap();
        fs::remove_file(&path).unwrap();
        symlink(&public, &path).unwrap();
        assert_matches!(
            file.write_atomic(&text, PRIVATE),
            Err(ConfigError::Write { .. })
        );
        assert_eq!(fs::read_link(&path).unwrap(), public);
        assert_eq!(fs::read_to_string(&public).unwrap(), "other");
    }

    #[test]
    fn replacing_a_private_file_after_reading_cannot_widen_its_permissions() {
        let tmp = tempfile::tempdir().unwrap();
        let path = tmp.path().join("history.toml");
        let replacement = tmp.path().join("replacement");
        fs::write(&path, "private").unwrap();
        fs::set_permissions(&path, fs::Permissions::from_mode(PRIVATE)).unwrap();
        let file = lock(&path).unwrap();
        let text = file.read().unwrap().unwrap();
        fs::write(&replacement, "public").unwrap();
        fs::set_permissions(&replacement, fs::Permissions::from_mode(0o644)).unwrap();
        fs::rename(&replacement, &path).unwrap();
        assert_matches!(
            file.write_atomic(&text, PRIVATE),
            Err(ConfigError::Write { .. })
        );
        assert_eq!(fs::read_to_string(&path).unwrap(), "public");
    }

    #[test]
    fn a_mode_change_on_the_same_file_stops_the_save() {
        let tmp = tempfile::tempdir().unwrap();
        let path = tmp.path().join("history.toml");
        fs::write(&path, "old").unwrap();
        fs::set_permissions(&path, fs::Permissions::from_mode(PRIVATE)).unwrap();
        let file = lock(&path).unwrap();
        assert_eq!(file.read().unwrap().as_deref(), Some("old"));
        fs::set_permissions(&path, fs::Permissions::from_mode(0o644)).unwrap();
        assert!(file.write_atomic("new", PRIVATE).is_err());
        assert_eq!(fs::read_to_string(&path).unwrap(), "old");
    }

    #[test]
    fn a_dangling_link_that_now_resolves_is_neither_read_nor_replaced() {
        let tmp = tempfile::tempdir().unwrap();
        let path = tmp.path().join("config.toml");
        let target = tmp.path().join("target");
        symlink(&target, &path).unwrap();
        let file = lock(&path).unwrap();
        assert_eq!(file.read().unwrap(), None);
        fs::write(&target, "other").unwrap();
        assert!(file.read().is_err());
        assert!(file.write_atomic("new", BY_UMASK).is_err());
        assert_eq!(fs::read_link(&path).unwrap(), target);
        assert_eq!(fs::read_to_string(&target).unwrap(), "other");
    }

    #[test]
    fn a_link_substituted_while_writing_is_left_in_place() {
        let tmp = tempfile::tempdir().unwrap();
        let path = tmp.path().join("history.toml");
        let replacement = tmp.path().join("replacement");
        fs::write(&replacement, "other").unwrap();
        let file = lock(&path).unwrap();
        let temporary = temporary_path(&path);
        let result = create(&temporary, PRIVATE, Some(&file), |output| {
            output.write_all(b"private")?;
            symlink(&replacement, &path)
        });
        assert!(result.is_err());
        assert_eq!(fs::read_link(&path).unwrap(), replacement);
        assert!(!temporary.exists());
    }

    #[test]
    fn init_leaves_a_looping_link_alone_even_with_force() {
        let tmp = tempfile::tempdir().unwrap();
        let path = tmp.path().join("config.toml");
        symlink("config.toml", &path).unwrap();
        assert_matches!(
            write_new(&path, "new", false),
            Err(ConfigError::AlreadyExists { .. })
        );
        assert_matches!(
            write_new(&path, "new", true),
            Err(ConfigError::Write { .. })
        );
        assert_eq!(fs::read_link(&path).unwrap(), Path::new("config.toml"));
    }

    #[test]
    fn a_dangling_link_that_now_loops_is_left_alone() {
        let tmp = tempfile::tempdir().unwrap();
        let path = tmp.path().join("config.toml");
        symlink("target", &path).unwrap();
        let file = lock(&path).unwrap();
        symlink("config.toml", tmp.path().join("target")).unwrap();
        assert_matches!(
            file.write_atomic("new", BY_UMASK),
            Err(ConfigError::Write { .. })
        );
        assert_eq!(fs::read_link(&path).unwrap(), Path::new("target"));
    }

    #[test]
    fn a_new_file_takes_the_mode_it_is_given_less_the_umask() {
        let tmp = tempfile::tempdir().unwrap();
        let path = |name: &str| tmp.path().join(name);
        let mode = |name: &str| fs::metadata(path(name)).unwrap().permissions().mode() & 0o7777;
        fs::write(path("plain"), "").unwrap();
        write_new(&path("new"), "", false).unwrap();
        write_new(&path("forced"), "", true).unwrap();
        lock(&path("shared"))
            .unwrap()
            .write_atomic("", BY_UMASK)
            .unwrap();
        lock(&path("private"))
            .unwrap()
            .write_atomic("", PRIVATE)
            .unwrap();
        for name in ["new", "forced", "shared"] {
            assert_eq!(mode(name), mode("plain"), "{name}");
        }
        assert_eq!(mode("private"), 0o600);
    }

    #[test]
    fn the_first_save_locks_the_directory_it_creates() {
        let tmp = tempfile::tempdir().unwrap();
        let parent = tmp.path().join("missing/noc");
        let _held = lock(&parent.join("config.toml")).unwrap();
        let other = File::open(parent).unwrap();
        assert_matches!(other.try_lock(), Err(fs::TryLockError::WouldBlock));
    }

    #[test]
    fn a_config_name_alone_uses_the_working_directory() {
        let path = Path::new("config.toml");
        let file = lock_entry(path).unwrap();
        assert_eq!(file.path(), fs::canonicalize(".").unwrap().join(path));
    }

    #[test]
    fn init_does_not_create_a_file_for_a_directory_path() {
        let tmp = tempfile::tempdir().unwrap();
        let path = tmp.path().join("missing/");
        for force in [false, true] {
            assert!(write_new(&path, "new", force).is_err());
        }
        assert!(!tmp.path().join("missing").exists());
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
