//! Every special character Noon Commander draws, in one place: the Nerd Font glyphs it draws
//! with `ui.icons`, the ones every font has without them, and the lines of frames by
//! `ui.borders`. The rest of the code takes them from here and writes none itself, which `just
//! glyphs` checks; the text of Fluent files is text, not drawing.

use noc_config::Borders;
use noc_scroll::scrollbar::BarGlyphs;
use noc_text::Marks;

/// What goes in front of an entry's name by its kind: a Nerd Font icon, or mc's marker. A file
/// that devicons knows by its name takes devicons' icon instead.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Kinds {
    pub(crate) dir: char,
    pub(crate) link_to_dir: char,
    pub(crate) link: char,
    pub(crate) broken_link: char,
    pub(crate) fifo: char,
    pub(crate) socket: char,
    pub(crate) char_device: char,
    pub(crate) block_device: char,
    pub(crate) executable: char,
    pub(crate) file: char,
}

/// The status of a host in one cell; while it connects, a frame of [`Dots::frames`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Hosts {
    pub(crate) idle: char,
    pub(crate) connected: char,
    pub(crate) failed: char,
}

/// In the command history, in front of where the command under the cursor ran: on a host, on
/// this machine, and in which directory.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Ran {
    pub(crate) host: char,
    pub(crate) here: char,
    pub(crate) dir: char,
}

/// What turns while something waits, in one cell: the frames of the dots, and what stands still
/// in their place without animations.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Dots {
    pub(crate) frames: &'static [char],
    pub(crate) still: char,
}

/// At the end of every field that searches: how it matches what is typed.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct SearchModes {
    pub(crate) plain: &'static str,
    pub(crate) fzf: &'static str,
    pub(crate) regex: &'static str,
    /// Shell patterns, as `g +` and `g -` take.
    pub(crate) glob: &'static str,
}

/// At the end of every field that searches, before its search mode: whether case counts.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct CaseModes {
    /// Once what is typed has a capital letter.
    pub(crate) smart: &'static str,
    /// Never.
    pub(crate) ignore: &'static str,
    /// Always.
    pub(crate) exact: &'static str,
}

/// In front of the filter over the rows of a list, with the blank after it: while it is empty,
/// and once something is typed in it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Filter {
    pub(crate) empty: &'static str,
    pub(crate) typed: &'static str,
}

impl Filter {
    /// The one in front of a filter that holds `text`.
    pub(crate) fn of(self, text: &str) -> &'static str {
        if text.is_empty() {
            self.empty
        } else {
            self.typed
        }
    }
}

/// In front of the text of a callout in a window, by its kind.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Callouts {
    pub(crate) info: char,
    pub(crate) success: char,
    pub(crate) warning: char,
    pub(crate) error: char,
}

/// The characters that differ with icons and without.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Glyphs {
    /// Nerd Font icons rather than mc's markers.
    pub(crate) icons: bool,
    pub(crate) kinds: Kinds,
    /// In front of `..`.
    pub(crate) parent: &'static str,
    /// In front of the home directory in the location menu.
    pub(crate) home: &'static str,
    /// In front of a volume in the location menu.
    pub(crate) volume: &'static str,
    pub(crate) network_volume: &'static str,
    pub(crate) hosts: Hosts,
    pub(crate) ran: Ran,
    pub(crate) dots: Dots,
    /// The bars of a skeleton, which stand where rows are still to come.
    pub(crate) skeleton: char,
    /// In front of how many the search of a tree found, on the line over its buttons, where the
    /// dots turn while it searches.
    pub(crate) found: char,
    /// On the line of the mode while Noon Commander runs as root.
    pub(crate) root: char,
    /// In a panel's title, in place of the icon of its directory, whose changes it does not see,
    /// as the system would not watch it.
    pub(crate) unwatched: char,
    pub(crate) scroll_bar: BarGlyphs,
    /// The marks of text cut short or going on past the screen.
    pub(crate) marks: Marks,
    /// In the viewer, in place of what cannot be shown: invalid UTF-8, and characters the
    /// terminal would act on. Quiet, as mc's `.`, and one cell in every font.
    pub(crate) hidden: &'static str,
    /// At the end of a combo box, whose list opens under it.
    pub(crate) combo_box: char,
    /// In front of what a list says of the rows it does not show, `24 more…`: in the location
    /// menu, where Enter shows them, in the columns of tabs of the workspaces, and in the last
    /// cell of the key hints.
    pub(crate) more: char,
    /// In the columns of tabs of the workspaces, in front of the tab that shows on the side
    /// that has the keys.
    pub(crate) active: char,
    /// In a check box that is on, and in front of a command of the pull-down menu that is on.
    pub(crate) check: char,
    /// In front of the choice taken among others, as the dot of a radio button: in the list of a
    /// combo box, and in the pull-down menu, as its sort order.
    pub(crate) choice: char,
    /// In front of each point of a tip in the help.
    pub(crate) bullet: char,
    pub(crate) callouts: Callouts,
    pub(crate) filter: Filter,
    pub(crate) search_modes: SearchModes,
    pub(crate) case_modes: CaseModes,
    /// Between a symlink's name and its target on the status line.
    pub(crate) link_arrow: &'static str,
}

impl Glyphs {
    /// With a Nerd Font, `ui.icons`.
    pub(crate) const NERD: Self = Self {
        icons: true,
        kinds: Kinds {
            dir: '',
            link_to_dir: '',
            link: '',
            broken_link: '',
            fifo: '󰟥',
            socket: '󰐧',
            char_device: '󰋊',
            block_device: '󰋊',
            executable: '',
            file: '',
        },
        parent: " ",
        home: "󰋜 ",
        volume: "󰋊 ",
        network_volume: "󰣳 ",
        hosts: Hosts {
            idle: '󰒋',
            connected: '󰒋',
            failed: '󰒑',
        },
        // nf-md-server, nf-md-monitor, and the folder of a directory in the panels.
        ran: Ran {
            host: '󰒋',
            here: '󰍹',
            dir: '',
        },
        dots: Dots {
            frames: &['⠋', '⠙', '⠹', '⠸', '⠼', '⠴', '⠦', '⠧', '⠇', '⠏'],
            still: '⋯',
        },
        skeleton: '▬',
        // nf-md-magnify, as the Search category.
        found: '󰍉',
        // nf-md-shield_account.
        root: '󰢏',
        // nf-md-eye_off.
        unwatched: '󰈉',
        scroll_bar: BarGlyphs {
            up: "",
            down: "",
            track: TRACK,
            thumb: THUMB,
        },
        marks: Marks {
            before: "󰄽",
            after: "󰄾",
        },
        hidden: "·",
        // nf-md-chevron_down, as an open fold.
        combo_box: '󰅀',
        // nf-md-chevron_double_down: more below.
        more: '󰄼',
        // nf-md-menu_right, as the triangle of the fonts without icons.
        active: '󰍟',
        // nf-md-check.
        check: '󰄬',
        // nf-md-circle_medium.
        choice: '󰧞',
        bullet: '•',
        // nf-md-information_outline, nf-md-check_circle_outline, nf-md-alert_outline, and
        // nf-md-close_circle_outline.
        callouts: Callouts {
            info: '󰋽',
            success: '󰗡',
            warning: '󰀪',
            error: '󰅚',
        },
        // nf-md-filter_outline, filled, nf-md-filter, once it filters.
        filter: Filter {
            empty: "󰈳 ",
            typed: "󰈲 ",
        },
        // nf-cod-whole_word, nf-md-approximately_equal, nf-cod-regex, and nf-seti-shell, which
        // is smaller than nf-md-asterisk.
        search_modes: SearchModes {
            plain: "",
            fzf: "󰾞",
            regex: "",
            glob: "",
        },
        // nf-md-format_letter_case_upper, nf-md-format_letter_case_lower, and
        // nf-cod-case_sensitive, as VS Code's Match Case.
        case_modes: CaseModes {
            smart: "󰬶",
            ignore: "󰬵",
            exact: "",
        },
        // nf-md-arrow_right.
        link_arrow: "󰁔",
    };

    /// Without a Nerd Font: what every font has, mc's markers and Far's arrows.
    pub(crate) const PLAIN: Self = Self {
        icons: false,
        // mc's: `/` directory, `~` link to a directory, `@` link, `!` broken link, `|` FIFO,
        // `=` socket, `-` character device, `+` block device, `*` executable.
        kinds: Kinds {
            dir: '/',
            link_to_dir: '~',
            link: '@',
            broken_link: '!',
            fifo: '|',
            socket: '=',
            char_device: '-',
            block_device: '+',
            executable: '*',
            file: ' ',
        },
        parent: "/",
        home: "~ ",
        volume: "+ ",
        network_volume: "+ ",
        hosts: Hosts {
            idle: '○',
            connected: '●',
            failed: '✗',
        },
        // A rack, a house, and an angle quote: none of them is a marker of the panels or of a
        // host's status.
        ran: Ran {
            host: '≡',
            here: '⌂',
            dir: '›',
        },
        // Fonts without the smaller squares and braille have these.
        dots: Dots {
            frames: &['|', '/', '-', '\\'],
            still: '…',
        },
        skeleton: '-',
        // The sign of a number.
        found: '#',
        // The prompt of root's shell.
        root: '#',
        // As the warning of a callout.
        unwatched: '!',
        scroll_bar: BarGlyphs {
            up: "▲",
            down: "▼",
            track: TRACK,
            thumb: THUMB,
        },
        marks: Marks {
            before: "«",
            after: "»",
        },
        hidden: "·",
        // Far's arrow, as the scroll bar's.
        combo_box: '▼',
        // As an open fold.
        more: '▾',
        // As a closed fold.
        active: '▸',
        // As the checks of checksums.
        check: '✓',
        // As Far's radio buttons, `(•)`.
        choice: '•',
        bullet: '-',
        // The checks of checksums for good news and a failure.
        callouts: Callouts {
            info: 'i',
            success: MATCH,
            warning: '!',
            error: MISMATCH,
        },
        // fzf's prompt.
        filter: Filter {
            empty: "> ",
            typed: "> ",
        },
        search_modes: SearchModes {
            plain: "=",
            fzf: "~",
            regex: ".*",
            glob: "*",
        },
        case_modes: CaseModes {
            smart: "Aa",
            ignore: "aa",
            exact: "AA",
        },
        // As mc and `ls -l` write it.
        link_arrow: "->",
    };

    /// The glyphs of `ui.icons`.
    pub(crate) fn of(icons: bool) -> &'static Self {
        if icons { &Self::NERD } else { &Self::PLAIN }
    }
}

/// The icons of the categories of the Configuration dialog and of the sections of the help,
/// shown with `ui.icons` only.
pub(crate) mod categories {
    pub(crate) const INTERFACE: &str = "󰍹";
    // nf-md-animation_play.
    pub(crate) const ANIMATIONS: &str = "󰤺";
    pub(crate) const TRANSFERS: &str = "󰓡";
    pub(crate) const SSH: &str = "󰣀";
    pub(crate) const VOLUMES: &str = "󰋊";
    pub(crate) const ZOXIDE: &str = "󰥨";
    pub(crate) const SHELL: &str = "󰆍";
    pub(crate) const SEARCH: &str = "󰍉";
    // nf-md-eye.
    pub(crate) const VIEWER: &str = "󰈈";
    // The icon of a `.log` file in devicons.
    pub(crate) const LOG: &str = "󰌱";
    pub(crate) const ABOUT: &str = "󰋽";
    pub(crate) const KEYS: &str = "󰌌";
}

/// The track of a scroll bar.
const TRACK: &str = "░";
/// The thumb of a scroll bar.
const THUMB: &str = "█";

/// In the header of a panel, the order of the column it is sorted by.
pub(crate) const ASCENDING: char = '↑';
pub(crate) const DESCENDING: char = '↓';

/// A check box whose value differs across the selection.
pub(crate) const MIXED_CHECK: char = '±';
/// An octal digit that differs across the selection.
pub(crate) const MIXED: char = '–';
/// In the symbolic mode, a dash already means a regular file or a permission that is off.
pub(crate) const MIXED_PERMISSION: char = '*';

/// What a checksum found: the one expected, another, or none, skipped.
pub(crate) const MATCH: char = '✓';
pub(crate) const MISMATCH: char = '✗';
pub(crate) const SKIPPED: char = '-';
/// With `ui.icons` only, in front of the whole checksum under the list of checksums:
/// nf-md-pound, as `f #`.
pub(crate) const CHECKSUM: char = '󰐣';

/// In the frame of a panel, beside a marked row; in the margin inside the frame of a window,
/// left of a callout.
pub(crate) const MARKED_ROW: char = '▌';
/// In the margin inside the frame of a window, right of a callout: [`MARKED_ROW`] mirrored, so
/// that both lie against the frame.
pub(crate) const CALLOUT_END: char = '▐';

/// The done and the rest of a progress bar.
pub(crate) const GAUGE_DONE: &str = "█";
pub(crate) const GAUGE_LEFT: &str = "░";
/// The gauge of a job that does not know yet how far it is.
pub(crate) const GAUGE_UNKNOWN: &str = "▒";

/// Where a command's output ended without a newline, as zsh marks it.
pub(crate) const NO_NEWLINE: &str = "⏎";

/// On the line of the mode, between the mode and the window that has the keys, as lualine
/// parts its sections; in a title, between it, the name of its tab, and the tab's label.
pub(crate) const MODE_SEPARATOR: char = '·';

/// Between the first and the last of keys that differ only by their digit, in the help and the
/// key hints: `Alt+1 … Alt+9`, as the docs write them.
pub(crate) const KEY_RANGE: char = '…';

/// In a secret field, as mc draws it.
pub(crate) const SECRET: char = '*';

/// A single line across a dialog, a menu, or a list, and the line after the end of a text.
pub(crate) const LINE: &str = "─";
/// The line between columns, between tabs, on a line of their own and in a title, beside the
/// categories of the Configuration dialog, between the items of a combo box's list and what
/// they do, and where it meets a line across below it and above it.
pub(crate) const COLUMN: char = '│';
pub(crate) const COLUMN_FOOT: char = '┴';
pub(crate) const COLUMN_HEAD: char = '┬';
/// Centered like [`COLUMN`] so the guide stays continuous through a change in a diff.
pub(crate) const HEAVY_COLUMN: char = '┃';
/// Headings in linked columns and the branches under Keys in the help sidebar.
pub(crate) const BRANCH: &str = "├─";
pub(crate) const LAST_BRANCH: &str = "└─";
/// In front of a heading, as many as it is deep, as Markdown writes titles: `# Navigation` in the
/// key hints of Ctrl+k, `# Panels` over `## Navigation` in the help.
pub(crate) const HEADING: char = '#';

/// The lines of frames, by `ui.borders`: double, as mc's, or single.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Lines {
    /// Along the top of a frame.
    pub(crate) horizontal: char,
    /// Down its sides.
    pub(crate) vertical: char,
    /// The ends of a single line across it: `╟` and `╢` on a double frame.
    pub(crate) tees: (char, char),
    /// Where a line between columns meets its top, and the single line across it.
    pub(crate) column_tees: (char, char),
    /// Where the sides of a line of tabs above it meet its top corners: `╠` and `╣`.
    pub(crate) corner_tees: (char, char),
    /// Where a line between columns meets its bottom: `╧` on a double frame.
    pub(crate) bottom_tee: char,
    /// Where the tabs in its top line begin and end: `╡` and `╞` on a double frame.
    pub(crate) tab_ends: (char, char),
}

impl Lines {
    pub(crate) const DOUBLE: Self = Self {
        horizontal: '═',
        vertical: '║',
        tees: ('╟', '╢'),
        column_tees: ('╤', '┴'),
        corner_tees: ('╠', '╣'),
        bottom_tee: '╧',
        tab_ends: ('╡', '╞'),
    };

    pub(crate) const SINGLE: Self = Self {
        horizontal: '─',
        vertical: '│',
        tees: ('├', '┤'),
        column_tees: ('┬', '┴'),
        corner_tees: ('├', '┤'),
        bottom_tee: '┴',
        tab_ends: ('┤', '├'),
    };

    /// The lines of `ui.borders`.
    pub(crate) fn of(borders: Borders) -> &'static Self {
        match borders {
            Borders::Double => &Self::DOUBLE,
            Borders::Single => &Self::SINGLE,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn marks_of_text_cut_short_are_double_chevrons() {
        let code = |mark: &str| mark.chars().map(u32::from).collect::<Vec<_>>();
        let nerd = Glyphs::of(true).marks;
        // nf-md-chevron_double_left and nf-md-chevron_double_right.
        assert_eq!(
            (code(nerd.before), code(nerd.after)),
            (vec![0xf013d], vec![0xf013e])
        );
        let plain = Glyphs::of(false).marks;
        assert_eq!((plain.before, plain.after), ("«", "»"));
    }

    #[test]
    fn how_many_more_is_a_chevron_down() {
        // nf-md-chevron_double_down, the mark below the marks of text cut short.
        assert_eq!(u32::from(Glyphs::NERD.more), 0xf013c);
        assert_eq!(Glyphs::PLAIN.more, '▾', "an open fold");
    }

    #[test]
    fn the_side_with_the_keys_is_a_triangle_to_the_right() {
        // nf-md-menu_right.
        assert_eq!(u32::from(Glyphs::NERD.active), 0xf035f);
        assert_eq!(Glyphs::PLAIN.active, '▸', "a closed fold");
    }

    #[test]
    fn a_directory_not_watched_is_a_crossed_eye_or_a_warning() {
        // nf-md-eye_off, nf-md-eye crossed, as the Viewer's category.
        assert_eq!(u32::from(Glyphs::NERD.unwatched), 0xf0209);
        assert_eq!(Glyphs::PLAIN.unwatched, Glyphs::PLAIN.callouts.warning);
    }

    #[test]
    fn what_a_search_found_is_a_magnifier_or_a_number_sign() {
        // nf-md-magnify.
        assert_eq!(u32::from(Glyphs::NERD.found), 0xf0349);
        assert_eq!(Glyphs::PLAIN.found, '#');
    }

    #[test]
    fn a_filter_is_a_funnel_filled_once_typed_in_or_the_prompt_of_fzf() {
        let code = |text: &str| text.chars().map(u32::from).collect::<Vec<_>>();
        let nerd = Glyphs::NERD.filter;
        // nf-md-filter_outline and nf-md-filter, each with its blank.
        assert_eq!(
            (code(nerd.of("")), code(nerd.of("a"))),
            (vec![0xf0233, 0x20], vec![0xf0232, 0x20])
        );
        assert_eq!(
            (Glyphs::PLAIN.filter.of(""), Glyphs::PLAIN.filter.of("a")),
            ("> ", "> ")
        );
        for glyphs in [Glyphs::NERD, Glyphs::PLAIN] {
            for text in [glyphs.filter.empty, glyphs.filter.typed] {
                assert_eq!(noc_text::width(text), 2, "{text:?}");
            }
        }
    }

    #[test]
    fn a_whole_checksum_is_a_pound_sign() {
        // nf-md-pound, in one cell.
        assert_eq!(u32::from(CHECKSUM), 0xf0423);
        assert_eq!(noc_text::width(&CHECKSUM.to_string()), 1);
    }

    #[test]
    fn callouts_have_material_design_icons_or_what_every_font_has() {
        let code = |icons: Callouts| {
            [icons.info, icons.success, icons.warning, icons.error].map(u32::from)
        };
        // nf-md-information_outline, nf-md-check_circle_outline, nf-md-alert_outline, and
        // nf-md-close_circle_outline.
        assert_eq!(
            code(Glyphs::NERD.callouts),
            [0xf02fd, 0xf05e1, 0xf002a, 0xf015a]
        );
    }

    #[test]
    fn the_arrow_of_a_link_is_nerd_fonts_or_ascii() {
        let code = |text: &str| text.chars().map(u32::from).collect::<Vec<_>>();
        // nf-md-arrow_right, in one cell.
        assert_eq!(code(Glyphs::NERD.link_arrow), [0xf0054]);
        assert_eq!(noc_text::width(Glyphs::NERD.link_arrow), 1);
        assert_eq!(Glyphs::PLAIN.link_arrow, "->");
    }

    #[test]
    fn every_glyph_takes_one_cell() {
        for glyphs in [Glyphs::NERD, Glyphs::PLAIN] {
            let bar = glyphs.scroll_bar;
            for text in [bar.up, bar.down, bar.track, bar.thumb, glyphs.marks.before] {
                assert_eq!(noc_text::width(text), 1, "{text:?}");
            }
            assert_eq!(noc_text::width(glyphs.marks.after), 1);
            assert_eq!(noc_text::width(&glyphs.root.to_string()), 1);
            assert_eq!(noc_text::width(&glyphs.unwatched.to_string()), 1);
            assert_eq!(noc_text::width(&glyphs.found.to_string()), 1);
            assert_eq!(noc_text::width(&glyphs.bullet.to_string()), 1);
            assert_eq!(noc_text::width(&glyphs.combo_box.to_string()), 1);
            assert_eq!(noc_text::width(&glyphs.more.to_string()), 1);
            assert_eq!(noc_text::width(&glyphs.active.to_string()), 1);
            assert_eq!(noc_text::width(&glyphs.check.to_string()), 1);
            assert_eq!(noc_text::width(&glyphs.choice.to_string()), 1);
            let callouts = glyphs.callouts;
            for glyph in [
                callouts.info,
                callouts.success,
                callouts.warning,
                callouts.error,
            ] {
                assert_eq!(noc_text::width(&glyph.to_string()), 1, "{glyph:?}");
            }
            let ran = glyphs.ran;
            for glyph in [ran.host, ran.here, ran.dir] {
                assert_eq!(noc_text::width(&glyph.to_string()), 1, "{glyph:?}");
            }
            let dots = glyphs.dots;
            let still = [dots.still, glyphs.skeleton];
            for glyph in dots.frames.iter().chain(&still) {
                assert_eq!(noc_text::width(&glyph.to_string()), 1, "{glyph:?}");
            }
        }
        for text in [GAUGE_DONE, GAUGE_LEFT, GAUGE_UNKNOWN] {
            assert_eq!(noc_text::width(text), 1, "{text:?}");
        }
        assert_eq!(noc_text::width(&MARKED_ROW.to_string()), 1);
        assert_eq!(noc_text::width(&CALLOUT_END.to_string()), 1);
        assert_eq!(noc_text::width(&HEADING.to_string()), 1);
        assert_eq!(noc_text::width(&MIXED_CHECK.to_string()), 1);
    }
}
