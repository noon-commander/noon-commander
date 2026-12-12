use noc_config::Wheel;

use super::*;
use crate::tui::panel::changes::{Change, FADE, HOLD, LIT};
use crate::tui::theme::ColorDepth;

fn file(name: &str, size: u64) -> DirEntry {
    entry(name, FileKind::File, size)
}

/// A panel on `/srv` with `entries`, which lights what changes as it reads them again.
fn lights(entries: Vec<DirEntry>) -> Panel {
    let mut panel = loaded("/srv", entries);
    panel.light_changes(true);
    panel
}

/// Reads the directory of `panel` again, which now holds `entries`.
fn again(panel: &mut Panel, entries: Vec<DirEntry>) {
    let request = panel.handle(Action::Reload).unwrap();
    answer(panel, &request, Listing::Dir(entries));
}

/// The lines of `panel` by name: `+` in front of one that came, `*` of one that changed, `-` of
/// one that went.
fn lines(panel: &Panel) -> Vec<String> {
    let at = Instant::now();
    (0..panel.lines())
        .map(|line| match panel.changes.at_line(line) {
            OnLine::Gone(gone) => format!("-{}", gone.entry.display_name()),
            OnLine::Row(row) => match panel.row(row) {
                Some(Row::Parent(_)) => "..".to_owned(),
                Some(Row::Entry(entry)) => {
                    let lit = panel.changes.lit(&entry.name, at, false);
                    let mark = match lit.map(|(change, _)| change) {
                        Some(Change::Added) => "+",
                        Some(Change::Changed) => "*",
                        None => "",
                    };
                    format!("{mark}{}", entry.display_name())
                }
                None => unreachable!(),
            },
        })
        .collect()
}

/// Draws `panel` 40 cells wide and `height` high, active, in `theme`, as of `at`; what changed
/// fades if `fades`.
fn draw_at(panel: &mut Panel, height: u16, theme: &Theme, (at, fades): (Instant, bool)) -> Buffer {
    let mut terminal = Terminal::new(TestBackend::new(40, height)).unwrap();
    let hosts = |_: &str| HostState::default();
    let view = View {
        hosts: &hosts,
        unwatched: &HashSet::new(),
        decor: Decor::new(false),
        theme,
        spin: Spin::new(at, at, false, theme.glyphs.dots),
        tz: &TimeZone::UTC,
        formats: &Formats::iso(),
        whole: false,
        fades,
        identity: None,
    };
    terminal
        .draw(|frame| panel.render(frame, frame.area(), true, &view))
        .unwrap();
    terminal.backend().buffer().clone()
}

/// The text of row `y` of `buffer`.
fn row_text(buffer: &Buffer, y: u16) -> String {
    (0..buffer.area.width)
        .map(|x| buffer[(x, y)].symbol())
        .collect()
}

#[test]
fn reading_again_lights_what_came_or_changed_and_keeps_what_went_in_its_place() {
    let mut panel = lights(vec![file("a", 1), file("b", 2), file("c", 3), file("d", 4)]);
    let mut touched = file("d", 4);
    touched.metadata.modified = touched
        .metadata
        .modified
        .map(|time| time + Duration::from_millis(300));
    again(
        &mut panel,
        vec![file("a", 1), file("b", 20), file("bb", 5), touched],
    );
    assert_eq!(lines(&panel), ["..", "a", "*b", "+bb", "-c", "d"]);

    // Again before they go: one whose name comes back came, and what went keeps its place.
    again(&mut panel, vec![file("a", 1), file("b", 20), file("c", 3)]);
    assert_eq!(lines(&panel), ["..", "a", "*b", "-bb", "+c", "-d"]);

    // Sorted again, what went has no place among the rows.
    panel.handle(Action::SortBySize);
    assert_eq!(lines(&panel), ["..", "*b", "+c", "a"]);
}

#[test]
fn nothing_lights_in_another_directory_for_a_hidden_file_or_without_the_setting() {
    let mut panel = lights(vec![file("a", 1), file(".env", 1)]);
    panel.set_show_hidden(false);
    again(
        &mut panel,
        vec![file("a", 1), file(".env", 2), file(".new", 1)],
    );
    assert_eq!(lines(&panel), ["..", "a"]);

    let request = panel.go(Destination::to(local("/srv/other")));
    answer(&mut panel, &request, Listing::Dir(vec![file("b", 1)]));
    assert_eq!(
        lines(&panel),
        ["..", "b"],
        "the first listing of a directory"
    );

    again(&mut panel, vec![file("c", 1)]);
    assert_eq!(lines(&panel), ["..", "+c", "-b"]);
    panel.light_changes(false);
    assert_eq!(lines(&panel), ["..", "c"], "forgotten");
    again(&mut panel, vec![file("d", 1)]);
    assert_eq!(lines(&panel), ["..", "d"]);
}

#[test]
fn what_went_shows_in_its_place_crossed_out_until_its_time_is_over() {
    let mut panel = lights(vec![file("a", 1), file("b", 2), file("c", 3)]);
    again(&mut panel, vec![file("a", 1), file("c", 3), file("d", 4)]);
    let theme = Theme::terminal();
    let start = Instant::now();
    let buffer = draw_at(&mut panel, 10, &theme, (start, false));
    insta::assert_snapshot!(TestBackend::with_lines(
        (0..10).map(|y| row_text(&buffer, y))
    ));
    let crossed =
        |buffer: &Buffer, y: u16| (buffer[(1, y)].modifier).contains(Modifier::CROSSED_OUT);
    assert!(crossed(&buffer, 4) && !crossed(&buffer, 3) && !crossed(&buffer, 5));
    assert!(
        row_text(&buffer, 4).contains("b "),
        "{}",
        row_text(&buffer, 4)
    );
    let lit = |buffer: &Buffer, y: u16| (buffer[(1, y)].modifier).contains(Modifier::UNDERLINED);
    assert!(lit(&buffer, 6), "d came");

    let almost = start + LIT.saturating_sub(Duration::from_millis(1));
    let buffer = draw_at(&mut panel, 10, &theme, (almost, false));
    assert!(
        crossed(&buffer, 4) && lit(&buffer, 6),
        "whole until the end"
    );
    let buffer = draw_at(&mut panel, 10, &theme, (start + LIT, false));
    assert!(
        row_text(&buffer, 4).contains("c "),
        "{}",
        row_text(&buffer, 4)
    );
    assert!(!lit(&buffer, 5));
    assert!(panel.changes.is_empty());
}

#[test]
fn the_cursor_and_the_mouse_pass_the_rows_of_files_that_went() {
    let mut panel = lights(vec![file("a", 1), file("b", 2), file("c", 3)]);
    again(&mut panel, vec![file("a", 1), file("c", 3)]);
    let theme = Theme::terminal();
    let start = Instant::now();
    draw_at(&mut panel, 10, &theme, (start, false));
    panel.handle(Action::Down);
    assert_eq!(under_cursor(&panel), "a");
    panel.handle(Action::Down);
    assert_eq!(under_cursor(&panel), "c");
    // The frame, the header, `..`, a, then what went.
    assert!(!panel.click(Position::new(3, 4)), "what went");
    assert_eq!(under_cursor(&panel), "c");
    assert!(panel.click(Position::new(3, 3)));
    assert_eq!(under_cursor(&panel), "a");
    assert!(panel.click(Position::new(3, 5)));
    assert_eq!(under_cursor(&panel), "c");
    let (_, chosen) = panel.chosen();
    assert_eq!(chosen.len(), 1);
    assert_eq!(chosen[0].name, b"c");
}

#[test]
fn the_window_keeps_the_cursor_on_screen_among_the_rows_of_files_that_went() {
    let all: Vec<DirEntry> = (0..40).map(|n| file(&format!("f{n:02}"), 1)).collect();
    let mut panel = lights(all.clone());
    let kept = all
        .into_iter()
        .filter(|entry| entry.name[2] % 2 == 0)
        .collect();
    again(&mut panel, kept);
    assert_eq!(panel.lines(), 41);
    let theme = Theme::terminal();
    let start = Instant::now();
    let on_screen = |panel: &mut Panel| {
        draw_at(panel, 12, &theme, (start, false));
        let line = panel.changes.line_of(panel.cursor);
        let top = panel.window.top();
        top <= line && line < top + panel.page
    };
    assert!(on_screen(&mut panel));
    panel.handle(Action::End);
    assert!(on_screen(&mut panel));
    assert_eq!(under_cursor(&panel), "f38");
    for _ in 0..3 {
        panel.handle(Action::PageUp);
        assert!(on_screen(&mut panel));
    }
    panel.handle(Action::HalfPageDown);
    assert!(on_screen(&mut panel));
    panel.wheel(Wheel::Lines(3), true);
    assert!(on_screen(&mut panel));
    panel.handle(Action::Home);
    assert!(on_screen(&mut panel));
    assert_eq!(panel.window.top(), 0);
}

#[test]
fn what_changed_fades_over_the_panel_or_leaves_the_row_from_the_left() {
    let mut panel = lights(vec![file("a", 1), file("b", 2)]);
    again(&mut panel, vec![file("a", 1), file("b", 2), file("c", 3)]);
    // On `..`, so that the cursor hides no light.
    panel.cursor = 0;
    let start = Instant::now();
    let halfway = start + HOLD + FADE / 2;
    let theme = Theme::by_name("noon-dark", ColorDepth::TrueColor).unwrap();
    draw_at(&mut panel, 10, &theme, (start, true));
    let background = |buffer: &Buffer, x: u16| buffer[(x, 5)].bg;
    let whole = draw_at(&mut panel, 10, &theme, (start + HOLD, true));
    assert_eq!(Some(background(&whole, 1)), theme.added.bg);
    let faded = draw_at(&mut panel, 10, &theme, (halfway, true));
    let half = background(&faded, 1);
    assert!(
        Some(half) != theme.added.bg && Some(half) != theme.panel.bg,
        "{half:?}"
    );
    assert_eq!(background(&faded, 38), half, "the whole row");
    let still = draw_at(&mut panel, 10, &theme, (halfway, false));
    assert_eq!(
        Some(background(&still, 1)),
        theme.added.bg,
        "without animations"
    );

    let mut panel = lights(vec![file("a", 1), file("b", 2)]);
    again(&mut panel, vec![file("a", 1), file("b", 2), file("c", 3)]);
    panel.cursor = 0;
    let theme = Theme::mc_classic();
    draw_at(&mut panel, 10, &theme, (start, true));
    let faded = draw_at(&mut panel, 10, &theme, (halfway, true));
    assert_eq!(background(&faded, 1), Color::Blue, "left behind");
    assert_eq!(background(&faded, 38), Color::Green, "still to go");
}

#[test]
fn the_cursor_keeps_its_colors_over_what_changed() {
    let mut panel = lights(vec![file("a", 1)]);
    again(&mut panel, vec![file("a", 1), file("b", 2)]);
    panel.put_cursor_on(b"b");
    let theme = Theme::mc_classic();
    let buffer = draw_at(&mut panel, 10, &theme, (Instant::now(), false));
    assert_eq!(Some(buffer[(1, 4)].bg), theme.cursor.bg);
}

#[test]
fn the_window_scrolls_up_past_the_rows_of_files_that_went() {
    let all: Vec<DirEntry> = (0..60).map(|n| file(&format!("f{n:02}"), 1)).collect();
    let mut panel = lights(all.clone());
    let kept = all
        .into_iter()
        .filter(|entry| entry.name[2] % 2 == 0)
        .collect();
    again(&mut panel, kept);
    let theme = Theme::terminal();
    let start = Instant::now();
    for (step, by) in [
        (Scroll::By(Motion::Up), "the arrow"),
        (Scroll::By(Motion::PageUp), "the track"),
    ] {
        panel.handle(Action::End);
        draw_at(&mut panel, 20, &theme, (start, false));
        let mut top = panel.window.top();
        while top > 0 {
            panel.scroll_bar(step);
            draw_at(&mut panel, 20, &theme, (start, false));
            assert!(panel.window.top() < top, "{by} from {top}");
            top = panel.window.top();
        }
    }
    panel.handle(Action::End);
    draw_at(&mut panel, 20, &theme, (start, false));
    let mut top = panel.window.top();
    while top > 0 {
        panel.wheel(Wheel::Lines(3), false);
        draw_at(&mut panel, 20, &theme, (start, false));
        assert!(panel.window.top() < top, "the wheel from {top}");
        top = panel.window.top();
    }
}

#[test]
fn what_went_above_the_window_goes_without_moving_the_rows_on_screen() {
    let all: Vec<DirEntry> = (0..60).map(|n| file(&format!("f{n:02}"), 1)).collect();
    let mut panel = lights(all.clone());
    again(&mut panel, all.into_iter().skip(10).collect());
    panel.put_cursor_on(b"f30");
    let theme = Theme::terminal();
    let start = Instant::now();
    // The rows without the scroll bar, whose thumb grows as the lines go.
    let rows = |buffer: &Buffer| {
        let row = |y| row_text(buffer, y).chars().take(38).collect::<String>();
        (2..27).map(row).collect::<Vec<_>>()
    };
    draw_at(&mut panel, 30, &theme, (start, false));
    // Off the middle, where the window would put it again.
    for _ in 0..6 {
        panel.handle(Action::Up);
    }
    let before = rows(&draw_at(&mut panel, 30, &theme, (start, false)));
    let after = rows(&draw_at(&mut panel, 30, &theme, (start + LIT, false)));
    assert_eq!(after, before);
    assert_eq!(under_cursor(&panel), "f24");
    assert!(panel.changes.is_empty());
}
