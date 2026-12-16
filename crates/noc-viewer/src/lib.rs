//! The file viewer of Noon Commander, F3: a file read in parts through any
//! [`Vfs`](noc_vfs::Vfs), shown as text that scrolls, with long lines wrapped or cut, and
//! followed as it grows.
//!
//! Unlike the other library crates, this one is a piece of the UI and has text of its own, in
//! `i18n/`. It knows nothing of the app's keymap, theme, or tasks: the app maps its keys to
//! [`Command`]s, gives [`Styles`] from its theme, reads the parts [`Viewer::want`] asks for
//! with [`read_part`] where it runs its tasks, or cuts them from text it holds with [`part_of`],
//! or [`part_of_painted`] for the output of a program in the colors it asks a terminal for, and
//! closes the viewer itself. [`Rows`] supplies two columns of styled text that scroll together.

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
pub use read::{Part, Progress, Stamp, Want, part_of, part_of_painted, read_part};
pub use view::{Checked, Command, Sizes, Styles, Taken, Viewer};
