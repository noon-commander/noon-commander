//! The spinner in front of what Noon Commander waits for: dots that turn in one cell, and the
//! shine that crosses the skeletons standing where what it waits for is still to come. A wait
//! shows nothing for its first moment, so that one that ends at once, such as a small local
//! directory, does not flicker. Frames go by the time, not by how often the screen is drawn.

use std::cell::Cell;
use std::time::{Duration, Instant};

use super::glyphs::Spinners;

/// How long a wait goes before its spinner shows.
pub(crate) const DELAY: Duration = Duration::from_millis(150);
/// How long each frame of the dots shows.
pub(crate) const DOTS_FRAME: Duration = Duration::from_millis(80);
/// How long the shine takes to move one cell, so that it goes as fast over every bar, and how
/// long it rests between sweeps.
pub(crate) const SHINE_STEP: Duration = Duration::from_millis(40);
const SHINE_REST: Duration = Duration::from_millis(400);

/// When a wait began: as the first frame that drew it saw it. Its spinner shows [`DELAY`]
/// after that, from its first frame.
#[derive(Debug, Default)]
pub(crate) struct Wait {
    since: Cell<Option<Instant>>,
    /// How much later than [`DELAY`] its spinner shows.
    later: Duration,
    shone: Shone,
}

/// The last frame that drew a shine over a bar, and when the shine moves next after it.
type Shone = Cell<Option<(Instant, Instant)>>;

impl Wait {
    /// A wait whose spinner shows `later` than others, as that of a search that starts that long
    /// after what was typed: quick work after it shows nothing either.
    pub(crate) fn later(later: Duration) -> Self {
        Self {
            later,
            ..Self::default()
        }
    }

    /// When it began, `at` if this is its first frame.
    pub(crate) fn since(&self, at: Instant) -> Instant {
        if let Some(since) = self.since.get() {
            return since;
        }
        self.since.set(Some(at));
        at
    }

    /// When its spinner shows, if a frame drew it.
    pub(crate) fn shows(&self) -> Option<Instant> {
        self.since.get().map(|since| since + DELAY + self.later)
    }

    /// How long its spinner has shown at `at`, which begins it if no frame drew it before;
    /// `None` before it shows.
    fn shown(&self, at: Instant) -> Option<Duration> {
        let since = self.since(at);
        at.checked_duration_since(since)?
            .checked_sub(DELAY + self.later)
    }

    /// When its spinner moves next after the frame drawn at `drawn`: a frame of the dots, or
    /// sooner the next step of a shine that frame drew over a bar. A shine at rest draws at the
    /// pace of the dots, and so do dots alone, until the shine sweeps again.
    pub(crate) fn moves_after(&self, drawn: Instant) -> Instant {
        let dots = drawn + DOTS_FRAME;
        match self.shone.get() {
            Some((shone, next)) if shone >= drawn => next.min(dots),
            _ => dots,
        }
    }
}

/// A shine that sweeps over bars, one cell every [`SHINE_STEP`], resting [`SHINE_REST`]
/// between sweeps: how long it has gone, and, if it is of a wait, the frame it is drawn on and
/// where the wait keeps when it moves next, which it tells as it crosses bars.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Shine<'a> {
    elapsed: Duration,
    tells: Option<(Instant, &'a Shone)>,
}

impl Shine<'_> {
    /// How many cells it has come in its sweep over `cells`; none while it rests.
    pub(crate) fn over(self, cells: u16) -> Option<u16> {
        let step = SHINE_STEP.as_millis();
        let sweep = u128::from(cells) * step;
        let cycle = sweep + SHINE_REST.as_millis();
        let into = self.elapsed.as_millis() % cycle;
        if into < sweep {
            self.moves_in(SHINE_STEP);
            Some(u16::try_from(into / step).unwrap_or(cells))
        } else {
            self.moves_in(Duration::from_millis(
                u64::try_from(cycle - into).unwrap_or(u64::MAX),
            ));
            None
        }
    }

    /// Where it is as it runs to and fro over `cells`, turning at either end without a rest:
    /// the cell from the start.
    pub(crate) fn bounce(self, cells: u16) -> u16 {
        self.moves_in(SHINE_STEP);
        let last = u128::from(cells.saturating_sub(1));
        if last == 0 {
            return 0;
        }
        let step = self.elapsed.as_millis() / SHINE_STEP.as_millis() % (2 * last);
        u16::try_from(if step <= last { step } else { 2 * last - step }).unwrap_or(0)
    }

    /// Tells its wait that it moves `after` its frame, unless another bar of the frame moves it
    /// sooner.
    fn moves_in(self, after: Duration) {
        let Some((at, shone)) = self.tells else {
            return;
        };
        let next = at + after;
        let next = match shone.get() {
            Some((frame, sooner)) if frame == at => sooner.min(next),
            _ => next,
        };
        shone.set(Some((at, next)));
    }
}

impl Shine<'static> {
    /// The shine once it has come `cells` cells, of no wait.
    #[cfg(test)]
    pub(crate) fn after(cells: u32) -> Self {
        Self {
            elapsed: SHINE_STEP * cells,
            tells: None,
        }
    }
}

/// What spinners look like in a frame drawn at a moment.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Spin {
    at: Instant,
    /// When the first frame was drawn, which the dots turn from.
    epoch: Instant,
    /// With `animations.spinners`; otherwise a still mark stands in their place.
    turns: bool,
    glyphs: Spinners,
}

impl Spin {
    pub(crate) fn new(at: Instant, epoch: Instant, turns: bool, glyphs: Spinners) -> Self {
        Self {
            at,
            epoch,
            turns,
            glyphs,
        }
    }

    /// The moment of the frame.
    pub(crate) fn at(&self) -> Instant {
        self.at
    }

    /// The dots of `wait` in one cell, from when they show; `None` while the wait is too young
    /// to show.
    pub(crate) fn wait_dots(&self, wait: &Wait) -> Option<char> {
        Some(self.dots_after(wait.shown(self.at)?))
    }

    /// The dots in one cell, at their frame now, or the still mark.
    pub(crate) fn dots(&self) -> char {
        self.dots_after(self.at.saturating_duration_since(self.epoch))
    }

    /// The shine of `wait`, which sweeps from when its dots show on; none before, or without
    /// `animations.spinners`.
    pub(crate) fn shine<'a>(&self, wait: &'a Wait) -> Option<Shine<'a>> {
        let elapsed = wait.shown(self.at)?;
        if !self.turns {
            return None;
        }
        Some(Shine {
            elapsed,
            tells: Some((self.at, &wait.shone)),
        })
    }

    fn dots_after(&self, elapsed: Duration) -> char {
        if !self.turns {
            return self.glyphs.still;
        }
        let dots = self.glyphs.dots;
        dots.get(frame_of(elapsed, DOTS_FRAME, dots.len()))
            .copied()
            .unwrap_or(self.glyphs.still)
    }
}

/// The frame of `count` that shows `elapsed` after the first, each lasting `length`.
fn frame_of(elapsed: Duration, length: Duration, count: usize) -> usize {
    let frames = elapsed.as_millis() / length.as_millis().max(1);
    usize::try_from(frames % u128::try_from(count.max(1)).unwrap_or(1)).unwrap_or(0)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tui::glyphs::Glyphs;

    fn spin(at: Instant, turns: bool) -> Spin {
        Spin::new(at, at, turns, Glyphs::NERD.spinners)
    }

    #[test]
    fn the_dots_turn_from_the_first_frame() {
        let start = Instant::now();
        let at = |ms| {
            Spin::new(
                start + Duration::from_millis(ms),
                start,
                true,
                Glyphs::NERD.spinners,
            )
        };
        assert_eq!(at(0).dots(), '⠋');
        assert_eq!(at(79).dots(), '⠋');
        assert_eq!(at(80).dots(), '⠙');
        assert_eq!(at(800).dots(), '⠋');
        let plain = Spin::new(start + DOTS_FRAME, start, true, Glyphs::PLAIN.spinners);
        assert_eq!(plain.dots(), '/');
        assert_eq!(spin(start, false).dots(), '⋯');
    }

    #[test]
    fn the_dots_of_a_wait_turn_from_when_they_show() {
        let start = Instant::now();
        let wait = Wait::default();
        assert_eq!(spin(start, true).wait_dots(&wait), None);
        let almost = start + DELAY.saturating_sub(Duration::from_millis(1));
        assert_eq!(spin(almost, true).wait_dots(&wait), None);
        assert_eq!(spin(start + DELAY, true).wait_dots(&wait), Some('⠋'));
        let next = start + DELAY + DOTS_FRAME;
        assert_eq!(spin(next, true).wait_dots(&wait), Some('⠙'));
        assert_eq!(spin(next, false).wait_dots(&wait), Some('⋯'));
    }

    #[test]
    fn a_later_wait_shows_its_spinner_that_much_later() {
        let start = Instant::now();
        let later = Duration::from_millis(100);
        let wait = Wait::later(later);
        assert_eq!(spin(start, true).wait_dots(&wait), None);
        assert_eq!(wait.shows(), Some(start + DELAY + later));
        assert_eq!(spin(start + DELAY, true).wait_dots(&wait), None);
        let shows = start + DELAY + later;
        assert_eq!(spin(shows, true).wait_dots(&wait), Some('⠋'));
        assert!(
            spin(shows, true).shine(&wait).is_some(),
            "the shine with it"
        );
    }

    #[test]
    fn the_shine_crosses_from_when_the_dots_show_and_rests_between_sweeps() {
        let start = Instant::now();
        let wait = Wait::default();
        assert_eq!(spin(start, true).shine(&wait), None);
        let almost = start + DELAY.saturating_sub(Duration::from_millis(1));
        assert_eq!(spin(almost, true).shine(&wait), None);
        let shown = start + DELAY;
        let over = |at, cells| spin(at, true).shine(&wait).and_then(|s| s.over(cells));
        assert_eq!(over(shown, 20), Some(0));
        assert_eq!(
            spin(shown, true).wait_dots(&wait),
            Some('⠋'),
            "with the dots"
        );
        let later = shown + SHINE_STEP * 5;
        assert_eq!(over(later, 20), Some(5));
        assert_eq!(over(later, 50), Some(5), "as fast over a longer bar");
        assert_eq!(spin(later, false).shine(&wait), None);
        assert_eq!(over(shown + SHINE_STEP * 20, 20), None, "resting");
        let next = shown + SHINE_STEP * 20 + SHINE_REST;
        assert_eq!(over(next, 20), Some(0));
        assert_eq!(over(next, 50), Some(30), "a longer sweep rests later");
    }

    #[test]
    fn a_wait_moves_next_at_its_shine_if_the_frame_drew_one_else_at_its_dots() {
        let start = Instant::now();
        let wait = Wait::default();
        let shown = start + DELAY;
        assert_eq!(spin(start, true).shine(&wait), None);
        assert_eq!(
            wait.moves_after(start),
            start + DOTS_FRAME,
            "nothing showed yet"
        );
        assert!(spin(shown, true).wait_dots(&wait).is_some());
        assert_eq!(wait.moves_after(shown), shown + DOTS_FRAME, "dots alone");
        let shine = spin(shown, true).shine(&wait).unwrap();
        assert_eq!(
            wait.moves_after(shown),
            shown + DOTS_FRAME,
            "a shine that crossed no bar"
        );
        assert_eq!(shine.over(20), Some(0));
        assert_eq!(wait.moves_after(shown), shown + SHINE_STEP);
        let later = shown + DOTS_FRAME;
        assert!(spin(later, true).wait_dots(&wait).is_some());
        assert_eq!(
            wait.moves_after(later),
            later + DOTS_FRAME,
            "the shine went"
        );
        assert_eq!(spin(later, false).shine(&wait), None);
        assert_eq!(wait.moves_after(later), later + DOTS_FRAME, "spinners off");
    }

    #[test]
    fn a_resting_shine_moves_at_the_dots_pace_until_it_sweeps_again() {
        let start = Instant::now();
        let wait = Wait::default();
        let shown = start + DELAY;
        spin(start, true).wait_dots(&wait);
        let shine_at = |at| spin(at, true).shine(&wait).unwrap();
        // A sweep over 20 cells takes 800 ms; the rest then lasts 400 ms.
        let resting = shown + SHINE_STEP * 20;
        assert_eq!(shine_at(resting).over(20), None);
        assert_eq!(wait.moves_after(resting), resting + DOTS_FRAME);
        let last = resting + SHINE_REST.saturating_sub(Duration::from_millis(30));
        assert_eq!(shine_at(last).over(20), None);
        assert_eq!(
            wait.moves_after(last),
            last + Duration::from_millis(30),
            "when it sweeps again"
        );
        // A bar that the shine crosses on the same frame moves it at its own pace.
        let both = shine_at(resting);
        assert_eq!(both.over(20), None);
        assert_eq!(both.over(50), Some(20));
        assert_eq!(both.over(20), None);
        assert_eq!(wait.moves_after(resting), resting + SHINE_STEP);
        // One that runs to and fro never rests.
        let bounce = resting + SHINE_STEP * 100;
        shine_at(bounce).bounce(10);
        assert_eq!(wait.moves_after(bounce), bounce + SHINE_STEP);
    }

    #[test]
    fn a_bouncing_shine_runs_to_and_fro_as_fast() {
        let at = |cells| Shine::after(cells).bounce(10);
        assert_eq!(
            [at(0), at(4), at(9), at(10), at(17), at(18)],
            [0, 4, 9, 8, 1, 0]
        );
        assert_eq!(Shine::after(5).bounce(1), 0);
        assert_eq!(Shine::after(5).bounce(0), 0);
    }
}
