//! `noc debug ls`.

use std::os::unix::ffi::OsStrExt as _;
use std::process::ExitCode;
use std::time::Duration;

use color_eyre::eyre::{Result, WrapErr as _};
use noc_ssh::askpass::AskpassServer;
use noc_ssh::version::check_version;
use noc_ssh::{Session, SftpChannel, SshError, Target, cleanup_stale};
use noc_vfs::{DirEntry, FileKind, LocalFs, Location, RemotePath, SftpFs, Vfs};
use tokio_util::sync::CancellationToken;

use crate::context::Context;
use crate::format;
use crate::tui::read_volumes;

/// Exit code after Ctrl+c, as shells report a process killed by SIGINT.
const INTERRUPTED: u8 = 130;
const SHUTDOWN_TIMEOUT: Duration = Duration::from_secs(5);

pub(super) async fn run(context: &Context, location: Option<&str>) -> Result<ExitCode> {
    let Some(location) = location else {
        // Each line is a location to list: the mount point of a volume, or `host:`.
        for volume in read_volumes(&context.config().volumes.hide).await {
            println!(
                "{}",
                noc_text::sanitize(volume.mount_point.as_os_str().as_bytes())
            );
        }
        for alias in super::host_aliases(context).await? {
            println!("{}:", noc_text::sanitize(alias.as_bytes()));
        }
        return Ok(ExitCode::SUCCESS);
    };
    match Location::parse(location) {
        Location::Local(path) => {
            let entries = LocalFs
                .list_dir(&path)
                .await
                .wrap_err_with(|| format!("cannot list {}", path.display()))?;
            print_entries(entries);
            Ok(ExitCode::SUCCESS)
        }
        Location::Remote { host, path } => remote(context, &host, path).await,
    }
}

async fn remote(context: &Context, host: &str, path: RemotePath) -> Result<ExitCode> {
    let version = check_version(&context.settings()).await?;
    tracing::info!(%version, "using OpenSSH");
    let runtime_dir = &context.paths.runtime_dir;
    context.paths.ensure_runtime_dir()?;
    cleanup_stale(runtime_dir, &context.settings()).await;
    let program = std::env::current_exe().wrap_err("cannot locate the noc executable")?;
    let (askpass, events) =
        AskpassServer::bind(runtime_dir, program).wrap_err("cannot start the askpass bridge")?;
    let prompts = tokio::spawn(crate::prompt::answer_on_tty(events));

    let cancel = CancellationToken::new();
    let work = list_remote(context, host, path, &askpass, &cancel);
    tokio::pin!(work);
    let result = tokio::select! {
        result = &mut work => result.map(Some),
        _ = tokio::signal::ctrl_c() => {
            cancel.cancel();
            // Give ssh the chance to shut down cleanly.
            let _ = tokio::time::timeout(SHUTDOWN_TIMEOUT, work).await;
            Ok(None)
        }
    };
    prompts.abort();
    match result {
        Ok(Some((path, entries))) => {
            tracing::debug!(path = %path, count = entries.len(), "listed");
            print_entries(entries);
            Ok(ExitCode::SUCCESS)
        }
        Ok(None) => {
            eprintln!("interrupted");
            Ok(ExitCode::from(INTERRUPTED))
        }
        Err(error) => Err(error),
    }
}

async fn list_remote(
    context: &Context,
    host: &str,
    path: RemotePath,
    askpass: &AskpassServer,
    cancel: &CancellationToken,
) -> Result<(RemotePath, Vec<DirEntry>)> {
    let session = Session::connect(
        &context.settings(),
        &Target::new(host),
        &context.paths.runtime_dir,
        Some(askpass.env(host)),
        cancel,
    )
    .await
    .wrap_err_with(|| format!("cannot connect to {host}"))?;
    let listing = async {
        let SftpChannel {
            stdin,
            stdout,
            process,
        } = session.open_sftp()?;
        let result = async {
            let fs = SftpFs::from_pipes(stdin, stdout)
                .await
                .wrap_err("cannot start the SFTP session")?;
            match read_directory(&fs, host, path).await {
                Ok(entries) => {
                    fs.close().await?;
                    Ok(entries)
                }
                Err(error) => {
                    let _ = tokio::time::timeout(SHUTDOWN_TIMEOUT, fs.close()).await;
                    Err(error)
                }
            }
        }
        .await;
        process.finish().await;
        result
    };
    let result = tokio::select! {
        result = listing => result,
        () = cancel.cancelled() => Err(SshError::Cancelled.into()),
    };
    session.close().await;
    result
}

async fn read_directory(
    fs: &SftpFs,
    host: &str,
    path: RemotePath,
) -> Result<(RemotePath, Vec<DirEntry>)> {
    let path = if path.as_bytes().is_empty() {
        fs.home().await?
    } else {
        path
    };
    let entries = fs
        .list_dir(&path)
        .await
        .wrap_err_with(|| format!("cannot list {host}:{path}"))?;
    Ok((path, entries))
}

fn print_entries(mut entries: Vec<DirEntry>) {
    entries.sort_by(|a, b| {
        b.is_dir_like()
            .cmp(&a.is_dir_like())
            .then_with(|| a.name.cmp(&b.name))
    });
    let sizes: Vec<String> = entries
        .iter()
        .map(|entry| match (entry.metadata.kind, entry.metadata.size) {
            (FileKind::File, Some(size)) => format::size(size),
            _ => "-".to_owned(),
        })
        .collect();
    let width = sizes.iter().map(String::len).max().unwrap_or(0);
    for (entry, size) in entries.iter().zip(&sizes) {
        println!(
            "{}  {size:>width$}  {}  {}{}",
            format::mode(entry.metadata.kind, entry.metadata.permissions),
            format::time(entry.metadata.modified),
            noc_text::sanitize(&entry.name),
            suffix(entry),
        );
    }
}

/// `ls -F`-style marker.
fn suffix(entry: &DirEntry) -> &'static str {
    match entry.metadata.kind {
        FileKind::Dir => "/",
        FileKind::Symlink => "@",
        FileKind::Fifo => "|",
        FileKind::Socket => "=",
        FileKind::File
            if entry
                .metadata
                .permissions
                .is_some_and(|bits| bits & 0o111 != 0) =>
        {
            "*"
        }
        FileKind::File | FileKind::BlockDevice | FileKind::CharDevice | FileKind::Unknown => "",
    }
}
