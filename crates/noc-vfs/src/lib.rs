//! Virtual file system for Noon Commander: the `Vfs` trait and its backends
//! (local file system, SFTP), and the mounted volumes, which the location menu lists.

mod entry;
mod error;
mod files;
mod local;
mod location;
mod remote_path;
mod sftp;
mod traffic;
mod vfs;
mod volumes;

#[cfg(test)]
mod fixture;

pub use entry::{DirEntry, FileKind, Metadata};
pub use error::{Code, VfsError};
pub use files::{FileReader, FileWriter};
pub use local::{
    AttributeChange, LocalDir, LocalDirReader, LocalFs, LocalReader, LocalTempFile, LocalWriter,
    ModeChange, Ownership,
};
pub use location::Location;
pub use remote_path::RemotePath;
pub use sftp::{SftpFs, SftpReader, SftpWriter};
pub use vfs::{Vfs, VfsPath};
pub use volumes::{Late, LateAnswer, Space, Volume, VolumeKind, Volumes, volumes, volumes_within};
