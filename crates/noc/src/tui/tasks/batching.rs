//! Batching the reports of a job before they reach the app.

use std::time::{Duration, Instant};

use noc_ops::{Event, Progress};
use noc_vfs::{Location, VfsError};
use tokio::sync::{mpsc, oneshot, watch};

use crate::tui::describe;
use crate::tui::progress::{Counts, Found, Setbacks};

use super::{Done, JobEvent, TakenName, TreeProgress, TreeStage};

/// The least time between two batches of a job's reports of how far it is: a copy reports
/// every chunk it moves, thousands a second, and the UI takes a batch as it would take one
/// report. Shorter than the frames drawn for results of background work (`RESULTS_FRAME`), so
/// that a batch never waits for a frame.
pub(super) const BATCH: Duration = Duration::from_millis(20);

/// A job's reports of how far it is that wait to go to the UI together: of its counting, the
/// last, with the time of the first, and of its progress, each with the time the job made it.
pub(super) struct Waiting<P> {
    /// When the first report of counting that waits was made, and what was found, as the last
    /// said. Reports of progress that came before it went before it waited, so it goes before
    /// those that wait with it.
    found: Option<(Instant, Found)>,
    reports: Vec<(Instant, Counts)>,
    /// The entry at hand in the last of them, and where a copy puts it.
    current: Option<(P, Option<P>)>,
    /// When the last batch went.
    sent: Option<Instant>,
}

/// What goes to the UI at once of what a job reported: what it found as it counts, with the
/// time of the first report of it, then its reports of progress, the last at its entry.
pub(super) type Batch<P> = (
    Option<(Instant, Found)>,
    Option<((P, Option<P>), Vec<(Instant, Counts)>)>,
);

impl<P> Waiting<P> {
    pub(super) fn new() -> Self {
        Self {
            found: None,
            reports: Vec::new(),
            current: None,
            sent: None,
        }
    }

    /// Takes a report made at `at`, at `current` and where a copy puts it, with `counts`, and
    /// tells whether the batch goes now: the first after none went for [`BATCH`] goes at once.
    pub(super) fn take(&mut self, at: Instant, current: (P, Option<P>), counts: Counts) -> bool {
        self.reports.push((at, counts));
        self.current = Some(current);
        self.free(at)
    }

    /// Takes a report of counting made at `at`, with what it `found`, in place of one that
    /// waits, whose time it keeps, and tells whether the batch goes now. Reports of progress
    /// that wait must go first ([`progress`](Self::progress)).
    pub(super) fn count(&mut self, at: Instant, found: Found) -> bool {
        let first = self.found.map_or(at, |(first, _)| first);
        self.found = Some((first, found));
        self.free(at)
    }

    /// Whether reports of progress wait.
    pub(super) fn progress(&self) -> bool {
        self.current.is_some()
    }

    /// Whether a batch may go at `at`: none went for [`BATCH`].
    fn free(&self, at: Instant) -> bool {
        self.sent.is_none_or(|sent| at >= sent + BATCH)
    }

    /// When the reports that wait are due: [`BATCH`] after the last batch went.
    pub(super) fn due(&self) -> Option<Instant> {
        if self.found.is_none() && self.current.is_none() {
            return None;
        }
        self.sent.map(|sent| sent + BATCH)
    }

    /// The batch to send at `now`: what waits.
    pub(super) fn send(&mut self, now: Instant) -> Batch<P> {
        let found = self.found.take();
        let progress = self
            .current
            .take()
            .map(|current| (current, std::mem::take(&mut self.reports)));
        if found.is_some() || progress.is_some() {
            self.sent = Some(now);
        }
        (found, progress)
    }
}

/// How far a job is, as its report of progress says, for its window.
fn counts_of<P>(progress: &Progress<P>) -> Counts {
    Counts {
        done: progress.items_done,
        total: progress.items_total,
        dirs: progress.dirs,
        bytes_done: progress.bytes_done,
        bytes_total: progress.bytes_total,
        bytes_copied: progress.bytes_copied,
        file: progress.file,
        setbacks: Setbacks {
            skipped: progress.skipped,
            errors: progress.errors,
        },
    }
}

/// Passes the reports of the job `id` on to `done`, with paths made locations by `location`
/// and errors in words. It runs in the job's task, so the time it takes a report is the time
/// the job made it. Reports of how far the job is go in batches, at most one each [`BATCH`],
/// with the last of its counting; those that wait go before anything else the job reports, and
/// before its end, but not before where a move placed a source, which comes for each one, so
/// that a move of many entries still reports in batches.
pub(super) async fn forward<P>(
    mut incoming: mpsc::UnboundedReceiver<Event<P>>,
    id: u64,
    done: &mpsc::UnboundedSender<Done>,
    location: impl Fn(P) -> Location,
) {
    let mut waiting = Waiting::new();
    let send = |waiting: &mut Waiting<P>, now| send_batch(waiting.send(now), id, done, &location);
    loop {
        let event = tokio::select! {
            event = incoming.recv() => event,
            () = crate::tui::sleep_until(waiting.due()) => {
                send(&mut waiting, Instant::now());
                continue;
            }
        };
        let at = Instant::now();
        let event = match event {
            None => {
                send(&mut waiting, at);
                return;
            }
            Some(Event::Progress(progress)) => {
                let counts = counts_of(&progress);
                if waiting.take(at, (progress.current, progress.target), counts) {
                    send(&mut waiting, at);
                }
                continue;
            }
            Some(Event::Scanning {
                items,
                dirs,
                bytes,
                skipped,
                errors,
            }) => {
                // Counting after some work starts the window's speed and time left over: the
                // work goes first.
                if waiting.progress() {
                    send(&mut waiting, at);
                }
                let setbacks = Setbacks { skipped, errors };
                let found = Found {
                    items,
                    dirs,
                    bytes,
                    setbacks,
                };
                if waiting.count(at, found) {
                    send(&mut waiting, at);
                }
                continue;
            }
            Some(Event::Failed {
                path,
                step,
                error,
                reply,
            }) => {
                let path = location(path);
                if matches!(error, VfsError::OwnershipChanged(_)) {
                    send(&mut waiting, at);
                    let ask = |reply| failure(at, path.clone(), step, &error, reply);
                    if answered(id, done, reply, ask).await {
                        continue;
                    }
                    JobEvent::OwnershipChanged {
                        path,
                        reason: describe::vfs_reason(&error),
                    }
                } else {
                    failure(at, path, step, &error, reply)
                }
            }
            Some(Event::Exists {
                source,
                target,
                source_metadata,
                target_metadata,
                free,
                reply,
            }) => JobEvent::Exists {
                at,
                taken: Box::new(TakenName {
                    source: location(source),
                    target: location(target),
                    source_metadata,
                    target_metadata,
                    free,
                    reply,
                }),
            },
            Some(Event::Placed { source, target }) => {
                let (source, target) = (location(source), location(target));
                let event = JobEvent::Placed { source, target };
                let _ = done.send(Done::Job { id, event });
                continue;
            }
        };
        send(&mut waiting, at);
        let _ = done.send(Done::Job { id, event });
    }
}

/// Abort can discard the question before it reaches the screen. Only an explicit answer
/// acknowledges the change, even if cancellation has already closed the worker's channel.
async fn answered(
    id: u64,
    done: &mpsc::UnboundedSender<Done>,
    mut reply: oneshot::Sender<noc_ops::Resolution>,
    ask: impl FnOnce(oneshot::Sender<noc_ops::Resolution>) -> JobEvent,
) -> bool {
    if reply.is_closed() {
        return false;
    }
    let (send, answer) = oneshot::channel();
    let event = ask(send);
    let _ = done.send(Done::Job { id, event });
    tokio::select! {
        biased;
        result = answer => {
            let Ok(decision) = result else { return false };
            let _ = reply.send(decision);
            true
        }
        () = reply.closed() => false,
    }
}

fn failure(
    at: Instant,
    path: Location,
    step: noc_ops::Step,
    error: &VfsError,
    reply: oneshot::Sender<noc_ops::Resolution>,
) -> JobEvent {
    JobEvent::Failed {
        at,
        path,
        step,
        retry: !matches!(
            (step, error),
            (
                _,
                VfsError::SameFile(_)
                    | VfsError::IntoItself(_)
                    | VfsError::Unsupported(_)
                    | VfsError::ModeNotSet { .. }
                    | VfsError::OwnershipChanged(_)
            ) | (
                noc_ops::Step::Remove | noc_ops::Step::SetAttributes,
                VfsError::Changed(_)
            )
        ),
        reason: describe::vfs_reason(error),
        reply,
    }
}

/// A tree walk has no overall total. Merge a download's bytes into its live status, dropping
/// reports that arrive after the walk has already moved on to the next operation.
pub(super) async fn tree_reports(
    mut incoming: mpsc::UnboundedReceiver<Event<Location>>,
    id: u64,
    done: &mpsc::UnboundedSender<Done>,
    status: watch::Sender<TreeProgress>,
) {
    while let Some(event) = incoming.recv().await {
        match event {
            Event::Progress(progress) => {
                status.send_if_modified(|current| {
                    if let TreeStage::Downloading { done, total } = &mut current.stage
                        && current.path == progress.current
                    {
                        *done = progress.bytes_done;
                        // With no initial size the job grows the total as bytes arrive.
                        // Showing that as a denominator would always suggest completion.
                        if *done == 0 || total.is_some() {
                            *total = (progress.bytes_total != 0).then_some(progress.bytes_total);
                        }
                        return true;
                    }
                    false
                });
            }
            Event::Failed {
                path,
                step,
                error,
                reply,
            } => {
                let event = failure(Instant::now(), path, step, &error, reply);
                let _ = done.send(Done::Job { id, event });
            }
            Event::Scanning { .. } | Event::Exists { .. } | Event::Placed { .. } => {}
        }
    }
}

/// Sends `batch`, what waited of the job `id`, on to `done`, with paths made locations by
/// `location`: what it found as it counts, then its reports of progress.
fn send_batch<P>(
    (found, progress): Batch<P>,
    id: u64,
    done: &mpsc::UnboundedSender<Done>,
    location: impl Fn(P) -> Location,
) {
    if let Some((at, found)) = found {
        let event = JobEvent::Scanning { at, found };
        let _ = done.send(Done::Job { id, event });
    }
    if let Some(((current, target), reports)) = progress {
        let event = JobEvent::Progress {
            current: location(current),
            target: target.map(&location),
            reports,
        };
        let _ = done.send(Done::Job { id, event });
    }
}
