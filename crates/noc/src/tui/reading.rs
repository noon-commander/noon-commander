//! The window over the viewer while it reads a part of a file that takes a while: where the
//! part starts, a gauge, under it how much of the part was read, how fast, and how long it has
//! left, and Cancel, which stops the reading. A dialog, which this wraps. A part
//! read ahead of the screen, which nothing waits for, shows none.

use std::cell::Cell;
use std::time::Instant;

use noc_viewer::{Progress, Want};
use ratatui::Frame;
use ratatui::layout::Rect;
use tokio_util::sync::CancellationToken;

use super::dialog::{Button, Dialog, DialogEvent, Text};
use super::edit::Registers;
use super::keymap::{Action, Resolved, Typed};
use super::mouse::Pointer;
use super::panel::short_size;
use super::progress::{Pacer, under_gauges};
use super::spinner::{DELAY, Spin, Wait};
use super::theme::Theme;
use super::window::Tone;
use crate::i18n::fl;

/// Where its lines of text are among those of its dialog.
const PLACE: usize = 0;
const GAUGE: usize = 1;
const UNDER: usize = 2;

/// A part of the file the viewer reads, and its window, which shows once the reading has
/// taken as long as a spinner waits.
#[derive(Debug)]
pub(crate) struct Reading {
    pub(crate) want: Want,
    /// Ends the reading with what it read.
    stop: CancellationToken,
    progress: Option<Progress>,
    /// How fast it reads, as its reports tell.
    pacer: Pacer,
    /// Since when it reads, for when the window shows and the shine of its gauge.
    wait: Wait,
    /// Whether the last frame drew the window, which then takes the keys.
    shown: Cell<bool>,
    /// The part came whole while the window showed: it shows full for as long as a spinner
    /// waits, from its first frame, and takes no keys.
    finished: Option<Wait>,
    /// Where the part starts, the gauge, and under it how much it read, its speed, and its time
    /// left, each on a line, and Cancel. Put in words as it draws.
    dialog: Dialog,
}

impl Reading {
    pub(crate) fn new(want: Want, stop: CancellationToken) -> Self {
        let title = fl!("viewer-reading");
        let dialog = Dialog::question(&title, "", vec![Button::Cancel], 0, Tone::Plain)
            .with_text(Text::Line(String::new()))
            .with_text(Text::Gauge {
                fill: None,
                still: false,
            })
            .with_text(Text::Line(String::new()));
        Self {
            want,
            stop,
            progress: None,
            pacer: Pacer::default(),
            wait: Wait::default(),
            shown: Cell::new(false),
            finished: None,
            dialog,
        }
    }

    /// How far it is, as it was at `now`.
    pub(crate) fn progress(&mut self, progress: Progress, now: Instant) {
        self.progress = Some(progress);
        self.pacer.note(progress.read, now);
    }

    /// Puts in words where the part starts, how much of it was read, how fast, and how long it
    /// has left at `now`, and fills the gauge.
    fn put_texts(&mut self, now: Instant) {
        let offset = short_size(self.want.offset);
        let place = match self.progress.and_then(|progress| progress.size) {
            Some(size) => {
                let place = fl!("pair", first = offset, second = short_size(size));
                fl!("viewer-read-at", place = place)
            }
            None => fl!("viewer-read-at-unknown", offset = offset),
        };
        // Until the first report, no bytes, and its speed and time left unknown.
        let (read, total) = self.progress.map_or_default(|progress| {
            let read = (short_size(progress.read), short_size(progress.total));
            (fl!("pair", first = read.0, second = read.1), progress.total)
        });
        let speed = Some(self.pacer.pace(total, now));
        let ([under], _) = under_gauges([Some((read, speed))], None, false);
        let gauge = Text::Gauge {
            fill: self
                .progress
                .map(|progress| (progress.read, progress.total)),
            still: false,
        };
        self.dialog.replace_text(PLACE, Text::Line(place));
        self.dialog.replace_text(GAUGE, gauge);
        self.dialog.replace_text(UNDER, under);
    }

    /// The wait whose spinner the window shows with, while it may still show.
    pub(crate) fn wait(&self) -> Option<&Wait> {
        (!self.want.ahead && !self.stopped() && self.finished.is_none()).then_some(&self.wait)
    }

    /// Whether the window is on screen and takes the keys.
    pub(crate) fn shown(&self) -> bool {
        self.shown.get() && !self.stopped() && self.finished.is_none()
    }

    /// The part came whole at `now`: the window, if it showed, stays a while with its gauge
    /// full, so that it does not go at the percentage of its last report.
    pub(crate) fn finish(mut self, now: Instant) -> Option<Self> {
        if !self.shown() {
            return None;
        }
        if let Some(progress) = &mut self.progress {
            progress.read = progress.total;
            self.pacer.note(progress.total, now);
        }
        self.finished = Some(Wait::default());
        Some(self)
    }

    /// When the window of a finished part goes, once a frame drew it full.
    pub(crate) fn goes(&self) -> Option<Instant> {
        self.finished.as_ref().and_then(Wait::shows)
    }

    /// Whether the window of a finished part has shown long enough, in a frame at `at`.
    pub(crate) fn gone(&self, at: Instant) -> bool {
        self.finished
            .as_ref()
            .is_some_and(|finished| at >= finished.since(at) + DELAY)
    }

    /// Ends the reading with what it read, and takes the window away.
    pub(crate) fn stop(&self) {
        self.stop.cancel();
    }

    /// Cancel was pressed: the window is gone while the reading ends.
    pub(crate) fn stopped(&self) -> bool {
        self.stop.is_cancelled()
    }

    /// Takes a key as its dialog does; whether it stops the reading: Esc, F10, Enter, Space,
    /// and a click on Cancel do.
    pub(crate) fn handle(&mut self, input: Resolved) -> bool {
        let typed = Typed::from(input);
        match self.dialog.handle_typed(typed, &mut Registers::default()) {
            DialogEvent::Pressed(_) | DialogEvent::Cancelled => true,
            DialogEvent::Pending | DialogEvent::Opened(_) => false,
        }
    }

    /// Takes a press of the mouse, where the window was drawn last: a click on Cancel returns
    /// Enter, which presses it.
    pub(crate) fn pointer(&mut self, pointer: Pointer) -> Option<Action> {
        match self.dialog.pointer(pointer) {
            DialogEvent::Pressed(_) => Some(Action::Confirm),
            DialogEvent::Pending | DialogEvent::Opened(_) | DialogEvent::Cancelled => None,
        }
    }

    /// Draws the window over `area`, once the reading has taken as long as a spinner waits;
    /// never for a part read ahead of the screen.
    pub(crate) fn render(&mut self, frame: &mut Frame<'_>, area: Rect, theme: &Theme, spin: &Spin) {
        if self.want.ahead || self.stopped() || spin.wait_dots(&self.wait).is_none() {
            return;
        }
        self.shown.set(true);
        self.put_texts(spin.at());
        let shine = spin.shine(&self.wait);
        self.dialog.render_shining(frame, area, theme, shine);
    }
}

#[cfg(test)]
mod tests {
    use std::time::{Duration, Instant};

    use ratatui::Terminal;
    use ratatui::backend::TestBackend;

    use super::*;
    use crate::tui::glyphs::Glyphs;
    use crate::tui::spinner::DELAY;

    const WANT: Want = Want {
        offset: 32 << 20,
        length: 16 << 20,
        most: 16 << 20,
        new: true,
        after_feed: false,
        ahead: false,
    };

    /// Draws `reading` first at `start`, then at `now`.
    fn draw(reading: &mut Reading, start: Instant, now: Instant) -> String {
        let mut terminal = Terminal::new(TestBackend::new(54, 9)).unwrap();
        for at in [start, now] {
            terminal
                .draw(|frame| {
                    let spin = Spin::new(at, start, false, Glyphs::PLAIN.dots);
                    reading.render(frame, frame.area(), &Theme::terminal(), &spin);
                })
                .unwrap();
        }
        let buffer = terminal.backend().buffer();
        let mut text = String::new();
        for y in 0..buffer.area.height {
            for x in 0..buffer.area.width {
                text.push_str(buffer[(x, y)].symbol());
            }
            text.push('\n');
        }
        text
    }

    #[test]
    fn shows_once_the_reading_has_taken_as_long_as_a_spinner_waits() {
        let mut reading = Reading::new(WANT, CancellationToken::new());
        let start = Instant::now();
        assert_eq!(draw(&mut reading, start, start).trim(), "");
        assert!(!reading.shown());
        let text = draw(
            &mut reading,
            start,
            start + DELAY + Duration::from_millis(1),
        );
        assert!(reading.shown());
        assert!(text.contains("Reading"), "{text}");
    }

    #[test]
    fn shows_where_the_part_starts_and_how_much_of_it_was_read() {
        let mut reading = Reading::new(WANT, CancellationToken::new());
        let start = Instant::now();
        let progress = Progress {
            read: 4 << 20,
            total: 16 << 20,
            size: Some(100 << 20),
        };
        reading.progress(progress, start);
        let text = draw(&mut reading, start, start + DELAY);
        assert!(text.contains("At 32.0M/100M"), "{text}");
        assert!(text.contains(" 25.0% ║"), "{text}");
        assert!(text.contains("║ 4.0M/16.0M "), "under its gauge: {text}");
        assert!(text.contains("{ Cancel }"), "{text}");
    }

    #[test]
    fn says_how_fast_it_reads_and_how_long_it_has_left_once_it_knows() {
        let mut reading = Reading::new(WANT, CancellationToken::new());
        let start = Instant::now();
        let secs = |seconds| start + Duration::from_secs(seconds);
        // 2 MiB a second.
        let at = |reading: &mut Reading, seconds: u64| {
            let progress = Progress {
                read: (2 * seconds) << 20,
                total: 16 << 20,
                size: Some(100 << 20),
            };
            reading.progress(progress, secs(seconds));
        };
        at(&mut reading, 0);
        let text = screen(&mut reading, start, start + DELAY);
        let unknown = "║ 0B/16.0M      Speed: -";
        assert!(
            text.contains(unknown) && text.contains(" ETA: -:-- ║"),
            "{text}"
        );
        for second in 1..=2 {
            at(&mut reading, second);
        }
        let text = screen(&mut reading, start, secs(2));
        let known = "║ 4.0M/16.0M    Speed: 2.0M/s ";
        assert!(
            text.contains(known) && text.contains(" ETA: 0:06 ║"),
            "{text}"
        );
        // Nothing for as long as a speed looks back: neither is known.
        let text = screen(&mut reading, start, secs(7));
        let unknown = "║ 4.0M/16.0M    Speed: - ";
        assert!(
            text.contains(unknown) && text.contains(" ETA: -:-- ║"),
            "{text}"
        );
    }

    #[test]
    fn as_tall_before_how_much_it_read_is_known() {
        let mut reading = Reading::new(WANT, CancellationToken::new());
        let start = Instant::now();
        let after = start + DELAY + Duration::from_millis(1);
        insta::assert_snapshot!(
            "until_how_much_it_read_is_known",
            screen(&mut reading, start, after)
        );
        let progress = Progress {
            read: 4 << 20,
            total: 16 << 20,
            size: Some(100 << 20),
        };
        reading.progress(progress, start);
        insta::assert_snapshot!(
            "once_how_much_it_read_is_known",
            screen(&mut reading, start, after)
        );
    }

    /// `reading` drawn on a screen of 80 by 9, first at `start`, then at `now`.
    fn screen(reading: &mut Reading, start: Instant, now: Instant) -> String {
        let mut terminal = Terminal::new(TestBackend::new(80, 9)).unwrap();
        for at in [start, now] {
            terminal
                .draw(|frame| {
                    let spin = Spin::new(at, start, false, Glyphs::PLAIN.dots);
                    reading.render(frame, frame.area(), &Theme::terminal(), &spin);
                })
                .unwrap();
        }
        terminal.backend().to_string()
    }

    #[test]
    fn esc_enter_and_space_press_cancel_which_stops() {
        let stop = CancellationToken::new();
        let mut reading = Reading::new(WANT, stop.clone());
        let mut press = |action| reading.handle(Resolved::Action(action));
        for action in [Action::Cancel, Action::Confirm, Action::Toggle] {
            assert!(press(action), "{action:?}");
        }
        for action in [Action::Right, Action::NextField, Action::Down] {
            assert!(!press(action), "{action:?}");
        }
        assert!(press(Action::Confirm), "Cancel keeps the focus");
        assert!(
            !reading.handle(Resolved::Hotkey('s')),
            "no letters but those of buttons"
        );
        reading.stop();
        assert!(stop.is_cancelled());
        assert!(reading.wait().is_none());
        assert!(!reading.shown());
    }
}
