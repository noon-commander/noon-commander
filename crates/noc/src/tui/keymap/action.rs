//! What keys do: actions, the contexts they are bound in, and vim's modes.

use noc_scroll::Motion;

use crate::tui::search::Kind;

/// Which of vim's modes keys are typed in. The app says which from what has the keys: a text
/// field in Insert mode takes characters as text, the panels and the lists take them as
/// commands, and a selection takes the keys that act on it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub(crate) enum Mode {
    /// Keys are commands: the panels, the lists, the buttons of dialogs, and a text field
    /// after Esc.
    Normal,
    /// Characters are text: a text field, quick search, the command line, a filter.
    Insert,
    /// Keys extend a selection, and commands act on it: rows of a panel, or text of a field.
    Visual,
}

/// Where a key is pressed. Keys are looked up in the context's [chain](Self::chain), in the
/// mode they are typed in; the first context there that knows a key sequence, as a binding or
/// as the start of one, decides.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub(crate) enum Context {
    /// Keys that do the same wherever they are pressed, in every mode: every context but the
    /// user screen falls back to it last. Keys never go to it alone.
    Global,
    /// A panel that lists a directory.
    Panel,
    /// Keys that the windows listing items to choose from share: the menus, the zoxide window,
    /// the workspaces, and the command history fall back to it. Keys never go to it alone.
    List,
    /// The location menu of `g l`; falls back to `List`, and, while its filter takes text, to
    /// `Input`.
    LocationMenu,
    /// The tab menu of a panel; falls back as the location menu does.
    TabMenu,
    /// The zoxide window, which takes keywords; falls back as the location menu does.
    Jump,
    /// The window of the saved workspaces; falls back as the location menu does.
    Workspaces,
    /// The pull-down menu of F9, whose commands have letters.
    PullDown,
    /// Keys that the text fields share, which edit the text: quick search, the field of an
    /// entry renamed in its row, the text fields of dialogs, the command line, and the filters
    /// of the windows that list items fall back to it. Keys never go to it alone.
    Input,
    /// Keys of a field that switches how it searches, while it has the focus: quick search, the
    /// filter of a list while it takes text, such a field of a dialog, and the list of
    /// completions. It goes in front of the chain of where the field is ([`Place`]). Keys never
    /// go to it alone.
    SearchInput,
    /// Quick search in the active panel; falls back to `Input`.
    QuickSearch,
    /// The name field of the entry being renamed in its panel row; falls back to `Input`. Other
    /// keys, but the global ones, do nothing.
    Rename,
    /// A dialog whose focus is on a button, a check box, or a list.
    Dialog,
    /// The help of F1; falls back to `Dialog`, whose keys scroll it and close it, and while its
    /// search takes text, to `List`, then to `Input`.
    Help,
    /// A dialog whose focus is on a text field; falls back to `Input`, then to `Dialog`.
    DialogInput,
    /// A text field for a path, which Tab completes; falls back to `DialogInput`.
    PathInput,
    /// The list of completions under a path field, or over the command line; keys it does not
    /// bind go to the field, whose edits filter it.
    Completion,
    /// The open list of a combo box, in a dialog or the Configuration dialog, which has the keys
    /// until it closes; falls back to `Global`.
    ComboBox,
    /// The viewer of F3.
    Viewer,
    /// The command line of `!` and `:`; falls back to `Input`. Other keys, but the global ones,
    /// do nothing.
    CommandLine,
    /// The list of completions over the command line: the keys of `Completion`, then those of
    /// the command line. It binds none of its own.
    CommandCompletion,
    /// The window of the command history; falls back as the location menu does.
    CommandHistory,
    /// The dialog of the search of a whole tree, its focus on a check box, the rows, or a
    /// button; falls back to `Dialog`, and, while the filter of the rows takes text, to `List`
    /// and `Input`.
    Find,
    /// A field of the dialog of the search of a whole tree; falls back as the text fields of
    /// dialogs do.
    FindInput,
    /// The window of the checksums of several files: a list with a filter and buttons; falls
    /// back to `Dialog`, and, while its filter takes text, to `List` and `Input`.
    Checksums,
    /// The key hints with the keys, after a second Ctrl+k: every key of what is under them, to
    /// filter and run; falls back as the location menu does.
    KeyHints,
    /// The terminal's own screen, with the output of commands, in place of the panels; only
    /// the keys that go back to the panels do anything.
    UserScreen,
}

/// Where keys go: the mode they are typed in, the context that has them, and the kind of the
/// field with the focus if it searches, which puts [`Context::SearchInput`] in front of the
/// context's chain (ADR 0045) and says which of its keys work there (ADR 0046).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub(crate) struct Place {
    pub(crate) mode: Mode,
    pub(crate) context: Context,
    pub(crate) search: Option<Kind>,
}

impl From<(Mode, Context)> for Place {
    /// Where no field that searches has the focus.
    fn from((mode, context): (Mode, Context)) -> Self {
        Self {
            mode,
            context,
            search: None,
        }
    }
}

impl Place {
    /// The contexts keys are looked up in, most specific first: `SearchInput` if a field that
    /// searches has the focus, then the context's chain.
    pub(crate) fn chain(self) -> impl Iterator<Item = Context> {
        let search = self.search.map(|_| Context::SearchInput);
        search
            .into_iter()
            .chain(self.context.chain(self.mode).iter().copied())
    }

    /// Whether `action` works here, for the hints: of the ways to match and the cases, only
    /// those the field that searches has, and none it has alone.
    pub(crate) fn allows(self, action: Action) -> bool {
        self.search.is_none_or(|kind| kind.allows(action))
    }
}

impl Context {
    /// This context and its fallbacks in `mode`, most specific first.
    pub(crate) fn chain(self, mode: Mode) -> &'static [Self] {
        // The lists edit their filters with the keys of `Input` only while those take text: in
        // Normal mode, `Input` has the motions of a text field.
        let filtering = mode == Mode::Insert;
        match self {
            Self::Global => &[Self::Global],
            Self::Panel => &[Self::Panel, Self::Global],
            // Text fields edit their text with the keys of `Input` before anything else does.
            Self::Input => &[Self::Input, Self::Global],
            Self::SearchInput => &[Self::SearchInput, Self::Global],
            Self::QuickSearch => &[Self::QuickSearch, Self::Input, Self::Global],
            Self::Rename => &[Self::Rename, Self::Input, Self::Global],
            // Dialogs are modal: panel keys do nothing while one is open.
            Self::Dialog => &[Self::Dialog, Self::Global],
            // The help's search takes text as the filters of the lists do.
            Self::Help if filtering => &[Self::Help, Self::List, Self::Input, Self::Global],
            Self::Help => &[Self::Help, Self::Dialog, Self::Global],
            Self::DialogInput => &[Self::DialogInput, Self::Input, Self::Dialog, Self::Global],
            Self::PathInput => &[
                Self::PathInput,
                Self::DialogInput,
                Self::Input,
                Self::Dialog,
                Self::Global,
            ],
            Self::Completion => &[
                Self::Completion,
                Self::PathInput,
                Self::DialogInput,
                Self::Input,
                Self::Dialog,
                Self::Global,
            ],
            // The list of a combo box is modal, as a menu.
            Self::ComboBox => &[Self::ComboBox, Self::Global],
            Self::Viewer => &[Self::Viewer, Self::Global],
            Self::CommandLine => &[Self::CommandLine, Self::Input, Self::Global],
            Self::CommandCompletion => &[
                Self::CommandCompletion,
                Self::Completion,
                Self::CommandLine,
                Self::Input,
                Self::Global,
            ],
            // The terminal's own screen: nothing of noc's draws there, the hints neither.
            Self::UserScreen => &[Self::UserScreen],
            // Menus are modal too.
            Self::List => &[Self::List, Self::Global],
            Self::LocationMenu if filtering => {
                &[Self::LocationMenu, Self::List, Self::Input, Self::Global]
            }
            Self::LocationMenu => &[Self::LocationMenu, Self::List, Self::Global],
            Self::TabMenu if filtering => &[Self::TabMenu, Self::List, Self::Input, Self::Global],
            Self::TabMenu => &[Self::TabMenu, Self::List, Self::Global],
            Self::Jump if filtering => &[Self::Jump, Self::List, Self::Input, Self::Global],
            Self::Jump => &[Self::Jump, Self::List, Self::Global],
            Self::Workspaces if filtering => {
                &[Self::Workspaces, Self::List, Self::Input, Self::Global]
            }
            Self::Workspaces => &[Self::Workspaces, Self::List, Self::Global],
            Self::CommandHistory if filtering => {
                &[Self::CommandHistory, Self::List, Self::Input, Self::Global]
            }
            Self::CommandHistory => &[Self::CommandHistory, Self::List, Self::Global],
            Self::Find if filtering => &[Self::Find, Self::List, Self::Input, Self::Global],
            Self::Find => &[Self::Find, Self::Dialog, Self::Global],
            Self::FindInput => &[
                Self::FindInput,
                Self::DialogInput,
                Self::Input,
                Self::Dialog,
                Self::Global,
            ],
            Self::Checksums if filtering => {
                &[Self::Checksums, Self::List, Self::Input, Self::Global]
            }
            Self::Checksums => &[Self::Checksums, Self::Dialog, Self::Global],
            Self::KeyHints if filtering => &[Self::KeyHints, Self::List, Self::Input, Self::Global],
            Self::KeyHints => &[Self::KeyHints, Self::List, Self::Global],
            Self::PullDown => &[Self::PullDown, Self::Global],
        }
    }

    /// Whether, in Normal mode, Alt and a character that nothing binds stand for Esc and the
    /// character, which is how an Esc typed quickly before a key arrives. In Insert and Visual
    /// mode they do in every context, as in vim in a terminal, but on a password and where Alt
    /// and a letter are hotkeys.
    pub(crate) fn alt_stands_for_esc(self) -> bool {
        matches!(self, Self::Panel)
    }

    /// Whether Alt and a letter act on what has that letter, as in mc and Far: in the pull-down
    /// menu, whose plain letters move as `h`, `j`, `k`, and `l` do, in the help, whose sections
    /// have letters, in the dialogs, whose fields take them as text, and in the list of a combo
    /// box, whose choices have letters. There Alt and a key never stand for Esc and the key.
    pub(crate) fn alt_letters_are_hotkeys(self) -> bool {
        matches!(
            self,
            Self::PullDown
                | Self::Help
                | Self::Dialog
                | Self::DialogInput
                | Self::PathInput
                | Self::Completion
                | Self::ComboBox
                | Self::Find
                | Self::FindInput
                | Self::Checksums
        )
    }
}

/// A group of the keys of a context, which the help and the list of the key hints show under
/// its name. A context with groups lists every key in one; the preset gives them their order.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub(crate) enum Group {
    /// The rows of a panel or the lines of the viewer: by rows and pages, into directories.
    Navigation,
    /// Switching and swapping the panels, and Ctrl+x.
    Panels,
    Tabs,
    Workspaces,
    /// The settings, the names that start with a dot, and the sort order.
    Options,
    /// Marks and Visual mode.
    Marks,
    /// Names that do not fit their column.
    Names,
    /// Quick search and the search of a whole tree.
    Search,
    CommandLine,
    /// Where the panel goes: zoxide's directories, a path typed, and the location menu.
    GoTo,
    /// The commands of files.
    Files,
    /// Lines that do not fit the viewer.
    Lines,
    /// The motions of a text field.
    Motions,
    /// Changing the mode of a text field.
    Modes,
    /// The commands that change the text of a field.
    Changes,
    /// The help, the pull-down menu, and quitting.
    Other,
}

/// Something a key does. The context gives the meaning: `Up` moves the cursor in a panel and
/// the focus in a dialog.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub(crate) enum Action {
    /// One row up, or the focus to the previous item.
    Up,
    /// One row down, or the focus to the next item.
    Down,
    /// The text cursor one character left, or the focus to the previous button.
    Left,
    /// The text cursor one character right, or the focus to the next button.
    Right,
    /// The text cursor one character right, and from the end of a line to the next one: vim's
    /// Space.
    CharForward,
    /// The text cursor one character left, and from the start of a line to the end of the one
    /// before: vim's Backspace.
    CharBackward,
    /// One page up; in the viewer and the help, a window less two rows, as vim's Ctrl+b.
    PageUp,
    /// One page down; in the viewer and the help, a window less two rows, as vim's Ctrl+f.
    PageDown,
    /// A whole window up in the help, as less's `b`.
    WindowUp,
    /// A whole window down in the help, as less's Space and `f`.
    WindowDown,
    /// Half a page up.
    HalfPageUp,
    /// Half a page down.
    HalfPageDown,
    /// The first row; with a count, that row.
    Home,
    /// The last row; with a count, that row.
    End,
    /// Opens the directory under the cursor.
    Enter,
    /// Marks the entry under the cursor, or unmarks it, and moves down; in Visual mode, marks
    /// the rows selected.
    Mark,
    /// Marks the entry under the cursor, or unmarks it, and moves up.
    MarkUp,
    /// Marks the files that are not marked and unmarks those that are; directories stay as
    /// they are.
    InvertMarks,
    /// Views the file under the cursor; opens a directory.
    View,
    /// Wraps long lines in the viewer, or cuts them.
    ToggleWrap,
    /// Shows the raw output of `f c` or returns to the previous formatted view.
    ToggleRaw,
    /// Shows what `f c` compared side by side in the viewer, or one below the other.
    ToggleSplit,
    /// Views the next file in the viewer: of the panel it was viewed from, of the files the
    /// search of a tree found, or of the directory of the file; with a count, that many on.
    NextFile,
    /// Views the file before, likewise.
    PrevFile,
    /// Follows the end of the file in the viewer as it grows, as `tail -f`; again: stops.
    Follow,
    /// The names of a panel, or the lines of the viewer that are cut, a column left, as vim's
    /// `zh`; with a count, that many.
    ScrollLeft,
    /// A column right, as vim's `zl`; with a count, that many.
    ScrollRight,
    /// Half their width left, as vim's `zH`.
    ScrollHalfLeft,
    /// Half their width right, as vim's `zL`.
    ScrollHalfRight,
    /// Back to their start, as vim's `zs` with the cursor at the start of the line.
    ScrollStart,
    /// The end of the name under the cursor, or of the longest line on screen, at the right
    /// edge, as vim's `ze`.
    ScrollEnd,
    /// Shows the whole name under the cursor of the panels, and the whole row under the cursor
    /// of the lists, until it is asked again.
    ShowFull,
    /// Says where the panel is on the line of the mode, as vim's Ctrl+g: its directory, the row
    /// under the cursor of the rows, and how far down; with a count, the whole path.
    PanelInfo,
    /// Edits the file under the cursor in the editor of `$VISUAL` or `$EDITOR`.
    Edit,
    /// Opens the marked entries, or the one under the cursor, with the programs the desktop has
    /// for them (`open`, `xdg-open`), as vim's `gx`; local ones only.
    SystemOpen,
    /// Asks where to, and copies the marked entries or the one under the cursor.
    Copy,
    /// Asks where to, and copies the entry under the cursor, not the marked ones; the field
    /// holds its name, so that the copy goes beside it, as mc's Shift+F5.
    Duplicate,
    /// Asks where to, and moves or renames the marked entries or the one under the cursor.
    Move,
    /// Renames the entry under the cursor in its row.
    Rename,
    /// Asks for a name and makes a directory.
    Mkdir,
    /// Deletes the marked entries or the one under the cursor; in a window that lists items,
    /// the item under the cursor. Text fields delete a character with `DeleteChar`, so that a
    /// window whose filter falls back to them tells the two apart.
    Delete,
    /// Asks where to, and makes symlinks to the marked entries or the one under the cursor,
    /// holding their absolute paths.
    Symlink,
    /// The same, holding their paths from where the links are.
    RelativeSymlink,
    /// Asks where to, and makes hard links to the marked entries or the one under the cursor.
    HardLink,
    /// Asks what the symlink under the cursor is to hold, as mc's Ctrl+x Ctrl+s.
    EditSymlink,
    /// Edits permissions and ownership for the marked local entries or the one under the cursor.
    Attributes,
    /// Asks for an algorithm, and computes the checksums of the marked files or the one under
    /// the cursor, with the files in marked directories.
    Checksum,
    /// Shows in the viewer what differs between what is under the cursors of both panels, two
    /// files or two directories, as diff tells it; on `..`, the directory shown.
    Diff,
    /// Lists the running jobs in the panels or shows the current comparison in the viewer.
    Jobs,
    /// Asks for a pattern and marks the entries whose names match it.
    Select,
    /// Asks for a pattern and unmarks the entries whose names match it.
    Unselect,
    /// Opens the parent directory; nothing in a `/`.
    Parent,
    /// Makes the other panel active.
    SwitchPanel,
    /// Makes the panel drawn on the left active, wherever the panels were swapped.
    FocusLeft,
    /// Makes the panel drawn on the right active.
    FocusRight,
    /// Swaps the two panels.
    SwapPanels,
    /// Opens the directory under the cursor in the other panel.
    OtherPanelOpen,
    /// Shows this panel's directory in the other panel.
    OtherPanelSync,
    /// Runs the next command in the other panel, which has the keys until it ends, as vim's
    /// Ctrl+o in Insert mode runs one of Normal mode; it comes with the command, as a register
    /// does.
    OtherPanel,
    /// Opens the location menu of the panel: volumes and hosts.
    LocationMenu,
    /// Opens the zoxide window, to jump to a directory zoxide ranks.
    Jump,
    /// Asks for a path, as `cd` in a shell takes it, and opens it in the panel.
    GoToDir,
    /// Opens the directory of where the symlink under the cursor leads, with the cursor on it.
    FollowSymlink,
    /// Opens the pull-down menu, at the menu of the active panel.
    PullDown,
    /// Opens the pull-down menu on the command of it that ran last.
    PullDownLast,
    /// Opens a new tab in the panel, on the same location.
    NewTab,
    /// Closes the panel's tab; the last one stays.
    CloseTab,
    /// Shows the panel's next tab, round; with a count, the tab of that number.
    NextTab,
    /// Shows the panel's previous tab, round.
    PrevTab,
    /// Shows the panel's tab of the digit of its key, as `g t` after that count.
    GoToTab,
    /// Shows the panel's last tab, as vim's `:tablast`.
    LastTab,
    /// Lists the panel's tabs to choose one.
    TabList,
    /// Asks for a name and saves the tabs of both panels as a workspace.
    SaveWorkspace,
    /// Asks first, then saves the tabs of both panels in place of the workspace under the
    /// cursor.
    ReplaceWorkspace,
    /// Opens the window of the saved workspaces.
    Workspaces,
    /// Reads the directory, or the volumes and hosts, again.
    Reload,
    /// Opens the Configuration dialog, as Tools → Configuration… does.
    Configuration,
    /// Shows or hides files whose names start with a dot, in both panels.
    ToggleHidden,
    /// Sorts by name; once more: reverses the order. Likewise for the other sort actions.
    SortByName,
    /// Sorts by extension, then name.
    SortByExtension,
    /// Sorts by modification time.
    SortByTime,
    /// Sorts by size.
    SortBySize,
    /// Starts quick search, or jumps to the next match; with nothing typed yet, searches for
    /// what the last search found. In a window that lists items, types in its filter.
    QuickSearch,
    /// Starts quick search up the rows, as vim's `?`; `n` then goes up too, and `N` down.
    QuickSearchBack,
    /// Moves to the next name that matches quick search: what is typed while it runs, or else
    /// what the last search found.
    NextMatch,
    /// Moves to the previous name that matches quick search, likewise.
    PrevMatch,
    /// Searches the files under the panel's directory for text, in a window.
    FindFile,
    /// Finds the files and directories under the panel's directory by name, in the same window,
    /// in its Files and dirs mode.
    FindNames,
    /// In a field that searches, matches what is typed the next way it has, round: as it is,
    /// as fzf does, as a regular expression, or as a shell pattern.
    SearchMode,
    /// In a field that searches, matches what is typed as it is, if it can.
    SearchPlain,
    /// Likewise, as fzf does.
    SearchFzf,
    /// Likewise, as a regular expression.
    SearchRegex,
    /// Likewise, as a shell pattern.
    SearchGlob,
    /// In a field that searches, switches whether case counts to the next, round: smart case,
    /// case ignored, case.
    CaseMode,
    /// Likewise, to smart case: case counts once what is typed has a capital letter.
    CaseSmart,
    /// Likewise, to case ignored.
    CaseIgnore,
    /// Likewise, to case.
    CaseMatch,
    /// Goes back to where the panel was before its last jump, as vim's Ctrl+o.
    JumpBack,
    /// Goes forward again to where a jump back came from, as vim's Ctrl+i.
    JumpForward,
    /// Opens the command line for a shell command.
    Shell,
    /// Opens the command line for a command of Noon Commander, of which `!` runs a shell
    /// command.
    Command,
    /// Starts a new line in the command.
    NewLine,
    /// The command before in the history of the panel's host.
    OlderCommand,
    /// The command after in the history of the panel's host.
    NewerCommand,
    /// Opens the window of the command history.
    CommandHistory,
    /// Shows the terminal's own screen, with the output of commands, in place of the panels and
    /// whatever is in front of them, which stays as it was.
    UserScreen,
    /// Closes the connection to the host under the cursor, or stops connecting to it.
    Disconnect,
    /// Edits the settings of the host under the cursor.
    EditHost,
    /// Leaves Insert or Visual mode for Normal mode; in a window that lists items, leaves its
    /// filter.
    NormalMode,
    /// Insert mode, before the cursor: vim's `i`.
    InsertMode,
    /// Insert mode, after the cursor: vim's `a`.
    Append,
    /// Insert mode, before the first character that is not blank: vim's `I`.
    InsertAtStart,
    /// Insert mode, at the end of the line: vim's `A`.
    AppendAtEnd,
    /// Visual mode, which selects from the cursor to where it goes; again: Normal mode.
    VisualMode,
    /// Visual mode by lines, as vim's `V`: in the panels, where rows are lines either way, the
    /// mode line says so; `v` in it and `V` in `v`'s switch the kind, as in vim.
    VisualLineMode,
    /// Puts the cursor at the other end of the selection.
    OtherEnd,
    /// Selects again the rows selected last.
    Reselect,
    /// Runs one command of Normal mode, then goes back to Insert mode: vim's Ctrl+o.
    NormalOnce,
    /// The text cursor to the start of the line.
    TextStart,
    /// The text cursor to the first character of the line that is not blank.
    FirstNonBlank,
    /// The text cursor to the end of the line.
    TextEnd,
    /// The text cursor to the first character that is not blank of the line above, or of the
    /// line a count goes up to: vim's `-`. An operator takes the lines whole.
    PrevLine,
    /// The same, of the line below, or the line a count goes down to: vim's `+`.
    NextLine,
    /// The same, of the line of the cursor, or of the line a count less one goes down to: vim's
    /// `_`, with which `d _` deletes the line as `d d`.
    ThisLine,
    /// The text cursor to the start of the next word: vim's `w`.
    WordForward,
    /// The text cursor to the start of the word before it: vim's `b`.
    WordBackward,
    /// The text cursor to the end of the word: vim's `e`.
    WordEnd,
    /// As `WordForward`, with words only apart where blanks are: vim's `W`.
    BigWordForward,
    /// As `WordBackward`, likewise: vim's `B`.
    BigWordBackward,
    /// As `WordEnd`, likewise: vim's `E`.
    BigWordEnd,
    /// The text cursor to the next character typed after it in the line: vim's `f`.
    FindChar,
    /// The text cursor back to the character typed after it: vim's `F`.
    FindCharBack,
    /// The text cursor to right before the character typed after it: vim's `t`.
    TillChar,
    /// The text cursor back to right after the character typed after it: vim's `T`.
    TillCharBack,
    /// Finds the character of the last `f`, `t`, `F`, or `T` again: vim's `;`.
    RepeatFind,
    /// The same, the other way: vim's `,`.
    RepeatFindBack,
    /// Deletes the character before the text cursor.
    Backspace,
    /// Deletes the character at the text cursor.
    DeleteChar,
    /// Deletes from the start of the line to the cursor.
    DeleteToStart,
    /// Deletes from the cursor to the end of the line.
    DeleteToEnd,
    /// Deletes the word before the text cursor, as vim's Ctrl+w.
    DeleteWord,
    /// Deletes what the motion after it moves over, or the line for `d d`: vim's `d`. In
    /// Visual mode, deletes what is selected.
    DeleteOperator,
    /// Deletes as `DeleteOperator` does, then Insert mode: vim's `c`.
    ChangeOperator,
    /// Copies what the motion after it moves over to a register: vim's `y`.
    YankOperator,
    /// Deletes the character at the cursor, then Insert mode: vim's `s`.
    Substitute,
    /// Deletes the text of the line, then Insert mode: vim's `S`.
    SubstituteLine,
    /// Deletes to the end of the line, then Insert mode: vim's `C`.
    ChangeToEnd,
    /// Replaces the character at the cursor with the one typed after it: vim's `r`.
    ReplaceChar,
    /// Switches the case of the character at the cursor, and moves on: vim's `~`.
    ToggleCase,
    /// Puts the text of a register after the cursor: vim's `p`.
    PutAfter,
    /// Puts the text of a register before the cursor: vim's `P`.
    PutBefore,
    /// Undoes the last change of the text.
    Undo,
    /// Does again what Undo undid.
    Redo,
    /// Names the register for the next command with the character typed after it: vim's `"`.
    Register,
    /// Puts the text of the register named by the character typed after it at the cursor: vim's
    /// Ctrl+r in Insert mode.
    PasteRegister,
    /// Types the key after it as it is: vim's Ctrl+v.
    InsertLiteral,
    /// Completes the word before the cursor, in a path field or on the command line: one match
    /// goes in, or the start that several share, which a list shows. In the list, the next
    /// match, or the only one, which it keeps.
    Complete,
    /// Lists the matches of the word before the cursor, putting none in: vim's Ctrl+d on its
    /// command line.
    ListCompletions,
    /// Keeps the match in the field, or the first where none is chosen, and closes the list of
    /// completions: vim's Ctrl+y.
    AcceptCompletion,
    /// Closes the list of completions and puts back what was typed: vim's Ctrl+e.
    CancelCompletion,
    /// Completes again in the directory above the one listed: vim's Left in its pop-up menu of
    /// the command line.
    CompleteParent,
    /// Completes in the directory chosen: vim's Right in its pop-up menu of the command line.
    CompleteInto,
    /// Accepts the dialog, or activates the focused button; in the list of completions, keeps
    /// what is in the field and closes the list.
    Confirm,
    /// Switches the focused check box, opens the list of the focused combo box, or presses the
    /// focused button.
    Toggle,
    /// Closes the dialog, ends quick search, or stops a pending listing or connection.
    Cancel,
    /// Ends quick search and puts the cursor back where the search started, as Esc does while
    /// vim's search is typed.
    Abort,
    /// Moves the focus to the next field or button.
    NextField,
    /// Moves the focus to the previous field or button.
    PrevField,
    /// Shows the key bindings.
    Help,
    /// Shows the keys that can be typed now and what they do, as which-key does: the next key
    /// typed runs as it would have, or shows the keys that can follow it. Again while they
    /// show, it gives them the keys, as a list to filter and run from.
    KeyHints,
    /// Adds Alt to the next key press (ADR 0193).
    Alt,
    /// Quits Noon Commander.
    Quit,
    /// Redraws the whole screen.
    Redraw,
    /// Views the log of this run from its end, in front of whatever is open, dialogs too, which
    /// stays as it was.
    ViewLog,
}

impl Action {
    /// Whether the action takes the character typed after it, as `f` and `r` do.
    pub(crate) fn takes_char(self) -> bool {
        matches!(
            self,
            Self::FindChar
                | Self::FindCharBack
                | Self::TillChar
                | Self::TillCharBack
                | Self::ReplaceChar
                | Self::Register
                | Self::PasteRegister
                | Self::InsertLiteral
        )
    }

    /// Whether the action opens, closes, or shows a tab of a panel.
    pub(crate) fn of_tabs(self) -> bool {
        matches!(
            self,
            Self::NewTab
                | Self::CloseTab
                | Self::NextTab
                | Self::PrevTab
                | Self::GoToTab
                | Self::LastTab
        )
    }

    /// Whether the action switches something on or off, which then shows where it is offered:
    /// the check in the pull-down menu, and on the F-key bar a label for each way.
    pub(crate) fn switches(self) -> bool {
        matches!(
            self,
            Self::ToggleHidden
                | Self::ShowFull
                | Self::ToggleWrap
                | Self::ToggleRaw
                | Self::ToggleSplit
                | Self::Follow
        )
    }

    /// How the action moves a page of text, the help's and the viewer's, if it does.
    pub(crate) fn motion(self) -> Option<Motion> {
        Some(match self {
            Self::Up => Motion::Up,
            Self::Down => Motion::Down,
            Self::PageUp => Motion::PageUp,
            Self::PageDown => Motion::PageDown,
            Self::WindowUp => Motion::WindowUp,
            Self::WindowDown => Motion::WindowDown,
            Self::HalfPageUp => Motion::HalfPageUp,
            Self::HalfPageDown => Motion::HalfPageDown,
            Self::Home => Motion::Home,
            Self::End => Motion::End,
            _ => return None,
        })
    }
}

#[cfg(test)]
impl Mode {
    /// Every mode.
    pub(crate) const ALL: &'static [Self] = &[Self::Normal, Self::Insert, Self::Visual];
}

#[cfg(test)]
impl Action {
    /// Every action, in declaration order.
    pub(crate) const ALL: &'static [Self] = &[
        Self::Up,
        Self::Down,
        Self::Left,
        Self::Right,
        Self::CharForward,
        Self::CharBackward,
        Self::PageUp,
        Self::PageDown,
        Self::WindowUp,
        Self::WindowDown,
        Self::HalfPageUp,
        Self::HalfPageDown,
        Self::Home,
        Self::End,
        Self::Enter,
        Self::Mark,
        Self::MarkUp,
        Self::InvertMarks,
        Self::View,
        Self::ToggleWrap,
        Self::ToggleRaw,
        Self::ToggleSplit,
        Self::NextFile,
        Self::PrevFile,
        Self::Follow,
        Self::ScrollLeft,
        Self::ScrollRight,
        Self::ScrollHalfLeft,
        Self::ScrollHalfRight,
        Self::ScrollStart,
        Self::ScrollEnd,
        Self::ShowFull,
        Self::PanelInfo,
        Self::Edit,
        Self::SystemOpen,
        Self::Copy,
        Self::Duplicate,
        Self::Move,
        Self::Rename,
        Self::Mkdir,
        Self::Delete,
        Self::Symlink,
        Self::RelativeSymlink,
        Self::HardLink,
        Self::EditSymlink,
        Self::Attributes,
        Self::Checksum,
        Self::Diff,
        Self::Jobs,
        Self::Select,
        Self::Unselect,
        Self::Parent,
        Self::SwitchPanel,
        Self::FocusLeft,
        Self::FocusRight,
        Self::SwapPanels,
        Self::OtherPanelOpen,
        Self::OtherPanelSync,
        Self::OtherPanel,
        Self::LocationMenu,
        Self::Jump,
        Self::GoToDir,
        Self::FollowSymlink,
        Self::PullDown,
        Self::PullDownLast,
        Self::NewTab,
        Self::CloseTab,
        Self::NextTab,
        Self::PrevTab,
        Self::GoToTab,
        Self::LastTab,
        Self::TabList,
        Self::SaveWorkspace,
        Self::ReplaceWorkspace,
        Self::Workspaces,
        Self::Reload,
        Self::Configuration,
        Self::ToggleHidden,
        Self::SortByName,
        Self::SortByExtension,
        Self::SortByTime,
        Self::SortBySize,
        Self::QuickSearch,
        Self::QuickSearchBack,
        Self::NextMatch,
        Self::PrevMatch,
        Self::FindFile,
        Self::FindNames,
        Self::SearchMode,
        Self::SearchPlain,
        Self::SearchFzf,
        Self::SearchRegex,
        Self::SearchGlob,
        Self::CaseMode,
        Self::CaseSmart,
        Self::CaseIgnore,
        Self::CaseMatch,
        Self::JumpBack,
        Self::JumpForward,
        Self::Shell,
        Self::Command,
        Self::NewLine,
        Self::OlderCommand,
        Self::NewerCommand,
        Self::CommandHistory,
        Self::UserScreen,
        Self::Disconnect,
        Self::EditHost,
        Self::NormalMode,
        Self::InsertMode,
        Self::Append,
        Self::InsertAtStart,
        Self::AppendAtEnd,
        Self::VisualMode,
        Self::VisualLineMode,
        Self::OtherEnd,
        Self::Reselect,
        Self::NormalOnce,
        Self::TextStart,
        Self::FirstNonBlank,
        Self::TextEnd,
        Self::PrevLine,
        Self::NextLine,
        Self::ThisLine,
        Self::WordForward,
        Self::WordBackward,
        Self::WordEnd,
        Self::BigWordForward,
        Self::BigWordBackward,
        Self::BigWordEnd,
        Self::FindChar,
        Self::FindCharBack,
        Self::TillChar,
        Self::TillCharBack,
        Self::RepeatFind,
        Self::RepeatFindBack,
        Self::Backspace,
        Self::DeleteChar,
        Self::DeleteToStart,
        Self::DeleteToEnd,
        Self::DeleteWord,
        Self::DeleteOperator,
        Self::ChangeOperator,
        Self::YankOperator,
        Self::Substitute,
        Self::SubstituteLine,
        Self::ChangeToEnd,
        Self::ReplaceChar,
        Self::ToggleCase,
        Self::PutAfter,
        Self::PutBefore,
        Self::Undo,
        Self::Redo,
        Self::Register,
        Self::PasteRegister,
        Self::InsertLiteral,
        Self::Complete,
        Self::ListCompletions,
        Self::AcceptCompletion,
        Self::CancelCompletion,
        Self::CompleteParent,
        Self::CompleteInto,
        Self::Confirm,
        Self::Toggle,
        Self::Cancel,
        Self::Abort,
        Self::NextField,
        Self::PrevField,
        Self::Help,
        Self::KeyHints,
        Self::Alt,
        Self::Quit,
        Self::Redraw,
        Self::ViewLog,
    ];
}

#[cfg(test)]
impl Context {
    /// Every context, in declaration order.
    pub(crate) const ALL: &'static [Self] = &[
        Self::Global,
        Self::Panel,
        Self::List,
        Self::LocationMenu,
        Self::TabMenu,
        Self::Jump,
        Self::Workspaces,
        Self::PullDown,
        Self::Input,
        Self::QuickSearch,
        Self::Rename,
        Self::Dialog,
        Self::Help,
        Self::DialogInput,
        Self::PathInput,
        Self::Completion,
        Self::ComboBox,
        Self::Viewer,
        Self::CommandLine,
        Self::CommandCompletion,
        Self::CommandHistory,
        Self::Find,
        Self::FindInput,
        Self::Checksums,
        Self::KeyHints,
        Self::UserScreen,
    ];
}
