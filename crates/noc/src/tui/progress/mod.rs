//! The window of a running job: what it does, where it is, a gauge, and its time and speed.

use std::cell::Cell;
use std::collections::VecDeque;
use std::time::{Duration, Instant};

use ratatui::Frame;
use ratatui::layout::Rect;

use super::cells;
use super::dialog::{Button, ButtonState, Dialog, DialogEvent, Text};
use super::edit::Registers;
use super::keymap::{Action, Typed};
use super::mouse::Pointer;
use super::panel::short_size;
use super::spinner::{Spin, Wait};
use super::theme::Theme;
use super::window::{Callout, Tone, in_percent, ratio, tenths};
use crate::i18n::fl;

/// Work the speed needs behind it before it means anything.
const SETTLED: Duration = Duration::from_secs(1);

/// The last stretch of work that the speed and the time left follow: long enough to even out
/// chunks and small files, short enough that a slow start or a change of pace is soon behind.
const RECENT: Duration = Duration::from_secs(5);

/// The least time between two [`Samples`], so that [`RECENT`] holds a few dozen.
const SAMPLE: Duration = Duration::from_millis(250);

/// How far back the time left looks: work this much older weighs a third as much, a minute
/// older an eighth. Long enough to ride out the ups and downs of a link or a disk, which the
/// speed shows, short enough to follow a change of pace within a minute or so.
const ETA_HORIZON: Duration = Duration::from_secs(30);

/// How far the time left shown may stray from the forecast smoothed, as a share of it, and only
/// count down by the clock, a second each second: what is left of the forecast's ups and downs
/// keeps within it.
const ETA_NEAR: f64 = 0.01;

/// Beyond this far from the forecast, as a share of it, the time left shown moves halfway to it
/// each second, so that a lasting change shows within a few seconds without a jump.
const ETA_SLACK: f64 = 0.1;

/// More than this many times as long as the forecast, or as short, the time left shown goes to
/// it at once: halving the way from hours to the minutes a forecast has learned took seconds of
/// showing hours.
const ETA_JUMP: f64 = 2.0;

/// How long the time left shown takes to follow the forecast, as a share of the time left, up
/// to [`ETA_SMOOTH_MAX`]: long enough to even out the forecast's ups and downs, short enough
/// that one still settling, early in a short job, is soon followed. Following a forecast that
/// stands still, it lags by about as much, which with [`ETA_NEAR`] must keep within
/// [`ETA_SLACK`]: beyond, it would move halfway up, lag again, and go up again and again.
const ETA_SMOOTH: f64 = ETA_SLACK - ETA_NEAR;

/// The longest the time left shown takes to follow the forecast.
const ETA_SMOOTH_MAX: Duration = Duration::from_secs(30);

/// How many forecasts, a second of work apart at least, must agree before the time left shows:
/// early in a job the forecast knows little of its pace, and may be off three times over.
const ETA_SETTLE: usize = 3;

/// How far those forecasts may differ, each less the time since it was made: the longest at most
/// this many times the shortest.
const ETA_AGREE: f64 = 1.25;

/// The time left shows after this much work that tells the pace, whether or not its forecasts
/// agree: neither skipping nor standing still, which tell none, however long they take.
const ETA_SETTLE_MAX: Duration = ETA_HORIZON;

/// A report made this much before the speed and the time left of a second were worked out
/// comes late, as one that waited while the event loop was held up, by a terminal slow to take
/// a frame: they knew nothing of it, and of what came after it, so they are worked out again.
/// Far longer than a report takes to reach the window.
const LATE: Duration = Duration::from_millis(250);

/// How many times as large as the entries done those left may be on average, while the work
/// behind has not told what a byte costs, for the time left to show: small files of one size,
/// then a big one, showed the big one at their own pace, hours for minutes, until its data
/// streamed. Once the entry under way has moved this many times the bytes of the largest entry
/// done, its data streaming tells what a byte costs, rather than the entries done: their bytes
/// may go at another pace, as into a cache that a big file fills, or over a link whose window
/// holds a small file whole.
const AHEAD: f64 = 10.0;

/// How far back the pauses between a job's reports tell how long it may go without one and
/// still work: a link that sends a chunk every few seconds, a disk that takes its time to
/// write what it holds back, every so often.
const PAUSES: Duration = Duration::from_mins(1);

/// The fewest entries that the share of the work skipped looks back over, beside [`RECENT`] of
/// work: files of a few MiB over a link take seconds each, and a handful of them tell little.
const SKIPS_SPAN: u64 = 30;

/// While more than this share of the recent work was skipped, the time left is unknown: what is
/// left to skip counts as work, so the forecast would be three times too long or more.
const SKIPPING: f64 = 2.0 / 3.0;

/// Once less than this share of the recent work is skipped, the time left shows again; in
/// between it stays as it was, so that it does not come and go while the share keeps near
/// either.
const SKIPPING_ENDS: f64 = 1.0 / 3.0;

#[derive(Debug, Clone, PartialEq, Eq)]
enum Stage {
    /// Waiting for other jobs to finish.
    Waiting,
    /// Counting what to do.
    Scanning(Found),
    /// A walk compares as it goes, without counting the whole tree first.
    Comparing { current: String, counts: String },
    /// At `current`, which a copy puts at `target`, with `counts` behind it.
    Working {
        current: String,
        target: Option<String>,
        counts: Counts,
    },
}

/// What a job found as it counts: entries, the directories among them, and the bytes of the
/// files among them.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(crate) struct Found {
    pub(crate) items: u64,
    pub(crate) dirs: u64,
    pub(crate) bytes: u64,
    pub(crate) setbacks: Setbacks,
}

/// What a job left so far: the entries it skipped, and the failures it skipped, asked about or
/// not, as `noc_ops::Progress` has them.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(crate) struct Setbacks {
    pub(crate) skipped: u64,
    pub(crate) errors: u64,
}

/// How far a job is, for its window.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(crate) struct Counts {
    /// Entries done or skipped, and in all.
    pub(crate) done: u64,
    pub(crate) total: u64,
    /// The directories among them; the others are files. `None` while the job cannot tell
    /// them apart, as a move that renames what it was given.
    pub(crate) dirs: Option<noc_ops::Tally>,
    /// Bytes done and in all; both zero for jobs that count none.
    pub(crate) bytes_done: u64,
    pub(crate) bytes_total: u64,
    /// Bytes read and written, which the speed follows.
    pub(crate) bytes_copied: u64,
    /// The bytes of the entry at hand done, of its size; `None` for one with no data to move.
    pub(crate) file: Option<noc_ops::Tally>,
    pub(crate) setbacks: Setbacks,
}

/// The pace of what moves data on its own, as the viewer reads a part of a file: its speed over
/// the last [`RECENT`], as of its last report, once it has moved data for [`SETTLED`], and what is
/// left of it at that speed; both unknown once no report has come for [`RECENT`]. They change
/// with the whole second since its first report, as those of a job do.
#[derive(Debug, Default)]
pub(crate) struct Pacer {
    began: Option<Instant>,
    /// The time since then of the last report, and the bytes done by it.
    reported: Duration,
    done: u64,
    samples: Samples,
    held: Cell<Option<(u64, Pace)>>,
}

impl Pacer {
    /// It had `done` bytes at `now`.
    pub(crate) fn note(&mut self, done: u64, now: Instant) {
        let began = *self.began.get_or_insert(now);
        self.reported = now.saturating_duration_since(began);
        self.done = done;
        self.samples.note(self.reported, done);
    }

    /// Its pace at `now`, with `total` bytes to move in all.
    pub(crate) fn pace(&self, total: u64, now: Instant) -> Pace {
        let Some(began) = self.began else {
            return Pace::default();
        };
        let elapsed = now.saturating_duration_since(began);
        let second = whole_seconds(elapsed);
        if let Some((held, pace)) = self.held.get()
            && held == second
        {
            return pace;
        }
        let fresh = elapsed >= SETTLED && elapsed.saturating_sub(self.reported) < RECENT;
        let speed = (fresh)
            .then(|| self.samples.speed(self.reported, self.done))
            .flatten();
        let left = speed
            .filter(|&speed| speed > 0.0)
            .map(|speed| seconds(float(total.saturating_sub(self.done)) / speed));
        let pace = Pace { speed, left }.as_read();
        self.held.set(Some((second, pace)));
        pace
    }
}

/// The time a job has worked. It stands while the job waits for an answer, so that a question
/// left open lowers neither the speed nor the time left; mc counts that time too.
#[derive(Debug, Clone, Copy, Default)]
struct Stopwatch {
    /// Up to the last stop.
    spent: Duration,
    /// Since when it runs, if it does.
    since: Option<Instant>,
}

impl Stopwatch {
    fn start(&mut self, now: Instant) {
        self.since.get_or_insert(now);
    }

    fn stop(&mut self, now: Instant) {
        if let Some(since) = self.since.take() {
            self.spent += now.saturating_duration_since(since);
        }
    }

    fn running(&self) -> bool {
        self.since.is_some()
    }

    fn elapsed(&self, now: Instant) -> Duration {
        self.spent
            + self
                .since
                .map_or(Duration::ZERO, |since| now.saturating_duration_since(since))
    }
}

/// The bytes a job had copied at moments of the time it worked, back to the start of the last
/// [`RECENT`] of it. Times of work, not of the clock, so that a question left open is no gap.
#[derive(Debug, Default)]
struct Samples(VecDeque<(Duration, u64)>);

impl Samples {
    /// The job had copied `bytes` when it had worked `at`.
    fn note(&mut self, at: Duration, bytes: u64) {
        if self.0.back().is_none_or(|&(last, _)| at >= last + SAMPLE) {
            self.0.push_back((at, bytes));
        }
        // The last sample at or before the start of the stretch stays: the stretch starts there.
        while self.0.get(1).is_some_and(|&(next, _)| next + RECENT <= at) {
            self.0.pop_front();
        }
    }

    /// Bytes per second over the last [`RECENT`] of work up to `at`, with `bytes` copied by
    /// then, or since the first sample if the job has worked less. The stretch starts at a
    /// sample, so it is wider while reports are rare. The times are of work, without the time
    /// the job stood still (ADR 0100).
    fn speed(&self, at: Duration, bytes: u64) -> Option<f64> {
        let start = at.saturating_sub(RECENT);
        let &(since, from) = self
            .0
            .iter()
            .rev()
            .find(|(time, _)| *time <= start)
            .or_else(|| self.0.front())?;
        let span = at.saturating_sub(since);
        (!span.is_zero()).then(|| {
            #[expect(
                clippy::cast_precision_loss,
                reason = "sizes stay far below 2^52, where `f64` would round them"
            )]
            let copied = bytes.saturating_sub(from) as f64;
            copied / span.as_secs_f64()
        })
    }
}

/// Where a job was after some work, for its [`Forecast`].
#[derive(Debug, Clone, Copy)]
struct Point {
    /// The time it had worked.
    at: Duration,
    /// Entries done or skipped.
    entries: u64,
    /// Bytes done or skipped.
    done: u64,
    copied: u64,
    /// The report came as the job started an entry, those before it done: the entry opens
    /// after it, before any of its data moves. Or the job asked a question after it, and may
    /// open the entry again once answered.
    starts: bool,
}

impl Point {
    fn new(at: Duration, counts: &Counts) -> Self {
        Self {
            at,
            entries: counts.done,
            done: counts.bytes_done,
            copied: counts.bytes_copied,
            starts: false,
        }
    }
}

/// What a job had done, and skipped of it, at some moment of its work, for the share of its
/// recent work that it skipped.
#[derive(Debug, Clone, Copy)]
struct Tally {
    at: Duration,
    entries: u64,
    copied: u64,
    /// Bytes and entries skipped by then.
    skipped: u64,
    skipped_entries: u64,
}

/// Below this, a sum that fades and gets nothing new tells nothing: work some three hours old.
/// Left to fade further, sums stick among the smallest floats, alike, and their ratios turn to
/// one.
const FADED: f64 = 1e-100;

/// Sums over stretches of a job's work, each weighing less the longer ago it ended, by
/// [`ETA_HORIZON`].
#[derive(Debug, Clone, Copy, Default)]
struct Sums {
    /// Seconds worked, bytes copied, and entries done, over stretches of at least [`SAMPLE`].
    time: f64,
    bytes: f64,
    entries: f64,
    /// Seconds and bytes of those stretches in which no entry was done: data streaming within
    /// entries, which tells what a byte costs.
    stream_time: f64,
    stream_bytes: f64,
    /// For the least squares of the seconds of a stretch on its bytes and its entries, over
    /// stretches that end as entries are done: how many (`rows`), and the products of bytes
    /// (`b`), entries (`n`), and seconds (`t`).
    rows: f64,
    bb: f64,
    bn: f64,
    nn: f64,
    bt: f64,
    nt: f64,
    tt: f64,
}

impl Sums {
    /// Adds the stretch of work from `from` to `to` to the pace, after which every stretch
    /// before weighs less. A stretch that skipped data is as a pause: its time went to entries
    /// that will not be counted, as will those left to skip.
    fn add(&mut self, from: Point, to: Point) {
        if skipped(from, to) {
            return;
        }
        let time = to.at.saturating_sub(from.at).as_secs_f64();
        let keep = (-time / ETA_HORIZON.as_secs_f64()).exp();
        for sum in [
            &mut self.time,
            &mut self.bytes,
            &mut self.entries,
            &mut self.stream_time,
            &mut self.stream_bytes,
            &mut self.rows,
            &mut self.bb,
            &mut self.bn,
            &mut self.nn,
            &mut self.bt,
            &mut self.nt,
            &mut self.tt,
        ] {
            *sum *= keep;
        }
        self.forget();
        let bytes = float(to.copied.saturating_sub(from.copied));
        let entries = to.entries.saturating_sub(from.entries);
        self.time += time;
        self.bytes += bytes;
        self.entries += float(entries);
        // A stretch that starts as an entry starts holds its opening.
        if entries == 0 && bytes > 0.0 && !from.starts {
            self.stream_time += time;
            self.stream_bytes += bytes;
        }
    }

    /// Lets go of what has faded below [`FADED`]: each group of sums at once, so that what is
    /// left keeps its ratios.
    fn forget(&mut self) {
        for sum in [&mut self.bytes, &mut self.entries] {
            if *sum < FADED {
                *sum = 0.0;
            }
        }
        if self.stream_time < FADED || self.stream_bytes < FADED {
            self.stream_time = 0.0;
            self.stream_bytes = 0.0;
        }
        if self.rows < FADED {
            let fit = Sums {
                time: self.time,
                bytes: self.bytes,
                entries: self.entries,
                stream_time: self.stream_time,
                stream_bytes: self.stream_bytes,
                ..Sums::default()
            };
            *self = fit;
        }
    }

    /// Adds the stretch from `from` to `to`, which ends as entries are done, to what tells
    /// what an entry costs beside its bytes: a stretch for each entry, or for a few that have
    /// no data, so that big and small ones tell them apart.
    fn fit(&mut self, from: Point, to: Point) {
        if skipped(from, to) {
            return;
        }
        let time = to.at.saturating_sub(from.at).as_secs_f64();
        let bytes = float(to.copied.saturating_sub(from.copied));
        let entries = float(to.entries.saturating_sub(from.entries));
        self.rows += 1.0;
        self.bb += bytes * bytes;
        self.bn += bytes * entries;
        self.nn += entries * entries;
        self.bt += bytes * time;
        self.nt += entries * time;
        self.tt += time * time;
    }

    /// What a byte and an entry cost, in proportion.
    ///
    /// The stretches between finished entries tell both by least squares, wherever the time of
    /// an entry falls among its reports, even after the last of them, as where reports run ahead
    /// of the data, while each stands well clear of the noise. Else a byte costs what it does
    /// while data streams within entries, and an entry what the stretches of entries took beyond
    /// their bytes. Else, with no data streaming yet, as among small files only, the least
    /// squares still tell the cost of an entry if it stands clear; that of their bytes is mostly
    /// noise then, and no less than nothing. Else bytes alone count, as for files of one size.
    fn costs(&self) -> (f64, f64) {
        let fitted = self.fitted();
        if let Some(((byte, entry), (true, true))) = fitted {
            return (byte, entry);
        }
        if let Some((byte, entry)) = self.streamed() {
            return (byte, entry.max(0.0));
        }
        if let Some(((byte, entry), (_, true))) = fitted {
            return (byte.max(0.0), entry);
        }
        (1.0, 0.0)
    }

    /// What a byte and an entry cost by the data streaming within entries: a byte what it
    /// takes there, an entry what the stretches between finished entries took beyond their
    /// bytes at that cost, which is less than nothing where their bytes went faster. Nothing
    /// before any data has streamed.
    fn streamed(&self) -> Option<(f64, f64)> {
        if self.stream_bytes <= 0.0 || self.stream_time <= 0.0 {
            return None;
        }
        let byte = self.stream_time / self.stream_bytes;
        let entry = if self.nn > 0.0 {
            (self.nt - byte * self.bn) / self.nn
        } else {
            0.0
        };
        Some((byte, entry))
    }

    /// The least squares of the time of the stretches between finished entries on their bytes
    /// and their entries: what a byte and an entry cost, and whether each is above nothing by
    /// at least twice its standard error. Nothing while the bytes and the entries of the
    /// stretches go too much alike to tell apart, or there are too few.
    fn fitted(&self) -> Option<((f64, f64), (bool, bool))> {
        let det = self.bb * self.nn - self.bn * self.bn;
        if self.rows <= 3.0 || det <= 1e-3 * self.bb * self.nn {
            return None;
        }
        let byte = (self.bt * self.nn - self.bn * self.nt) / det;
        let entry = (self.bb * self.nt - self.bn * self.bt) / det;
        let squares = self.tt - 2.0 * (byte * self.bt + entry * self.nt)
            + byte * byte * self.bb
            + 2.0 * byte * entry * self.bn
            + entry * entry * self.nn;
        let noise = squares.max(0.0) / (self.rows - 2.0);
        // The variance of a cost is the noise times its own sum of squares, over `det`.
        let clear = |cost: f64, sum: f64| cost > 0.0 && cost * cost * det >= 4.0 * noise * sum;
        Some(((byte, entry), (clear(byte, self.nn), clear(entry, self.bb))))
    }
}

/// The time left of a job: the work left, bytes and entries, at the pace of the work behind
/// it over about [`ETA_HORIZON`] of it. An entry costs time as some bytes do, opening,
/// creating, setting attributes, and how many is learned as the job goes, so that many small
/// files left take longer than their bytes say. It changes for defects only (ADR 0056).
#[derive(Debug, Default)]
struct Forecast {
    /// Where the job was when it first reported, or reported again after counting.
    first: Option<Point>,
    /// The time of the stretches that count for the pace: work, neither skipping nor standing
    /// still.
    paced: Duration,
    /// Where the last stretch of the pace ended.
    last: Option<Point>,
    /// Where the job was when it last had done more entries.
    finished: Option<Point>,
    /// When the job last reported, in the time it worked, and with how many entries done.
    seen: Option<Duration>,
    entries: u64,
    /// The pauses between reports of over half [`RECENT`] within the last [`PAUSES`] of work:
    /// when each ended, and how long it was.
    pauses: VecDeque<(Duration, Duration)>,
    /// Time in which the job stood still, beyond the pauses it takes as it works: it is left
    /// out, so that the pace is that of work when work goes on.
    still: Duration,
    sums: Sums,
    /// The last [`ETA_SETTLE`] forecasts, a second of work apart at least, with the time each
    /// was made, until they agree.
    settling: [Option<(Duration, Duration)>; ETA_SETTLE],
    /// They have agreed once, so that the time left shows.
    settled: bool,
    /// The least and the most bytes an entry had, of the finished ones with data.
    sizes: Option<(f64, f64)>,
    /// The work behind has told what a byte costs once: data streamed within an entry, or
    /// entries with data of sizes at least twice apart. Then the time left shows whatever the
    /// sizes of the entries left.
    told: bool,
    /// Bytes copied, as the last report said.
    copied: u64,
    /// The job asked about a failure after a report with these entries done and bytes copied:
    /// the try that failed, and what it does once answered, such as opening the entry again
    /// for Retry, tell nothing of its pace. Stretches count again after one that ends with more
    /// of either.
    failure: Option<(u64, u64)>,
    /// The job asked about a failure within the entry under way, whose cost it does not tell.
    failed_entry: bool,
    /// Where the job was at its last report.
    reported: Option<Point>,
    skips: Skips,
}

/// What a job skipped, for the share of its recent work that it skipped.
#[derive(Debug, Default)]
struct Skips {
    /// Bytes and entries skipped so far, by the stretches between reports that skipped data.
    bytes: u64,
    entries: u64,
    /// What the job had done and skipped as entries were done, back over [`RECENT`] of work
    /// and [`SKIPS_SPAN`] entries at least.
    tallies: VecDeque<Tally>,
    /// More than [`SKIPPING`] of the recent work was skipped, and not yet less than
    /// [`SKIPPING_ENDS`] since: the time left is unknown.
    skipping: bool,
}

impl Skips {
    /// Counts what the job skipped from `from` to `to`, two reports one after the other
    /// between which it [`skipped`] data.
    fn skipped(&mut self, from: Point, to: Point) {
        self.bytes += to.done.saturating_sub(from.done) - to.copied.saturating_sub(from.copied);
        self.entries += to.entries.saturating_sub(from.entries);
    }

    /// What the job had done and skipped at `point`.
    fn tally(&self, point: Point) -> Tally {
        Tally {
            at: point.at,
            entries: point.entries,
            copied: point.copied,
            skipped: self.bytes,
            skipped_entries: self.entries,
        }
    }

    /// Takes what the job had done and skipped at `point`, the last report, once it has done
    /// more entries a [`SAMPLE`] after the last tally, and lets go of those beyond [`RECENT`] of
    /// work and [`SKIPS_SPAN`] entries. Then it is [`skipping`](Self::skipping) while more than
    /// [`SKIPPING`] of the work since the first tally was skipped, at the costs of `sums`, and
    /// once the tallies go back that far, until less than [`SKIPPING_ENDS`] is: over fewer, as
    /// early in a job, a share tells little, and a first file skipped would keep the time left
    /// unknown.
    fn take(&mut self, point: Point, sums: &Sums) {
        if self
            .tallies
            .back()
            .is_none_or(|back| point.entries > back.entries && point.at >= back.at + SAMPLE)
        {
            self.tallies.push_back(self.tally(point));
        }
        let far = |tally: &Tally| {
            tally.at + RECENT <= point.at && tally.entries + SKIPS_SPAN <= point.entries
        };
        while self.tallies.get(1).is_some_and(far) {
            self.tallies.pop_front();
        }
        let full = self.tallies.front().is_some_and(far);
        let share = self.share(point, sums);
        self.skipping = if self.skipping && full {
            share >= SKIPPING_ENDS
        } else {
            share > SKIPPING
        };
    }

    /// The share of the work from the first tally to `point`, the last report, that the job
    /// skipped: bytes and entries, each at its cost in `sums`, skipped over those copied or
    /// skipped.
    fn share(&self, point: Point, sums: &Sums) -> f64 {
        let Some(from) = self.tallies.front() else {
            return 0.0;
        };
        if self.bytes == from.skipped {
            return 0.0;
        }
        let skipped = float(self.bytes - from.skipped);
        let skipped_entries = float(self.entries - from.skipped_entries);
        let copied = float(point.copied.saturating_sub(from.copied));
        let entries = float(point.entries.saturating_sub(from.entries));
        let (byte, entry) = sums.costs();
        let all = byte * (copied + skipped) + entry * entries;
        if all > 0.0 {
            (byte * skipped + entry * skipped_entries) / all
        } else {
            0.0
        }
    }
}

impl Forecast {
    /// The job had `counts` behind it when it had worked `at`.
    fn note(&mut self, at: Duration, counts: &Counts) {
        let mut point = Point::new(at, counts);
        // A pause around a failure is not one the job takes as it works.
        if let Some(seen) = self.seen.filter(|_| self.failure.is_none()) {
            let pause = at.saturating_sub(seen);
            let (usual, stall) = self.pace_of_pauses(at);
            if pause >= stall {
                self.still += pause.saturating_sub(usual);
            }
            while self
                .pauses
                .front()
                .is_some_and(|&(end, _)| end + PAUSES < at)
            {
                self.pauses.pop_front();
            }
            if pause > RECENT / 2 {
                self.pauses.push_back((at, pause));
            }
        }
        // A job's first report comes as it starts its first entry.
        point.starts = self.seen.is_none() || counts.done > self.entries;
        self.seen = Some(at);
        self.entries = counts.done;
        self.copied = counts.bytes_copied;
        point.at = at.saturating_sub(self.still);
        let (Some(last), Some(finished), Some(reported)) =
            (self.last, self.finished, self.reported)
        else {
            self.first = Some(point);
            self.last = Some(point);
            self.finished = Some(point);
            self.reported = Some(point);
            self.skips.take(point, &self.sums);
            return;
        };
        // Skipped since the last report: only that is left out, not the work before it within
        // the stretch, so that skipped files among copied ones, many in a quarter of a second
        // on a fast disk, still leave a pace.
        let skip = skipped(reported, point);
        if skip {
            self.skips.skipped(reported, point);
        }
        if skip || point.at >= last.at + SAMPLE {
            if let Some((entries, copied)) = self.failure {
                // As a pause, which the work behind does not fade over. A report with nothing
                // new, as a job may send before it tries again, does not end it.
                if point.entries > entries || point.copied > copied {
                    self.failure = None;
                }
            } else {
                let end = if skip { reported } else { point };
                if end.at > last.at {
                    if !skipped(last, end) {
                        self.paced += end.at.saturating_sub(last.at);
                    }
                    self.sums.add(last, end);
                }
            }
            self.last = Some(point);
        }
        self.reported = Some(point);
        if point.entries > finished.entries {
            if !std::mem::take(&mut self.failed_entry) {
                self.sums.fit(finished, point);
                self.sized(finished, point);
            }
            self.finished = Some(point);
        }
        self.told |= self.sums.stream_bytes > 0.0
            || self.sizes.is_some_and(|(least, most)| most >= 2.0 * least);
        self.skips.take(point, &self.sums);
        self.settle(at, counts);
    }

    /// The job asked a question: what it does once answered, such as opening the entry again
    /// for Retry, comes with no report first, so the stretch now under way is no data streaming.
    fn asked(&mut self) {
        if let Some(last) = &mut self.last {
            last.starts = true;
        }
    }

    /// The job asked what to do about a failure: since its last report it tried and failed,
    /// and once answered it may try again, as for Retry. Neither is the pace of its work.
    fn failed(&mut self) {
        if self.last.is_some() {
            self.failure = Some((self.entries, self.copied));
            self.failed_entry = true;
        }
    }

    /// Takes the size of the entries done from `from` to `to`, if they had data.
    fn sized(&mut self, from: Point, to: Point) {
        if skipped(from, to) {
            return;
        }
        let bytes = float(to.copied.saturating_sub(from.copied));
        let size = bytes / float(to.entries - from.entries);
        if size > 0.0 {
            let (least, most) = self.sizes.unwrap_or((size, size));
            self.sizes = Some((least.min(size), most.max(size)));
        }
    }

    /// Takes the forecast at `at`, with `counts` behind the job, a second of work after the last
    /// one taken, until the last [`ETA_SETTLE`] of them agree.
    fn settle(&mut self, at: Duration, counts: &Counts) {
        let taken = self.settling[ETA_SETTLE - 1];
        if self.settled || taken.is_some_and(|(then, _)| at < then + Duration::from_secs(1)) {
            return;
        }
        let Some(left) = self.left(at, counts) else {
            return;
        };
        self.settling.rotate_left(1);
        self.settling[ETA_SETTLE - 1] = Some((at, left));
        self.settled = agree(&self.settling, at);
    }

    /// Whether the time left shows: its forecasts have agreed, or the job has done
    /// [`ETA_SETTLE_MAX`] of work that tells the pace.
    fn shows(&self) -> bool {
        self.settled || self.paced >= ETA_SETTLE_MAX
    }

    /// When the job first reported, or reported again after counting, in the time it worked.
    fn began(&self) -> Option<Duration> {
        self.first.map(|first| first.at)
    }

    /// Whether the entries left, with `counts` behind the job, are on average more than
    /// [`AHEAD`] times as large as those it has finished since its first report, so that what
    /// their bytes cost cannot come from those. Not before it has finished any data. Those done
    /// before do not count: a move counts the entries it renamed, which have no data.
    fn bigger_ahead(&self, counts: &Counts) -> bool {
        let (Some(first), Some(finished)) = (self.first, self.finished) else {
            return false;
        };
        let left = counts.total.saturating_sub(finished.entries);
        let entries = finished.entries.saturating_sub(first.entries);
        let done = finished.done.saturating_sub(first.done);
        if entries == 0 || done == 0 || left == 0 {
            return false;
        }
        let ahead = float(counts.bytes_total.saturating_sub(finished.done)) / float(left);
        let behind = float(done) / float(entries);
        ahead > AHEAD * behind
    }

    /// What a byte and an entry left cost, with `counts` behind the job, and an entry behind,
    /// which weighs the work behind for its pace: as the sums say, but by the data streaming
    /// once the entry under way has moved more than [`AHEAD`] times the bytes of the largest
    /// entry finished: the entries finished tell nothing of what its bytes cost, and it tells
    /// them nothing until it ends. An entry behind then costs what it took beyond its bytes at
    /// that cost, less than nothing where their bytes went faster than those streaming: at
    /// none, as an entry left costs then, small files that took the time of their bytes
    /// weighed as many times what they took, and the time left came out as many times shorter.
    fn costs(&self, counts: &Counts) -> (f64, f64, f64) {
        let beyond = match (self.finished, self.sizes) {
            (Some(finished), Some((_, most))) => {
                float(counts.bytes_copied.saturating_sub(finished.copied)) > AHEAD * most
            }
            _ => false,
        };
        if beyond && let Some((byte, entry)) = self.sums.streamed() {
            return (byte, entry.max(0.0), entry);
        }
        let (byte, entry) = self.sums.costs();
        (byte, entry, entry)
    }

    /// Whether the job stands still at `at`: no report has come for longer than it pauses as
    /// it works, five seconds at least.
    fn stands(&self, at: Duration) -> bool {
        let (_, stall) = self.pace_of_pauses(at);
        self.seen
            .is_some_and(|seen| at.saturating_sub(seen) >= stall)
    }

    /// The time the job has worked at `at`, without the time it stood still beyond its usual
    /// pauses, as its pace counts it.
    fn worked(&self, at: Duration) -> Duration {
        at.saturating_sub(self.still)
    }

    /// The pauses the job takes as it works, at `at`: the longest of the last [`PAUSES`], and
    /// how long one may be before the job stands still: twice that, or [`RECENT`] at least.
    fn pace_of_pauses(&self, at: Duration) -> (Duration, Duration) {
        let usual = self
            .pauses
            .iter()
            .filter(|&&(end, _)| end + PAUSES >= at)
            .map(|&(_, pause)| pause)
            .max()
            .unwrap_or_default();
        (usual, (usual * 2).max(RECENT))
    }

    /// The time left at `at`, with `counts` behind the job: unknown once no report has come
    /// for longer than the job pauses as it works, five seconds at least, as the speed is then
    /// (ADR 0100); before any work has a pace; while the entries left are far larger than
    /// those done and the work has not told what a byte costs; or while most of the recent work
    /// was skipped, as what is left to skip counts as work.
    fn left(&self, at: Duration, counts: &Counts) -> Option<Duration> {
        if self.seen.is_none() || self.stands(at) {
            return None;
        }
        if self.skips.skipping || !self.told && self.bigger_ahead(counts) {
            return None;
        }
        let sums = &self.sums;
        let bytes = float(counts.bytes_total.saturating_sub(counts.bytes_done));
        let entries = float(counts.total.saturating_sub(counts.done));
        let (byte, entry, behind) = self.costs(counts);
        let mut done = byte * sums.bytes + behind * sums.entries;
        if done <= 0.0 {
            done = byte * sums.bytes + entry * sums.entries;
        }
        let seconds = if done > 0.0 {
            sums.time * (byte * bytes + entry * entries) / done
        } else if counts.bytes_done >= counts.bytes_total && sums.entries > 0.0 {
            // Entries with no data so far, and none left.
            sums.time * entries / sums.entries
        } else {
            return None;
        };
        Some(Duration::try_from_secs_f64(seconds).unwrap_or(Duration::MAX))
    }
}

/// Whether the forecasts `taken`, each with the time it was made, agree at `at`: all are there
/// and, each less the time since, the longest is at most [`ETA_AGREE`] times the shortest.
fn agree(taken: &[Option<(Duration, Duration)>], at: Duration) -> bool {
    let (mut shortest, mut longest) = (f64::INFINITY, 0.0_f64);
    for &taken in taken {
        let Some((then, left)) = taken else {
            return false;
        };
        let now = left.as_secs_f64() - at.saturating_sub(then).as_secs_f64();
        (shortest, longest) = (shortest.min(now), longest.max(now));
    }
    shortest > 0.0 && longest <= ETA_AGREE * shortest
}

/// Whether data was skipped from `from` to `to`: entries skipped with it, and which of the
/// stretch's were is not known, so that none of them count.
fn skipped(from: Point, to: Point) -> bool {
    to.done.saturating_sub(from.done) > to.copied.saturating_sub(from.copied)
}

/// A count or a size as a float, for the sums of a [`Forecast`].
fn float(count: u64) -> f64 {
    #[expect(
        clippy::cast_precision_loss,
        reason = "counts and sizes stay far below 2^52, where `f64` would round them"
    )]
    let float = count as f64;
    float
}

/// The time and speed of a job at some moment.
#[derive(Debug, Clone, Copy, PartialEq)]
struct Timing {
    elapsed: Duration,
    /// Bytes per second over the last [`RECENT`] of work, once there is enough behind it; for
    /// jobs that move data.
    speed: Option<f64>,
    /// The time left, counted down as [`count_down`] does.
    left: Option<Duration>,
    /// Those of the file at hand, with data to move.
    file: Option<Pace>,
}

/// The file at hand as the job came to it, or started it over, for its speed and its time left.
#[derive(Debug)]
struct FileStart {
    /// Which it is: the entries done before it, and the time the job had worked when it came to
    /// it.
    key: (u64, Duration),
    /// The bytes of it done by the last report.
    done: u64,
    /// Those bytes in the time the job worked, since it came to it, as [`Samples`] of the job
    /// have its bytes.
    samples: Samples,
}

/// The speed and the time left of a job, worked out for one second of its time as it shows.
#[derive(Debug, Clone, Copy)]
struct Held {
    second: u64,
    /// The time the job had worked when they were worked out.
    at: Duration,
    speed: Option<f64>,
    left: Option<Left>,
    /// The time left of an earlier second that `left` counted down from.
    before: Option<(u64, Left)>,
    /// Those of the file at hand.
    file: Option<FileHeld>,
    /// A report made well before they were worked out came after, so they are worked out
    /// again.
    late: bool,
}

/// The speed and the time left of the file at hand, worked out with those of the job.
#[derive(Debug, Clone, Copy)]
struct FileHeld {
    /// Which file they are of, as [`FileStart`] tells it.
    key: (u64, Duration),
    speed: Option<f64>,
    left: Option<Left>,
    before: Option<(u64, Left)>,
}

/// The time left of a job in some second, as [`count_down`] works it out.
#[derive(Debug, Clone, Copy, PartialEq)]
struct Left {
    /// As it shows, with its fraction of a second.
    shown: Duration,
    /// The forecast smoothed.
    smooth: Duration,
}

/// What the window of a job shows at some moment, before it is put in words, apart from its
/// buttons and the shine over a gauge not known yet: the window draws the same as long as this
/// stays the same. It takes no formatting, so it can be made for every report.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Look {
    aborting: bool,
    /// Pause holds it, for so many whole seconds now.
    paused: Option<u64>,
    /// It waits for the answer to a question, which its row tells.
    asking: bool,
    /// The host it waits for, whose connection was lost.
    away: Option<String>,
    /// The host whose server says nothing, and for how many whole seconds now.
    quiet: Option<(String, u64)>,
    stage: Seen,
    /// The entry at hand; while a copy waits or counts, the directory of its sources.
    from: String,
    /// Where a copy puts the entry at hand; while it waits or counts, its target.
    to: Option<String>,
    /// The gauge of the file at hand, once it shows.
    file: Option<FileGauge>,
    setbacks: Setbacks,
}

/// The gauge of the file at hand as its window shows it.
#[derive(Debug, Clone, Copy, PartialEq)]
enum FileGauge {
    /// How far it is, in tenths of a percent, by its bytes done of its size, and how fast it
    /// goes.
    Data {
        tenths: u32,
        done: Size,
        total: Size,
        pace: Pace,
    },
    /// An empty file: no data to move, of a size known.
    Empty,
    /// The entry has no data to move and no size: a directory, a symlink.
    Idle,
}

/// The stage of a job as its window shows it.
#[derive(Debug, Clone, PartialEq)]
enum Seen {
    Waiting,
    Comparing {
        activity: String,
        counts: String,
        second: u64,
    },
    Scanning {
        items: u64,
        dirs: u64,
        bytes: Size,
        /// The whole seconds that its time shows.
        second: u64,
    },
    Recursive {
        done: u64,
        dirs: u64,
        second: u64,
    },
    Working {
        done: u64,
        total: u64,
        dirs: Option<noc_ops::Tally>,
        /// How far it is in tenths of a percent, which the bar of the gauge follows too.
        tenths: u32,
        /// The whole seconds that its time shows.
        second: u64,
        /// For jobs that count bytes.
        data: Option<Data>,
    },
}

impl Look {
    /// What it waits for beyond its work, the most pressing, unless it aborts.
    pub(crate) fn awaits(&self) -> Option<Awaits> {
        if self.aborting {
            return None;
        }
        [
            (self.away.is_some(), Awaits::Host),
            (self.quiet.is_some(), Awaits::Server),
            (self.asking, Awaits::Answer),
            (self.paused.is_some(), Awaits::Resume),
        ]
        .into_iter()
        .find_map(|(waits, awaits)| waits.then_some(awaits))
    }

    /// Only what the row of the job in the list of jobs shows.
    pub(crate) fn row(self) -> RowLook {
        let awaits = self.awaits();
        let (phase, pace, current) = match self.stage {
            Seen::Waiting => (Phase::Waiting, None, String::new()),
            Seen::Scanning { .. } => (Phase::Counting, None, String::new()),
            Seen::Comparing { .. } => (Phase::Comparing, None, self.from),
            Seen::Recursive { .. } => (Phase::Recursive, None, self.from),
            Seen::Working { tenths, data, .. } => (
                Phase::Working { tenths },
                data.and_then(|data| data.pace),
                self.from,
            ),
        };
        RowLook {
            aborting: self.aborting,
            awaits,
            phase,
            speed: pace.and_then(|pace| pace.speed).map(Size::of_speed),
            left: pace.and_then(|pace| pace.left),
            current,
        }
    }
}

/// What the row of a job in the list of jobs shows, before it is put in words: less than its
/// window, so that a report which changes only the window does not draw the list.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct RowLook {
    aborting: bool,
    awaits: Option<Awaits>,
    phase: Phase,
    /// The speed, in bytes a second, and the time left, for jobs that move data, once known.
    speed: Option<Size>,
    left: Option<Duration>,
    /// The entry at hand, while it works.
    current: String,
}

/// How far a job is, as its row in the list of jobs says.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Phase {
    Waiting,
    Counting,
    Comparing,
    Recursive,
    Working { tenths: u32 },
}

/// What a job waits for beyond its work, which stands out, the most pressing first.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) enum Awaits {
    /// A host it works on, whose connection was lost.
    Host,
    /// The SFTP server of a host it works on, which says nothing.
    Server,
    /// The answer to a question: a failure, or a taken name.
    Answer,
    /// Resume, after Pause.
    Resume,
}

impl Awaits {
    /// Its name for the messages that choose their words by it, as the list of jobs words its
    /// state.
    pub(crate) fn key(self) -> &'static str {
        match self {
            Self::Host => "away",
            Self::Server => "quiet",
            Self::Answer => "asking",
            Self::Resume => "paused",
        }
    }
}

/// What the window of a job that counts bytes shows of them.
#[derive(Debug, Clone, Copy, PartialEq)]
struct Data {
    done: Size,
    total: Size,
    /// For a job whose bytes tell its pace.
    pace: Option<Pace>,
}

/// What tells how far a job is and how fast it goes, and whether it has a gauge of the file at
/// hand.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Measure {
    /// Its bytes, where it counts any; else its entries. A file takes as long as its bytes, so
    /// the file at hand has a gauge of its own among more than one.
    Bytes,
    /// Its entries alone, though it counts bytes: removing a file takes as long whatever its
    /// size.
    Entries,
    /// Permissions change during the walk, so only the entries already processed are known.
    Recursive,
}

/// How fast a job or its file at hand goes, and the time left, once known.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub(crate) struct Pace {
    speed: Option<f64>,
    left: Option<Duration>,
}

impl Pace {
    /// With its time left in the whole seconds it reads.
    fn as_read(self) -> Self {
        Self {
            left: (self.left).map(|left| Duration::from_secs(whole_seconds(left))),
            ..self
        }
    }
}

/// A size in bytes, equal to another that reads the same.
#[derive(Debug, Clone, Copy)]
struct Size(u64);

impl Size {
    /// A speed in bytes a second, in whole bytes, which is all it shows.
    fn of_speed(speed: f64) -> Self {
        #[expect(
            clippy::cast_possible_truncation,
            clippy::cast_sign_loss,
            reason = "a speed is never below nothing, nor near 2^64 bytes a second"
        )]
        let bytes = speed.round() as u64;
        Self(bytes)
    }

    fn key(self) -> (usize, usize, u64) {
        #[expect(
            clippy::cast_precision_loss,
            reason = "sizes stay far below 2^52, where `f64` would round them"
        )]
        cells::short_size_key(self.0 as f64)
    }
}

impl PartialEq for Size {
    fn eq(&self, other: &Self) -> bool {
        self.key() == other.key()
    }
}

impl Eq for Size {}

/// How the state of a job in the list of jobs stands out.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Shade {
    /// It works, or counts.
    Plain,
    /// It does nothing, and asks nothing of the user: it waits its turn, or it aborts.
    Faint,
    /// It waits for the user or for a host: a question, a pause, a host lost or quiet.
    Warning,
}

/// How far a job is, for the list of jobs.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Summary {
    /// In a word or a percentage.
    pub(crate) state: String,
    pub(crate) shade: Shade,
    /// The speed and the time left, for jobs that move data, each once it is known; otherwise
    /// empty.
    pub(crate) speed: String,
    pub(crate) left: String,
    /// The entry at hand.
    pub(crate) current: String,
}

/// The progress dialog of a job. By default, Enter sends the job to the background.
#[derive(Debug)]
#[expect(
    clippy::struct_excessive_bools,
    reason = "each tells a thing of its own about the job, not one state"
)]
pub(crate) struct JobView {
    title: String,
    /// What the job does, such as `Deleting`.
    doing: String,
    /// Where a copy goes: from the directory of its sources, to its target.
    route: Option<(String, String)>,
    measure: Measure,
    stage: Stage,
    aborting: bool,
    /// Pause holds it, since then, until Resume.
    paused: Option<Instant>,
    /// Its window stays in front, with a single button to stop the job.
    front: bool,
    /// The host it waits for, whose connection was lost.
    away: Option<String>,
    /// A host it works on whose SFTP server has said nothing since then while requests wait.
    quiet: Option<(String, Instant)>,
    /// The job waits for an answer to a question.
    asking: bool,
    /// The gauge of the file at hand shows, from its first report of work on once it has
    /// counted more than one file: for one it would be the gauge of the job.
    files: bool,
    /// The time it worked, for its speed and its time left; it stands while the job counts.
    clock: Stopwatch,
    /// The time it counted what to do, which its time shows with that of its work. It stands as
    /// `clock` does: while the job asks, and while Pause holds it.
    counted: Stopwatch,
    samples: Samples,
    /// The file at hand, with data to move.
    file_start: Option<FileStart>,
    forecast: Forecast,
    /// The speed and the time left change with the second that the time shows, rather than
    /// with every frame.
    held: Cell<Option<Held>>,
    /// Its lines, each one row, and its buttons; the lines follow the job as it draws: what it
    /// does, the entry at hand, and for a copy `to` and where it puts it, then the gauge of the
    /// file at hand and the line under it, which take no row until they show, a line across,
    /// the gauge of the job, the line under it, and the counts with what it skipped and the time
    /// against the right side, under the times left.
    dialog: Dialog,
    /// The shine crosses the gauge while the total is unknown.
    wait: Wait,
}

impl JobView {
    pub(crate) fn new(title: String, doing: String) -> Self {
        let dialog = job_dialog(&title, 2);
        Self {
            title,
            doing,
            route: None,
            measure: Measure::Bytes,
            stage: Stage::Scanning(Found::default()),
            aborting: false,
            paused: None,
            front: false,
            away: None,
            quiet: None,
            asking: false,
            files: false,
            clock: Stopwatch::default(),
            counted: Stopwatch::default(),
            samples: Samples::default(),
            file_start: None,
            forecast: Forecast::default(),
            held: Cell::default(),
            dialog,
            wait: Wait::default(),
        }
    }

    /// Shows where a copy goes: each entry `to` where it puts it, and until the first, the
    /// directory of its sources, `from`, and its target.
    pub(crate) fn between(mut self, from: String, to: String) -> Self {
        self.dialog = job_dialog(&self.title, 4);
        self.route = Some((from, to));
        self
    }

    /// Has its gauge follow the entries, with no speed nor time left, though it counts bytes,
    /// for a job whose bytes do not tell how long it takes, as removing files.
    pub(crate) fn paced_by_entries(mut self) -> Self {
        self.measure = Measure::Entries;
        self
    }

    /// Shows the files and directories processed so far, without counting the tree first.
    pub(crate) fn recursive(mut self) -> Self {
        self.measure = Measure::Recursive;
        self
    }

    /// Leaves Abort the only button, for a job that must stay in front.
    pub(crate) fn keep_in_front(&mut self) {
        self.front = true;
        self.update_buttons();
    }

    /// Its buttons: Abort alone in front; else Send to background, Pause or Resume
    /// ([`pause_button`](Self::pause_button)), and Abort.
    fn update_buttons(&mut self) {
        let buttons = [
            (!self.front).then_some(Button::Background.enabled()),
            self.pause_button().map(Button::enabled),
            Some(self.abort_button()),
        ];
        self.dialog
            .set_button_states(buttons.into_iter().flatten().collect(), 0);
    }

    pub(crate) fn abort_button(&self) -> ButtonState {
        if self.aborting {
            Button::Abort.disabled()
        } else {
            Button::Abort.enabled()
        }
    }

    /// Resume while paused, else Pause. Directory comparisons cannot be paused.
    pub(crate) fn pause_button(&self) -> Option<Button> {
        if self.front || self.aborting || matches!(self.stage, Stage::Comparing { .. }) {
            None
        } else if self.paused.is_some() {
            Some(Button::Resume)
        } else {
            Some(Button::Pause)
        }
    }

    /// The job waits its turn.
    pub(crate) fn wait(&mut self) {
        self.stage = Stage::Waiting;
    }

    /// The same dialog and clock serve every pair, including its downloads.
    pub(crate) fn comparing(&mut self, activity: String, current: String, counts: String) {
        let first = !matches!(self.stage, Stage::Comparing { .. });
        self.doing = activity;
        self.stage = Stage::Comparing { current, counts };
        if first {
            self.update_buttons();
            self.go_on(Instant::now());
        }
    }

    /// The job counts what to do, what it `found` so far, as it has since `now`, and its time
    /// runs. Counting after some work, as a move does before it copies what it could not rename,
    /// is no work of what follows, which has totals of its own: the speed and the time left start
    /// over, and the clock of its work stands while it counts, as it does before the first
    /// report.
    pub(crate) fn scanning(&mut self, found: Found, now: Instant) {
        if matches!(self.stage, Stage::Working { .. }) {
            self.clock.stop(now);
            self.samples = Samples::default();
            self.file_start = None;
            self.forecast = Forecast::default();
            self.held.set(None);
        }
        self.stage = Stage::Scanning(found);
        if !self.asking && self.paused.is_none() {
            self.go_on(now);
        }
    }

    /// The job is at `current`, which a copy puts at `target`, both shown as given, with
    /// `counts` behind it, as it was at `now`, when it made the report, however long ago. Its
    /// clock starts with the first of these, after the waiting and the counting.
    pub(crate) fn working(
        &mut self,
        current: String,
        target: Option<String>,
        counts: Counts,
        now: Instant,
    ) {
        self.stage = Stage::Working {
            current,
            target,
            counts,
        };
        self.passed(counts, now);
    }

    /// The job had `counts` behind it at `now`, as a report said that a later one of the same
    /// batch follows: it counts for the speed and the time left, as [`working`](Self::working)
    /// does, but the window shows the last.
    pub(crate) fn passed(&mut self, counts: Counts, now: Instant) {
        self.counted.stop(now);
        if !self.asking && self.paused.is_none() {
            self.clock.start(now);
        }
        if self.measure == Measure::Recursive {
            return;
        }
        let at = self.clock.elapsed(now);
        if let Some(held) = self.held.get().filter(|held| held.at > at + LATE) {
            self.held.set(Some(Held { late: true, ..held }));
        }
        // Not while it cannot tell its files from its directories, as a move that renames.
        let files = (counts.dirs).map(|dirs| counts.total.saturating_sub(dirs.total));
        self.files |= self.measure == Measure::Bytes && files.is_some_and(|files| files > 1);
        self.forecast.note(at, &counts);
        // In the time it worked, so that its speed after standing still goes on from where it
        // was, rather than from what the stall left of it.
        let worked = self.forecast.worked(at);
        self.samples.note(worked, counts.bytes_copied);
        self.note_file(counts, at, worked);
    }

    /// The file at hand had `counts` behind it once the job had worked `at`, `worked` as its
    /// pace counts it. One it came to, or started over as a retry does, starts its speed over.
    fn note_file(&mut self, counts: Counts, at: Duration, worked: Duration) {
        let Some(file) = counts.file else {
            self.file_start = None;
            return;
        };
        let same = (self.file_start.as_ref())
            .is_some_and(|start| start.key.0 == counts.done && file.done >= start.done);
        let start = match &mut self.file_start {
            Some(start) if same => start,
            start => start.insert(FileStart {
                key: (counts.done, at),
                done: file.done,
                samples: Samples::default(),
            }),
        };
        start.done = file.done;
        start.samples.note(worked, file.done);
    }

    /// The job asked a question at `now` and waits for the answer: its clock stands, however
    /// long the question stays open or waits behind other dialogs.
    pub(crate) fn ask(&mut self, now: Instant) {
        self.asking = true;
        self.clock.stop(now);
        self.counted.stop(now);
        self.forecast.asked();
    }

    /// The job asked at `now` what to do about a failure, as [`ask`](Self::ask) does: what it
    /// did since its last report, and does once answered until its work goes on, is no pace of
    /// that work for the time left.
    pub(crate) fn failed(&mut self, now: Instant) {
        self.ask(now);
        self.forecast.failed();
    }

    /// The question was answered, and the job goes on, unless Pause holds it.
    pub(crate) fn answered(&mut self, now: Instant) {
        self.asking = false;
        if self.paused.is_none() {
            self.go_on(now);
        }
    }

    /// Pause holds the job at `now`, if `paused`, and its clock stands, as while it asks; Resume
    /// lets both go on. Each button takes the place of the other.
    pub(crate) fn pause(&mut self, paused: bool, now: Instant) {
        if paused {
            self.paused.get_or_insert(now);
            self.clock.stop(now);
            self.counted.stop(now);
            self.forecast.asked();
        } else {
            self.paused = None;
            if !self.asking {
                self.go_on(now);
            }
        }
        self.update_buttons();
    }

    /// Its time goes on at `now`: that of its work as it works, that of its counting as it
    /// counts.
    fn go_on(&mut self, now: Instant) {
        match self.stage {
            Stage::Working { .. } | Stage::Comparing { .. } => self.clock.start(now),
            Stage::Scanning(_) => self.counted.start(now),
            Stage::Waiting => {}
        }
    }

    /// Whether the job may have entries after the one it is at.
    pub(crate) fn more(&self) -> bool {
        self.measured()
            .is_none_or(|counts| counts.done + 1 < counts.total)
    }

    /// Whether the job works on one entry alone, which it counted.
    pub(crate) fn single(&self) -> bool {
        self.measured().is_some_and(|counts| counts.total <= 1)
    }

    /// What it waits for at `now` beyond its work, the most pressing, unless it aborts.
    pub(crate) fn awaits(&self, now: Instant) -> Option<Awaits> {
        self.look(now).awaits()
    }

    /// Whether its time runs, so that what shows it needs drawing as time passes.
    pub(crate) fn ticking(&self) -> bool {
        self.clock.running() || self.counted.running()
    }

    /// The time it has taken at `now`, counting what to do and at work; not while it waited its
    /// turn, nor while it asked or Pause held it.
    fn time(&self, now: Instant) -> Duration {
        self.clock.elapsed(now) + self.counted.elapsed(now)
    }

    /// When the second that its time shows changes next after `now`, and with it the speed
    /// and the time left, while its time runs; or the second of the silence of a host, or of
    /// the pause, while it shows one.
    pub(crate) fn next_tick(&self, now: Instant) -> Option<Instant> {
        let clock = (self.ticking()).then(|| next_second(self.time(now), now));
        let since = |since: Instant| next_second(now.saturating_duration_since(since), now);
        let quiet = (self.quiet.as_ref()).map(|&(_, at)| since(at));
        let paused = self.paused.map(since);
        clock.into_iter().chain(quiet).chain(paused).min()
    }

    /// The shine crosses the gauge while the total is unknown. A pause or stop leaves it still.
    pub(crate) fn shining(&self) -> Option<&Wait> {
        let shine = self.measure == Measure::Recursive || self.measured().is_none();
        (!self.aborting && self.paused.is_none() && shine).then_some(&self.wait)
    }

    /// The counts of a job that knows its totals.
    fn measured(&self) -> Option<&Counts> {
        match &self.stage {
            Stage::Working { counts, .. }
                if self.measure != Measure::Recursive || counts.total > 0 =>
            {
                Some(counts)
            }
            _ => None,
        }
    }

    /// Whether its bytes tell how far it is and how fast it goes: it counts some, and its pace
    /// does not follow its entries alone.
    fn paced(&self, counts: &Counts) -> bool {
        counts.bytes_total > 0 && self.measure == Measure::Bytes
    }

    /// How far the job is, from 0 to 1: by bytes if they tell its pace, else by entries.
    pub(crate) fn ratio(&self) -> f64 {
        match self.measured() {
            None => 0.0,
            Some(counts) if self.paced(counts) => ratio(counts.bytes_done, counts.bytes_total),
            Some(counts) => ratio(counts.done, counts.total),
        }
    }

    /// The time and speed at `now`, while the job works.
    #[cfg(test)]
    fn timing(&self, now: Instant) -> Option<Timing> {
        match &self.stage {
            Stage::Working { counts, .. } => Some(self.timing_of(counts, now)),
            Stage::Waiting | Stage::Scanning(_) | Stage::Comparing { .. } => None,
        }
    }

    /// The time and speed at `now` of the job at work with `counts` behind it. The speed and
    /// the time left are those of the first call in the second that the time shows, or the
    /// first since a report taken late (`working`).
    fn timing_of(&self, counts: &Counts, now: Instant) -> Timing {
        let elapsed = self.clock.elapsed(now);
        let second = whole_seconds(self.time(now));
        // Those of a file the job has left are no file's at hand.
        let file = self.file_start.as_ref().map(|start| start.key);
        let held = match self.held.get() {
            Some(held)
                if held.second == second
                    && !held.late
                    && held.file.map(|file| file.key) == file =>
            {
                held
            }
            _ => {
                let held = self.measure(counts, elapsed, second);
                self.held.set(Some(held));
                held
            }
        };
        Timing {
            elapsed,
            speed: held.speed,
            left: held.left.map(|left| left.shown),
            file: held.file.map(|file| Pace {
                speed: file.speed,
                left: file.left.map(|left| left.shown),
            }),
        }
    }

    /// What its window shows at `now`.
    pub(crate) fn look(&self, now: Instant) -> Look {
        let setbacks = match &self.stage {
            Stage::Waiting | Stage::Comparing { .. } => Setbacks::default(),
            Stage::Scanning(found) => found.setbacks,
            Stage::Working { counts, .. } => counts.setbacks,
        };
        let mut file_pace = None;
        let second = whole_seconds(self.time(now));
        let recursive = |done, dirs| Seen::Recursive { done, dirs, second };
        let stage = match &self.stage {
            Stage::Waiting => Seen::Waiting,
            Stage::Comparing { counts, .. } => Seen::Comparing {
                activity: self.doing.clone(),
                counts: counts.clone(),
                second,
            },
            // Every job starts here, including one just released from the queue.
            Stage::Scanning(_) if self.measure == Measure::Recursive => recursive(0, 0),
            &Stage::Scanning(found) => Seen::Scanning {
                items: found.items,
                dirs: found.dirs,
                bytes: Size(found.bytes),
                second,
            },
            Stage::Working { counts, .. } if self.measure == Measure::Recursive => {
                recursive(counts.done, counts.dirs.map_or_default(|dirs| dirs.done))
            }
            Stage::Working { counts, .. } => {
                let timing = self.timing_of(counts, now);
                file_pace = timing.file.map(Pace::as_read);
                let pace = self.paced(counts).then_some(
                    Pace {
                        speed: timing.speed,
                        left: timing.left,
                    }
                    .as_read(),
                );
                let data = (counts.bytes_total > 0).then_some(Data {
                    done: Size(counts.bytes_done),
                    total: Size(counts.bytes_total),
                    pace,
                });
                Seen::Working {
                    done: counts.done,
                    total: counts.total,
                    dirs: counts.dirs,
                    tenths: tenths(self.ratio()),
                    second,
                    data,
                }
            }
        };
        let quiet = (self.quiet.as_ref()).map(|(host, since)| {
            let seconds = whole_seconds(now.saturating_duration_since(*since));
            (host.clone(), seconds)
        });
        let paused = (self.paused).map(|since| whole_seconds(now.saturating_duration_since(since)));
        let route = self.route.as_ref();
        let (from, to) = match &self.stage {
            Stage::Comparing { current, .. } => (current.clone(), None),
            Stage::Working {
                current, target, ..
            } => (
                current.clone(),
                route.map(|(_, to)| target.as_ref().unwrap_or(to).clone()),
            ),
            Stage::Waiting | Stage::Scanning(_) => (
                route.map_or_default(|(from, _)| from.clone()),
                route.map(|(_, to)| to.clone()),
            ),
        };
        let file = self.files.then(|| match &self.stage {
            Stage::Working { counts, .. } => match counts.file {
                Some(file) if file.total > 0 => FileGauge::Data {
                    tenths: tenths(ratio(file.done, file.total)),
                    done: Size(file.done),
                    total: Size(file.total),
                    pace: file_pace.unwrap_or_default(),
                },
                Some(_) => FileGauge::Empty,
                None => FileGauge::Idle,
            },
            Stage::Waiting | Stage::Scanning(_) | Stage::Comparing { .. } => FileGauge::Idle,
        });
        Look {
            aborting: self.aborting,
            paused,
            asking: self.asking,
            away: self.away.clone(),
            quiet,
            stage,
            from,
            to,
            file,
            setbacks,
        }
    }

    /// The speed and the time left after `elapsed` of work, in its `second`, with `counts`
    /// behind it. The time left is unknown until its forecasts have agreed, or the job has done
    /// [`ETA_SETTLE_MAX`] of work that tells the pace ([`Forecast::shows`]). It counts down from
    /// that of an earlier second, the one it counted down from if worked out again within the
    /// same second.
    fn measure(&self, counts: &Counts, elapsed: Duration, second: u64) -> Held {
        let before = match self.held.get() {
            Some(held) if held.second == second => held.before,
            Some(held) => held.left.map(|left| (held.second, left)),
            None => None,
        };
        // Since the job first reported, or reported again after counting.
        let worked = elapsed.saturating_sub(self.forecast.began().unwrap_or_default());
        let (speed, left) = if self.paced(counts) && worked >= SETTLED {
            // Unknown while the job stands still, as the time left is, and while a host it
            // works on says nothing; it stays as it was meanwhile (ADR 0100).
            let quiet = self.quiet.is_some();
            // As of the last report, so that it stays between reports rather than fall.
            let reported = self.forecast.seen.unwrap_or(elapsed);
            let speed = (self.samples)
                .speed(self.forecast.worked(reported), counts.bytes_copied)
                .filter(|_| !quiet && !self.forecast.stands(elapsed));
            let shows = self.forecast.shows() && !quiet;
            let left = self
                .forecast
                .left(elapsed, counts)
                .filter(|_| shows)
                .map(|forecast| count_down(before, second, forecast));
            (speed, left)
        } else {
            (None, None)
        };
        Held {
            second,
            at: elapsed,
            speed,
            left,
            before,
            file: self.measure_file(counts, elapsed, second),
            late: false,
        }
    }

    /// The speed and the time left of the file at hand after `elapsed` of work, in its `second`,
    /// with `counts` behind the job, as [`measure`](Self::measure) works out those of the job:
    /// its speed over the last [`RECENT`] of the work on it, once it has [`SETTLED`]; its time
    /// left, what is left of it at that speed, counted down from that of an earlier second.
    fn measure_file(&self, counts: &Counts, elapsed: Duration, second: u64) -> Option<FileHeld> {
        let start = self.file_start.as_ref()?;
        let held = self.held.get();
        let before = match held.and_then(|held| held.file.map(|file| (held.second, file))) {
            Some((then, file)) if file.key == start.key && then == second => file.before,
            Some((then, file)) if file.key == start.key => file.left.map(|left| (then, left)),
            _ => None,
        };
        let settled = elapsed.saturating_sub(start.key.1) >= SETTLED;
        let speed = if self.paced(counts) && settled {
            let reported = self.forecast.seen.unwrap_or(elapsed);
            (start.samples)
                .speed(self.forecast.worked(reported), start.done)
                .filter(|_| self.quiet.is_none() && !self.forecast.stands(elapsed))
        } else {
            None
        };
        let left = (speed.filter(|&speed| speed > 0.0))
            .zip(counts.file)
            .map(|(speed, file)| {
                let forecast = seconds(float(file.total.saturating_sub(file.done)) / speed);
                count_down(before, second, forecast)
            });
        Some(FileHeld {
            key: start.key,
            speed,
            left,
            before,
        })
    }

    /// What the job does, such as `Copy`.
    pub(crate) fn title(&self) -> &str {
        &self.title
    }

    /// How far the job is at `now`, for the list of jobs.
    pub(crate) fn summary(&self, now: Instant) -> Summary {
        let row = self.look(now).row();
        let (state, shade) = match (row.awaits, row.phase) {
            _ if row.aborting => (fl!("jobs-state-aborting"), Shade::Faint),
            (Some(awaits), _) => (awaits_state(awaits), Shade::Warning),
            (None, Phase::Waiting) => (fl!("jobs-state-waiting"), Shade::Faint),
            (None, Phase::Counting) => (fl!("jobs-state-counting"), Shade::Plain),
            (None, Phase::Comparing) => (fl!("diff-comparing"), Shade::Plain),
            (None, Phase::Recursive) => (self.doing.clone(), Shade::Plain),
            (None, Phase::Working { tenths }) => (
                fl!("job-percent", percent = in_percent(tenths)),
                Shade::Plain,
            ),
        };
        let speed = row.speed.map_or_default(speed_text);
        let left = row
            .left
            .map_or_default(|left| fl!("jobs-left", left = duration(left)));
        Summary {
            state,
            shade,
            speed,
            left,
            current: row.current,
        }
    }

    /// Whether it moves data, so that its row in the list of jobs shows the speed and the time
    /// left, which change as time passes.
    pub(crate) fn moves_data(&self) -> bool {
        matches!(&self.stage, Stage::Working { counts, .. } if self.paced(counts))
    }

    /// Alt+b can hide the dialog with Abort focused. Enter after `f j` should hide it again.
    pub(crate) fn focus_background(&mut self) {
        self.dialog.focus_default();
    }

    /// Takes a key as its dialog does: Enter or Space presses the button with the focus, the
    /// arrows, Tab, `g g`, and `G` move the focus, and Alt and a button's letter press it; Esc
    /// is Abort, as in mc. The button pressed, if any.
    pub(crate) fn handle(&mut self, typed: Typed) -> Option<Button> {
        match self.dialog.handle_typed(typed, &mut Registers::default()) {
            DialogEvent::Pressed(Button::StopAndRecover) | DialogEvent::Cancelled => {
                (!self.aborting).then_some(Button::Abort)
            }
            DialogEvent::Pressed(button) => Some(button),
            DialogEvent::Pending | DialogEvent::Opened(_) => None,
        }
    }

    /// Takes a press of the mouse, where the window was drawn last: a click on a button
    /// returns Enter, which presses it.
    pub(crate) fn pointer(&mut self, pointer: Pointer) -> Option<Action> {
        match self.dialog.pointer(pointer) {
            DialogEvent::Pressed(_) => Some(Action::Confirm),
            DialogEvent::Pending | DialogEvent::Opened(_) | DialogEvent::Cancelled => None,
        }
    }

    /// The job waits for `host`, shown as given, whose connection was lost; `None` once it
    /// goes on.
    pub(crate) fn away(&mut self, host: Option<String>) {
        self.away = host;
    }

    /// The SFTP server of `host`, shown as given, a host the job works on, has said nothing
    /// since `since` while requests wait; `None` once it speaks (ADR 0099). An F4 upload offers
    /// recovery while it waits.
    pub(crate) fn quiet(&mut self, quiet: Option<(String, Instant)>, upload: bool) {
        if self.front && upload && !self.aborting && self.quiet.is_some() != quiet.is_some() {
            let button = if quiet.is_some() {
                Button::StopAndRecover
            } else {
                Button::Abort
            };
            self.dialog.set_buttons(vec![button]);
        }
        self.quiet = quiet;
    }

    /// Shows that the job was asked to stop.
    pub(crate) fn abort(&mut self) {
        self.aborting = true;
        self.update_buttons();
    }

    /// Draws the window as it is at `now`; until how far the job is is known, its gauge is a
    /// skeleton, which the shine of `spin` crosses while it is [`shining`](Self::shining).
    pub(crate) fn render(
        &mut self,
        frame: &mut Frame<'_>,
        area: Rect,
        theme: &Theme,
        (now, spin): (Instant, &Spin),
    ) {
        let look = self.look(now);
        let (gauges, time) = gauges(&look);
        // Nothing is known of a job that waits its turn: its counts take no row.
        let (doing, count) = match look.stage {
            Seen::Waiting => (Text::Faint(fl!("job-waiting")), NO_ROW),
            Seen::Comparing {
                activity, counts, ..
            } => (
                Text::Line(activity),
                counts_line(vec![counts], look.setbacks, time),
            ),
            Seen::Scanning { items, dirs, .. } => {
                let parts = found_parts(items, dirs);
                let count = counts_line(parts, look.setbacks, time);
                (Text::Line(fl!("job-scanning")), count)
            }
            Seen::Recursive { done, dirs, .. } => (
                Text::Line(self.doing.clone()),
                counts_line(found_parts(done, dirs), look.setbacks, time),
            ),
            Seen::Working {
                done, total, dirs, ..
            } => {
                let parts = count_parts((done, total), dirs);
                let count = counts_line(parts, look.setbacks, time);
                (Text::Line(self.doing.clone()), count)
            }
        };
        // What is wrong with a host stands out in a warning, and a pause in a callout of its
        // own; what does nothing and asks nothing is faint, as in the list of jobs.
        let doing = match (&look.away, &look.quiet, look.paused) {
            _ if look.aborting => Text::Faint(fl!("job-aborting")),
            (Some(host), ..) => {
                Text::Callout(Callout::Warning, fl!("job-away", host = host.as_str()))
            }
            (None, Some((host, seconds)), _) => {
                let time = duration(Duration::from_secs(*seconds));
                let text = fl!("job-quiet", host = host.as_str(), time = time);
                Text::Callout(Callout::Warning, text)
            }
            (None, None, Some(seconds)) => {
                let time = duration(Duration::from_secs(seconds));
                Text::Callout(Callout::Info, fl!("job-paused", time = time))
            }
            (None, None, None) => doing,
        };
        let mut lines = vec![doing, Text::Line(look.from)];
        if let Some(to) = look.to {
            lines.extend([Text::Line(fl!("job-to")), Text::Line(to)]);
        }
        lines.extend(gauges);
        lines.push(count);
        for (index, text) in lines.into_iter().enumerate() {
            self.dialog.replace_text(index, text);
        }
        // A stop leaves it still: nothing more is to come.
        let shine = self.shining().and_then(|wait| spin.shine(wait));
        self.dialog.render_shining(frame, area, theme, shine);
    }
}

/// A line of the window that takes no row, as the gauge of the file at hand until it shows: a
/// text that wraps into no lines.
const NO_ROW: Text = Text::Wrap(String::new());

/// The window of a job titled `title`, with `top` lines over its gauges: the gauge of the file
/// at hand and the line under it, which take no row until they show, a line across, the gauge
/// of the job, the line under it, and its counts, which take no row while it waits its turn.
fn job_dialog(title: &str, top: usize) -> Dialog {
    let buttons = vec![Button::Background, Button::Pause, Button::Abort];
    let line = || Text::Line(String::new());
    let dialog = Dialog::question(title, "", buttons, 0, Tone::Plain);
    (0..top)
        .fold(dialog, |dialog, _| dialog.with_text(line()))
        .with_text(NO_ROW)
        .with_text(NO_ROW)
        .with_line()
        .with_text(Text::Gauge {
            fill: None,
            still: false,
        })
        .with_text(NO_ROW)
        .with_text(NO_ROW)
}

/// The gauges of the file at hand and of the job, each with the line under it, as `look` has
/// them, and the time of the job, which its counts end with ([`under_gauges`]); a paused job's
/// stand still, faint. While the job waits its turn, its gauge alone, across the whole width.
/// As it counts, the size it found under its gauge, where its bytes will be. At work, the bytes
/// of each, done of all, under it: those of the job, of nothing for a job of empty files, none
/// while a move renames what it was given, whose sizes it learns only for what it copies; of
/// the file, of nothing for an empty one, and none for a directory or a symlink. For a job that
/// goes by its bytes, the speed and the time left of each follow its bytes, a file's as it has
/// data to move.
fn gauges(look: &Look) -> ([Text; 4], String) {
    let paused = look.paused.is_some();
    let sizes =
        |done: u64, total: u64| fl!("pair", first = short_size(done), second = short_size(total));
    let (second, job_line, job_fill) = match &look.stage {
        Seen::Waiting => (None, None, None),
        Seen::Comparing { second, .. } | Seen::Recursive { second, .. } => {
            (Some(*second), None, None)
        }
        &Seen::Scanning { bytes, second, .. } => {
            (Some(second), Some((short_size(bytes.0), None)), None)
        }
        Seen::Working {
            dirs,
            data,
            second,
            tenths,
            ..
        } => {
            let job = match data {
                Some(data) => Some((sizes(data.done.0, data.total.0), data.pace)),
                None if dirs.is_none() => None,
                None => Some((sizes(0, 0), None)),
            };
            (Some(*second), job, Some((u64::from(*tenths), 1000)))
        }
    };
    let file_line = look.file.map(|file| match file {
        FileGauge::Data {
            done, total, pace, ..
        } => (sizes(done.0, total.0), Some(pace)),
        FileGauge::Empty => (sizes(0, 0), None),
        FileGauge::Idle => (String::new(), None),
    });
    let time = second.map(Duration::from_secs);
    let ([file_line, job_line], time) = under_gauges([file_line, job_line], time, paused);
    // Nothing to measure in the file stands still too.
    let file = look.file.map_or(NO_ROW, |file| {
        let known = match file {
            FileGauge::Data { tenths, .. } => Some((u64::from(tenths), 1000)),
            FileGauge::Empty | FileGauge::Idle => None,
        };
        Text::Gauge {
            fill: known,
            still: paused || known.is_none(),
        }
    });
    let job = Text::Gauge {
        fill: job_fill,
        still: paused && job_fill.is_some(),
    };
    ([file, file_line, job, job_line], time)
}

/// Files and directories so far, while counting or working without a total.
fn found_parts(items: u64, dirs: u64) -> Vec<String> {
    let files = items.saturating_sub(dirs);
    vec![
        fl!("job-found-files", count = files),
        fl!("job-found-dirs", count = dirs),
    ]
}

/// How far a working job is: its files and its directories done of all, or its entries while it
/// cannot tell them apart. Its bytes go under its gauge.
fn count_parts((done, total): (u64, u64), dirs: Option<noc_ops::Tally>) -> Vec<String> {
    let Some(dirs) = dirs else {
        return vec![fl!("pair", first = done, second = total)];
    };
    let files = total.saturating_sub(dirs.total);
    let done = done.saturating_sub(dirs.done);
    let files = fl!("pair", first = done, second = files);
    let dirs = fl!("pair", first = dirs.done, second = dirs.total);
    vec![
        fl!("job-files", count = files),
        fl!("job-dirs", count = dirs),
    ]
}

/// The line of a job's counts: `parts`, then what it left so far, each kind once there is some,
/// and its `time` against the right side. The number of the entries it skipped is in the color
/// of what warns, and that of its failures in the color of errors.
fn counts_line(parts: Vec<String>, setbacks: Setbacks, time: String) -> Text {
    let left = [
        (
            fl!("job-skipped", count = setbacks.skipped),
            setbacks.skipped,
            Tone::Warning,
        ),
        (
            fl!("job-errors", count = setbacks.errors),
            setbacks.errors,
            Tone::Error,
        ),
    ];
    let left = left.into_iter().filter(|&(_, count, _)| count > 0);
    let parts = parts.into_iter().map(|part| (part, 0, Tone::Plain));
    // The blanks that job-parts puts between two parts.
    let gap = fl!("job-parts", first = "", second = "");
    let formats = noc_locale::current();
    let mut spans = Vec::new();
    for (part, count, tone) in parts.chain(left) {
        if !spans.is_empty() {
            spans.push((gap.clone(), Tone::Plain));
        }
        let number = formats.integer(count);
        match part.rfind(&number).filter(|_| count > 0) {
            Some(at) => {
                let after = part[at + number.len()..].to_owned();
                spans.push((part[..at].to_owned(), Tone::Plain));
                spans.extend([(number, tone), (after, Tone::Plain)]);
            }
            None => spans.push((part, Tone::Plain)),
        }
    }
    Text::Spans {
        parts: spans,
        right: time,
        faint: false,
    }
}

/// The word of the list of jobs for what a job waits for.
fn awaits_state(awaits: Awaits) -> String {
    match awaits {
        Awaits::Host => fl!("jobs-state-away"),
        Awaits::Server => fl!("jobs-state-quiet"),
        Awaits::Answer => fl!("jobs-state-asking"),
        Awaits::Resume => fl!("jobs-state-paused"),
    }
}

/// The lines under gauges in rows, faint if `faint`, and the `time` a job has worked under
/// them, as its counts end with it; a row with no line takes none. Each line has the amount of
/// its row against the left side, such as its bytes done of all; for a row with a pace, its
/// speed after room for the widest pair of sizes, so that it stays in place, and its time left
/// against the right side. The times left and the time stand in a column, right-aligned in room
/// for the widest, so that their colons line up.
pub(crate) fn under_gauges<const N: usize>(
    rows: [Option<(String, Option<Pace>)>; N],
    time: Option<Duration>,
    faint: bool,
) -> ([Text; N], String) {
    let left_of = |pace: Pace| pace.left.map_or_else(|| fl!("job-unknown-time"), duration);
    let time = time.map(duration);
    let lefts = (rows.iter().flatten()).filter_map(|&(_, pace)| pace.map(left_of));
    let room = (lefts.chain(time.clone()))
        .map(|text| cells::width(&text))
        .max()
        .unwrap_or(0);
    let column = |text: &str| {
        let blanks = room.saturating_sub(cells::width(text));
        format!("{}{text}", " ".repeat(blanks))
    };
    // The blanks that job-parts puts between two parts.
    let gap = cells::width(&fl!("job-parts", first = "", second = ""));
    let pairs = cells::PairColumns::widest_sizes(&noc_locale::current()).width() + gap;
    let line = |parts: Vec<String>, right| Text::Spans {
        parts: parts.into_iter().map(|part| (part, Tone::Plain)).collect(),
        right,
        faint,
    };
    let lines = rows.map(|row| {
        let Some((amount, pace)) = row else {
            return NO_ROW;
        };
        let Some(pace) = pace else {
            return line(vec![amount], String::new());
        };
        let speed = (pace.speed).map_or_else(
            || fl!("job-unknown"),
            |speed| speed_text(Size::of_speed(speed)),
        );
        let blanks = pairs.saturating_sub(cells::width(&amount)).max(gap);
        let parts = vec![
            format!("{amount}{}", " ".repeat(blanks)),
            fl!("job-pace-speed", speed = speed),
        ];
        line(parts, fl!("job-pace-left", left = column(&left_of(pace))))
    });
    let time = time.map_or_default(|time| fl!("job-elapsed", elapsed = column(&time)));
    (lines, time)
}

/// The whole seconds of `duration`, to the nearest, as [`duration`] shows them.
fn whole_seconds(duration: Duration) -> u64 {
    duration
        .as_secs()
        .saturating_add(u64::from(duration.subsec_millis() >= 500))
}

/// When a clock that shows `elapsed` at `now` shows its next second.
fn next_second(elapsed: Duration, now: Instant) -> Instant {
    let next =
        Duration::from_secs(whole_seconds(elapsed)).saturating_add(Duration::from_millis(500));
    now + next.saturating_sub(elapsed)
}

/// The time left to show in `second` by the `forecast`, after the one shown `before`, in an
/// earlier second.
///
/// The time at which the forecast says the job ends is smoothed, each second taking the
/// [`ETA_SMOOTH`] part of the time left as long to follow: a forecast that is right says the
/// same end every second, so its ups and downs even out and it does not lag behind. The one
/// shown before, less the seconds since, shows while it keeps within [`ETA_NEAR`] of the
/// forecast smoothed; else the nearer edge of that band, so that the time left counts down by
/// the clock, follows the forecast without going up and down, and holds still where the
/// forecast does. Beyond [`ETA_SLACK`] from the forecast, it moves halfway there for each second
/// since, and the smoothing starts over from it. The forecast itself without one before, once
/// the count is down to nothing, or [`ETA_JUMP`] times as far from it, either way. It keeps its
/// fraction of a second, which shows rounded.
fn count_down(before: Option<(u64, Left)>, second: u64, forecast: Duration) -> Left {
    let fresh = Left {
        shown: forecast,
        smooth: forecast,
    };
    let Some((then, before)) = before else {
        return fresh;
    };
    let passed = second.saturating_sub(then);
    let counted = before.shown.saturating_sub(Duration::from_secs(passed));
    if counted.is_zero() {
        return fresh;
    }
    let times = i32::try_from(passed).unwrap_or(i32::MAX);
    let (from, to) = (counted.as_secs_f64(), forecast.as_secs_f64());
    if from > ETA_JUMP * to || to > ETA_JUMP * from {
        return fresh;
    }
    if (to - from).abs() > ETA_SLACK * to {
        let left = seconds(to + (from - to) * 0.5_f64.powi(times));
        return Left {
            shown: left,
            smooth: left,
        };
    }
    let lasting = (ETA_SMOOTH * to).clamp(1.0, ETA_SMOOTH_MAX.as_secs_f64());
    let smoothed = before.smooth.as_secs_f64() - float(passed);
    let smooth = to + (smoothed - to) * (1.0 - 1.0 / lasting).powi(times);
    let band = ETA_NEAR * smooth.max(0.0);
    Left {
        shown: seconds(from.clamp(smooth - band, smooth + band)),
        smooth: seconds(smooth),
    }
}

/// A time of so many seconds, none if less, and the longest there is if more.
fn seconds(seconds: f64) -> Duration {
    Duration::try_from_secs_f64(seconds.max(0.0)).unwrap_or(Duration::MAX)
}

/// A duration in whole seconds, as `M:SS`, or `H:MM:SS` from an hour on.
fn duration(duration: Duration) -> String {
    let seconds = whole_seconds(duration);
    let (hours, minutes, seconds) = (seconds / 3600, seconds / 60 % 60, seconds % 60);
    if hours > 0 {
        format!("{hours}:{minutes:02}:{seconds:02}")
    } else {
        format!("{minutes}:{seconds:02}")
    }
}

/// A speed, after a gauge and in the list of jobs: `512B/s`, `1.5M/s`, `480K/s`.
fn speed_text(speed: Size) -> String {
    fl!("job-speed", size = short_size(speed.0))
}

/// The cells of the widest speed, the room of its column.
pub(crate) fn speed_room() -> usize {
    let widest = cells::short_size_width(&noc_locale::current());
    cells::width(&fl!("job-speed", size = "0".repeat(widest)))
}

#[cfg(test)]
mod tests;
