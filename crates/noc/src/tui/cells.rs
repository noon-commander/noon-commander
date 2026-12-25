//! Text for table cells: sizes and times here, in the formats of the region, and from
//! `noc-text` terminal-safe names, widths, truncation, and wrapping.

use std::sync::LazyLock;
use std::time::SystemTime;

use jiff::Timestamp;
use jiff::tz::TimeZone;
use noc_locale::Formats;
pub(crate) use noc_text::{
    Align, Cut, Fitted, Marks, chop, file_text, fit_cut, sanitize, split, width, wrap,
};
use ratatui::style::Style;
use ratatui::text::{Line, Span};
use unicode_segmentation::UnicodeSegmentation as _;

use crate::i18n::fl;

/// The units after sizes, from bytes up in powers of 1024: B, K, M, G, T, P, E.
static UNITS: LazyLock<[String; 7]> = LazyLock::new(|| {
    [
        fl!("size-bytes"),
        fl!("size-kilo"),
        fl!("size-mega"),
        fl!("size-giga"),
        fl!("size-tera"),
        fl!("size-peta"),
        fl!("size-exa"),
    ]
});

/// `text` made safe for the terminal as [`sanitize`] makes it, line by line, keeping its line
/// breaks for [`wrap`]: the errors of a reason stand each on a line of its own.
pub(crate) fn sanitize_lines(text: &str) -> String {
    let lines: Vec<String> = text.lines().map(|line| sanitize(line.as_bytes())).collect();
    lines.join("\n")
}

/// Cell after each input grapheme. Replacing a control or a Prepend character can change the
/// number of graphemes on screen. The editor still addresses the original ones.
pub(crate) fn input_columns(text: &str) -> impl Iterator<Item = usize> {
    text.graphemes(true).scan(0, |column, g| {
        *column += if g.chars().any(noc_text::is_unsafe) {
            width(&sanitize(g.as_bytes()))
        } else {
            width(g)
        };
        Some(*column)
    })
}

/// A size with its unit, in powers of 1024, with a decimal below 100 so that a slow transfer
/// still shows change: `512B`, `1.5M`, `480K`. At most [`short_size_width`] cells.
pub(crate) fn short_size(bytes: f64, formats: &Formats) -> String {
    let (number, power) = size_parts(bytes, formats);
    format!("{number}{}", unit(power))
}

/// [`short_size`] apart: the number, and the power of 1024 of its unit, 0 for bytes.
pub(crate) fn size_parts(bytes: f64, formats: &Formats) -> (String, usize) {
    let (value, power, fraction) = size_scale(bytes);
    (formats.decimal(value, fraction, true), power)
}

/// What [`short_size`] writes, without writing it, which takes the formats of the region:
/// sizes that read the same have the same key.
pub(crate) fn short_size_key(bytes: f64) -> (usize, usize, u64) {
    let (value, power, fraction) = size_scale(bytes);
    let scale = if fraction == 0 { 1.0 } else { 10.0 };
    // Formats round halves to even.
    #[expect(
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss,
        reason = "below 1024 with at most one decimal"
    )]
    let digits = (value * scale).round_ties_even() as u64;
    (power, fraction, digits)
}

/// A size in the unit that [`short_size`] writes it in: the number, the power of 1024 of the
/// unit, and the digits after the decimal separator.
fn size_scale(bytes: f64) -> (f64, usize, usize) {
    let mut value = bytes.max(0.0);
    let mut power = 0;
    while value >= 1024.0 && power + 1 < UNITS.len() {
        value /= 1024.0;
        power += 1;
    }
    let fraction = usize::from(power > 0 && value < 99.95);
    (value, power, fraction)
}

/// The unit of sizes in `power`s of 1024: `B`, `K`, `M`, …; the largest beyond them.
pub(crate) fn unit(power: usize) -> &'static str {
    &UNITS[power.min(UNITS.len() - 1)]
}

/// The most cells that [`short_size`] takes: four digits, grouped, or two with a decimal, and
/// a unit.
pub(crate) fn short_size_width(formats: &Formats) -> usize {
    let number = [
        formats.decimal(1023.0, 0, true),
        formats.decimal(99.9, 1, true),
    ]
    .iter()
    .map(|number| width(number))
    .max()
    .unwrap_or(0);
    number + UNITS.iter().map(|unit| width(unit)).max().unwrap_or(0)
}

/// The cells of the two parts of pairs that stand in rows, such as the free space and the size
/// of volumes: each part right-aligned in a column as wide as its widest, so that the slashes
/// line up.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(crate) struct PairColumns {
    pub(crate) first: usize,
    pub(crate) second: usize,
}

impl PairColumns {
    /// Each column as wide as the widest size that [`short_size`] writes in `formats`.
    pub(crate) fn widest_sizes(formats: &Formats) -> Self {
        let widest = short_size_width(formats);
        Self {
            first: widest,
            second: widest,
        }
    }

    /// Each column as wide as the widest of `pairs`.
    pub(crate) fn of<'a>(pairs: impl IntoIterator<Item = (&'a str, &'a str)>) -> Self {
        (pairs.into_iter()).fold(Self::default(), |columns, (first, second)| Self {
            first: columns.first.max(width(first)),
            second: columns.second.max(width(second)),
        })
    }

    /// The cells of a pair in them, the slash too.
    pub(crate) fn width(self) -> usize {
        self.first + width(&fl!("pair", first = "", second = "")) + self.second
    }

    /// `first` and `second` in their columns, with the slash between them.
    pub(crate) fn text(self, first: &str, second: &str) -> String {
        let right = |text: &str, cells: usize| {
            let pad = cells.saturating_sub(width(text));
            format!("{}{text}", " ".repeat(pad))
        };
        let (first, second) = (right(first, self.first), right(second, self.second));
        fl!("pair", first = first, second = second)
    }
}

/// A modification time in `tz`, its date and its time of day, as times show in the formats of
/// the region; nothing when unknown. At most [`Formats::time_width`] cells.
pub(crate) fn mtime(time: Option<SystemTime>, tz: &TimeZone, formats: &Formats) -> String {
    civil(time, tz).map_or_default(|at| formats.date_time(at))
}

/// [`mtime`] with the second. At most [`Formats::time_seconds_width`] cells.
pub(crate) fn mtime_seconds(time: Option<SystemTime>, tz: &TimeZone, formats: &Formats) -> String {
    civil(time, tz).map_or_default(|at| formats.date_time_seconds(at))
}

/// A time that is not known, in the shape of those of [`mtime_seconds`], each cell of a digit
/// or a letter `unknown`, in [`Formats::time_seconds_width`] cells: `---------- --:--:--`.
pub(crate) fn unknown_time_seconds(unknown: &str, formats: &Formats) -> String {
    let shape = formats.date_time_seconds(jiff::civil::date(2026, 12, 28).at(23, 59, 59, 0));
    let mut time = String::new();
    for c in shape.chars() {
        if c.is_whitespace() || c.is_ascii_punctuation() {
            time.push(c);
        } else {
            // Wide letters take a dash a cell, and marks that take none go.
            time.push_str(&unknown.repeat(width(c.encode_utf8(&mut [0; 4]))));
        }
    }
    let pad = formats.time_seconds_width().saturating_sub(width(&time));
    time + &" ".repeat(pad)
}

fn civil(time: Option<SystemTime>, tz: &TimeZone) -> Option<jiff::civil::DateTime> {
    let stamp = Timestamp::try_from(time?).ok()?;
    Some(stamp.to_zoned_datetime(tz.clone()).datetime())
}

/// Fewest cells to keep for either side of a pair of names before dropping one or both.
pub(crate) const MIN_CUT: usize = 4;

/// Share `room` evenly between two texts, giving what one does not need to the other.
pub(crate) fn evenly(room: usize, (first, second): (usize, usize)) -> (usize, usize) {
    let first = first.min(room.saturating_sub(second).max(room / 2));
    (first, second.min(room - first))
}

/// Fits `text` into exactly `width` cells: shorter text is padded; longer text loses its
/// middle, to the mark of `marks`. Spans in `style`, the mark in `mark` over it.
pub(crate) fn fit(
    text: &str,
    width: usize,
    align: Align,
    styles: (Style, Style),
    marks: Marks,
) -> Vec<Span<'static>> {
    spans(fit_cut(text, width, align, Cut::Middle), styles, marks)
}

/// `fitted` in `style`, with its mark of `marks`, where it was cut, in `mark` over `style`:
/// the mark stands out wherever text is cut short.
pub(crate) fn spans(
    fitted: Fitted,
    (style, mark): (Style, Style),
    marks: Marks,
) -> Vec<Span<'static>> {
    let mut spans = vec![Span::styled(fitted.head.clone(), style)];
    if fitted.cut.is_some() {
        spans.push(Span::styled(fitted.mark(marks), style.patch(mark)));
    }
    spans.push(Span::styled(fitted.tail, style));
    spans
}

/// `text` fitted into `width` cells as [`fit_cut`] fits it, in `style`, with the mark of
/// `marks` where it was cut in `mark` over `style`.
pub(crate) fn fitted(
    text: &str,
    width: usize,
    (align, cut): (Align, Cut),
    styles: (Style, Style),
    marks: Marks,
) -> Line<'static> {
    Line::from(spans(fit_cut(text, width, align, cut), styles, marks))
}

/// `spans` in exactly `width` cells: padded in `pad` where they are shorter; where longer, cut
/// at their end, the mark of `marks` in `mark` over the style of the span it cuts.
pub(crate) fn fit_spans(
    spans: Vec<Span<'static>>,
    width: usize,
    (pad, mark): (Style, Style),
    marks: Marks,
) -> Vec<Span<'static>> {
    let total: usize = spans.iter().map(|span| self::width(&span.content)).sum();
    if total <= width {
        let mut spans = spans;
        if total < width {
            spans.push(Span::styled(" ".repeat(width - total), pad));
        }
        return spans;
    }
    let room = width.saturating_sub(1);
    let mut used = 0;
    let mut fitted = Vec::with_capacity(spans.len() + 1);
    for span in spans {
        let cells = self::width(&span.content);
        if used + cells <= room {
            used += cells;
            fitted.push(span);
            continue;
        }
        let style = span.style;
        let (head, _) = split(&span.content, room - used);
        fitted.push(Span::styled(head, style));
        if width > 0 {
            fitted.push(Span::styled(marks.after, style.patch(mark)));
        }
        break;
    }
    fitted
}

/// `spans` in exactly `width` cells: padded in `pad` where they are shorter; where longer, cut
/// at their start, which the mark of text hidden before of `marks` stands for, in `mark` over
/// the style of the span it cuts: a path whose name, at its end, matters most.
pub(crate) fn fit_spans_end(
    spans: Vec<Span<'static>>,
    width: usize,
    (pad, mark): (Style, Style),
    marks: Marks,
) -> Vec<Span<'static>> {
    let total: usize = spans.iter().map(|span| self::width(&span.content)).sum();
    if total <= width {
        return fit_spans(spans, width, (pad, mark), marks);
    }
    let room = width.saturating_sub(1);
    let mut used = 0;
    let mut kept = Vec::with_capacity(spans.len() + 1);
    for span in spans.into_iter().rev() {
        let cells = self::width(&span.content);
        if used + cells <= room {
            used += cells;
            kept.push(span);
            continue;
        }
        let style = span.style;
        let (_, tail) = split(&span.content, cells - (room - used));
        kept.push(Span::styled(tail, style));
        if width > 0 {
            kept.push(Span::styled(marks.before, style.patch(mark)));
        }
        break;
    }
    kept.reverse();
    kept
}

/// The text of `spans`, without their styles: for widths, and where nothing can be styled.
pub(crate) fn text_of(spans: &[Span<'_>]) -> String {
    spans.iter().map(|span| span.content.as_ref()).collect()
}

/// `text` in exactly `rows` lines of `width` cells, broken after `after` where it can be, as
/// [`chop`] breaks it: the last one cut at its end with the mark in `mark`, if the text goes
/// on, and blank ones under a short text.
pub(crate) fn whole(
    text: &str,
    (width, rows): (usize, usize),
    after: Option<char>,
    (style, mark): (Style, Style),
    marks: Marks,
) -> Vec<Line<'static>> {
    let mut chopped = chop(text, width, after);
    if chopped.len() > rows {
        let rest = chopped.split_off(rows.saturating_sub(1)).concat();
        chopped.push(rest);
    }
    let mut lines: Vec<Line<'static>> = chopped
        .iter()
        .map(|row| fitted(row, width, (Align::Left, Cut::End), (style, mark), marks))
        .collect();
    lines.resize(rows, Line::styled(" ".repeat(width), style));
    lines
}

#[cfg(test)]
mod tests {
    use std::time::{Duration, UNIX_EPOCH};

    use super::*;
    use crate::tui::glyphs::Glyphs;

    #[test]
    fn spans_too_long_lose_their_start_and_keep_their_styles() {
        let bold = Style::new().bold();
        let spans = || {
            vec![
                Span::raw("src/tui/"),
                Span::styled("find", bold),
                Span::raw(".rs"),
            ]
        };
        let marks = Glyphs::PLAIN.marks;
        let styles = (Style::new(), Style::new());
        let fitted = fit_spans_end(spans(), 9, styles, marks);
        assert_eq!(text_of(&fitted), format!("{}/find.rs", marks.before));
        assert_eq!(fitted[2].style, bold, "the match keeps its style");
        let short = fit_spans_end(spans(), 17, styles, marks);
        assert_eq!(text_of(&short), "src/tui/find.rs  ");
        let wide = vec![Span::raw("文件/a")];
        assert_eq!(width(&text_of(&fit_spans_end(wide, 4, styles, marks))), 4);
    }

    #[test]
    fn whole_text_takes_as_many_lines_as_asked_and_marks_the_rest() {
        let styles = (Style::new(), Style::new());
        let text = |lines: Vec<Line<'static>>| -> Vec<String> {
            lines.iter().map(ToString::to_string).collect()
        };
        assert_eq!(
            text(whole(
                "/srv/www/site",
                (9, 2),
                Some('/'),
                styles,
                Glyphs::PLAIN.marks
            )),
            ["/srv/www/", "site     "]
        );
        assert_eq!(
            text(whole("ab", (4, 2), None, styles, Glyphs::PLAIN.marks)),
            ["ab  ", "    "]
        );
        assert_eq!(
            text(whole(
                "abcdefghij",
                (4, 2),
                None,
                styles,
                Glyphs::PLAIN.marks
            )),
            ["abcd", "efg»"],
            "the last line ends with the mark where the text goes on"
        );
    }

    #[test]
    fn the_mark_of_text_cut_short_takes_its_own_style() {
        let style = Style::new().bold();
        let mark = Style::new().underlined();
        let marks = Glyphs::PLAIN.marks;
        let styled = |spans: Vec<Span<'static>>| -> Vec<(String, Style)> {
            spans
                .into_iter()
                .filter(|span| !span.content.is_empty())
                .map(|span| (span.content.into_owned(), span.style))
                .collect()
        };
        let owned = |text: &str, style| (text.to_owned(), style);
        assert_eq!(
            styled(fit("abcdef", 4, Align::Left, (style, mark), marks)),
            [
                owned("ab", style),
                owned("»", style.patch(mark)),
                owned("f", style)
            ]
        );
        assert_eq!(
            styled(fit("ab", 4, Align::Left, (style, mark), marks)),
            [owned("ab  ", style)]
        );
        let spans = vec![Span::styled("abc", style), Span::raw("def")];
        assert_eq!(
            styled(fit_spans(spans.clone(), 5, (style, mark), marks)),
            [
                owned("abc", style),
                owned("d", Style::new()),
                owned("»", Style::new().patch(mark))
            ],
            "cut at the end, the mark over the span it cuts"
        );
        assert_eq!(
            styled(fit_spans(spans.clone(), 8, (style, mark), marks)),
            [
                owned("abc", style),
                owned("def", Style::new()),
                owned("  ", style)
            ]
        );
        assert_eq!(text_of(&fit_spans(spans, 0, (style, mark), marks)), "");
    }

    #[test]
    fn pairs_in_rows_line_up_their_slashes() {
        let columns = PairColumns::of([("212G", "994G"), ("12.0G", "1.8T"), ("0B", "64.0G")]);
        assert_eq!(
            columns,
            PairColumns {
                first: 5,
                second: 5
            }
        );
        assert_eq!(columns.text("212G", "994G"), " 212G/ 994G");
        assert_eq!(columns.text("0B", "64.0G"), "   0B/64.0G");
        assert_eq!(columns.width(), 11);
    }

    #[test]
    fn short_sizes_fit_their_cells_and_come_apart() {
        let iso = Formats::iso();
        assert_eq!(short_size_width(&iso), 5);
        for bytes in [
            0.0,
            1023.0,
            1_048_552.0,
            102_349.0,
            1_099_511_627_776.0,
            1.8e19,
        ] {
            let text = short_size(bytes, &iso);
            assert!(width(&text) <= 5, "{text}");
        }
        assert_eq!(size_parts(512.0, &iso), ("512".to_owned(), 0));
        assert_eq!(size_parts(80_416.0, &iso), ("78.5".to_owned(), 1));
        assert_eq!(
            size_parts(5.0 * 1024f64.powi(3), &iso),
            ("5.0".to_owned(), 3)
        );
        assert_eq!(unit(3), "G");
        assert_eq!(unit(99), "E", "the largest");
        // Grouped as the formats group numbers: Unicode's root formats, which no region has.
        let root = Formats::detect("und");
        assert_eq!(short_size(1_047_552.0, &root), "1,023K");
        assert_eq!(short_size_width(&root), 6);
    }

    #[test]
    fn sizes_that_read_the_same_have_the_same_key() {
        let iso = Formats::iso();
        // Bytes into K with the halves of their decimal, K from a decimal to none, M into G.
        let sizes = (0..3_000)
            .chain(99 * 1024..101 * 1024)
            .map(f64::from)
            .chain((0..2_000).map(|step| f64::from(1_023 * 1024 + step) * 1024.0));
        let sizes: Vec<f64> = sizes.collect();
        for &[a, b] in sizes.array_windows() {
            let read = short_size(a, &iso) == short_size(b, &iso);
            let keys = short_size_key(a) == short_size_key(b);
            assert_eq!(read, keys, "{a} {b}");
        }
    }

    #[test]
    fn short_sizes_have_a_unit_and_a_decimal_below_a_hundred() {
        let iso = Formats::iso();
        assert_eq!(short_size(512.0, &iso), "512B");
        assert_eq!(short_size(1536.0, &iso), "1.5K");
        assert_eq!(short_size(480.0 * 1024.0, &iso), "480K");
        assert_eq!(short_size(12.34 * 1024.0 * 1024.0, &iso), "12.3M");
        assert_eq!(short_size(99.97 * 1024.0, &iso), "100K");
        assert_eq!(short_size(3.0 * 1024.0 * 1024.0 * 1024.0, &iso), "3.0G");
    }

    #[test]
    fn times_show_their_date_and_time() {
        let iso = Formats::iso();
        let at = |seconds| Some(UNIX_EPOCH + Duration::from_secs(seconds));
        // 2023-11-14 22:13:20 UTC
        let utc = TimeZone::UTC;
        assert_eq!(mtime(at(1_700_000_000), &utc, &iso), "2023-11-14 22:13");
        assert_eq!(mtime(at(1_600_000_000), &utc, &iso), "2020-09-13 12:26");
        assert_eq!(mtime(None, &utc, &iso), "");
        let tokyo = TimeZone::get("Asia/Tokyo").unwrap();
        assert_eq!(mtime(at(1_700_000_000), &tokyo, &iso), "2023-11-15 07:13");
        assert_eq!(
            mtime_seconds(at(1_700_000_000), &tokyo, &iso),
            "2023-11-15 07:13:20"
        );
        assert_eq!(mtime_seconds(None, &utc, &iso), "");
        assert_eq!(unknown_time_seconds("-", &iso), "---------- --:--:--");
        // Letters too, as of the half of the day, in as many cells as the widest time.
        let twelve = Formats::detect("und-u-hc-h12");
        let unknown = unknown_time_seconds("-", &twelve);
        assert!(!unknown.chars().any(char::is_alphanumeric), "{unknown}");
        assert_eq!(width(&unknown), twelve.time_seconds_width(), "{unknown}");
    }
}
