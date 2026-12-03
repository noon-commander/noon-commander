//! How far something is: a bar filled for it with its percentage, or, while that is not known
//! yet, a faint bar that a shine crosses.

use ratatui::text::{Line, Span};

use crate::i18n::fl;
use crate::tui::cells::{self, Align, Cut, PairColumns};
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

/// A bar of `width` cells, filled for `ratio`, the percentage after it, then `after`, such as
/// the bytes done of all. Block characters show in any theme, where colors alone would not.
pub(crate) fn gauge(ratio: f64, width: usize, after: &str, theme: &Theme) -> Line<'static> {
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
    let right = format!(" {}{after}", percent.head);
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

/// The blanks between the percentage of a gauge and the sizes after it, and between the
/// columns after them.
const AMOUNT_GAP: usize = 2;

/// What follows the percentages of gauges in rows: the pair of sizes of each, done of all, in
/// one column whose slashes line up, right-aligned in room for the widest sizes, so that the bars
/// keep their length as the sizes change; blanks for a row with none.
pub(crate) fn amounts<const N: usize>(pairs: [Option<(String, String)>; N]) -> [String; N] {
    let parts = pairs.iter().flatten();
    let columns = PairColumns::of(parts.map(|(done, total)| (done.as_str(), total.as_str())));
    column(
        pairs.map(|pair| pair.map(|(done, total)| columns.text(&done, &total))),
        amount_room(),
    )
}

/// The size of all alone, before what is done of it is known, where [`amounts`] puts it.
pub(crate) fn whole_amount(size: String) -> String {
    let [text] = column([Some(size)], amount_room());
    text
}

/// The room of the column of [`amounts`]: that of the widest pair of sizes.
fn amount_room() -> usize {
    let widest = cells::short_size_width(&noc_locale::current());
    PairColumns {
        first: widest,
        second: widest,
    }
    .width()
}

/// A column after gauges in rows, as their speeds after their sizes: each text right-aligned in
/// `room`, after a gap; blanks for a row with none.
pub(crate) fn column<const N: usize>(texts: [Option<String>; N], room: usize) -> [String; N] {
    texts.map(|text| {
        let text = text.unwrap_or_default();
        let blanks = AMOUNT_GAP + room.saturating_sub(cells::width(&text));
        format!("{}{text}", " ".repeat(blanks))
    })
}

/// The cells of the percentage after a bar, a blank before it: as many as the widest takes, so
/// that the bar keeps its length.
fn percent_width() -> usize {
    1 + cells::width(&fl!("job-percent", percent = 100))
}

/// The gauge of what stands still where it is, as a paused job: as [`gauge`], faint.
pub(crate) fn still_gauge(ratio: f64, width: usize, after: &str, theme: &Theme) -> Line<'static> {
    let mut line = gauge(ratio, width, after, theme);
    for span in &mut line.spans {
        span.style = theme.disabled;
    }
    line
}

/// The gauge of what does not know yet how far it is: a faint bar with no percentage, over
/// which a `shine`, if any, the one of the skeleton of rows, runs to and fro; as long as the bar
/// of a [`gauge`] with `after`, which follows it, or, without, the whole `width`.
pub(crate) fn unknown_gauge(
    width: usize,
    after: &str,
    shine: Option<Shine<'_>>,
    theme: &Theme,
) -> Line<'static> {
    let right = if after.is_empty() {
        String::new()
    } else {
        format!("{}{after}", " ".repeat(percent_width()))
    };
    let bar = u16::try_from(width.saturating_sub(cells::width(&right))).unwrap_or(u16::MAX);
    let middle = shine.map(|shine| i32::from(shine.bounce(bar)));
    let mut line = Line::from(shine_bar(bar, middle, glyphs::GAUGE_UNKNOWN, theme.dialog));
    line.push_span(Span::raw(right));
    line
}

/// The gauge of what has nothing to measure: as [`unknown_gauge`], with no shine.
pub(crate) fn idle_gauge(width: usize, after: &str, theme: &Theme) -> Line<'static> {
    unknown_gauge(width, after, None, theme)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_gauge_fills_by_ratio() {
        let theme = Theme::terminal();
        let text = |ratio| gauge(ratio, 15, "", &theme).to_string();
        assert_eq!(text(0.0), "░░░░░░░░░░   0%");
        assert_eq!(text(0.5), "█████░░░░░  50%");
        assert_eq!(text(1.0), "██████████ 100%");
        assert_eq!(
            gauge(0.5, 20, "  1/2", &theme).to_string(),
            "█████░░░░░  50%  1/2"
        );
    }

    #[test]
    fn an_idle_gauge_is_as_long_as_the_bar_of_a_gauge_with_the_same_text_after_it() {
        let theme = Theme::terminal();
        let idle = idle_gauge(20, "  1/2", &theme).to_string();
        assert_eq!(
            idle,
            format!("{}       1/2", glyphs::GAUGE_UNKNOWN.repeat(10))
        );
        let whole = idle_gauge(20, "", &theme).to_string();
        assert_eq!(whole, glyphs::GAUGE_UNKNOWN.repeat(20));
    }

    #[test]
    fn a_ratio_stays_within_0_and_1() {
        assert!(ratio(1, 0) < f64::EPSILON);
        assert!((ratio(3, 2) - 1.0).abs() < f64::EPSILON);
        assert!((ratio(1, 4) - 0.25).abs() < f64::EPSILON);
    }
}
