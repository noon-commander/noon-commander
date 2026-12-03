//! Go to directory, `g d`, as mc's Quick cd: a path typed as for `cd` in a shell, read from
//! the directory of the active panel.

use std::path::{Component, Path, PathBuf};

use noc_vfs::{Location, RemotePath};

/// Where `cd <text>` leads from `here`, as a shell reads it, without asking the file system:
///
/// - `-` is `previous`, the directory the panel showed before;
/// - `host:path` is on that host, scp-style: the text before the first `:` is not empty and
///   has no `/` (write `./a:b` for a local name with a colon); `host:` alone, `host:~` and
///   `host:~/…` start at its home directory, a relative path too;
/// - `:path`, with no host, is local, from a host too: `:` alone is `last_local`, the panel's
///   last local directory, and a relative path starts there (write `./:a` for a name that
///   starts with a colon);
/// - `~` and `~/…` are the home directory, `home` locally and the remote one on a host;
/// - `/…` is absolute on the panel's side: local, or on its host;
/// - anything else is relative to `here`; from the volumes and hosts, to `home`.
///
/// `.` and `..` are resolved by name, as a shell's `cd` does by default. A remote path from the
/// home directory stays relative, `.` for the home directory itself, as only the server knows
/// where that is ([`from_home`]). `None` for empty text, and for `-` without a directory before.
pub(crate) fn target(
    text: &str,
    here: &Location,
    home: &Path,
    last_local: &Path,
    previous: Option<&Location>,
) -> Option<Location> {
    let text = text.trim();
    if text.is_empty() {
        return None;
    }
    if text == "-" {
        return previous.cloned();
    }
    Some(directory(text, here, home, Some(last_local), |_| true))
}

/// The directory that `text` names from `here`, as [`target`] reads it, for completion: the
/// empty text is `here` itself (the home directory from the volumes and hosts), `host:`
/// starts a host only where `is_host` takes it, and `:` the local directory `last_local` only
/// where there is one; else the text is a local name with a colon.
pub(crate) fn directory(
    text: &str,
    here: &Location,
    home: &Path,
    last_local: Option<&Path>,
    is_host: impl Fn(&str) -> bool,
) -> Location {
    if let Some(dir) = last_local
        && let Some(rest) = text.strip_prefix(':')
    {
        return Location::Local(local(dir, home, rest));
    }
    if let Location::Remote { host, path } = Location::parse(text)
        && is_host(&host)
    {
        return remote(&host, &RemotePath::default(), path.as_bytes());
    }
    match here {
        Location::Remote { host, path } => remote(host, path, text.as_bytes()),
        Location::Local(dir) => Location::Local(local(dir, home, text)),
    }
}

/// `text` from the local directory `dir`.
fn local(dir: &Path, home: &Path, text: &str) -> PathBuf {
    let (base, rest) = match text.strip_prefix('~') {
        Some("") => (home, ""),
        Some(rest) if rest.starts_with('/') => (home, &rest[1..]),
        _ => (dir, text),
    };
    local_by_name(&base.join(rest))
}

/// `location` with `.` and `..` resolved by name, as [`target`] reads them, for a path typed
/// in another dialog.
pub(crate) fn normalize(location: Location) -> Location {
    match location {
        Location::Local(path) => Location::Local(local_by_name(&path)),
        Location::Remote { host, path } => {
            let root: &[u8] = if path.is_absolute() { b"/" } else { b"" };
            Location::Remote {
                host,
                path: by_name(root, path.as_bytes()),
            }
        }
    }
}

/// The local `path`, `.` and `..` resolved by name.
fn local_by_name(path: &Path) -> PathBuf {
    let mut normal = PathBuf::new();
    for component in path.components() {
        match component {
            Component::ParentDir => {
                normal.pop();
            }
            Component::CurDir => {}
            other => normal.push(other),
        }
    }
    normal
}

/// `text` from the directory `dir` on `host`; `~` and `~/…` from its home directory.
fn remote(host: &str, dir: &RemotePath, text: &[u8]) -> Location {
    let path = match text.strip_prefix(b"~") {
        Some(rest) if rest.is_empty() || rest.starts_with(b"/") => by_name(b"", rest),
        _ if text.starts_with(b"/") => by_name(b"/", text),
        _ => by_name(dir.as_bytes(), text),
    };
    Location::Remote {
        host: host.to_owned(),
        path,
    }
}

/// `path` on a host whose home directory is `home`, absolute: a relative one starts there.
pub(crate) fn from_home(home: &RemotePath, path: &RemotePath) -> RemotePath {
    if path.is_absolute() {
        return path.clone();
    }
    by_name(home.as_bytes(), path.as_bytes())
}

/// `path` from the directory `dir`, `.` and `..` resolved by name; `..` above the start of a
/// relative `dir` stays, for the server, and nothing left of one is the home directory, `.`.
fn by_name(dir: &[u8], path: &[u8]) -> RemotePath {
    let absolute = dir.starts_with(b"/");
    let mut parts: Vec<&[u8]> = Vec::new();
    for part in components(dir).chain(components(path)) {
        match part {
            b"." => {}
            b".." if !absolute && parts.last().is_none_or(|last| *last == b"..") => {
                parts.push(part);
            }
            b".." => {
                parts.pop();
            }
            name => parts.push(name),
        }
    }
    let mut bytes = Vec::new();
    if absolute {
        bytes.push(b'/');
    }
    bytes.extend_from_slice(&parts.join(&b'/'));
    if bytes.is_empty() {
        bytes.push(b'.');
    }
    RemotePath::from(bytes)
}

/// The names in a path, without empty ones.
fn components(path: &[u8]) -> impl Iterator<Item = &[u8]> {
    path.split(|&byte| byte == b'/')
        .filter(|part| !part.is_empty())
}

#[cfg(test)]
mod tests {
    use super::*;

    const HOME: &str = "/home/me";
    /// The last local directory of the panels of these tests.
    const LAST_LOCAL: &str = "/srv/www";

    fn local_at(path: &str) -> Location {
        Location::Local(PathBuf::from(path))
    }

    fn remote_at(host: &str, path: &str) -> Location {
        Location::Remote {
            host: host.to_owned(),
            path: RemotePath::from(path),
        }
    }

    fn cd(text: &str, here: &Location) -> Option<Location> {
        target(text, here, Path::new(HOME), Path::new(LAST_LOCAL), None)
    }

    #[test]
    fn local_paths_read_as_a_shell_reads_them() {
        let here = local_at("/srv/www");
        for (text, expected) in [
            ("logs", "/srv/www/logs"),
            ("  logs/ ", "/srv/www/logs"),
            ("./a/./b", "/srv/www/a/b"),
            ("..", "/srv"),
            ("../..", "/"),
            ("../../../..", "/"),
            ("../api/v1", "/srv/api/v1"),
            ("/etc", "/etc"),
            ("/etc/../var//log", "/var/log"),
            ("~", HOME),
            ("~/src/..", HOME),
            ("~/src", "/home/me/src"),
            ("~user", "/srv/www/~user"),
            ("./a:b", "/srv/www/a:b"),
            ("dir with space", "/srv/www/dir with space"),
        ] {
            assert_eq!(cd(text, &here), Some(local_at(expected)), "{text}");
        }
        assert_eq!(cd("", &here), None);
        assert_eq!(cd("   ", &here), None);
    }

    #[test]
    fn host_prefixes_open_hosts_scp_style() {
        let here = local_at("/srv");
        assert_eq!(cd("web:", &here), Some(remote_at("web", ".")));
        assert_eq!(
            cd("web:/var/log", &here),
            Some(remote_at("web", "/var/log"))
        );
        assert_eq!(cd("web:~", &here), Some(remote_at("web", ".")));
        assert_eq!(cd("web:~/app", &here), Some(remote_at("web", "app")));
        assert_eq!(cd("web:app/../lib", &here), Some(remote_at("web", "lib")));
        assert_eq!(
            cd("a/b:c", &here),
            Some(local_at("/srv/a/b:c")),
            "a slash before the colon is local"
        );
    }

    #[test]
    fn on_a_host_paths_stay_on_it() {
        let here = remote_at("web", "/var/www");
        assert_eq!(cd("../log", &here), Some(remote_at("web", "/var/log")));
        assert_eq!(cd("/etc", &here), Some(remote_at("web", "/etc")));
        assert_eq!(cd("../../..", &here), Some(remote_at("web", "/")));
        // The home directory, not where the host opens, which the empty path is.
        assert_eq!(cd("~", &here), Some(remote_at("web", ".")));
        assert_eq!(cd("~/", &here), Some(remote_at("web", ".")));
        assert_eq!(cd("~/app", &here), Some(remote_at("web", "app")));
        assert_eq!(cd("~//app", &here), Some(remote_at("web", "app")));
        assert_eq!(cd("~/..", &here), Some(remote_at("web", "..")));
        assert_eq!(cd("db:/srv", &here), Some(remote_at("db", "/srv")));
        // From the remote home directory, before the server says where it is.
        let home = remote_at("web", "");
        assert_eq!(cd("app", &home), Some(remote_at("web", "app")));
        assert_eq!(cd("app/..", &home), Some(remote_at("web", ".")));
        assert_eq!(cd("..", &home), Some(remote_at("web", "..")));
        assert_eq!(cd("../../x/..", &home), Some(remote_at("web", "../..")));
    }

    #[test]
    fn paths_from_the_home_directory_become_absolute_once_it_is_known() {
        let home = RemotePath::from("/home/me");
        for (path, expected) in [
            ("", "/home/me"),
            (".", "/home/me"),
            ("..", "/home"),
            ("../../../..", "/"),
            ("app/./x/..", "/home/me/app"),
            ("../other", "/home/other"),
            ("/etc/../var", "/etc/../var"),
        ] {
            assert_eq!(
                from_home(&home, &RemotePath::from(path)),
                RemotePath::from(expected),
                "{path}"
            );
        }
    }

    #[test]
    fn a_colon_without_a_host_is_local_from_a_host_too() {
        for here in [remote_at("web", "/var/www"), local_at("/etc")] {
            for (text, expected) in [
                (":", LAST_LOCAL),
                (" : ", LAST_LOCAL),
                (":logs", "/srv/www/logs"),
                (":..", "/srv"),
                (":/etc/../var", "/var"),
                (":~", HOME),
                (":~/src", "/home/me/src"),
                (":db:x", "/srv/www/db:x"),
            ] {
                assert_eq!(
                    cd(text, &here),
                    Some(local_at(expected)),
                    "{text} from {here:?}"
                );
            }
        }
        assert_eq!(
            cd("./:a", &remote_at("web", "/var")),
            Some(remote_at("web", "/var/:a")),
            "a name that starts with a colon"
        );
        assert_eq!(cd("./:a", &local_at("/etc")), Some(local_at("/etc/:a")));
    }

    #[test]
    fn directories_for_completion_take_only_the_hosts_they_are_told() {
        let here = local_at("/srv");
        let home = Path::new(HOME);
        let last = Some(Path::new(LAST_LOCAL));
        assert_eq!(directory("", &here, home, last, |_| true), here);
        assert_eq!(
            directory("web:/var/", &here, home, last, |host| host == "web"),
            remote_at("web", "/var")
        );
        assert_eq!(
            directory("db:x/", &here, home, last, |host| host == "web"),
            local_at("/srv/db:x")
        );
        assert_eq!(directory("a/../", &here, home, last, |_| false), here);
        let web = remote_at("web", "/var");
        assert_eq!(
            directory(":a/", &web, home, last, |_| false),
            local_at("/srv/www/a")
        );
        assert_eq!(
            directory(":a/", &web, home, None, |_| false),
            remote_at("web", "/var/:a"),
            "without a local directory, a colon is a name"
        );
    }

    #[test]
    fn a_dash_goes_back() {
        let here = local_at("/srv");
        let before = remote_at("web", "/var");
        assert_eq!(
            target(
                "-",
                &here,
                Path::new(HOME),
                Path::new(LAST_LOCAL),
                Some(&before)
            ),
            Some(before)
        );
        assert_eq!(cd("-", &here), None);
        assert_eq!(cd("-x", &here), Some(local_at("/srv/-x")));
    }
}
