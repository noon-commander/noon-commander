//! Colors, text styles, frame lines, and scroll bar arrows of the UI.

use noc_config::Borders;
use noc_tools::diff::Background;
use noc_vfs::{DirEntry, FileKind};
use ratatui::style::{Color, Modifier, Style};
use ratatui::widgets::BorderType;

use super::glyphs::{Glyphs, Lines};
use super::panel::HostStatus;
use super::window::Callout;

/// Styles for every part of the UI. Entry and host styles carry a foreground color only; they
/// are drawn over `panel`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Theme {
    /// Panel background and default text.
    pub(crate) panel: Style,
    /// Whether the panels are light or dark, for what draws on them in colors of its own, as
    /// delta in the viewer of `f d`; none where they are the terminal's, which noc does not know.
    pub(crate) background: Option<Background>,
    /// The colors of code that delta draws on the panels, a name of `delta --list-syntax-themes`,
    /// unless `diff.syntax_theme` names another.
    pub(crate) syntax: &'static str,
    /// Panel frame lines.
    pub(crate) panel_border: Style,
    /// Title of the active panel; the inactive one's is drawn like its frame.
    pub(crate) panel_title_active: Style,
    /// Column headers.
    pub(crate) header: Style,
    /// The row under the cursor in the active panel; replaces the entry style.
    pub(crate) cursor: Style,
    /// The row under the cursor in the inactive panel: a background, drawn under the colors of
    /// the row, which keeps them.
    pub(crate) cursor_inactive: Style,
    /// A marked row: a background, drawn under the colors of the row, which keeps them; none
    /// where the theme has no color between the panel's and the mark's, which leaves the bar.
    pub(crate) marked: Style,
    /// The bar in the frame beside a marked row and the total of the marked entries, both over
    /// `marked`.
    pub(crate) mark: Style,
    /// `cursor` in a panel where the user is root: on red.
    pub(crate) root_cursor: Style,
    /// The rows of a panel whose files came, and those whose files changed, as it read its
    /// directory again (`ui.highlight_changes`), drawn over the row: a background apart from the
    /// panel's, the marks', and the inactive cursor's, which keeps the colors of the names where
    /// the theme has colors to spare.
    pub(crate) added: Style,
    pub(crate) changed: Style,
    /// The same rows under the cursor of the active panel, drawn over `cursor`, and of the
    /// inactive one, drawn over `cursor_inactive`: apart from the cursor and from the rows lit
    /// around it, and in the active panel from what a search found, which shows on it.
    pub(crate) cursor_added: Style,
    pub(crate) cursor_changed: Style,
    pub(crate) cursor_inactive_added: Style,
    pub(crate) cursor_inactive_changed: Style,
    /// The row of a file that went, which stays in its place for a while: the whole row, its
    /// text in one color, which fades into the panel with it, on a background of its own as the
    /// rows that came or changed have theirs, red, apart from theirs and the marks'.
    pub(crate) gone: Style,
    /// What a search found: in the lines of the search of a tree, and in the names that quick
    /// search matches. Apart from the cursor, so that it shows on the cursor's row too, and from
    /// the panels and the dialogs it is drawn on.
    pub(crate) find_match: Style,
    /// Regular file.
    pub(crate) file: Style,
    /// Directory, and symlink to a directory.
    pub(crate) directory: Style,
    /// Regular file with an execute bit.
    pub(crate) executable: Style,
    /// Symlink to a non-directory.
    pub(crate) symlink: Style,
    /// Symlink whose target does not exist.
    pub(crate) stale_link: Style,
    /// Block or character device.
    pub(crate) device: Style,
    /// FIFO, socket, or unknown kind.
    pub(crate) special: Style,
    /// Whether the colors of kinds show over `dialog_input` too, in the list of completions:
    /// not on the cyan of mc-classic, where mc's own cursor drops them as well.
    pub(crate) kinds_on_fields: bool,
    /// The unit after a size in the size column, from M on: M, G, then T and above; bytes and
    /// K are as the text. Bolder and brighter as files grow, so that big ones show; the digits
    /// keep the row's colors.
    pub(crate) size_units: [Style; 3],
    pub(crate) host_idle: Style,
    pub(crate) host_connecting: Style,
    pub(crate) host_connected: Style,
    /// The last connection failed or was lost.
    pub(crate) host_failed: Style,
    /// Host address from `ssh -G`.
    pub(crate) address: Style,
    /// A message on the line of the mode, as vim's error and warning messages.
    pub(crate) message: Style,
    /// Rights of uid 0: `root@host` on the line of the mode and in the prompt, and the glyph
    /// of a Noon Commander run by root.
    pub(crate) root: Style,
    /// The marks of text cut short or going on past the screen, over the style of their row:
    /// an accent that stands out from names of every kind, in the panels, the viewer, and the
    /// line of the mode.
    pub(crate) truncated: Style,
    /// The same marks on the row under the cursor or a selected row of a list or a menu, the
    /// title of the active panel, and the viewer's title.
    pub(crate) truncated_cursor: Style,
    /// The same marks in dialogs and the lists, over `dialog`.
    pub(crate) truncated_dialog: Style,
    /// The same marks in the pull-down menus, over `menu`.
    pub(crate) truncated_menu: Style,
    /// The same marks on the bars: the F-key bar, the menu bar, and the line of tabs.
    pub(crate) truncated_bar: Style,
    /// The same marks in error dialogs, over `error_dialog`.
    pub(crate) truncated_error: Style,
    /// The same marks in warnings, over `warning_dialog`.
    pub(crate) truncated_warning: Style,
    /// In the viewer, over `panel`, the glyph in place of what cannot be shown: quiet, so that
    /// the text of a binary file stands out from it.
    pub(crate) hidden: Style,
    /// The status of a host in the location menu, drawn over `dialog`, which the panel colors
    /// may not show on: idle, connecting, connected, failed.
    pub(crate) dialog_host: [Style; 4],
    /// Drawn over `dialog`: what warns, as a volume that does not respond in the location menu;
    /// and what tells that something failed, as why a host could not connect. Neither is crossed
    /// out, as what is typed wrong is ([`Theme::invalid`]).
    pub(crate) dialog_warning_text: Style,
    pub(crate) dialog_error_text: Style,
    /// Callouts in windows, by kind as [`Theme::callout`] takes them: info, success, warning, and
    /// error. The bars on either side of one and its icon, in a color of its kind, over `dialog`.
    pub(crate) callout_bars: [Style; 4],
    /// F-key bar: the key numbers.
    pub(crate) fkey_number: Style,
    /// F-key bar: the labels.
    pub(crate) fkey_label: Style,
    /// The menu bar of F9 while a menu is open, and the title of that menu.
    pub(crate) menu_bar: Style,
    pub(crate) menu_bar_selected: Style,
    /// The menu bar while no menu is open, with `ui.menu_bar`.
    pub(crate) menu_bar_inactive: Style,
    /// A pull-down menu: body, frame, and commands; the command under the cursor.
    pub(crate) menu: Style,
    pub(crate) menu_selected: Style,
    /// Drawn over the others: the letter of a command or a menu.
    pub(crate) menu_hotkey: Style,
    /// Drawn over the others: what cannot be used now, as a command of the pull-down menu that
    /// cannot run or a glyph of a field that searches that a click does not switch; and text
    /// that only helps, as the hint of a setting, what an empty field stands for, or how many
    /// more rows a list has than it shows.
    pub(crate) disabled: Style,
    /// The letter on the command under the cursor and on the menu bar, where a color of the
    /// menu's may not show, as mc's `menuhotsel`.
    pub(crate) menu_hotkey_selected: Style,
    /// The keys of the commands of the pull-down menu: `keys` on the menu's own background.
    pub(crate) menu_keys: Style,
    /// Dialog body, frame, and text.
    pub(crate) dialog: Style,
    pub(crate) dialog_title: Style,
    /// Keys, wherever they are listed with what they do: in the help, where the names of the
    /// facts on its About page take it too, the key hints, and their list of Ctrl+k; a color of
    /// their own, apart from titles. The pull-down menu has [`menu_keys`](Self::menu_keys).
    pub(crate) keys: Style,
    /// The row under the cursor of a list in a dialog while the focus is elsewhere, as
    /// `cursor_inactive` over `dialog`, and the tab that shows in a title: a background apart from
    /// the dialog's, its fields', and the focus's, drawn under the colors of the row, which keeps
    /// them.
    pub(crate) dialog_cursor_inactive: Style,
    /// Dialog button without the focus.
    pub(crate) dialog_button: Style,
    pub(crate) dialog_button_focused: Style,
    /// Drawn over the others: the letter of a button, a field, a check box, or a choice, which
    /// Alt and it act on, as mc's `dhotnormal`; and on what has the focus, whose colors may
    /// hide a color, as mc's `dhotfocus`.
    pub(crate) dialog_hotkey: Style,
    pub(crate) dialog_hotkey_focused: Style,
    /// Text field in a dialog.
    pub(crate) dialog_input: Style,
    /// Drawn over the others: the brackets of a check box and of a combo box, and the `#` of
    /// headings, faint, so that what is in them or after it stands out; and what they show
    /// besides text, the check and the arrow, in the color of titles, as the dot of the choice in
    /// the list of a combo box, and the marks of the pull-down menu, over `menu`. On what has the
    /// focus or the cursor they take its colors.
    pub(crate) dialog_bracket: Style,
    pub(crate) dialog_symbol: Style,
    /// The progress bar of a job.
    pub(crate) gauge: Style,
    /// The color of the dots of what waits, over `panel` and over `dialog`.
    pub(crate) busy: Style,
    pub(crate) busy_dialog: Style,
    /// Error dialogs: body, frame, text, and buttons without the focus.
    pub(crate) error_dialog: Style,
    pub(crate) error_title: Style,
    pub(crate) error_button_focused: Style,
    /// The same letters in error dialogs, as mc's `errdhotnormal` and `errdhotfocus`.
    pub(crate) error_hotkey: Style,
    pub(crate) error_hotkey_focused: Style,
    /// Text fields and combo boxes in error dialogs, and the lists the boxes open: apart from
    /// `error_dialog` and from `error_button_focused`, which a box with the focus takes.
    pub(crate) error_input: Style,
    /// As `dialog_bracket` and `dialog_symbol`, in error dialogs: over `error_dialog` and over
    /// `error_input`.
    pub(crate) error_bracket: Style,
    pub(crate) error_symbol: Style,
    /// The letters of the choices in the list of a combo box, over `error_input`.
    pub(crate) error_input_hotkey: Style,
    /// Warnings, the dialogs that ask before something that cannot be undone: body, frame, text,
    /// and buttons without the focus, on a background of their own, apart from `dialog` and
    /// from the red of errors.
    pub(crate) warning_dialog: Style,
    pub(crate) warning_title: Style,
    pub(crate) warning_button_focused: Style,
    /// The letters of labels in warnings.
    pub(crate) warning_hotkey: Style,
    pub(crate) warning_hotkey_focused: Style,
    /// The same as `error_input`, `error_bracket`, `error_symbol`, and `error_input_hotkey`, in
    /// warnings.
    pub(crate) warning_input: Style,
    pub(crate) warning_bracket: Style,
    pub(crate) warning_symbol: Style,
    pub(crate) warning_input_hotkey: Style,
    /// The panels' tabs: the line of tabs, the tabs that do not show, and what parts them; tabs
    /// drawn in a panel's frame take it too. Those in the title of a window take the window's
    /// colors ([`Theme::unfocused_cursor`]).
    pub(crate) tab: Style,
    /// The tab that shows, in the panel's colors as if it grew out of it, on the side with the
    /// keys, and on the other side.
    pub(crate) tab_active: Style,
    pub(crate) tab_active_idle: Style,
    /// Drawn over `tab_active` and `tab`: the numbers of the tabs on the side with the keys.
    pub(crate) tab_number: Style,
    /// What `diff` alone printed, as noc shows it in the viewer of `f d`.
    pub(crate) diff: DiffColors,
    /// What mc draws to the right of and below a dialog; `None` draws nothing.
    pub(crate) shadow: Option<Style>,
    /// The lines that frame panels and dialogs.
    pub(crate) borders: Borders,
    /// What it draws with, as `ui.icons` picks them; the lines of frames go by `borders`.
    pub(crate) glyphs: &'static Glyphs,
}

/// The colors of what `diff` alone printed, which noc lays out in the viewer of `f d`, over
/// `panel` (ADR 0175).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct DiffColors {
    /// `---` and `+++`, which name the two files.
    pub(crate) header: Style,
    /// `@@`, where a hunk starts in each.
    pub(crate) hunk: Style,
    /// The numbers of the lines side by side: quieter than the text.
    pub(crate) number: Style,
    /// The lines taken out, and those put in.
    pub(crate) removed: Style,
    pub(crate) added: Style,
    /// The words that changed in them, apart from the rest of their line: a background of the
    /// line's color, as delta shows them, where the theme has one, else reversed, as git's
    /// `diff-highlight`.
    pub(crate) removed_word: Style,
    pub(crate) added_word: Style,
}

/// The colors the terminal can show: 24-bit RGB, or only its 256-color palette, to which
/// themes in RGB are brought down.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum ColorDepth {
    TrueColor,
    Indexed,
}

impl ColorDepth {
    /// From `COLORTERM`, which terminals with 24-bit color set to `truecolor` or `24bit`.
    pub(crate) fn detect() -> Self {
        let depth = Self::from_colorterm(std::env::var_os("COLORTERM").as_deref());
        if depth == Self::Indexed {
            tracing::info!("COLORTERM does not announce 24-bit color; RGB themes use 256 colors");
        }
        depth
    }

    pub(crate) fn from_colorterm(value: Option<&std::ffi::OsStr>) -> Self {
        match value.and_then(std::ffi::OsStr::to_str) {
            Some(value) if value.eq_ignore_ascii_case("truecolor") => Self::TrueColor,
            Some(value) if value.eq_ignore_ascii_case("24bit") => Self::TrueColor,
            _ => Self::Indexed,
        }
    }
}

impl Theme {
    /// Names of the built-in themes, for `ui.theme`.
    pub(crate) const NAMES: &'static [&'static str] = &[
        "mc-classic",
        "terminal",
        "noon-dark",
        "noon-light",
        "catppuccin-mocha",
        "catppuccin-latte",
    ];

    /// This theme for a panel where the user is root: its cursor on red.
    pub(crate) fn for_root(&self) -> Self {
        Self {
            cursor: self.root_cursor,
            ..self.clone()
        }
    }

    /// A built-in theme by name, in the colors that `depth` allows.
    pub(crate) fn by_name(name: &str, depth: ColorDepth) -> Option<Self> {
        let palette = |palette: Palette| match depth {
            ColorDepth::TrueColor => palette,
            ColorDepth::Indexed => palette.indexed(),
        };
        let noon = |noon: Noon| match depth {
            ColorDepth::TrueColor => noon,
            ColorDepth::Indexed => noon.indexed(),
        };
        match name {
            "mc-classic" => Some(Self::mc_classic()),
            "terminal" => Some(Self::terminal()),
            "noon-dark" => Some(Self::noon(&noon(Noon::DARK))),
            "noon-light" => Some(Self::noon(&noon(Noon::LIGHT))),
            "catppuccin-mocha" => Some(Self::catppuccin(&palette(Palette::MOCHA))),
            "catppuccin-latte" => Some(Self::catppuccin(&palette(Palette::LATTE))),
            _ => None,
        }
    }

    /// Midnight Commander's default skin: blue panels, a cyan cursor, gray dialogs.
    #[expect(
        clippy::too_many_lines,
        reason = "a line for each role, with why where it is so"
    )]
    pub(crate) fn mc_classic() -> Self {
        let on = |fg: Color, bg: Color| Style::new().fg(fg).bg(bg);
        let fg = |fg: Color| Style::new().fg(fg);
        Self {
            panel: on(Color::Gray, Color::Blue),
            // Blue is dark in the terminals' palettes, under the gray text of mc.
            background: Some(Background::Dark),
            syntax: "ansi",
            panel_border: on(Color::Gray, Color::Blue),
            panel_title_active: on(Color::Black, Color::Cyan),
            header: on(Color::LightYellow, Color::Blue),
            cursor: on(Color::Black, Color::Cyan),
            // The only one of the 16 colors that stands out from blue and keeps the names'.
            cursor_inactive: Style::new().bg(Color::DarkGray),
            // No color of the 16 lies between blue and yellow: the bar alone, in mc's yellow.
            marked: Style::new(),
            mark: on(Color::LightYellow, Color::Blue),
            // As the titles of error dialogs.
            root_cursor: on(Color::White, Color::Red),
            // Black reads on both, as it does on the warnings.
            added: on(Color::Black, Color::Green),
            changed: on(Color::Black, Color::Yellow),
            // Brighter than the rows lit around it; underlined in the inactive panel.
            cursor_added: on(Color::Black, Color::LightGreen),
            cursor_changed: on(Color::Black, Color::LightYellow),
            cursor_inactive_added: on(Color::Black, Color::Green).underlined(),
            cursor_inactive_changed: on(Color::Black, Color::Yellow).underlined(),
            // Light, as the cursor where the user is root is red.
            gone: on(Color::Black, Color::LightRed),
            // As mc's editor shows a bookmark found (`bookmarkfound`).
            find_match: on(Color::Black, Color::Green),
            file: fg(Color::Gray),
            directory: fg(Color::White).bold(),
            executable: fg(Color::LightGreen),
            symlink: fg(Color::Gray),
            stale_link: fg(Color::LightRed),
            device: fg(Color::LightMagenta),
            special: fg(Color::Black),
            kinds_on_fields: false,
            size_units: [
                Style::new().bold(),
                fg(Color::LightCyan).bold(),
                fg(Color::LightRed).bold(),
            ],
            host_idle: fg(Color::Gray),
            host_connecting: fg(Color::LightYellow),
            host_connected: fg(Color::LightGreen),
            host_failed: fg(Color::LightRed),
            address: fg(Color::Gray),
            message: fg(Color::LightRed),
            root: fg(Color::LightRed).bold(),
            truncated: fg(Color::LightYellow).bold(),
            truncated_cursor: on(Color::LightYellow, Color::Black).bold(),
            // Yellow does not read on the gray of dialogs, nor on the cyan of menus.
            truncated_dialog: fg(Color::Red).bold(),
            truncated_menu: fg(Color::Red).bold(),
            // A cell of its own, which reads on the cyan bars and the black line of tabs.
            truncated_bar: on(Color::LightYellow, Color::Black).bold(),
            truncated_error: fg(Color::LightYellow).bold(),
            truncated_warning: on(Color::LightYellow, Color::Black).bold(),
            hidden: fg(Color::DarkGray),
            // Dark colors, as mc draws on its gray dialogs; idle takes the dialog's black.
            dialog_host: [
                Style::new(),
                fg(Color::Yellow),
                fg(Color::Green),
                fg(Color::Red),
            ],
            dialog_warning_text: fg(Color::Yellow),
            dialog_error_text: fg(Color::Red),
            // Dark, as mc draws on gray, info blue as titles; no color of the 16 is between them.
            callout_bars: [Color::Blue, Color::Green, Color::Yellow, Color::Red].map(fg),
            fkey_number: on(Color::White, Color::Black),
            fkey_label: on(Color::Black, Color::Cyan),
            // mc's `[menu]` colors.
            menu_bar: on(Color::White, Color::Cyan),
            menu_bar_selected: on(Color::White, Color::Black),
            menu_bar_inactive: on(Color::Black, Color::Cyan),
            menu: on(Color::White, Color::Cyan),
            menu_selected: on(Color::White, Color::Black),
            menu_hotkey: fg(Color::LightYellow),
            disabled: fg(Color::DarkGray),
            // mc's `menuhotsel`.
            menu_hotkey_selected: fg(Color::LightYellow),
            // Magenta does not read on the cyan of menus; the labels there are white.
            menu_keys: fg(Color::Black),
            dialog: on(Color::Black, Color::Gray),
            dialog_title: on(Color::Blue, Color::Gray),
            keys: on(Color::Magenta, Color::Gray),
            // Cyan is the focus and the fields: the one of the 16 left that black reads on.
            dialog_cursor_inactive: Style::new().bg(Color::White),
            dialog_button: on(Color::Black, Color::Gray),
            dialog_button_focused: on(Color::Black, Color::Cyan),
            // mc's `dhotnormal` and `dhotfocus`.
            dialog_hotkey: fg(Color::Blue),
            dialog_hotkey_focused: fg(Color::Blue),
            dialog_input: on(Color::Black, Color::Cyan),
            // Readable on the gray of dialogs and the cyan of fields; blue as titles.
            dialog_bracket: fg(Color::DarkGray),
            dialog_symbol: fg(Color::Blue),
            gauge: on(Color::White, Color::Black),
            // As connecting hosts, and the titles of dialogs.
            busy: fg(Color::LightYellow),
            busy_dialog: fg(Color::Blue),
            error_dialog: on(Color::White, Color::Red),
            error_title: on(Color::LightYellow, Color::Red),
            error_button_focused: on(Color::Black, Color::Gray),
            // mc's `errdhotnormal` and `errdhotfocus`.
            error_hotkey: fg(Color::LightYellow),
            error_hotkey_focused: fg(Color::LightYellow),
            // Black, where the gray of the focus and the cyan of other fields would not show
            // apart; brackets and checks light, which read on it and on red.
            error_input: on(Color::White, Color::Black),
            error_bracket: fg(Color::Gray),
            error_symbol: fg(Color::LightYellow),
            error_input_hotkey: fg(Color::LightYellow),
            // Yellow, the nearest of the 16 colors to orange: the terminal's palette makes it
            // brown or a dark yellow, on which black reads, and blue as in the gray dialogs.
            warning_dialog: on(Color::Black, Color::Yellow),
            warning_title: on(Color::Black, Color::Yellow),
            warning_button_focused: on(Color::Black, Color::Cyan),
            warning_hotkey: fg(Color::Blue),
            warning_hotkey_focused: fg(Color::Blue),
            // Gray, as the dialogs: cyan is the focus here. Brackets and checks as on them.
            warning_input: on(Color::Black, Color::Gray),
            warning_bracket: fg(Color::DarkGray),
            warning_symbol: fg(Color::Blue),
            warning_input_hotkey: fg(Color::Blue),
            // Dark, as the F-key bar below the panels.
            tab: on(Color::Gray, Color::Black),
            tab_active: on(Color::White, Color::Blue).bold(),
            tab_active_idle: on(Color::Gray, Color::Blue),
            tab_number: fg(Color::LightYellow),
            // The light colors, which read on blue, as the names do; the words black on them,
            // as the rows of files that came or went.
            diff: DiffColors {
                header: fg(Color::White).bold(),
                hunk: fg(Color::LightCyan),
                number: fg(Color::Cyan),
                removed: fg(Color::LightRed),
                added: fg(Color::LightGreen),
                removed_word: on(Color::Black, Color::LightRed),
                added_word: on(Color::Black, Color::LightGreen),
            },
            shadow: Some(on(Color::DarkGray, Color::Black)),
            borders: Borders::default(),
            glyphs: &Glyphs::PLAIN,
        }
    }

    /// The terminal's own colors, with reverse video where mc uses color.
    #[expect(
        clippy::too_many_lines,
        reason = "a line for each role, with why where it is so"
    )]
    pub(crate) fn terminal() -> Self {
        let plain = Style::new();
        let reversed = Style::new().reversed();
        Self {
            panel: plain,
            background: None,
            syntax: "ansi",
            panel_border: plain,
            panel_title_active: reversed,
            header: plain,
            cursor: reversed,
            cursor_inactive: reversed.dim(),
            // Without colors, the bar alone.
            marked: plain,
            mark: plain.bold(),
            root_cursor: reversed.bold(),
            // Without colors, lines alone.
            added: plain.underlined(),
            changed: plain.underlined().italic(),
            // Over the cursor's reverse video.
            cursor_added: plain.underlined(),
            cursor_changed: plain.underlined().italic(),
            cursor_inactive_added: plain.underlined(),
            cursor_inactive_changed: plain.underlined().italic(),
            gone: plain.dim(),
            // Reversed is the cursor; this shows on it.
            find_match: plain.bold().underlined(),
            file: plain,
            directory: plain.bold(),
            executable: plain,
            symlink: plain,
            stale_link: plain,
            device: plain,
            special: plain,
            kinds_on_fields: true,
            // Without colors, weight alone.
            size_units: [plain.bold(), plain.bold(), plain.bold()],
            // Without colors, connected hosts stand out by weight; a failure has a glyph or
            // marker of its own.
            host_idle: plain.dim(),
            host_connecting: plain,
            host_connected: plain.bold(),
            host_failed: plain,
            address: plain,
            message: plain.bold(),
            root: plain.bold(),
            // Reversed on plain rows, and plain in the reversed cursor.
            truncated: reversed.bold(),
            truncated_cursor: plain.not_reversed().bold(),
            truncated_dialog: reversed.bold(),
            truncated_menu: reversed.bold(),
            // Plain on the reversed bars, and neither dim nor reversed on the line of tabs.
            truncated_bar: plain.not_reversed().not_dim().bold(),
            truncated_error: reversed.bold(),
            truncated_warning: reversed.bold(),
            hidden: plain.dim(),
            dialog_host: [plain.dim(), plain, plain.bold(), plain],
            // As the messages on the line of the mode.
            dialog_warning_text: plain.bold(),
            dialog_error_text: plain.bold(),
            // Without colors, the bars and the icon alone, which tells the kinds apart.
            callout_bars: [plain.bold(); 4],
            fkey_number: plain,
            fkey_label: reversed,
            menu_bar: reversed,
            menu_bar_selected: plain,
            menu_bar_inactive: reversed,
            menu: plain,
            menu_selected: reversed,
            menu_hotkey: Style::new().underlined(),
            disabled: Style::new().dim(),
            menu_hotkey_selected: Style::new().underlined(),
            menu_keys: plain.bold(),
            dialog: plain,
            dialog_title: plain,
            keys: plain.bold(),
            dialog_cursor_inactive: reversed.dim(),
            dialog_button: plain,
            dialog_button_focused: reversed,
            dialog_hotkey: Style::new().underlined(),
            dialog_hotkey_focused: Style::new().underlined(),
            dialog_input: reversed,
            // Without colors, weight alone.
            dialog_bracket: Style::new().dim(),
            dialog_symbol: Style::new().bold(),
            gauge: plain,
            busy: plain,
            busy_dialog: plain,
            error_dialog: plain,
            error_title: plain.bold(),
            error_button_focused: reversed,
            error_hotkey: Style::new().underlined(),
            error_hotkey_focused: Style::new().underlined(),
            error_input: reversed,
            error_bracket: Style::new().dim(),
            error_symbol: Style::new().bold(),
            error_input_hotkey: Style::new().underlined(),
            // No color to tell them from errors.
            warning_dialog: plain,
            warning_title: plain.bold(),
            warning_button_focused: reversed,
            warning_hotkey: Style::new().underlined(),
            warning_hotkey_focused: Style::new().underlined(),
            warning_input: reversed,
            warning_bracket: Style::new().dim(),
            warning_symbol: Style::new().bold(),
            warning_input_hotkey: Style::new().underlined(),
            tab: plain.dim(),
            tab_active: plain.bold().underlined(),
            tab_active_idle: plain.bold(),
            tab_number: plain,
            // The terminal's own red and green, as `diff --color` and delta's `ansi` paint, where
            // weight alone would not tell what went from what came.
            diff: DiffColors {
                header: plain.bold(),
                hunk: plain.fg(Color::Cyan),
                number: plain.dim(),
                removed: plain.fg(Color::Red),
                added: plain.fg(Color::Green),
                removed_word: plain.fg(Color::Red).reversed(),
                added_word: plain.fg(Color::Green).reversed(),
            },
            shadow: None,
            borders: Borders::default(),
            glyphs: &Glyphs::PLAIN,
        }
    }

    /// Catppuccin in the flavor `p`: panels on the base color, dialogs and menus a surface
    /// above it, accents for names and states; the same roles in every flavor.
    #[expect(
        clippy::too_many_lines,
        reason = "a line for each role, with why where it is so"
    )]
    fn catppuccin(p: &Palette) -> Self {
        let on = |fg: Color, bg: Color| Style::new().fg(fg).bg(bg);
        let fg = |fg: Color| Style::new().fg(fg);
        let cursor = on(p.base, p.blue);
        let word = |color, index: usize| match (p.base, p.words_indexed) {
            (Color::Indexed(_), Some(words)) => Style::new().bg(words[index]),
            _ => over(color, p.base, LIT),
        };
        Self {
            panel: on(p.text, p.base),
            background: Some(p.background),
            syntax: p.syntax,
            panel_border: on(p.overlay0, p.base),
            panel_title_active: cursor,
            header: on(p.lavender, p.base),
            cursor,
            cursor_inactive: Style::new().bg(p.surface0),
            marked: over(p.mauve, p.base, TINT),
            mark: on(p.mauve, p.base),
            root_cursor: on(p.base, p.red),
            added: over(p.green, p.base, LIT),
            changed: over(p.yellow, p.base, LIT),
            // The cursor's text stays; yellow is what a search found.
            cursor_added: Style::new().bg(p.green),
            cursor_changed: Style::new().bg(p.peach),
            cursor_inactive_added: over(p.green, p.surface0, FAINT_LIT),
            cursor_inactive_changed: over(p.yellow, p.surface0, FAINT_LIT),
            gone: over(p.red, p.base, GONE).fg(p.text),
            find_match: on(p.base, p.yellow),
            file: fg(p.text),
            directory: fg(p.blue).bold(),
            executable: fg(p.green),
            symlink: fg(p.teal),
            stale_link: fg(p.red),
            device: fg(p.pink),
            special: fg(p.overlay1),
            kinds_on_fields: true,
            // Catppuccin writes numbers in peach.
            size_units: [Style::new().bold(), fg(p.peach).bold(), fg(p.red).bold()],
            host_idle: fg(p.overlay1),
            host_connecting: fg(p.yellow),
            host_connected: fg(p.green),
            host_failed: fg(p.red),
            address: fg(p.subtext0),
            message: fg(p.red),
            root: fg(p.red).bold(),
            truncated: fg(p.yellow).bold(),
            truncated_cursor: on(p.yellow, p.crust).bold(),
            truncated_dialog: fg(p.yellow).bold(),
            truncated_menu: fg(p.yellow).bold(),
            truncated_bar: fg(p.yellow).bold(),
            // Yellow does not read on red: the colors of the dialog, the other way round.
            truncated_error: on(p.red, p.base).bold(),
            truncated_warning: on(p.warning, p.base).bold(),
            hidden: fg(p.overlay0),
            dialog_host: [fg(p.subtext0), fg(p.yellow), fg(p.green), fg(p.red)],
            dialog_warning_text: fg(p.peach),
            dialog_error_text: fg(p.red),
            callout_bars: [p.blue, p.green, p.peach, p.red].map(fg),
            fkey_number: on(p.text, p.crust),
            fkey_label: on(p.text, p.surface0),
            menu_bar: on(p.text, p.surface0),
            menu_bar_selected: cursor,
            menu_bar_inactive: on(p.subtext0, p.mantle),
            menu: on(p.text, p.surface0),
            menu_selected: cursor,
            // In the color of titles, as the letters of dialogs; underlined where that would not
            // show, on the cursor.
            menu_hotkey: fg(p.mauve),
            disabled: fg(p.subtext0),
            menu_hotkey_selected: Style::new().underlined(),
            menu_keys: fg(p.blue),
            dialog: on(p.text, p.surface0),
            dialog_title: on(p.mauve, p.surface0),
            keys: on(p.blue, p.surface0),
            // Away from the fields, on the side of the panels, where the text and the brackets
            // read, as on `surface2` they hardly do in Latte.
            dialog_cursor_inactive: Style::new().bg(p.mantle),
            dialog_button: on(p.text, p.surface0),
            dialog_button_focused: cursor,
            // In the color of titles, quieter than bold; underlined on the cursor, where it
            // would not show.
            dialog_hotkey: fg(p.mauve),
            dialog_hotkey_focused: Style::new().underlined(),
            dialog_input: on(p.text, p.surface1),
            dialog_bracket: fg(p.overlay1),
            dialog_symbol: fg(p.mauve),
            gauge: on(p.blue, p.surface0),
            busy: fg(p.mauve),
            busy_dialog: fg(p.mauve),
            error_dialog: on(p.base, p.red),
            error_title: on(p.base, p.red),
            // In shades of red, as fields and the focus of warnings in shades of theirs.
            error_button_focused: on(p.red_field, p.red_focus),
            // No accent of Catppuccin reads on red or peach: a color of their own, and on their
            // fields, which are the other way, the tone's own color; underlined on the focus, as
            // in the other dialogs.
            error_hotkey: fg(p.tone_hotkey),
            error_hotkey_focused: Style::new().underlined(),
            error_input: on(p.red_focus, p.red_field),
            // Weight alone, which reads on the tone and on its shades.
            error_bracket: Style::new().dim(),
            error_symbol: Style::new().bold(),
            error_input_hotkey: fg(p.red),
            warning_dialog: on(p.base, p.warning),
            warning_title: on(p.base, p.warning),
            warning_button_focused: on(p.warning_field, p.warning_focus),
            warning_hotkey: fg(p.tone_hotkey),
            warning_hotkey_focused: Style::new().underlined(),
            warning_input: on(p.warning_focus, p.warning_field),
            warning_bracket: Style::new().dim(),
            warning_symbol: Style::new().bold(),
            warning_input_hotkey: fg(p.warning),
            tab: on(p.overlay1, p.crust),
            tab_active: on(p.text, p.base).bold(),
            tab_active_idle: on(p.subtext0, p.base),
            tab_number: fg(p.blue),
            diff: DiffColors {
                header: fg(p.lavender).bold(),
                hunk: fg(p.blue),
                number: fg(p.overlay1),
                removed: fg(p.red),
                added: fg(p.diff_added),
                removed_word: word(p.red, 0).fg(p.text),
                added_word: word(p.green, 1).fg(p.text),
            },
            shadow: Some(on(p.overlay0, p.crust)),
            borders: Borders::default(),
            glyphs: &Glyphs::PLAIN,
        }
    }

    /// The colors of the logo in the variant `p`: a gold cursor and an amber menu bar, as the
    /// logo's selection and frame, with cream text in the dark variant and navy
    /// in the light one, where they are brighter; navy panels in the dark variant, cream ones
    /// with navy text in the light one.
    #[expect(
        clippy::too_many_lines,
        reason = "a line for each role, with why where it is so"
    )]
    fn noon(p: &Noon) -> Self {
        let on = |fg: Color, bg: Color| Style::new().fg(fg).bg(bg);
        let fg = |fg: Color| Style::new().fg(fg);
        let cursor = on(p.ink, p.sun);
        let bar = on(p.ink, p.amber);
        let word = |color, index: usize| match (p.panel, p.words_indexed) {
            (Color::Indexed(_), Some(words)) => Style::new().bg(words[index]),
            _ => over(color, p.panel, LIT),
        };
        Self {
            panel: on(p.text, p.panel),
            background: Some(p.background),
            syntax: p.syntax,
            panel_border: on(p.line, p.panel),
            panel_title_active: cursor,
            header: on(p.accent, p.panel).bold(),
            cursor,
            // The line of tabs', as if the row showed through to it.
            cursor_inactive: Style::new().bg(p.deep),
            marked: over(p.mark, p.panel, TINT),
            mark: on(p.mark, p.panel),
            root_cursor: on(p.ink, p.danger),
            added: over(p.green, p.panel, LIT),
            changed: over(p.accent, p.panel, LIT),
            // The cursor's text stays.
            cursor_added: Style::new().bg(p.cursor_came),
            cursor_changed: Style::new().bg(p.cursor_changed),
            cursor_inactive_added: over(p.green, p.deep, FAINT_LIT),
            cursor_inactive_changed: over(p.accent, p.deep, FAINT_LIT),
            gone: on(p.ink, p.gone),
            // The golds are the cursor's and the menu bar's.
            find_match: on(p.panel, p.teal),
            file: fg(p.text),
            directory: fg(p.bright).bold(),
            executable: fg(p.green),
            symlink: fg(p.teal),
            stale_link: fg(p.red),
            device: fg(p.pink),
            special: fg(p.faint),
            kinds_on_fields: true,
            size_units: [Style::new().bold(), fg(p.accent).bold(), fg(p.red).bold()],
            host_idle: fg(p.faint),
            host_connecting: fg(p.accent),
            host_connected: fg(p.green),
            host_failed: fg(p.red),
            address: fg(p.muted),
            message: fg(p.red),
            root: fg(p.red).bold(),
            truncated: fg(p.pink).bold(),
            truncated_cursor: on(p.sun, p.ink).bold(),
            truncated_dialog: fg(p.pink).bold(),
            truncated_menu: fg(p.pink).bold(),
            // A cell of its own, which reads on the amber menu bar and the deep F-key bar.
            truncated_bar: on(p.sun, p.ink).bold(),
            truncated_error: on(p.danger, p.ink).bold(),
            truncated_warning: on(p.warning, p.ink).bold(),
            hidden: fg(p.faint),
            dialog_host: [fg(p.muted), fg(p.accent), fg(p.green), fg(p.red)],
            // The shade of warnings that is their text on their fields, apart from the gold of
            // titles and of hosts that connect.
            dialog_warning_text: fg(p.warning_focus),
            dialog_error_text: fg(p.red),
            callout_bars: [p.teal, p.green, p.warning_focus, p.red].map(fg),
            fkey_number: on(p.accent, p.deep).bold(),
            fkey_label: on(p.text, p.deep),
            menu_bar: bar,
            menu_bar_selected: on(p.text, p.surface),
            menu_bar_inactive: bar,
            menu: on(p.text, p.surface),
            menu_selected: cursor,
            // In the gold of titles, as the letters of dialogs; underlined on the cursor and the
            // amber menu bar, where gold would not show.
            menu_hotkey: fg(p.accent),
            disabled: fg(p.muted),
            menu_hotkey_selected: Style::new().underlined(),
            menu_keys: fg(p.teal),
            dialog: on(p.text, p.surface),
            dialog_title: on(p.accent, p.surface).bold(),
            keys: on(p.teal, p.surface),
            // The panels', darker than the dialogs in noon-dark and lighter in noon-light.
            dialog_cursor_inactive: Style::new().bg(p.panel),
            dialog_button: on(p.text, p.surface),
            dialog_button_focused: cursor,
            // In the gold of titles, quieter than bold; underlined on the gold cursor, where it
            // would not show.
            dialog_hotkey: fg(p.accent),
            dialog_hotkey_focused: Style::new().underlined(),
            dialog_input: on(p.text, p.field),
            // Quieter than the hints, and in the gold of titles.
            dialog_bracket: fg(p.faint),
            dialog_symbol: fg(p.accent),
            gauge: on(p.accent, p.surface),
            busy: fg(p.accent),
            busy_dialog: fg(p.accent),
            error_dialog: on(p.ink, p.danger),
            error_title: on(p.ink, p.danger).bold(),
            // In shades of red, as fields and the focus of warnings in shades of theirs.
            error_button_focused: on(p.danger_field, p.danger_focus),
            // The gold of the letters of dialogs in noon-dark, where it reads on the tones and
            // their fields; in noon-light, where it does not, a dark brown. Underlined on the
            // focus, as in the other dialogs.
            error_hotkey: fg(p.tone_hotkey),
            error_hotkey_focused: Style::new().underlined(),
            error_input: on(p.danger_focus, p.danger_field),
            // Gold reads neither on the reds and oranges nor on their shades: weight alone.
            error_bracket: Style::new().dim(),
            error_symbol: Style::new().bold(),
            error_input_hotkey: fg(p.tone_hotkey),
            warning_dialog: on(p.ink, p.warning),
            warning_title: on(p.ink, p.warning).bold(),
            warning_button_focused: on(p.warning_field, p.warning_focus),
            warning_hotkey: fg(p.tone_hotkey),
            warning_hotkey_focused: Style::new().underlined(),
            warning_input: on(p.warning_focus, p.warning_field),
            warning_bracket: Style::new().dim(),
            warning_symbol: Style::new().bold(),
            warning_input_hotkey: fg(p.tone_hotkey),
            tab: on(p.muted, p.deep),
            tab_active: on(p.text, p.panel).bold(),
            tab_active_idle: on(p.muted, p.panel),
            tab_number: fg(p.accent),
            diff: DiffColors {
                header: fg(p.accent).bold(),
                hunk: fg(p.teal),
                number: fg(p.faint),
                removed: fg(p.red),
                added: fg(p.green),
                removed_word: word(p.red, 0).fg(p.text),
                added_word: word(p.green, 1).fg(p.text),
            },
            shadow: Some(on(p.faint, p.deep)),
            borders: Borders::default(),
            glyphs: &Glyphs::PLAIN,
        }
    }

    /// This theme framed with `borders`, from `ui.borders`.
    pub(crate) fn with_borders(self, borders: Borders) -> Self {
        Self { borders, ..self }
    }

    /// This theme drawn with `glyphs`, as `ui.icons` picks them.
    pub(crate) fn with_glyphs(self, glyphs: &'static Glyphs) -> Self {
        Self { glyphs, ..self }
    }

    /// The frame of a panel or a dialog.
    pub(crate) fn border_type(&self) -> BorderType {
        match self.borders {
            Borders::Double => BorderType::Double,
            Borders::Single => BorderType::Plain,
        }
    }

    /// The lines of frames, by `borders`.
    pub(crate) fn lines(&self) -> &'static Lines {
        Lines::of(self.borders)
    }

    /// The ends of a single line across a frame, as mc joins them: `╟` and `╢` on a double one.
    pub(crate) fn tees(&self) -> (char, char) {
        self.lines().tees
    }

    /// Where a line between columns meets the top of the frame and the single line above the
    /// status line: `╤` and `┴` on a double frame.
    pub(crate) fn column_tees(&self) -> (char, char) {
        self.lines().column_tees
    }

    /// The style of an entry's name by its kind, as mc highlights files.
    pub(crate) fn entry(&self, entry: &DirEntry) -> Style {
        match entry.metadata.kind {
            FileKind::Dir => self.directory,
            FileKind::Symlink => match entry.target_kind {
                Some(FileKind::Dir) => self.directory,
                Some(_) => self.symlink,
                None => self.stale_link,
            },
            FileKind::BlockDevice | FileKind::CharDevice => self.device,
            FileKind::Fifo | FileKind::Socket | FileKind::Unknown => self.special,
            FileKind::File
                if entry
                    .metadata
                    .permissions
                    .is_some_and(|bits| bits & 0o111 != 0) =>
            {
                self.executable
            }
            FileKind::File => self.file,
        }
    }

    /// The style of an entry's name by its kind over `dialog_input`: as in the panels where
    /// those colors show there, else none.
    pub(crate) fn field_entry(&self, entry: &DirEntry) -> Style {
        if self.kinds_on_fields {
            self.entry(entry)
        } else {
            Style::new()
        }
    }

    /// The style of a symlink's target by its kind, `None` when nothing is there: as an entry of
    /// that kind, without its permissions, which a listing does not read.
    pub(crate) fn target(&self, kind: Option<FileKind>) -> Style {
        match kind {
            None => self.stale_link,
            Some(FileKind::Dir) => self.directory,
            Some(FileKind::File) => self.file,
            Some(FileKind::Symlink) => self.symlink,
            Some(FileKind::BlockDevice | FileKind::CharDevice) => self.device,
            Some(FileKind::Fifo | FileKind::Socket | FileKind::Unknown) => self.special,
        }
    }

    /// The style of the icon in front of a name in `name`: the name's color, toned down so the
    /// name stands out. Not bold, which many terminals cannot draw together with dim.
    pub(crate) fn icon(name: Style) -> Style {
        name.not_bold().dim()
    }

    /// `style` toned down, for what a panel showed before its host was disconnected and may be
    /// gone by now: dim over the colors it has, without bold, as [`Theme::icon`].
    pub(crate) fn offline(style: Style) -> Style {
        style.not_bold().dim()
    }

    /// `style` for what says that what was typed is wrong, such as the glyph of the regex mode
    /// before a text that is no regular expression: crossed out, in the color of a broken link.
    pub(crate) fn invalid(&self, style: Style) -> Style {
        let color = Style {
            fg: self.stale_link.fg,
            ..Style::new()
        };
        style.patch(color).crossed_out()
    }

    /// What a list says of the rows it does not show, as `24 more…`, and its mark of text cut
    /// short: faint over `dialog`, apart from the rows, the mark as bright as theirs.
    pub(crate) fn dialog_more(&self) -> (Style, Style) {
        (
            self.dialog.patch(self.disabled),
            self.truncated_dialog.remove_modifier(Modifier::DIM),
        )
    }

    /// The style of the unit of a size in `power`s of 1024, 0 for bytes.
    pub(crate) fn size_unit(&self, power: usize) -> Style {
        match power {
            0 | 1 => Style::new(),
            _ => self.size_units[(power - 2).min(2)],
        }
    }

    /// The style of a host's status marker.
    pub(crate) fn host_status(&self, status: HostStatus) -> Style {
        match status {
            HostStatus::Idle => self.host_idle,
            HostStatus::Connecting => self.host_connecting,
            HostStatus::Connected => self.host_connected,
            HostStatus::Failed | HostStatus::Stalled => self.host_failed,
        }
    }

    /// The styles of a callout of `kind`: of its bar and its icon, and of its background, as of
    /// a marked row, which keeps the colors of its text: the color of the bar faint over `dialog`,
    /// as [`tint`] lays a mark over a panel. No background where the theme has no color between
    /// them, or where it would be that of text fields, which a callout must not look like, as in
    /// 256 colors on the dark themes, whose grays lie close together: the bars alone.
    pub(crate) fn callout(&self, kind: Callout) -> (Style, Style) {
        let index = match kind {
            Callout::Info => 0,
            Callout::Success => 1,
            Callout::Warning => 2,
            Callout::Error => 3,
        };
        let bar = self.callout_bars[index];
        let background = match (bar.fg, self.dialog.bg) {
            (Some(color), Some(dialog)) => over(color, dialog, TINT),
            _ => Style::new(),
        };
        if background.bg == self.dialog_input.bg {
            (bar, Style::new())
        } else {
            (bar, background)
        }
    }

    /// `style` of a part of the row under the cursor of a list in a dialog while the focus is
    /// elsewhere: `dialog_cursor_inactive` under it where it is on the dialog's background, its
    /// colors kept, as under the inactive panel's cursor; what has a background of its own, as
    /// what a search found, keeps it. The tab that shows in the title of a window takes it too.
    pub(crate) fn unfocused_cursor(&self, style: Style) -> Style {
        if style.bg == self.dialog.bg {
            style.patch(self.dialog_cursor_inactive)
        } else {
            style
        }
    }

    /// The style of a host's status icon or marker in a dialog, such as the location menu.
    pub(crate) fn dialog_host_status(&self, status: HostStatus) -> Style {
        let [idle, connecting, connected, failed] = self.dialog_host;
        match status {
            HostStatus::Idle => idle,
            HostStatus::Connecting => connecting,
            HostStatus::Connected => connected,
            HostStatus::Failed | HostStatus::Stalled => failed,
        }
    }
}

/// The colors of a Catppuccin flavor that the themes use, by their names in Catppuccin
/// (<https://github.com/catppuccin/palette>, v1.8.0), and one of their own.
#[derive(Debug, Clone, Copy)]
struct Palette {
    /// Whether `base` is light or dark: Mocha is dark, Latte light.
    background: Background,
    /// delta's colors of code of the same flavor.
    syntax: &'static str,
    pink: Color,
    peach: Color,
    /// Behind warnings, under `base`: `peach`, darkened in Latte, where `base` does not read on
    /// it.
    warning: Color,
    /// Shades of `warning` and `red`, for the dialogs in them: behind their text fields, away
    /// from their text, darker in Mocha and lighter in Latte; and behind what has the focus,
    /// the other way. Each is the text on the other.
    warning_field: Color,
    warning_focus: Color,
    red_field: Color,
    red_focus: Color,
    /// The letters of labels on `warning` and `red`, where no accent reads: a dark bordeaux in
    /// Mocha, a light gold in Latte.
    tone_hotkey: Color,
    mauve: Color,
    red: Color,
    yellow: Color,
    green: Color,
    /// The text of the lines put in, in the viewer of `f d`: `green`, darkened in Latte, where
    /// it does not read on `base` as text.
    diff_added: Color,
    /// The colors of the 256 behind the words that changed, taken out and put in, in the viewer
    /// of `f d`, where a blend over `base` comes down to a gray or a color that the text does
    /// not read on.
    words_indexed: Option<[Color; 2]>,
    teal: Color,
    blue: Color,
    lavender: Color,
    text: Color,
    subtext0: Color,
    overlay1: Color,
    overlay0: Color,
    surface1: Color,
    surface0: Color,
    base: Color,
    mantle: Color,
    crust: Color,
}

impl Palette {
    const MOCHA: Self = Self {
        background: Background::Dark,
        syntax: "Catppuccin Mocha",
        pink: Color::from_u32(0x00f5_c2e7),
        peach: Color::from_u32(0x00fa_b387),
        warning: Color::from_u32(0x00fa_b387),
        warning_field: Color::from_u32(0x007a_4e38),
        warning_focus: Color::from_u32(0x00fd_d9bf),
        red_field: Color::from_u32(0x007a_3f52),
        red_focus: Color::from_u32(0x00fb_d0dc),
        tone_hotkey: Color::from_u32(0x005a_1530),
        mauve: Color::from_u32(0x00cb_a6f7),
        red: Color::from_u32(0x00f3_8ba8),
        yellow: Color::from_u32(0x00f9_e2af),
        green: Color::from_u32(0x00a6_e3a1),
        diff_added: Color::from_u32(0x00a6_e3a1),
        words_indexed: Some([Color::Indexed(88), Color::Indexed(22)]),
        teal: Color::from_u32(0x0094_e2d5),
        blue: Color::from_u32(0x0089_b4fa),
        lavender: Color::from_u32(0x00b4_befe),
        text: Color::from_u32(0x00cd_d6f4),
        subtext0: Color::from_u32(0x00a6_adc8),
        overlay1: Color::from_u32(0x007f_849c),
        overlay0: Color::from_u32(0x006c_7086),
        surface1: Color::from_u32(0x0045_475a),
        surface0: Color::from_u32(0x0031_3244),
        base: Color::from_u32(0x001e_1e2e),
        mantle: Color::from_u32(0x0018_1825),
        crust: Color::from_u32(0x0011_111b),
    };

    const LATTE: Self = Self {
        background: Background::Light,
        syntax: "Catppuccin Latte",
        pink: Color::from_u32(0x00ea_76cb),
        peach: Color::from_u32(0x00fe_640b),
        warning: Color::from_u32(0x00be_4b08),
        warning_field: Color::from_u32(0x00fb_e3d4),
        warning_focus: Color::from_u32(0x008a_3605),
        red_field: Color::from_u32(0x00fa_dadf),
        red_focus: Color::from_u32(0x008f_0a26),
        tone_hotkey: Color::from_u32(0x00ff_d27a),
        mauve: Color::from_u32(0x0088_39ef),
        red: Color::from_u32(0x00d2_0f39),
        yellow: Color::from_u32(0x00df_8e1d),
        green: Color::from_u32(0x0040_a02b),
        diff_added: Color::from_u32(0x002d_7a1f),
        words_indexed: Some([Color::Indexed(217), Color::Indexed(151)]),
        teal: Color::from_u32(0x0017_9299),
        blue: Color::from_u32(0x001e_66f5),
        lavender: Color::from_u32(0x0072_87fd),
        text: Color::from_u32(0x004c_4f69),
        subtext0: Color::from_u32(0x006c_6f85),
        overlay1: Color::from_u32(0x008c_8fa1),
        overlay0: Color::from_u32(0x009c_a0b0),
        surface1: Color::from_u32(0x00bc_c0cc),
        surface0: Color::from_u32(0x00cc_d0da),
        base: Color::from_u32(0x00ef_f1f5),
        mantle: Color::from_u32(0x00e6_e9ef),
        crust: Color::from_u32(0x00dc_e0e8),
    };

    /// The nearest colors of the 256-color palette, for terminals without 24-bit color.
    fn indexed(self) -> Self {
        Self {
            background: self.background,
            syntax: self.syntax,
            pink: indexed(self.pink),
            peach: indexed(self.peach),
            warning: indexed(self.warning),
            warning_field: indexed(self.warning_field),
            warning_focus: indexed(self.warning_focus),
            red_field: indexed(self.red_field),
            red_focus: indexed(self.red_focus),
            tone_hotkey: indexed(self.tone_hotkey),
            mauve: indexed(self.mauve),
            red: indexed(self.red),
            yellow: indexed(self.yellow),
            green: indexed(self.green),
            diff_added: indexed(self.diff_added),
            words_indexed: self.words_indexed,
            teal: indexed(self.teal),
            blue: indexed(self.blue),
            lavender: indexed(self.lavender),
            text: indexed(self.text),
            subtext0: indexed(self.subtext0),
            overlay1: indexed(self.overlay1),
            overlay0: indexed(self.overlay0),
            surface1: indexed(self.surface1),
            surface0: indexed(self.surface0),
            base: indexed(self.base),
            mantle: indexed(self.mantle),
            crust: indexed(self.crust),
        }
    }
}

/// The colors of the Noon themes, from the logo (`assets/icons/logo.svg`), by role.
#[derive(Debug, Clone, Copy)]
struct Noon {
    /// Whether `panel` is light or dark: dark in the dark variant, light in the light one.
    background: Background,
    /// delta's colors of code for that background.
    syntax: &'static str,
    /// Behind the others: the F-key bar, the line of tabs, the shadow; and the row under the
    /// cursor in the inactive panel.
    deep: Color,
    /// Panels; and the cursor of a list in a dialog without the focus.
    panel: Color,
    /// Dialogs and menus.
    surface: Color,
    /// Text fields.
    field: Color,
    /// Panel frames.
    line: Color,
    faint: Color,
    muted: Color,
    text: Color,
    /// Directories.
    bright: Color,
    /// The cursor, as the logo's selection; twice as light in the light variant.
    sun: Color,
    /// The menu bar, as the logo's frame; twice as light in the light variant.
    amber: Color,
    /// Text on `sun` and `amber`: cream in the dark variant, navy in the light one.
    ink: Color,
    /// Behind `ink` under the cursor on a file that came, and on one that changed, in place of
    /// `sun`, so that the text stays. In the dark variant a green and a gold darker than `sun`,
    /// which `ink` reads on better still: apart from it by their light, not by a hue alone,
    /// which red-green color blindness takes away, and apart from the dark orange of warnings.
    /// In the light one the green and the mark of the dark variant, as light as `sun`.
    cursor_came: Color,
    cursor_changed: Color,
    /// Headers, titles, the F-key numbers, and connecting hosts: a gold that reads on `panel`,
    /// `surface`, and `deep`.
    accent: Color,
    mark: Color,
    green: Color,
    teal: Color,
    red: Color,
    /// Behind error dialogs and the cursor where the user is root, under `ink`: a deep red in
    /// the dark variant, a pale one in the light one, as `sun` is to gold, rather than `red`,
    /// which is bright enough for text and glares as a background.
    danger: Color,
    /// Behind warnings, under `ink`: a dark orange, nearly brown, in the dark variant, a light
    /// one in the light one, as `danger` is to red.
    warning: Color,
    /// The color of the 256 that stands for `warning`, where the nearest is that of `sun` or
    /// `amber`: a warning must not look like the cursor or the menu bar.
    warning_indexed: Option<Color>,
    /// Behind the row of a file that went, under `ink`: a red stronger than the light of the
    /// rows that came or changed, and apart from `danger`, the cursor's where the user is root.
    gone: Color,
    /// The color of the 256 that stands for `gone`, where the nearest is that of the light of a
    /// change, and a blend over the panel that of `danger`.
    gone_indexed: Option<Color>,
    /// The colors of the 256 behind the words that changed, taken out and put in, in the viewer
    /// of `f d`, where a blend over `panel` comes down to a gray.
    words_indexed: Option<[Color; 2]>,
    /// Shades of `danger` and `warning`, for the dialogs in them: behind their text fields,
    /// darker in the dark variant and lighter in the light one; and behind what has the focus,
    /// the other way, apart from `sun` and `amber`. Each is the text on the other.
    danger_field: Color,
    danger_focus: Color,
    warning_field: Color,
    warning_focus: Color,
    /// The letters of labels on `danger` and `warning` and on their fields: `accent` in the dark
    /// variant, a dark brown in the light one, where `accent` does not read on them.
    tone_hotkey: Color,
    pink: Color,
}

impl Noon {
    const DARK: Self = Self {
        background: Background::Dark,
        syntax: "OneHalfDark",
        deep: Color::from_u32(0x000e_1a36),
        panel: Color::from_u32(0x001a_2b4e),
        surface: Color::from_u32(0x0022_3860),
        field: Color::from_u32(0x002d_4672),
        line: Color::from_u32(0x005a_72a0),
        faint: Color::from_u32(0x0070_84ab),
        muted: Color::from_u32(0x00a3_b0c8),
        text: Color::from_u32(0x00e2_e6ee),
        bright: Color::from_u32(0x00ff_fbea),
        sun: Color::from_u32(0x00a4_6d00),
        amber: Color::from_u32(0x0099_6400),
        ink: Color::from_u32(0x00ff_fbea),
        cursor_came: Color::from_u32(0x0027_6019),
        cursor_changed: Color::from_u32(0x006b_5200),
        accent: Color::from_u32(0x00ff_c24a),
        mark: Color::from_u32(0x00ff_9447),
        green: Color::from_u32(0x009b_d67e),
        teal: Color::from_u32(0x006c_cfd6),
        red: Color::from_u32(0x00f2_6b5e),
        danger: Color::from_u32(0x00a6_3a32),
        warning: Color::from_u32(0x008f_4f0c),
        // The nearest is `amber`'s, and the next `sun`'s.
        warning_indexed: Some(Color::Indexed(166)),
        gone: Color::from_u32(0x0091_4e57),
        gone_indexed: Some(Color::Indexed(88)),
        words_indexed: Some([Color::Indexed(88), Color::Indexed(22)]),
        danger_field: Color::from_u32(0x005e_1f1a),
        danger_focus: Color::from_u32(0x00f2_a39a),
        warning_field: Color::from_u32(0x005c_2c08),
        warning_focus: Color::from_u32(0x00f0_b27a),
        tone_hotkey: Color::from_u32(0x00ff_c24a),
        pink: Color::from_u32(0x00e5_9ae0),
    };

    const LIGHT: Self = Self {
        background: Background::Light,
        syntax: "OneHalfLight",
        deep: Color::from_u32(0x00cf_d7e6),
        panel: Color::from_u32(0x00ff_fbea),
        surface: Color::from_u32(0x00e8_ecf4),
        field: Color::from_u32(0x00ff_ffff),
        line: Color::from_u32(0x008c_9bbb),
        faint: Color::from_u32(0x006f_7c99),
        muted: Color::from_u32(0x004f_5e80),
        text: Color::from_u32(0x0026_375c),
        bright: Color::from_u32(0x0013_2040),
        sun: Color::from_u32(0x00ff_c24a),
        amber: Color::from_u32(0x00ff_b833),
        ink: Color::from_u32(0x0013_2040),
        cursor_came: Color::from_u32(0x009b_d67e),
        cursor_changed: Color::from_u32(0x00ff_9447),
        accent: Color::from_u32(0x00a3_5400),
        mark: Color::from_u32(0x00c4_501a),
        green: Color::from_u32(0x003a_8a2c),
        teal: Color::from_u32(0x000f_7c88),
        red: Color::from_u32(0x00c4_2b3a),
        danger: Color::from_u32(0x00f2_a39a),
        warning: Color::from_u32(0x00f9_955f),
        warning_indexed: None,
        gone: Color::from_u32(0x00da_787b),
        gone_indexed: None,
        words_indexed: None,
        danger_field: Color::from_u32(0x00ff_e0dc),
        danger_focus: Color::from_u32(0x00b8_2a26),
        warning_field: Color::from_u32(0x00ff_e4c0),
        warning_focus: Color::from_u32(0x00a9_480f),
        tone_hotkey: Color::from_u32(0x005c_2000),
        pink: Color::from_u32(0x00a8_439a),
    };

    /// The nearest colors of the 256-color palette, for terminals without 24-bit color.
    fn indexed(self) -> Self {
        Self {
            background: self.background,
            syntax: self.syntax,
            deep: indexed(self.deep),
            panel: indexed(self.panel),
            surface: indexed(self.surface),
            field: indexed(self.field),
            line: indexed(self.line),
            faint: indexed(self.faint),
            muted: indexed(self.muted),
            text: indexed(self.text),
            bright: indexed(self.bright),
            sun: indexed(self.sun),
            amber: indexed(self.amber),
            ink: indexed(self.ink),
            cursor_came: indexed(self.cursor_came),
            cursor_changed: indexed(self.cursor_changed),
            accent: indexed(self.accent),
            mark: indexed(self.mark),
            green: indexed(self.green),
            teal: indexed(self.teal),
            red: indexed(self.red),
            danger: indexed(self.danger),
            warning: self
                .warning_indexed
                .unwrap_or_else(|| indexed(self.warning)),
            warning_indexed: None,
            gone: self.gone_indexed.unwrap_or_else(|| indexed(self.gone)),
            gone_indexed: None,
            words_indexed: self.words_indexed,
            danger_field: indexed(self.danger_field),
            danger_focus: indexed(self.danger_focus),
            warning_field: indexed(self.warning_field),
            warning_focus: indexed(self.warning_focus),
            tone_hotkey: indexed(self.tone_hotkey),
            pink: indexed(self.pink),
        }
    }
}

/// The nearest color to `color` in the 6×6×6 cube or the gray ramp of the 256-color palette.
/// The 16 colors below them are left out: the terminal's palette decides those.
fn indexed(color: Color) -> Color {
    const LEVELS: [u8; 6] = [0, 95, 135, 175, 215, 255];
    let Color::Rgb(r, g, b) = color else {
        return color;
    };
    let distance = |(r2, g2, b2): (u8, u8, u8)| {
        let d = |a: u8, b: u8| (i32::from(a) - i32::from(b)).pow(2);
        d(r, r2) + d(g, g2) + d(b, b2)
    };
    let level = |value: u8| {
        (0u8..6)
            .min_by_key(|&index| (i32::from(LEVELS[usize::from(index)]) - i32::from(value)).abs())
            .unwrap_or(0)
    };
    let (ri, gi, bi) = (level(r), level(g), level(b));
    let cube = (
        LEVELS[usize::from(ri)],
        LEVELS[usize::from(gi)],
        LEVELS[usize::from(bi)],
    );
    // Gray `index` is 8 + 10 × index, for index 0 … 23.
    let mean = (u16::from(r) + u16::from(g) + u16::from(b)) / 3;
    let gray_index = u8::try_from((mean.saturating_sub(3) / 10).min(23)).unwrap_or(23);
    let gray = 8 + 10 * gray_index;
    if distance((gray, gray, gray)) < distance(cube) {
        Color::Indexed(232 + gray_index)
    } else {
        Color::Indexed(16 + 36 * ri + 6 * gi + bi)
    }
}

/// `color` brightened by `gain` per mille and laid at `alpha` per mille over `background`, as
/// a translucent color shows; `None` for a color the terminal's palette decides, whose value is
/// not known. In 256 colors when either of them is.
pub(crate) fn blend(color: Color, background: Color, (gain, alpha): (u16, u16)) -> Option<Color> {
    let (front, back) = (rgb(color)?, rgb(background)?);
    let alpha = u32::from(alpha.min(1000));
    let mix = |front: u8, back: u8| {
        let front = (u32::from(front) * u32::from(gain) / 1000).min(255);
        let mixed = (front * alpha + u32::from(back) * (1000 - alpha) + 500) / 1000;
        u8::try_from(mixed).unwrap_or(u8::MAX)
    };
    let mixed = Color::Rgb(
        mix(front.0, back.0),
        mix(front.1, back.1),
        mix(front.2, back.2),
    );
    let indexed_in = |color: Color| matches!(color, Color::Indexed(_));
    Some(if indexed_in(color) || indexed_in(background) {
        indexed(mixed)
    } else {
        mixed
    })
}

/// A mark over the panel behind a marked row: faint, apart from the panel and from the inactive
/// cursor in 256 colors too, and quiet enough that names of every kind read on it.
const TINT: u16 = 180;
/// The light of a row that came or changed: stronger than a mark's, as it shows for a moment
/// alone, and so apart from the marks and the cursor in 256 colors too.
const LIT: u16 = 400;
/// The light of a row that went: stronger still, where red at [`LIT`] comes down in 256 colors to
/// the gold of a change.
const GONE: u16 = 550;
/// The light under the inactive cursor: fainter over it than over the panel for the rows lit
/// around it, so that it stands apart from them in 256 colors too, where both kinds may come
/// down to one gray.
const FAINT_LIT: u16 = 200;

/// A background of `color` laid at `alpha` per mille over `under`; none where either is a color
/// the terminal's palette decides.
fn over(color: Color, under: Color, alpha: u16) -> Style {
    blend(color, under, (1000, alpha)).map_or_else(Style::new, |color| Style::new().bg(color))
}

/// The red, green, and blue of `color`: of an RGB color, or of one of the 6×6×6 cube or the
/// gray ramp of the 256-color palette, whose values are fixed.
fn rgb(color: Color) -> Option<(u8, u8, u8)> {
    const LEVELS: [u8; 6] = [0, 95, 135, 175, 215, 255];
    match color {
        Color::Rgb(r, g, b) => Some((r, g, b)),
        Color::Indexed(index @ 16..=231) => {
            let cube = usize::from(index - 16);
            Some((LEVELS[cube / 36], LEVELS[cube / 6 % 6], LEVELS[cube % 6]))
        }
        Color::Indexed(index @ 232..) => {
            let gray = 8 + 10 * (index - 232);
            Some((gray, gray, gray))
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use std::assert_matches;

    use noc_vfs::Metadata;

    use super::*;

    fn entry(kind: FileKind, permissions: u32, target_kind: Option<FileKind>) -> DirEntry {
        DirEntry {
            name: b"x".to_vec(),
            metadata: Metadata {
                kind,
                size: None,
                permissions: Some(permissions),
                modified: None,
                uid: None,
                gid: None,
                inode: None,
            },
            target_kind,
            link_target: None,
        }
    }

    #[test]
    fn host_states_show_on_dialogs() {
        let statuses = [
            HostStatus::Idle,
            HostStatus::Connecting,
            HostStatus::Connected,
            HostStatus::Failed,
        ];
        let themes = Theme::NAMES.iter().flat_map(|name| {
            [ColorDepth::TrueColor, ColorDepth::Indexed]
                .into_iter()
                .filter_map(move |depth| Theme::by_name(name, depth))
        });
        for theme in themes {
            let background = theme.dialog.bg;
            for status in statuses {
                let style = theme.dialog.patch(theme.dialog_host_status(status));
                assert!(
                    style.fg.is_none() || style.fg != background,
                    "{status:?} on {background:?}"
                );
            }
        }
        let theme = Theme::mc_classic();
        assert_eq!(
            theme
                .dialog
                .patch(theme.dialog_host_status(HostStatus::Idle))
                .fg,
            Some(Color::Black)
        );
        assert_eq!(
            theme.dialog_host_status(HostStatus::Connected).fg,
            Some(Color::Green)
        );
    }

    #[test]
    fn marks_of_text_cut_short_stand_out_where_they_are_drawn() {
        for name in Theme::NAMES {
            for depth in [ColorDepth::TrueColor, ColorDepth::Indexed] {
                let theme = Theme::by_name(name, depth).unwrap();
                let surfaces = [
                    ("panel", theme.panel, theme.truncated),
                    ("cursor", theme.cursor, theme.truncated_cursor),
                    ("dialog", theme.dialog, theme.truncated_dialog),
                    ("menu", theme.menu, theme.truncated_menu),
                    ("selected", theme.menu_selected, theme.truncated_cursor),
                    ("F-key bar", theme.fkey_label, theme.truncated_bar),
                    ("menu bar", theme.menu_bar_inactive, theme.truncated_bar),
                    ("tabs", theme.tab, theme.truncated_bar),
                    ("error", theme.error_dialog, theme.truncated_error),
                    ("warning", theme.warning_dialog, theme.truncated_warning),
                ];
                for (surface, style, mark) in surfaces {
                    let marked = style.patch(mark);
                    assert_ne!(marked, style, "{name} {depth:?}: {surface}");
                    if let (Some(fg), Some(bg)) = (marked.fg, marked.bg) {
                        assert_ne!(fg, bg, "{name} {depth:?}: {surface}");
                    }
                }
            }
        }
    }

    #[test]
    fn the_numbers_of_tabs_read_on_the_line_of_tabs_too() {
        for name in Theme::NAMES {
            for depth in [ColorDepth::TrueColor, ColorDepth::Indexed] {
                let theme = Theme::by_name(name, depth).unwrap();
                let number = theme.tab.patch(theme.tab_number);
                if let (Some(fg), Some(bg)) = (number.fg, number.bg) {
                    assert_ne!(fg, bg, "{name} {depth:?}");
                }
            }
        }
    }

    #[test]
    fn the_tab_that_shows_in_a_title_stands_out_from_the_window_and_its_letters_read_on_it() {
        for name in Theme::NAMES {
            for depth in [ColorDepth::TrueColor, ColorDepth::Indexed] {
                let theme = Theme::by_name(name, depth).unwrap();
                let tab = theme.unfocused_cursor(theme.dialog);
                assert_ne!(tab, theme.dialog, "{name} {depth:?}");
                for text in [tab, tab.patch(theme.dialog_hotkey)] {
                    assert!(text.bg.is_none() || text.fg != text.bg, "{name} {depth:?}");
                }
                // A theme in RGB never comes down to the 16 colors of the terminal's palette.
                if depth == ColorDepth::Indexed && !["mc-classic", "terminal"].contains(name) {
                    assert_matches!(tab.bg, Some(Color::Indexed(16..)), "{name}");
                }
            }
        }
    }

    #[test]
    fn text_that_warns_or_tells_a_failure_in_a_dialog_stands_out_and_is_not_crossed_out() {
        for name in Theme::NAMES {
            for depth in [ColorDepth::TrueColor, ColorDepth::Indexed] {
                let theme = Theme::by_name(name, depth).unwrap();
                let roles = [
                    ("warning", theme.dialog_warning_text),
                    ("error", theme.dialog_error_text),
                ];
                for (role, style) in roles {
                    let text = theme.dialog.patch(style);
                    assert_ne!(text, theme.dialog, "{name} {depth:?}: {role}");
                    let crossed = text.add_modifier.contains(Modifier::CROSSED_OUT);
                    assert!(!crossed, "{name} {depth:?}: {role}");
                    if let (Some(fg), Some(bg)) = (text.fg, text.bg) {
                        assert_ne!(fg, bg, "{name} {depth:?}: {role}");
                    }
                }
                let [warning, error] = roles.map(|(_, style)| style.fg);
                if warning.is_some() {
                    assert_ne!(warning, error, "{name} {depth:?}");
                }
            }
        }
    }

    #[test]
    fn warnings_have_a_background_of_their_own() {
        for name in Theme::NAMES {
            for depth in [ColorDepth::TrueColor, ColorDepth::Indexed] {
                let theme = Theme::by_name(name, depth).unwrap();
                let Some(background) = theme.warning_dialog.bg else {
                    continue;
                };
                let others = [
                    ("dialog", theme.dialog),
                    ("error", theme.error_dialog),
                    ("cursor", theme.cursor),
                    ("menu bar", theme.menu_bar_inactive),
                    ("focused", theme.warning_button_focused),
                ];
                for (other, style) in others {
                    assert_ne!(Some(background), style.bg, "{name} {depth:?}: {other}");
                }
                for style in [theme.warning_dialog, theme.warning_title] {
                    assert_ne!(style.fg, Some(background), "{name} {depth:?}");
                    assert_eq!(style.bg, Some(background), "{name} {depth:?}");
                }
            }
        }
    }

    #[test]
    fn letters_stand_out_on_the_dialogs_the_menus_and_their_cursors() {
        for name in Theme::NAMES {
            for depth in [ColorDepth::TrueColor, ColorDepth::Indexed] {
                let theme = Theme::by_name(name, depth).unwrap();
                let surfaces = [
                    ("dialog", theme.dialog, theme.dialog_hotkey),
                    ("button", theme.dialog_button, theme.dialog_hotkey),
                    (
                        "focused",
                        theme.dialog_button_focused,
                        theme.dialog_hotkey_focused,
                    ),
                    ("error", theme.error_dialog, theme.error_hotkey),
                    (
                        "error focused",
                        theme.error_button_focused,
                        theme.error_hotkey_focused,
                    ),
                    ("warning", theme.warning_dialog, theme.warning_hotkey),
                    (
                        "warning focused",
                        theme.warning_button_focused,
                        theme.warning_hotkey_focused,
                    ),
                    ("error field", theme.error_input, theme.error_input_hotkey),
                    (
                        "warning field",
                        theme.warning_input,
                        theme.warning_input_hotkey,
                    ),
                    ("menu", theme.menu, theme.menu_hotkey),
                    ("selected", theme.menu_selected, theme.menu_hotkey_selected),
                    ("menu bar", theme.menu_bar, theme.menu_hotkey_selected),
                ];
                for (surface, style, letter) in surfaces {
                    let marked = style.patch(letter);
                    assert_ne!(marked, style, "{name} {depth:?}: {surface}");
                    if let (Some(fg), Some(bg)) = (marked.fg, marked.bg) {
                        assert_ne!(fg, bg, "{name} {depth:?}: {surface}");
                    }
                }
            }
        }
    }

    #[test]
    fn letters_of_errors_and_warnings_have_a_color_as_those_of_dialogs() {
        for name in Theme::NAMES {
            for depth in [ColorDepth::TrueColor, ColorDepth::Indexed] {
                let theme = Theme::by_name(name, depth).unwrap();
                if theme.dialog_hotkey.fg.is_none() {
                    continue;
                }
                let surfaces = [
                    ("error", theme.error_dialog, theme.error_hotkey),
                    ("warning", theme.warning_dialog, theme.warning_hotkey),
                    ("error field", theme.error_input, theme.error_input_hotkey),
                    (
                        "warning field",
                        theme.warning_input,
                        theme.warning_input_hotkey,
                    ),
                ];
                for (surface, style, letter) in surfaces {
                    let marked = style.patch(letter);
                    assert!(letter.fg.is_some(), "{name} {depth:?}: {surface}");
                    assert_ne!(marked.fg, style.fg, "{name} {depth:?}: {surface}");
                }
                // On the focus, as in the other dialogs.
                for focused in [theme.error_hotkey_focused, theme.warning_hotkey_focused] {
                    let plain = theme.dialog_hotkey_focused;
                    assert_eq!(focused.fg.is_some(), plain.fg.is_some(), "{name} {depth:?}");
                }
            }
        }
    }

    #[test]
    fn matches_found_stand_out_on_the_panels_the_dialogs_and_the_cursor() {
        for name in Theme::NAMES {
            for depth in [ColorDepth::TrueColor, ColorDepth::Indexed] {
                let theme = Theme::by_name(name, depth).unwrap();
                let surfaces = [
                    ("panel", theme.panel),
                    ("dialog", theme.dialog),
                    ("cursor", theme.cursor),
                ];
                for (surface, style) in surfaces {
                    let found = style.patch(theme.find_match);
                    assert_ne!(found, style, "{name} {depth:?}: {surface}");
                    assert!(
                        found.bg.is_none() || found.bg != style.bg || found.fg != style.fg,
                        "{name} {depth:?}: {surface}"
                    );
                    if let (Some(fg), Some(bg)) = (found.fg, found.bg) {
                        assert_ne!(fg, bg, "{name} {depth:?}: {surface}");
                    }
                }
                let on_cursor = theme.cursor.patch(theme.find_match);
                if on_cursor.bg.is_some() {
                    assert_ne!(on_cursor.bg, theme.cursor.bg, "{name} {depth:?}");
                    assert_ne!(on_cursor.bg, theme.dialog.bg, "{name} {depth:?}");
                    assert_ne!(on_cursor.bg, theme.panel.bg, "{name} {depth:?}");
                }
            }
        }
    }

    #[test]
    fn what_cannot_be_used_shows_apart_in_a_field() {
        for name in Theme::NAMES {
            for depth in [ColorDepth::TrueColor, ColorDepth::Indexed] {
                let theme = Theme::by_name(name, depth).unwrap();
                for field in [theme.dialog_input, theme.error_input, theme.warning_input] {
                    let disabled = field.patch(theme.disabled);
                    assert!(disabled != field, "{name} {depth:?}");
                    assert!(
                        disabled.fg.is_none() || disabled.fg != field.bg,
                        "{name} {depth:?}: shows on the field"
                    );
                }
            }
        }
    }

    #[test]
    fn fields_of_errors_and_warnings_stand_apart_from_their_dialog_and_its_focus() {
        for name in Theme::NAMES {
            for depth in [ColorDepth::TrueColor, ColorDepth::Indexed] {
                let theme = Theme::by_name(name, depth).unwrap();
                let tones = [
                    (
                        "error",
                        theme.error_dialog,
                        theme.error_input,
                        theme.error_button_focused,
                    ),
                    (
                        "warning",
                        theme.warning_dialog,
                        theme.warning_input,
                        theme.warning_button_focused,
                    ),
                ];
                for (tone, body, input, focused) in tones {
                    let Some(background) = input.bg else {
                        // Without colors, reverse video, as the fields of every dialog.
                        assert_eq!(input, theme.dialog_input, "{name}: {tone}");
                        continue;
                    };
                    assert_ne!(body.bg, Some(background), "{name} {depth:?}: {tone}");
                    assert_ne!(focused.bg, Some(background), "{name} {depth:?}: {tone}");
                    assert_ne!(input.fg, Some(background), "{name} {depth:?}: {tone}");
                    if *name == "mc-classic" {
                        continue;
                    }
                    // Shades of the tone, apart from the colors of plain dialogs, the cursor,
                    // and the menu bar.
                    let others = [
                        ("dialog", theme.dialog),
                        ("field", theme.dialog_input),
                        ("focus", theme.dialog_button_focused),
                        ("cursor", theme.cursor),
                        ("menu bar", theme.menu_bar_inactive),
                    ];
                    for (other, style) in others {
                        for (part, ours) in [("field", input), ("focus", focused)] {
                            assert_ne!(
                                ours.bg, style.bg,
                                "{name} {depth:?}: {tone} {part} as {other}"
                            );
                        }
                    }
                    assert_ne!(focused.fg, focused.bg, "{name} {depth:?}: {tone}");
                    assert_ne!(focused.bg, body.bg, "{name} {depth:?}: {tone}");
                    if depth == ColorDepth::Indexed {
                        assert_matches!(
                            background,
                            Color::Indexed(16..),
                            "{name}: {tone}: {background:?}"
                        );
                    }
                }
            }
        }
    }

    #[test]
    fn brackets_and_symbols_of_boxes_show_apart_on_dialogs_and_fields() {
        for name in Theme::NAMES {
            for depth in [ColorDepth::TrueColor, ColorDepth::Indexed] {
                let theme = Theme::by_name(name, depth).unwrap();
                let tones = [
                    (
                        // The check box of a setting under the cursor without the focus too,
                        // where that is a color: dimmed, as in `terminal`, it is as the focus.
                        [theme.dialog, theme.dialog_input]
                            .into_iter()
                            .chain(
                                (theme.dialog_cursor_inactive.bg)
                                    .map(|_| theme.unfocused_cursor(theme.dialog)),
                            )
                            .collect::<Vec<_>>(),
                        (theme.dialog_bracket, theme.dialog_symbol),
                    ),
                    (
                        vec![theme.error_dialog, theme.error_input],
                        (theme.error_bracket, theme.error_symbol),
                    ),
                    (
                        vec![theme.warning_dialog, theme.warning_input],
                        (theme.warning_bracket, theme.warning_symbol),
                    ),
                ];
                let surfaces = tones.into_iter().flat_map(|(unders, marks)| {
                    unders.into_iter().map(move |under| (under, marks))
                });
                for (under, (bracket, symbol)) in surfaces {
                    let bracket = under.patch(bracket);
                    let symbol = under.patch(symbol);
                    assert!(bracket != under, "{name} {depth:?}: brackets");
                    assert!(symbol != under, "{name} {depth:?}: symbols");
                    assert!(bracket != symbol, "{name} {depth:?}");
                    for over in [bracket, symbol] {
                        assert!(
                            over.fg.is_none() || over.fg != over.bg,
                            "{name} {depth:?}: shows"
                        );
                    }
                }
                // The marks of the pull-down menu.
                let mark = theme.menu.patch(theme.dialog_symbol);
                assert!(mark != theme.menu, "{name} {depth:?}: menu");
                assert!(mark.fg.is_none() || mark.fg != mark.bg);
            }
        }
    }

    #[test]
    fn the_inactive_cursor_of_a_dialog_stands_apart_from_its_body_fields_and_focus() {
        for name in Theme::NAMES {
            for depth in [ColorDepth::TrueColor, ColorDepth::Indexed] {
                let theme = Theme::by_name(name, depth).unwrap();
                let idle = theme.dialog_cursor_inactive;
                assert_eq!(idle.fg, None, "{name}: keeps the rows' colors");
                let row = theme.unfocused_cursor(theme.dialog);
                assert_eq!(row, theme.dialog.patch(idle), "{name} {depth:?}");
                for (what, other) in [
                    ("body", theme.dialog),
                    ("field", theme.dialog.patch(theme.dialog_input)),
                    ("focus", theme.dialog.patch(theme.dialog_button_focused)),
                ] {
                    assert_ne!(row, other, "{name} {depth:?}: {what}");
                    if idle.bg.is_some() {
                        assert_ne!(row.bg, other.bg, "{name} {depth:?}: {what}");
                    }
                }
                assert!(
                    row.bg.is_none() || row.fg != row.bg,
                    "{name} {depth:?}: the text"
                );
                let found = theme.dialog.patch(theme.find_match);
                assert_eq!(theme.unfocused_cursor(found).bg, found.bg, "{name}: found");
            }
        }
    }

    #[test]
    fn rows_that_came_changed_or_went_stand_apart_from_the_panel_its_marks_and_cursor() {
        for name in Theme::NAMES {
            for depth in [ColorDepth::TrueColor, ColorDepth::Indexed] {
                let theme = Theme::by_name(name, depth).unwrap();
                let tinted = name.starts_with("noon") || name.starts_with("catppuccin");
                let lights = [theme.added, theme.changed, theme.gone];
                for (index, lit) in lights.into_iter().enumerate() {
                    assert!(theme.panel.patch(lit) != theme.panel, "{name} {depth:?}");
                    assert!(lights[..index].iter().all(|other| *other != lit), "{name}");
                    assert!(lit != theme.root_cursor, "{name} {depth:?}");
                    if tinted {
                        let others = [
                            theme.panel.bg,
                            theme.marked.bg,
                            theme.cursor_inactive.bg,
                            theme.root_cursor.bg,
                        ];
                        assert!(lit.bg.is_some(), "{name} {depth:?}");
                        assert!(!others.contains(&lit.bg), "{name} {depth:?}");
                        let before = lights[..index].iter().map(|other| other.bg);
                        assert!(
                            !before.collect::<Vec<_>>().contains(&lit.bg),
                            "{name} {depth:?}"
                        );
                    }
                    if let (Some(fg), Some(bg)) = (lit.fg, lit.bg) {
                        assert_ne!(fg, bg, "{name} {depth:?}");
                    }
                }
                if tinted {
                    for lit in [theme.added, theme.changed] {
                        assert_eq!(lit.fg, None, "{name}: keeps the names' colors");
                    }
                    // Faded into the panel with the light, as nothing of it is there.
                    assert!(theme.gone.fg.is_some(), "{name}");
                }
                assert!(
                    !theme.gone.add_modifier.contains(Modifier::CROSSED_OUT),
                    "{name}"
                );
            }
        }
    }

    #[test]
    fn the_cursors_light_what_changed_apart_from_themselves_and_the_rows_lit_around_them() {
        for name in Theme::NAMES {
            for depth in [ColorDepth::TrueColor, ColorDepth::Indexed] {
                let theme = Theme::by_name(name, depth).unwrap();
                let tinted = name.starts_with("noon") || name.starts_with("catppuccin");
                let active = theme.panel.patch(theme.cursor);
                let inactive = theme.panel.patch(theme.cursor_inactive);
                let lights = [
                    (theme.added, theme.cursor_added, theme.cursor_inactive_added),
                    (
                        theme.changed,
                        theme.cursor_changed,
                        theme.cursor_inactive_changed,
                    ),
                ];
                for (row, on_active, on_inactive) in lights {
                    let row = theme.panel.patch(row);
                    let (lit, idle) = (active.patch(on_active), inactive.patch(on_inactive));
                    for (cursor, lit) in [(active, lit), (inactive, idle)] {
                        assert!(lit != cursor && lit != row, "{name} {depth:?}");
                        if let (Some(fg), Some(bg)) = (lit.fg, lit.bg) {
                            assert_ne!(fg, bg, "{name} {depth:?}");
                        }
                        if tinted {
                            assert!(lit.bg != cursor.bg && lit.bg != row.bg, "{name} {depth:?}");
                        }
                    }
                    if theme.find_match.bg.is_some() {
                        assert_ne!(lit.bg, theme.find_match.bg, "{name} {depth:?}");
                    }
                    if tinted {
                        assert_eq!(on_active.fg, None, "{name}: keeps the cursor's text");
                        assert_eq!(on_inactive.fg, None, "{name}: keeps the names' colors");
                    }
                }
                assert!(theme.cursor_added != theme.cursor_changed, "{name}");
                if depth == ColorDepth::TrueColor {
                    assert!(
                        theme.cursor_inactive_added != theme.cursor_inactive_changed,
                        "{name}"
                    );
                }
            }
        }
    }

    #[test]
    fn the_inactive_cursor_stands_out_from_the_panel() {
        for name in Theme::NAMES {
            for depth in [ColorDepth::TrueColor, ColorDepth::Indexed] {
                let theme = Theme::by_name(name, depth).unwrap();
                let row = theme.panel.patch(theme.cursor_inactive);
                assert!(row != theme.panel, "{name} {depth:?}");
                assert_eq!(
                    theme.cursor_inactive.fg, None,
                    "{name}: keeps the names' colors"
                );
            }
        }
    }

    #[test]
    fn callouts_keep_the_colors_of_their_text_beside_a_bar_of_their_kind() {
        let kinds = [
            Callout::Info,
            Callout::Success,
            Callout::Warning,
            Callout::Error,
        ];
        for name in Theme::NAMES {
            for depth in [ColorDepth::TrueColor, ColorDepth::Indexed] {
                let theme = Theme::by_name(name, depth).unwrap();
                for kind in kinds {
                    let (bar, tint) = theme.callout(kind);
                    assert_eq!(tint.fg, None, "{name} {kind:?}: keeps the text's colors");
                    assert!(tint.add_modifier.is_empty(), "{name} {kind:?}");
                    let bar = theme.dialog.patch(bar).patch(tint);
                    assert!(
                        bar.fg.is_none() || bar.fg != bar.bg,
                        "{name} {depth:?} {kind:?}: the bar"
                    );
                    let Some(background) = tint.bg else {
                        let tinted = name.starts_with("noon") || name.starts_with("catppuccin");
                        assert!(
                            !(tinted && depth == ColorDepth::TrueColor),
                            "{name} {kind:?}: tinted in 24-bit color"
                        );
                        continue;
                    };
                    let others = [
                        ("dialog", theme.dialog),
                        ("field", theme.dialog_input),
                        ("focus", theme.dialog_button_focused),
                    ];
                    for (other, style) in others {
                        assert_ne!(
                            style.bg,
                            Some(background),
                            "{name} {depth:?} {kind:?}: {other}"
                        );
                    }
                    if depth == ColorDepth::Indexed {
                        assert_matches!(background, Color::Indexed(16..), "{name}: {background:?}");
                    }
                }
                let bars = kinds.map(|kind| theme.callout(kind).0.fg);
                if bars[0].is_some() {
                    for (index, bar) in bars.iter().enumerate() {
                        assert!(!bars[..index].contains(bar), "{name} {depth:?}: {bars:?}");
                    }
                }
            }
        }
    }

    #[test]
    fn marked_rows_keep_their_colors_on_a_background_of_their_own() {
        for name in Theme::NAMES {
            for depth in [ColorDepth::TrueColor, ColorDepth::Indexed] {
                let theme = Theme::by_name(name, depth).unwrap();
                let marked = theme.marked;
                assert_eq!(marked.fg, None, "{name}: keeps the names' colors");
                assert!(marked.add_modifier.is_empty(), "{name}: no underline");
                let bar = theme.panel_border.patch(theme.mark).patch(marked);
                assert!(
                    bar.fg.is_none() || bar.fg != bar.bg,
                    "{name} {depth:?}: the bar"
                );
                let Some(background) = marked.bg else {
                    assert!(
                        ["mc-classic", "terminal"].contains(name),
                        "{name}: the bar alone"
                    );
                    continue;
                };
                let others = [
                    ("panel", theme.panel),
                    ("cursor", theme.cursor),
                    ("inactive cursor", theme.cursor_inactive),
                ];
                for (other, style) in others {
                    assert_ne!(style.bg, Some(background), "{name} {depth:?}: {other}");
                }
                if depth == ColorDepth::Indexed {
                    assert_matches!(background, Color::Indexed(16..), "{name}: {background:?}");
                }
            }
        }
    }

    #[test]
    fn units_of_sizes_stand_out_from_m_on_and_show_on_the_panel_and_the_inactive_cursor() {
        for name in Theme::NAMES {
            for depth in [ColorDepth::TrueColor, ColorDepth::Indexed] {
                let theme = Theme::by_name(name, depth).unwrap();
                let [mega, giga, tera] = theme.size_units;
                let powers = [0, 1, 2, 3, 4, 6].map(|power| theme.size_unit(power));
                let text = Style::new();
                assert_eq!(powers, [text, text, mega, giga, tera, tera], "{name}");
                for unit in theme.size_units {
                    let bold = ratatui::style::Modifier::BOLD;
                    assert!(unit.add_modifier.contains(bold), "{name}");
                    for bg in [theme.panel.bg, theme.cursor_inactive.bg] {
                        assert!(unit.fg.is_none() || unit.fg != bg, "{name} {depth:?}");
                    }
                }
                if *name != "terminal" {
                    assert!(mega != giga && giga != tera && mega != tera, "{name}");
                }
            }
        }
    }

    #[test]
    fn every_name_is_a_theme() {
        for name in Theme::NAMES {
            assert!(
                Theme::by_name(name, ColorDepth::TrueColor).is_some(),
                "{name}"
            );
        }
        assert_eq!(Theme::by_name("solarized", ColorDepth::TrueColor), None);
    }

    #[test]
    fn a_theme_says_its_panels_are_light_or_dark_as_their_color_is() {
        for name in Theme::NAMES {
            for depth in [ColorDepth::TrueColor, ColorDepth::Indexed] {
                let theme = Theme::by_name(name, depth).unwrap();
                let seen = match theme.panel.bg {
                    // The luma of Rec. 709, against the middle.
                    Some(color @ (Color::Rgb(..) | Color::Indexed(_))) => {
                        let (r, g, b) = rgb(color).unwrap();
                        let luma = 2126 * u32::from(r) + 7152 * u32::from(g) + 722 * u32::from(b);
                        Some(if luma > 10_000 * 128 {
                            Background::Light
                        } else {
                            Background::Dark
                        })
                    }
                    Some(Color::Blue) => Some(Background::Dark),
                    None => None,
                    other => panic!("{name}: a panel on {other:?}"),
                };
                assert_eq!(theme.background, seen, "{name}, {depth:?}");
            }
        }
    }

    #[test]
    fn catppuccin_flavors_share_their_roles() {
        let theme = |name| Theme::by_name(name, ColorDepth::TrueColor).unwrap();
        let (mocha, latte) = (theme("catppuccin-mocha"), theme("catppuccin-latte"));
        assert_eq!(mocha.panel.bg, Some(Color::Rgb(0x1e, 0x1e, 0x2e)));
        assert_eq!(latte.panel.bg, Some(Color::Rgb(0xef, 0xf1, 0xf5)));
        assert_eq!(mocha.directory.fg, Some(Color::Rgb(0x89, 0xb4, 0xfa)));
        assert_eq!(latte.directory.fg, Some(Color::Rgb(0x1e, 0x66, 0xf5)));
        for theme in [mocha, latte] {
            assert_ne!(theme.panel.bg, theme.dialog.bg);
            assert_ne!(theme.dialog.bg, theme.dialog_input.bg);
            assert_eq!(theme.cursor, theme.dialog_button_focused);
        }
    }

    #[test]
    fn noon_variants_take_the_logo_colors() {
        let theme = |name| Theme::by_name(name, ColorDepth::TrueColor).unwrap();
        let (dark, light) = (theme("noon-dark"), theme("noon-light"));
        assert_eq!(dark.panel.bg, Some(Color::Rgb(0x1a, 0x2b, 0x4e)));
        assert_eq!(light.panel.bg, Some(Color::Rgb(0xff, 0xfb, 0xea)));
        assert_eq!(dark.cursor.bg, Some(Color::Rgb(0xa4, 0x6d, 0x00)));
        assert_eq!(light.cursor.bg, Some(Color::Rgb(0xff, 0xc2, 0x4a)));
        assert_eq!(
            dark.menu_bar_inactive.bg,
            Some(Color::Rgb(0x99, 0x64, 0x00))
        );
        assert_eq!(
            light.menu_bar_inactive.bg,
            Some(Color::Rgb(0xff, 0xb8, 0x33))
        );
        assert_eq!(dark.warning_dialog.bg, Some(Color::Rgb(0x8f, 0x4f, 0x0c)));
        let dark_256 = Theme::by_name("noon-dark", ColorDepth::Indexed).unwrap();
        assert_eq!(dark_256.warning_dialog.bg, Some(Color::Indexed(166)));
        for theme in [&dark, &light] {
            assert_ne!(theme.panel.bg, theme.dialog.bg);
            assert_ne!(theme.dialog.bg, theme.dialog_input.bg);
        }
        for depth in [ColorDepth::TrueColor, ColorDepth::Indexed] {
            for name in ["noon-dark", "noon-light"] {
                let theme = Theme::by_name(name, depth).unwrap();
                let fg = |style: Style| style.fg;
                let kinds = [
                    fg(theme.directory),
                    fg(theme.executable),
                    fg(theme.symlink),
                    fg(theme.stale_link),
                    fg(theme.device),
                    fg(theme.mark),
                ];
                for (index, kind) in kinds.iter().enumerate() {
                    assert!(!kinds[index + 1..].contains(kind), "{name}: {kind:?}");
                }
            }
        }
    }

    #[test]
    fn rgb_comes_down_to_the_256_color_palette() {
        assert_eq!(indexed(Color::Rgb(0, 0, 0)), Color::Indexed(16));
        assert_eq!(indexed(Color::Rgb(255, 0, 0)), Color::Indexed(196));
        assert_eq!(indexed(Color::Rgb(255, 255, 255)), Color::Indexed(231));
        assert_eq!(indexed(Color::Rgb(0x1e, 0x1e, 0x2e)), Color::Indexed(235));
        assert_eq!(indexed(Color::Rgb(0x89, 0xb4, 0xfa)), Color::Indexed(111));
        assert_eq!(indexed(Color::Blue), Color::Blue);
        for name in [
            "catppuccin-mocha",
            "catppuccin-latte",
            "noon-dark",
            "noon-light",
        ] {
            let theme = Theme::by_name(name, ColorDepth::Indexed).unwrap();
            let layers = [
                theme.panel.bg,
                theme.dialog.bg,
                theme.dialog_input.bg,
                theme.fkey_number.bg,
            ];
            for (index, layer) in layers.iter().enumerate() {
                assert_matches!(layer, Some(Color::Indexed(16..)), "{name}: {layer:?}");
                assert!(!layers[index + 1..].contains(layer), "{name}: {layer:?}");
            }
            assert_matches!(theme.directory.fg, Some(Color::Indexed(16..)));
        }
    }

    #[test]
    fn colors_blend_into_their_background_where_their_values_are_known() {
        let (white, black) = (Color::Rgb(255, 255, 255), Color::Rgb(0, 0, 0));
        assert_eq!(blend(white, black, (1000, 1000)), Some(white));
        assert_eq!(blend(white, black, (1000, 0)), Some(black));
        assert_eq!(
            blend(white, black, (1000, 500)),
            Some(Color::Rgb(128, 128, 128))
        );
        let gold = Color::Rgb(200, 100, 0);
        assert_eq!(
            blend(gold, black, (1150, 1000)),
            Some(Color::Rgb(230, 115, 0))
        );
        // In 256 colors, the cube and the gray ramp have values; the low 16 do not.
        assert_eq!(
            blend(Color::Indexed(231), Color::Indexed(16), (1000, 1000)),
            Some(Color::Indexed(231))
        );
        assert_eq!(
            blend(Color::Indexed(255), Color::Indexed(232), (1000, 0)),
            Some(Color::Indexed(232))
        );
        assert_eq!(blend(white, Color::Blue, (1000, 500)), None);
        assert_eq!(blend(Color::LightYellow, black, (1000, 500)), None);
    }

    #[test]
    fn dots_show_on_the_panels_and_the_dialogs() {
        for name in Theme::NAMES {
            for depth in [ColorDepth::TrueColor, ColorDepth::Indexed] {
                let theme = Theme::by_name(name, depth).unwrap();
                for (surface, busy) in
                    [(theme.panel, theme.busy), (theme.dialog, theme.busy_dialog)]
                {
                    let drawn = surface.patch(busy);
                    if let (Some(fg), Some(bg)) = (drawn.fg, drawn.bg) {
                        assert_ne!(fg, bg, "{name} {depth:?}");
                    }
                }
            }
        }
    }

    #[test]
    fn colorterm_tells_true_color() {
        let depth =
            |value: Option<&str>| ColorDepth::from_colorterm(value.map(std::ffi::OsStr::new));
        assert_eq!(depth(Some("truecolor")), ColorDepth::TrueColor);
        assert_eq!(depth(Some("24bit")), ColorDepth::TrueColor);
        assert_eq!(depth(Some("256color")), ColorDepth::Indexed);
        assert_eq!(depth(Some("")), ColorDepth::Indexed);
        assert_eq!(depth(None), ColorDepth::Indexed);
    }

    #[test]
    fn mc_classic_highlights_entries_by_kind_as_mc_does() {
        let theme = Theme::mc_classic();
        let fg = |entry: DirEntry| theme.entry(&entry).fg;
        assert_eq!(fg(entry(FileKind::Dir, 0o755, None)), Some(Color::White));
        let link_to_dir = entry(FileKind::Symlink, 0o777, Some(FileKind::Dir));
        assert_eq!(fg(link_to_dir), Some(Color::White));
        assert_eq!(
            fg(entry(FileKind::Symlink, 0o777, None)),
            Some(Color::LightRed)
        );
        assert_eq!(
            fg(entry(FileKind::File, 0o755, None)),
            Some(Color::LightGreen)
        );
        assert_eq!(fg(entry(FileKind::File, 0o644, None)), Some(Color::Gray));
        let directory = theme.entry(&entry(FileKind::Dir, 0o755, None));
        assert_eq!(directory, Style::new().fg(Color::White).bold());
        assert_eq!(
            Theme::icon(directory),
            Style::new().fg(Color::White).not_bold().dim()
        );
        assert_eq!(
            fg(entry(FileKind::CharDevice, 0o644, None)),
            Some(Color::LightMagenta)
        );
        assert_eq!(
            theme.host_status(HostStatus::Connected).fg,
            Some(Color::LightGreen)
        );
    }

    #[test]
    fn kinds_keep_their_colors_over_fields_where_those_show() {
        // Bold or colored in every theme, so that each one tells.
        let dir = entry(FileKind::Dir, 0o755, None);
        assert_eq!(
            Theme::mc_classic().field_entry(&dir),
            Style::new(),
            "not on cyan"
        );
        let mocha = Theme::by_name("catppuccin-mocha", ColorDepth::TrueColor).unwrap();
        for theme in [
            Theme::terminal(),
            mocha,
            Theme::by_name("noon-dark", ColorDepth::TrueColor).unwrap(),
        ] {
            assert_ne!(theme.entry(&dir), Style::new());
            assert_eq!(theme.field_entry(&dir), theme.entry(&dir));
        }
    }

    #[test]
    fn the_target_of_a_link_takes_the_style_of_its_kind() {
        let theme = Theme::mc_classic();
        let of = |kind, permissions| theme.entry(&entry(kind, permissions, None));
        assert_eq!(theme.target(None), theme.stale_link);
        assert_eq!(theme.target(Some(FileKind::Dir)), of(FileKind::Dir, 0o755));
        assert_eq!(
            theme.target(Some(FileKind::File)),
            of(FileKind::File, 0o644),
            "never as executable: the permissions of the target are not read"
        );
        assert_eq!(
            theme.target(Some(FileKind::CharDevice)),
            of(FileKind::CharDevice, 0o644)
        );
        assert_eq!(
            theme.target(Some(FileKind::Fifo)),
            of(FileKind::Fifo, 0o644)
        );
    }

    #[test]
    fn what_diff_printed_shows_apart_on_the_panels_and_the_words_that_changed_in_it() {
        for name in Theme::NAMES {
            for depth in [ColorDepth::TrueColor, ColorDepth::Indexed] {
                let theme = Theme::by_name(name, depth).unwrap();
                let (diff, on_panel) = (theme.diff, |style| theme.panel.patch(style));
                assert_ne!(
                    on_panel(diff.removed),
                    on_panel(diff.added),
                    "{name} {depth:?}"
                );
                for style in [diff.header, diff.hunk, diff.number] {
                    assert_ne!(on_panel(style), theme.panel, "{name} {depth:?}");
                }
                let lines = [
                    [diff.removed, diff.removed_word],
                    [diff.added, diff.added_word],
                ];
                for [line, word] in lines.map(|pair| pair.map(on_panel)) {
                    assert_ne!(line, word, "{name} {depth:?}");
                    if let (Some(fg), Some(bg)) = (word.fg, word.bg) {
                        assert_ne!(fg, bg, "{name} {depth:?}");
                    }
                    // Colors of their own, which read as text in 256 colors too.
                    if ["mc-classic", "terminal"].contains(name) {
                        continue;
                    }
                    for style in [line, word] {
                        let (fg, bg) = (style.fg.unwrap(), style.bg.unwrap());
                        let ratio = contrast(fg, bg);
                        assert!(ratio >= 3.0, "{name} {depth:?}: {style:?} {ratio:.2}");
                    }
                    let (r, g, b) = rgb(word.bg.unwrap()).unwrap();
                    assert!(r != g || g != b, "{name} {depth:?}: words on gray");
                    if depth == ColorDepth::Indexed {
                        assert_matches!(word.bg, Some(Color::Indexed(16..=231)), "{name}");
                    }
                }
                // Styles that ratatui would turn off in SGR sequences that the viewer does not read.
                let styles = [diff.header, diff.hunk, diff.number, diff.removed];
                let styles =
                    styles
                        .into_iter()
                        .chain([diff.added, diff.removed_word, diff.added_word]);
                for style in styles {
                    assert!(style.sub_modifier.is_empty(), "{name} {depth:?}");
                }
            }
        }
    }

    /// The contrast of WCAG 2 between two colors whose values are known.
    fn contrast(one: Color, other: Color) -> f64 {
        let luminance = |color| {
            let (r, g, b) = rgb(color).unwrap();
            let linear = |value: u8| {
                let value = f64::from(value) / 255.0;
                if value <= 0.040_45 {
                    value / 12.92
                } else {
                    ((value + 0.055) / 1.055).powf(2.4)
                }
            };
            0.2126 * linear(r) + 0.7152 * linear(g) + 0.0722 * linear(b)
        };
        let (one, other) = (luminance(one), luminance(other));
        (one.max(other) + 0.05) / (one.min(other) + 0.05)
    }
}
