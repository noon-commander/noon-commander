//! How far something is: a bar filled for it with its percentage, or, while that is not known
//! yet, a faint bar that a shine crosses.

use ratatui::text::{Line, Span};

use crate::i18n::fl;
use crate::tui::cells::{self, Align, Cut};
use crate::tui::glyphs;
use crate::tui::spinner::Shine;
use crate::tui::theme::Theme;

use super::shine_bar;

/// `done` of `total`, from 0 to 1.
pub(crate) fn ratio(done: u64, total: u64) -> f64 {
    if total == 0 {
        return 0.0;
    }
    #[expect(
        clippy::cast_precision_loss,
        reason = "counts and sizes stay far below 2^52, where `f64` would round them"
    )]
    let ratio = done as f64 / total as f64;
    ratio.clamp(0.0, 1.0)
}

/// A bar of `width` cells, filled for `ratio`, with the percentage after it. Block characters
/// show in any theme, where colors alone would not.
pub(crate) fn gauge(ratio: f64, width: usize, theme: &Theme) -> Line<'static> {
    #[expect(
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss,
        reason = "`ratio` is within 0 to 1"
    )]
    let percent = (ratio * 100.0).round() as u64;
    let percent = cells::fit_cut(
        &fl!("job-percent", percent = percent),
        percent_width() - 1,
        Align::Right,
        Cut::End,
    );
    let right = format!(" {}", percent.head);
    let bar = width.saturating_sub(cells::width(&right));
    #[expect(
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss,
        clippy::cast_precision_loss,
        reason = "`ratio` is within 0 to 1, and bars are a few dozen cells"
    )]
    let filled = ((bar as f64 * ratio).round() as usize).min(bar);
    let done = glyphs::GAUGE_DONE.repeat(filled);
    let text = format!("{done}{}", glyphs::GAUGE_LEFT.repeat(bar - filled));
    Line::from(vec![Span::styled(text, theme.gauge), Span::raw(right)])
}

/// The cells of the percentage after a bar, a blank before it: as many as the widest takes, so
/// that the bar keeps its length.
fn percent_width() -> usize {
    1 + cells::width(&fl!("job-percent", percent = 100))
}

/// The gauge of what stands still where it is, as a paused job: as [`gauge`], faint.
pub(crate) fn still_gauge(ratio: f64, width: usize, theme: &Theme) -> Line<'static> {
    let mut line = gauge(ratio, width, theme);
    for span in &mut line.spans {
        span.style = theme.disabled;
    }
    line
}

/// The gauge of what does not know yet how far it is: a faint bar with no percentage across the
/// whole `width`, over which a `shine`, if any, the one of the skeleton of rows, runs to and fro.
/// One `still`, with nothing to measure, as a directory among the files a job copies, has no
/// shine and ends where the bar of a [`gauge`] does.
pub(crate) fn unknown_gauge(
    width: usize,
    still: bool,
    shine: Option<Shine<'_>>,
    theme: &Theme,
) -> Line<'static> {
    let right = if still {
        " ".repeat(percent_width())
    } else {
        String::new()
    };
    let bar = u16::try_from(width.saturating_sub(cells::width(&right))).unwrap_or(u16::MAX);
    let middle = shine
        .filter(|_| !still)
        .map(|shine| i32::from(shine.bounce(bar)));
    let mut line = Line::from(shine_bar(bar, middle, glyphs::GAUGE_UNKNOWN, theme.dialog));
    line.push_span(Span::raw(right));
    line
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_gauge_fills_by_ratio() {
        let theme = Theme::terminal();
        let text = |ratio| gauge(ratio, 15, &theme).to_string();
        assert_eq!(text(0.0), "░░░░░░░░░░   0%");
        assert_eq!(text(0.5), "█████░░░░░  50%");
        assert_eq!(text(1.0), "██████████ 100%");
    }

    #[test]
    fn an_unknown_gauge_takes_the_whole_width_unless_it_stands_still() {
        let theme = Theme::terminal();
        let whole = unknown_gauge(20, false, None, &theme).to_string();
        assert_eq!(whole, glyphs::GAUGE_UNKNOWN.repeat(20));
        let still = unknown_gauge(15, true, None, &theme).to_string();
        let known = gauge(0.5, 15, &theme).to_string();
        assert_eq!(
            still.trim_end().chars().count(),
            known.chars().take_while(|&c| c != ' ').count(),
            "{still:?} ends where {known:?} does"
        );
    }

    #[test]
    fn a_ratio_stays_within_0_and_1() {
        assert!(ratio(1, 0) < f64::EPSILON);
        assert!((ratio(3, 2) - 1.0).abs() < f64::EPSILON);
        assert!((ratio(1, 4) - 0.25).abs() < f64::EPSILON);
    }
}
