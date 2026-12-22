use std::assert_matches;
use std::fs;
use std::os::unix::ffi::OsStrExt as _;
use std::os::unix::fs::{PermissionsExt as _, symlink};
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use noc_vfs::{LocalDir, LocalFs, RemotePath, VfsPath};
use tokio::sync::mpsc;
use tokio_util::sync::CancellationToken;

use super::*;
use crate::job::Resolution;
use crate::testing::{self, names};

fn report<P: VfsPath>(path: &P) -> String {
    path.display()
}

/// `this`, and the same for every later taken name.
fn all(this: Choice) -> Conflict {
    Conflict {
        this,
        rest: Rest::Same,
    }
}

/// Renames to `path`, and asks about the next.
fn rename_to(path: &Path) -> Conflict {
    Conflict::once(Choice::Rename(path.as_os_str().as_bytes().to_vec()))
}

/// What a copy reported.
#[derive(Debug, Default)]
struct Seen {
    failed: Vec<String>,
    /// The step of each failure.
    steps: Vec<Step>,
    /// The error of each failure.
    reasons: Vec<String>,
    /// `bytes_copied` as each failure came.
    copied_at_failures: Vec<u64>,
    bytes: Vec<(u64, u64)>,
    /// The directories of each report of progress.
    dirs: Vec<Option<Tally>>,
    /// The entries skipped and the failures left, as the last report of progress said.
    setbacks: (u64, u64),
    /// The entry of each report of progress, and where it goes.
    at: Vec<(String, Option<String>)>,
    /// The bytes of the entry at hand of each report of progress.
    files: Vec<Option<Tally>>,
    /// The largest `bytes_copied` reported.
    copied: u64,
    /// Each taken name: the target, and the sizes of the source and the target.
    exists: Vec<(String, Option<u64>, Option<u64>)>,
    /// The free name each question offered.
    free: Vec<String>,
    /// Each report of counting: how many reports of progress came before it, and how many
    /// entries it had found, with the directories among them and their bytes.
    scanned: Vec<(usize, u64, u64, u64)>,
    /// Each source a move placed, and where.
    placed: Vec<(String, String)>,
}

/// The answers a copy gets, in turn, and whether it is cancelled once data has moved.
#[derive(Default)]
struct Script<'a> {
    failures: &'a [Decision],
    conflicts: &'a [Conflict],
    cancel_midway: bool,
}

/// Copies with `answers` for failures; cancels once data has moved if `cancel_midway`.
async fn run<A: Vfs, B: Vfs>(
    from: (&A, Vec<A::Path>),
    to: (&B, B::Path),
    options: CopyOptions,
    answers: &[Decision],
    cancel_midway: bool,
) -> (Outcome, Seen) {
    let script = Script {
        failures: answers,
        conflicts: &[],
        cancel_midway,
    };
    run_script(from, to, options, script).await
}

async fn run_script<A: Vfs, B: Vfs>(
    (from, sources): (&A, Vec<A::Path>),
    (to, target): (&B, B::Path),
    options: CopyOptions,
    script: Script<'_>,
) -> (Outcome, Seen) {
    let (events, incoming) = mpsc::unbounded_channel();
    let cancel = CancellationToken::new();
    let mut reporter = Reporter::new(events, cancel.clone());
    let job = async {
        let from = Endpoint {
            vfs: from,
            report: &report::<A::Path>,
        };
        let to = Endpoint {
            vfs: to,
            report: &report::<B::Path>,
        };
        let outcome = copy(from, sources, to, target, options, &mut reporter).await;
        drop(reporter);
        outcome
    };
    tokio::join!(job, listen(incoming, &cancel, script))
}

/// Copies within `vfs`, with the answers of `script`.
async fn run_within<V: Vfs>(
    vfs: &V,
    sources: Vec<V::Path>,
    target: V::Path,
    options: CopyOptions,
    script: Script<'_>,
) -> (Outcome, Seen) {
    let (events, incoming) = mpsc::unbounded_channel();
    let cancel = CancellationToken::new();
    let mut reporter = Reporter::new(events, cancel.clone());
    let job = async {
        let side = Endpoint {
            vfs,
            report: &report::<V::Path>,
        };
        let outcome = copy_within(side, sources, target, options, &mut reporter).await;
        drop(reporter);
        outcome
    };
    tokio::join!(job, listen(incoming, &cancel, script))
}

/// Moves within `vfs`, with the answers of `script`.
async fn run_move<V: Vfs>(
    vfs: &V,
    sources: Vec<V::Path>,
    target: V::Path,
    script: Script<'_>,
) -> (Outcome, Seen) {
    let (events, incoming) = mpsc::unbounded_channel();
    let cancel = CancellationToken::new();
    let mut reporter = Reporter::new(events, cancel.clone());
    let job = async {
        let side = Endpoint {
            vfs,
            report: &report::<V::Path>,
        };
        let outcome = move_within(side, sources, target, BOTH, &mut reporter).await;
        drop(reporter);
        outcome
    };
    tokio::join!(job, listen(incoming, &cancel, script))
}

/// Takes the reports of a job and answers its questions from `script`.
async fn listen(
    mut incoming: mpsc::UnboundedReceiver<Event<String>>,
    cancel: &CancellationToken,
    script: Script<'_>,
) -> Seen {
    let mut seen = Seen::default();
    let mut failures = script.failures.iter();
    let mut conflicts = script.conflicts.iter();
    while let Some(event) = incoming.recv().await {
        match event {
            Event::Scanning {
                items, dirs, bytes, ..
            } => {
                seen.scanned.push((seen.bytes.len(), items, dirs, bytes));
            }
            Event::Progress(progress) => {
                seen.bytes.push((progress.bytes_done, progress.bytes_total));
                seen.dirs.push(progress.dirs);
                seen.setbacks = (progress.skipped, progress.errors);
                seen.at
                    .push((progress.current.clone(), progress.target.clone()));
                seen.files.push(progress.file);
                let file = progress.file.unwrap_or_default();
                assert!(file.done <= file.total, "{progress:?}");
                assert!(progress.bytes_done <= progress.bytes_total, "{progress:?}");
                assert!(progress.bytes_copied >= seen.copied, "it never goes back");
                seen.copied = progress.bytes_copied;
                if script.cancel_midway && progress.bytes_done > 0 {
                    cancel.cancel();
                }
            }
            Event::Failed {
                path,
                step,
                error,
                reply,
            } => {
                seen.failed.push(path);
                seen.steps.push(step);
                seen.reasons.push(error.to_string());
                seen.copied_at_failures.push(seen.copied);
                let answer = *failures.next().expect("an answer for each failure");
                let _ = reply.send(Resolution::once(answer));
            }
            Event::Exists {
                target,
                source_metadata,
                target_metadata,
                free,
                reply,
                ..
            } => {
                let sizes = (source_metadata.size, target_metadata.size);
                seen.exists.push((target, sizes.0, sizes.1));
                seen.free.push(String::from_utf8(free).unwrap());
                let answer = conflicts
                    .next()
                    .expect("an answer for each taken name")
                    .clone();
                let _ = reply.send(answer);
            }
            Event::Placed { source, target } => seen.placed.push((source, target)),
        }
    }
    seen
}

/// `source` placed at `target`, as a move reports it.
fn placed(source: &Path, target: &Path) -> (String, String) {
    (report(&source.to_path_buf()), report(&target.to_path_buf()))
}

const BOTH: CopyOptions = CopyOptions {
    preserve: true,
    atomic: true,
    remove_sources: false,
    overwrite: false,
};

fn at(seconds: u64) -> SystemTime {
    UNIX_EPOCH + Duration::from_secs(seconds)
}

fn set_modified(path: &Path, time: SystemTime) {
    let times = fs::FileTimes::new().set_modified(time);
    fs::File::open(path).unwrap().set_times(times).unwrap();
}

fn modified(path: &Path) -> SystemTime {
    fs::metadata(path).unwrap().modified().unwrap()
}

fn mode(path: &Path) -> u32 {
    fs::metadata(path).unwrap().permissions().mode() & 0o7777
}

/// `src/dir` with `a`, `sub/b`, a link to `a`, and a link to nothing; and `src/file`. Files
/// and directories have times in whole seconds, which SFTP keeps.
fn sources(root: &Path) -> PathBuf {
    let src = root.join("src");
    let dir = src.join("dir");
    fs::create_dir_all(dir.join("sub")).unwrap();
    fs::write(dir.join("a"), "0123456789").unwrap();
    fs::write(dir.join("sub/b"), vec![7; 100_000]).unwrap();
    fs::write(src.join("file"), "f").unwrap();
    symlink("a", dir.join("link")).unwrap();
    symlink("missing", dir.join("dangling")).unwrap();
    fs::set_permissions(dir.join("a"), fs::Permissions::from_mode(0o640)).unwrap();
    fs::set_permissions(dir.join("sub"), fs::Permissions::from_mode(0o751)).unwrap();
    for (name, seconds) in [("dir/a", 1_000), ("dir/sub/b", 2_000), ("file", 3_000)] {
        set_modified(&src.join(name), at(seconds));
    }
    set_modified(&dir.join("sub"), at(4_000));
    set_modified(&dir, at(5_000));
    src
}

/// Checks a copy of `src/dir` at `dir`.
fn check_dir(dir: &Path) {
    assert_eq!(fs::read_to_string(dir.join("a")).unwrap(), "0123456789");
    assert_eq!(fs::read(dir.join("sub/b")).unwrap(), vec![7; 100_000]);
    assert_eq!(fs::read_link(dir.join("link")).unwrap(), Path::new("a"));
    assert_eq!(
        fs::read_link(dir.join("dangling")).unwrap(),
        Path::new("missing")
    );
    assert_eq!(modified(&dir.join("a")), at(1_000));
    assert_eq!(modified(&dir.join("sub/b")), at(2_000));
    assert_eq!(modified(&dir.join("sub")), at(4_000));
    assert_eq!(modified(dir), at(5_000), "after what went into it");
    assert_eq!(mode(&dir.join("a")), 0o640);
    assert_eq!(mode(&dir.join("sub")), 0o751);
}

/// Names in the tree under `dir` that look temporary.
fn leftovers(dir: &Path) -> Vec<PathBuf> {
    let mut found = Vec::new();
    for entry in fs::read_dir(dir).unwrap() {
        let path = entry.unwrap().path();
        if path.to_string_lossy().contains(".noc-") {
            found.push(path.clone());
        }
        if path.is_dir() && !path.is_symlink() {
            found.extend(leftovers(&path));
        }
    }
    found
}

#[tokio::test]
async fn copies_trees_into_a_directory_with_links_and_attributes() {
    let root = tempfile::tempdir().unwrap();
    let src = sources(root.path());
    let dst = root.path().join("dst");
    fs::create_dir(&dst).unwrap();
    let sources = vec![src.join("dir"), src.join("file")];
    let (outcome, seen) = run(
        (&LocalFs, sources),
        (&LocalFs, dst.clone()),
        BOTH,
        &[],
        false,
    )
    .await;
    assert!(seen.failed.is_empty(), "{seen:?}");
    assert!(seen.placed.is_empty(), "a copy moves nothing");
    // dir, a, sub, b, link, dangling, and file.
    assert_eq!(
        outcome,
        Outcome {
            done: 7,
            skipped: 0,
            aborted: false
        }
    );
    check_dir(&dst.join("dir"));
    assert_eq!(modified(&dst.join("file")), at(3_000));
    assert_eq!(leftovers(&dst), Vec::<PathBuf>::new());
    let total = 10 + 100_000 + 1;
    assert!(
        seen.bytes.iter().all(|(_, of)| *of == total),
        "{:?}",
        seen.bytes
    );
    assert_eq!(seen.bytes.iter().map(|(done, _)| *done).max(), Some(total));
    assert_eq!(seen.copied, total);
    // dir and sub, done before file, the last.
    assert!(
        seen.dirs
            .iter()
            .all(|dirs| dirs.is_some_and(|dirs| dirs.total == 2))
    );
    assert_eq!(seen.dirs.last(), Some(&Some(Tally { done: 2, total: 2 })));
}

#[tokio::test]
async fn an_aborted_copy_keeps_the_attributes_of_the_directories_it_finished() {
    let root = tempfile::tempdir().unwrap();
    let src = sources(root.path());
    let dst = root.path().join("dst");
    // A file does not replace a directory: Abort, after `dir` is copied.
    fs::create_dir_all(dst.join("file")).unwrap();
    let sources = vec![src.join("dir"), src.join("file")];
    let (outcome, seen) = run(
        (&LocalFs, sources),
        (&LocalFs, dst.clone()),
        BOTH,
        &[Decision::Abort],
        false,
    )
    .await;
    assert!(outcome.aborted);
    assert_eq!(seen.failed, [report(&dst.join("file"))]);
    assert_eq!(seen.steps, [Step::Create]);
    check_dir(&dst.join("dir"));
}

#[tokio::test]
async fn a_move_finishes_each_directory_once_all_in_it_has_moved() {
    let root = tempfile::tempdir().unwrap();
    let src = sources(root.path());
    let dst = root.path().join("dst");
    fs::create_dir(&dst).unwrap();
    let (events, mut incoming) = mpsc::unbounded_channel();
    let mut reporter = Reporter::new(events, CancellationToken::new());
    let job = async {
        let side = Endpoint {
            vfs: &OtherDevice::default(),
            report: &report::<PathBuf>,
        };
        let moving = vec![src.join("dir"), src.join("file")];
        let outcome = move_within(side, moving, dst.clone(), BOTH, &mut reporter).await;
        drop(reporter);
        outcome
    };
    // As `file` starts to be copied, after the renames, `dir` is done with.
    let watch = async {
        let mut found = None;
        while let Some(event) = incoming.recv().await {
            if let Event::Progress(progress) = event
                && progress.bytes_total > 0
                && progress.current.ends_with("/file")
                && found.is_none()
            {
                found = Some((src.join("dir").exists(), modified(&dst.join("dir"))));
            }
        }
        found
    };
    let (outcome, found) = tokio::join!(job, watch);
    assert_eq!((outcome.done, outcome.aborted), (7, false));
    assert_eq!(found, Some((false, at(5_000))), "removed, with its time");
    check_dir(&dst.join("dir"));
}

#[tokio::test]
async fn one_source_takes_a_new_name_and_several_make_a_directory() {
    let root = tempfile::tempdir().unwrap();
    let src = sources(root.path());
    let renamed = root.path().join("renamed");
    let plain = CopyOptions {
        preserve: false,
        atomic: false,
        remove_sources: false,
        overwrite: false,
    };
    let one = vec![src.join("dir")];
    run(
        (&LocalFs, one),
        (&LocalFs, renamed.clone()),
        BOTH,
        &[],
        false,
    )
    .await;
    check_dir(&renamed);

    let new = root.path().join("new");
    let several = vec![src.join("dir/a"), src.join("file")];
    let (outcome, _) = run(
        (&LocalFs, several),
        (&LocalFs, new.clone()),
        plain,
        &[],
        false,
    )
    .await;
    assert_eq!(outcome.done, 2);
    assert_eq!(fs::read_to_string(new.join("file")).unwrap(), "f");
    assert_ne!(modified(&new.join("a")), at(1_000), "not preserved");
}

/// `dst/dir` with `a` and `sub/b` already there, older and newer than their sources.
fn taken(root: &Path) -> (PathBuf, PathBuf) {
    let src = sources(root);
    let dst = root.join("dst");
    fs::create_dir_all(dst.join("dir/sub")).unwrap();
    fs::write(dst.join("dir/a"), "older").unwrap();
    fs::write(dst.join("dir/sub/b"), "newer").unwrap();
    set_modified(&dst.join("dir/a"), at(500));
    set_modified(&dst.join("dir/sub/b"), at(9_000));
    (src, dst)
}

async fn copy_taken(root: &Path, conflicts: &[Conflict]) -> (Outcome, Seen, PathBuf) {
    let (src, dst) = taken(root);
    let script = Script {
        conflicts,
        ..Script::default()
    };
    let sources = vec![src.join("dir")];
    let (outcome, seen) =
        run_script((&LocalFs, sources), (&LocalFs, dst.clone()), BOTH, script).await;
    (outcome, seen, dst.join("dir"))
}

#[tokio::test]
async fn a_taken_name_asks_and_directories_merge() {
    let root = tempfile::tempdir().unwrap();
    let answers = [
        Conflict::once(Choice::Overwrite),
        Conflict::once(Choice::Skip),
    ];
    let (outcome, seen, dir) = copy_taken(root.path(), &answers).await;
    let a = dir.join("a").to_string_lossy().into_owned();
    assert_eq!(seen.exists[0], (a, Some(10), Some(5)), "with both sizes");
    assert_eq!(seen.exists.len(), 2);
    assert_eq!(fs::read_to_string(dir.join("a")).unwrap(), "0123456789");
    assert_eq!(fs::read_to_string(dir.join("sub/b")).unwrap(), "newer");
    // dir and sub (merged), a, link, and dangling; b stays.
    assert_eq!((outcome.done, outcome.skipped), (5, 1));
    assert_eq!(leftovers(&dir), Vec::<PathBuf>::new());
    assert_eq!(seen.copied, 10, "only a moved data");
}

#[tokio::test]
async fn answers_for_all_ask_once() {
    let root = tempfile::tempdir().unwrap();
    let (_, seen, dir) = copy_taken(root.path(), &[all(Choice::Overwrite)]).await;
    assert_eq!(seen.exists.len(), 1);
    assert_eq!(
        fs::read_to_string(dir.join("sub/b")).unwrap().len(),
        100_000
    );

    let root = tempfile::tempdir().unwrap();
    let (_, seen, dir) = copy_taken(root.path(), &[all(Choice::Skip)]).await;
    assert_eq!(seen.exists.len(), 1);
    assert_eq!(fs::read_to_string(dir.join("a")).unwrap(), "older");
    assert_eq!(fs::read_to_string(dir.join("sub/b")).unwrap(), "newer");

    // The sources go in the order given, but what a directory holds goes in the order of its
    // listing, which differs between file systems: tmpfs lists the newest first.
    let root = tempfile::tempdir().unwrap();
    let (src, dst) = taken(root.path());
    let script = Script {
        conflicts: &[Conflict::once(Choice::Abort)],
        ..Script::default()
    };
    let sources = vec![src.join("dir/a"), src.join("dir/link")];
    let dir = dst.join("dir");
    let (outcome, seen) =
        run_script((&LocalFs, sources), (&LocalFs, dir.clone()), BOTH, script).await;
    assert!(outcome.aborted);
    assert_eq!(seen.exists.len(), 1);
    assert_eq!(fs::read_to_string(dir.join("a")).unwrap(), "older");
    assert!(!dir.join("link").exists(), "stopped there");
}

/// `src` and `dst` in `root`, each with `files`: a name, and what the file holds there.
fn both_sides(root: &Path, files: &[(&str, &str, &str)]) -> (PathBuf, PathBuf) {
    let (src, dst) = (root.join("src"), root.join("dst"));
    fs::create_dir(&src).unwrap();
    fs::create_dir(&dst).unwrap();
    for (name, source, target) in files {
        fs::write(src.join(name), source).unwrap();
        if !target.is_empty() {
            fs::write(dst.join(name), target).unwrap();
        }
    }
    (src, dst)
}

/// Copies `asked`, then files whose targets are older, newer, smaller, and larger than their
/// sources, into a directory that has them all; skips the first, with `rest` for the others.
/// The names of those replaced.
async fn replaced_by(rest: Rest) -> Vec<&'static str> {
    let root = tempfile::tempdir().unwrap();
    let files = [
        ("asked", "s", "t", 1, 1),
        ("older", "s", "t", 2, 1),
        ("newer", "s", "t", 1, 2),
        ("smaller", "ss", "t", 1, 1),
        ("larger", "s", "tt", 1, 1),
    ];
    let contents: Vec<_> = files.iter().map(|file| (file.0, file.1, file.2)).collect();
    let (src, dst) = both_sides(root.path(), &contents);
    for (name, _, _, source, target) in files {
        set_modified(&src.join(name), at(source * 1_000));
        set_modified(&dst.join(name), at(target * 1_000));
    }
    let script = Script {
        conflicts: &[Conflict {
            this: Choice::Skip,
            rest,
        }],
        ..Script::default()
    };
    let sources = files.iter().map(|file| src.join(file.0)).collect();
    let (_, seen) = run_script((&LocalFs, sources), (&LocalFs, dst.clone()), BOTH, script).await;
    assert_eq!(seen.exists.len(), 1, "{rest:?}");
    files
        .iter()
        .map(|file| file.0)
        .filter(|name| fs::read_to_string(dst.join(name)).unwrap().starts_with('s'))
        .collect()
}

#[tokio::test]
async fn the_rest_are_replaced_by_their_times_or_sizes() {
    assert_eq!(replaced_by(Rest::OverwriteOlder).await, ["older"]);
    assert_eq!(replaced_by(Rest::OverwriteSmaller).await, ["smaller"]);
    assert_eq!(replaced_by(Rest::OverwriteLarger).await, ["larger"]);
    let differ = replaced_by(Rest::OverwriteSizeDiffers).await;
    assert_eq!(differ, ["smaller", "larger"]);
    assert_eq!(replaced_by(Rest::Same).await, Vec::<&str>::new());
}

#[tokio::test]
async fn rename_copies_to_another_name_and_asks_again_if_it_is_taken() {
    let root = tempfile::tempdir().unwrap();
    let files = [("a.txt", "new", "old"), ("a_2.txt", "", "taken")];
    let (src, dst) = both_sides(root.path(), &files);
    let script = Script {
        conflicts: &[
            rename_to(&dst.join("a_2.txt")),
            rename_to(&dst.join("b.txt")),
        ],
        ..Script::default()
    };
    let sources = vec![src.join("a.txt")];
    let (outcome, seen) =
        run_script((&LocalFs, sources), (&LocalFs, dst.clone()), BOTH, script).await;
    assert_eq!((outcome.done, outcome.skipped), (1, 0));
    let asked: Vec<_> = seen.exists.iter().map(|asked| asked.0.as_str()).collect();
    let (a, a_2) = (dst.join("a.txt"), dst.join("a_2.txt"));
    assert_eq!(asked, [a.to_str().unwrap(), a_2.to_str().unwrap()]);
    assert_eq!(seen.free, ["a_3.txt", "a_2_2.txt"], "free next to each");
    assert_eq!(fs::read_to_string(a).unwrap(), "old");
    assert_eq!(fs::read_to_string(a_2).unwrap(), "taken");
    assert_eq!(fs::read_to_string(dst.join("b.txt")).unwrap(), "new");
    assert_eq!(leftovers(&dst), Vec::<PathBuf>::new());
}

#[tokio::test]
async fn renaming_for_all_gives_the_rest_free_names_where_the_first_went() {
    let root = tempfile::tempdir().unwrap();
    let files = [("a", "new", "old"), ("b", "new", "old"), ("c", "new", "")];
    let (src, dst) = both_sides(root.path(), &files);
    let other = dst.join("other");
    fs::create_dir(&other).unwrap();
    fs::write(other.join("b"), "other").unwrap();
    let path = other.join("a").as_os_str().as_bytes().to_vec();
    let script = Script {
        conflicts: &[all(Choice::Rename(path))],
        ..Script::default()
    };
    let sources = ["a", "b", "c"].map(|name| src.join(name)).to_vec();
    let (outcome, seen) =
        run_script((&LocalFs, sources), (&LocalFs, dst.clone()), BOTH, script).await;
    assert_eq!((outcome.done, outcome.skipped), (3, 0));
    assert_eq!(seen.exists.len(), 1);
    let read = |path: PathBuf| fs::read_to_string(path).unwrap();
    assert_eq!(read(other.join("a")), "new");
    assert_eq!(read(other.join("b")), "other");
    assert_eq!(read(other.join("b_2")), "new");
    assert_eq!(
        (read(dst.join("a")), read(dst.join("b"))),
        ("old".into(), "old".into())
    );
    assert_eq!(read(dst.join("c")), "new", "a free name stays");
}

/// Where the last report of progress at `source` said it goes.
fn last_target(seen: &Seen, source: &Path) -> Option<String> {
    let source = source.to_str().unwrap();
    let at = seen.at.iter().rev().find(|(current, _)| current == source);
    at.and_then(|(_, target)| target.clone())
}

#[tokio::test]
async fn reports_say_where_each_entry_goes_under_its_new_name() {
    let root = tempfile::tempdir().unwrap();
    // An empty file and a symlink have no bytes to report after the question.
    let files = [
        ("empty", "", "old"),
        ("full", "new", "old"),
        ("free", "new", ""),
    ];
    let (src, dst) = both_sides(root.path(), &files);
    symlink("full", src.join("link")).unwrap();
    fs::write(dst.join("link"), "old").unwrap();
    let path = dst.join("empty_2").as_os_str().as_bytes().to_vec();
    let script = Script {
        conflicts: &[all(Choice::Rename(path))],
        ..Script::default()
    };
    let names = ["empty", "link", "full", "free"];
    let sources = names.map(|name| src.join(name)).to_vec();
    let options = CopyOptions {
        remove_sources: true,
        ..BOTH
    };
    let (outcome, seen) = run_script(
        (&LocalFs, sources),
        (&LocalFs, dst.clone()),
        options,
        script,
    )
    .await;
    assert_eq!(outcome.done, 4, "{seen:?}");
    let to = |name: &str| Some(dst.join(name).to_str().unwrap().to_owned());
    let went = [
        ("empty", "empty_2"),
        ("link", "link_2"),
        ("full", "full_2"),
        ("free", "free"),
    ];
    for (name, target) in went {
        assert_eq!(last_target(&seen, &src.join(name)), to(target), "{name}");
    }
    assert!(seen.at.iter().all(|(_, target)| target.is_some()));
    let went = went.map(|(name, target)| placed(&src.join(name), &dst.join(target)));
    assert_eq!(seen.placed, went, "a move tells where each went");
}

#[tokio::test]
async fn reports_tell_the_bytes_of_the_file_at_hand() {
    let root = tempfile::tempdir().unwrap();
    let src = sources(root.path());
    let dst = root.path().join("dst");
    fs::create_dir(&dst).unwrap();
    let sources = vec![src.join("dir"), src.join("file")];
    let (_, seen) = run((&LocalFs, sources), (&LocalFs, dst), BOTH, &[], false).await;
    let of = |name: &str| -> Vec<Option<Tally>> {
        let path = report(&src.join(name));
        let reports = seen.at.iter().zip(&seen.files);
        let at = reports.filter(|((current, _), _)| *current == path);
        at.map(|(_, file)| *file).collect()
    };
    // A directory and a symlink have no data to move.
    for name in ["dir", "dir/sub", "dir/link", "dir/dangling"] {
        let files = of(name);
        assert!(
            !files.is_empty() && files.iter().all(Option::is_none),
            "{name}"
        );
    }
    // A file goes from none of its bytes to all of them.
    let b = of("dir/sub/b");
    assert!(b.iter().all(|file| file.unwrap().total == 100_000), "{b:?}");
    let done: Vec<_> = b.iter().map(|file| file.unwrap().done).collect();
    assert!(done.is_sorted(), "{done:?}");
    assert_eq!((done.first(), done.last()), (Some(&0), Some(&100_000)));
    let tally = |done| Some(Tally { done, total: 1 });
    assert_eq!(of("file").first(), Some(&tally(0)));
    assert_eq!(of("file").last(), Some(&tally(1)));
}

#[tokio::test]
async fn a_move_renames_to_another_name() {
    let root = tempfile::tempdir().unwrap();
    let (src, dst) = both_sides(root.path(), &[("a", "new", "old")]);
    let script = Script {
        conflicts: &[rename_to(&dst.join("a_2"))],
        ..Script::default()
    };
    let (outcome, seen) = run_move(&LocalFs, vec![src.join("a")], dst.clone(), script).await;
    assert_eq!(outcome.done, 1);
    assert_eq!(seen.free, ["a_2"]);
    let a_2 = dst.join("a_2").to_str().map(str::to_owned);
    assert_eq!(last_target(&seen, &src.join("a")), a_2);
    assert_eq!(seen.placed, [placed(&src.join("a"), &dst.join("a_2"))]);
    assert!(!src.join("a").exists());
    assert_eq!(fs::read_to_string(dst.join("a")).unwrap(), "old");
    assert_eq!(fs::read_to_string(dst.join("a_2")).unwrap(), "new");
}

#[tokio::test]
async fn a_move_that_copies_across_devices_asks_once() {
    for (rename, name, there) in [(true, "a_2", "old"), (false, "a", "new")] {
        let root = tempfile::tempdir().unwrap();
        let (src, dst) = both_sides(root.path(), &[("a", "new", "old")]);
        let answer = if rename {
            rename_to(&dst.join("a_2"))
        } else {
            Conflict::once(Choice::Overwrite)
        };
        let script = Script {
            conflicts: &[answer],
            ..Script::default()
        };
        let device = OtherDevice::default();
        let (outcome, seen) = run_move(&device, vec![src.join("a")], dst.clone(), script).await;
        assert_eq!(outcome.done, 1, "{seen:?}");
        assert_eq!(seen.exists.len(), 1, "the copy asks no more");
        assert_eq!(seen.placed, [placed(&src.join("a"), &dst.join(name))]);
        assert!(!src.join("a").exists());
        assert_eq!(fs::read_to_string(dst.join(name)).unwrap(), "new");
        assert_eq!(fs::read_to_string(dst.join("a")).unwrap(), there);
    }
}

#[tokio::test]
async fn a_move_across_devices_asks_again_if_it_cannot_identify_the_approved_target() {
    for changed in [true, false] {
        let root = tempfile::tempdir().unwrap();
        let (src, dst) = both_sides(root.path(), &[("a", "new", "old")]);
        let device = OtherDevice {
            change_target: changed,
            incomplete: (!changed).then(|| dst.join("a")),
            ..OtherDevice::default()
        };
        let script = Script {
            conflicts: &[
                Conflict::once(Choice::Overwrite),
                Conflict::once(Choice::Skip),
            ],
            ..Script::default()
        };
        let (outcome, seen) = run_move(&device, vec![src.join("a")], dst.clone(), script).await;
        assert_eq!(seen.exists.len(), 2);
        assert_eq!(outcome.skipped, 1);
        let expected = if changed { "another" } else { "old" };
        assert_eq!(fs::read_to_string(dst.join("a")).unwrap(), expected);
        assert_eq!(fs::read_to_string(src.join("a")).unwrap(), "new");
    }
}

#[tokio::test]
async fn rename_copies_to_another_name_on_a_host() {
    let root = tempfile::tempdir().unwrap();
    let (src, dst) = both_sides(root.path(), &[("My Report.pdf", "new", "old")]);
    let Some((_server, sftp)) = testing::sftp_server(root.path()).await else {
        return;
    };
    let script = Script {
        conflicts: &[Conflict::once(Choice::Rename(
            b"dst/My Report 2.pdf".to_vec(),
        ))],
        ..Script::default()
    };
    let sources = vec![src.join("My Report.pdf")];
    let target = (&sftp, RemotePath::from("dst"));
    let (outcome, seen) = run_script((&LocalFs, sources), target, BOTH, script).await;
    assert_eq!(outcome.done, 1, "{seen:?}");
    assert_eq!(seen.free, ["My Report 2.pdf"]);
    let read = |name| fs::read_to_string(dst.join(name)).unwrap();
    assert_eq!(
        (read("My Report.pdf"), read("My Report 2.pdf")),
        ("old".into(), "new".into())
    );
    sftp.close().await.unwrap();
}

#[tokio::test]
async fn overwrite_replaces_without_asking() {
    let root = tempfile::tempdir().unwrap();
    let (src, dst) = taken(root.path());
    let options = CopyOptions {
        overwrite: true,
        ..BOTH
    };
    let sources = vec![src.join("dir/a")];
    let target = dst.join("dir/a");
    let (outcome, seen) = run_script(
        (&LocalFs, sources),
        (&LocalFs, target.clone()),
        options,
        Script::default(),
    )
    .await;
    assert_eq!(seen.exists.len(), 0);
    assert_eq!((outcome.done, outcome.skipped), (1, 0));
    assert_eq!(fs::read_to_string(&target).unwrap(), "0123456789");
    assert_eq!(leftovers(&dst.join("dir")), Vec::<PathBuf>::new());
}

#[tokio::test]
async fn a_file_does_not_replace_a_directory_or_go_through_a_link() {
    for atomic in [true, false] {
        let root = tempfile::tempdir().unwrap();
        let src = sources(root.path());
        let dst = root.path().join("dst");
        fs::create_dir_all(dst.join("dir/a")).unwrap();
        fs::write(root.path().join("elsewhere"), "keep").unwrap();
        fs::create_dir_all(dst.join("dir/sub")).unwrap();
        symlink(root.path().join("elsewhere"), dst.join("dir/sub/b")).unwrap();
        let options = CopyOptions {
            preserve: false,
            atomic,
            remove_sources: false,
            overwrite: false,
        };
        let script = Script {
            failures: &[Decision::Skip],
            conflicts: &[Conflict::once(Choice::Overwrite)],
            cancel_midway: false,
        };
        let sources = vec![src.join("dir")];
        let (_, seen) = run_script(
            (&LocalFs, sources),
            (&LocalFs, dst.clone()),
            options,
            script,
        )
        .await;
        assert_eq!(seen.failed.len(), 1, "a directory is in the way: {seen:?}");
        assert!(dst.join("dir/a").is_dir());
        let b = dst.join("dir/sub/b");
        assert!(!b.is_symlink(), "atomic: {atomic}");
        assert_eq!(fs::read(&b).unwrap().len(), 100_000);
        let elsewhere = fs::read_to_string(root.path().join("elsewhere")).unwrap();
        assert_eq!(elsewhere, "keep", "atomic: {atomic}");
    }
}

#[tokio::test]
async fn a_file_replaces_a_fifo_rather_than_wait_for_its_reader() {
    for atomic in [true, false] {
        let root = tempfile::tempdir().unwrap();
        let path = |name: &str| root.path().join(name);
        fs::create_dir(path("dst")).unwrap();
        fs::write(path("a"), "a").unwrap();
        testing::mkfifo(&path("dst/a"));
        let options = CopyOptions {
            preserve: false,
            atomic,
            remove_sources: false,
            overwrite: false,
        };
        let overwrite = [Conflict::once(Choice::Overwrite)];
        let script = || Script {
            conflicts: &overwrite,
            ..Script::default()
        };
        let to = (&LocalFs, path("dst"));
        let (outcome, seen) = run_script((&LocalFs, vec![path("a")]), to, options, script()).await;
        assert_eq!(seen.failed, Vec::<String>::new(), "atomic: {atomic}");
        assert_eq!(outcome.done, 1);
        assert_eq!(fs::read_to_string(path("dst/a")).unwrap(), "a");
        // On a host too, whose server would wait with it, serving nothing else.
        fs::remove_file(path("dst/a")).unwrap();
        testing::mkfifo(&path("dst/a"));
        let Some((_server, sftp)) = testing::sftp_server(root.path()).await else {
            continue;
        };
        let to = (&sftp, RemotePath::from("dst"));
        let (outcome, seen) = run_script((&LocalFs, vec![path("a")]), to, options, script()).await;
        assert_eq!(
            seen.failed,
            Vec::<String>::new(),
            "atomic: {atomic}, on a host"
        );
        assert_eq!(outcome.done, 1);
        assert_eq!(fs::read_to_string(path("dst/a")).unwrap(), "a");
        sftp.close().await.unwrap();
    }
}

#[tokio::test]
async fn a_cancelled_copy_leaves_no_part_of_a_file() {
    for atomic in [true, false] {
        let root = tempfile::tempdir().unwrap();
        fs::write(root.path().join("big"), vec![1; 8 * 1024 * 1024]).unwrap();
        let dst = root.path().join("dst");
        fs::create_dir(&dst).unwrap();
        let options = CopyOptions {
            preserve: true,
            atomic,
            remove_sources: false,
            overwrite: false,
        };
        // Cancelled as the second part is read, with the first written. A listener in the
        // job's task, as `run` has, may get its turn only once a local copy is done: its reads
        // and writes can all be ready at once on a busy machine.
        let cancel = CancellationToken::new();
        let source = OtherDevice {
            stall: Some(Stall {
                at: Stage::Read,
                cancel: cancel.clone(),
            }),
            ..OtherDevice::default()
        };
        let outcome = cancelled_copy(
            (&source, root.path().join("big")),
            (&LocalFs, dst.clone()),
            options,
            &cancel,
        )
        .await;
        assert!(
            outcome.is_some_and(|outcome| outcome.aborted),
            "atomic: {atomic}: {outcome:?}"
        );
        let left: Vec<_> = fs::read_dir(&dst).unwrap().collect();
        assert!(left.is_empty(), "atomic: {atomic}: {left:?}");
    }
}

#[tokio::test]
async fn unreadable_and_special_files_fail_alone() {
    let root = tempfile::tempdir().unwrap();
    let src = root.path().join("src");
    fs::create_dir(&src).unwrap();
    fs::write(src.join("locked"), "x").unwrap();
    fs::set_permissions(src.join("locked"), fs::Permissions::from_mode(0o000)).unwrap();
    if fs::read(src.join("locked")).is_ok() {
        // Root reads it anyway.
        return;
    }
    testing::mkfifo(&src.join("fifo"));
    fs::write(src.join("ok"), "ok").unwrap();
    let dst = root.path().join("dst");
    let answers = [Decision::Skip, Decision::Skip];
    let (outcome, seen) = run(
        (&LocalFs, vec![src.clone()]),
        (&LocalFs, dst.clone()),
        BOTH,
        &answers,
        false,
    )
    .await;
    assert_eq!(seen.failed.len(), 2, "{seen:?}");
    assert!(
        seen.failed.contains(&report(&src.join("locked"))),
        "{seen:?}"
    );
    assert!(seen.failed.contains(&report(&src.join("fifo"))), "{seen:?}");
    assert_eq!(seen.steps, [Step::Read, Step::Read], "of the sources");
    assert_eq!(fs::read_to_string(dst.join("ok")).unwrap(), "ok");
    assert!(!dst.join("locked").exists());
    assert!(!dst.join("fifo").exists());
    assert_eq!((outcome.done, outcome.skipped), (2, 2));
    assert_eq!(leftovers(&dst), Vec::<PathBuf>::new());
}

#[tokio::test]
async fn reports_tell_the_entries_skipped_from_the_failures_left() {
    let root = tempfile::tempdir().unwrap();
    let src = root.path().join("src");
    fs::create_dir_all(src.join("locked")).unwrap();
    let names = ["taken", "locked/stays", "last"];
    for name in names {
        fs::write(src.join(name), name).unwrap();
    }
    let dst = root.path().join("dst");
    fs::create_dir(&dst).unwrap();
    fs::write(dst.join("taken"), "there").unwrap();
    let locked = src.join("locked");
    fs::set_permissions(&locked, fs::Permissions::from_mode(0o555)).unwrap();
    let script = Script {
        failures: &[Decision::Skip],
        conflicts: &[Conflict::once(Choice::Skip)],
        ..Script::default()
    };
    let options = CopyOptions {
        remove_sources: true,
        ..BOTH
    };
    let sources = names.map(|name| src.join(name)).to_vec();
    let (outcome, seen) = run_script((&LocalFs, sources), (&LocalFs, dst), options, script).await;
    fs::set_permissions(&locked, fs::Permissions::from_mode(0o755)).unwrap();
    if seen.failed.is_empty() {
        // Root removes it anyway.
        return;
    }
    // The taken name is skipped, with no failure; `stays` is moved but for its source, which
    // fails to go: a failure, with nothing skipped.
    assert_eq!(seen.steps, [Step::Remove]);
    assert_eq!((outcome.done, outcome.skipped), (2, 1));
    assert_eq!(seen.setbacks, (1, 1), "as `last` goes");
}

#[tokio::test]
async fn an_unlisted_directory_and_a_locked_target_name_their_steps() {
    let root = tempfile::tempdir().unwrap();
    let src = root.path().join("src");
    fs::create_dir_all(src.join("hidden")).unwrap();
    fs::write(src.join("file"), "f").unwrap();
    fs::set_permissions(src.join("hidden"), fs::Permissions::from_mode(0o000)).unwrap();
    let dst = root.path().join("dst");
    fs::create_dir(&dst).unwrap();
    fs::set_permissions(&dst, fs::Permissions::from_mode(0o555)).unwrap();
    let unlock = || {
        fs::set_permissions(src.join("hidden"), fs::Permissions::from_mode(0o755)).unwrap();
        fs::set_permissions(&dst, fs::Permissions::from_mode(0o755)).unwrap();
    };
    if fs::read_dir(src.join("hidden")).is_ok() {
        // Root reads and writes it anyway.
        unlock();
        return;
    }
    let sources = vec![src.join("hidden"), src.join("file")];
    let answers = [Decision::Skip, Decision::Skip];
    let (outcome, seen) = run(
        (&LocalFs, sources),
        (&LocalFs, dst.clone()),
        BOTH,
        &answers,
        false,
    )
    .await;
    unlock();
    // The directory that could not be listed is skipped before anything goes to the target.
    let failed = [report(&src.join("hidden")), report(&dst.join("file"))];
    assert_eq!(seen.failed, failed, "{seen:?}");
    assert_eq!(seen.steps, [Step::List, Step::Create]);
    assert_eq!((outcome.done, outcome.skipped), (0, 2));
}

#[tokio::test]
async fn what_a_host_took_before_it_refused_counts() {
    let root = tempfile::tempdir().unwrap();
    let src = root.path().join("file");
    fs::write(&src, vec![7; 300_000]).unwrap();
    let remote = root.path().join("remote");
    fs::create_dir(&remote).unwrap();
    // A host that takes 64 KiB of a file, or 32, and refuses the rest.
    let Some((_server, sftp)) = testing::sftp_server_with_file_limit(&remote, 64).await else {
        return;
    };
    let mut probe = sftp.create_file(&"probe".into(), None).await.unwrap();
    probe.write(vec![7; 300_000]).await.unwrap();
    while probe.settle().await.unwrap_or(true) {}
    drop(probe);
    let taken = fs::metadata(remote.join("probe")).unwrap().len();
    fs::remove_file(remote.join("probe")).unwrap();
    assert!(taken > 0 && taken < 300_000, "{taken}");

    let answers = [Decision::Retry, Decision::Skip];
    let target = (&sftp, RemotePath::from("file"));
    let (outcome, seen) = run((&LocalFs, vec![src]), target, BOTH, &answers, false).await;
    assert_eq!(outcome.skipped, 1);
    // Written under a temporary name, the file failed under its own.
    assert_eq!(seen.failed, ["file", "file"]);
    assert_eq!(seen.steps, [Step::Write, Step::Write]);
    assert_eq!(seen.copied_at_failures, [taken, 2 * taken], "{seen:?}");
    assert_eq!(seen.copied, 2 * taken);
    assert_eq!(leftovers(&remote), Vec::<PathBuf>::new());
}

fn diff_side() -> Endpoint<'static, LocalFs, String> {
    Endpoint {
        vfs: &LocalFs,
        report: &report::<PathBuf>,
    }
}

#[tokio::test]
async fn sending_an_edit_keeps_the_host_mode_and_never_copies_a_link_or_tree() {
    let root = tempfile::tempdir().unwrap();
    let (src, dst) = both_sides(root.path(), &[("a", "new", "old")]);
    let Some((_server, sftp)) = testing::sftp_server(&dst).await else {
        return;
    };
    let file = src.join("a");
    fs::set_permissions(&file, fs::Permissions::from_mode(0o600)).unwrap();
    set_modified(&file, at(4567));
    fs::set_permissions(dst.join("a"), fs::Permissions::from_mode(0o750)).unwrap();
    let expected = LocalFs.symlink_metadata(&file).await.unwrap();
    let upload = async |source: &Path, name: &str| {
        let (events, incoming) = mpsc::unbounded_channel();
        let cancel = CancellationToken::new();
        let mut reporter = Reporter::new(events, cancel.clone());
        let script = Script {
            conflicts: &[Conflict::once(Choice::Overwrite)],
            failures: &[Decision::Skip],
            ..Script::default()
        };
        let work = async {
            let host = Endpoint {
                vfs: &sftp,
                report: &report::<RemotePath>,
            };
            let target = RemotePath::from(name);
            let sent = copy_edited(
                diff_side(),
                source.to_owned(),
                &expected,
                host,
                target,
                &mut None,
                &mut reporter,
            )
            .await;
            drop(reporter);
            sent
        };
        tokio::join!(work, listen(incoming, &cancel, script))
    };
    for (name, permissions) in [("a", 0o750), ("new", 0o600)] {
        let (sent, seen) = upload(&file, name).await;
        assert_eq!(sent.done, 1, "{seen:?}");
        assert_eq!(fs::read_to_string(dst.join(name)).unwrap(), "new");
        assert_eq!(modified(&dst.join(name)), at(4567));
        assert_eq!(mode(&dst.join(name)), permissions);
    }
    fs::create_dir(dst.join("dir")).unwrap();
    symlink("a", src.join("link")).unwrap();
    symlink("a", dst.join("link")).unwrap();
    for (source, target) in [
        (&file, "dir"),
        (&file, "link"),
        (&src, "a"),
        (&src.join("link"), "a"),
    ] {
        let (sent, seen) = upload(source, target).await;
        assert_eq!((sent.done, sent.skipped), (0, 1));
        assert_eq!(seen.steps, [Step::Inspect]);
    }
    assert_eq!(names(&dst), ["a", "dir", "link", "new"]);
    fs::rename(&file, src.join("saved")).unwrap();
    fs::write(&file, "bad").unwrap();
    fs::set_permissions(&file, fs::Permissions::from_mode(0o600)).unwrap();
    set_modified(&file, at(4567));
    let (sent, _) = upload(&file, "a").await;
    assert_eq!(sent.done, 0);
    assert_eq!(fs::read_to_string(dst.join("a")).unwrap(), "new");
    assert!(dst.join("link").is_symlink());
    assert_eq!(names(&dst.join("dir")), Vec::<String>::new());
    sftp.close().await.unwrap();
}

#[tokio::test]
async fn restricted_copies_fail_closed_when_the_host_refuses_privacy_or_the_mode() {
    let root = tempfile::tempdir().unwrap();
    let (src, dst) = both_sides(root.path(), &[("a", "new", "old")]);
    fs::set_permissions(dst.join("a"), fs::Permissions::from_mode(0o600)).unwrap();
    for (request, step) in [
        ("mkdir", Step::Create),
        ("open", Step::Create),
        ("fsetstat", Step::SetAttributes),
    ] {
        let Some((_server, sftp)) = testing::sftp_server_refusing(&dst, request).await else {
            return;
        };
        let options = CopyOptions {
            overwrite: true,
            ..PLAIN
        };
        let from = (&LocalFs, vec![src.join("a")]);
        let to = (&sftp, RemotePath::from("a"));
        let (outcome, seen) = run(from, to, options, &[Decision::Skip], false).await;
        assert_eq!(seen.steps, [step]);
        assert_eq!(outcome.done, 0);
        assert_eq!(fs::read_to_string(dst.join("a")).unwrap(), "old");
        assert_eq!(names(&dst), ["a"]);
        sftp.close().await.unwrap();
    }
}

async fn diff_target(path: &Path) -> LocalTempFile {
    LocalFs
        .open_dir(None, &path.parent().unwrap().to_owned())
        .await
        .unwrap()
        .temporary_file(path.to_owned())
}

#[tokio::test]
async fn a_comparison_reuses_the_private_path_for_one_file_at_a_time() {
    let tmp = tempfile::tempdir().unwrap();
    let src = sources(tmp.path());
    let root = tmp.path().join("tree");
    symlink(&src, &root).unwrap();
    let path = root.join("dir/a");
    set_modified(&path, at(1_234));
    let target = tmp.path().join("copy");
    let (events, mut incoming) = mpsc::unbounded_channel();
    let job = async {
        let mut reporter = Reporter::new(events, CancellationToken::new());
        let mut copy = diff_target(&target).await;
        for (source, item, text, time) in [
            (root, Some(path), "0123456789", at(1_234)),
            (src.join("file"), None, "f", at(3_000)),
        ] {
            let outcome = copy_private(
                diff_side(),
                source,
                item,
                diff_side(),
                &mut copy,
                &mut reporter,
            )
            .await;
            assert_eq!(outcome.done, 1);
            assert_eq!(fs::read_to_string(&target).unwrap(), text);
            assert_eq!(mode(&target), 0o600);
            assert_eq!(modified(&target), time);
            copy.remove().await.unwrap();
        }
    };
    let reports = async {
        while let Some(event) = incoming.recv().await {
            let Event::Progress(progress) = event else {
                panic!("unexpected report: {event:?}");
            };
            assert_eq!(progress.items_total, 1);
            assert_eq!(progress.target, Some(report(&target)));
        }
    };
    tokio::join!(job, reports);
}

#[tokio::test]
async fn a_comparison_checks_the_file_and_each_directory_again_on_retry() {
    let tmp = tempfile::tempdir().unwrap();
    let root = sources(tmp.path());
    let path = root.join("dir/a");
    let target = tmp.path().join("copy");
    fs::rename(&path, root.join("dir/old")).unwrap();
    symlink("old", &path).unwrap();
    let (events, mut incoming) = mpsc::unbounded_channel();
    let job = async {
        let mut reporter = Reporter::new(events, CancellationToken::new());
        copy_private(
            diff_side(),
            root.clone(),
            Some(path.clone()),
            diff_side(),
            &mut diff_target(&target).await,
            &mut reporter,
        )
        .await
    };
    let answers = async {
        for decision in [Decision::Retry, Decision::Skip] {
            let Some(Event::Failed {
                step: Step::Inspect,
                error: VfsError::Changed(_),
                reply,
                ..
            }) = incoming.recv().await
            else {
                panic!("expected a changed entry");
            };
            if decision == Decision::Retry {
                fs::remove_file(&path).unwrap();
                fs::rename(root.join("dir/old"), &path).unwrap();
                fs::rename(root.join("dir"), root.join("old")).unwrap();
                symlink("old", root.join("dir")).unwrap();
            }
            reply.send(Resolution::once(decision)).unwrap();
        }
    };
    let (outcome, ()) = tokio::join!(job, answers);
    assert_eq!(outcome.skipped, 1);
    assert!(!target.exists());
}

#[tokio::test]
async fn a_comparison_refuses_a_changed_selection_and_a_taken_target() {
    let tmp = tempfile::tempdir().unwrap();
    let src = sources(tmp.path());
    let target = tmp.path().join("copy");
    let dir = tmp.path().join("dir");
    fs::create_dir(&dir).unwrap();
    fs::write(&target, "keep").unwrap();
    let (events, incoming) = mpsc::unbounded_channel();
    let cancel = CancellationToken::new();
    let script = Script {
        failures: &[Decision::Skip; 4],
        ..Script::default()
    };
    let job = async {
        let mut reporter = Reporter::new(events, cancel.clone());
        for (source, to) in [
            (src.join("dir"), &target),
            (src.join("dir/link"), &target),
            (src.join("file"), &target),
            (src.join("file"), &dir),
        ] {
            let mut copy = diff_target(to).await;
            let outcome = copy_private(
                diff_side(),
                source,
                None,
                diff_side(),
                &mut copy,
                &mut reporter,
            )
            .await;
            assert_eq!(outcome.skipped, 1);
            copy.remove().await.unwrap();
        }
    };
    let ((), seen) = tokio::join!(job, listen(incoming, &cancel, script));
    assert_eq!(
        seen.steps,
        [Step::Inspect, Step::Inspect, Step::Create, Step::Create]
    );
    assert_eq!(fs::read_to_string(&target).unwrap(), "keep");
    assert_eq!(names(&dir), Vec::<String>::new());
    assert_eq!(seen.exists, Vec::new());
}

#[cfg(debug_assertions)]
#[tokio::test(start_paused = true)]
async fn cancelling_a_diff_download_removes_the_partial_file_in_the_original_directory() {
    let tmp = tempfile::tempdir().unwrap();
    let source = tmp.path().join("source");
    fs::write(&source, vec![7; 600_000]).unwrap();
    let path = tmp.path().join("copies");
    let moved = tmp.path().join("moved");
    fs::create_dir(&path).unwrap();
    let mut copy = diff_target(&path.join("notes")).await;
    let outside = tmp.path().join("notes");
    fs::write(&outside, "keep").unwrap();
    let (events, mut incoming) = mpsc::unbounded_channel();
    let cancel = CancellationToken::new();
    let job = async {
        let mut reporter = Reporter::new(events, cancel.clone()).paced_by(Duration::from_secs(1));
        copy_private(
            diff_side(),
            source,
            None,
            diff_side(),
            &mut copy,
            &mut reporter,
        )
        .await
    };
    let interrupt = async {
        while let Some(Event::Progress(progress)) = incoming.recv().await {
            if progress.bytes_done > 0 {
                assert!(progress.bytes_done < progress.bytes_total);
                fs::rename(&path, &moved).unwrap();
                symlink(tmp.path(), &path).unwrap();
                cancel.cancel();
                return;
            }
        }
        panic!("no data copied");
    };
    let (outcome, ()) = tokio::join!(job, interrupt);
    assert!(outcome.aborted);
    assert!(!moved.join("notes").exists());
    assert_eq!(fs::read_to_string(outside).unwrap(), "keep");
}

#[tokio::test]
async fn cancelling_the_last_download_check_removes_the_finished_copy() {
    let tmp = tempfile::tempdir().unwrap();
    let source = tmp.path().join("file");
    let target = tmp.path().join("copy");
    fs::write(&source, "bytes").unwrap();
    let cancel = CancellationToken::new();
    let host = OtherDevice {
        stall: Some(Stall {
            at: Stage::Inspect,
            cancel: cancel.clone(),
        }),
        ..OtherDevice::default()
    };
    let from = Endpoint {
        vfs: &host,
        report: &report::<PathBuf>,
    };
    let (events, _incoming) = mpsc::unbounded_channel();
    let mut reporter = Reporter::new(events, cancel);
    let mut file = diff_target(&target).await;
    let download = copy_private(from, source, None, diff_side(), &mut file, &mut reporter);
    let result = tokio::time::timeout(Duration::from_secs(5), download)
        .await
        .unwrap();
    assert!(result.aborted);
    assert!(!target.exists());
}

#[tokio::test]
async fn copies_to_a_host_and_back() {
    let root = tempfile::tempdir().unwrap();
    let src = sources(root.path());
    let remote = root.path().join("remote");
    fs::create_dir(&remote).unwrap();
    let Some((_server, sftp)) = testing::sftp_server(&remote).await else {
        return;
    };
    let up = vec![src.join("dir"), src.join("file")];
    let (outcome, seen) = run(
        (&LocalFs, up),
        (&sftp, RemotePath::from("up")),
        BOTH,
        &[],
        false,
    )
    .await;
    assert!(seen.failed.is_empty(), "{seen:?}");
    assert_eq!(outcome.done, 7);
    assert_eq!(seen.copied, 100_011, "all of it, as the host took it");
    check_dir(&remote.join("up/dir"));
    assert_eq!(leftovers(&remote), Vec::<PathBuf>::new());

    let back = root.path().join("back");
    let down = vec![RemotePath::from("up/dir")];
    let (outcome, seen) = run((&sftp, down), (&LocalFs, back.clone()), BOTH, &[], false).await;
    assert!(seen.failed.is_empty(), "{seen:?}");
    assert_eq!(outcome.done, 6);
    check_dir(&back);

    // Again, over what is there: renamed over it with posix-rename.
    let again = vec![src.join("dir")];
    let script = Script {
        conflicts: &[all(Choice::Overwrite)],
        ..Script::default()
    };
    let target = RemotePath::from("up");
    let (_, replaced) = run_script((&LocalFs, again), (&sftp, target), BOTH, script).await;
    assert!(replaced.failed.is_empty(), "{replaced:?}");
    assert_eq!(replaced.exists.len(), 1);
    // Directories that were there keep their attributes; what went into them changed them.
    let dir = remote.join("up/dir");
    assert_eq!(fs::read(dir.join("sub/b")).unwrap(), vec![7; 100_000]);
    assert_eq!(modified(&dir.join("a")), at(1_000));
    assert_eq!(fs::read_link(dir.join("link")).unwrap(), Path::new("a"));
    assert_eq!(leftovers(&remote), Vec::<PathBuf>::new());
    sftp.close().await.unwrap();
}

#[tokio::test]
async fn a_copy_that_removes_its_sources_keeps_what_it_skips() {
    let root = tempfile::tempdir().unwrap();
    let (src, dst) = taken(root.path());
    let options = CopyOptions {
        remove_sources: true,
        ..BOTH
    };
    let script = Script {
        conflicts: &[
            Conflict::once(Choice::Skip),
            Conflict::once(Choice::Overwrite),
        ],
        ..Script::default()
    };
    let sources = vec![src.join("dir"), src.join("file")];
    let (outcome, seen) = run_script(
        (&LocalFs, sources),
        (&LocalFs, dst.clone()),
        options,
        script,
    )
    .await;
    assert!(seen.failed.is_empty(), "{seen:?}");
    assert!(!outcome.aborted);
    let file = placed(&src.join("file"), &dst.join("file"));
    assert_eq!(seen.placed, [file], "not `dir`, which stays with `a`");
    // `a` stays, and with it `dir`; the rest has moved.
    assert_eq!(fs::read_to_string(src.join("dir/a")).unwrap(), "0123456789");
    assert!(!src.join("dir/sub").exists(), "all of it moved");
    assert!(!src.join("dir/link").exists());
    assert!(!src.join("file").exists());
    assert_eq!(fs::read_to_string(dst.join("file")).unwrap(), "f");
    assert_eq!(fs::read(dst.join("dir/sub/b")).unwrap(), vec![7; 100_000]);
}

#[tokio::test]
async fn a_copy_that_removes_its_sources_places_a_directory_once_it_is_gone() {
    let root = tempfile::tempdir().unwrap();
    let src = sources(root.path());
    let options = CopyOptions {
        remove_sources: true,
        ..BOTH
    };
    // Aborted once data has arrived: `dir` stays, and nothing says it went. On a host, as the
    // listener gets its turn before the copy is done, which a local copy may not give it.
    let half = root.path().join("half");
    fs::create_dir(&half).unwrap();
    let from = (&LocalFs, vec![src.join("dir")]);
    let to = (&OtherDevice::default(), half);
    let (outcome, seen) = run(from, to, options, &[], true).await;
    assert!(outcome.aborted);
    assert!(seen.placed.is_empty(), "{seen:?}");
    assert!(src.join("dir/sub/b").exists());

    let dst = root.path().join("dst");
    fs::create_dir(&dst).unwrap();
    let from = (&LocalFs, vec![src.join("dir")]);
    let (outcome, seen) = run(from, (&LocalFs, dst.clone()), options, &[], false).await;
    assert!(!outcome.aborted && seen.failed.is_empty(), "{seen:?}");
    assert_eq!(seen.placed, [placed(&src.join("dir"), &dst.join("dir"))]);
    assert!(!src.join("dir").exists());
}

#[tokio::test]
async fn a_move_keeps_what_a_source_directory_swapped_for_a_link_leads_to() {
    let root = tempfile::tempdir().unwrap();
    let path = |name: &str| root.path().join(name);
    for dir in ["src/dir/sub", "dst", "outside"] {
        fs::create_dir_all(path(dir)).unwrap();
    }
    fs::write(path("src/dir/a"), "a").unwrap();
    fs::write(path("src/dir/sub/b"), "b").unwrap();
    fs::create_dir(path("src/dir/sub/deeper")).unwrap();
    fs::write(path("src/dir/sub/deeper/c"), "c").unwrap();
    fs::write(path("outside/b"), "outside").unwrap();
    // As the first entry of `dir` is read, `sub` is a link to `outside`.
    let from = testing::Racing::default();
    let (sub, outside) = (path("src/dir/sub"), path("outside"));
    *from.before_open_dir.lock().unwrap() = Some(Box::new(move || {
        fs::remove_dir_all(&sub).unwrap();
        symlink(outside, sub).unwrap();
    }));
    let options = CopyOptions {
        remove_sources: true,
        ..BOTH
    };
    let sources = vec![path("src/dir")];
    let (outcome, seen) = run(
        (&from, sources),
        (&LocalFs, path("dst")),
        options,
        &[Decision::Skip],
        false,
    )
    .await;
    assert_eq!(seen.failed, [report(&path("src/dir/sub"))]);
    assert_eq!(seen.steps, [Step::List]);
    assert!(!outcome.aborted);
    assert_eq!(fs::read_to_string(path("outside/b")).unwrap(), "outside");
    assert!(
        !path("dst/dir/sub/b").exists(),
        "nothing read through the link"
    );
    assert!(!path("dst/dir/sub/deeper").exists(), "nor made for it");
    assert!(!path("src/dir/a").exists());
    assert_eq!(fs::read_to_string(path("dst/dir/a")).unwrap(), "a");
}

#[tokio::test]
async fn a_move_reads_and_removes_in_the_directory_it_opened_whatever_takes_its_path() {
    let root = tempfile::tempdir().unwrap();
    let path = |name: &str| root.path().join(name);
    for dir in ["src/sub", "dst", "outside"] {
        fs::create_dir_all(path(dir)).unwrap();
    }
    for name in ["b1", "b2"] {
        fs::write(path("src/sub").join(name), name).unwrap();
        fs::write(path("outside").join(name), "outside").unwrap();
    }
    symlink("b1", path("src/sub/link")).unwrap();
    symlink("elsewhere", path("outside/link")).unwrap();
    // Once `sub` is open, it goes aside, and a link to `outside` takes its name.
    let from = testing::Racing::default();
    let (sub, aside, outside) = (path("src/sub"), path("aside"), path("outside"));
    *from.after_open_dir.lock().unwrap() = Some(Box::new(move || {
        fs::rename(&sub, aside).unwrap();
        symlink(outside, sub).unwrap();
    }));
    let options = CopyOptions {
        remove_sources: true,
        ..BOTH
    };
    let sources = vec![path("src/sub")];
    let (outcome, seen) = run(
        (&from, sources),
        (&LocalFs, path("dst")),
        options,
        &[Decision::Skip],
        false,
    )
    .await;
    assert!(!outcome.aborted);
    // All moved from `sub` as opened; the link in its place is no directory to remove.
    assert_eq!(seen.failed, [report(&path("src/sub"))]);
    assert_eq!(seen.steps, [Step::Remove]);
    assert_eq!(fs::read_dir(path("aside")).unwrap().count(), 0);
    for name in ["b1", "b2"] {
        let copied = fs::read_to_string(path("dst/sub").join(name)).unwrap();
        assert_eq!(copied, name);
        let there = fs::read_to_string(path("outside").join(name)).unwrap();
        assert_eq!(there, "outside");
    }
    assert_eq!(
        fs::read_link(path("dst/sub/link")).unwrap(),
        Path::new("b1")
    );
    let there = fs::read_link(path("outside/link")).unwrap();
    assert_eq!(there, Path::new("elsewhere"));
}

#[tokio::test]
async fn the_opened_source_decides_identity_and_permissions_after_counting() {
    let root = tempfile::tempdir().unwrap();
    let (src, dst) = both_sides(root.path(), &[("a", "public", "original")]);
    let file = src.join("a");
    let target = dst.join("a");
    let racing = testing::Racing::default();
    let (from, to) = (file.clone(), target.clone());
    *racing.before_open_file.lock().unwrap() = Some(Box::new(move || {
        fs::remove_file(&from).unwrap();
        fs::hard_link(to, from).unwrap();
    }));
    let options = CopyOptions {
        overwrite: true,
        ..PLAIN
    };
    let from = (&racing, vec![file.clone()]);
    let (_, seen) = run(
        from,
        (&LocalFs, dst.clone()),
        options,
        &[Decision::Skip],
        false,
    )
    .await;
    assert_eq!(seen.steps, [Step::Create]);
    assert_eq!(fs::read_to_string(&target).unwrap(), "original");
    fs::remove_file(&file).unwrap();
    fs::remove_file(&target).unwrap();

    fs::write(&file, "public").unwrap();
    fs::set_permissions(&file, fs::Permissions::from_mode(0o644)).unwrap();
    let secret = src.join("secret");
    fs::write(&secret, "private").unwrap();
    fs::set_permissions(&secret, fs::Permissions::from_mode(0o600)).unwrap();
    let from = (&racing, vec![file.clone()]);
    *racing.before_open_file.lock().unwrap() = Some(Box::new(move || {
        fs::rename(secret, file).unwrap();
    }));
    let (outcome, _) = run(from, (&LocalFs, dst), BOTH, &[], false).await;
    assert_eq!(outcome.done, 1);
    assert_eq!(mode(&target), 0o600);
    assert_eq!(fs::read_to_string(target).unwrap(), "private");
}

#[tokio::test]
async fn a_copy_takes_no_file_a_symlink_or_a_fifo_took_the_place_of() {
    for fifo in [false, true] {
        let root = tempfile::tempdir().unwrap();
        let path = |name: &str| root.path().join(name);
        fs::create_dir(path("dst")).unwrap();
        fs::write(path("file"), "file").unwrap();
        fs::write(path("secret"), "secret").unwrap();
        // As it is about to be read, `file` is a link to `secret`, or a FIFO, whose open would
        // wait for a writer.
        let from = testing::Racing::default();
        let (file, secret) = (path("file"), path("secret"));
        *from.before_open_file.lock().unwrap() = Some(Box::new(move || {
            fs::remove_file(&file).unwrap();
            if fifo {
                testing::mkfifo(&file);
            } else {
                symlink(secret, file).unwrap();
            }
        }));
        let sources = vec![path("file")];
        let to = (&LocalFs, path("dst"));
        let (outcome, seen) = run((&from, sources), to, BOTH, &[Decision::Skip], false).await;
        assert!(!outcome.aborted);
        assert_eq!(seen.failed, [report(&path("file"))], "{fifo}");
        assert_eq!(seen.steps, [Step::Read]);
        assert!(!path("dst/file").exists());
    }
}

#[tokio::test]
async fn a_directory_made_and_swapped_for_a_link_gives_its_attributes_to_nothing_else() {
    let root = tempfile::tempdir().unwrap();
    let path = |name: &str| root.path().join(name);
    for dir in ["src/dir", "dst", "other"] {
        fs::create_dir_all(path(dir)).unwrap();
    }
    fs::write(path("src/dir/a"), "a").unwrap();
    fs::set_permissions(path("src/dir"), fs::Permissions::from_mode(0o755)).unwrap();
    fs::set_permissions(path("other"), fs::Permissions::from_mode(0o700)).unwrap();
    // Once all is in `dst/dir`, it goes aside, and a link to `other` takes its name.
    let to = testing::Racing::default();
    let (made, aside, other) = (path("dst/dir"), path("aside"), path("other"));
    *to.before_open_dir.lock().unwrap() = Some(Box::new(move || {
        fs::rename(&made, aside).unwrap();
        symlink(other, made).unwrap();
    }));
    // Not atomic, as `Racing` takes the name of the first rename to a free name.
    let options = CopyOptions {
        atomic: false,
        ..BOTH
    };
    let sources = vec![path("src/dir")];
    let (outcome, seen) = run(
        (&LocalFs, sources),
        (&to, path("dst")),
        options,
        &[Decision::Skip],
        false,
    )
    .await;
    assert!(!outcome.aborted);
    assert_eq!(seen.failed, [report(&path("dst/dir"))]);
    assert_eq!(seen.steps, [Step::SetAttributes]);
    assert_eq!(mode(&path("other")), 0o700);
    assert_eq!(fs::read_to_string(path("aside/a")).unwrap(), "a");
}

/// Moves `src/dir`, which holds `a`, to `dst`, while `save` gives `a` new content, once `racing`
/// says: under a new inode, as most editors save, or `in_place`; what the move did, and where
/// `a` is.
async fn move_while_saved(
    save: impl Fn(&testing::Racing) -> &testing::Hook,
    in_place: bool,
) -> (Seen, tempfile::TempDir) {
    let root = tempfile::tempdir().unwrap();
    let path = |name: &str| root.path().join(name);
    for dir in ["src/dir", "dst"] {
        fs::create_dir_all(path(dir)).unwrap();
    }
    fs::write(path("src/dir/a"), "old").unwrap();
    // Long before the write in place, which may land in the same tick of the clock otherwise.
    set_modified(&path("src/dir/a"), at(1_000));
    let from = testing::Racing::default();
    let (a, saved) = (path("src/dir/a"), path("src/dir/.a.saved"));
    *save(&from).lock().unwrap() = Some(Box::new(move || {
        if in_place {
            fs::write(&a, "new").unwrap();
        } else {
            fs::write(&saved, "new").unwrap();
            fs::rename(saved, a).unwrap();
        }
    }));
    let options = CopyOptions {
        remove_sources: true,
        ..BOTH
    };
    let sources = vec![path("src/dir")];
    let to = (&LocalFs, path("dst"));
    let (_, seen) = run((&from, sources), to, options, &[Decision::Skip], false).await;
    (seen, root)
}

#[tokio::test]
async fn a_move_keeps_a_file_saved_anew_or_written_to_after_it_was_read() {
    for in_place in [false, true] {
        let (seen, root) = move_while_saved(|racing| &racing.after_open_file_in, in_place).await;
        let path = |name: &str| root.path().join(name);
        assert_eq!(seen.failed, [report(&path("src/dir/a"))], "{in_place}");
        assert_eq!(seen.steps, [Step::Remove]);
        assert_eq!(fs::read_to_string(path("src/dir/a")).unwrap(), "new");
        // Written in place, it may have been read as it was then, or before.
        if !in_place {
            assert_eq!(fs::read_to_string(path("dst/dir/a")).unwrap(), "old");
        }
    }
}

#[tokio::test]
async fn a_move_takes_a_file_saved_anew_before_it_was_read() {
    let (seen, root) = move_while_saved(|racing| &racing.before_open_dir, false).await;
    assert!(seen.failed.is_empty(), "{seen:?}");
    assert_eq!(
        fs::read_to_string(root.path().join("dst/dir/a")).unwrap(),
        "new"
    );
    assert!(!root.path().join("src/dir").exists());
}

#[tokio::test]
async fn a_move_keeps_a_source_directory_replaced_or_reconnected_while_finishing() {
    for reconnect in [false, true] {
        let tmp = tempfile::tempdir().unwrap();
        let source = tmp.path().join("source");
        let target = tmp.path().join("target");
        fs::create_dir(&source).unwrap();
        let from = std::sync::Arc::new(testing::Racing::default());
        let to = testing::Racing::default();
        let (host, path) = (from.clone(), source.clone());
        *to.after_open_dir.lock().unwrap() = Some(Box::new(move || {
            if reconnect {
                host.reconnected
                    .store(true, std::sync::atomic::Ordering::Relaxed);
            } else {
                fs::rename(&path, path.with_file_name("original")).unwrap();
                fs::create_dir(path).unwrap();
            }
        }));
        let options = CopyOptions {
            remove_sources: true,
            ..BOTH
        };
        let (_, seen) = run(
            (from.as_ref(), vec![source.clone()]),
            (&to, target.clone()),
            options,
            &[Decision::Skip],
            false,
        )
        .await;
        assert_eq!(seen.steps, [Step::Remove]);
        assert_eq!(seen.placed, Vec::<(String, String)>::new());
        assert!(source.is_dir() && target.is_dir());
    }
}

#[tokio::test]
async fn a_move_from_a_host_removes_its_sources() {
    let root = tempfile::tempdir().unwrap();
    let src = sources(root.path());
    let dst = root.path().join("dst");
    fs::create_dir(&dst).unwrap();
    let Some((_server, sftp)) = testing::sftp_server(root.path()).await else {
        return;
    };
    let options = CopyOptions {
        remove_sources: true,
        ..BOTH
    };
    let from = (&sftp, vec![RemotePath::from("src/dir")]);
    let (outcome, seen) = run(from, (&LocalFs, dst.clone()), options, &[], false).await;
    assert!(!outcome.aborted && seen.failed.is_empty(), "{seen:?}");
    check_dir(&dst.join("dir"));
    assert!(!src.join("dir").exists());
    sftp.close().await.unwrap();
}

#[tokio::test]
async fn moving_renames_within_a_file_system() {
    let root = tempfile::tempdir().unwrap();
    let src = sources(root.path());
    let dst = root.path().join("dst");
    fs::create_dir(&dst).unwrap();
    let moving = vec![src.join("dir"), src.join("file")];
    let (outcome, seen) = run_move(&LocalFs, moving, dst.clone(), Script::default()).await;
    assert!(seen.failed.is_empty() && seen.exists.is_empty(), "{seen:?}");
    assert_eq!((outcome.done, outcome.skipped), (2, 0), "two renames");
    let went = ["dir", "file"].map(|name| placed(&src.join(name), &dst.join(name)));
    assert_eq!(seen.placed, went);
    check_dir(&dst.join("dir"));
    assert!(!src.join("dir").exists());

    // One source to a new name: a rename in place.
    let renamed = root.path().join("renamed");
    let (outcome, seen) = run_move(
        &LocalFs,
        vec![dst.join("dir")],
        renamed.clone(),
        Script::default(),
    )
    .await;
    assert_eq!(outcome.done, 1);
    assert_eq!(seen.placed, [placed(&dst.join("dir"), &renamed)]);
    check_dir(&renamed);
}

#[tokio::test]
async fn moving_asks_about_taken_names_and_merges_directories() {
    let root = tempfile::tempdir().unwrap();
    let (src, dst) = taken(root.path());
    fs::write(dst.join("file"), "there").unwrap();
    // `file` is taken: Overwrite. `dir` merges by copying: `a` is skipped, `b` replaced.
    let script = Script {
        conflicts: &[
            Conflict::once(Choice::Overwrite),
            Conflict::once(Choice::Skip),
            Conflict::once(Choice::Overwrite),
        ],
        ..Script::default()
    };
    let moving = vec![src.join("file"), src.join("dir")];
    let (outcome, seen) = run_move(&LocalFs, moving, dst.clone(), script).await;
    assert!(seen.failed.is_empty(), "{seen:?}");
    assert_eq!(seen.exists.len(), 3);
    assert!(!outcome.aborted);
    // The rename; not `dir`, which stays with `a`.
    assert_eq!(seen.placed, [placed(&src.join("file"), &dst.join("file"))]);
    assert_eq!(fs::read_to_string(dst.join("file")).unwrap(), "f");
    assert!(!src.join("file").exists());
    assert_eq!(fs::read_to_string(dst.join("dir/a")).unwrap(), "older");
    assert_eq!(
        fs::read_to_string(src.join("dir/a")).unwrap(),
        "0123456789",
        "stays"
    );
    assert_eq!(fs::read(dst.join("dir/sub/b")).unwrap(), vec![7; 100_000]);
    assert!(!src.join("dir/sub").exists());
}

/// The local file system, where every rename crosses file systems, and what is written
/// arrives late, as on a host; or, with a `stall`, as on a host that stops answering. If
/// `literal`, it resolves no symlinks, as Go's pkg/sftp, or as no path shows a bind mount. If
/// `refuse_dirs`, it makes no new directory, as in one that another user owns.
#[derive(Default)]
struct OtherDevice {
    stall: Option<Stall>,
    incomplete: Option<PathBuf>,
    literal: bool,
    refuse_dirs: bool,
    change_target: bool,
}

/// Where a host stops answering, and the job it cancels as it does.
#[derive(Debug, Clone)]
struct Stall {
    at: Stage,
    cancel: CancellationToken,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Stage {
    Create,
    Unconfirmed,
    BeforeRename,
    BeforeLink,
    MovingOriginal,
    RemoveLink,
    RemoveOriginal,
    RemoveDirectory,
    Inspect,
    Read,
    Write,
    Settle,
    Finish,
    Attributes,
}

/// Never ends at the `stage` where `stall` stops answering, once it has cancelled its job.
async fn stall_at(stall: Option<&Stall>, stage: Stage) {
    if let Some(stall) = stall.filter(|stall| stall.at == stage) {
        stall.cancel.cancel();
        std::future::pending::<()>().await;
    }
}

/// A local file whose writes arrive only as the job waits for them, 64 KiB at a time.
#[derive(Debug)]
struct Late {
    writer: noc_vfs::LocalWriter,
    arrived: u64,
    stall: Option<Stall>,
}

impl noc_vfs::FileWriter for Late {
    async fn metadata(&mut self) -> Result<Metadata, VfsError> {
        self.writer.metadata().await
    }

    fn local_file(&mut self) -> Option<&mut tokio::fs::File> {
        if self
            .stall
            .as_ref()
            .is_some_and(|s| s.at == Stage::RemoveDirectory)
        {
            None
        } else {
            self.writer.local_file()
        }
    }

    async fn write(&mut self, data: Vec<u8>) -> Result<(), VfsError> {
        if self.writer.written() > 0 {
            stall_at(self.stall.as_ref(), Stage::Write).await;
        }
        self.writer.write(data).await
    }

    fn written(&self) -> u64 {
        self.arrived
    }

    async fn settle(&mut self) -> Result<bool, VfsError> {
        stall_at(self.stall.as_ref(), Stage::Settle).await;
        // As a server's answer, it comes after others have had their turn.
        tokio::task::yield_now().await;
        let left = self.writer.written() - self.arrived;
        self.arrived += left.min(64 * 1024);
        Ok(left > 0)
    }

    async fn set_attributes(
        &mut self,
        permissions: Option<u32>,
        modified: Option<SystemTime>,
    ) -> Result<(), VfsError> {
        stall_at(self.stall.as_ref(), Stage::Attributes).await;
        self.writer.set_attributes(permissions, modified).await
    }

    async fn finish(self) -> Result<(), VfsError> {
        stall_at(self.stall.as_ref(), Stage::Finish).await;
        self.writer.finish().await
    }
}

/// A local file read as from a host, whose answers may stop after the first.
#[derive(Debug)]
struct Remote {
    reader: noc_vfs::LocalReader,
    read: bool,
    stall: Option<Stall>,
}

impl noc_vfs::FileReader for Remote {
    async fn read(&mut self) -> Result<Option<Vec<u8>>, VfsError> {
        if self.read {
            stall_at(self.stall.as_ref(), Stage::Read).await;
        }
        self.read = true;
        self.reader.read().await
    }

    fn metadata(&self) -> Option<&Metadata> {
        self.reader.metadata()
    }
}

impl Vfs for OtherDevice {
    type Path = PathBuf;
    type Reader = Remote;
    type Writer = Late;
    type Dir = LocalDir;

    async fn list_dir(&self, path: &PathBuf) -> Result<Vec<noc_vfs::DirEntry>, VfsError> {
        LocalFs.list_dir(path).await
    }
    async fn metadata(&self, path: &PathBuf) -> Result<Metadata, VfsError> {
        LocalFs.metadata(path).await
    }
    async fn symlink_metadata(&self, path: &PathBuf) -> Result<Metadata, VfsError> {
        if self.stall.is_some() && path.with_file_name("copy").exists() {
            stall_at(self.stall.as_ref(), Stage::Inspect).await;
        }
        let mut metadata = LocalFs.symlink_metadata(path).await?;
        if let Some(stall) = &self.stall {
            let before = match stall.at {
                Stage::BeforeRename => {
                    path.ends_with("a") && !leftovers(path.as_path().parent().unwrap()).is_empty()
                }
                Stage::BeforeLink => {
                    path.to_string_lossy().contains(".noc-") && metadata.size == Some(3)
                }
                _ => false,
            };
            if before {
                stall.cancel.cancel();
            }
        }
        if self.incomplete.as_ref() == Some(path) {
            metadata.inode = None;
            metadata.modified = None;
        }
        Ok(metadata)
    }
    async fn space(&self, path: &PathBuf) -> Result<Option<noc_vfs::Space>, VfsError> {
        LocalFs.space(path).await
    }
    async fn canonicalize(&self, path: &PathBuf) -> Result<PathBuf, VfsError> {
        if self.literal {
            return Ok(path.clone());
        }
        LocalFs.canonicalize(path).await
    }
    async fn create_dir(&self, path: &PathBuf) -> Result<(), VfsError> {
        // A name that is taken tells so before the directory refuses it.
        if self.refuse_dirs && LocalFs.symlink_metadata(path).await.is_err() {
            return Err(VfsError::Io(io::ErrorKind::PermissionDenied.into()));
        }
        LocalFs.create_dir(path).await
    }
    async fn remove_file(&self, path: &PathBuf) -> Result<(), VfsError> {
        stall_at(self.stall.as_ref(), Stage::RemoveOriginal).await;
        LocalFs.remove_file(path).await
    }
    async fn remove_dir(&self, path: &PathBuf) -> Result<(), VfsError> {
        stall_at(self.stall.as_ref(), Stage::RemoveDirectory).await;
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
        Ok(Remote {
            reader: LocalFs.open_file_in(dir, path).await?,
            read: false,
            stall: self.stall.clone(),
        })
    }
    async fn open_regular_file(&self, path: &PathBuf) -> Result<Self::Reader, VfsError> {
        Ok(Remote {
            reader: LocalFs.open_regular_file(path).await?,
            read: false,
            stall: self.stall.clone(),
        })
    }
    async fn set_dir_attributes(
        &self,
        dir: &LocalDir,
        path: &PathBuf,
        permissions: Option<u32>,
        modified: Option<SystemTime>,
    ) -> Result<(), VfsError> {
        stall_at(self.stall.as_ref(), Stage::Attributes).await;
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
        if self
            .stall
            .as_ref()
            .is_some_and(|s| matches!(s.at, Stage::MovingOriginal | Stage::RemoveOriginal))
        {
            LocalFs.rename(from, to, false).await?;
            stall_at(self.stall.as_ref(), Stage::MovingOriginal).await;
            return Ok(());
        }
        // Copies rename their temporary files, which stay on one device.
        if from.to_string_lossy().contains(".noc-") {
            return LocalFs.rename(from, to, replace).await;
        }
        if self.change_target {
            fs::write(to, "another").unwrap();
        }
        Err(VfsError::Io(io::ErrorKind::CrossesDevices.into()))
    }
    async fn publish_file(
        &self,
        from: &PathBuf,
        to: &PathBuf,
        check: impl Fn() -> Result<(), VfsError> + Send + Sync,
        published: impl FnOnce() + Send,
    ) -> Result<(), VfsError> {
        check()?;
        LocalFs.hard_link(from, to).await?;
        published();
        stall_at(self.stall.as_ref(), Stage::RemoveLink).await;
        LocalFs.remove_file(from).await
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
        Ok(Remote {
            reader: LocalFs.open_file_range(path, offset, length).await?,
            read: false,
            stall: self.stall.clone(),
        })
    }
    async fn create_file(
        &self,
        path: &PathBuf,
        replace: Option<&Metadata>,
    ) -> Result<Self::Writer, VfsError> {
        let writer = LocalFs.create_file(path, replace).await?;
        Ok(self.late(writer))
    }
    async fn create_temporary(
        &self,
        path: &PathBuf,
        private: bool,
    ) -> Result<(Late, PathBuf), VfsError> {
        if self
            .stall
            .as_ref()
            .is_some_and(|s| s.at == Stage::Unconfirmed)
        {
            fs::write(path, "someone else").unwrap();
            stall_at(self.stall.as_ref(), Stage::Unconfirmed).await;
        }
        if self
            .stall
            .as_ref()
            .is_some_and(|s| s.at == Stage::RemoveDirectory)
        {
            fs::create_dir(path).unwrap();
            fs::set_permissions(path, fs::Permissions::from_mode(0o700)).unwrap();
            let (writer, path) = LocalFs.create_temporary(&path.join("data"), true).await?;
            return Ok((self.late(writer), path));
        }
        let (writer, path) = LocalFs.create_temporary(path, private).await?;
        if let Some(stall) = self.stall.as_ref().filter(|s| s.at == Stage::Create) {
            stall.cancel.cancel();
            tokio::task::yield_now().await;
        }
        Ok((self.late(writer), path))
    }
}

impl OtherDevice {
    fn late(&self, writer: noc_vfs::LocalWriter) -> Late {
        Late {
            writer,
            arrived: 0,
            stall: self.stall.clone(),
        }
    }
}

#[tokio::test]
async fn a_name_taken_before_a_copy_is_renamed_to_it_asks_and_keeps_the_copy() {
    // `None` renames to `name`.
    for (choice, name, there) in [
        (Some(Choice::Overwrite), "a", "new"),
        (None, "a_2", "other"),
        (Some(Choice::Skip), "", "other"),
    ] {
        let root = tempfile::tempdir().unwrap();
        let (src, dst) = both_sides(root.path(), &[("a", "new", "")]);
        let answer = choice.map_or_else(|| rename_to(&dst.join(name)), Conflict::once);
        let script = Script {
            conflicts: &[answer],
            ..Script::default()
        };
        let racing = testing::Racing::default();
        let from = (&LocalFs, vec![src.join("a")]);
        let (outcome, seen) = run_script(from, (&racing, dst.clone()), BOTH, script).await;
        assert!(seen.failed.is_empty(), "{name}: {seen:?}");
        assert_eq!(seen.exists.len(), 1, "{name}");
        assert_eq!(seen.copied, 3, "copied once: {name}");
        assert_eq!(fs::read_to_string(dst.join("a")).unwrap(), there, "{name}");
        if name.is_empty() {
            assert_eq!(outcome.skipped, 1);
        } else {
            assert_eq!(outcome.done, 1, "{name}");
            assert_eq!(fs::read_to_string(dst.join(name)).unwrap(), "new");
        }
        assert_eq!(leftovers(&dst), Vec::<PathBuf>::new(), "{name}");
    }
}

#[tokio::test]
async fn a_move_keeps_the_source_if_the_copy_or_connection_changed_during_a_question() {
    for reconnect in [false, true] {
        let root = tempfile::tempdir().unwrap();
        let (src, dst) = both_sides(root.path(), &[("a", "original", "")]);
        let source = testing::Racing::default();
        let target = testing::Racing::default();
        let (events, mut incoming) = mpsc::unbounded_channel();
        let work = async {
            let from = Endpoint {
                vfs: &source,
                report: &report::<PathBuf>,
            };
            let to = Endpoint {
                vfs: &target,
                report: &report::<PathBuf>,
            };
            let options = CopyOptions {
                remove_sources: true,
                ..BOTH
            };
            let mut reporter = Reporter::new(events, CancellationToken::new());
            copy(
                from,
                vec![src.join("a")],
                to,
                dst.clone(),
                options,
                &mut reporter,
            )
            .await
        };
        let questions = async {
            let mut failed = false;
            while let Some(event) = incoming.recv().await {
                match event {
                    Event::Exists { reply, .. } => {
                        if reconnect {
                            source
                                .reconnected
                                .store(true, std::sync::atomic::Ordering::Relaxed);
                        } else {
                            fs::write(&leftovers(&dst)[0], "tampered with").unwrap();
                        }
                        reply.send(Conflict::once(Choice::Overwrite)).unwrap();
                    }
                    Event::Failed {
                        step, error, reply, ..
                    } => {
                        assert_eq!(
                            step,
                            if reconnect {
                                Step::Remove
                            } else {
                                Step::Rename
                            }
                        );
                        assert_matches!(error, VfsError::Changed(_));
                        reply.send(Resolution::once(Decision::Skip)).unwrap();
                        failed = true;
                    }
                    _ => {}
                }
            }
            assert!(failed);
        };
        tokio::join!(work, questions);
        assert_eq!(fs::read_to_string(src.join("a")).unwrap(), "original");
        let expected = if reconnect { "original" } else { "other" };
        assert_eq!(fs::read_to_string(dst.join("a")).unwrap(), expected);
        if !reconnect {
            assert_eq!(
                fs::read_to_string(&leftovers(&dst)[0]).unwrap(),
                "tampered with"
            );
        }
    }
}

#[tokio::test]
async fn a_move_requires_size_and_time_when_there_is_no_inode() {
    let tmp = tempfile::tempdir().unwrap();
    let path = tmp.path().join("source");
    fs::write(&path, "original").unwrap();
    let mut copied = LocalFs.symlink_metadata(&path).await.unwrap();
    copied.inode = None;
    copied.modified = None;
    let racing = testing::Racing::default();
    racing
        .fail_inspection
        .store(true, std::sync::atomic::Ordering::Relaxed);
    // Refuse the removal even before looking up the current attributes.
    assert!(!leads_to(&racing, None, &path, Some(&copied)).await.unwrap());
}

#[tokio::test]
async fn a_late_conflict_does_not_let_a_move_remove_a_newer_remote_source() {
    let root = tempfile::tempdir().unwrap();
    let (src, dst) = both_sides(root.path(), &[("a", "original", "")]);
    let Some((_server, sftp)) = testing::sftp_server(&src).await else {
        return;
    };
    let racing = testing::Racing::default();
    let (events, mut incoming) = mpsc::unbounded_channel();
    let work = async {
        let from = Endpoint {
            vfs: &sftp,
            report: &report::<RemotePath>,
        };
        let to = Endpoint {
            vfs: &racing,
            report: &report::<PathBuf>,
        };
        let options = CopyOptions {
            remove_sources: true,
            ..BOTH
        };
        let mut reporter = Reporter::new(events, CancellationToken::new());
        copy(
            from,
            vec![RemotePath::from("a")],
            to,
            dst.clone(),
            options,
            &mut reporter,
        )
        .await
    };
    let questions = async {
        let mut refused = false;
        while let Some(event) = incoming.recv().await {
            match event {
                Event::Exists { reply, .. } => {
                    fs::write(src.join("a"), "newer contents").unwrap();
                    reply.send(Conflict::once(Choice::Overwrite)).unwrap();
                }
                Event::Failed {
                    step, error, reply, ..
                } => {
                    assert_eq!(step, Step::Remove);
                    assert_matches!(error, VfsError::Changed(_));
                    reply.send(Resolution::once(Decision::Skip)).unwrap();
                    refused = true;
                }
                _ => {}
            }
        }
        assert!(refused);
    };
    tokio::join!(work, questions);
    assert_eq!(fs::read_to_string(src.join("a")).unwrap(), "newer contents");
    assert_eq!(fs::read_to_string(dst.join("a")).unwrap(), "original");
    sftp.close().await.unwrap();
}

#[tokio::test]
async fn a_late_rename_to_the_source_through_another_alias_never_removes_it() {
    let root = tempfile::tempdir().unwrap();
    let (src, dst) = both_sides(root.path(), &[("a", "original", "")]);
    let Some((_server, sftp)) = testing::sftp_server(root.path()).await else {
        return;
    };
    let options = CopyOptions {
        remove_sources: true,
        ..BOTH
    };
    let script = Script {
        conflicts: &[rename_to(&src.join("a")), Conflict::once(Choice::Overwrite)],
        failures: &[Decision::Skip],
        ..Script::default()
    };
    let racing = testing::Racing::default();
    let from = (&sftp, vec![RemotePath::from("src/a")]);
    let (outcome, seen) = run_script(from, (&racing, dst.clone()), options, script).await;
    assert_eq!(seen.steps, [Step::Create]);
    assert_eq!((outcome.done, outcome.skipped), (0, 1));
    assert_eq!(fs::read_to_string(src.join("a")).unwrap(), "original");
    assert_eq!(fs::read_to_string(dst.join("a")).unwrap(), "other");
    assert_eq!(leftovers(root.path()), Vec::<PathBuf>::new());
    sftp.close().await.unwrap();
}

#[tokio::test]
async fn a_late_overwrite_takes_the_new_targets_permissions() {
    let root = tempfile::tempdir().unwrap();
    let (src, dst) = both_sides(root.path(), &[("a", "new", "")]);
    let secret = dst.join("private");
    fs::write(&secret, "old").unwrap();
    fs::set_permissions(&secret, fs::Permissions::from_mode(0o600)).unwrap();
    let options = CopyOptions {
        preserve: false,
        ..BOTH
    };
    let script = Script {
        conflicts: &[rename_to(&secret), Conflict::once(Choice::Overwrite)],
        ..Script::default()
    };
    let racing = testing::Racing::default();
    let from = (&LocalFs, vec![src.join("a")]);
    let (outcome, _) = run_script(from, (&racing, dst.clone()), options, script).await;
    assert_eq!(outcome.done, 1);
    assert_eq!(mode(&secret), 0o600);
    assert_eq!(fs::read_to_string(&secret).unwrap(), "new");
    assert_eq!(fs::read_to_string(dst.join("a")).unwrap(), "other");
    assert_eq!(leftovers(&dst), Vec::<PathBuf>::new());
}

#[tokio::test]
async fn a_name_taken_before_a_move_renames_to_it_asks() {
    let root = tempfile::tempdir().unwrap();
    let (src, dst) = both_sides(root.path(), &[("a", "new", "")]);
    let script = Script {
        conflicts: &[Conflict::once(Choice::Overwrite)],
        ..Script::default()
    };
    let racing = testing::Racing::default();
    let (outcome, seen) = run_move(&racing, vec![src.join("a")], dst.clone(), script).await;
    assert!(seen.failed.is_empty(), "{seen:?}");
    assert_eq!(seen.exists.len(), 1);
    assert_eq!(outcome.done, 1);
    assert_eq!(seen.placed, [placed(&src.join("a"), &dst.join("a"))]);
    assert!(!src.join("a").exists());
    assert_eq!(fs::read_to_string(dst.join("a")).unwrap(), "new");
}

#[tokio::test]
async fn a_move_across_file_systems_keeps_what_it_replaces_until_the_copy_takes_its_place() {
    // As over SFTP: a rename across file systems fails as if the name were taken. A failed
    // rename names the source, a failed copy the target.
    let (crossing, cut) = (io::ErrorKind::CrossesDevices, io::ErrorKind::BrokenPipe);
    for (fail, there, failed) in [
        (vec![vec![crossing]], "new", None),
        (vec![vec![crossing], vec![cut]], "old", Some("dst/a")),
        (vec![vec![cut]], "old", Some("src/a")),
    ] {
        let root = tempfile::tempdir().unwrap();
        let (src, dst) = both_sides(root.path(), &[("a", "new", "old")]);
        let failed: Vec<_> = failed
            .map(|path| report(&root.path().join(path)))
            .into_iter()
            .collect();
        let script = Script {
            failures: &[Decision::Skip],
            conflicts: &[Conflict::once(Choice::Overwrite)],
            ..Script::default()
        };
        let vfs = testing::NoReplace::failing(&fail);
        let (_, seen) = run_move(&vfs, vec![src.join("a")], dst.clone(), script).await;
        assert_eq!(seen.exists.len(), 1, "the copy asks no more: {fail:?}");
        assert_eq!(seen.failed, failed, "{fail:?}");
        assert_eq!(
            fs::read_to_string(dst.join("a")).unwrap(),
            there,
            "{fail:?}"
        );
        assert_eq!(src.join("a").exists(), there == "old", "{fail:?}");
        assert_eq!(leftovers(&dst), Vec::<PathBuf>::new(), "{fail:?}");
    }
}

#[tokio::test]
async fn without_posix_rename_what_a_copy_replaces_stays_until_the_copy_takes_its_place() {
    for cut in [false, true] {
        let root = tempfile::tempdir().unwrap();
        let (src, dst) = both_sides(root.path(), &[("file", "new", "old")]);
        symlink("new", src.join("link")).unwrap();
        symlink("old", dst.join("link")).unwrap();
        let fail = if cut {
            vec![vec![io::ErrorKind::BrokenPipe]; 2]
        } else {
            Vec::new()
        };
        let script = Script {
            failures: &[Decision::Skip; 2],
            conflicts: &[all(Choice::Overwrite)],
            ..Script::default()
        };
        let vfs = testing::NoReplace::failing(&fail);
        let sources = vec![src.join("file"), src.join("link")];
        let (_, seen) = run_script((&LocalFs, sources), (&vfs, dst.clone()), BOTH, script).await;
        let there = if cut { "old" } else { "new" };
        let steps = if cut {
            vec![Step::Rename; 2]
        } else {
            Vec::new()
        };
        assert_eq!(seen.steps, steps, "cut: {cut}");
        assert_eq!(fs::read_to_string(dst.join("file")).unwrap(), there);
        assert_eq!(fs::read_link(dst.join("link")).unwrap(), Path::new(there));
        assert_eq!(leftovers(&dst), Vec::<PathBuf>::new(), "cut: {cut}");
    }
}

#[tokio::test]
async fn what_a_failed_rename_could_not_put_back_goes_back_once_the_failure_is_answered() {
    let cut = io::ErrorKind::BrokenPipe;
    for (moving, answer, there) in [
        (true, Decision::Retry, "new"),
        (true, Decision::Skip, "old"),
        (false, Decision::Retry, "new"),
        (false, Decision::Skip, "old"),
    ] {
        let case = format!("moving: {moving}, {answer:?}");
        let root = tempfile::tempdir().unwrap();
        let (src, dst) = both_sides(root.path(), &[("a", "new", "old")]);
        // Asked again on Retry: the target is back.
        let script = Script {
            failures: &[answer],
            conflicts: &[
                Conflict::once(Choice::Overwrite),
                Conflict::once(Choice::Overwrite),
            ],
            ..Script::default()
        };
        // The rename fails, and so does putting back what it put aside, as with the connection
        // lost; it is back by the answer.
        let vfs = testing::NoReplace::failing(&[vec![cut, cut]]);
        let sources = vec![src.join("a")];
        let (_, seen) = if moving {
            run_move(&vfs, sources, dst.clone(), script).await
        } else {
            run_script((&LocalFs, sources), (&vfs, dst.clone()), BOTH, script).await
        };
        assert_eq!(seen.steps, [Step::Rename], "{case}");
        assert_eq!(fs::read_to_string(dst.join("a")).unwrap(), there, "{case}");
        assert_eq!(leftovers(&dst), Vec::<PathBuf>::new(), "{case}");
    }
}

#[tokio::test]
async fn an_edit_retries_a_checked_restoration_before_a_new_upload() {
    for changed in [
        "neither", "target", "backup", "stop", "restored", "renamed", "dir",
    ] {
        let root = tempfile::tempdir().unwrap();
        let (src, dst) = both_sides(root.path(), &[("a", "new", "old")]);
        let (source, target, other) = (src.join("a"), dst.join("a"), dst.join("other"));
        let renamed = matches!(changed, "renamed" | "dir");
        if renamed {
            fs::write(&other, "beside").unwrap();
        }
        fs::set_permissions(&target, fs::Permissions::from_mode(0o750)).unwrap();
        let expected = LocalFs.symlink_metadata(&source).await.unwrap();
        let mut original = None;
        let first = testing::NoReplace::failing(&[vec![io::ErrorKind::BrokenPipe; 3]]);
        let upload = async |host: &testing::NoReplace, original: &mut Option<Original<PathBuf>>| {
            let (events, incoming) = mpsc::unbounded_channel();
            let cancel = CancellationToken::new();
            if changed == "stop" {
                let stop = cancel.clone();
                *host.after_aside.lock().unwrap() = Some(Box::new(move || stop.cancel()));
            }
            let rename = renamed && original.is_none();
            let mut reporter = Reporter::new(events, cancel.clone());
            let work = async {
                let to = Endpoint {
                    vfs: host,
                    report: &report::<PathBuf>,
                };
                let sent = copy_edited(
                    diff_side(),
                    source.clone(),
                    &expected,
                    to,
                    target.clone(),
                    original,
                    &mut reporter,
                )
                .await;
                drop(reporter);
                sent
            };
            let conflicts = [rename_to(&other), Conflict::once(Choice::Overwrite)];
            let script = Script {
                failures: &[Decision::Abort],
                conflicts: if rename { &conflicts } else { &conflicts[1..] },
                ..Script::default()
            };
            tokio::join!(work, listen(incoming, &cancel, script))
        };
        if changed == "stop" {
            let (sent, _) = upload(&testing::NoReplace::default(), &mut original).await;
            assert!(sent.aborted && original.is_none());
            assert_eq!(fs::read_to_string(&target).unwrap(), "old");
            assert_eq!(leftovers(&dst), Vec::<PathBuf>::new());
            continue;
        }
        let (sent, seen) = upload(&first, &mut original).await;
        let aside = if renamed { &other } else { &target };
        assert!(sent.aborted && !aside.exists(), "{seen:?}");
        let backup = original.as_ref().unwrap().path().clone();
        let was = if renamed { "beside" } else { "old" };
        assert_eq!(fs::read_to_string(&backup).unwrap(), was);
        match changed {
            "target" => fs::write(&target, "other").unwrap(),
            "backup" => fs::write(&backup, "other").unwrap(),
            "restored" => fs::rename(&backup, &target).unwrap(),
            "dir" => {
                fs::remove_file(&target).unwrap();
                fs::create_dir(&target).unwrap();
            }
            _ => {}
        }
        let (sent, seen) = upload(&testing::NoReplace::default(), &mut original).await;
        if renamed {
            assert_eq!(fs::read_to_string(&other).unwrap(), "beside");
        }
        if changed == "dir" {
            assert!(sent.aborted && original.is_none(), "{seen:?}");
            assert_eq!(seen.steps, [Step::Inspect]);
            assert!(seen.exists.is_empty() && seen.copied == 0);
            assert!(names(&target).is_empty() && leftovers(&dst).is_empty());
        } else if matches!(changed, "neither" | "restored" | "renamed") {
            assert_eq!(sent.done, 1, "{seen:?}");
            assert_eq!(seen.exists.len(), 1);
            assert_eq!(fs::read_to_string(&target).unwrap(), "new");
            assert_eq!(mode(&target), 0o750);
            assert!(original.is_none() && leftovers(&dst).is_empty());
        } else {
            assert!(sent.aborted && original.is_some(), "{seen:?}");
            assert_eq!(seen.exists, Vec::new());
            if changed == "target" {
                assert_eq!(fs::read_to_string(&target).unwrap(), "other");
                assert_eq!(fs::read_to_string(&backup).unwrap(), "old");
            } else {
                assert!(!target.exists());
                assert_eq!(fs::read_to_string(&backup).unwrap(), "other");
            }
        }
    }
}

#[tokio::test]
async fn what_cannot_go_back_at_the_answer_goes_back_after_the_next() {
    let root = tempfile::tempdir().unwrap();
    let (src, dst) = both_sides(root.path(), &[("a", "new", "old")]);
    let script = Script {
        failures: &[Decision::Skip, Decision::Skip],
        conflicts: &[Conflict::once(Choice::Overwrite)],
        ..Script::default()
    };
    // Still lost at the first answer; the source that is gone fails once it is back.
    let cut = io::ErrorKind::BrokenPipe;
    let vfs = testing::NoReplace::failing(&[vec![cut, cut, cut]]);
    let sources = vec![src.join("a"), src.join("gone")];
    let (_, seen) = run_move(&vfs, sources, dst.clone(), script).await;
    assert_eq!(seen.steps, [Step::Rename, Step::Inspect]);
    assert_eq!(fs::read_to_string(dst.join("a")).unwrap(), "old");
    assert_eq!(fs::read_to_string(src.join("a")).unwrap(), "new");
    assert_eq!(leftovers(&dst), Vec::<PathBuf>::new());
}

#[tokio::test]
async fn a_link_a_direct_copy_would_replace_stays_if_the_source_cannot_be_read() {
    let root = tempfile::tempdir().unwrap();
    let (src, dst) = both_sides(root.path(), &[("file", "new", "")]);
    symlink("elsewhere", dst.join("file")).unwrap();
    fs::set_permissions(src.join("file"), fs::Permissions::from_mode(0o000)).unwrap();
    if fs::read(src.join("file")).is_ok() {
        // Root reads it anyway.
        return;
    }
    let script = Script {
        failures: &[Decision::Skip],
        conflicts: &[Conflict::once(Choice::Overwrite)],
        ..Script::default()
    };
    let options = CopyOptions {
        atomic: false,
        ..BOTH
    };
    let sources = vec![src.join("file")];
    let (_, seen) = run_script(
        (&LocalFs, sources),
        (&LocalFs, dst.clone()),
        options,
        script,
    )
    .await;
    assert_eq!(seen.steps, [Step::Read]);
    assert_eq!(
        fs::read_link(dst.join("file")).unwrap(),
        Path::new("elsewhere")
    );
}

#[tokio::test]
async fn a_link_a_link_would_replace_stays_if_the_source_cannot_be_read() {
    for atomic in [false, true] {
        let root = tempfile::tempdir().unwrap();
        let path = |name: &str| root.path().join(name);
        fs::create_dir_all(path("src/sub")).unwrap();
        fs::create_dir_all(path("dst/sub")).unwrap();
        symlink("new", path("src/sub/link")).unwrap();
        symlink("old", path("dst/sub/link")).unwrap();
        // Counted, then gone once its directory is open, as on a lost connection.
        let from = testing::Racing::default();
        let link = path("src/sub/link");
        *from.after_open_dir.lock().unwrap() = Some(Box::new(move || {
            fs::remove_file(link).unwrap();
        }));
        let script = Script {
            failures: &[Decision::Skip],
            conflicts: &[Conflict::once(Choice::Overwrite)],
            ..Script::default()
        };
        let options = CopyOptions { atomic, ..BOTH };
        let sources = vec![path("src/sub")];
        let to = (&LocalFs, path("dst"));
        let (_, seen) = run_script((&from, sources), to, options, script).await;
        let case = format!("atomic: {atomic}");
        assert_eq!(seen.exists.len(), 1, "{case}");
        assert_eq!(seen.steps, [Step::Read], "{case}");
        let there = fs::read_link(path("dst/sub/link")).unwrap();
        assert_eq!(there, Path::new("old"), "{case}");
        assert_eq!(leftovers(&path("dst")), Vec::<PathBuf>::new(), "{case}");
    }
}

#[tokio::test]
async fn a_retry_after_a_lost_connection_replaces_what_the_failed_copy_left() {
    for atomic in [false, true] {
        let root = tempfile::tempdir().unwrap();
        let src = root.path().join("file");
        fs::write(&src, vec![7; 600_000]).unwrap();
        let dst = root.path().join("dst");
        fs::create_dir(&dst).unwrap();
        let options = CopyOptions { atomic, ..BOTH };
        let from = (&LocalFs, vec![src]);
        let (outcome, seen) = run(
            from,
            (&testing::Lost::default(), dst.clone()),
            options,
            &[Decision::Retry],
            false,
        )
        .await;
        assert_eq!(seen.steps, [Step::Write], "atomic: {atomic}");
        // Without a question about the name the first try took.
        assert!(seen.exists.is_empty(), "atomic: {atomic}");
        assert_eq!(outcome.done, 1, "atomic: {atomic}");
        assert_eq!(fs::read(dst.join("file")).unwrap(), vec![7; 600_000]);
        let names: Vec<_> = fs::read_dir(&dst)
            .unwrap()
            .map(|entry| entry.unwrap().file_name())
            .collect();
        assert_eq!(names, ["file"], "nothing else is left, atomic: {atomic}");
    }
}

#[tokio::test]
async fn bytes_count_as_they_arrive() {
    let root = tempfile::tempdir().unwrap();
    let src = root.path().join("file");
    fs::write(&src, vec![7; 300_000]).unwrap();
    let dst = root.path().join("dst");
    fs::create_dir(&dst).unwrap();
    let from = (&LocalFs, vec![src]);
    let (outcome, seen) = run(
        from,
        (&OtherDevice::default(), dst.clone()),
        BOTH,
        &[],
        false,
    )
    .await;
    assert_eq!(outcome.done, 1);
    // Read and written 256 KiB at a time, it arrives 64 KiB at a time once all is written.
    let done: Vec<u64> = seen.bytes.iter().map(|(done, _)| *done).collect();
    assert_eq!(done, [0, 65_536, 131_072, 196_608, 262_144, 300_000]);
    assert_eq!(seen.copied, 300_000);
    assert_eq!(fs::read(dst.join("file")).unwrap(), vec![7; 300_000]);
}

#[tokio::test]
async fn the_total_follows_files_that_changed_since_they_were_counted() {
    // While the copy asks about the taken name of `a`, a file it has counted grows and
    // another shrinks: the total takes what each holds, so that the bytes done never go
    // past it, and come to it.
    let root = tempfile::tempdir().unwrap();
    let src = root.path().join("src");
    fs::create_dir(&src).unwrap();
    let names = ["a", "grows", "shrinks", "z"];
    for (name, size) in names.into_iter().zip([10, 1_000, 200_000, 3]) {
        fs::write(src.join(name), vec![7; size]).unwrap();
    }
    let dst = root.path().join("dst");
    fs::create_dir(&dst).unwrap();
    fs::write(dst.join("a"), "taken").unwrap();
    let (events, mut incoming) = mpsc::unbounded_channel();
    let mut reporter = Reporter::new(events, CancellationToken::new());
    let job = async {
        let side = Endpoint {
            vfs: &LocalFs,
            report: &report::<PathBuf>,
        };
        let sources = names.map(|name| src.join(name)).to_vec();
        let outcome = copy_within(side, sources, dst.clone(), BOTH, &mut reporter).await;
        drop(reporter);
        outcome
    };
    let watch = async {
        let mut bytes = Vec::new();
        while let Some(event) = incoming.recv().await {
            match event {
                Event::Progress(progress) => {
                    bytes.push((progress.bytes_done, progress.bytes_total));
                }
                Event::Exists { reply, .. } => {
                    fs::write(src.join("grows"), vec![7; 300_000]).unwrap();
                    fs::write(src.join("shrinks"), vec![7; 5]).unwrap();
                    let _ = reply.send(Conflict::once(Choice::Overwrite));
                }
                Event::Scanning { .. } => {}
                Event::Failed { path, .. } => panic!("{path} failed"),
                Event::Placed { .. } => panic!("a copy places nothing"),
            }
        }
        bytes
    };
    let (outcome, bytes) = tokio::join!(job, watch);
    assert_eq!((outcome.done, outcome.aborted), (4, false));
    assert_eq!(bytes.first(), Some(&(0, 201_013)), "as counted");
    assert!(bytes.iter().all(|(done, total)| done <= total), "{bytes:?}");
    // As `z` starts, then once it is done.
    let end = &bytes[bytes.len() - 2..];
    assert_eq!(end, [(300_015, 300_018), (300_018, 300_018)]);
    assert_eq!(fs::read(dst.join("grows")).unwrap().len(), 300_000);
}

/// Copies `source` to `target` with `options` and `cancel`, within the while a cancelled job
/// has.
async fn cancelled_copy<A, B>(
    (from, source): (&A, PathBuf),
    (to, target): (&B, PathBuf),
    options: CopyOptions,
    cancel: &CancellationToken,
) -> Option<Outcome>
where
    A: Vfs<Path = PathBuf>,
    B: Vfs<Path = PathBuf>,
{
    let (events, incoming) = mpsc::unbounded_channel();
    let mut reporter = Reporter::new(events, cancel.clone());
    let job = async {
        let from = Endpoint {
            vfs: from,
            report: &report::<PathBuf>,
        };
        let to = Endpoint {
            vfs: to,
            report: &report::<PathBuf>,
        };
        let outcome = copy(from, vec![source], to, target, options, &mut reporter).await;
        drop(reporter);
        outcome
    };
    let job = crate::in_time(cancel, job);
    let (ended, _) = tokio::join!(job, listen(incoming, cancel, Script::default()));
    ended
}

#[tokio::test(start_paused = true)]
async fn stopping_an_edit_prevents_publication_but_keeps_a_confirmed_upload_successful() {
    for at in [
        Stage::BeforeRename,
        Stage::BeforeLink,
        Stage::MovingOriginal,
        Stage::RemoveDirectory,
        Stage::RemoveOriginal,
        Stage::RemoveLink,
        Stage::Unconfirmed,
    ] {
        let root = tempfile::tempdir().unwrap();
        let (src, dst) = both_sides(root.path(), &[("a", "new", "old")]);
        let source = src.join("a");
        let target = dst.join("a");
        let expected = LocalFs.symlink_metadata(&source).await.unwrap();
        let cancel = CancellationToken::new();
        let host = OtherDevice {
            stall: Some(Stall {
                at,
                cancel: cancel.clone(),
            }),
            ..OtherDevice::default()
        };
        let (events, incoming) = mpsc::unbounded_channel();
        let mut reporter = Reporter::new(events, cancel.clone());
        let mut original = None;
        let upload = async {
            let to = Endpoint {
                vfs: &host,
                report: &report::<PathBuf>,
            };
            let outcome = copy_edited(
                diff_side(),
                source,
                &expected,
                to,
                target.clone(),
                &mut original,
                &mut reporter,
            )
            .await;
            drop(reporter);
            outcome
        };
        let renamed = dst.join("renamed");
        let answer = if matches!(at, Stage::BeforeLink | Stage::RemoveLink) {
            rename_to(&renamed)
        } else {
            Conflict::once(Choice::Overwrite)
        };
        let script = Script {
            conflicts: &[answer],
            ..Script::default()
        };
        let (sent, seen) = tokio::join!(upload, listen(incoming, &cancel, script));
        assert!(cancel.is_cancelled(), "{at:?}: {seen:?}");
        let published = matches!(
            at,
            Stage::RemoveDirectory | Stage::RemoveOriginal | Stage::RemoveLink
        );
        assert_eq!(
            (sent.done, sent.aborted),
            (u64::from(published), !published)
        );
        assert_eq!(sent.skipped, 0);
        if at == Stage::MovingOriginal {
            assert!(!target.exists());
            assert_eq!(fs::read_to_string(original.unwrap().path()).unwrap(), "old");
            continue;
        }
        assert!(original.is_none());
        if at == Stage::RemoveLink {
            assert_eq!(fs::read_to_string(&target).unwrap(), "old");
            assert_eq!(fs::read_to_string(renamed).unwrap(), "new");
            continue;
        }
        assert!(!renamed.exists());
        assert_eq!(
            fs::read_to_string(target).unwrap(),
            if published { "new" } else { "old" }
        );
    }
}

#[tokio::test(start_paused = true)]
async fn a_cancel_with_no_create_reply_leaves_an_unconfirmed_name_alone() {
    let root = tempfile::tempdir().unwrap();
    let (src, dst) = both_sides(root.path(), &[("a", "new", "")]);
    let cancel = CancellationToken::new();
    let host = OtherDevice {
        stall: Some(Stall {
            at: Stage::Unconfirmed,
            cancel: cancel.clone(),
        }),
        ..OtherDevice::default()
    };
    let ended = cancelled_copy(
        (&LocalFs, src.join("a")),
        (&host, dst.clone()),
        BOTH,
        &cancel,
    )
    .await;
    assert!(ended.is_none());
    let left = leftovers(&dst);
    assert_eq!(left.len(), 1);
    assert_eq!(fs::read_to_string(&left[0]).unwrap(), "someone else");
}

#[tokio::test]
async fn a_cancel_stops_each_wait_on_a_host_and_takes_away_the_copy() {
    use Stage::{Attributes, Create, Finish, Read, Settle, Write};
    for at in [Create, Read, Write, Settle, Finish, Attributes] {
        let root = tempfile::tempdir().unwrap();
        let src = root.path().join("file");
        fs::write(&src, vec![7; 600_000]).unwrap();
        let dst = root.path().join("dst");
        fs::create_dir(&dst).unwrap();
        // A create reply can arrive just after cancellation. Other waits never answer.
        let cancel = CancellationToken::new();
        let stall = Some(Stall {
            at,
            cancel: cancel.clone(),
        });
        let host = OtherDevice {
            stall,
            ..OtherDevice::default()
        };
        let ended = if at == Read {
            cancelled_copy((&host, src), (&LocalFs, dst.clone()), BOTH, &cancel).await
        } else {
            cancelled_copy((&LocalFs, src), (&host, dst.clone()), BOTH, &cancel).await
        };
        assert!(
            ended.is_some_and(|outcome| outcome.aborted),
            "{at:?}: {ended:?}"
        );
        let left: Vec<_> = fs::read_dir(&dst).unwrap().collect();
        assert!(left.is_empty(), "{at:?}: {left:?}");
    }
}

#[tokio::test]
async fn a_cancel_stops_the_wait_for_what_is_on_its_way() {
    let root = tempfile::tempdir().unwrap();
    let src = root.path().join("file");
    fs::write(&src, vec![7; 300_000]).unwrap();
    let dst = root.path().join("dst");
    fs::create_dir(&dst).unwrap();
    // Cancelled once the first 64 KiB have arrived, with all of it written.
    let from = (&LocalFs, vec![src]);
    let (outcome, seen) = run(
        from,
        (&OtherDevice::default(), dst.clone()),
        BOTH,
        &[],
        true,
    )
    .await;
    assert!(outcome.aborted);
    assert!(seen.copied < 300_000, "{seen:?}");
    assert!(
        fs::read_dir(&dst).unwrap().next().is_none(),
        "no part of it"
    );
}

#[tokio::test]
async fn moving_across_file_systems_copies_and_removes() {
    let root = tempfile::tempdir().unwrap();
    let src = sources(root.path());
    let dst = root.path().join("dst");
    fs::create_dir(&dst).unwrap();
    let moving = vec![src.join("dir"), src.join("file")];
    let (outcome, seen) = run_move(
        &OtherDevice::default(),
        moving,
        dst.clone(),
        Script::default(),
    )
    .await;
    assert!(seen.failed.is_empty(), "{seen:?}");
    // dir, a, sub, b, link, dangling, and file, copied one by one.
    assert_eq!(outcome.done, 7);
    check_dir(&dst.join("dir"));
    assert_eq!(fs::read_dir(&src).unwrap().count(), 0, "all of it moved");
}

#[tokio::test]
async fn a_move_counts_what_it_could_not_rename_before_it_copies() {
    // Files alone, with no directory to list: the counting is reported all the same, so that
    // the window starts the speed and the time left of the copy over, rather than take the
    // tries to rename for work; and each file counts as it is found, rather than none until
    // the copy, as each takes a round trip on a host.
    let root = tempfile::tempdir().unwrap();
    let src = root.path().join("src");
    fs::create_dir(&src).unwrap();
    fs::write(src.join("one"), "1").unwrap();
    fs::write(src.join("two"), "22").unwrap();
    let dst = root.path().join("dst");
    fs::create_dir(&dst).unwrap();
    let moving = vec![src.join("one"), src.join("two")];
    let (outcome, seen) = run_move(
        &OtherDevice::default(),
        moving,
        dst.clone(),
        Script::default(),
    )
    .await;
    assert_eq!(outcome.done, 2, "{seen:?}");
    // A report as it tries each rename, with no data; then the copy, with its own.
    let copying = seen.bytes.iter().position(|&(_, total)| total > 0);
    assert_eq!(copying, Some(2), "{seen:?}");
    let scanned = [(2, 0, 0, 0), (2, 1, 0, 1), (2, 2, 0, 3)];
    assert_eq!(seen.scanned, scanned, "{seen:?}");
    assert_eq!(fs::read_to_string(dst.join("two")).unwrap(), "22");
    assert_eq!(fs::read_dir(&src).unwrap().count(), 0, "all of it moved");
}

#[tokio::test]
async fn a_move_tells_the_directories_once_it_copies() {
    // As it renames, it knows the kind of each source only once it has renamed it, so it
    // tells none; the copy that follows counts those it renamed among its own.
    let root = tempfile::tempdir().unwrap();
    let src = root.path().join("src");
    fs::create_dir_all(src.join("whole")).unwrap();
    fs::create_dir_all(src.join("merge")).unwrap();
    fs::write(src.join("merge/x"), "x").unwrap();
    let dst = root.path().join("dst");
    fs::create_dir_all(dst.join("merge")).unwrap();
    let moving = vec![src.join("whole"), src.join("merge")];
    let (outcome, seen) = run_move(&LocalFs, moving, dst.clone(), Script::default()).await;
    assert_eq!(outcome.done, 3, "whole, merge, and x: {seen:?}");
    // As it renames whole and tries merge; then at merge, at x, and as the data of x arrives.
    let renaming = [None, None];
    let copying = [(1, 2), (2, 2), (2, 2)].map(|(done, total)| Some(Tally { done, total }));
    assert_eq!(seen.dirs, [&renaming[..], &copying].concat(), "{seen:?}");
    assert_eq!(seen.scanned, [(2, 0, 0, 0), (2, 1, 1, 0), (2, 2, 1, 1)]);
    assert!(dst.join("whole").is_dir() && dst.join("merge/x").is_file());
}

#[tokio::test]
async fn moves_on_a_host() {
    let root = tempfile::tempdir().unwrap();
    let src = sources(root.path());
    let Some((_server, sftp)) = testing::sftp_server(root.path()).await else {
        return;
    };
    fs::create_dir(root.path().join("dst")).unwrap();
    let moving = vec![RemotePath::from("src/dir"), RemotePath::from("src/file")];
    let target = RemotePath::from("dst");
    let (outcome, seen) = run_move(&sftp, moving, target, Script::default()).await;
    assert!(seen.failed.is_empty(), "{seen:?}");
    assert_eq!(outcome.done, 2, "two renames");
    check_dir(&root.path().join("dst/dir"));
    assert_eq!(fs::read_dir(&src).unwrap().count(), 0);
    sftp.close().await.unwrap();
}

#[tokio::test]
async fn a_directory_moves_over_a_file_it_was_asked_to_replace() {
    /// Moves `src/d`, holding `a`, in `root` over the file `dst/d` with `vfs`.
    async fn check<V: Vfs>(vfs: &V, source: V::Path, target: V::Path, root: &Path) {
        let script = Script {
            conflicts: &[Conflict::once(Choice::Overwrite)],
            ..Script::default()
        };
        let (outcome, seen) = run_move(vfs, vec![source], target, script).await;
        assert!(seen.failed.is_empty(), "{seen:?}");
        assert_eq!((outcome.done, seen.exists.len()), (1, 1));
        assert_eq!(fs::read_to_string(root.join("dst/d/a")).unwrap(), "a");
        assert!(!root.join("src/d").exists());
        assert_eq!(leftovers(&root.join("dst")), Vec::<PathBuf>::new());
    }
    fn dirs() -> tempfile::TempDir {
        let root = tempfile::tempdir().unwrap();
        fs::create_dir_all(root.path().join("src/d")).unwrap();
        fs::write(root.path().join("src/d/a"), "a").unwrap();
        fs::create_dir(root.path().join("dst")).unwrap();
        fs::write(root.path().join("dst/d"), "file").unwrap();
        root
    }

    let root = dirs();
    let (src, dst) = (root.path().join("src/d"), root.path().join("dst"));
    check(&LocalFs, src, dst, root.path()).await;
    let root = dirs();
    let Some((_server, sftp)) = testing::sftp_server(root.path()).await else {
        return;
    };
    let (src, dst) = (RemotePath::from("src/d"), RemotePath::from("dst"));
    check(&sftp, src, dst, root.path()).await;
    sftp.close().await.unwrap();
}

#[tokio::test]
async fn a_directory_moves_into_a_directory_a_symlink_has_its_name() {
    let root = tempfile::tempdir().unwrap();
    let (src, dst) = (root.path().join("src"), root.path().join("dst"));
    fs::create_dir_all(src.join("d")).unwrap();
    fs::write(src.join("d/a"), "a").unwrap();
    fs::create_dir_all(dst.join("real")).unwrap();
    symlink("real", dst.join("d")).unwrap();
    let (outcome, seen) = run_move(
        &LocalFs,
        vec![src.join("d")],
        dst.clone(),
        Script::default(),
    )
    .await;
    assert!(
        seen.failed.is_empty() && seen.exists.is_empty(),
        "merged: {seen:?}"
    );
    assert_eq!(outcome.done, 2, "the directory and what it holds");
    assert_eq!(fs::read_to_string(dst.join("real/a")).unwrap(), "a");
    assert!(dst.join("d").is_symlink());
    assert!(!src.join("d").exists());
}

/// `src/d` holding `a` in a new directory, with `dst/d` a symlink to it, and `via` one to `src`.
fn source_and_links() -> tempfile::TempDir {
    let root = tempfile::tempdir().unwrap();
    fs::create_dir_all(root.path().join("src/d")).unwrap();
    fs::write(root.path().join("src/d/a"), "a").unwrap();
    fs::create_dir(root.path().join("dst")).unwrap();
    symlink("../src/d", root.path().join("dst/d")).unwrap();
    symlink("src", root.path().join("via")).unwrap();
    root
}

/// Moves `source` to `target` with `vfs`, answering Overwrite for all and Skip on a failure.
async fn move_over<V: Vfs>(vfs: &V, source: V::Path, target: V::Path) -> Seen {
    let script = Script {
        failures: &[Decision::Skip],
        conflicts: &[all(Choice::Overwrite)],
        ..Script::default()
    };
    run_move(vfs, vec![source], target, script).await.1
}

#[tokio::test]
async fn a_directory_does_not_move_into_itself_through_a_symlink() {
    // Into `via`, whose `d` is `src/d`; and locally to `dst`, through the symlink `d`.
    let root = source_and_links();
    let (src, path) = (root.path().join("src/d"), |name| root.path().join(name));
    for target in ["via", "dst"] {
        let seen = move_over(&LocalFs, src.clone(), path(target)).await;
        assert_eq!(
            seen.steps,
            [Step::Create],
            "the source itself: {target}: {seen:?}"
        );
        assert_eq!(fs::read_to_string(path("src/d/a")).unwrap(), "a");
    }
    assert!(path("dst/d").is_symlink());
    let Some((_server, sftp)) = testing::sftp_server(root.path()).await else {
        return;
    };
    let seen = move_over(&sftp, RemotePath::from("src/d"), RemotePath::from("via")).await;
    assert_eq!(
        seen.steps,
        [Step::Create],
        "by where the paths lead: {seen:?}"
    );
    assert_eq!(fs::read_to_string(path("src/d/a")).unwrap(), "a");
    sftp.close().await.unwrap();
}

#[tokio::test]
async fn a_directory_that_cannot_take_the_place_of_a_file_across_file_systems_does_not_copy() {
    let root = tempfile::tempdir().unwrap();
    let path = |name| root.path().join(name);
    fs::create_dir_all(path("src/d")).unwrap();
    fs::write(path("src/d/a"), "a").unwrap();
    fs::create_dir(path("dst")).unwrap();
    fs::write(path("dst/d"), "file").unwrap();
    let vfs = testing::NoReplace::failing(&[vec![io::ErrorKind::CrossesDevices]]);
    let seen = move_over(&vfs, path("src/d"), path("dst")).await;
    assert_eq!(seen.steps, [Step::Rename], "{seen:?}");
    assert_eq!(fs::read_to_string(path("src/d/a")).unwrap(), "a");
    assert_eq!(fs::read_to_string(path("dst/d")).unwrap(), "file");
    assert_eq!(leftovers(&path("dst")), Vec::<PathBuf>::new());
}

#[tokio::test]
async fn on_a_host_a_directory_replaces_a_symlink_it_was_asked_to() {
    // A host tells no inodes to show that the symlink leads to the source.
    let root = source_and_links();
    let Some((_server, sftp)) = testing::sftp_server(root.path()).await else {
        return;
    };
    let seen = move_over(&sftp, RemotePath::from("src/d"), RemotePath::from("dst")).await;
    assert!(seen.failed.is_empty(), "{seen:?}");
    assert_eq!(seen.exists.len(), 1, "asked about the symlink");
    assert_eq!(
        fs::read_to_string(root.path().join("dst/d/a")).unwrap(),
        "a"
    );
    assert!(!root.path().join("dst/d").is_symlink());
    assert!(!root.path().join("src/d").exists());
    sftp.close().await.unwrap();
}

/// `a` holding `x` and `sub/y`, `b` holding `z`, and `link`, a symlink to `a`.
fn a_and_link() -> tempfile::TempDir {
    let root = tempfile::tempdir().unwrap();
    let path = |name| root.path().join(name);
    fs::create_dir_all(path("a/sub")).unwrap();
    fs::write(path("a/x"), "x").unwrap();
    fs::write(path("a/sub/y"), "y").unwrap();
    fs::create_dir(path("b")).unwrap();
    fs::write(path("b/z"), "z").unwrap();
    symlink("a", path("link")).unwrap();
    root
}

/// Whether `a` in `root` holds what [`a_and_link`] put there, and nothing else.
fn a_as_it_was(root: &Path) -> bool {
    names(&root.join("a")) == ["sub", "x"]
        && names(&root.join("a/sub")) == ["y"]
        && fs::read_to_string(root.join("a/x")).is_ok_and(|x| x == "x")
}

#[tokio::test]
async fn a_directory_does_not_go_into_itself_through_a_symlink_to_it() {
    // A move whose rename fails as crossing file systems, as on a host whose server says only
    // that it failed, copied into the source and removed it as it went; a copy nested itself.
    // Into its own directory spelled otherwise too, where the file system ignores case: macOS
    // resolves that, an OpenSSH server does not, but its directory lists one spelling alone.
    async fn check<V: Vfs>(vfs: &V, path: impl Fn(&str) -> V::Path, root: &Path) {
        let reason = format!("into itself: {}", report(&path("a")));
        let mut targets = vec!["link", "link/sub", "link/new"];
        if ignores_case(root) {
            targets.push("A/sub");
        }
        for target in targets {
            let script = skipping(&[Decision::Skip]);
            let (outcome, seen) = run_move(vfs, vec![path("a")], path(target), script).await;
            assert_eq!(seen.reasons, [reason.as_str()], "{target}: {seen:?}");
            assert_eq!(seen.steps, [Step::Create], "{target}");
            assert_eq!((outcome.done, outcome.skipped), (0, 1), "{target}");
            assert!(a_as_it_was(root), "{target}");
        }
        let script = skipping(&[Decision::Skip]);
        let one = vec![path("a")];
        let (outcome, seen) = run_within(vfs, one, path("link"), PLAIN, script).await;
        assert_eq!(seen.reasons, [reason], "a copy: {seen:?}");
        assert_eq!((outcome.done, outcome.skipped), (0, 1));
        assert!(a_as_it_was(root), "a copy");
    }

    let root = a_and_link();
    let path = |name: &str| root.path().join(name);
    check(&LocalFs, path, root.path()).await;
    check(&OtherDevice::default(), path, root.path()).await;
    // Where no path shows it, as across a bind mount, the inodes do.
    let literal = OtherDevice {
        literal: true,
        ..OtherDevice::default()
    };
    check(&literal, path, root.path()).await;
    let Some((_server, sftp)) = testing::sftp_server(root.path()).await else {
        return;
    };
    check(&sftp, |name: &str| RemotePath::from(name), root.path()).await;
    sftp.close().await.unwrap();
}

#[tokio::test]
async fn a_symlink_moves_into_what_it_leads_to_and_so_do_other_sources() {
    let root = a_and_link();
    let path = |name: &str| root.path().join(name);
    let one = vec![path("link")];
    let (outcome, seen) = run_move(&LocalFs, one, path("a"), Script::default()).await;
    assert!(seen.failed.is_empty(), "{seen:?}");
    assert_eq!(outcome.done, 1);
    assert!(path("a/link").is_symlink());
    assert!(fs::symlink_metadata(path("link")).is_err());

    let root = a_and_link();
    let path = |name: &str| root.path().join(name);
    let script = skipping(&[Decision::Skip]);
    let both = vec![path("a"), path("b")];
    let (outcome, seen) = run_move(&LocalFs, both, path("link"), script).await;
    assert_eq!(seen.failed, [report(&path("link/a"))], "{seen:?}");
    assert_eq!((outcome.done, outcome.skipped), (1, 1));
    assert_eq!(fs::read_to_string(path("a/b/z")).unwrap(), "z");
    assert!(!path("b").exists());
}

#[tokio::test]
async fn on_a_host_a_directory_does_not_copy_over_itself_through_a_symlink() {
    // Into `via`, whose `d` is `src/d`, into `dst`, whose `d` leads to it, and where the file
    // system ignores case, into `SRC`: each file was a taken name, which Overwrite emptied with
    // `transfer.atomic_upload` off.
    let root = source_and_links();
    let Some((_server, sftp)) = testing::sftp_server(root.path()).await else {
        return;
    };
    let mut targets = vec!["via", "dst"];
    if ignores_case(root.path()) {
        targets.push("SRC");
    }
    for target in targets {
        let script = skipping(&[Decision::Skip]);
        let one = vec![RemotePath::from("src/d")];
        let (outcome, seen) = run_within(&sftp, one, RemotePath::from(target), PLAIN, script).await;
        let reason = format!("same file: {target}/d");
        assert_eq!(seen.reasons, [reason], "{target}: {seen:?}");
        assert!(seen.exists.is_empty(), "{target}: {seen:?}");
        assert_eq!(outcome.done, 0, "{target}");
    }
    assert_eq!(names(&root.path().join("src/d")), ["a"]);
    assert_eq!(
        fs::read_to_string(root.path().join("src/d/a")).unwrap(),
        "a"
    );
    sftp.close().await.unwrap();
}

/// `src/d` holding `a` and `sub/b`, `dst/d`, a symlink to `src/d/sub`, and `deep/d/sub`, one
/// to `src/d`.
fn links_into_the_source() -> tempfile::TempDir {
    let root = tempfile::tempdir().unwrap();
    let path = |name| root.path().join(name);
    for dir in ["src/d/sub", "dst", "deep/d"] {
        fs::create_dir_all(path(dir)).unwrap();
    }
    fs::write(path("src/d/a"), "a").unwrap();
    fs::write(path("src/d/sub/b"), "b").unwrap();
    symlink("../src/d/sub", path("dst/d")).unwrap();
    symlink("../../src/d", path("deep/d/sub")).unwrap();
    root
}

#[tokio::test]
async fn a_directory_does_not_go_into_itself_through_a_symlink_where_it_goes() {
    // The copy went into its own source, which then held what it did, and more.
    async fn check<V: Vfs>(vfs: &V, path: impl Fn(&str) -> V::Path, root: &Path) {
        let copy = async |target: &str| {
            let script = skipping(&[Decision::Skip]);
            run_within(vfs, vec![path("src/d")], path(target), PLAIN, script).await
        };
        let (_, seen) = copy("dst").await;
        let reason = format!("into itself: {}", report(&path("src/d")));
        assert_eq!(seen.reasons, [reason], "{seen:?}");
        assert_eq!(seen.failed, [report(&path("dst/d"))]);
        // Deeper, once it has gone into a directory there.
        let (_, seen) = copy("deep").await;
        let reason = format!("same file: {}", report(&path("deep/d/sub")));
        assert_eq!(seen.reasons, [reason], "{seen:?}");
        assert_eq!(fs::read_to_string(root.join("deep/d/a")).unwrap(), "a");
        assert_eq!(names(&root.join("src/d")), ["a", "sub"]);
        assert_eq!(names(&root.join("src/d/sub")), ["b"]);
    }

    let root = links_into_the_source();
    let path = |name: &str| root.path().join(name);
    let literal = OtherDevice {
        literal: true,
        ..OtherDevice::default()
    };
    check(&literal, path, root.path()).await;
    let root = links_into_the_source();
    let path = |name: &str| root.path().join(name);
    check(&LocalFs, path, root.path()).await;
    // A move merges into what the symlink leads to, which it copies to.
    let script = skipping(&[Decision::Skip]);
    let (_, seen) = run_move(&LocalFs, vec![path("src/d")], path("dst"), script).await;
    assert_eq!(seen.failed, [report(&path("dst/d"))], "{seen:?}");
    assert_eq!(names(&path("src/d")), ["a", "sub"]);
    assert_eq!(names(&path("src/d/sub")), ["b"]);

    let root = links_into_the_source();
    let Some((_server, sftp)) = testing::sftp_server(root.path()).await else {
        return;
    };
    check(&sftp, |name: &str| RemotePath::from(name), root.path()).await;
    sftp.close().await.unwrap();
}

#[tokio::test]
async fn on_a_host_that_minds_case_names_spelled_otherwise_are_other_entries() {
    // Copies made with Preserve, alike in all but the case of their names: the directory that
    // lists both tells that neither is the other.
    let root = tempfile::tempdir().unwrap();
    if ignores_case(root.path()) {
        return;
    }
    let path = |name: &str| root.path().join(name);
    for dir in ["Photos/2024", "photos/2024"] {
        fs::create_dir_all(path(dir)).unwrap();
    }
    for name in ["Photos/2024/p.jpg", "photos/2024/p.jpg", "f", "F"] {
        fs::write(path(name), "same").unwrap();
    }
    for name in [
        "Photos/2024/p.jpg",
        "photos/2024/p.jpg",
        "f",
        "F",
        "Photos/2024",
    ] {
        set_modified(&path(name), at(1_000));
    }
    set_modified(&path("photos/2024"), at(1_000));
    let Some((_server, sftp)) = testing::sftp_server(root.path()).await else {
        return;
    };
    let remote = |name: &str| RemotePath::from(name);
    let overwrite = || Script {
        conflicts: &[Conflict {
            this: Choice::Overwrite,
            rest: Rest::Ask,
        }],
        ..Script::default()
    };
    // Into the other directory, which it merges with, asking about the file there.
    let one = vec![remote("Photos/2024")];
    let (outcome, seen) = run_within(&sftp, one, remote("photos"), PLAIN, overwrite()).await;
    assert!(seen.failed.is_empty(), "{seen:?}");
    assert_eq!((outcome.done, seen.exists.len()), (2, 1), "{seen:?}");
    // Over the other file, which it asks about and replaces.
    let (outcome, seen) = run_move(&sftp, vec![remote("f")], remote("F"), overwrite()).await;
    assert!(seen.failed.is_empty(), "{seen:?}");
    assert_eq!((outcome.done, seen.exists.len()), (1, 1), "{seen:?}");
    assert_eq!(names(root.path()), ["F", "Photos", "photos"]);
    // Into a directory in the other one.
    let one = vec![remote("photos")];
    let (outcome, seen) = run_move(&sftp, one, remote("Photos/2024"), Script::default()).await;
    assert!(seen.failed.is_empty(), "{seen:?}");
    assert_eq!(outcome.done, 1);
    assert!(path("Photos/2024/photos/2024/p.jpg").is_file());
    sftp.close().await.unwrap();
}

#[tokio::test]
async fn names_found_apart_in_a_directory_are_not_listed_again() {
    let root = tempfile::tempdir().unwrap();
    let real = root.path().canonicalize().unwrap();
    fs::create_dir(real.join("a")).unwrap();
    let (a, upper) = (real.join("a"), real.join("A"));
    let mut apart = Vec::new();
    if ignores_case(&real) {
        // One entry, as its directory lists `a` alone; unless found two before.
        let one = spelled_within(&LocalFs, &a, &upper, &mut apart)
            .await
            .unwrap();
        assert_eq!(one, Some(upper.clone()));
        let mut apart = vec![(real.clone(), b"a".to_vec(), b"A".to_vec())];
        let found = spelled_within(&LocalFs, &a, &upper.join("x"), &mut apart).await;
        assert_eq!(found.unwrap(), None);
    } else {
        fs::create_dir(&upper).unwrap();
        let found = spelled_within(&LocalFs, &a, &upper, &mut apart).await;
        assert_eq!(found.unwrap(), None);
        assert_eq!(apart, [(real, b"a".to_vec(), b"A".to_vec())]);
    }
}

/// `src/d` holding `z/g` and `l/d/z/g`, and `dst/d/l`, a symlink to `src`, as `link` names it.
fn a_link_above_the_source(link: &str) -> tempfile::TempDir {
    let root = tempfile::tempdir().unwrap();
    let path = |name| root.path().join(name);
    for dir in ["src/d/z", "src/d/l/d/z", "dst/d"] {
        fs::create_dir_all(path(dir)).unwrap();
    }
    fs::write(path("src/d/z/g"), "g").unwrap();
    fs::write(path("src/d/l/d/z/g"), "mirror").unwrap();
    symlink(link, path("dst/d/l")).unwrap();
    root
}

#[tokio::test]
async fn a_directory_does_not_go_into_itself_below_a_symlink_above_it() {
    // `dst/d/l` leads to `src`, so `dst/d/l/d`, no symlink, is `src/d`: Overwrite of the taken
    // `dst/d/l/d/z/g` replaced `src/d/z/g` before it was copied.
    async fn check<V: Vfs>(vfs: &V, path: impl Fn(&str) -> V::Path, root: &Path) {
        let script = skipping(&[Decision::Skip]);
        let one = vec![path("src/d")];
        let (_, seen) = run_within(vfs, one, path("dst"), PLAIN, script).await;
        let reason = format!("same file: {}", report(&path("dst/d/l/d")));
        assert_eq!(seen.reasons, [reason], "{seen:?}");
        assert!(seen.exists.is_empty(), "{seen:?}");
        assert_eq!(fs::read_to_string(root.join("src/d/z/g")).unwrap(), "g");
        assert_eq!(fs::read_to_string(root.join("dst/d/z/g")).unwrap(), "g");
        let mirror = fs::read_to_string(root.join("src/d/l/d/z/g")).unwrap();
        assert_eq!(mirror, "mirror");
        assert_eq!(names(&root.join("src")), ["d"]);
    }

    let root = a_link_above_the_source("../../src");
    let path = |name: &str| root.path().join(name);
    check(&LocalFs, path, root.path()).await;
    let root = a_link_above_the_source("../../src");
    let path = |name: &str| root.path().join(name);
    let literal = OtherDevice {
        literal: true,
        ..OtherDevice::default()
    };
    check(&literal, path, root.path()).await;
    let root = a_link_above_the_source("../../src");
    let Some((_server, sftp)) = testing::sftp_server(root.path()).await else {
        return;
    };
    check(&sftp, |name: &str| RemotePath::from(name), root.path()).await;
    sftp.close().await.unwrap();
    // The symlink spelled otherwise, which a host keeps as written, where the file system ignores
    // case: the root, which lists `src` alone, shows that `dst/d/l/d` is `src/d`.
    let root = a_link_above_the_source("../../SRC");
    if !ignores_case(root.path()) {
        return;
    }
    let Some((_server, sftp)) = testing::sftp_server(root.path()).await else {
        return;
    };
    check(&sftp, |name: &str| RemotePath::from(name), root.path()).await;
    sftp.close().await.unwrap();
}

#[tokio::test]
async fn a_rule_for_the_rest_by_size_keeps_a_file_a_directory_would_replace() {
    let root = tempfile::tempdir().unwrap();
    let (src, dst) = both_sides(root.path(), &[("a", "new", "old")]);
    fs::create_dir(src.join("x")).unwrap();
    fs::write(dst.join("x"), vec![7; 100_000]).unwrap();
    let script = Script {
        conflicts: &[Conflict {
            this: Choice::Overwrite,
            rest: Rest::OverwriteLarger,
        }],
        ..Script::default()
    };
    let sources = vec![src.join("a"), src.join("x")];
    let (outcome, seen) = run_move(&LocalFs, sources, dst.clone(), script).await;
    assert!(seen.failed.is_empty(), "{seen:?}");
    assert_eq!((outcome.done, outcome.skipped), (1, 1));
    assert_eq!(fs::read_to_string(dst.join("a")).unwrap(), "new");
    assert_eq!(fs::read(dst.join("x")).unwrap().len(), 100_000);
    assert!(src.join("x").is_dir());
}

/// Whether the file system of `dir` ignores case.
fn ignores_case(dir: &Path) -> bool {
    fs::write(dir.join("probe"), "").unwrap();
    let ignores = dir.join("PROBE").exists();
    fs::remove_file(dir.join("probe")).unwrap();
    ignores
}

/// Writing straight into the target, which empties it first: what would lose a source.
const PLAIN: CopyOptions = CopyOptions {
    preserve: false,
    atomic: false,
    remove_sources: false,
    overwrite: false,
};

const ABORT: &[Conflict] = &[Conflict {
    this: Choice::Abort,
    rest: Rest::Ask,
}];

/// Skips each failure; a copy over its source would ask about a taken name, and abort.
fn skipping(failures: &[Decision]) -> Script<'_> {
    Script {
        failures,
        conflicts: ABORT,
        cancel_midway: false,
    }
}

#[tokio::test]
async fn a_copy_does_not_go_over_a_hard_link_of_its_source() {
    let root = tempfile::tempdir().unwrap();
    let src = sources(root.path());
    fs::hard_link(src.join("file"), src.join("hard")).unwrap();
    let script = skipping(&[Decision::Skip]);
    let one = vec![src.join("file")];
    let (outcome, seen) = run_within(&LocalFs, one, src.join("hard"), PLAIN, script).await;
    assert_eq!(
        seen.failed,
        [src.join("hard").to_string_lossy()],
        "{seen:?}"
    );
    assert_eq!(seen.steps, [Step::Create]);
    assert!(seen.exists.is_empty(), "{seen:?}");
    assert_eq!((outcome.done, outcome.skipped), (0, 1));
    assert_eq!(fs::read_to_string(src.join("file")).unwrap(), "f");
}

#[tokio::test]
async fn a_copy_does_not_go_over_its_source_spelled_otherwise() {
    let root = tempfile::tempdir().unwrap();
    if !ignores_case(root.path()) {
        return;
    }
    let src = sources(root.path());
    let upper = root.path().join("SRC");
    // One source to its own name in another case: a file, and a directory, which would go
    // into itself.
    for (name, other) in [("file", "FILE"), ("dir", "Dir")] {
        let script = skipping(&[Decision::Skip]);
        let one = vec![src.join(name)];
        let (outcome, seen) = run_within(&LocalFs, one, src.join(other), PLAIN, script).await;
        assert_eq!(seen.failed.len(), 1, "{name}: {seen:?}");
        assert_eq!((outcome.done, outcome.skipped), (0, 1), "{name}");
    }
    // Into their own directory spelled otherwise: each of them is its own target.
    let script = skipping(&[Decision::Skip, Decision::Skip]);
    let both = vec![src.join("dir"), src.join("file")];
    let (outcome, seen) = run_within(&LocalFs, both, upper, PLAIN, script).await;
    assert_eq!(seen.failed.len(), 2, "once each: {seen:?}");
    assert!(seen.exists.is_empty(), "{seen:?}");
    assert_eq!(outcome.done, 0);
    assert_eq!(names(&src), ["dir", "file"]);
    assert_eq!(fs::read_to_string(src.join("file")).unwrap(), "f");
    check_dir(&src.join("dir"));
    assert!(!src.join("dir/dir").exists());
}

#[tokio::test]
async fn a_move_to_its_own_name_spelled_otherwise_takes_that_spelling() {
    let root = tempfile::tempdir().unwrap();
    if !ignores_case(root.path()) {
        return;
    }
    let src = sources(root.path());
    for (name, other) in [("file", "File"), ("dir", "DIR")] {
        let one = vec![src.join(name)];
        let (outcome, seen) = run_move(&LocalFs, one, src.join(other), Script::default()).await;
        assert!(seen.failed.is_empty() && seen.exists.is_empty(), "{seen:?}");
        assert_eq!(outcome.done, 1, "{name}");
        let went = placed(&src.join(name), &src.join(other));
        assert_eq!(seen.placed, [went], "{name}");
    }
    assert_eq!(names(&src), ["DIR", "File"]);
    assert_eq!(fs::read_to_string(src.join("File")).unwrap(), "f");
    check_dir(&src.join("DIR"));

    // Into its own directory spelled otherwise, it stays where it is.
    let script = skipping(&[Decision::Skip]);
    let one = vec![src.join("File")];
    let (outcome, seen) = run_move(&LocalFs, one, root.path().join("SRC"), script).await;
    assert_eq!(seen.failed.len(), 1, "{seen:?}");
    assert_eq!((outcome.done, outcome.skipped), (0, 1));
    assert!(seen.placed.is_empty(), "skipped");
    assert_eq!(fs::read_to_string(src.join("File")).unwrap(), "f");
}

#[tokio::test]
async fn on_a_host_a_copy_does_not_go_over_its_source_spelled_otherwise() {
    let root = tempfile::tempdir().unwrap();
    if !ignores_case(root.path()) {
        return;
    }
    let src = sources(root.path());
    let Some((_server, sftp)) = testing::sftp_server(root.path()).await else {
        return;
    };
    let path = RemotePath::from;
    let script = skipping(&[Decision::Skip]);
    let one = vec![path("src/file")];
    let (outcome, seen) = run_within(&sftp, one, path("src/FILE"), PLAIN, script).await;
    assert_eq!(seen.failed, ["src/FILE"], "{seen:?}");
    assert_eq!((outcome.done, outcome.skipped), (0, 1));
    assert_eq!(fs::read_to_string(src.join("file")).unwrap(), "f");

    let one = vec![path("src/file")];
    let (outcome, seen) = run_move(&sftp, one, path("src/File"), Script::default()).await;
    assert!(seen.failed.is_empty() && seen.exists.is_empty(), "{seen:?}");
    assert_eq!(outcome.done, 1);
    assert_eq!(names(&src), ["File", "dir"]);
    sftp.close().await.unwrap();
}

#[tokio::test]
async fn on_a_host_a_copy_written_directly_over_a_hard_link_of_its_source_keeps_it() {
    // A host tells no inodes, so nothing shows that the target is the source; written straight
    // into it, the copy would empty both before reading a byte.
    let root = tempfile::tempdir().unwrap();
    let src = sources(root.path());
    fs::hard_link(src.join("file"), src.join("hard")).unwrap();
    let Some((_server, sftp)) = testing::sftp_server(root.path()).await else {
        return;
    };
    let path = RemotePath::from;
    let overwrite = [Conflict::once(Choice::Overwrite)];
    let script = || Script {
        conflicts: &overwrite,
        ..Script::default()
    };
    let check = |(outcome, seen): (Outcome, Seen), case: &str| {
        assert!(
            seen.failed.is_empty() && seen.exists.len() == 1,
            "{case}: {seen:?}"
        );
        assert_eq!(outcome.done, 1, "{case}");
        for name in ["file", "hard"] {
            let kept = fs::read_to_string(src.join(name)).unwrap();
            assert_eq!(kept, "f", "{case}: {name}");
        }
        assert_eq!(names(&src), ["dir", "file", "hard"], "{case}");
    };
    let one = vec![path("src/file")];
    let copied = run_within(&sftp, one, path("src/hard"), PLAIN, script()).await;
    check(copied, "on a host");
    // From this machine to itself as a host, which its size and time tell may be the source.
    fs::remove_file(src.join("hard")).unwrap();
    fs::hard_link(src.join("file"), src.join("hard")).unwrap();
    let to = (&sftp, path("src/hard"));
    let copied = run_script((&LocalFs, vec![src.join("file")]), to, PLAIN, script()).await;
    check(copied, "from the local file system");
    // An upload of another file still writes directly: through a hard link here.
    fs::hard_link(src.join("file"), src.join("linked")).unwrap();
    let to = (&sftp, path("src/linked"));
    let (outcome, _) = run_script((&LocalFs, vec![src.join("dir/a")]), to, PLAIN, script()).await;
    assert_eq!(outcome.done, 1);
    let through = fs::read_to_string(src.join("file")).unwrap();
    assert_eq!(through, "0123456789", "written directly");
    sftp.close().await.unwrap();
}

#[tokio::test]
async fn a_copy_or_a_move_to_its_own_path_reached_another_way_fails() {
    // Through another alias of its host, or between this machine and itself as a host: no
    // inode tells, but the temporary file shows beside the source.
    async fn check<A: Vfs, B: Vfs>(
        (from, source): (&A, A::Path),
        (to, target): (&B, B::Path),
        options: CopyOptions,
        case: &str,
    ) {
        let script = Script {
            failures: &[Decision::Skip],
            conflicts: &[Conflict::once(Choice::Overwrite)],
            ..Script::default()
        };
        let reported = report(&target);
        let (outcome, seen) = run_script((from, vec![source]), (to, target), options, script).await;
        assert_eq!(seen.failed, [reported], "{case}: {seen:?}");
        assert_eq!(seen.steps, [Step::Create], "{case}");
        assert_eq!((outcome.done, outcome.skipped), (0, 1), "{case}");
    }
    let root = tempfile::tempdir().unwrap();
    let src = sources(root.path());
    let (Some((_one, one)), Some((_other, other))) = (
        testing::sftp_server(root.path()).await,
        testing::sftp_server(root.path()).await,
    ) else {
        return;
    };
    let path = RemotePath::from;
    for options in [PLAIN, BOTH] {
        for remove_sources in [false, true] {
            let options = CopyOptions {
                remove_sources,
                ..options
            };
            let file = || (&one, path("src/file"));
            check(file(), (&other, path("src/file")), options, "hosts").await;
            check(file(), (&LocalFs, src.join("file")), options, "down").await;
            let up = (&LocalFs, src.join("file"));
            check(up, (&one, path("src/file")), options, "up").await;
            let case = format!("{options:?}");
            assert_eq!(fs::read_to_string(src.join("file")).unwrap(), "f", "{case}");
            assert_eq!(leftovers(&src), Vec::<PathBuf>::new(), "{case}");
        }
    }
    // A move from a host would make a link where it is, then remove it.
    let options = CopyOptions {
        remove_sources: true,
        ..PLAIN
    };
    let link = || (&one, path("src/dir/link"));
    check(link(), (&other, path("src/dir/link")), options, "hosts").await;
    check(link(), (&LocalFs, src.join("dir/link")), options, "down").await;
    let up = (&LocalFs, src.join("dir/link"));
    check(up, (&one, path("src/dir/link")), options, "up").await;
    assert_eq!(fs::read_link(src.join("dir/link")).unwrap(), Path::new("a"));
    // A directory a move would go into is its source: it fails once, and all in it stays, an
    // empty directory too, which the move would remove.
    fs::create_dir(src.join("dir/empty")).unwrap();
    let skip = || Script {
        failures: &[Decision::Skip],
        ..Script::default()
    };
    let dir = || (&one, vec![path("src/dir")]);
    let (_, seen) = run_script(dir(), (&other, path("src")), options, skip()).await;
    assert_eq!(seen.failed, ["src/dir"], "hosts: {seen:?}");
    let (_, seen) = run_script(dir(), (&LocalFs, src.clone()), options, skip()).await;
    assert_eq!(seen.failed, [report(&src.join("dir"))], "down: {seen:?}");
    let up = (&LocalFs, vec![src.join("dir")]);
    let (_, seen) = run_script(up, (&one, path("src")), options, skip()).await;
    assert_eq!(seen.failed, ["src/dir"], "up: {seen:?}");
    // Where the target refuses to make it, as another user's, the source does, since the move
    // would remove what is in it.
    let refusing = OtherDevice {
        refuse_dirs: true,
        ..OtherDevice::default()
    };
    let (_, seen) = run_script(dir(), (&refusing, src.clone()), options, skip()).await;
    assert_eq!(seen.failed, [report(&src.join("dir"))], "refused: {seen:?}");
    assert!(src.join("dir/empty").is_dir());
    assert_eq!(fs::read(src.join("dir/sub/b")).unwrap(), vec![7; 100_000]);
    assert_eq!(leftovers(&src), Vec::<PathBuf>::new());
    one.close().await.unwrap();
    other.close().await.unwrap();
}

#[tokio::test]
async fn a_move_where_neither_side_makes_a_directory_keeps_its_directories() {
    // As from a folder that only hands out files into one that only takes them: nothing shows
    // whether the target is the source.
    let root = tempfile::tempdir().unwrap();
    let src = sources(root.path());
    fs::create_dir(src.join("dir/empty")).unwrap();
    let Some((_mkdirless, mkdirless)) = testing::sftp_server_refusing(root.path(), "mkdir").await
    else {
        return;
    };
    let path = RemotePath::from;
    let options = CopyOptions {
        remove_sources: true,
        ..PLAIN
    };
    let refusing = OtherDevice {
        refuse_dirs: true,
        ..OtherDevice::default()
    };
    // Into itself, each file fails as it is copied.
    let script = Script {
        failures: &[Decision::Skip; 4],
        conflicts: &[all(Choice::Overwrite)],
        ..Script::default()
    };
    let neither = (&mkdirless, vec![path("src/dir")]);
    let (_, seen) = run_script(neither, (&refusing, src.clone()), options, script).await;
    assert_eq!(seen.failed.len(), 4, "neither: {seen:?}");
    assert!(
        seen.reasons
            .iter()
            .all(|reason| reason.starts_with("same file")),
        "{seen:?}"
    );
    assert!(src.join("dir/empty").is_dir());
    assert_eq!(fs::read(src.join("dir/sub/b")).unwrap(), vec![7; 100_000]);
    assert_eq!(leftovers(&src), Vec::<PathBuf>::new());
    // Into another directory, the files move all the same, and the directories stay.
    let dst = root.path().join("dst");
    fs::create_dir_all(dst.join("dir/sub")).unwrap();
    fs::create_dir(dst.join("dir/empty")).unwrap();
    let away = (&mkdirless, vec![path("src/dir")]);
    let (_, seen) = run(away, (&refusing, dst.clone()), options, &[], false).await;
    assert!(
        seen.failed.is_empty() && seen.placed.is_empty(),
        "away: {seen:?}"
    );
    assert_eq!(fs::read(dst.join("dir/sub/b")).unwrap(), vec![7; 100_000]);
    assert_eq!(fs::read_to_string(dst.join("dir/a")).unwrap(), "0123456789");
    assert_eq!(names(&src.join("dir")), ["empty", "sub"]);
    assert_eq!(names(&src.join("dir/sub")), Vec::<String>::new());
    mkdirless.close().await.unwrap();
}

#[tokio::test]
async fn a_move_with_a_host_merges_into_a_directory_there() {
    // The directory that the move makes in the target, to look for it in the source, shows
    // nowhere else and goes.
    let root = tempfile::tempdir().unwrap();
    let src = sources(root.path());
    let dst = root.path().join("dst");
    fs::create_dir_all(dst.join("dir/sub")).unwrap();
    let Some((_server, sftp)) = testing::sftp_server(root.path()).await else {
        return;
    };
    let options = CopyOptions {
        remove_sources: true,
        ..BOTH
    };
    let down = (&sftp, vec![RemotePath::from("src/dir")]);
    let (outcome, seen) = run(down, (&LocalFs, dst.clone()), options, &[], false).await;
    assert!(!outcome.aborted && seen.failed.is_empty(), "down: {seen:?}");
    assert_eq!(fs::read(dst.join("dir/sub/b")).unwrap(), vec![7; 100_000]);
    assert!(!src.join("dir").exists());
    fs::create_dir_all(src.join("dir/sub")).unwrap();
    let up = (&LocalFs, vec![dst.join("dir")]);
    let (outcome, seen) = run(up, (&sftp, RemotePath::from("src")), options, &[], false).await;
    assert!(!outcome.aborted && seen.failed.is_empty(), "up: {seen:?}");
    assert_eq!(fs::read(src.join("dir/sub/b")).unwrap(), vec![7; 100_000]);
    assert!(!dst.join("dir").exists());
    assert_eq!(leftovers(root.path()), Vec::<PathBuf>::new());
    sftp.close().await.unwrap();
}

#[tokio::test]
async fn a_move_with_a_host_that_moves_nothing_keeps_the_times_of_its_source() {
    // The directory made to look whether the target is the source goes in the target.
    let root = tempfile::tempdir().unwrap();
    let src = sources(root.path());
    let dst = root.path().join("dst");
    fs::create_dir(&dst).unwrap();
    let copy = (&LocalFs, vec![src.join("dir")]);
    let (_, seen) = run(copy, (&LocalFs, dst.clone()), BOTH, &[], false).await;
    assert!(seen.failed.is_empty(), "{seen:?}");
    let Some((_server, sftp)) = testing::sftp_server(root.path()).await else {
        return;
    };
    let options = CopyOptions {
        remove_sources: true,
        ..BOTH
    };
    let conflicts = [all(Choice::Skip)];
    let skip = || Script {
        conflicts: &conflicts,
        ..Script::default()
    };
    let down = (&sftp, vec![RemotePath::from("src/dir")]);
    let (_, seen) = run_script(down, (&LocalFs, dst.clone()), options, skip()).await;
    assert!(seen.failed.is_empty(), "down: {seen:?}");
    check_dir(&src.join("dir"));
    // The look of the move down changed the times there.
    set_modified(&dst.join("dir/sub"), at(4_000));
    set_modified(&dst.join("dir"), at(5_000));
    let up = (&LocalFs, vec![dst.join("dir")]);
    let (_, seen) = run_script(up, (&sftp, RemotePath::from("src")), options, skip()).await;
    assert!(seen.failed.is_empty(), "up: {seen:?}");
    check_dir(&dst.join("dir"));
    assert_eq!(leftovers(root.path()), Vec::<PathBuf>::new());
    sftp.close().await.unwrap();
}

#[tokio::test]
async fn a_file_replaced_without_its_attributes_keeps_the_permission_bits_there() {
    let root = tempfile::tempdir().unwrap();
    let (src, dst) = both_sides(root.path(), &[("a", "new", "old")]);
    let mode_of = |path: &Path, mode| fs::set_permissions(path, fs::Permissions::from_mode(mode));
    mode_of(&src.join("a"), 0o644).unwrap();
    let overwrite = [Conflict::once(Choice::Overwrite)];
    let script = || Script {
        conflicts: &overwrite,
        ..Script::default()
    };
    let options = CopyOptions {
        preserve: false,
        ..BOTH
    };
    mode_of(&dst.join("a"), 0o4600).unwrap();
    let from = (&LocalFs, vec![src.join("a")]);
    let (outcome, _) = run_script(from, (&LocalFs, dst.join("a")), options, script()).await;
    assert_eq!(outcome.done, 1);
    assert_eq!(fs::read_to_string(dst.join("a")).unwrap(), "new");
    assert_eq!(mode(&dst.join("a")), 0o600, "but setuid");
    // Between hosts, through a temporary name with atomic copies off too.
    let Some((_server, sftp)) = testing::sftp_server(root.path()).await else {
        return;
    };
    fs::write(dst.join("a"), "old").unwrap();
    mode_of(&dst.join("a"), 0o640).unwrap();
    let from = (&sftp, vec![RemotePath::from("src/a")]);
    let to = (&sftp, RemotePath::from("dst/a"));
    let (outcome, _) = run_script(from, to, PLAIN, script()).await;
    assert_eq!(outcome.done, 1);
    assert_eq!(fs::read_to_string(dst.join("a")).unwrap(), "new");
    assert_eq!(mode(&dst.join("a")), 0o640);
    sftp.close().await.unwrap();
}
