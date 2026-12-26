//! What jobs share: their reports, the decisions they wait for, and their outcome.

use std::time::Duration;

use noc_vfs::{Code, FileKind, Metadata, VfsError};
use tokio::sync::{mpsc, oneshot, watch};
use tokio_util::sync::CancellationToken;

/// How long a cancelled job may take to end: long enough to let go of what it was writing,
/// short of waiting for ever on a host that stopped answering.
const GRACE: Duration = Duration::from_secs(2);

/// Runs `work`, a job that stops once `cancel` is cancelled, to its end; or from then on for
/// [`GRACE`] more at most, `None` past it. The job is dropped then, which abandons what it
/// waited for: work on a host is cancel-safe, and the requests it sent go on without it.
pub async fn in_time<T>(cancel: &CancellationToken, work: impl Future<Output = T>) -> Option<T> {
    in_time_of(cancel, GRACE, work).await
}

async fn in_time_of<T>(
    cancel: &CancellationToken,
    grace: Duration,
    work: impl Future<Output = T>,
) -> Option<T> {
    let mut work = std::pin::pin!(work);
    tokio::select! {
        done = &mut work => return Some(done),
        () = cancel.cancelled() => {}
    }
    tokio::time::timeout(grace, work).await.ok()
}

/// What to do about an operation that failed.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Decision {
    /// Try it again.
    Retry,
    /// Leave it and go on.
    Skip,
    /// Stop the job.
    Abort,
}

/// The answer to a failure: what to do about this one, and about the failures after it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Resolution {
    pub this: Decision,
    pub rest: Later,
}

impl Resolution {
    /// `this` for this failure; the next one asks again.
    pub fn once(this: Decision) -> Self {
        Self {
            this,
            rest: Later::Ask,
        }
    }
}

/// What to do about the failures that come later.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Later {
    /// Ask about each.
    Ask,
    /// Leave every one, without asking.
    SkipAll,
    /// Leave each with the [`Code`] of this failure, without asking, and ask about the others.
    /// A failure without a code leaves no others so.
    SkipSame,
}

/// What a job was doing to a path when an operation on it failed.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Step {
    /// Reading what the entry is: its kind, size, and times.
    Inspect,
    /// Listing the directory.
    List,
    /// Reading the file, or where the link points.
    Read,
    /// Making the directory, the file, or the link.
    Create,
    /// Writing the data of the file.
    Write,
    /// Setting its permissions, ownership or times.
    SetAttributes,
    /// Renaming or moving it within its file system.
    Rename,
    /// Removing it.
    Remove,
}

/// What to do about a target that is there already: about this one, and about the targets that
/// are there that come after it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Conflict {
    pub this: Choice,
    pub rest: Rest,
}

impl Conflict {
    /// `this` for this target; the next one taken asks again.
    pub fn once(this: Choice) -> Self {
        Self {
            this,
            rest: Rest::Ask,
        }
    }
}

/// What to do about one target that is there already.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Choice {
    /// Replace it.
    Overwrite,
    /// Leave it, and do not copy the source.
    Skip,
    /// Copy the source to this path instead, whole, on the target's file system; if that is
    /// taken too, the job asks again.
    Rename(Vec<u8>),
    /// Stop the job.
    Abort,
}

/// What to do about the targets that are there that come later.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Rest {
    /// Ask about each.
    Ask,
    /// What [`Choice`] did to this one: replace each, leave each, or give each a free name, in
    /// the directory the renamed one went to. After [`Choice::Abort`] nothing comes.
    Same,
    /// Replace each that is older than its source; leave the others. One without a time stays.
    OverwriteOlder,
    /// Replace each that is smaller than its source; leave the others.
    OverwriteSmaller,
    /// Replace each that is larger than its source; leave the others.
    OverwriteLarger,
    /// Replace each whose size is not its source's; leave the others.
    OverwriteSizeDiffers,
}

/// How far a job is.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Progress<P> {
    /// What the job works on now.
    pub current: P,
    /// Where a copy puts it, under the name it takes; `None` for jobs that put nothing anywhere.
    pub target: Option<P>,
    /// Entries done or skipped so far.
    pub items_done: u64,
    /// Entries the job found to work on. Recursive attribute changes walk once, with zero totals.
    pub items_total: u64,
    /// The directories among the entries, done or skipped and in all; the others are files,
    /// symlinks among them, and so are those it could not look at. `None` while a move renames
    /// what it was given, whose kinds it learns only as it renames each.
    pub dirs: Option<Tally>,
    /// Entries skipped or kept because something in them was skipped. A skipped change can
    /// have set ownership before failing to set permissions.
    pub skipped: u64,
    /// The failures the job left so far, skipped as an answer said, asked or not; one that a
    /// retry put right is none. Not all leave an entry skipped: a copy whose source a move
    /// could not remove is done.
    pub errors: u64,
    /// Bytes of files done or skipped so far; zero for jobs that do not count them.
    pub bytes_done: u64,
    /// The sizes of the files the job found as it counted, each taking what the file holds once
    /// it is read, so that `bytes_done` comes to it and never goes past it.
    pub bytes_total: u64,
    /// Bytes actually read and written so far, retried ones included and skipped ones not: it
    /// only grows, so speeds follow it rather than `bytes_done`. Like `bytes_done`, it counts a
    /// byte written once it has arrived, which on a host is once the server has taken it.
    pub bytes_copied: u64,
    /// The bytes of the entry at hand done, of its size, which grows as the file does, as
    /// `bytes_total` does; a retry starts it over. `None` for an entry with no data to move, as
    /// a directory or a symlink, and for jobs that move none.
    pub file: Option<Tally>,
}

/// How many of something a job has done or skipped so far, of all.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Tally {
    pub done: u64,
    pub total: u64,
}

/// A report from a running job.
#[derive(Debug)]
pub enum Event<P> {
    /// The job counts what it has to do; `items` found so far, the `dirs` among them, and the
    /// `bytes` of the files among them; the entries it `skipped` and the `errors` it left so
    /// far, as [`Progress`] has them.
    Scanning {
        items: u64,
        dirs: u64,
        bytes: u64,
        skipped: u64,
        errors: u64,
    },
    Progress(Progress<P>),
    /// An operation on `path` failed at `step`; the job waits for an answer on `reply`.
    /// Dropping `reply` aborts the job.
    Failed {
        path: P,
        step: Step,
        error: VfsError,
        reply: oneshot::Sender<Resolution>,
    },
    /// The name of a copy is taken; the job waits for an answer on `reply`. Dropping `reply`
    /// aborts the job.
    Exists {
        source: P,
        target: P,
        /// What the source and the target are now, for their sizes and times.
        source_metadata: Metadata,
        target_metadata: Metadata,
        /// A name that is free in the target's directory, for [`Choice::Rename`] to offer.
        free: Vec<u8>,
        reply: oneshot::Sender<Conflict>,
    },
    /// A move has put `source`, one of those it was given, at `target`: where it went, under
    /// the name it took after a question about a taken name. One it copies comes once its
    /// source is removed, a directory after all it holds; none comes for one that stays, as the
    /// job skipped some of it or was aborted. Copies that keep their sources send none.
    Placed {
        source: P,
        target: P,
    },
}

/// How a job ended.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Outcome {
    /// Entries done.
    pub done: u64,
    /// Entries skipped or kept because something in them was skipped, including partial changes.
    pub skipped: u64,
    /// Stopped before the end, by [`Decision::Abort`] or cancellation.
    pub aborted: bool,
}

/// A job's line to whoever runs it: reports go out, decisions come back, cancellation stops
/// the job between operations and while it waits for a decision or for data, and a pause
/// holds it between operations.
#[derive(Debug)]
pub struct Reporter<P> {
    events: mpsc::UnboundedSender<Event<P>>,
    pub(crate) cancel: CancellationToken,
    /// While it holds `true`, the job waits between operations.
    pause: Option<watch::Receiver<bool>>,
    /// Debug builds only: how long the job waits before each operation.
    #[cfg(debug_assertions)]
    pace: Duration,
    skip_all: bool,
    /// The codes of the failures to leave without asking.
    skip_codes: Vec<Code>,
    /// The failures skipped so far.
    errors: u64,
}

impl<P> Reporter<P> {
    pub fn new(events: mpsc::UnboundedSender<Event<P>>, cancel: CancellationToken) -> Self {
        Self {
            events,
            cancel,
            pause: None,
            #[cfg(debug_assertions)]
            pace: Duration::ZERO,
            skip_all: false,
            skip_codes: Vec::new(),
            errors: 0,
        }
    }

    /// Holds the job between operations while `pause` holds `true`.
    #[must_use]
    pub fn paused_by(mut self, pause: watch::Receiver<bool>) -> Self {
        self.pause = Some(pause);
        self
    }

    /// Debug builds only: holds the job for `pace` before each operation, so that a job on a
    /// fast disk runs long enough to watch.
    #[cfg(debug_assertions)]
    #[must_use]
    pub fn paced_by(mut self, pace: Duration) -> Self {
        self.pace = pace;
        self
    }

    /// Whether the job should stop: it was cancelled, or no one listens any more. A paused job
    /// waits here first, until it goes on or stops: what it holds open stays so meanwhile.
    pub async fn cancelled(&self) -> bool {
        // Before the pause, so that a pause asked for meanwhile holds the next operation.
        #[cfg(debug_assertions)]
        if !self.pace.is_zero() {
            tokio::select! {
                () = tokio::time::sleep(self.pace) => {}
                () = self.cancel.cancelled() => {}
                () = self.events.closed() => {}
            }
        }
        if let Some(pause) = self.pause.as_ref().filter(|pause| *pause.borrow()) {
            let mut pause = pause.clone();
            tokio::select! {
                // Or the sender is gone, and nothing holds the job any more.
                _ = pause.wait_for(|paused| !paused) => {}
                () = self.cancel.cancelled() => {}
                () = self.events.closed() => {}
            }
        }
        self.cancel.is_cancelled() || self.events.is_closed()
    }

    pub(crate) fn report(&self, event: Event<P>) {
        let _ = self.events.send(event);
    }

    /// Waits for `work` unless the job is cancelled first, `None` then: data on its way over a
    /// slow link, or a host that stopped answering, would keep it waiting. What it waited for
    /// is abandoned, as work on a host is cancel-safe.
    pub(crate) async fn unless_cancelled<T>(&self, work: impl Future<Output = T>) -> Option<T> {
        tokio::select! {
            biased;
            () = self.cancel.cancelled() => None,
            done = work => Some(done),
        }
    }

    /// Sends the question `event` makes of a reply, and waits for the answer; `None` if the job
    /// is cancelled or the answer never comes.
    pub(crate) async fn question<T>(
        &self,
        event: impl FnOnce(oneshot::Sender<T>) -> Event<P>,
    ) -> Option<T> {
        let (reply, answer) = oneshot::channel();
        self.events.send(event(reply)).ok()?;
        tokio::select! {
            answer = answer => answer.ok(),
            () = self.cancel.cancelled() => None,
        }
    }

    /// Asks what to do about `error` on `path` at `step`, unless an earlier answer said to skip
    /// it: after [`Later::SkipAll`] every failure, after [`Later::SkipSame`] each with that
    /// code. Cancellation and a missing reply abort. A cancelled job still reports a partial
    /// ownership change. A failure skipped counts among the [`errors`](Self::errors).
    pub async fn ask(&mut self, path: P, step: Step, error: VfsError) -> Decision {
        let decision = self.decide(path, step, error).await;
        self.errors += u64::from(decision == Decision::Skip);
        decision
    }

    async fn decide(&mut self, path: P, step: Step, error: VfsError) -> Decision {
        let code = error.code();
        let skip = self.skip_all || code.is_some_and(|code| self.skip_codes.contains(&code));
        if skip && !(matches!(error, VfsError::OwnershipChanged(_)) && self.cancel.is_cancelled()) {
            return Decision::Skip;
        }
        let answer = self
            .question(|reply| Event::Failed {
                path,
                step,
                error,
                reply,
            })
            .await
            .unwrap_or(Resolution::once(Decision::Abort));
        match (answer.rest, code) {
            (Later::SkipAll, _) => self.skip_all = true,
            (Later::SkipSame, Some(code)) => self.skip_codes.push(code),
            (Later::Ask | Later::SkipSame, _) => {}
        }
        answer.this
    }

    /// The failures skipped so far, asked about or not.
    pub(crate) fn errors(&self) -> u64 {
        self.errors
    }
}

/// The bytes an entry adds to a job's total: those of a file, none for anything else.
pub(crate) fn file_size(metadata: &Metadata) -> u64 {
    match metadata.kind {
        FileKind::File | FileKind::Unknown => metadata.size.unwrap_or(0),
        _ => 0,
    }
}

#[cfg(test)]
mod tests {
    use std::assert_matches;
    use std::future::pending;

    use super::*;

    const SHORT: Duration = Duration::from_millis(50);

    async fn after<T>(time: Duration, value: T) -> T {
        tokio::time::sleep(time).await;
        value
    }

    #[tokio::test(start_paused = true)]
    async fn a_cancelled_job_has_a_while_to_end_and_no_more() {
        let cancel = CancellationToken::new();
        // Not cancelled, it runs to its end, however long after the while that takes.
        assert_eq!(
            in_time_of(&cancel, SHORT, after(SHORT * 3, 1)).await,
            Some(1)
        );
        cancel.cancel();
        // Cancelled, it ends within the while, or is let go.
        assert_eq!(
            in_time_of(&cancel, SHORT, after(SHORT / 5, 2)).await,
            Some(2)
        );
        let stuck = in_time_of(&cancel, SHORT, pending::<u8>());
        let ended = tokio::time::timeout(SHORT * 20, stuck).await;
        assert_eq!(ended, Ok(None), "let go");
    }

    #[tokio::test]
    async fn a_cancel_stops_a_wait() {
        let (events, _incoming) = mpsc::unbounded_channel::<Event<String>>();
        let cancel = CancellationToken::new();
        let reporter = Reporter::new(events, cancel.clone());
        assert_eq!(reporter.unless_cancelled(after(SHORT, 1)).await, Some(1));
        let stopping = async {
            tokio::time::sleep(SHORT).await;
            cancel.cancel();
        };
        let (waited, ()) = tokio::join!(reporter.unless_cancelled(pending::<u8>()), stopping);
        assert_eq!(waited, None);
        // Once cancelled, what is ready already counts for nothing either.
        assert_eq!(reporter.unless_cancelled(async { 3 }).await, None);
    }

    #[tokio::test]
    async fn a_paused_job_waits_until_it_goes_on_or_stops() {
        let (events, _incoming) = mpsc::unbounded_channel::<Event<String>>();
        let cancel = CancellationToken::new();
        let (pause, paused) = watch::channel(true);
        let reporter = Reporter::new(events, cancel.clone()).paused_by(paused);
        let held = tokio::time::timeout(SHORT, reporter.cancelled()).await;
        assert!(held.is_err(), "it waits while paused");
        let going_on = async {
            tokio::time::sleep(SHORT).await;
            pause.send_replace(false);
        };
        assert_eq!(tokio::join!(reporter.cancelled(), going_on), (false, ()));
        pause.send_replace(true);
        let stopping = async {
            tokio::time::sleep(SHORT).await;
            cancel.cancel();
        };
        assert_eq!(tokio::join!(reporter.cancelled(), stopping), (true, ()));
    }

    #[cfg(debug_assertions)]
    #[tokio::test(start_paused = true)]
    async fn a_paced_job_waits_at_each_step_unless_cancelled() {
        let (events, _incoming) = mpsc::unbounded_channel::<Event<String>>();
        let cancel = CancellationToken::new();
        let reporter = Reporter::new(events, cancel.clone()).paced_by(SHORT * 2);
        let held = tokio::time::timeout(SHORT, reporter.cancelled()).await;
        assert!(held.is_err(), "it waits its pace");
        assert!(!reporter.cancelled().await, "then goes on");
        let stopping = async {
            tokio::time::sleep(SHORT / 5).await;
            cancel.cancel();
        };
        let stopped = tokio::time::timeout(SHORT, async {
            tokio::join!(reporter.cancelled(), stopping).0
        });
        assert_eq!(stopped.await, Ok(true), "a cancel ends the wait");
    }

    #[tokio::test]
    async fn skip_all_keeps_a_partial_ownership_change_visible_on_cancel() {
        let (events, mut incoming) = mpsc::unbounded_channel();
        let cancel = CancellationToken::new();
        let mut reporter = Reporter::new(events, cancel.clone());
        reporter.skip_all = true;
        cancel.cancel();
        let cause = VfsError::Changed("entry".to_owned());
        let error = VfsError::OwnershipChanged(Box::new(cause));
        let decision = reporter.ask("entry", Step::SetAttributes, error).await;
        assert_eq!(decision, Decision::Abort);
        assert_matches!(incoming.try_recv(), Ok(Event::Failed { .. }));
    }

    #[tokio::test]
    async fn the_rest_of_the_failures_get_what_an_answer_said() {
        let (events, mut incoming) = mpsc::unbounded_channel::<Event<u8>>();
        let mut reporter = Reporter::new(events, CancellationToken::new());
        let denied = || VfsError::PermissionDenied("x".to_owned(), Some(Code::Os(13)));
        let full = || VfsError::Io(std::io::Error::from_raw_os_error(28));
        let uncoded = || VfsError::SameFile("x".to_owned());
        let answers = [
            Resolution {
                this: Decision::Skip,
                rest: Later::SkipSame,
            },
            Resolution::once(Decision::Retry),
            Resolution {
                this: Decision::Skip,
                rest: Later::SkipSame,
            },
            Resolution {
                this: Decision::Skip,
                rest: Later::SkipAll,
            },
        ];
        let listen = async {
            let mut asked = Vec::new();
            for answer in answers {
                let Some(Event::Failed { path, reply, .. }) = incoming.recv().await else {
                    panic!("expected a failure");
                };
                asked.push(path);
                reply.send(answer).unwrap();
            }
            asked
        };
        let job = async {
            let mut decisions = Vec::new();
            let failures = [
                (1, denied()),
                (2, denied()),
                (3, full()),
                (4, denied()),
                (5, uncoded()),
                (6, uncoded()),
                (7, full()),
            ];
            for (path, error) in failures {
                decisions.push(reporter.ask(path, Step::Read, error).await);
            }
            decisions
        };
        let (asked, decisions) = tokio::join!(listen, job);
        // The second denial is skipped unasked; a failure without a code skips no others.
        assert_eq!(asked, [1, 3, 5, 6]);
        let (retry, skip) = (Decision::Retry, Decision::Skip);
        assert_eq!(decisions, [skip, skip, retry, skip, skip, skip, skip]);
        assert_eq!(
            reporter.errors(),
            6,
            "each skipped, asked or not; the retry not"
        );
    }
}
