//! Watching the directories that the panels show, so that they read them again once they change
//! (ADR 0170). A local directory has a thread of its own, which watches it through inotify or
//! `FSEvents`, as `notify` has them, and on a network file system also looks at it every
//! [`POLL`]: changes made on the server or by other clients tell nothing here. A directory on a
//! host is looked at every [`POLL`] through its connection, as SFTP tells of no changes. The app
//! hears whether the changes of a local directory are seen, which they are not where the system
//! would not watch it, as past its limits, nor look at it.

use std::collections::HashMap;
use std::future::Future;
use std::io;
use std::os::unix::fs::MetadataExt as _;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self as sync_mpsc, RecvTimeoutError, TryRecvError};
use std::sync::{Arc, Weak};
use std::time::{Duration, SystemTime};

use noc_vfs::{Location, Metadata, Vfs as _, VfsError};
use notify::event::ModifyKind;
use notify::{Config, EventKind, EventKindMask, RecursiveMode, Watcher as _};
use tokio::sync::mpsc;
use tokio::task::AbortHandle;
use tokio::time::Instant;

use super::Done;
use super::host::{HostHandle, share};

/// How long a change waits before it is told, so that a burst of changes goes as one.
const SETTLE: Duration = Duration::from_millis(200);
/// How long a directory goes at least between two changes told, so that one that changes all
/// the time is not read all the time.
const GAP: Duration = Duration::from_secs(1);
/// How often a directory on a network file system or a host is looked at, as KDE's
/// `NFSPollInterval`.
const POLL: Duration = Duration::from_secs(5);
/// Whether a thread tries every [`POLL`] to watch a directory the system would not watch: on
/// Linux, whose limits count the inotify instances of every program of the user. The limit of
/// `notify` on macOS counts its watchers in this process alone, and `notify` logs an error at
/// each refusal: there a thread tries again only once another let go of its watcher.
const RETRY: bool = cfg!(target_os = "linux");

/// A directory to watch.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub(crate) enum Watched {
    /// A local directory, and whether it is on a network file system.
    Local { dir: PathBuf, network: bool },
    /// A directory on a host, looked at through its connection `connection`.
    Remote { location: Location, connection: u64 },
}

impl Watched {
    fn location(&self) -> Location {
        match self {
            Self::Local { dir, .. } => Location::Local(dir.clone()),
            Self::Remote { location, .. } => location.clone(),
        }
    }
}

/// The directories to watch, all of them, each on a host with the handle of its connection.
pub(crate) type Wanted = Vec<(Watched, Option<HostHandle>)>;

/// What the threads and tasks that watch tell.
#[derive(Debug)]
enum Note {
    /// The thread of a local directory came back from starting to watch it, which may hang on a
    /// file system that does not answer, and whether it sees its changes.
    Started(Watched, bool),
    /// The thread of a local directory sees its changes now, after it did not, or the other way.
    Watching(Watched, bool),
    /// Something changed in the directory.
    Changed(Watched),
    /// The thread of a local directory ended, and let go of its watcher.
    Released,
}

/// What watches a directory.
#[derive(Debug)]
enum Watch {
    /// The thread of a local directory, which ends once `stop` goes, and tries again to watch it
    /// on what `stop` sends.
    Thread {
        stop: sync_mpsc::Sender<()>,
        /// It came back from starting to watch.
        started: bool,
        /// The app still wants the directory watched.
        wanted: bool,
        /// It told that it sees the changes of its directory.
        seen: bool,
    },
    /// The task that looks at a directory on a host.
    Task(AbortHandle),
}

impl Watch {
    fn wanted(&self) -> bool {
        match self {
            Self::Thread { wanted, .. } => *wanted,
            Self::Task(_) => true,
        }
    }
}

/// What a look at a directory tells: its size and the time of its last modification, where
/// known, which an entry made, removed, or renamed in it changes; or that it is gone, or cannot
/// be read.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Seen {
    Is(Option<u64>, Option<SystemTime>),
    Gone,
    Denied,
}

/// A local directory's identity and what one `stat` saw.
type Look = (Option<(u64, u64)>, Option<Seen>);

/// Starts the task that watches the directories it is sent, all of them each time, and tells
/// `done` of their changes. Returns where to send them.
pub(super) fn watch_dirs(done: mpsc::UnboundedSender<Done>) -> mpsc::UnboundedSender<Wanted> {
    let (sender, wanted) = mpsc::unbounded_channel();
    tokio::spawn(coordinate(wanted, done, spawn_thread));
    sender
}

/// Watches the directories that come from `wanted`, a local one in the thread that `start`
/// starts, and tells `done` of their changes, [`SETTLE`] after the first and at most once a
/// [`GAP`]. A thread that has not come back from starting is not started again while it has
/// not, and ends once it does if its directory is no longer wanted: a file system that does not
/// answer holds one thread a directory, and the others go on.
async fn coordinate<S>(
    mut wanted: mpsc::UnboundedReceiver<Wanted>,
    done: mpsc::UnboundedSender<Done>,
    start: S,
) where
    S: Fn(Watched, mpsc::UnboundedSender<Note>, sync_mpsc::Receiver<()>) -> io::Result<()>,
{
    let (notes, mut inbox) = mpsc::unbounded_channel();
    let mut active: HashMap<Watched, Watch> = HashMap::new();
    let mut throttles: HashMap<Watched, Throttle> = HashMap::new();
    loop {
        let due = throttles.values().filter_map(|throttle| throttle.due).min();
        tokio::select! {
            dirs = wanted.recv() => {
                let Some(dirs) = dirs else {
                    break;
                };
                want(&mut active, dirs, &notes, &start);
                throttles.retain(|watched, _| active.get(watched).is_some_and(Watch::wanted));
            }
            Some(note) = inbox.recv() => match note {
                Note::Started(watched, seen) => {
                    started(&mut active, &watched);
                    if !take_seen(&mut active, &watched, seen, &done) {
                        return;
                    }
                }
                Note::Watching(watched, seen) => {
                    if !take_seen(&mut active, &watched, seen, &done) {
                        return;
                    }
                }
                Note::Changed(watched) => {
                    if active.get(&watched).is_some_and(Watch::wanted) {
                        throttles.entry(watched).or_default().changed(Instant::now());
                    }
                }
                // What it let go of, the system may give another.
                Note::Released => {
                    for watch in active.values() {
                        if let Watch::Thread { stop, seen: false, .. } = watch {
                            let _ = stop.send(());
                        }
                    }
                }
            },
            () = sleep_until(due) => {
                let now = Instant::now();
                for (watched, throttle) in &mut throttles {
                    if throttle.tell(now) && done.send(Done::Changed(watched.location())).is_err() {
                        return;
                    }
                }
            }
        }
    }
    for watch in active.into_values() {
        if let Watch::Task(task) = watch {
            task.abort();
        }
    }
}

async fn sleep_until(due: Option<Instant>) {
    match due {
        Some(due) => tokio::time::sleep_until(due).await,
        None => std::future::pending().await,
    }
}

/// Watches the directories of `dirs` not watched yet, and stops watching the others; a thread
/// that has not come back from starting stays until it does.
fn want<S>(
    active: &mut HashMap<Watched, Watch>,
    dirs: Wanted,
    notes: &mpsc::UnboundedSender<Note>,
    start: &S,
) where
    S: Fn(Watched, mpsc::UnboundedSender<Note>, sync_mpsc::Receiver<()>) -> io::Result<()>,
{
    active.retain(|watched, watch| {
        let still = dirs.iter().any(|(dir, _)| dir == watched);
        match watch {
            Watch::Thread {
                started, wanted, ..
            } => {
                *wanted = still;
                still || !*started
            }
            Watch::Task(task) => {
                if !still {
                    task.abort();
                }
                still
            }
        }
    });
    for (watched, host) in dirs {
        if active.contains_key(&watched) {
            continue;
        }
        let watch = match (&watched, host) {
            (Watched::Remote { location, .. }, Some(host)) => {
                let location = location.clone();
                let look = move || look_there(location.clone(), host.clone());
                let task = tokio::spawn(poll(watched.clone(), notes.clone(), POLL, look));
                Watch::Task(task.abort_handle())
            }
            // The app sends a directory on a host with the handle of its connection.
            (Watched::Remote { .. }, None) => continue,
            (Watched::Local { dir, .. }, _) => {
                let (stop, stopped) = sync_mpsc::channel();
                let started = match start(watched.clone(), notes.clone(), stopped) {
                    Ok(()) => false,
                    Err(error) => {
                        tracing::warn!(dir = %dir.display(), %error, "cannot watch a directory");
                        let _ = notes.send(Note::Watching(watched.clone(), false));
                        true
                    }
                };
                // Until it tells, as it may have been refused what another lets go of meanwhile.
                Watch::Thread {
                    stop,
                    started,
                    wanted: true,
                    seen: false,
                }
            }
        };
        active.insert(watched, watch);
    }
}

/// Takes the word of the thread of `watched` that it came back from starting.
fn started(active: &mut HashMap<Watched, Watch>, watched: &Watched) {
    let Some(Watch::Thread {
        started, wanted, ..
    }) = active.get_mut(watched)
    else {
        return;
    };
    if *wanted {
        *started = true;
    } else {
        active.remove(watched);
    }
}

/// Takes the word of the thread of `watched` whether it sees the changes of its directory, and
/// tells `done` while the directory is wanted; whether `done` still listens.
fn take_seen(
    active: &mut HashMap<Watched, Watch>,
    watched: &Watched,
    now: bool,
    done: &mpsc::UnboundedSender<Done>,
) -> bool {
    let (Some(Watch::Thread { seen, wanted, .. }), Watched::Local { dir, .. }) =
        (active.get_mut(watched), watched)
    else {
        return true;
    };
    *seen = now;
    let dir = dir.clone();
    !*wanted || done.send(Done::Watching { dir, seen: now }).is_ok()
}

/// When to tell of a directory that changed: [`SETTLE`] after its change, so that a burst goes as
/// one, and [`GAP`] after it was told of last, at the soonest. A change after that is told again.
#[derive(Debug, Default)]
struct Throttle {
    told: Option<Instant>,
    due: Option<Instant>,
}

impl Throttle {
    fn changed(&mut self, now: Instant) {
        let settled = now + SETTLE;
        let due = self.told.map_or(settled, |told| settled.max(told + GAP));
        self.due.get_or_insert(due);
    }

    /// Whether to tell of the changes now.
    fn tell(&mut self, now: Instant) -> bool {
        let due = self.due.take_if(|due| *due <= now).is_some();
        if due {
            self.told = Some(now);
        }
        due
    }
}

/// Starts the thread that watches the local directory of `watched` until `stop` goes.
fn spawn_thread(
    watched: Watched,
    notes: mpsc::UnboundedSender<Note>,
    stop: sync_mpsc::Receiver<()>,
) -> io::Result<()> {
    std::thread::Builder::new()
        .name("noc-watch".to_owned())
        .spawn(move || watch_here(&watched, &notes, &stop, POLL, start_watcher, look_here))
        .map(drop)
}

/// Watches the local directory of `watched` through what `start` starts, until `stop` goes.
/// Starting may hang on a file system that does not answer: `notes` hears when it is over, and
/// whether it sees its changes, and again each time that changes, and once it ended. Every
/// `every`, or as `stop` sends, it looks whether the directory at its path is still the one
/// watched, as inotify watches what it found there, which a directory removed and made again, or
/// renamed, or a volume unmounted leaves behind, and starts again if not; and on a network file
/// system whether it is as it was. One the system would not watch, as past its limits, it tries
/// again as `stop` sends, and with [`RETRY`] at each look.
fn watch_here<W>(
    watched: &Watched,
    notes: &mpsc::UnboundedSender<Note>,
    stop: &sync_mpsc::Receiver<()>,
    every: Duration,
    start: impl Fn(&Path, Events) -> notify::Result<W>,
    mut inspect: impl FnMut(&Path) -> Look,
) {
    let Watched::Local { dir, network } = watched else {
        return;
    };
    let mut notifier = None;
    // The watcher it drops first lets go of what it took of the system for the next. A gone
    // directory is watched in a way: the looks see it come back.
    let mut rewatch = |watching: bool| {
        drop(notifier.take());
        let lost = Arc::default();
        let now = match start(dir, Events::new(watched, notes, &lost)) {
            Ok(started) => {
                notifier = Some(started);
                true
            }
            Err(error) if matches!(error.kind, notify::ErrorKind::PathNotFound) => {
                tracing::debug!(dir = %dir.display(), %error, "cannot watch a directory");
                true
            }
            Err(error) => {
                if watching {
                    tracing::warn!(dir = %dir.display(), %error, "cannot watch a directory");
                } else {
                    tracing::debug!(dir = %dir.display(), %error, "cannot watch a directory");
                }
                false
            }
        };
        (now, lost)
    };
    let (mut watching, mut lost) = rewatch(true);
    let mut seen = watching || *network;
    if notes.send(Note::Started(watched.clone(), seen)).is_err() {
        return;
    }
    // shortcut: a change between the panel's listing and these first looks goes unseen until
    // the next; upgrade by taking them with the listing if users hit it.
    let (mut was, first) = inspect(dir);
    let mut before = if *network { first } else { None };
    let mut nudged = false;
    loop {
        // A nudge taken after the last try is not waited for.
        if !nudged {
            match stop.recv_timeout(every) {
                Ok(()) => nudged = true,
                Err(RecvTimeoutError::Timeout) => {}
                Err(RecvTimeoutError::Disconnected) => break,
            }
        }
        let Some(more) = nudges(stop) else {
            break;
        };
        nudged |= more;
        // A removal during the look may be newer than its result. Leave it for the next look.
        let removed = lost.load(Ordering::Relaxed);
        let (is, look) = inspect(dir);
        // A replacement may have the same inode. Keep the loss until a look can tell.
        let mut changed = look.is_some() && (removed || is != was);
        if changed {
            was = is;
        }
        if changed || !watching && (nudged || RETRY) {
            // Inotify can still deliver events after its watcher is dropped.
            drop(lost);
            let (now, next) = rewatch(watching);
            lost = next;
            // What changed while it was not watched shows once it is.
            changed |= now && !watching;
            watching = now;
        }
        if *network && let Some(look) = look {
            changed |= moved_on(&mut before, look);
        }
        // Starting again may hang, while the directory goes out of the panels.
        let Some(more) = nudges(stop) else {
            break;
        };
        nudged = more;
        if (watching || *network) != seen {
            seen = !seen;
            if notes.send(Note::Watching(watched.clone(), seen)).is_err() {
                return;
            }
        }
        if changed && notes.send(Note::Changed(watched.clone())).is_err() {
            return;
        }
    }
    drop(lost);
    drop(notifier);
    let _ = notes.send(Note::Released);
}

/// Takes the nudges that `stop` holds, which go as one: whether there was any; `None` once
/// `stop` went, whatever it held.
fn nudges(stop: &sync_mpsc::Receiver<()>) -> Option<bool> {
    let mut nudged = false;
    loop {
        match stop.try_recv() {
            Ok(()) => nudged = true,
            Err(TryRecvError::Empty) => return Some(nudged),
            Err(TryRecvError::Disconnected) => return None,
        }
    }
}

/// A separate flag for each watcher keeps late events from marking its replacement lost.
struct Events {
    watched: Watched,
    notes: mpsc::UnboundedSender<Note>,
    lost: Weak<AtomicBool>,
}

impl Events {
    fn new(watched: &Watched, notes: &mpsc::UnboundedSender<Note>, lost: &Arc<AtomicBool>) -> Self {
        Self {
            watched: watched.clone(),
            notes: notes.clone(),
            lost: Arc::downgrade(lost),
        }
    }

    fn report(&self, event: &notify::Event) {
        let Some(lost) = self.lost.upgrade() else {
            return;
        };
        if matches!(
            event.kind,
            EventKind::Remove(_) | EventKind::Modify(ModifyKind::Name(_))
        ) && let Watched::Local { dir, .. } = &self.watched
            && event.paths.contains(dir)
        {
            lost.store(true, Ordering::Relaxed);
        }
        // FSEvents can already be reporting changes inside a replacement at this path.
        let _ = self.notes.send(Note::Changed(self.watched.clone()));
    }
}

/// A watcher of `dir` alone, not of its subdirectories.
fn start_watcher(dir: &Path, events: Events) -> notify::Result<notify::RecommendedWatcher> {
    let handler = move |event: notify::Result<notify::Event>| match event {
        Ok(event) => events.report(&event),
        Err(error) => tracing::debug!(%error, "cannot watch a directory"),
    };
    // Without access: reading changes nothing, and on Linux every listing opens the directory.
    let config = Config::default().with_event_kinds(EventKindMask::CORE);
    notify::RecommendedWatcher::new(handler, config).and_then(|mut notifier| {
        notifier
            .watch(dir, RecursiveMode::NonRecursive)
            .map(|()| notifier)
    })
}

/// Looks at the directory of `watched` every `every`, as `look` does, and tells `notes` when it
/// is not as it was. Each look waits for the one before, so a host that does not answer holds
/// one.
async fn poll<L, F>(
    watched: Watched,
    notes: mpsc::UnboundedSender<Note>,
    every: Duration,
    mut look: L,
) where
    L: FnMut() -> F,
    F: Future<Output = Option<Seen>>,
{
    let mut last = look().await;
    while !notes.is_closed() {
        tokio::time::sleep(every).await;
        if let Some(now) = look().await
            && moved_on(&mut last, now)
            && notes.send(Note::Changed(watched.clone())).is_err()
        {
            return;
        }
    }
}

/// Takes `now` as the last look; whether it differs from the one before, if there was one.
fn moved_on(last: &mut Option<Seen>, now: Seen) -> bool {
    last.replace(now).is_some_and(|was| was != now)
}

/// How the local directory `dir` is, from one `stat`: which one it is, by its device and inode,
/// which tell one directory from another at the same path; and what a look tells, `None` where
/// that cannot be told.
fn look_here(dir: &Path) -> Look {
    match std::fs::metadata(dir) {
        Ok(metadata) => {
            let seen = Seen::Is(Some(metadata.len()), metadata.modified().ok());
            (Some((metadata.dev(), metadata.ino())), Some(seen))
        }
        Err(error) => match error.kind() {
            io::ErrorKind::NotFound | io::ErrorKind::NotADirectory => (None, Some(Seen::Gone)),
            io::ErrorKind::PermissionDenied => (None, Some(Seen::Denied)),
            _ => (None, None),
        },
    }
}

/// How the directory at `location` is, through the connection of `host`; `None` where that
/// cannot be told, as without a session.
async fn look_there(location: Location, host: HostHandle) -> Option<Seen> {
    let Location::Remote { path, .. } = location else {
        return None;
    };
    let fs = share(Some(host)).await??;
    seen(fs.metadata(&path).await)
}

fn seen(metadata: Result<Metadata, VfsError>) -> Option<Seen> {
    match metadata {
        Ok(metadata) => Some(Seen::Is(metadata.size, metadata.modified)),
        Err(VfsError::NotFound(..)) => Some(Seen::Gone),
        Err(VfsError::PermissionDenied(..)) => Some(Seen::Denied),
        Err(_) => None,
    }
}

#[cfg(test)]
mod tests {
    use std::cell::OnceCell;
    use std::sync::Mutex;
    use std::sync::atomic::AtomicUsize;

    use noc_vfs::RemotePath;
    use notify::event::{CreateKind, RemoveKind};

    use super::super::tests::{local_sftp, sharing};
    use super::*;

    #[test]
    fn a_burst_of_changes_is_told_once_and_the_next_after_a_gap() {
        let start = Instant::now();
        let mut throttle = Throttle::default();
        throttle.changed(start);
        throttle.changed(start + Duration::from_millis(150));
        assert!(!throttle.tell(start + Duration::from_millis(199)));
        assert!(
            throttle.tell(start + SETTLE),
            "once settled after the first"
        );
        assert!(!throttle.tell(start + SETTLE), "told once");

        // A change right after waits for the gap.
        throttle.changed(start + SETTLE);
        assert!(!throttle.tell(start + SETTLE * 2));
        assert!(throttle.tell(start + SETTLE + GAP));

        // A change long after waits only to settle.
        let later = start + GAP * 10;
        throttle.changed(later);
        assert!(throttle.tell(later + SETTLE));
    }

    #[test]
    fn a_look_differs_only_from_one_before() {
        let mut last = None;
        let at = Some(SystemTime::UNIX_EPOCH);
        assert!(!moved_on(&mut last, Seen::Is(Some(1), at)), "the first");
        assert!(!moved_on(&mut last, Seen::Is(Some(1), at)));
        assert!(moved_on(&mut last, Seen::Is(Some(2), at)));
        assert!(moved_on(&mut last, Seen::Gone));
        assert!(!moved_on(&mut last, Seen::Gone), "gone once");
        assert!(moved_on(&mut last, Seen::Is(Some(2), at)), "back");
    }

    /// The threads a test started, by what they watch, with where they tell and what stops them.
    type Threads = Arc<
        Mutex<
            Vec<(
                Watched,
                mpsc::UnboundedSender<Note>,
                sync_mpsc::Receiver<()>,
            )>,
        >,
    >;

    fn local(dir: &str) -> Watched {
        Watched::Local {
            dir: PathBuf::from(dir),
            network: false,
        }
    }

    fn wanted(dirs: &[&Watched]) -> Wanted {
        dirs.iter()
            .map(|&watched| (watched.clone(), None))
            .collect()
    }

    /// Lets the coordinator take what was sent.
    async fn settle() {
        tokio::time::sleep(Duration::from_millis(1)).await;
    }

    #[tokio::test(start_paused = true)]
    async fn a_directory_that_hangs_holds_up_no_other_and_is_not_tried_again() {
        let threads = Threads::default();
        let record = Arc::clone(&threads);
        let (dirs, wanted_by) = mpsc::unbounded_channel();
        let (done, mut told) = mpsc::unbounded_channel();
        tokio::spawn(coordinate(wanted_by, done, move |watched, notes, stop| {
            record.lock().unwrap().push((watched, notes, stop));
            Ok(())
        }));
        let (fine, hangs) = (local("/fine"), local("/hangs"));
        dirs.send(wanted(&[&fine, &hangs])).unwrap();
        settle().await;
        let notes = {
            let threads = threads.lock().unwrap();
            assert_eq!(threads.len(), 2);
            threads[0].1.clone()
        };

        // `/hangs` never comes back from starting; `/fine` is told of all the same.
        notes.send(Note::Started(fine.clone(), true)).unwrap();
        let Some(Done::Watching { dir, seen: true }) = told.recv().await else {
            panic!("expected it seen");
        };
        assert_eq!(dir, PathBuf::from("/fine"));
        let start = Instant::now();
        notes.send(Note::Changed(fine.clone())).unwrap();
        notes.send(Note::Changed(fine.clone())).unwrap();
        let Some(Done::Changed(dir)) = told.recv().await else {
            panic!("expected a change");
        };
        assert_eq!(dir, Location::Local(PathBuf::from("/fine")));
        assert_eq!(start.elapsed(), SETTLE);
        notes.send(Note::Changed(fine.clone())).unwrap();
        told.recv().await.unwrap();
        assert_eq!(start.elapsed(), SETTLE + GAP, "no sooner than a gap after");

        // Not wanted and wanted again, it is not started again while it hangs.
        dirs.send(wanted(&[&fine])).unwrap();
        dirs.send(wanted(&[&fine, &hangs])).unwrap();
        settle().await;
        assert_eq!(threads.lock().unwrap().len(), 2);

        // Once it comes back no longer wanted, it ends, and may start again.
        dirs.send(wanted(&[&fine])).unwrap();
        settle().await;
        notes.send(Note::Started(hangs.clone(), true)).unwrap();
        settle().await;
        assert_eq!(
            threads.lock().unwrap()[1].2.try_recv(),
            Err(sync_mpsc::TryRecvError::Disconnected)
        );
        dirs.send(wanted(&[&fine, &hangs])).unwrap();
        settle().await;
        assert_eq!(threads.lock().unwrap().len(), 3);

        // A directory no longer wanted is not told of.
        dirs.send(wanted(&[&hangs])).unwrap();
        notes.send(Note::Changed(fine)).unwrap();
        let quiet = tokio::time::timeout(GAP * 5, told.recv()).await;
        assert!(quiet.is_err(), "{quiet:?}");
    }

    #[tokio::test(start_paused = true)]
    async fn whether_a_directory_is_seen_is_told_while_it_is_wanted() {
        let threads = Threads::default();
        let record = Arc::clone(&threads);
        let (fine, full) = (local("/fine"), local("/full"));
        let no_thread = full.clone();
        let (dirs, wanted_by) = mpsc::unbounded_channel();
        let (done, mut told) = mpsc::unbounded_channel();
        tokio::spawn(coordinate(wanted_by, done, move |watched, notes, stop| {
            if watched == no_thread {
                return Err(io::Error::other("no more threads"));
            }
            record.lock().unwrap().push((watched, notes, stop));
            Ok(())
        }));
        let mut next = async || match told.recv().await {
            Some(Done::Watching { dir, seen }) => (dir, seen),
            other => panic!("expected whether it is seen, got {other:?}"),
        };

        dirs.send(wanted(&[&fine, &full])).unwrap();
        assert_eq!(next().await, (PathBuf::from("/full"), false), "no thread");
        let notes = threads.lock().unwrap()[0].1.clone();
        let nudged = || threads.lock().unwrap()[0].2.try_recv();
        // One that has not told yet may have been refused what another let go of meanwhile.
        notes.send(Note::Released).unwrap();
        settle().await;
        assert_eq!(nudged(), Ok(()));
        notes.send(Note::Started(fine.clone(), false)).unwrap();
        assert_eq!(next().await, (PathBuf::from("/fine"), false));

        // Another thread let go of its watcher: the one that sees nothing tries again.
        notes.send(Note::Released).unwrap();
        settle().await;
        assert_eq!(nudged(), Ok(()));
        notes.send(Note::Watching(fine.clone(), true)).unwrap();
        assert_eq!(next().await, (PathBuf::from("/fine"), true));
        notes.send(Note::Released).unwrap();
        settle().await;
        assert_eq!(nudged(), Err(sync_mpsc::TryRecvError::Empty), "it sees");

        dirs.send(wanted(&[&full])).unwrap();
        settle().await;
        notes.send(Note::Watching(fine, false)).unwrap();
        let quiet = tokio::time::timeout(GAP, told.recv()).await;
        assert!(quiet.is_err(), "{quiet:?}");
    }

    #[tokio::test(start_paused = true)]
    async fn a_look_that_differs_is_a_change_and_one_that_cannot_tell_is_none() {
        let looks = [
            Some(Seen::Is(Some(1), None)),
            None,
            Some(Seen::Is(Some(1), None)),
            Some(Seen::Is(Some(2), None)),
            Some(Seen::Gone),
            Some(Seen::Gone),
        ];
        let mut looks = looks.into_iter();
        let (notes, mut inbox) = mpsc::unbounded_channel();
        let watched = local("/srv");
        let start = Instant::now();
        let look = move || std::future::ready(looks.next().flatten());
        tokio::spawn(poll(watched.clone(), notes, POLL, look));
        for after in [3, 4] {
            let Some(Note::Changed(changed)) = inbox.recv().await else {
                panic!("expected a change");
            };
            assert_eq!((changed, start.elapsed()), (watched.clone(), POLL * after));
        }
        let quiet = tokio::time::timeout(POLL * 5, inbox.recv()).await;
        assert!(quiet.is_err(), "{quiet:?}");
    }

    #[tokio::test]
    async fn a_new_file_is_a_change_and_reading_is_none() {
        let tmp = tempfile::tempdir().unwrap();
        let dir = tmp.path();
        let watched = local(&dir.to_string_lossy());
        let (notes, mut inbox) = mpsc::unbounded_channel();
        let lost = Arc::default();
        let _notifier = start_watcher(dir, Events::new(&watched, &notes, &lost)).unwrap();
        let within = |seconds| Duration::from_secs(seconds);

        std::fs::write(dir.join("new"), b"new").unwrap();
        let note = tokio::time::timeout(within(10), inbox.recv())
            .await
            .unwrap();
        assert!(matches!(note, Some(Note::Changed(ref changed)) if *changed == watched));
        while tokio::time::timeout(within(1), inbox.recv()).await.is_ok() {}

        std::fs::read_dir(dir).unwrap().for_each(drop);
        std::fs::read(dir.join("new")).unwrap();
        let quiet = tokio::time::timeout(within(1), inbox.recv()).await;
        assert!(quiet.is_err(), "{quiet:?}");
    }

    #[tokio::test]
    async fn a_directory_on_a_host_is_looked_at_through_its_connection() {
        let tmp = tempfile::tempdir().unwrap();
        let root = std::fs::canonicalize(tmp.path()).unwrap();
        let dir = root.join("dir");
        std::fs::create_dir(&dir).unwrap();
        let Some((_server, fs)) = local_sftp(&root).await else {
            return;
        };
        let host = sharing(fs);
        let location = Location::Remote {
            host: "web".to_owned(),
            path: RemotePath::from(dir.to_str().unwrap()),
        };
        let look = || look_there(location.clone(), host.clone());

        let at = SystemTime::UNIX_EPOCH + Duration::from_secs(1_000_000);
        std::fs::File::open(&dir).unwrap().set_modified(at).unwrap();
        assert!(matches!(look().await, Some(Seen::Is(Some(_), Some(time))) if time == at));
        std::fs::remove_dir(&dir).unwrap();
        assert_eq!(look().await, Some(Seen::Gone));

        // Without a connection, it cannot tell.
        let (gone, requests) = HostHandle::channel();
        drop(requests);
        assert_eq!(look_there(location, gone).await, None);
    }

    /// The next note within a few seconds, if any.
    fn next_note(inbox: &mut mpsc::UnboundedReceiver<Note>) -> Option<Note> {
        let deadline = std::time::Instant::now() + Duration::from_secs(5);
        while std::time::Instant::now() < deadline {
            if let Ok(note) = inbox.try_recv() {
                return Some(note);
            }
            std::thread::sleep(Duration::from_millis(5));
        }
        None
    }

    /// Watches `watched` in a thread of its own, looking every 20 ms, past its first looks; what
    /// stops it, and the thread.
    fn watching(
        watched: &Watched,
        notes: mpsc::UnboundedSender<Note>,
        inbox: &mut mpsc::UnboundedReceiver<Note>,
    ) -> (sync_mpsc::Sender<()>, std::thread::JoinHandle<()>) {
        let (stop, stopped) = sync_mpsc::channel();
        let every = Duration::from_millis(20);
        let watching = watched.clone();
        let thread = std::thread::spawn(move || {
            watch_here(&watching, &notes, &stopped, every, start_watcher, look_here);
        });
        assert!(matches!(next_note(inbox), Some(Note::Started(_, true))));
        std::thread::sleep(every * 10);
        (stop, thread)
    }

    /// Takes the notes that come within `time`; whether there were any.
    fn drain(inbox: &mut mpsc::UnboundedReceiver<Note>, time: Duration) -> bool {
        std::thread::sleep(time);
        let mut any = false;
        while inbox.try_recv().is_ok() {
            any = true;
        }
        any
    }

    #[test]
    fn a_directory_made_again_at_its_path_is_watched_again() {
        let tmp = tempfile::tempdir().unwrap();
        let dir = tmp.path().join("dist");
        std::fs::create_dir(&dir).unwrap();
        let watched = local(&dir.to_string_lossy());
        let (notes, mut inbox) = mpsc::unbounded_channel();
        let (stop, thread) = watching(&watched, notes, &mut inbox);

        // inotify watched the one removed; the thread watches the new one once it sees it.
        std::fs::remove_dir(&dir).unwrap();
        std::fs::create_dir(&dir).unwrap();
        assert!(drain(&mut inbox, Duration::from_millis(500)), "the change");
        std::fs::write(dir.join("new"), b"new").unwrap();
        assert!(
            matches!(next_note(&mut inbox), Some(Note::Changed(ref changed)) if *changed == watched)
        );

        drop(stop);
        thread.join().unwrap();
    }

    #[test]
    fn a_directory_the_system_would_not_watch_is_tried_again_once_nudged() {
        let tmp = tempfile::tempdir().unwrap();
        let dir = tmp.path().join("dist");
        std::fs::create_dir(&dir).unwrap();
        let watched = local(&dir.to_string_lossy());
        let tries = AtomicUsize::new(0);
        // The system takes the third watcher alone.
        let start = move |_: &Path, _: Events| match tries.fetch_add(1, Ordering::Relaxed) {
            2 => Ok(()),
            _ => Err(notify::Error::new(notify::ErrorKind::MaxFilesWatch)),
        };
        let (notes, mut inbox) = mpsc::unbounded_channel();
        let (nudge, nudged) = sync_mpsc::channel();
        let watching = watched.clone();
        // No looks of its own: it tries on nudges alone.
        let every = Duration::from_secs(3600);
        let thread = std::thread::spawn(move || {
            watch_here(&watching, &notes, &nudged, every, start, look_here);
        });
        assert!(matches!(
            next_note(&mut inbox),
            Some(Note::Started(_, false))
        ));
        nudge.send(()).unwrap();
        assert!(
            !drain(&mut inbox, Duration::from_millis(200)),
            "refused again"
        );
        nudge.send(()).unwrap();
        assert!(matches!(
            next_note(&mut inbox),
            Some(Note::Watching(_, true))
        ));
        assert!(
            matches!(next_note(&mut inbox), Some(Note::Changed(_))),
            "read again"
        );

        // Another directory at its path, which the system refuses.
        std::fs::rename(&dir, tmp.path().join("old")).unwrap();
        std::fs::create_dir(&dir).unwrap();
        nudge.send(()).unwrap();
        assert!(matches!(
            next_note(&mut inbox),
            Some(Note::Watching(_, false))
        ));
        assert!(matches!(next_note(&mut inbox), Some(Note::Changed(_))));

        drop(nudge);
        assert!(matches!(next_note(&mut inbox), Some(Note::Released)));
        thread.join().unwrap();
    }

    #[test]
    fn a_directory_not_there_is_seen_as_it_comes() {
        let tmp = tempfile::tempdir().unwrap();
        let dir = tmp.path().join("dist");
        let watched = local(&dir.to_string_lossy());
        let (notes, mut inbox) = mpsc::unbounded_channel();
        let (stop, thread) = watching(&watched, notes, &mut inbox);

        std::fs::create_dir(&dir).unwrap();
        assert!(
            matches!(next_note(&mut inbox), Some(Note::Changed(ref changed)) if *changed == watched)
        );
        drain(&mut inbox, Duration::from_millis(200));
        std::fs::write(dir.join("new"), b"new").unwrap();
        assert!(
            matches!(next_note(&mut inbox), Some(Note::Changed(ref changed)) if *changed == watched)
        );

        drop(stop);
        thread.join().unwrap();
    }

    const HERE: Look = (Some((1, 2)), Some(Seen::Is(Some(1), None)));
    const GONE: Look = (None, Some(Seen::Gone));
    const REMOVED: EventKind = EventKind::Remove(RemoveKind::Folder);

    /// Run one look per step. Events come from the original watcher, even after its replacement.
    fn changes(watched: &Watched, steps: &[(Look, Option<EventKind>)]) -> usize {
        let first = OnceCell::new();
        let start = |_: &Path, events: Events| {
            first.get_or_init(|| events);
            Ok(())
        };
        let (notes, mut inbox) = mpsc::unbounded_channel();
        let (stop, stopped) = sync_mpsc::channel();
        let mut stop = Some(stop);
        let mut steps = steps.iter();
        let inspect = |dir: &Path| {
            let Some(&(look, event)) = steps.next() else {
                stop.take();
                return (None, None);
            };
            if let Some(kind) = event {
                let event = notify::Event::new(kind).add_path(dir.to_owned());
                first.get().unwrap().report(&event);
            }
            look
        };
        watch_here(watched, &notes, &stopped, Duration::ZERO, start, inspect);
        let mut changes = 0;
        while let Ok(note) = inbox.try_recv() {
            if let Note::Changed(dir) = note {
                assert_eq!(&dir, watched);
                changes += 1;
            }
        }
        changes
    }

    #[test]
    fn a_directory_on_a_network_file_system_is_looked_at_and_gone_is_told_once() {
        let tmp = tempfile::tempdir().unwrap();
        let dir = tmp.path().join("share");
        std::fs::create_dir(&dir).unwrap();
        let watched = Watched::Local {
            dir: dir.clone(),
            network: true,
        };
        let here = look_here(&dir);
        assert!(matches!(here, (Some(_), Some(Seen::Is(Some(_), Some(_))))));
        std::fs::remove_dir(&dir).unwrap();
        let gone = look_here(&dir);
        assert_eq!(gone, GONE);
        let looks = [(here, None), (gone, None), (gone, None)];
        assert_eq!(changes(&watched, &looks), 1);
    }

    #[test]
    fn a_change_of_size_or_time_alone_is_seen_on_a_network_file_system() {
        let share = Watched::Local {
            dir: PathBuf::from("/share"),
            network: true,
        };
        let larger = (HERE.0, Some(Seen::Is(Some(2), None)));
        let later = (
            HERE.0,
            Some(Seen::Is(Some(2), Some(SystemTime::UNIX_EPOCH))),
        );
        let steps = [HERE, larger, larger, later, later].map(|look| (look, None));
        assert_eq!(changes(&share, &steps), 2);
        assert_eq!(changes(&local("/share"), &steps), 0);
    }

    #[test]
    fn a_late_removal_from_the_old_watcher_is_ignored() {
        let watched = local("/dist");
        let steps = [
            (HERE, None),
            (GONE, None),
            (HERE, None),
            (HERE, Some(REMOVED)),
            (HERE, None),
        ];
        assert_eq!(changes(&watched, &steps), 2);
    }

    #[test]
    fn a_look_must_still_report_a_removal_after_the_watcher_did() {
        let watched = local("/dist");
        // The panel may have listed a replacement that disappeared before the next look.
        for look in [HERE, GONE] {
            let steps = [(HERE, None), (look, Some(REMOVED)), (GONE, None)];
            assert_eq!(changes(&watched, &steps), 2);
        }
    }

    #[test]
    fn a_replacement_with_the_same_inode_is_seen_even_after_an_inconclusive_look() {
        let watched = local("/dist");
        let steps = [
            (HERE, Some(REMOVED)),
            ((None, None), None),
            (HERE, Some(EventKind::Create(CreateKind::Folder))),
            (HERE, None),
        ];
        assert_eq!(
            changes(&watched, &steps),
            3,
            "removal, creation and rewatch"
        );
    }
}
