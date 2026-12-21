//! The colors a program's output asks a terminal for: the SGR sequences of each line as the
//! styles of its runs of text, a leading erase to fill the row and a leading insert line for a
//! divider above it. Other sequences go; the text is made safe as any other.

use ratatui::style::{Color, Modifier, Style};

use crate::text::{in_parallel, pieces, threads_for};

/// How a line looks.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(crate) struct Paint {
    /// A horizontal rule on a screen row above the text.
    pub(crate) divider: bool,
    /// Behind the whole line, including the space after its text and any continuation rows.
    pub(crate) fill: Style,
    /// Where each style starts, in bytes of the line, and the style, in order; the text before
    /// the first is plain.
    pub(crate) runs: Vec<(usize, Style)>,
}

/// The lines of `bytes`, made as [`crate::text::lines_of`] makes them but without their escape
/// sequences, and how each looks. A line starts plain, whatever the one before left on: a
/// program that paints its lines ends what it paints in each.
pub(crate) fn painted_lines_of(bytes: &[u8]) -> (Vec<String>, Vec<Paint>) {
    let bytes = bytes.strip_suffix(b"\n").unwrap_or(bytes);
    let pieces = pieces(bytes, threads_for(bytes.len()));
    let painted = in_parallel(&pieces, |piece| {
        piece
            .split(|&byte| byte == b'\n')
            .map(painted_line)
            .collect::<Vec<_>>()
    });
    painted.into_iter().flatten().unzip()
}

/// The ESC that starts an escape sequence.
const ESC: u8 = 0x1b;

/// One line of [`painted_lines_of`].
fn painted_line(bytes: &[u8]) -> (String, Paint) {
    let mut rest = bytes.strip_suffix(b"\r").unwrap_or(bytes);
    let (mut text, mut paint) = (String::new(), Paint::default());
    let (mut style, mut column) = (Style::default(), 0);
    loop {
        let plain = rest
            .iter()
            .position(|&byte| byte == ESC)
            .unwrap_or(rest.len());
        if plain > 0 {
            let last = paint
                .runs
                .last()
                .map_or(Style::default(), |&(_, style)| style);
            if last != style {
                paint.runs.push((text.len(), style));
            }
            text.push_str(&noc_text::file_text(&rest[..plain], &mut column));
        }
        rest = &rest[plain..];
        if rest.is_empty() {
            return (text, paint);
        }
        rest = match rest.get(1) {
            Some(b'[') => {
                let csi = &rest[2..];
                let length = csi
                    .iter()
                    .position(|byte| !(0x20..=0x3f).contains(byte))
                    .unwrap_or(csi.len());
                let (params, end) = (&csi[..length], csi.get(length));
                let leading = params.is_empty() && text.is_empty();
                match end {
                    Some(b'm') => sgr(params, &mut style),
                    Some(b'K') if leading => paint.fill = style,
                    Some(b'L') if leading => paint.divider = true,
                    _ => {}
                }
                // A sequence cut short by the end of the line goes with it.
                csi.get(length + 1..).unwrap_or_default()
            }
            // An operating system command, such as a hyperlink, ends with BEL or ST.
            Some(b']') => {
                let osc = &rest[2..];
                let bell = osc.iter().position(|&byte| byte == 0x07);
                let st = osc.windows(2).position(|pair| pair == [ESC, b'\\']);
                match (bell, st) {
                    (Some(bell), Some(st)) if st < bell => &osc[st + 2..],
                    (Some(bell), _) => &osc[bell + 1..],
                    (None, Some(st)) => &osc[st + 2..],
                    (None, None) => &[],
                }
            }
            // Any other: its intermediate bytes, then its final one, as `ESC ( B`.
            _ => {
                let after = &rest[1..];
                let intermediates = after
                    .iter()
                    .position(|byte| !(0x20..=0x2f).contains(byte))
                    .unwrap_or(after.len());
                after.get(intermediates + 1..).unwrap_or_default()
            }
        };
    }
}

/// Changes `style` as the parameters of an SGR sequence ask. A colon stays within one parameter.
fn sgr(params: &[u8], style: &mut Style) {
    let Ok(params) = std::str::from_utf8(params) else {
        return;
    };
    let mut params = params.split(';');
    let modifiers = |style: &mut Style, on: bool, modifier: Modifier| {
        style.add_modifier.set(modifier, on);
    };
    while let Some(param) = params.next() {
        let mut fields = param.split(':');
        let code = fields.next().unwrap_or_default();
        let Ok(number) = (if param.is_empty() { "0" } else { code }).parse::<u16>() else {
            continue;
        };
        match number {
            0 => *style = Style::default(),
            1 => modifiers(style, true, Modifier::BOLD),
            2 => modifiers(style, true, Modifier::DIM),
            3 => modifiers(style, true, Modifier::ITALIC),
            4 => modifiers(style, true, Modifier::UNDERLINED),
            5 => modifiers(style, true, Modifier::SLOW_BLINK),
            6 => modifiers(style, true, Modifier::RAPID_BLINK),
            7 => modifiers(style, true, Modifier::REVERSED),
            8 => modifiers(style, true, Modifier::HIDDEN),
            9 => modifiers(style, true, Modifier::CROSSED_OUT),
            22 => modifiers(style, false, Modifier::BOLD | Modifier::DIM),
            23 => modifiers(style, false, Modifier::ITALIC),
            24 => modifiers(style, false, Modifier::UNDERLINED),
            25 => modifiers(style, false, Modifier::SLOW_BLINK | Modifier::RAPID_BLINK),
            27 => modifiers(style, false, Modifier::REVERSED),
            28 => modifiers(style, false, Modifier::HIDDEN),
            29 => modifiers(style, false, Modifier::CROSSED_OUT),
            30..=37 => style.fg = Some(indexed(number - 30)),
            38 => style.fg = color(fields, &mut params).or(style.fg),
            39 => style.fg = None,
            40..=47 => style.bg = Some(indexed(number - 40)),
            48 => style.bg = color(fields, &mut params).or(style.bg),
            49 => style.bg = None,
            // The color of underlines, which ratatui leaves to a feature.
            58 => {
                color(fields, &mut params);
            }
            90..=97 => style.fg = Some(indexed(number - 90 + 8)),
            100..=107 => style.bg = Some(indexed(number - 100 + 8)),
            _ => {}
        }
    }
}

/// The color of the palette at `index`, at most 255.
fn indexed(index: u16) -> Color {
    Color::Indexed(u8::try_from(index).unwrap_or(u8::MAX))
}

/// A color takes either the fields of its own parameter or the next few parameters.
fn color<'a>(
    mut fields: std::str::Split<'a, char>,
    params: &mut std::str::Split<'a, char>,
) -> Option<Color> {
    let (mode, values, grouped) = match fields.next() {
        Some(mode) => (mode, &mut fields, true),
        None => (params.next()?, params, false),
    };
    let color = match mode.parse::<u8>().ok()? {
        5 => Color::Indexed(values.next()?.parse().ok()?),
        2 => {
            // Only the colon form can have a color space before the three components.
            if grouped && values.clone().count() == 4 {
                let space = values.next()?;
                if !space.is_empty() {
                    space.parse::<u16>().ok()?;
                }
            }
            // Consume all three even if one is out of range.
            let (r, g, b) = (values.next()?, values.next()?, values.next()?);
            Color::Rgb(r.parse().ok()?, g.parse().ok()?, b.parse().ok()?)
        }
        _ => return None,
    };
    fields.next().is_none().then_some(color)
}

#[cfg(test)]
mod tests {
    use super::painted_line as line;
    use super::*;

    #[test]
    fn sgr_paints_runs() {
        let (text, paint) = line(b"\x1b[31m-a\x1b[0m b \x1b[1;48;5;22m+c\x1b[0m\r");
        assert_eq!(text, "-a b +c");
        let green = Style::default()
            .add_modifier(Modifier::BOLD)
            .bg(Color::Indexed(22));
        assert_eq!(
            paint.runs,
            [
                (0, Style::default().fg(Color::Indexed(1))),
                (2, Style::default()),
                (5, green),
            ]
        );

        let (text, paint) = line(b"\x1b[48;2;63;0;1mz\x1b[0m");
        let red = Style::default().bg(Color::Rgb(63, 0, 1));
        assert_eq!((text.as_str(), paint.runs), ("z", vec![(0, red)]));
    }

    #[test]
    fn colon_colors_keep_their_fields_apart_from_other_attributes() {
        let (_, paint) = line(
            b"\x1b[1;38:2::1:2:3;48:5:27;58:2::4:5:6;4ma\x1b[22;24;38:5:9;48:2:7:8:9:10mb\
              \x1b[38:2:11:12:13;48;2;14;15;16mc\x1b[md",
        );
        let plain = Style::default();
        let first = plain
            .fg(Color::Rgb(1, 2, 3))
            .bg(Color::Indexed(27))
            .add_modifier(Modifier::BOLD | Modifier::UNDERLINED);
        let second = plain.fg(Color::Indexed(9)).bg(Color::Rgb(8, 9, 10));
        let third = plain.fg(Color::Rgb(11, 12, 13)).bg(Color::Rgb(14, 15, 16));
        assert_eq!(
            paint.runs,
            [(0, first), (1, second), (2, third), (3, plain)]
        );
    }

    #[test]
    fn a_bad_color_neither_changes_the_style_nor_consumes_the_next_attribute() {
        let style = Style::default()
            .fg(Color::Indexed(1))
            .add_modifier(Modifier::UNDERLINED);
        for color in [
            "38:2:1:2",
            "48:5:300",
            "38:2::256:3:4",
            "48:5:1:2",
            "38;2;999;2;3",
        ] {
            let (_, paint) = line(format!("\x1b[31;{color};4mx").as_bytes());
            assert_eq!(paint.runs, [(0, style)], "{color}");
        }
    }

    #[test]
    fn attributes_go_on_and_off_and_colors_reset() {
        let (_, paint) = line(b"\x1b[1;3;4;7;93;104ma\x1b[22;23;24;27;39mb\x1b[49mc");
        let first = Style::default()
            .add_modifier(Modifier::BOLD | Modifier::ITALIC | Modifier::UNDERLINED)
            .add_modifier(Modifier::REVERSED)
            .fg(Color::Indexed(11))
            .bg(Color::Indexed(12));
        let second = Style::default().bg(Color::Indexed(12));
        assert_eq!(paint.runs, [(0, first), (1, second), (2, Style::default())]);
        let (_, paint) = line(b"\x1b[38;5;300;58;2;1;2;3;32mx");
        assert_eq!(
            paint.runs,
            [(0, Style::default().fg(Color::Indexed(2)))],
            "a color out of range is none, and the color of underlines goes"
        );
    }

    #[test]
    fn other_sequences_go_and_the_text_is_made_safe() {
        let (text, paint) =
            line(b"\x1b]8;;file:///a\x1b\\a\x1b]8;;\x07\tb\x1b[2J\x1b(Bc\x07\xff\x1b[3");
        assert_eq!(text, "a       bc\u{fffd}\u{fffd}");
        assert_eq!(paint, Paint::default());
        let (lines, paints) = painted_lines_of(b"\x1b[31ma\n\nb\x1b[0m\n");
        assert_eq!(lines, ["a", "", "b"]);
        assert_eq!(paints.len(), 3);
        assert_eq!(paints[2].runs, [], "each line starts plain");
        assert_eq!(
            painted_lines_of(b""),
            (vec![String::new()], vec![Paint::default()])
        );
    }
}
