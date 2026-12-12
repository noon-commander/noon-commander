//! External programs that Noon Commander works with, other than ssh.
//!
//! This crate owns every command line of a helper program: zoxide, which ranks the directories
//! the user works in, ripgrep, which searches the contents of files, fd, which finds files and
//! directories by name, diff, which compares them, and delta, which shows what it prints, the
//! editor of F4, the
//! desktop's opener of `g x`, and the shell of the command line. ssh has rules of its own and
//! lives in `noc-ssh`. Programs run without a shell, with their arguments after `--` where they
//! take paths, and background ones end when their future is dropped; the shell of the command
//! line, `shell.run`, is the one exception to the first rule (ADR 0019, ADR 0054), and the
//! opener, which starts programs that outlive it, to the last (ADR 0026). The shell and the
//! editor, which get the terminal, run as jobs ([`job`]), as a shell runs them.

pub mod diff;
pub mod editor;
mod error;
pub mod fd;
pub mod globs;
pub mod job;
pub mod opener;
mod process;
pub mod ripgrep;
pub mod shell;
pub mod walk;
pub mod zoxide;

pub use error::ToolError;
pub use process::{locate, resolve};
