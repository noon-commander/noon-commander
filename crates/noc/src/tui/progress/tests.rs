use std::assert_matches;

use noc_ops::Tally;
use ratatui::Terminal;
use ratatui::backend::TestBackend;
use ratatui::style::Modifier;

use super::*;
use crate::tui::glyphs::Glyphs;
use crate::tui::keymap::{Extra, Resolved};
use crate::tui::spinner;

fn draw_at(view: &mut JobView, now: Instant) -> String {
    draw_in(12, view, now)
}

/// The window drawn at `now` on a terminal `height` rows high.
fn draw_in(height: u16, view: &mut JobView, now: Instant) -> String {
    let mut terminal = Terminal::new(TestBackend::new(80, height)).unwrap();
    terminal
        .draw(|frame| {
            let spin = Spin::new(now, now, false, Glyphs::PLAIN.dots);
            view.render(frame, frame.area(), &Theme::terminal(), (now, &spin));
        })
        .unwrap();
    terminal.backend().to_string()
}

/// The title line of the window drawn at `now` with turning spinners, the line of its gauge,
/// and which cells of the bar of a gauge not known yet are dim.
fn busy_lines(view: &mut JobView, now: Instant) -> (String, String, Vec<bool>) {
    let mut terminal = Terminal::new(TestBackend::new(80, 12)).unwrap();
    terminal
        .draw(|frame| {
            let spin = Spin::new(now, now, true, Glyphs::PLAIN.dots);
            view.render(frame, frame.area(), &Theme::terminal(), (now, &spin));
        })
        .unwrap();
    let buffer = terminal.backend().buffer();
    let line = |y: u16| -> String {
        (0..buffer.area.width)
            .map(|x| buffer[(x, y)].symbol())
            .collect::<String>()
            .trim()
            .to_owned()
    };
    let find = |what: &[char]| (0..buffer.area.height).find(|&y| line(y).contains(what));
    let (title, gauge) = (find(&['╔']).unwrap(), find(&['▒', '%']).unwrap());
    // The bar, inside the frame and its margin.
    let dim = (4..76)
        .filter(|&x| buffer[(x, gauge)].symbol() == "▒")
        .map(|x| buffer[(x, gauge)].modifier.contains(Modifier::DIM))
        .collect();
    (line(title), line(gauge), dim)
}

#[test]
fn until_how_far_it_is_is_known_the_gauge_is_a_skeleton_that_a_shine_crosses() {
    let start = Instant::now();
    let mut view = JobView::new("Delete".to_owned(), "Deleting".to_owned());
    view.wait();
    let (title, gauge, dim) = busy_lines(&mut view, start);
    assert!(title.contains("═ Delete ═"), "{title}");
    assert!(gauge.contains("▒▒▒▒▒▒") && !gauge.contains('%'), "{gauge}");
    // Nothing follows it while the job waits its turn: it takes the whole width.
    assert_eq!(dim.len(), 72);
    assert!(dim.iter().all(|dim| *dim), "{dim:?}");
    // The shine starts with the delay of every spinner, and no dots turn in the title.
    let (title, _, dim) = busy_lines(&mut view, start + spinner::DELAY + secs(1) / 2);
    assert!(title.contains("═ Delete ═"), "{title}");
    assert_eq!(dim.iter().filter(|dim| !**dim).count(), 9, "{dim:?}");
    // As it counts, it still takes the whole width, the size under it; it turns at the end of
    // the bar and runs back: eight cells after the last.
    view.scanning(found(0), start);
    let back = start + spinner::DELAY + Duration::from_millis(40) * 79;
    let (_, _, dim) = busy_lines(&mut view, back);
    assert_eq!(dim.len(), 72);
    let lit: Vec<usize> = (0..dim.len()).filter(|x| !dim[*x]).collect();
    assert_eq!(lit, (59..=67).collect::<Vec<_>>());
    // A stop leaves it still.
    view.abort();
    let (_, _, dim) = busy_lines(&mut view, start + spinner::DELAY + secs(1) / 2);
    assert!(dim.iter().all(|dim| *dim), "{dim:?}");
    // Once it is known, the gauge fills, with its percentage.
    view.working("/srv/a".to_owned(), None, Counts::default(), start);
    let (_, gauge, _) = busy_lines(&mut view, start + secs(1));
    assert!(gauge.contains('%'), "{gauge}");
}

/// The style of the first cell of `text` in the window drawn at `now` in mc's colors.
fn style_of(view: &mut JobView, now: Instant, text: &str) -> ratatui::style::Style {
    style_in(view, now, (text, 0))
}

/// The style of the cell `cell` cells into `text`, as [`style_of`] draws it.
fn style_in(view: &mut JobView, now: Instant, (text, cell): (&str, u16)) -> ratatui::style::Style {
    let mut terminal = Terminal::new(TestBackend::new(80, 16)).unwrap();
    terminal
        .draw(|frame| {
            let spin = Spin::new(now, now, false, Glyphs::PLAIN.dots);
            view.render(frame, frame.area(), &mc_colors(), (now, &spin));
        })
        .unwrap();
    let buffer = terminal.backend().buffer();
    for y in 0..buffer.area.height {
        let line: String = (0..buffer.area.width)
            .map(|x| buffer[(x, y)].symbol())
            .collect();
        if let Some(at) = line.find(text) {
            let x = u16::try_from(line[..at].chars().count()).unwrap();
            return buffer[(x + cell, y)].style();
        }
    }
    panic!("{text:?} not drawn");
}

fn mc_colors() -> Theme {
    Theme::by_name("mc-classic", crate::tui::theme::ColorDepth::TrueColor).unwrap()
}

fn draw(view: &mut JobView) -> String {
    draw_at(view, Instant::now())
}

/// Whether the line of the gauge not known yet in `text` ends with `end`.
fn gauge_ends(text: &str, end: &str) -> bool {
    let gauge = text.lines().find(|line| line.contains('▒'));
    gauge.is_some_and(|line| line.ends_with(&format!("{end}  \"")))
}

/// The rows of the window in `text`, inside its frame and the blanks around them.
fn rows(text: &str) -> Vec<&str> {
    let rows = text.lines().map(|line| line.trim_matches(['"', ' ', '║']));
    rows.collect()
}

/// The rows under the gauges of the window in `text`, the file's first.
fn unders(text: &str) -> Vec<&str> {
    let rows = rows(text);
    let gauge = |row: &str| row.contains(['█', '░', '▒']);
    (1..rows.len())
        .filter(|&at| gauge(rows[at - 1]))
        .map(|at| rows[at])
        .collect()
}

/// The row under the gauge of the job in `text`.
fn under_job(text: &str) -> &str {
    unders(text).last().copied().unwrap_or_default()
}

fn secs(seconds: u64) -> Duration {
    Duration::from_secs(seconds)
}

/// `items` found as a job counts, with no directories nor bytes.
fn found(items: u64) -> Found {
    Found {
        items,
        ..Found::default()
    }
}

/// A copy of 100 MiB, with `done` and `copied` MiB of it.
fn copying(done: u64, copied: u64) -> Counts {
    Counts {
        done: 1,
        total: 2,
        dirs: Some(Tally::default()),
        bytes_done: done * MIB,
        bytes_total: 100 * MIB,
        bytes_copied: copied * MIB,
        ..Counts::default()
    }
}

#[test]
fn shows_counting_then_progress() {
    let start = Instant::now();
    let mut view = JobView::new("Delete".to_owned(), "Deleting".to_owned()).paced_by_entries();
    view.scanning(found(0), start);
    let text = draw_at(&mut view, start);
    assert!(
        text.contains("║ F: 0   D: 0 ") && !text.contains("S: ") && !text.contains("E: "),
        "every kind, even of none, and nothing of what it has not left: {text}"
    );
    assert_eq!(
        under_job(&text),
        "0B",
        "a size under the gauge, of none too: {text}"
    );
    let found = Found {
        items: 42,
        dirs: 2,
        bytes: 1536,
        ..Found::default()
    };
    view.scanning(found, start);
    let text = draw_at(&mut view, start + secs(12));
    assert!(text.contains("Counting"), "{text}");
    assert!(text.contains("║ F: 40   D: 2 "), "{text}");
    assert!(
        text.contains(" Time: 0:12 ║"),
        "the time it counted: {text}"
    );
    // Where its bytes will be, and no pace for a job that goes by its entries.
    assert_eq!(under_job(&text), "1.5K", "{text}");
    // A kind it has none of stays.
    view.scanning(Found { dirs: 42, ..found }, start);
    assert!(draw_at(&mut view, start).contains("║ F: 0   D: 42 "));
    view.scanning(Found { dirs: 0, ..found }, start);
    assert!(draw_at(&mut view, start).contains("║ F: 42   D: 0 "));

    let counts = Counts {
        done: 3,
        total: 12,
        dirs: Some(Tally { done: 1, total: 2 }),
        ..Counts::default()
    };
    view.working("/srv/www/index.html".to_owned(), None, counts, start);
    insta::assert_snapshot!(draw_at(&mut view, start + secs(75)));
    // Dirs alone, and entries while it cannot tell them apart, as a move renames.
    let dirs = Some(Tally { done: 3, total: 12 });
    view.working(String::new(), None, Counts { dirs, ..counts }, start);
    assert!(draw(&mut view).contains("║ F: 0/0   D: 3/12 "));
    view.working(
        String::new(),
        None,
        Counts {
            dirs: None,
            ..counts
        },
        start,
    );
    let text = draw(&mut view);
    // No line for bytes not known yet, nor a pace: the counts come right under the gauge.
    assert!(under_job(&text).starts_with("3/12 "), "{text}");
    assert!(!text.contains("-/-") && !text.contains("-:--"), "{text}");

    // With bytes, a job that goes by them has them under its gauge: as it counts, the size it
    // found alone, as its pace is not known yet.
    let mut view = JobView::new("Copy".to_owned(), "Copying".to_owned());
    view.scanning(found, start);
    let text = draw(&mut view);
    assert_eq!(under_job(&text), "1.5K", "{text}");
    let counts = Counts {
        done: 1,
        total: 2,
        dirs: Some(Tally::default()),
        bytes_done: 1536,
        bytes_total: 2048,
        bytes_copied: 1536,
        ..Counts::default()
    };
    view.working("big".to_owned(), None, counts, start);
    let text = draw(&mut view);
    assert!(text.contains("║ F: 1/2   D: 0/0 "), "{text}");
    assert!(text.contains(" 75.0% ║"), "{text}");
    let under = under_job(&text);
    assert!(under.starts_with("1.5K/2.0K     Speed: - "), "{text}");
    assert!(under.ends_with(" ETA: -:--"), "{text}");

    view.abort();
    assert!(draw(&mut view).contains("Aborting"));

    let mut view = JobView::new("Copy".to_owned(), "Copying".to_owned());
    view.wait();
    let text = draw(&mut view);
    assert!(text.contains("Waiting for other jobs"), "{text}");
    // Nothing known yet: its gauge alone across, under the line across, with no counts.
    assert!(!text.contains("F: ") && !text.contains("Time: "), "{text}");
    assert_eq!(text.matches('╟').count(), 2, "{text}");
    assert!(under_job(&text).starts_with('╟'), "{text}");
    let across = format!("║ {} ║", "▒".repeat(72));
    assert!(gauge_ends(&text, &across), "{text}");
    let style = style_of(&mut view, Instant::now(), "Waiting for other jobs");
    assert_eq!(
        style.fg,
        mc_colors().disabled.fg,
        "faint, as it does nothing"
    );
    assert!(view.ratio() < f64::EPSILON);
    assert!(!view.ticking(), "nothing to time yet");
}

#[test]
fn a_copy_shows_where_each_entry_goes() {
    let start = Instant::now();
    let mut view = JobView::new("Copy".to_owned(), "Copying".to_owned())
        .between("/home/u/photos".to_owned(), "nas:/backup".to_owned());
    // Until the first entry, from the directory of what it copies to where it copies it, under
    // what it does.
    let shows = |view: &mut JobView, doing: &str| {
        let text = draw_in(14, view, start);
        let at: Vec<_> = [doing, "/home/u/photos", "to", "nas:/backup"]
            .iter()
            .map(|line| text.find(&format!("║ {line} ")))
            .collect();
        at.iter().all(Option::is_some) && at.is_sorted()
    };
    view.wait();
    assert!(shows(&mut view, "Waiting for other jobs to finish…"));
    view.scanning(found(3), start);
    assert!(shows(&mut view, "Counting…"));
    // Then each entry, and where it goes, under the name it takes.
    let current = "/home/u/photos/2024/IMG_0001.jpg".to_owned();
    let target = "nas:/backup/2024/IMG_0001_2.jpg".to_owned();
    let counts = Counts {
        file: Some(Tally {
            done: 3 * MIB,
            total: 4 * MIB,
        }),
        ..copying(25, 25)
    };
    view.working(current, Some(target), counts, start);
    insta::assert_snapshot!(draw_in(15, &mut view, start + secs(10)));
    // As it counts again, as a move does after its renames.
    view.scanning(found(3), start + secs(10));
    assert!(shows(&mut view, "Counting…"));
}

#[test]
fn the_file_at_hand_has_a_gauge_of_its_own_among_more_files() {
    let start = Instant::now();
    let at = start + secs(10);
    let with = |file| Counts {
        file,
        ..copying(25, 25)
    };
    let file = |done: u64, total: u64| {
        Some(Tally {
            done: done * MIB,
            total: total * MIB,
        })
    };
    // The rows of gauges that show how far they are, and of those with nothing to measure.
    let gauges = |view: &mut JobView| {
        let text = draw_in(15, view, at);
        let rows = |part: char| text.lines().filter(|line| line.contains(part)).count();
        (rows('░'), rows('▒'))
    };
    // Whether the gauge of the job comes right under `target` and the line across, alone, with
    // no row left for the file.
    let right_under = |view: &mut JobView, target: &str| {
        let text = draw_in(15, view, at);
        let lines: Vec<_> = text.lines().collect();
        let row = lines
            .iter()
            .position(|line| line.contains(&format!("║ {target} ")));
        let gauge =
            row.is_some_and(|row| lines[row + 1].contains('╟') && lines[row + 2].contains('░'));
        gauge && gauges(view) == (1, 0)
    };
    let copy = |by_bytes: bool| {
        let view = JobView::new("Copy".to_owned(), "Copying".to_owned());
        let view = if by_bytes {
            view
        } else {
            view.paced_by_entries()
        };
        view.between("/src".to_owned(), "/dst".to_owned())
    };
    let at_entry = |view: &mut JobView, name: &str, file| {
        let (current, target) = (format!("/src/{name}"), format!("/dst/{name}"));
        view.working(current, Some(target), with(file), start);
    };
    // From its first report on, as it counted two files; faint and empty for what has no data,
    // as a directory or an empty file.
    let mut view = copy(true);
    at_entry(&mut view, "dir", None);
    assert_eq!(gauges(&mut view), (1, 1));
    at_entry(&mut view, "dir/a.iso", file(55, 100));
    insta::assert_snapshot!(draw_in(15, &mut view, at));
    for file in [None, file(0, 0)] {
        at_entry(&mut view, "dir/sub", file);
        assert_eq!(gauges(&mut view), (1, 1), "{file:?}");
    }
    // A pause holds it still, faint.
    at_entry(&mut view, "dir/a.iso", file(55, 100));
    view.pause(true, at);
    let style = style_of(&mut view, at, "█");
    assert_eq!(style.fg, mc_colors().disabled.fg);
    // As a move counts what it could not rename, it stays, so that the window keeps its size,
    // and the shine crosses the gauge of the job alone.
    view.pause(false, at);
    view.scanning(found(3), at);
    assert_eq!(gauges(&mut view), (0, 2));
    let now = at + spinner::DELAY + secs(1) / 2;
    let mut terminal = Terminal::new(TestBackend::new(80, 15)).unwrap();
    terminal
        .draw(|frame| {
            let spin = Spin::new(now, now, true, Glyphs::PLAIN.dots);
            view.render(frame, frame.area(), &Theme::terminal(), (now, &spin));
        })
        .unwrap();
    let buffer = terminal.backend().buffer();
    let bar = |y: u16| (4..76).filter(move |&x| buffer[(x, y)].symbol() == "▒");
    let dim = |y: u16| bar(y).all(|x| buffer[(x, y)].modifier.contains(Modifier::DIM));
    let bars: Vec<u16> = (0..15).filter(|&y| bar(y).next() == Some(4)).collect();
    assert_eq!(
        bars.iter().map(|&y| dim(y)).collect::<Vec<_>>(),
        [true, false]
    );
    // The file's ends where a gauge with its percentage does; the job's runs across, the size it
    // found under it.
    let ends: Vec<_> = bars.iter().map(|&y| bar(y).next_back()).collect();
    assert_eq!(ends, [Some(68), Some(75)]);

    // One file, alone or in a directory, would have the gauge of the job; a move cannot tell its
    // files from its directories while it renames; and a job that goes by its entries, as a
    // delete, has none, as its files take no longer for their bytes.
    let one = Counts {
        done: 0,
        total: 1,
        ..with(file(55, 100))
    };
    let in_a_dir = Counts {
        dirs: Some(Tally { done: 1, total: 1 }),
        ..with(file(55, 100))
    };
    let renaming = Counts {
        total: 3,
        dirs: None,
        ..with(None)
    };
    let many = with(file(55, 100));
    for (by_bytes, counts) in [
        (true, one),
        (true, in_a_dir),
        (true, renaming),
        (false, many),
    ] {
        let mut view = copy(by_bytes);
        let (current, target) = ("/src/a.iso".to_owned(), "/dst/a.iso".to_owned());
        view.working(current, Some(target), counts, start);
        assert!(right_under(&mut view, "/dst/a.iso"), "{counts:?}");
    }
}

#[test]
fn the_bytes_go_under_the_gauges_and_the_speed_stays_in_place() {
    let start = Instant::now();
    let mut view = JobView::new("Copy".to_owned(), "Copying".to_owned());
    let at = |view: &mut JobView, file| {
        let counts = Counts {
            file,
            ..copying(25, 25)
        };
        view.working("a".to_owned(), None, counts, start);
        draw_in(15, view, start)
    };
    // Where the bar of each gauge ends, and where the speed is under each.
    let bars = |text: &str| -> Vec<Option<usize>> {
        let rows = text.lines().filter(|line| line.contains(['░', '▒']));
        rows.map(|line| line.chars().collect::<Vec<_>>())
            .map(|cells| cells.iter().rposition(|&cell| "█░▒".contains(cell)))
            .collect()
    };
    let speeds = |text: &str| -> Vec<Option<usize>> {
        unders(text).iter().map(|row| row.find("Speed: ")).collect()
    };
    let file = |done, total| Some(Tally { done, total });
    // Each pair against the left side, as it is written, and the speed after room for the
    // widest.
    let text = at(&mut view, file(512, 2048));
    let [file_row, job_row] = unders(&text)[..] else {
        panic!("{text}");
    };
    assert!(file_row.starts_with("512B/2.0K     Speed: - "), "{text}");
    assert!(job_row.starts_with("25.0M/100M    Speed: - "), "{text}");
    let (bar, speed) = (bars(&text), speeds(&text));
    assert_eq!(bar[0], bar[1], "{text}");
    // Wider sizes leave the bars as long and the speed where it is, an empty file has a size of
    // nothing and no pace, and a directory nothing; the bars end where the others do.
    let text = at(&mut view, file(1000, 1023));
    assert!(
        unders(&text)[0].starts_with("1000B/1023B   Speed: "),
        "{text}"
    );
    assert_eq!((bars(&text), speeds(&text)), (bar.clone(), speed), "{text}");
    let text = at(&mut view, file(0, 0));
    assert_eq!(unders(&text)[0], "0B/0B", "{text}");
    assert_eq!(bars(&text), bar, "{text}");
    let text = at(&mut view, None);
    assert_eq!(unders(&text)[0], "", "{text}");
    assert_eq!(bars(&text), bar, "{text}");
    // A pause leaves them faint, as their gauges.
    at(&mut view, file(512, 2048));
    view.pause(true, start);
    for text in ["25.0M/100M", "Speed: ", "ETA: "] {
        let style = style_of(&mut view, start, text);
        assert_eq!(style.fg, mc_colors().disabled.fg, "{text}");
    }
}

#[test]
fn what_a_job_left_follows_its_counts_and_its_numbers_stand_out() {
    let start = Instant::now();
    let mut view = JobView::new("Copy".to_owned(), "Copying".to_owned());
    // Its files and its directories show from the start, a kind there is none of too; what it
    // left, only once there is some.
    view.working("a".to_owned(), None, copying(1, 1), start);
    let text = draw(&mut view);
    assert!(text.contains("║ F: 1/2   D: 0/0 "), "{text}");
    assert!(!text.contains("S: ") && !text.contains("E: "), "{text}");
    let plain = style_of(&mut view, start, "F: ");
    // The number alone stands out, in bold: in the color of what warns for the entries
    // skipped, in that of errors for the failures.
    let setbacks = Setbacks {
        skipped: 12,
        errors: 2,
    };
    let counts = Counts {
        setbacks,
        ..copying(1, 1)
    };
    view.working("a".to_owned(), None, counts, start);
    let text = draw(&mut view);
    assert!(text.contains("D: 0/0   S: 12   E: 2 "), "{text}");
    let theme = mc_colors();
    for (text, word, number) in [
        ("S: 12", 3, theme.dialog_warning_text),
        ("E: 2", 3, theme.dialog_error_text),
    ] {
        assert_eq!(style_of(&mut view, start, text), plain, "{text}");
        for cell in word..u16::try_from(text.len()).unwrap() {
            let style = style_in(&mut view, start, (text, cell));
            assert_eq!(style.fg, number.fg, "{text}");
            assert!(style.add_modifier.contains(Modifier::BOLD), "{text}");
        }
    }
    // As the job counts too.
    let setbacks = Setbacks {
        skipped: 0,
        errors: 1,
    };
    view.scanning(
        Found {
            setbacks,
            ..found(3)
        },
        start,
    );
    let text = draw(&mut view);
    assert!(
        text.contains("Counting") && text.contains("║ F: 3   D: 0   E: 1 "),
        "{text}"
    );
    let style = style_in(&mut view, start, ("E: 1", 3));
    assert_eq!(style.fg, theme.dialog_error_text.fg);
}

#[test]
fn the_time_of_a_job_stays_whole_right_of_counts_too_long() {
    let start = Instant::now();
    let mut view = JobView::new("Copy".to_owned(), "Copying".to_owned());
    let big = 123_456_789;
    let counts = Counts {
        done: big,
        total: 10 * big,
        dirs: Some(Tally {
            done: big,
            total: 2 * big,
        }),
        setbacks: Setbacks {
            skipped: big,
            errors: big,
        },
        ..copying(1, 1)
    };
    view.working("a".to_owned(), None, counts, start);
    let text = draw_at(&mut view, start);
    let line = text.lines().find(|line| line.contains("F: ")).unwrap();
    assert!(line.ends_with("» Time: 0:00 ║  \""), "{text}");
}

#[test]
fn a_delete_counts_bytes_but_goes_by_its_entries() {
    // Removing a big file takes no longer than a small one: the bytes say how much has gone,
    // but the gauge follows the entries, and there is no speed nor time left.
    let start = Instant::now();
    let mut view = JobView::new("Delete".to_owned(), "Deleting".to_owned()).paced_by_entries();
    for second in 0..=10 {
        let counts = Counts {
            done: second,
            total: 40,
            dirs: Some(Tally { done: 0, total: 4 }),
            bytes_done: second * 300 * 1024,
            bytes_total: 4096 * 1024,
            bytes_copied: 0,
            ..Counts::default()
        };
        view.working("a".to_owned(), None, counts, start + secs(second));
    }
    let text = draw_at(&mut view, start + secs(10));
    assert!(text.contains("║ F: 10/36   D: 0/4 "), "{text}");
    assert!(text.contains(" 25.0% ║"), "by entries: {text}");
    assert_eq!(under_job(&text), "2.9M/4.0M", "{text}");
    assert!(
        text.contains("Time: 0:10") && !text.contains("ETA") && !text.contains("Speed"),
        "{text}"
    );
    assert!((view.ratio() - 0.25).abs() < f64::EPSILON);
    assert!(!view.moves_data(), "no time left in the list of jobs");
    let summary = view.summary(start + secs(10));
    assert_eq!((summary.speed.as_str(), summary.left.as_str()), ("", ""));
}

#[test]
fn recursive_permissions_show_processed_files_and_directories_without_totals() {
    let start = Instant::now();
    let mut view = JobView::new(fl!("permissions-title"), fl!("attributes-changing")).recursive();
    let text = draw_at(&mut view, start);
    assert!(text.contains("Changing permissions"), "{text}");
    assert!(under_job(&text).starts_with("F: 0   D: 0 "), "{text}");

    let counts = Counts {
        done: 7,
        dirs: Some(Tally { done: 2, total: 0 }),
        setbacks: Setbacks {
            skipped: 3,
            errors: 1,
        },
        ..Counts::default()
    };
    view.working("/srv/site".to_owned(), None, counts, start);
    let now = start + secs(12);
    let text = draw_at(&mut view, now);
    assert!(
        text.contains("Changing permissions") && text.contains("/srv/site"),
        "{text}"
    );
    assert!(
        text.contains('▒') && !text.contains('%') && !text.contains("ETA"),
        "{text}"
    );
    let line = under_job(&text);
    assert!(line.starts_with("F: 5   D: 2   S: 3   E: 1 "), "{text}");
    assert!(line.ends_with("Time: 0:12"), "{text}");
    assert!(!view.single() && view.more());
    let summary = view.summary(now);
    assert_eq!(summary.state, "Changing permissions");
    assert_eq!(summary.current, "/srv/site");
    assert!(summary.speed.is_empty() && summary.left.is_empty());
}

#[test]
fn queued_recursive_permissions_start_without_counting_and_can_pause() {
    let start = Instant::now();
    let mut view = JobView::new(fl!("permissions-title"), fl!("attributes-changing")).recursive();
    view.wait();
    assert_eq!(view.summary(start).state, "waiting");
    view.scanning(Found::default(), start);
    assert_eq!(view.summary(start).state, "Changing permissions");
    view.working("/srv".to_owned(), None, Counts::default(), start);
    assert!(view.shining().is_some());
    assert_eq!(view.dialog.letters(), ['b', 'p', 'a']);
    view.pause(true, start + secs(2));
    assert!(view.shining().is_none());
    assert_eq!(view.dialog.letters(), ['b', 'r', 'a']);
    view.pause(false, start + secs(10));
    assert!(view.shining().is_some());
    assert!(draw_at(&mut view, start + secs(11)).contains("Time: 0:03"));
    view.abort();
    assert!(view.shining().is_none());
    assert_eq!(view.summary(start + secs(11)).state, "aborting");
}

#[test]
fn a_copy_shows_its_time_speed_and_time_left() {
    let start = Instant::now();
    let mut view = JobView::new("Copy".to_owned(), "Copying".to_owned());
    view.working("big".to_owned(), None, copying(0, 0), start);
    let text = draw_at(&mut view, start + Duration::from_millis(400));
    assert!(text.contains(" Time: 0:00 ║"), "{text}");
    let under = under_job(&text);
    assert!(
        under.contains(" Speed: - ") && under.ends_with(" ETA: -:--"),
        "{text}"
    );

    for second in 1..=10 {
        let counts = Counts {
            file: Some(Tally {
                done: 2 * second * MIB,
                total: 50 * MIB,
            }),
            ..copying(2 * second, 2 * second)
        };
        view.working("big".to_owned(), None, counts, start + secs(second));
    }
    insta::assert_snapshot!(draw_at(&mut view, start + secs(10)));
    let summary = view.summary(start + secs(10));
    assert_eq!(
        (summary.speed.as_str(), summary.left.as_str()),
        ("2.0M/s", "ETA 0:40")
    );
}

#[test]
fn the_speed_stays_in_place_and_the_times_line_up_their_colons() {
    let start = Instant::now();
    let mut view = JobView::new("Copy".to_owned(), "Copying".to_owned());
    // Where the speed is under the gauge of the job, and where the colons of its time left and
    // of the time the job has worked are.
    let places = |text: &str| {
        let rows = rows(text);
        let colon = |word: &str| {
            let row = rows.iter().find(|row| row.contains(word)).unwrap();
            row.chars().count() - row.split(word).nth(1).unwrap().chars().count()
        };
        (
            under_job(text).find("Speed: "),
            colon("ETA:"),
            colon("Time:"),
        )
    };
    view.working("a".to_owned(), None, copying(0, 0), start);
    let text = draw_at(&mut view, start);
    assert!(
        under_job(&text).starts_with("0B/100M       Speed: - "),
        "{text}"
    );
    let (speed, eta, time) = places(&text);
    assert_eq!(eta, time, "{text}");
    // 2 KiB a second: more than ten hours left, which the time makes room for, so that the
    // colons stay in a column.
    for second in 1..=30 {
        let counts = Counts {
            bytes_done: second * 2 * 1024,
            bytes_copied: second * 2 * 1024,
            ..copying(0, 0)
        };
        view.working("a".to_owned(), None, counts, start + secs(second));
    }
    let text = draw_at(&mut view, start + secs(30));
    let under = under_job(&text);
    assert!(under.starts_with("60.0K/100M    Speed: 2.0K/s "), "{text}");
    assert!(under.ends_with(" ETA: 14:12:50"), "{text}");
    assert!(text.contains(" Time:     0:30 ║"), "{text}");
    assert_eq!(places(&text), (speed, eta - 4, time - 4), "{text}");
}

#[test]
fn the_file_at_hand_has_a_speed_and_a_time_left_of_its_own() {
    let start = Instant::now();
    let mut view = JobView::new("Copy".to_owned(), "Copying".to_owned());
    // The `entry`th of three files of 40 MiB, `done` MiB into it, `copied` MiB moved in all,
    // at `millis`; then the rows of the gauges, the file's first.
    let at = |view: &mut JobView, (entry, done, copied): (u64, u64, u64), millis: u64| {
        let counts = Counts {
            done: entry,
            total: 3,
            dirs: Some(Tally::default()),
            bytes_done: (entry * 40 + done) * MIB,
            bytes_total: 120 * MIB,
            bytes_copied: copied * MIB,
            file: Some(Tally {
                done: done * MIB,
                total: 40 * MIB,
            }),
            ..Counts::default()
        };
        let now = start + Duration::from_millis(millis);
        view.working("a".to_owned(), None, counts, now);
        let text = draw_in(15, view, now);
        let rows: Vec<String> = unders(&text).into_iter().map(str::to_owned).collect();
        rows
    };
    let unknown = |row: &str| row.contains(" Speed: - ") && row.ends_with(" ETA: -:--");
    let rows = at(&mut view, (0, 0, 0), 0);
    assert!(unknown(&rows[0]), "{rows:#?}");
    // 2 MiB a second: what is left of the file at that speed.
    for second in 1..=10 {
        at(&mut view, (0, 2 * second, 2 * second), second * 1000);
    }
    let rows = at(&mut view, (0, 20, 20), 10_000);
    assert!(rows[0].contains(" Speed: 2.0M/s "), "{rows:#?}");
    assert!(rows[0].ends_with(" ETA: 0:10"), "{rows:#?}");
    let speed = |row: &String| row.find("Speed: ");
    assert_eq!(speed(&rows[0]), speed(&rows[1]), "{rows:#?}");
    // The next file starts its speed over, at 4 MiB a second, while the job's goes on.
    for second in 11..=20 {
        at(&mut view, (0, 2 * second, 2 * second), second * 1000);
    }
    let rows = at(&mut view, (1, 0, 40), 20_000);
    assert!(unknown(&rows[0]), "{rows:#?}");
    assert!(rows[1].contains(" Speed: 2.0M/s "), "{rows:#?}");
    for second in 21..=23 {
        let done = 4 * (second - 20);
        at(&mut view, (1, done, 40 + done), second * 1000);
    }
    let rows = at(&mut view, (1, 12, 52), 23_000);
    assert!(rows[0].contains(" Speed: 4.0M/s "), "{rows:#?}");
    assert!(rows[0].ends_with(" ETA: 0:07"), "{rows:#?}");
    assert!(rows[1].contains(" Speed: 3.2M/s "), "{rows:#?}");
    // A retry takes it back to its start: its speed starts over too.
    let rows = at(&mut view, (1, 0, 52), 23_200);
    assert!(unknown(&rows[0]), "{rows:#?}");
}

#[test]
fn time_waiting_for_an_answer_does_not_count() {
    let start = Instant::now();
    let mut view = JobView::new("Copy".to_owned(), "Copying".to_owned());
    for second in 0..=5 {
        let counts = copying(second, second);
        view.working("a".to_owned(), None, counts, start + secs(second));
    }
    // A question after 5 seconds stays open for an hour.
    view.ask(start + secs(5));
    assert!(!view.ticking());
    // Reports that were on their way change nothing.
    view.working("a".to_owned(), None, copying(5, 5), start + secs(6));
    assert!(!view.ticking());
    let open = start + secs(3605);
    let timing = view.timing(open).unwrap();
    assert_eq!(timing.elapsed, secs(5));
    view.answered(open);
    assert!(view.ticking());

    for second in 6..=10 {
        let counts = copying(second, second);
        view.working("a".to_owned(), None, counts, open + secs(second - 5));
    }
    let timing = view.timing(open + secs(5)).unwrap();
    assert_eq!(timing.elapsed, secs(10));
    let speed = timing.speed.unwrap();
    assert!((speed - 1024.0 * 1024.0).abs() < 1.0, "1 MiB/s: {speed}");
    assert_eq!(timing.left.map(whole_seconds), Some(90));
    let text = draw_at(&mut view, open + secs(5));
    assert!(text.contains(" Time: 0:10 ║"), "{text}");
    let under = under_job(&text);
    assert!(
        under.contains(" Speed: 1.0M/s ") && under.ends_with(" ETA: 1:30"),
        "{text}"
    );
}

#[test]
fn skipped_and_retried_bytes_do_not_bend_the_speed() {
    let start = Instant::now();
    let mut view = JobView::new("Copy".to_owned(), "Copying".to_owned());
    // 1 MiB a second for 10 seconds, then 15 MiB skipped at once, then a retry that takes
    // 12 MiB back to the start of a file: the speed follows the bytes that moved.
    for second in 0..=10 {
        view.working(
            "a".to_owned(),
            None,
            copying(second, second),
            start + secs(second),
        );
    }
    view.working("b".to_owned(), None, copying(25, 10), start + secs(10));
    let timing = view.timing(start + secs(10)).unwrap();
    assert!((timing.speed.unwrap() - 1024.0 * 1024.0).abs() < 1.0);
    assert_eq!(timing.left.map(whole_seconds), Some(75));
    view.working("c".to_owned(), None, copying(14, 11), start + secs(11));
    let timing = view.timing(start + secs(11)).unwrap();
    assert!((timing.speed.unwrap() - 1024.0 * 1024.0).abs() < 1.0);
    let forecast = view.forecast.left(secs(11), &copying(14, 11));
    assert_eq!(forecast.map(whole_seconds), Some(86));
    // The time left shown moves there from the 74 seconds counted down, halfway at once.
    assert_eq!(timing.left.map(whole_seconds), Some(80));
}

#[test]
fn the_speed_and_the_time_left_change_with_the_second_shown() {
    let start = Instant::now();
    let mut view = JobView::new("Copy".to_owned(), "Copying".to_owned());
    for second in 0..=10 {
        view.working(
            "a".to_owned(),
            None,
            copying(second, second),
            start + secs(second),
        );
    }
    let shown = view.timing(start + secs(10)).unwrap();
    // A burst of 3 MiB within the second that shows changes neither.
    let burst = start + Duration::from_millis(10_300);
    view.working("a".to_owned(), None, copying(13, 13), burst);
    let timing = view.timing(start + Duration::from_millis(10_400)).unwrap();
    assert_eq!((timing.speed, timing.left), (shown.speed, shown.left));
    assert_eq!(timing.elapsed, Duration::from_millis(10_400));
    // The time shows 0:11 from 10.5 seconds on, and they follow.
    let timing = view.timing(start + Duration::from_millis(10_500)).unwrap();
    let speed = timing.speed.unwrap();
    assert!(speed > 1.4 * 1024.0 * 1024.0, "{speed}");
    assert_ne!(timing.left, shown.left);
}

#[test]
fn a_batch_of_reports_counts_as_its_reports_one_by_one() {
    const MIB: u64 = 1024 * 1024;
    let start = Instant::now();
    // Twenty files of 3 MiB, each opened in a tenth of a second, then six chunks of half a
    // mebibyte, one each twentieth.
    let mut reports = Vec::new();
    let mut at = start;
    for file in 0..20 {
        for chunk in 0..=6 {
            let bytes = file * 3 * MIB + chunk * MIB / 2;
            let counts = Counts {
                done: file,
                total: 20,
                bytes_done: bytes,
                bytes_total: 60 * MIB,
                bytes_copied: bytes,
                ..Counts::default()
            };
            reports.push((at, counts));
            at += Duration::from_millis(if chunk == 0 { 100 } else { 50 });
        }
    }
    let mut one_by_one = JobView::new("Copy".to_owned(), "Copying".to_owned());
    let mut batched = JobView::new("Copy".to_owned(), "Copying".to_owned());
    for batch in reports.chunks(5) {
        for &(at, counts) in batch {
            one_by_one.working("a".to_owned(), None, counts, at);
        }
        let (&(at, counts), before) = batch.split_last().unwrap();
        for &(at, counts) in before {
            batched.passed(counts, at);
        }
        batched.working("a".to_owned(), None, counts, at);
        let now = at + Duration::from_millis(5);
        assert_eq!(batched.look(now), one_by_one.look(now));
    }
    let end = at + Duration::from_millis(5);
    assert!(
        batched.timing(end).unwrap().left.is_some(),
        "it shows a time left"
    );
}

#[test]
fn reports_taken_late_count_when_they_were_made_and_show_at_once() {
    let start = Instant::now();
    let mut view = JobView::new("Copy".to_owned(), "Copying".to_owned());
    for second in 0..=10 {
        let counts = copying(second, second);
        view.working("a".to_owned(), None, counts, start + secs(second));
    }
    // The window is drawn 30 seconds later, as the terminal comes back from another
    // program, before the reports the job made meanwhile: it looks still.
    let back = start + secs(40);
    let timing = view.timing(back).unwrap();
    assert_eq!((timing.speed, timing.left), (None, None));
    for second in 11..=40 {
        let counts = copying(second, second);
        view.working("a".to_owned(), None, counts, start + secs(second));
    }
    // They count at the times the job made them, and show within the same second: the
    // pace of a mebibyte a second, no stall, 60 MiB left.
    let timing = view.timing(back).unwrap();
    let speed = timing.speed.unwrap();
    assert!((speed - 1024.0 * 1024.0).abs() < 1.0, "1 MiB/s: {speed}");
    assert_eq!(timing.left.map(whole_seconds), Some(60));
    // A report that comes in time leaves the second as it is.
    view.working(
        "a".to_owned(),
        None,
        copying(41, 41),
        back + Duration::from_millis(100),
    );
    let again = view.timing(back + Duration::from_millis(200)).unwrap();
    assert_eq!((again.speed, again.left), (timing.speed, timing.left));
}

#[test]
fn a_report_taken_late_leaves_the_count_down_where_it_was() {
    let start = Instant::now();
    let mut view = JobView::new("Copy".to_owned(), "Copying".to_owned());
    for second in 0..=20 {
        let now = start + secs(second);
        view.working("a".to_owned(), None, copying(second, second), now);
        view.timing(now);
    }
    let shown = view
        .timing(start + secs(21))
        .unwrap()
        .left
        .map(whole_seconds);
    assert_eq!(shown, Some(79));
    // A report made 0.7 seconds after the last, with nothing more done, is taken after the
    // second was worked out: the forecast grows by a twentieth, and the time left worked out
    // again keeps counting down, rather than show the forecast as it is.
    let late = start + Duration::from_millis(20_700);
    view.working("a".to_owned(), None, copying(20, 20), late);
    let forecast = view.forecast.left(secs(21), &copying(20, 20));
    assert!(forecast.is_some_and(|left| left > secs(83)), "{forecast:?}");
    let timing = view.timing(start + secs(21)).unwrap();
    assert_eq!(timing.left.map(whole_seconds), shown);
}

#[test]
fn the_look_changes_only_with_what_the_window_shows() {
    const MIB: u64 = 1024 * 1024;
    /// Reports `done` entries and `bytes` of 100 MiB at `now`, and looks.
    fn report(view: &mut JobView, (done, bytes): (u64, u64), now: Instant) -> Look {
        let counts = Counts {
            done,
            total: 2,
            bytes_done: bytes,
            bytes_total: 100 * MIB,
            bytes_copied: bytes,
            ..Counts::default()
        };
        view.working("a".to_owned(), None, counts, now);
        view.look(now)
    }
    let start = Instant::now();
    let at = |millis| start + Duration::from_millis(millis);
    let mut view = JobView::new("Copy".to_owned(), "Copying".to_owned());
    let shown = report(&mut view, (0, 20 * MIB), at(0));
    let look = report(&mut view, (0, 20 * MIB + 1_000), at(100));
    assert_eq!(look, shown, "still 20.0M, 20%, 0:00");
    let look = report(&mut view, (0, 20 * MIB + 200 * 1024), at(200));
    assert_ne!(look, shown, "20.2M");
    let shown = look;
    assert_ne!(
        report(&mut view, (1, 20 * MIB + 200 * 1024), at(300)),
        shown,
        "1/2"
    );
    let shown = view.look(at(300));
    assert_eq!(view.look(at(499)), shown);
    assert_ne!(view.look(at(500)), shown, "0:01");
}

#[test]
fn the_time_draws_again_when_the_second_it_shows_changes() {
    let start = Instant::now();
    let at = |millis| start + Duration::from_millis(millis);
    let mut view = JobView::new("Copy".to_owned(), "Copying".to_owned());
    assert_eq!(view.next_tick(start), None, "nothing to time yet");
    view.working("a".to_owned(), None, copying(0, 0), start);
    assert_eq!(view.next_tick(at(200)), Some(at(500)));
    assert_eq!(view.next_tick(at(500)), Some(at(1_500)));
    assert_eq!(view.next_tick(at(1_499)), Some(at(1_500)));
    view.ask(at(2_000));
    assert_eq!(view.next_tick(at(9_000)), None, "it stands");
}

#[test]
fn a_host_that_says_nothing_shows_with_its_time_in_place_of_what_the_job_does() {
    let start = Instant::now();
    let at = |millis| start + Duration::from_millis(millis);
    let mut view = JobView::new("Copy".to_owned(), "Copying".to_owned());
    view.working("/srv/a".to_owned(), None, copying(10, 10), start);
    view.quiet(Some(("web".to_owned(), at(700))), false);
    let text = draw_at(&mut view, at(25_700));
    assert!(text.contains("web has not answered for 0:25"), "{text}");
    assert!(
        text.contains("{ Send to background } [ Pause ] [ Abort ]"),
        "{text}"
    );
    assert!(!text.contains("Copying"), "{text}");
    assert!(text.contains("/srv/a"), "the rest stays: {text}");
    let summary = view.summary(at(25_700));
    assert_eq!(
        (summary.state.as_str(), summary.shade),
        ("no answer", Shade::Warning)
    );
    // It stands out in a warning, beside its bar and after its icon in the color of warnings,
    // and keeps the colors of the dialog, as the rest does.
    let warning = mc_colors().callout(Callout::Warning).0.fg;
    let dialog = mc_colors().dialog.fg;
    assert_eq!(style_of(&mut view, at(25_700), "▌ ! web").fg, warning);
    assert_eq!(style_of(&mut view, at(25_700), "! web").fg, warning);
    let style = style_of(&mut view, at(25_700), "web has not answered");
    assert_eq!(style.fg, dialog);
    assert_eq!(style_of(&mut view, at(25_700), "/srv/a").fg, dialog);
    // Its time draws again at its own seconds, before those of the job's time; and while the
    // job's time stands, as a question is open.
    assert_eq!(view.next_tick(at(1_000)), Some(at(1_200)));
    view.ask(at(2_000));
    assert_eq!(view.next_tick(at(9_000)), Some(at(9_200)));

    // A host that is lost says more, and Aborting more still.
    view.away(Some("web".to_owned()));
    assert!(draw_at(&mut view, at(9_000)).contains("Waiting for web to connect…"));
    let style = style_of(&mut view, at(9_000), "▌ ! Waiting for web");
    assert_eq!(style.fg, warning, "a lost host stands out too");
    let summary = view.summary(at(9_000));
    assert_eq!(
        (summary.state.as_str(), summary.shade),
        ("offline", Shade::Warning)
    );
    view.abort();
    assert!(draw_at(&mut view, at(9_000)).contains("Aborting"));
    // What does nothing and asks nothing is faint.
    let faint = mc_colors().disabled.fg;
    assert_eq!(style_of(&mut view, at(9_000), "Aborting").fg, faint);
    assert_eq!(view.summary(at(9_000)).shade, Shade::Faint);

    // The speed and the time left are unknown at once, before the job would stand still.
    let mut view = JobView::new("Copy".to_owned(), "Copying".to_owned());
    for second in 0..=10 {
        view.working(
            "a".to_owned(),
            None,
            copying(second, second),
            start + secs(second),
        );
    }
    view.quiet(Some(("web".to_owned(), start + secs(10))), false);
    let timing = view.timing(start + secs(11)).unwrap();
    assert_eq!((timing.speed, timing.left), (None, None));
    view.quiet(None, false);
    assert!(view.timing(start + secs(12)).unwrap().speed.is_some());

    let mut view = JobView::new("Copy".to_owned(), "Copying".to_owned());
    view.working("/srv/a".to_owned(), None, copying(10, 10), start);
    view.quiet(Some(("web".to_owned(), start)), false);
    view.quiet(None, false);
    assert!(draw_at(&mut view, at(5_000)).contains("Copying"));
    assert_eq!(view.summary(at(5_000)).state, "10.0%");
}

#[test]
fn only_a_quiet_edit_upload_offers_to_stop_and_recover() {
    let start = Instant::now();
    let quiet = || Some(("web".to_owned(), start));
    let mut view = JobView::new("Copy".to_owned(), "Copying".to_owned());
    view.keep_in_front();
    assert!(rows(&draw(&mut view)).contains(&"{ Abort }"));
    view.quiet(quiet(), true);
    let text = draw_at(&mut view, start + secs(5));
    assert!(rows(&text).contains(&"{ Stop and recover… }"), "{text}");
    for key in [
        Resolved::Hotkey('a'),
        Resolved::Action(Action::Confirm),
        Resolved::Action(Action::Cancel),
    ] {
        assert_eq!(view.handle(Typed::from(key)), Some(Button::Abort));
    }
    view.quiet(None, true);
    assert!(rows(&draw(&mut view)).contains(&"{ Abort }"));
    view.quiet(quiet(), false);
    assert!(rows(&draw(&mut view)).contains(&"{ Abort }"));
}

#[test]
fn stopping_a_quiet_upload_leaves_no_active_button_even_if_the_host_replies() {
    let now = Instant::now();
    let mut view = JobView::new("Copy".to_owned(), "Copying".to_owned());
    view.keep_in_front();
    view.quiet(Some(("web".to_owned(), now)), true);
    view.abort();
    assert!(rows(&draw(&mut view)).contains(&"[ Abort ]"));
    view.quiet(None, true);
    let style = style_of(&mut view, now, "[ Abort ]");
    assert_eq!(style.fg, mc_colors().disabled.fg);
    for key in [
        Resolved::Hotkey('a'),
        Resolved::Action(Action::NextField),
        Resolved::Action(Action::Confirm),
        Resolved::Action(Action::Toggle),
        Resolved::Action(Action::Cancel),
    ] {
        assert_eq!(view.handle(Typed::from(key)), None);
    }
}

#[test]
fn the_time_left_counts_down_by_the_clock_near_the_forecast() {
    let before = |then, shown, smooth| {
        let left = Left {
            shown: secs(shown),
            smooth: secs(smooth),
        };
        Some((then, left))
    };
    let left = |before, second, forecast_millis| {
        let left = count_down(before, second, Duration::from_millis(forecast_millis));
        (whole_seconds(left.shown), whole_seconds(left.smooth))
    };
    // The first is the forecast, in whole seconds.
    assert_eq!(left(None, 10, 99_600), (100, 100));
    // On time, a second less each second.
    assert_eq!(left(before(10, 100, 100), 11, 99_000), (99, 99));
    assert_eq!(left(before(10, 100, 100), 13, 97_000), (97, 97));
    // The forecast a few seconds off for a second: it moves the smoothed one by a tenth of
    // the way, and the time left shown, within 1% of that, does not follow even where the
    // smoothed one shows another second.
    assert_eq!(left(before(10, 100, 100), 11, 103_000), (99, 99));
    assert_eq!(left(before(10, 100, 100), 11, 95_000), (99, 99));
    assert_eq!(left(before(10, 100, 100), 11, 109_500), (99, 100));
    // 1% of the smoothed one, not of the forecast: 109.9 takes it to 100.10, whose band the
    // count of 99 is below, so it shows the edge, 99.10.
    let edge = count_down(before(10, 100, 100), 11, Duration::from_millis(109_900));
    let (shown, smooth) = (edge.shown.as_secs_f64(), edge.smooth.as_secs_f64());
    assert!((shown - smooth * 0.99).abs() < 1e-9, "{edge:?}");
    assert!((smooth - 100.1).abs() < 0.01, "{edge:?}");
    // Three seconds at once, as for a window not drawn: three steps of the smoothing take
    // it to 99.54, whose band the count of 97 is below, so it shows the edge, 98.55.
    assert_eq!(left(before(10, 100, 100), 13, 106_000), (99, 100));
    // The forecast six seconds longer, and on time from then on: the time left shown comes
    // to it, in step with the smoothed forecast, and is on time a minute later.
    let mut last = before(11, 99, 99);
    for second in 12..=71 {
        let next = count_down(last, second, secs(105 - (second - 11)));
        last = Some((second, next));
    }
    assert_eq!(left(last, 72, 44_000), (44, 44));
    // Near the end the smoothing takes a second at least, which leaves it the forecast.
    let near = count_down(before(10, 12, 12), 11, Duration::from_millis(10_500));
    assert_eq!(near.smooth, Duration::from_millis(10_500));
    // Beyond a tenth, halfway there each second.
    assert_eq!(left(before(10, 100, 100), 11, 110_100), (105, 105));
    assert_eq!(left(before(10, 100, 100), 11, 151_000), (125, 125));
    assert_eq!(left(before(10, 100, 100), 11, 52_000), (76, 76));
    assert_eq!(left(before(10, 100, 100), 12, 178_000), (158, 158));
    // Up to twice as long as the forecast, or as short, halfway; beyond, the forecast.
    assert_eq!(left(before(10, 100, 100), 11, 49_600), (74, 74));
    assert_eq!(left(before(10, 100, 100), 11, 49_400), (49, 49));
    assert_eq!(left(before(10, 100, 100), 11, 198_000), (149, 149));
    assert_eq!(left(before(10, 100, 100), 11, 198_100), (198, 198));
    assert_eq!(left(before(10, 100, 100), 11, 39_000), (39, 39));
    assert_eq!(left(before(10, 36_000, 36_000), 11, 60_000), (60, 60));
    // Counted down to nothing, the forecast; to a little more, the forecast too.
    assert_eq!(left(before(10, 2, 2), 12, 30_000), (30, 30));
    assert_eq!(left(before(10, 0, 0), 11, 30_000), (30, 30));
    let little = Left {
        shown: Duration::from_millis(1_300),
        smooth: Duration::from_millis(1_300),
    };
    assert_eq!(left(Some((10, little)), 11, 30_000), (30, 30));
    // Nothing overflows.
    let most = Left {
        shown: Duration::MAX,
        smooth: Duration::MAX,
    };
    let far = count_down(Some((0, most)), 1, Duration::MAX);
    assert!(far.shown > secs(u64::MAX / 2));
}

#[test]
fn a_time_left_shown_too_long_comes_down_to_the_forecast() {
    // 10:00 shown, where 9:15 are left and the forecast says so from then on.
    let mut left = Left {
        shown: secs(600),
        smooth: secs(600),
    };
    let mut steps = Vec::new();
    for second in 11..=100 {
        let forecast = secs(555 - (second - 10));
        let next = count_down(Some((second - 1, left)), second, forecast);
        steps.push(whole_seconds(left.shown) - whole_seconds(next.shown));
        left = next;
        // Within a minute it comes within 3% of the forecast.
        if second >= 70 {
            let off = left.shown.abs_diff(forecast).as_secs_f64();
            assert!(off <= forecast.as_secs_f64() * 0.03, "{second}: {left:?}");
        }
    }
    // Down all the way: by the clock at first, while the forecast smoothed comes down,
    // then two seconds at a time or so, fewer as it comes near.
    assert!(steps[..3].iter().all(|step| *step == 1), "{steps:?}");
    assert!(steps.iter().all(|step| (1..=3).contains(step)), "{steps:?}");
    let quick = steps[60..].iter().filter(|step| **step != 1).count();
    assert!(quick <= 10, "{steps:?}");
}

#[test]
fn a_time_left_holds_still_where_the_forecast_does() {
    // The forecast stays put, as when the pace falls as fast as the work goes: the time left
    // shown never goes up, and comes to rest at the lower edge of 1% around the forecast
    // smoothed, which keeps behind it by the time it takes to follow, less a second. Short
    // of the tenth from the forecast that would move it halfway up, and again and again.
    for (forecast, rest) in [(100, 91), (250, 226), (600, 565)] {
        let mut left = Left {
            shown: secs(forecast),
            smooth: secs(forecast),
        };
        let mut seen = Vec::new();
        for second in 1..=300 {
            left = count_down(Some((second - 1, left)), second, secs(forecast));
            seen.push(whole_seconds(left.shown));
        }
        assert!(seen.array_windows().all(|[a, b]| b <= a), "{seen:?}");
        assert!(seen[240..].iter().all(|left| *left == rest), "{seen:?}");
    }
}

#[test]
fn a_slow_start_is_soon_behind_the_speed() {
    let start = Instant::now();
    let mut view = JobView::new("Copy".to_owned(), "Copying".to_owned());
    // 1 MiB a second for 10 seconds, then 5 MiB a second, reported every second.
    let copied = |second: u64| {
        if second <= 10 {
            second
        } else {
            10 + (second - 10) * 5
        }
    };
    for second in 0..=20 {
        let counts = copying(copied(second), copied(second));
        view.working("a".to_owned(), None, counts, start + secs(second));
    }
    let timing = view.timing(start + secs(20)).unwrap();
    let speed = timing.speed.unwrap();
    assert!(
        (speed - 5.0 * 1024.0 * 1024.0).abs() < 1.0,
        "5 MiB/s: {speed}"
    );
    // The time left looks further back: between the 8 seconds of the last pace and the 13
    // of the average since the start.
    let left = timing.left.unwrap().as_secs();
    assert!((9..13).contains(&left), "{left}");
}

#[test]
fn while_no_data_moves_the_speed_stays_then_both_are_unknown_and_it_goes_on_from_there() {
    let start = Instant::now();
    let mut view = JobView::new("Copy".to_owned(), "Copying".to_owned());
    for second in 0..=10 {
        view.working(
            "a".to_owned(),
            None,
            copying(second, second),
            start + secs(second),
        );
    }
    let before = view.timing(start + secs(10)).unwrap().left.unwrap();
    assert_eq!(before.as_secs(), 90);
    // Then nothing comes: the speed stays that of the last report, and the time left keeps
    // to the pace behind it and counts down.
    let timing = view.timing(start + secs(12)).unwrap();
    let speed = timing.speed.unwrap();
    assert!((speed - 1024.0 * 1024.0).abs() < 1.0, "1 MiB/s: {speed}");
    assert_eq!(timing.left.map(whole_seconds), Some(88));
    // Five seconds without a report: the job stands still, and both are unknown.
    let timing = view.timing(start + secs(15)).unwrap();
    assert_eq!((timing.speed, timing.left), (None, None));
    let text = draw_at(&mut view, start + secs(15));
    assert!(text.contains(" Time: 0:15 ║"), "{text}");
    let under = under_job(&text);
    assert!(
        under.contains(" Speed: - ") && under.ends_with(" ETA: -:--"),
        "{text}"
    );
    let summary = view.summary(start + secs(15));
    assert_eq!((summary.speed.as_str(), summary.left.as_str()), ("", ""));
    // Once data moves again, half a minute later, the speed goes on from about where it was,
    // as the time it stood still is not in it: not a 26th of it.
    for second in 35..=36 {
        let counts = copying(second - 24, second - 24);
        view.working("a".to_owned(), None, counts, start + secs(second));
    }
    let speed = view.timing(start + secs(36)).unwrap().speed.unwrap();
    assert!(speed > 0.8 * 1024.0 * 1024.0, "{speed}");
}

const MIB: u64 = 1024 * 1024;

/// The chunks of an SFTP channel, after each of which a job reports.
const CHUNK: u64 = 32 * 1024;

/// A copy at work, reported as a job reports: after each chunk, a quarter of a second of
/// data at most, and after each entry.
struct Run {
    view: JobView,
    start: Instant,
    /// Seconds worked.
    at: f64,
    counts: Counts,
}

impl Run {
    fn new(total: u64, bytes_total: u64) -> Self {
        let mut run = Self {
            view: JobView::new("Copy".to_owned(), "Copying".to_owned()),
            start: Instant::now(),
            at: 0.0,
            counts: Counts {
                total,
                bytes_total,
                ..Counts::default()
            },
        };
        run.report();
        run
    }

    fn now(&self) -> Instant {
        self.start + Duration::from_secs_f64(self.at)
    }

    fn report(&mut self) {
        let now = self.now();
        self.view.working("f".to_owned(), None, self.counts, now);
    }

    /// Moves `bytes` at `speed` bytes a second, within an entry.
    fn stream(&mut self, bytes: u64, speed: u64) {
        let mut left = bytes;
        while left > 0 {
            let chunk = left.min(speed / 4);
            self.at += float(chunk) / float(speed);
            self.counts.bytes_done += chunk;
            self.counts.bytes_copied += chunk;
            left -= chunk;
            self.report();
        }
    }

    /// Copies a file of `size` bytes at `speed` bytes a second, after `opening` seconds.
    fn copy(&mut self, size: u64, speed: u64, opening: f64) {
        self.at += opening;
        self.stream(size, speed);
        self.counts.done += 1;
        self.report();
    }

    /// A file of `size` bytes as a job copies it: a report as it starts, with those before
    /// it done; `open` seconds; its data at `speed` bytes a second, with a report after each
    /// chunk; then `close` seconds, setting attributes and the like, with no report, the
    /// next start telling it done.
    fn file(&mut self, size: u64, speed: u64, (open, close): (f64, f64)) {
        self.report();
        self.at += open;
        let mut left = size;
        while left > 0 {
            let chunk = left.min(CHUNK);
            self.at += float(chunk) / float(speed);
            self.counts.bytes_done += chunk;
            self.counts.bytes_copied += chunk;
            left -= chunk;
            self.report();
        }
        self.at += close;
        self.counts.done += 1;
    }

    /// The same file through a writer that counts its chunks as it queues them: they go into
    /// a queue of 2 MiB at once, and wait for room as the target takes those before; the job
    /// waits for the last of them before it closes. Its reports run ahead of the data.
    fn queued(&mut self, size: u64, speed: u64, (open, close): (f64, f64)) {
        const QUEUE: u64 = 2 * MIB;
        self.report();
        self.at += open;
        let start = self.at;
        let mut queued = 0;
        while queued < size {
            let chunk = CHUNK.min(size - queued);
            queued += chunk;
            let sent = queued.saturating_sub(QUEUE);
            self.at = self.at.max(start + float(sent) / float(speed));
            self.counts.bytes_done += chunk;
            self.counts.bytes_copied += chunk;
            self.report();
        }
        self.at = start + float(size) / float(speed) + close;
        self.counts.done += 1;
    }

    /// Skips a file of `size` bytes that is there already, finding it out in `seconds`, and
    /// reports, as a job does before each entry.
    fn skip(&mut self, size: u64, seconds: f64) {
        self.at += seconds;
        self.counts.done += 1;
        self.counts.bytes_done += size;
        self.report();
    }

    /// The time left in seconds, as the forecast has it, before it is rounded.
    fn left(&self) -> f64 {
        self.left_at(self.at).unwrap()
    }

    /// The time left in seconds when the job has worked `at` seconds, if it is known.
    fn left_at(&self, at: f64) -> Option<f64> {
        let at = self
            .view
            .clock
            .elapsed(self.start + Duration::from_secs_f64(at));
        let left = self.view.forecast.left(at, &self.counts)?;
        Some(left.as_secs_f64())
    }
}

/// Numbers that look random, the same each run.
struct Noise(u64);

impl Noise {
    /// 53 bits.
    fn bits(&mut self) -> u64 {
        self.0 = self
            .0
            .wrapping_mul(6_364_136_223_846_793_005)
            .wrapping_add(1_442_695_040_888_963_407);
        self.0 >> 11
    }

    /// From 0 to 1.
    fn next(&mut self) -> f64 {
        float(self.bits()) / float(1 << 53)
    }

    /// From 0 up to `limit`.
    fn below(&mut self, limit: u64) -> u64 {
        self.bits() % limit
    }

    /// `value`, give or take a share of it as large as `spread`.
    fn around(&mut self, value: f64, spread: f64) -> f64 {
        value * (1.0 + spread * (2.0 * self.next() - 1.0))
    }
}

#[test]
fn what_bytes_and_entries_cost() {
    let point = |millis: u64, entries: u64, bytes: u64| Point {
        at: Duration::from_millis(millis),
        entries,
        done: bytes,
        copied: bytes,
        starts: false,
    };
    // 10 MiB streaming in a second within an entry, then three entries without data, a
    // tenth of a second each.
    let mut sums = Sums::default();
    sums.add(point(0, 0, 0), point(1_000, 0, 10 * MIB));
    for n in 0..3 {
        let (from, to) = (1_000 + 100 * n, 1_100 + 100 * n);
        sums.fit(point(from, n, 10 * MIB), point(to, n + 1, 10 * MIB));
    }
    let (byte, entry) = sums.costs();
    assert!((byte * float(10 * MIB) - 1.0).abs() < 1e-9, "{byte}");
    assert!((entry - 0.1).abs() < 1e-9, "{entry}");

    // With no data streaming, files of one size tell bytes and entries nothing apart.
    let mut sums = Sums::default();
    for n in 0..10 {
        sums.fit(
            point(100 * n, n, 1024 * n),
            point(100 * (n + 1), n + 1, 1024 * (n + 1)),
        );
    }
    let (byte, entry) = sums.costs();
    assert!((byte - 1.0).abs() < f64::EPSILON && entry.abs() < f64::EPSILON);

    // Files of up to 30 KiB, each opened in a tenth of a second give or take a third: the
    // entries clearly cost their tenth, the bytes nothing that shows.
    let mut noise = Noise(7);
    let mut sums = Sums::default();
    let (mut at, mut bytes) = (0, 0);
    for n in 0..500 {
        let size = noise.below(30 * 1024);
        let took = Duration::from_secs_f64(noise.around(0.1, 0.3));
        let to = Point {
            at: Duration::from_millis(at) + took,
            ..point(0, n + 1, bytes + size)
        };
        sums.fit(point(at, n, bytes), to);
        at = u64::try_from(to.at.as_millis()).unwrap();
        bytes += size;
    }
    let (byte, entry) = sums.costs();
    assert!(byte >= 0.0 && byte * float(30 * 1024) < 0.01, "{byte}");
    assert!((entry - 0.1).abs() < 0.01, "{entry}");

    // Whole entries that tell both costs clearly come before data streaming that says
    // otherwise, as through a writer that counts what it queues, 2 MiB at once: streaming
    // says 40 MiB a second, entries of 1 and 3 MiB by turns, a tenth of a second each beside
    // their bytes, 10.
    let mut sums = Sums::default();
    sums.add(point(0, 0, 0), point(1_000, 0, 40 * MIB));
    let (mut at, mut bytes) = (1_000, 40 * MIB);
    for n in 0..6 {
        let size = if n % 2 == 0 { MIB } else { 3 * MIB };
        let took = 100 + size * 1_000 / (10 * MIB);
        sums.fit(point(at, n, bytes), point(at + took, n + 1, bytes + size));
        (at, bytes) = (at + took, bytes + size);
    }
    let (byte, entry) = sums.costs();
    assert!((byte * float(MIB) - 0.1).abs() < 1e-9, "{byte}");
    assert!((entry - 0.1).abs() < 1e-9, "{entry}");

    // Four entries of 1 to 4 MiB at 0.1 s a MiB and a quarter of a second each, give or
    // take some: two costs leave the noise two rows of the four, and so neither stands
    // clear, so streaming tells the cost of a byte.
    let mut sums = Sums::default();
    sums.add(point(0, 0, 0), point(1_000, 0, 10 * MIB));
    let (mut at, mut bytes) = (1_000, 10 * MIB);
    for (n, took) in (0..).zip([400, 330, 650, 620]) {
        let size = (n + 1) * MIB;
        sums.fit(point(at, n, bytes), point(at + took, n + 1, bytes + size));
        (at, bytes) = (at + took, bytes + size);
    }
    let (byte, entry) = sums.costs();
    assert!(
        (byte * float(MIB) - 0.1).abs() < 1e-9,
        "streaming's: {byte}"
    );
    assert!((entry - 0.25).abs() < 1e-9, "{entry}");

    // Small files that took a little less the bigger they were: a byte costs nothing,
    // not less.
    let mut sums = Sums::default();
    let (mut at, mut bytes) = (0, 0);
    for (n, took) in (0..).zip([99, 98, 97, 96, 95, 94]) {
        let size = (n + 1) * 10 * 1024;
        sums.fit(point(at, n, bytes), point(at + took, n + 1, bytes + size));
        (at, bytes) = (at + took, bytes + size);
    }
    let (byte, entry) = sums.costs();
    assert!(byte.abs() < f64::EPSILON, "{byte}");
    assert!((entry - 0.1).abs() < 0.01, "{entry}");

    // Streaming at a second a MiB, and files of 1 MiB that took half a second each: an
    // entry costs nothing, not less.
    let mut sums = Sums::default();
    sums.add(point(0, 0, 0), point(1_000, 0, MIB));
    for n in 0..4 {
        let (from, to) = (1_000 + 500 * n, 1_500 + 500 * n);
        sums.fit(
            point(from, n, (n + 1) * MIB),
            point(to, n + 1, (n + 2) * MIB),
        );
    }
    let (byte, entry) = sums.costs();
    assert!((byte * float(MIB) - 1.0).abs() < 1e-9, "{byte}");
    assert!(entry.abs() < f64::EPSILON, "{entry}");
}

#[test]
fn entries_without_data_tell_nothing_of_the_data_left() {
    // A hundred directories made in ten seconds, with 100 MiB of files still to come:
    // entries alone would make the data look as if it took no time.
    let mut run = Run::new(200, 100 * MIB);
    for _ in 0..100 {
        run.at += 0.1;
        run.counts.done += 1;
        run.report();
    }
    assert_eq!(run.left_at(run.at), None);
    // With no data at all, entries alone tell: a tenth of a second each.
    let mut run = Run::new(200, 0);
    for _ in 0..100 {
        run.at += 0.1;
        run.counts.done += 1;
        run.report();
    }
    let left = run.left_at(run.at).unwrap();
    assert!((left - 10.0).abs() < 0.5, "{left}");
}

#[test]
fn a_pause_over_a_minute_ago_no_longer_stretches_a_stall() {
    // A pause of 8 seconds, then 50 seconds of work, then nothing.
    let mut run = Run::new(1, 4_000 * MIB);
    run.stream(100 * MIB, 10 * MIB);
    run.at += 8.0;
    run.stream(500 * MIB, 10 * MIB);
    let seen = run.at;
    // Within a minute of it, a pause of up to 16 seconds is work …
    assert!(run.left_at(seen + 9.0).is_some());
    // … and past it, one of over five is a stall again.
    assert_eq!(run.left_at(seen + 15.0), None);
}

#[test]
fn files_up_and_down_keep_to_the_time_left() {
    // 120 files at 2 MiB a second, each opened in 90 ms and closed in 120, then 2,000 files
    // of 2 KiB. Files of one size tell bytes and entries apart only by the data streaming
    // within them, which must not hold the opening of the next; through a writer that counts
    // what it queues, the time of sending a file's last 2 MiB falls after its last report.
    for (queued, one_size) in [(false, true), (false, false), (true, false)] {
        let mut noise = Noise(3);
        let sizes: Vec<u64> = (0..120)
            .map(|_| {
                if one_size {
                    3 * MIB
                } else {
                    MIB / 2 + noise.below(3 * MIB)
                }
            })
            .collect();
        let bytes = sizes.iter().sum::<u64>() + 2_000 * 2_048;
        let mut run = Run::new(2_120, bytes);
        let copy = |run: &mut Run, size| {
            if queued {
                run.queued(size, 2 * MIB, (0.09, 0.12));
            } else {
                run.file(size, 2 * MIB, (0.09, 0.12));
            }
        };
        let mut seen = Vec::new();
        for (n, size) in sizes.into_iter().enumerate() {
            copy(&mut run, size);
            if n % 10 == 9 && run.at > 30.0 {
                seen.push((run.at, run.left()));
            }
        }
        seen.push((run.at, run.left()));
        for _ in 0..2_000 {
            copy(&mut run, 2_048);
        }
        for (at, left) in seen {
            let truth = run.at - at;
            let off = (left - truth).abs();
            assert!(
                off < truth * 0.05,
                "queued {queued}, one size {one_size}: {left} for {truth} at {at}"
            );
        }
    }
}

#[test]
fn forecasts_agree_once_they_keep_within_a_quarter_of_each_other() {
    let taken = |forecasts: &[(u64, u64)]| -> Vec<Option<(Duration, Duration)>> {
        forecasts
            .iter()
            .map(|&(at, left)| Some((secs(at), secs(left))))
            .collect()
    };
    // A forecast that is right says the same end each second.
    assert!(agree(&taken(&[(0, 100), (1, 99), (2, 98)]), secs(2)));
    // Each less the time since: 100, 112, and 125, at most a quarter longer, or 126.
    assert!(agree(&taken(&[(0, 102), (1, 113), (2, 125)]), secs(2)));
    assert!(!agree(&taken(&[(0, 102), (1, 113), (2, 126)]), secs(2)));
    assert!(agree(&taken(&[(0, 127), (1, 113), (2, 100)]), secs(2)));
    assert!(!agree(&taken(&[(0, 128), (1, 113), (2, 100)]), secs(2)));
    // Two seconds left two seconds ago are none now.
    assert!(!agree(&taken(&[(0, 2), (1, 2), (2, 2)]), secs(2)));
    // Fewer than all.
    let mut few = taken(&[(0, 100), (1, 99), (2, 98)]);
    few[0] = None;
    assert!(!agree(&few, secs(2)));
}

#[test]
fn the_time_left_shows_once_its_forecasts_agree() {
    let mut run = Run::new(1, 1000 * MIB);
    // A fast first second, then an eighth of its pace, which the forecast takes on as the
    // first second fades: it grows by more than a quarter a second, then less.
    run.stream(16 * MIB, 16 * MIB);
    let mut first = None;
    for second in 2..=15 {
        run.stream(2 * MIB, 2 * MIB);
        let timing = run.view.timing(run.now()).unwrap();
        let forecast = run.left();
        match (first, timing.left) {
            (None, None) => {}
            (None, Some(left)) => {
                // The forecast itself, with none shown before.
                assert!((left.as_secs_f64() - forecast).abs() < 1e-6, "{second}");
                first = Some(second);
            }
            (Some(_), left) => assert!(left.is_some(), "it stays, at {second}"),
        }
    }
    let first = first.expect("shown");
    assert!((5..=10).contains(&first), "shown at {first}");
}

#[test]
fn the_time_left_shows_after_half_a_minute_whether_or_not_its_forecasts_agree() {
    let mut run = Run::new(1, 1000 * MIB);
    for second in 1..=31 {
        run.stream(MIB, MIB);
        // Forecasts that never agree.
        run.view.forecast.settled = false;
        run.view.forecast.settling = Default::default();
        let left = run.view.timing(run.now()).unwrap().left;
        assert_eq!(left.is_some(), second >= 30, "{second}");
    }
}

#[test]
fn a_cost_unheard_of_for_hours_is_forgotten() {
    let point = |seconds: f64, entries: u64, bytes: u64| Point {
        at: Duration::from_secs_f64(seconds),
        entries,
        done: bytes,
        copied: bytes,
        starts: false,
    };
    // A hundred files of 64 KiB, a tenth of a second each, then nine hours of one file at
    // 10 MiB a second: the cost of an entry fades out of the sums.
    let mut sums = Sums::default();
    let (mut at, mut entries, mut bytes) = (0.0, 0, 0);
    for _ in 0..100 {
        let from = point(at, entries, bytes);
        (at, entries, bytes) = (at + 0.1, entries + 1, bytes + 64 * 1024);
        sums.fit(from, point(at, entries, bytes));
        sums.add(from, point(at, entries, bytes));
    }
    for _ in 0..9 * 3_600 * 4 {
        let from = point(at, entries, bytes);
        (at, bytes) = (at + 0.25, bytes + 10 * MIB / 4);
        sums.add(from, point(at, entries, bytes));
    }
    let (byte, entry) = sums.costs();
    assert!((byte * float(10 * MIB) - 1.0).abs() < 1e-9, "{byte}");
    assert!(
        entry.abs() < f64::EPSILON,
        "forgotten, not stuck at one: {entry}"
    );
    // Nine hours of files of up to 30 KiB then, each a tenth of a second give or take a
    // third: the cost of streaming fades out as well, and the cost of an entry shows.
    let mut noise = Noise(5);
    for _ in 0..9 * 36_000 {
        let from = point(at, entries, bytes);
        at += noise.around(0.1, 0.3);
        (entries, bytes) = (entries + 1, bytes + noise.below(30 * 1_024));
        sums.fit(from, point(at, entries, bytes));
        sums.add(from, point(at, entries, bytes));
    }
    assert!(sums.stream_time.abs() < f64::EPSILON);
    let (byte, entry) = sums.costs();
    assert!((entry - 0.1).abs() < 0.01, "{entry}");
    assert!(
        byte * float(30 * 1_024) < 0.01,
        "not a second a byte: {byte}"
    );
}

#[test]
fn after_a_stall_the_time_left_keeps_the_pace_of_the_work() {
    let mut run = Run::new(1, 4_000 * MIB);
    run.stream(600 * MIB, 10 * MIB);
    let pace = run.left();
    // Nothing comes for a minute and a half: four seconds on, the time left is known …
    let stalled = run.at;
    assert!(run.left_at(stalled + 4.0).is_some());
    // … and from five on it is not.
    for seconds in [5.0, 30.0, 90.0] {
        assert_eq!(run.left_at(stalled + seconds), None);
    }
    run.at += 90.0;
    // The work goes on at the same pace: the stall does not count, the pace is that of the
    // work at once.
    run.stream(10 * MIB, 10 * MIB);
    let even = float(run.counts.bytes_total - run.counts.bytes_done) / float(10 * MIB);
    let left = run.left();
    assert!(
        (left - even).abs() < even * 0.02,
        "{left} for {even}, {pace} before"
    );
}

#[test]
fn counting_after_some_work_starts_the_time_left_over() {
    // A move renames 400 entries in 40 seconds, then counts for four seconds what it could
    // not rename: a directory of 1,000 files of 64 KiB, which it copies at 10 MiB a second,
    // each opened in a twentieth of a second.
    let speed = 10 * MIB;
    let mut run = Run::new(401, 0);
    for _ in 0..400 {
        run.at += 0.1;
        run.counts.done += 1;
        run.report();
    }
    run.view.scanning(found(1_001), run.now());
    run.at += 4.0;
    run.counts.total = 400 + 1_001;
    run.counts.bytes_total = 1_000 * 64 * 1024;
    run.file(0, speed, (0.01, 0.0));
    // Its forecasts have to agree first, however long the renames took.
    let timing = run.view.timing(run.now()).unwrap();
    assert_eq!((timing.speed, timing.left), (None, None));
    for _ in 0..50 {
        run.file(64 * 1024, speed, (0.05, 0.005));
    }
    run.report();
    // Neither the renames nor the counting are the pace of the copy.
    let truth = 950.0 * (0.05 + 64.0 * 1024.0 / float(speed) + 0.005);
    let left = run.left();
    assert!((left - truth).abs() < truth * 0.05, "{left} for {truth}");
}

#[test]
fn the_entries_a_move_renamed_are_no_small_files_behind_its_copy() {
    // A move renames 1,000 entries, then copies 1,000 files of 1 MiB that it could not
    // rename, at 10 MiB a second, each opened in a twentieth of a second. The renames count
    // among the entries done, with no data: they made the files done look ten times smaller
    // than those left until over a hundred were done, so the time left stayed unknown.
    let speed = 10 * MIB;
    let mut run = Run::new(1_000, 0);
    for _ in 0..1_000 {
        run.at += 0.1;
        run.counts.done += 1;
        run.report();
    }
    run.view.scanning(found(1_001), run.now());
    run.counts.total = 1_000 + 1_001;
    run.counts.bytes_total = 1_000 * MIB;
    run.file(0, speed, (0.01, 0.0));
    let start = run.at;
    let mut shown = None;
    for n in 1..=1_000 {
        run.file(MIB, speed, (0.05, 0.005));
        if let Some(left) = run.view.timing(run.now()).unwrap().left {
            shown = Some((n, left));
            break;
        }
    }
    let (n, left) = shown.expect("shown");
    assert!(run.at - start < 5.0, "shown after {} s", run.at - start);
    let truth = float(1_000 - n) * (0.05 + 0.1 + 0.005);
    let left = left.as_secs_f64();
    assert!((left - truth).abs() < truth * 0.05, "{left} for {truth}");
}

#[test]
fn after_skip_all_the_time_left_waits_for_its_forecasts_to_agree() {
    // Skip all over 5,000 files of 64 KiB, each found out in 30 ms, as over a link: two and
    // a half minutes that tell no pace. Then 1,000 files of 64 KiB, each opened in a
    // twentieth of a second. The half minute after which the time left shows whatever its
    // forecasts say counted the skipping, so the first forecast showed at once.
    let size = 64 * 1024;
    let mut run = Run::new(6_000, 6_000 * size);
    for _ in 0..5_000 {
        run.skip(size, 0.03);
    }
    let start = run.at;
    let mut first = None;
    for n in 1..=1_000 {
        run.copy(size, 10 * MIB, 0.05);
        let known = run.left_at(run.at).is_some();
        let shown = run.view.timing(run.now()).unwrap().left.is_some();
        if known && first.is_none() {
            first = Some(run.at - start);
        }
        if let Some(first) = first.filter(|_| shown) {
            let worked = run.at - start;
            assert!(worked >= first + 2.0, "shown {worked} s in, known {first}");
            assert!(worked < first + 5.0, "shown {worked} s in, known {first}");
            return;
        }
        assert!(n < 1_000, "never shown");
    }
}

#[test]
fn opening_a_file_again_after_a_question_is_no_data_streaming() {
    // Files of 20 MiB at 10 MiB a second. The second fails halfway, and Retry copies it
    // again from its start, which takes two seconds to open: no report comes as it does.
    let (size, speed) = (20 * MIB, 10 * MIB);
    let mut run = Run::new(10, 10 * size);
    run.file(size, speed, (0.05, 0.01));
    run.report();
    run.at += 0.05;
    run.stream(size / 2, speed);
    run.view.ask(run.now());
    run.view.answered(run.now());
    run.counts.bytes_done -= size / 2;
    run.at += 2.0;
    run.stream(size, speed);
    let (byte, _) = run.view.forecast.sums.costs();
    assert!((byte * float(speed) - 1.0).abs() < 0.02, "{byte}");
}

#[test]
fn the_time_around_a_failure_is_no_pace_of_the_work() {
    // 100 files of 20 MiB at 10 MiB a second. After one, or forty, the next fails halfway: a
    // read waits a second, then fails; Retry opens it again in two seconds, and hashes it
    // from its start. Checksums reported again before they opened it, copies do not.
    let (size, speed, files) = (20 * MIB, 10 * MIB, 100);
    let (open, close) = (0.05, 0.01);
    let each = open + float(size) / float(speed) + close;
    let chunks = |run: &mut Run, mut left: u64| {
        while left > 0 {
            let chunk = left.min(CHUNK);
            run.at += float(chunk) / float(speed);
            run.counts.bytes_done += chunk;
            run.counts.bytes_copied += chunk;
            left -= chunk;
            run.report();
        }
    };
    for (before, again) in [(1, false), (1, true), (40, false), (40, true)] {
        let mut run = Run::new(files, files * size);
        for _ in 0..before {
            run.file(size, speed, (open, close));
        }
        run.report();
        run.at += open;
        chunks(&mut run, size / 2);
        run.at += 1.0;
        run.view.failed(run.now());
        run.view.answered(run.now());
        run.counts.bytes_done -= size / 2;
        if again {
            run.report();
        }
        run.at += 2.0;
        chunks(&mut run, size);
        // It was 68% too long after one file, 11% after forty.
        let truth = close + float(files - before - 1) * each;
        let left = run.left();
        assert!(
            (left - truth).abs() < truth * 0.02,
            "after {before}, again {again}: {left} for {truth}"
        );
    }
}

#[test]
fn a_question_about_a_taken_name_leaves_the_cost_of_its_entry_in() {
    // 2,000 files of 64 KiB at 10 MiB a second, each opened in a twentieth of a second,
    // each after a question about its name, which tells nothing of the pace but the time
    // it stands: their entries cost their opening.
    let (size, speed, files) = (64 * 1024, 10 * MIB, 2_000);
    let mut run = Run::new(files, files * size);
    for _ in 0..500 {
        run.report();
        run.view.ask(run.now());
        run.view.answered(run.now());
        run.at += 0.05;
        run.stream(size, speed);
        run.at += 0.005;
        run.counts.done += 1;
    }
    run.report();
    let truth = float(files - 500) * (0.05 + float(size) / float(speed) + 0.005);
    let left = run.left();
    assert!((left - truth).abs() < truth * 0.05, "{left} for {truth}");
}

#[test]
fn pauses_that_come_again_are_part_of_the_work() {
    // A link that sends a chunk of 32 KiB every 8 seconds: only the first pause looks like a
    // stall, and the time left keeps to the pace of the chunks.
    let mut run = Run::new(1, 2 * MIB);
    let mut unknown = Vec::new();
    for n in 1..=40 {
        let seen = run.at;
        for second in 1..8 {
            if run.left_at(seen + f64::from(second)).is_none() {
                unknown.push((n, second));
            }
        }
        run.at += 8.0;
        run.counts.bytes_done += CHUNK;
        run.counts.bytes_copied += CHUNK;
        run.report();
    }
    // Before the first chunk no pace is known, and its pause looked like a stall.
    assert!(unknown.iter().all(|(n, _)| *n <= 2), "{unknown:?}");
    let even = float(run.counts.bytes_total - run.counts.bytes_done) / float(CHUNK) * 8.0;
    let left = run.left();
    assert!((left - even).abs() < even * 0.05, "{left} for {even}");

    // A disk that takes 64 MiB in a third of a second, then 12 seconds to write them: after
    // the first time, the time it takes counts, and the time left is known throughout.
    let mut run = Run::new(1, 4_096 * MIB);
    let mut unknown = 0;
    for n in 0..30 {
        run.stream(64 * MIB, 192 * MIB);
        let seen = run.at;
        unknown += (1..12)
            .filter(|second| run.left_at(seen + f64::from(*second)).is_none())
            .count();
        run.at += 12.0;
        if n == 10 {
            let cycles = float(run.counts.bytes_total - run.counts.bytes_done) / float(64 * MIB);
            let even = cycles * (12.0 + 1.0 / 3.0);
            let left = run.left();
            assert!((left - even).abs() < even * 0.1, "{left} for {even}");
        }
    }
    assert_eq!(unknown, 7, "the first 12 seconds, from 5 on");
}

#[test]
fn skipping_entries_one_by_one_is_no_stall() {
    // Files of 64 KiB and 4 MiB by turns, then Skip all over 5,000 files of 1 KiB, each
    // found out in 20 ms as over a link, then 1,000 files of 1 KiB.
    let mut run = Run::new(6_200, 100 * (64 * 1024 + 4 * MIB) + 6_000 * 1024);
    for _ in 0..100 {
        run.copy(64 * 1024, 10 * MIB, 0.05);
        run.copy(4 * MIB, 10 * MIB, 0.05);
    }
    let before = run.left();
    for _ in 0..5_000 {
        run.skip(1024, 0.02);
        // The skipped ones leave the work, and their time does not slow the pace.
        let left = run.left_at(run.at);
        assert!(
            left.is_none_or(|left| left < before),
            "{left:?} after {before}"
        );
    }
    // Most of the work of late was skipped, and what is left to skip would count as work.
    assert_eq!(run.left_at(run.at), None);
    for _ in 0..200 {
        run.copy(1024, 10 * MIB, 0.05);
    }
    let left = run.left();
    let then = run.at;
    for _ in 0..800 {
        run.copy(1024, 10 * MIB, 0.05);
    }
    let took = run.at - then;
    assert!((left - took).abs() < took * 0.2, "{left} for {took}");
}

#[test]
fn a_big_file_after_tiny_ones_never_looks_done() {
    // 2,000 files of up to 30 KiB, each opened in a tenth of a second give or take a
    // third, then a file of 4 GiB at 100 MiB a second: the bytes of the small files cost
    // nothing beside the noise of opening them.
    for seed in 0..10 {
        let mut noise = Noise(seed);
        let sizes: Vec<u64> = (0..2_000).map(|_| noise.below(30 * 1024)).collect();
        let big = 4_096 * MIB;
        let mut run = Run::new(2_001, sizes.iter().sum::<u64>() + big);
        for size in sizes {
            let opening = noise.around(0.1, 0.3);
            run.copy(size, 100 * MIB, opening);
        }
        run.at += 0.1;
        let start = run.at;
        let took = float(big) / float(100 * MIB);
        for part in 1..=8 {
            run.stream(big / 8, 100 * MIB);
            let truth = took - (run.at - start);
            let left = run.left();
            // Never as if it took no time; and right from the second second on.
            assert!(left > truth * 0.8, "seed {seed}: {left} for {truth}");
            if part > 1 {
                assert!(left < truth * 1.2 + 1.0, "seed {seed}: {left} for {truth}");
            }
        }
    }
}

#[test]
fn the_time_left_rides_out_a_pace_that_comes_and_goes() {
    // 2 and 8 MiB a second, by turns, through one file of 2,000 MiB.
    let mut run = Run::new(1, 2_000 * MIB);
    let pace = |second: u64| {
        if second.is_multiple_of(2) {
            2 * MIB
        } else {
            8 * MIB
        }
    };
    for second in 0..60 {
        run.stream(pace(second), pace(second));
    }
    let mut speeds = Vec::new();
    let mut shown = Vec::new();
    for second in 60..70 {
        run.stream(pace(second), pace(second));
        let timing = run.view.timing(run.now()).unwrap();
        speeds.push(timing.speed.unwrap() / float(MIB));
        shown.push(whole_seconds(timing.left.unwrap()));
        // The time left keeps within 3% of what 5 MiB a second leaves …
        let left = run.left();
        let bytes = run.counts.bytes_total - run.counts.bytes_done;
        let even = float(bytes) / float(5 * MIB);
        assert!((left - even).abs() < even * 0.03, "{left} for {even}");
    }
    // … while the speed of the last five seconds swings by a fifth either way.
    let (slow, fast) = speeds
        .iter()
        .fold((f64::MAX, 0.0_f64), |(slow, fast), speed| {
            (slow.min(*speed), fast.max(*speed))
        });
    assert!(slow < 4.5 && fast > 5.5, "{speeds:?}");
    // The time left shown goes down by the clock.
    for [a, b] in shown.array_windows() {
        assert_eq!(a - b, 1, "{shown:?}");
    }
}

#[test]
fn the_time_left_follows_a_new_pace_within_a_minute() {
    let mut run = Run::new(1, 4_000 * MIB);
    run.stream(600 * MIB, 10 * MIB);
    // Half as fast from now on.
    run.stream(150 * MIB, 5 * MIB);
    let left = run.left();
    let (old, new) = (3_250.0 / 10.0, 3_250.0 / 5.0);
    assert!(left > old * 1.2 && left < new, "{left}");
    run.stream(150 * MIB, 5 * MIB);
    let left = run.left();
    let new = 3_100.0 / 5.0;
    assert!((left - new).abs() < new * 0.15, "{left}");
}

#[test]
fn a_big_file_after_small_ones_of_one_size_is_unknown_until_its_data_streams() {
    // 1,000 files of 4 KiB, each opened in 20 ms and closed in 10, then one of 600 MiB, at
    // 10 MiB a second: what a byte costs cannot come from the small ones, all alike.
    let (small, big, speed) = (4 * 1024, 600 * MIB, 10 * MIB);
    let mut run = Run::new(1_001, 1_000 * small + big);
    for file in 0..1_000 {
        run.file(small, speed, (0.02, 0.01));
        if file > 1 {
            assert_eq!(run.left_at(run.at), None, "file {file}");
        }
    }
    run.report();
    run.at += 0.02;
    let start = run.at;
    for second in 1..=60 {
        run.stream(speed, speed);
        if second > 1 {
            let truth = float(big) / float(speed) - (run.at - start) + 0.01;
            let left = run.left();
            assert!(
                (left - truth).abs() < truth * 0.02 + 0.1,
                "{left} for {truth}"
            );
        }
    }

    // Small files of sizes twice apart tell it: the time left shows before the big file.
    let mut run = Run::new(1_001, 500 * (2 * small + small / 2) + big);
    for _ in 0..500 {
        run.file(2 * small, speed, (0.02, 0.01));
        run.file(small / 2, speed, (0.02, 0.01));
    }
    run.report();
    assert!(run.left_at(run.at).is_some());

    // Files of one size with more of the same left show their time left.
    let mut run = Run::new(2_000, 2_000 * small);
    for _ in 0..1_000 {
        run.file(small, speed, (0.02, 0.01));
    }
    run.report();
    let left = run.left();
    assert!((left - 30.0).abs() < 30.0 * 0.05, "{left} for 30");
}

#[test]
fn a_file_far_larger_than_those_behind_goes_at_the_pace_of_its_data() {
    // 2,000 files of up to 64 KiB, each opened in 20 ms give or take a tenth, then one of
    // 2 GiB whose bytes go at another pace than theirs: slower, as a disk once a cache is
    // full, or a link whose window holds a small file whole; or faster. The small files tell
    // both costs, but the cost of a byte of the big file is that of its data streaming.
    for (small, big) in [(50 * MIB, 10 * MIB), (10 * MIB, 50 * MIB)] {
        let mut noise = Noise(1);
        let sizes: Vec<u64> = (0..2_000).map(|_| 1 + noise.below(64 * 1024)).collect();
        let size = 2_048 * MIB;
        let mut run = Run::new(2_001, sizes.iter().sum::<u64>() + size);
        for bytes in sizes {
            run.file(bytes, small, (noise.around(0.02, 0.1), 0.002));
        }
        let fitted = run.view.forecast.sums.fitted();
        assert_matches!(fitted, Some((_, (true, true))));
        run.report();
        run.at += 0.02;
        let start = run.at;
        for second in 1..=30 {
            run.stream(big, big);
            if [2, 5, 10, 30].contains(&second) {
                let truth = float(size) / float(big) - (run.at - start) + 0.002;
                let left = run.left();
                assert!(
                    (left - truth).abs() < truth * 0.03,
                    "{small} then {big}, {second} s in: {left} for {truth}"
                );
            }
        }
    }
}

#[test]
fn a_file_far_larger_than_small_ones_that_took_the_time_of_their_bytes_goes_at_its_pace() {
    // On a disk, 20,000 files of up to 256 KiB at 1 GiB a second, each opened in a tenth of
    // a millisecond, take the time of their bytes rather than of their opening; then one of
    // 8 GiB at a fifth of that pace, as once the disk's cache is full. At its cost of a byte,
    // their entries cost less than nothing: at none, the small files behind weighed two and
    // a half times what they took, and the pace made the time left of the big file half as
    // long two seconds into it, and 70% after ten.
    let (small, big) = (1_024 * MIB, 200 * MIB);
    let mut noise = Noise(1);
    let sizes: Vec<u64> = (0..20_000).map(|_| 1 + noise.below(256 * 1024)).collect();
    let size = 40 * big;
    let mut run = Run::new(20_001, sizes.iter().sum::<u64>() + size);
    for bytes in sizes {
        run.file(bytes, small, (noise.around(0.000_1, 0.1), 0.000_02));
    }
    let fitted = run.view.forecast.sums.fitted();
    assert_matches!(fitted, Some((_, (true, true))));
    run.report();
    run.at += 0.000_1;
    let start = run.at;
    for second in 1..=30 {
        run.stream(big, big);
        if [2, 5, 10, 30].contains(&second) {
            let truth = float(size) / float(big) - (run.at - start) + 0.000_02;
            let left = run.left();
            assert!(
                (left - truth).abs() < truth * 0.03,
                "{second} s in: {left} for {truth}"
            );
        }
    }
}

#[test]
fn opening_the_first_file_tells_nothing_of_what_a_byte_costs() {
    // As above, over a link where each file takes longer to open than a stretch lasts, the
    // first too, which the job's first report starts.
    let (small, big, speed) = (4 * 1024, 600 * MIB, 10 * MIB);
    let mut run = Run::new(1_001, 1_000 * small + big);
    for file in 0..1_000 {
        run.file(small, speed, (0.3, 0.01));
        if file > 1 {
            assert_eq!(run.left_at(run.at), None, "file {file}");
        }
    }
    run.report();
    run.at += 0.3;
    let start = run.at;
    for _ in 0..2 {
        run.stream(speed, speed);
    }
    let truth = float(big) / float(speed) - (run.at - start) + 0.01;
    let left = run.left();
    assert!((left - truth).abs() < truth * 0.02, "{left} for {truth}");

    // Small files of many sizes, each taking about 0.4 seconds to open, then smaller ones:
    // what is left takes the time of its entries, not of its bytes.
    let mut noise = Noise(3);
    let sizes: Vec<u64> = (0..200).map(|_| 1 + noise.below(30 * 1024)).collect();
    let mut run = Run::new(400, sizes.iter().sum::<u64>() + 200 * 1024);
    for size in sizes {
        run.file(size, speed, (noise.around(0.4, 0.3), 0.01));
    }
    run.report();
    let (left, then) = (run.left(), run.at);
    for _ in 0..200 {
        run.file(1024, speed, (noise.around(0.4, 0.3), 0.01));
    }
    let took = run.at - then;
    assert!((left - took).abs() < took * 0.2, "{left} for {took}");
}

#[test]
fn many_small_files_left_take_longer_than_their_bytes_say() {
    // A twentieth of a second to open each entry, then 10 MiB a second: files of 64 KiB
    // and of 4 MiB by turns, then 1,000 files of 1 KiB, which take some 50 seconds.
    let mut run = Run::new(1_200, 100 * (64 * 1024 + 4 * MIB) + 1_000 * 1024);
    for _ in 0..100 {
        run.copy(64 * 1024, 10 * MIB, 0.05);
        run.copy(4 * MIB, 10 * MIB, 0.05);
    }
    let left = run.left();
    let then = run.at;
    for _ in 0..1_000 {
        run.copy(1024, 10 * MIB, 0.05);
    }
    let took = run.at - then;
    assert!((left - took).abs() < took * 0.2, "{left} for {took}");
}

#[test]
fn entries_skipped_at_once_do_not_make_the_rest_look_quick() {
    let mut run = Run::new(6_200, 100 * (64 * 1024 + 4 * MIB) + 6_000 * 1024);
    for _ in 0..100 {
        run.copy(64 * 1024, 10 * MIB, 0.05);
        run.copy(4 * MIB, 10 * MIB, 0.05);
    }
    // Skip all: 5,000 files of 1 KiB that are there already, in one report.
    run.counts.done += 5_000;
    run.counts.bytes_done += 5_000 * 1024;
    run.report();
    // Most of the work of late was skipped, until it is more than five seconds behind.
    assert_eq!(run.left_at(run.at), None);
    for _ in 0..120 {
        run.copy(1024, 10 * MIB, 0.05);
    }
    let left = run.left();
    let then = run.at;
    for _ in 0..880 {
        run.copy(1024, 10 * MIB, 0.05);
    }
    let took = run.at - then;
    assert!((left - took).abs() < took * 0.2, "{left} for {took}");
}

#[test]
fn skipped_files_among_copied_ones_leave_a_pace() {
    // 20,000 files of 64 KiB on a fast disk, at 1 GiB a second, each opened and closed in
    // half a millisecond; one in five is there already, found out in 50 µs, and skipped.
    // Hundreds of them go in a quarter of a second, so that each stretch of one held a skip
    // and none counted: the time left was unknown throughout.
    let (size, speed, files) = (64 * 1024, 1024 * MIB, 20_000);
    let (open, close, skip) = (0.000_5, 0.000_5, 0.000_05);
    let mut run = Run::new(files, files * size);
    for n in 0..10_000 {
        if n % 5 == 4 {
            run.report();
            run.skip(size, skip);
        } else {
            run.file(size, speed, (open, close));
        }
    }
    run.report();
    let each = open + float(size) / float(speed) + close;
    let truth = float(files - 10_000) * (0.8 * each + 0.2 * skip);
    // What is left to skip counts as work, as nothing tells which: a quarter more.
    let left = run.left();
    assert!(
        (left / (truth * 1.25) - 1.0).abs() < 0.03,
        "{left} for {truth}"
    );
    assert!(run.view.timing(run.now()).unwrap().left.is_some());
}

#[test]
fn the_time_left_is_unknown_while_most_files_are_skipped() {
    // Files of 256 KiB over a fast link, at 100 MiB a second, opened in 4 ms and closed in
    // 2; one that is there already is found out in a millisecond and skipped. Some twenty
    // seconds each of one in two skipped, of four in five, of one in two again, then of
    // none.
    let (size, speed, times) = (256 * 1024, 100 * MIB, (0.004, 0.002));
    let phases = [(4_000, 1, 2), (8_000, 4, 5), (4_000, 1, 2), (2_400, 0, 1)];
    let files = phases.iter().map(|&(count, ..)| count).sum::<u64>();
    let mut run = Run::new(files, files * size);
    let mut known = Vec::new();
    for (count, skipped, of) in phases {
        let start = run.at;
        let mut seen = Vec::new();
        for n in 0..count {
            if n % of < skipped {
                run.report();
                run.skip(size, 0.001);
            } else {
                run.file(size, speed, times);
            }
            seen.push((run.at - start, run.left_at(run.at).is_some()));
        }
        known.push(seen);
    }
    let from = |phase: &[(f64, bool)], from: f64, shown: bool| {
        phase
            .iter()
            .filter(|&&(at, _)| at >= from)
            .all(|&(_, known)| known == shown)
    };
    // Twice as long as it takes, with the files left to skip as work: it shows.
    assert!(from(&known[0], 5.0, true));
    // Five times as long: unknown, a few seconds in.
    assert!(from(&known[1], 5.0, false));
    // Half the work skipped again does not make it come back.
    assert!(from(&known[2], 0.0, false));
    // With none skipped for five seconds and more, it shows, and keeps showing.
    let first = known[3].iter().position(|&(_, known)| known).unwrap();
    assert!(known[3][first].0 < 6.0, "after {} s", known[3][first].0);
    assert!(known[3][first..].iter().all(|&(_, known)| known));
}

#[test]
fn a_question_before_the_work_does_not_start_the_clock() {
    let start = Instant::now();
    let mut view = JobView::new("Copy".to_owned(), "Copying".to_owned());
    view.ask(start);
    view.answered(start + secs(5));
    assert!(view.ticking(), "its time runs as it counts");
    view.working("a".to_owned(), None, copying(0, 0), start + secs(7));
    assert_eq!(view.timing(start + secs(9)).unwrap().elapsed, secs(2));
    // Its time is that of its counting, then of its work.
    assert_eq!(view.time(start + secs(9)), secs(4));
}

#[test]
fn the_clock_stands_while_a_job_counts_after_some_work() {
    // A move renames for ten seconds, then counts for a minute what it could not rename,
    // with a question on the way, then copies for five seconds: it has worked fifteen, as
    // the counting before a copy's first report does not count either, and its time is the
    // fifty seconds it counted more.
    let start = Instant::now();
    let mut view = JobView::new("Move".to_owned(), "Moving".to_owned());
    for second in 0..=10 {
        let renames = Counts {
            done: second,
            total: 20,
            ..Counts::default()
        };
        view.working("a".to_owned(), None, renames, start + secs(second));
    }
    view.scanning(found(0), start + secs(10));
    view.failed(start + secs(30));
    assert!(!view.ticking(), "it asks");
    view.answered(start + secs(40));
    assert!(view.ticking(), "it counts");
    view.scanning(found(5), start + secs(50));
    for second in 0..=5 {
        let counts = copying(second, second);
        view.working("b".to_owned(), None, counts, start + secs(70 + second));
    }
    assert_eq!(view.timing(start + secs(75)).unwrap().elapsed, secs(15));
    assert_eq!(view.time(start + secs(75)), secs(65));
}

#[test]
fn jobs_without_data_show_only_their_time() {
    let start = Instant::now();
    let mut view = JobView::new("Delete".to_owned(), "Deleting".to_owned());
    let counts = Counts {
        done: 1,
        total: 4,
        ..Counts::default()
    };
    view.working("a".to_owned(), None, counts, start);
    let text = draw_at(&mut view, start + secs(3_725));
    assert!(text.contains("Time: 1:02:05"), "{text}");
    assert!(!text.contains("ETA"), "{text}");
    assert_eq!(view.summary(start + secs(10)).left, "");
}

#[test]
fn durations_and_speeds_read_short() {
    assert_eq!(duration(Duration::ZERO), "0:00");
    assert_eq!(duration(Duration::from_millis(59_600)), "1:00");
    assert_eq!(duration(secs(754)), "12:34");
    assert_eq!(duration(secs(36_000)), "10:00:00");
    assert_eq!(speed_text(Size::of_speed(1536.4)), "1.5K/s");
}

#[test]
fn enter_sends_to_the_background_and_esc_aborts() {
    let typed = |resolved| Typed::from(resolved);
    let press = |view: &mut JobView, action| view.handle(typed(Resolved::Action(action)));
    let mut view = JobView::new("Copy".to_owned(), "Copying".to_owned());
    assert!(draw(&mut view).contains("{ Send to background } [ Pause ] [ Abort ]"));
    assert_eq!(press(&mut view, Action::Confirm), Some(Button::Background));
    assert_eq!(press(&mut view, Action::Cancel), Some(Button::Abort));
    assert_eq!(press(&mut view, Action::Right), None);
    assert_eq!(press(&mut view, Action::Toggle), Some(Button::Pause));
    assert_eq!(press(&mut view, Action::PrevField), None);
    assert_eq!(press(&mut view, Action::Confirm), Some(Button::Background));
    // As vim's `G` and `g g`, and a count, as `2l` moves twice.
    assert_eq!(press(&mut view, Action::End), None);
    assert_eq!(press(&mut view, Action::Confirm), Some(Button::Abort));
    assert_eq!(press(&mut view, Action::Home), None);
    assert_eq!(press(&mut view, Action::Confirm), Some(Button::Background));
    let twice = Typed {
        resolved: Resolved::Action(Action::Right),
        extra: Extra {
            count: Some(2),
            ..Extra::default()
        },
    };
    assert_eq!(view.handle(twice), None);
    assert_eq!(press(&mut view, Action::Confirm), Some(Button::Abort));
    assert_eq!(view.handle(typed(Resolved::Insert('a'))), None);
    assert_eq!(
        view.handle(typed(Resolved::Hotkey('a'))),
        Some(Button::Abort)
    );
    assert_eq!(
        view.handle(typed(Resolved::Hotkey('b'))),
        Some(Button::Background)
    );
    assert_eq!(view.handle(typed(Resolved::Hotkey('x'))), None);

    view.keep_in_front();
    for (hotkey, button) in [('b', "Send to background"), ('p', "Pause")] {
        assert_eq!(
            view.handle(typed(Resolved::Hotkey(hotkey))),
            None,
            "no {button}"
        );
    }
    assert!(!draw(&mut view).contains("Send to background"));
    for action in [Action::Cancel, Action::Confirm, Action::Toggle] {
        assert_eq!(press(&mut view, action), Some(Button::Abort));
    }
    assert_eq!(press(&mut view, Action::Right), None);
    assert_eq!(press(&mut view, Action::Confirm), Some(Button::Abort));
}

#[test]
fn pause_holds_the_clock_and_says_so_until_resume() {
    let start = Instant::now();
    let hotkey = |view: &mut JobView, letter| view.handle(Typed::from(Resolved::Hotkey(letter)));
    let mut view = JobView::new("Copy".to_owned(), "Copying".to_owned());
    for second in 0..=5 {
        view.working(
            "a".to_owned(),
            None,
            copying(second, second),
            start + secs(second),
        );
    }
    assert_eq!(hotkey(&mut view, 'p'), Some(Button::Pause));
    view.pause(true, start + secs(5));
    assert!(!view.ticking());
    // A report on its way, and an answer, start nothing.
    view.working("a".to_owned(), None, copying(6, 6), start + secs(6));
    view.ask(start + secs(7));
    view.answered(start + secs(8));
    assert!(!view.ticking());
    let text = draw_at(&mut view, start + secs(65));
    assert!(
        text.contains("Paused for 1:00") && !text.contains("Copying"),
        "{text}"
    );
    // It stands out, in a callout of its own, and its gauge is faint.
    let style = style_of(&mut view, start + secs(65), "▌ i Paused");
    assert_eq!(style.fg, mc_colors().callout(Callout::Info).0.fg);
    let faint = mc_colors().disabled.fg;
    assert_eq!(style_of(&mut view, start + secs(65), "█").fg, faint);
    assert_eq!(style_of(&mut view, start + secs(65), " 6.0%").fg, faint);
    // Its time runs on its own seconds, while that of the job stands.
    let later = start + secs(65) + Duration::from_millis(200);
    assert_eq!(view.next_tick(later), Some(start + secs(65) + secs(1) / 2));
    assert!(
        text.contains("{ Send to background } [ Resume ] [ Abort ]"),
        "{text}"
    );
    assert!(text.contains("Time: 0:05"), "{text}");
    let summary = view.summary(start + secs(65));
    assert_eq!(
        (summary.state.as_str(), summary.shade),
        ("paused", Shade::Warning)
    );
    assert_eq!(hotkey(&mut view, 'p'), None);
    assert_eq!(hotkey(&mut view, 'r'), Some(Button::Resume));
    view.pause(false, start + secs(65));
    assert!(view.ticking());
    assert_eq!(view.timing(start + secs(67)).unwrap().elapsed, secs(7));
    let text = draw_at(&mut view, start + secs(67));
    assert!(
        text.contains("Copying") && text.contains("[ Pause ]"),
        "{text}"
    );
    assert_ne!(style_of(&mut view, start + secs(67), "█").fg, faint);

    // While it counts, a pause leaves the gauge still.
    let mut view = JobView::new("Copy".to_owned(), "Copying".to_owned());
    view.scanning(found(3), start);
    assert!(view.shining().is_some());
    view.pause(true, start);
    assert!(view.shining().is_none());
}

#[test]
fn aborting_moves_focus_from_pause_or_resume_to_send_to_background() {
    for paused in [false, true] {
        let mut view = JobView::new("Copy".to_owned(), "Copying".to_owned());
        view.pause(paused, Instant::now());
        let enter = Typed::from(Resolved::Action(Action::Confirm));
        view.handle(Typed::from(Resolved::Action(Action::Right)));
        assert_eq!(view.handle(enter), view.pause_button());
        let abort = Typed::from(Resolved::Hotkey('a'));
        assert_eq!(view.handle(abort), Some(Button::Abort));
        view.abort();
        let text = draw(&mut view);
        assert!(text.contains("{ Send to background } [ Abort ]"), "{text}");
        assert_eq!(view.dialog.letters(), ['b']);
        assert_eq!(view.handle(abort), None);
        assert_eq!(view.handle(enter), Some(Button::Background));
    }
}

#[test]
fn the_list_sets_apart_what_waits_for_the_user_and_what_does_nothing() {
    let now = Instant::now();
    let state = |view: &JobView| {
        let summary = view.summary(now);
        (summary.state, summary.shade)
    };
    let row = |state: &str, shade| (state.to_owned(), shade);
    let mut view = JobView::new("Copy".to_owned(), "Copying".to_owned());
    view.wait();
    assert_eq!(state(&view), row("waiting", Shade::Faint));
    view.scanning(found(3), now);
    assert_eq!(state(&view), row("counting", Shade::Plain));
    // A question before the first report too.
    view.ask(now);
    assert_eq!(state(&view), row("asking", Shade::Warning));
    view.answered(now);
    view.working("a".to_owned(), None, copying(37, 37), now);
    assert_eq!(state(&view), row("37.0%", Shade::Plain));
    view.failed(now);
    view.pause(true, now);
    assert_eq!(
        state(&view),
        row("asking", Shade::Warning),
        "over the pause"
    );
    view.answered(now);
    assert_eq!(state(&view), row("paused", Shade::Warning));
    view.away(Some("web".to_owned()));
    assert_eq!(state(&view), row("offline", Shade::Warning));
    view.abort();
    assert_eq!(state(&view), row("aborting", Shade::Faint));
}

#[test]
fn the_ratio_follows_bytes_or_entries() {
    let now = Instant::now();
    let mut view = JobView::new("Delete".to_owned(), "Deleting".to_owned());
    assert!(view.ratio() < f64::EPSILON);
    let counts = Counts {
        done: 1,
        total: 4,
        ..Counts::default()
    };
    view.working(String::new(), None, counts, now);
    assert!((view.ratio() - 0.25).abs() < f64::EPSILON);
    let counts = Counts {
        done: 1,
        total: 4,
        bytes_done: 3,
        bytes_total: 4,
        bytes_copied: 3,
        ..Counts::default()
    };
    view.working(String::new(), None, counts, now);
    assert!((view.ratio() - 0.75).abs() < f64::EPSILON);
}
