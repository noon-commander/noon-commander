//! The formats of macOS, as System Settings → General → Language & Region sets them, with the
//! user's own date format, separators of numbers, and 24-hour time, which the identifier of
//! the locale does not show: Foundation's formatters for the current locale apply them.

use std::collections::HashMap;
use std::sync::{Mutex, PoisonError};

use jiff::civil::{Date, DateTime};
use objc2::rc::{Retained, autoreleasepool};
use objc2_foundation::{
    NSDate, NSDateFormatter, NSDateFormatterStyle, NSLocale, NSNumber, NSNumberFormatter,
    NSNumberFormatterStyle, NSString, NSTimeZone,
};

use super::{Dates, Numbers};

/// The identifier of the current locale, such as `en_US`, without the user's own settings.
pub(crate) fn identifier() -> String {
    autoreleasepool(|_| NSLocale::currentLocale().localeIdentifier().to_string())
}

/// Numbers as the system writes them: a formatter for each fraction and grouping asked for,
/// kept, as making one takes far longer than using it.
#[derive(Debug, Default)]
pub(crate) struct System {
    formatters: Mutex<HashMap<(usize, usize, bool), Retained<NSNumberFormatter>>>,
}

impl System {
    fn format(
        &self,
        number: &NSNumber,
        fraction: (usize, usize),
        grouping: bool,
    ) -> Option<String> {
        let mut formatters = self
            .formatters
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        let formatter = formatters
            .entry((fraction.0, fraction.1, grouping))
            .or_insert_with(|| {
                let formatter = NSNumberFormatter::new();
                formatter.setLocale(Some(&NSLocale::currentLocale()));
                formatter.setNumberStyle(NSNumberFormatterStyle::DecimalStyle);
                formatter.setMinimumFractionDigits(fraction.0);
                formatter.setMaximumFractionDigits(fraction.1);
                formatter.setUsesGroupingSeparator(grouping);
                formatter
            });
        formatter
            .stringFromNumber(number)
            .map(|text| text.to_string())
    }
}

impl Numbers for System {
    fn integer(&self, value: u64, grouping: bool) -> String {
        autoreleasepool(|_| self.format(&NSNumber::new_u64(value), (0, 0), grouping))
            .unwrap_or_else(|| value.to_string())
    }

    fn decimal(&self, value: f64, fraction: (usize, usize), grouping: bool) -> String {
        autoreleasepool(|_| self.format(&NSNumber::new_f64(value), fraction, grouping))
            .unwrap_or_else(|| value.to_string())
    }
}

/// Dates and times as the system writes them in its short style, and times with the second in
/// its medium one: the user's own patterns, with numeric fields padded for columns and the year
/// of the date's in two digits.
#[derive(Debug)]
pub(crate) struct SystemDates {
    date: Retained<NSDateFormatter>,
    time: Retained<NSDateFormatter>,
    time_seconds: Retained<NSDateFormatter>,
}

impl SystemDates {
    pub(crate) fn new() -> Self {
        autoreleasepool(|_| {
            let date = pattern(
                NSDateFormatterStyle::ShortStyle,
                NSDateFormatterStyle::NoStyle,
            );
            let time = pattern(
                NSDateFormatterStyle::NoStyle,
                NSDateFormatterStyle::ShortStyle,
            );
            let time_seconds = pattern(
                NSDateFormatterStyle::NoStyle,
                NSDateFormatterStyle::MediumStyle,
            );
            Self {
                date: formatter(&column(&date)),
                time: formatter(&column(&time)),
                time_seconds: formatter(&column(&time_seconds)),
            }
        })
    }
}

/// The pattern of the current locale for the styles of a date and of a time, with the user's
/// settings.
fn pattern(date: NSDateFormatterStyle, time: NSDateFormatterStyle) -> String {
    let formatter = NSDateFormatter::new();
    formatter.setLocale(Some(&NSLocale::currentLocale()));
    formatter.setDateStyle(date);
    formatter.setTimeStyle(time);
    formatter.dateFormat().to_string()
}

/// A formatter of `pattern` in the current locale, for times given in UTC: the civil times it
/// gets are already in the time zone they show.
fn formatter(pattern: &str) -> Retained<NSDateFormatter> {
    let formatter = NSDateFormatter::new();
    formatter.setLocale(Some(&NSLocale::currentLocale()));
    formatter.setTimeZone(Some(&NSTimeZone::timeZoneForSecondsFromGMT(0)));
    // After the locale and the styles, which would replace it.
    formatter.setDateFormat(Some(&NSString::from_str(pattern)));
    formatter
}

fn format(formatter: &NSDateFormatter, at: DateTime) -> String {
    let seconds = at
        .to_zoned_datetime(jiff::tz::TimeZone::UTC)
        .map_or(0, |zoned| zoned.timestamp().as_second());
    #[expect(
        clippy::cast_precision_loss,
        reason = "seconds since 1970 fit an `f64` exactly for any date a file has"
    )]
    let seconds = seconds as f64;
    autoreleasepool(|_| {
        let date = NSDate::dateWithTimeIntervalSince1970(seconds);
        formatter.stringFromDate(&date).to_string()
    })
}

impl Dates for SystemDates {
    fn date(&self, date: Date) -> String {
        format(&self.date, date.at(12, 0, 0, 0))
    }

    fn time(&self, at: DateTime, seconds: bool) -> String {
        let formatter = if seconds {
            &self.time_seconds
        } else {
            &self.time
        };
        format(formatter, at)
    }
}

/// A pattern of Unicode's date formats for a column: one-digit numeric fields are padded, and
/// the year takes two digits: `M/d/y h:m` → `MM/dd/yy hh:mm`.
pub(crate) fn column(pattern: &str) -> String {
    parts(pattern)
        .iter()
        .map(|part| match part {
            _ if part.is_year() => "yy".to_owned(),
            Part::Field(field @ ("M" | "L" | "d" | "h" | "H" | "K" | "k" | "m" | "s")) => {
                field.repeat(2)
            }
            _ => part.text().to_owned(),
        })
        .collect()
}

/// A part of a pattern: a field, a run of one letter such as `dd`, or the text between fields,
/// quoted text among it as it is written.
#[derive(Debug, PartialEq, Eq)]
enum Part<'a> {
    Field(&'a str),
    Text(&'a str),
}

impl<'a> Part<'a> {
    fn is_year(&self) -> bool {
        matches!(self, Self::Field(field) if field.starts_with(['y', 'Y', 'u', 'U', 'r']))
    }

    fn text(&self) -> &'a str {
        match self {
            Self::Field(text) | Self::Text(text) => text,
        }
    }
}

fn parts(pattern: &str) -> Vec<Part<'_>> {
    let mut parts = Vec::new();
    let mut chars = pattern.char_indices().peekable();
    let mut text_start = None;
    while let Some((at, c)) = chars.next() {
        if c.is_ascii_alphabetic() {
            if let Some(start) = text_start.take() {
                parts.push(Part::Text(&pattern[start..at]));
            }
            let mut end = at + 1;
            while let Some(&(next, same)) = chars.peek()
                && same == c
            {
                end = next + 1;
                chars.next();
            }
            parts.push(Part::Field(&pattern[at..end]));
        } else {
            text_start.get_or_insert(at);
            if c == '\'' {
                // Quoted text, up to the closing quote.
                for (_, quoted) in chars.by_ref() {
                    if quoted == '\'' {
                        break;
                    }
                }
            }
        }
    }
    if let Some(start) = text_start {
        parts.push(Part::Text(&pattern[start..]));
    }
    parts
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_year_takes_two_digits() {
        assert_eq!(column("dd.MM.y"), "dd.MM.yy");
        assert_eq!(column("y-MM-dd"), "yy-MM-dd");
        assert_eq!(column("dd. MM. yyyy"), "dd. MM. yy");
        assert_eq!(column("MM/dd"), "MM/dd", "no year");
        assert_eq!(
            column("dd 'de y' MM 'de' y"),
            "dd 'de y' MM 'de' yy",
            "quoted text"
        );
    }

    #[test]
    fn columns_pad_numeric_fields() {
        assert_eq!(column("M/d/yy"), "MM/dd/yy");
        assert_eq!(column("d. L. y"), "dd. LL. yy");
        assert_eq!(column("h:m:s a"), "hh:mm:ss a");
        assert_eq!(column("H:m"), "HH:mm");
        assert_eq!(column("K:m"), "KK:mm");
        assert_eq!(column("k:m"), "kk:mm");
    }

    #[test]
    fn the_formats_of_the_system_write_something() {
        let numbers = System::default();
        assert_ne!(numbers.integer(1_234_567, true), "");
        assert!(numbers.integer(1_234_567, false).contains("1234567"));
        assert_ne!(numbers.decimal(1.46, (1, 1), false), "");
        let dates = SystemDates::new();
        let at = jiff::civil::date(2025, 10, 17).at(14, 5, 37, 0);
        let date = dates.date(at.date());
        assert!(
            date.contains("17") && date.contains("25") && !date.contains("2025"),
            "{date}"
        );
        let time = dates.time(at, false);
        assert!(time.contains("05") && !time.contains("37"), "{time}");
        let time = dates.time(at, true);
        assert!(time.contains("05") && time.contains("37"), "{time}");
        assert_ne!(identifier(), "");
    }
}
