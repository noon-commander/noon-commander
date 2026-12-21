//! The file viewer of Noon Commander, F3: a file read in parts through any
//! [`Vfs`](noc_vfs::Vfs), shown as text that scrolls, with long lines wrapped or cut, and
//! followed as it grows.
//!
//! Unlike the other library crates, this one is a piece of the UI and has text of its own, in
//! `i18n/`. It knows nothing of the app's keymap, theme, or tasks: the app maps its keys to
//! [`Command`]s, gives [`Styles`] from its theme, reads the parts [`Viewer::want`] asks for
//! with [`read_part`] where it runs its tasks, and closes the viewer itself. For text held in
//! memory, [`part_of`] uses the file limits. [`part_of_lines`] keeps each line whole, as does
//! [`part_of_painted`] for text in terminal colors. [`Rows`] supplies two linked columns.

mod i18n;
mod kept;
mod paint;
mod paired;
mod parts;
mod read;
mod text;
mod view;

pub use i18n::{end_mark, select_language};
pub use paired::{Cell, Row, Rows};
pub use read::{Part, Progress, Stamp, Want, part_of, part_of_lines, part_of_painted, read_part};
pub use view::{Checked, Command, Sizes, Styles, Taken, Viewer};
