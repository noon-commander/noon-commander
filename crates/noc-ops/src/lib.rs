//! File operation engine for Noon Commander: jobs report their progress, ask what to do when
//! something fails, and stop when cancelled.
//!
//! Copying, moving, renaming, deleting, making links, writing a file, and checksums work on any
//! [`Vfs`](noc_vfs::Vfs) backend. Changing permissions and ownership is local only.

mod checksum;
mod chmod;
mod copy;
mod delete;
mod free_name;
mod job;
mod link;
mod open_dirs;
mod rename;
mod spelling;
mod temporary;
#[cfg(test)]
mod testing;
mod write;

pub use checksum::{Algorithm, Checksum, Files, Hasher, Sum, checksum};
pub use chmod::{ChmodTarget, RecursiveChmod, chmod, chmod_recursive};
pub use copy::{CopyOptions, Endpoint, copy, copy_edited, copy_private, copy_within, move_within};
pub use delete::delete;
pub use free_name::free_name;
pub use job::{
    Choice, Conflict, Decision, Event, Later, Outcome, Progress, Reporter, Resolution, Rest, Step,
    Tally, in_time,
};
pub use link::{LinkKind, link, retarget};
pub use noc_vfs::{ModeChange, Ownership};
pub use rename::{Original, RenameError, rename};
pub use temporary::Unfinished;
pub use write::write;
