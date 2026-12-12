//! `noc debug`: what bug reports need, and the ssh layer without the TUI.

mod hosts;
mod ls;
mod version;

use std::path::Path;
use std::process::ExitCode;

use color_eyre::eyre::Result;
use noc_config::Paths;
use noc_ssh::discovery::Discovery;
use noc_tools::diff::{self, Diff};
use noc_tools::editor::Editor;
use noc_tools::fd::{self, Fd};
use noc_tools::ripgrep::{self, Ripgrep};
use noc_tools::zoxide::{self, Zoxide};

use crate::cli::DebugCommand;
use crate::context::{Context, describe};
use crate::format;

pub(super) async fn run(
    command: DebugCommand,
    paths: Paths,
    config_path: &Path,
) -> Result<ExitCode> {
    match command {
        DebugCommand::Version => {
            // The editor, zoxide, ripgrep, fd, and the program of f d as the settings name them,
            // or as they are found if the settings cannot be read.
            let config = noc_config::Config::load(config_path, &paths.home).unwrap_or_default();
            let zoxide = Zoxide::new(noc_tools::resolve(&config.zoxide.program, zoxide::NAMES));
            let ripgrep = Ripgrep::new(noc_tools::resolve(&config.search.program, ripgrep::NAMES));
            let configured = (config.search.fd.clone(), config.diff.program.clone());
            let (fd, diff) = tokio::task::spawn_blocking(move || {
                (
                    Fd::new(noc_tools::resolve(&configured.0, fd::NAMES)),
                    Diff::new(noc_tools::resolve(&configured.1, diff::NAMES)),
                )
            })
            .await?;
            let tools = tokio::join!(
                crate::about::detect_zoxide(&zoxide),
                crate::about::detect_ripgrep(&ripgrep),
                crate::about::detect_fd(&fd),
                crate::about::detect_diff(&diff)
            );
            crate::i18n::select(&config.ui.language);
            let (formats, editor) = (config.ui.formats, config.edit.editor);
            // It waits for the terminal's answers, reads the formats of the system, and finds the
            // editor.
            Ok(tokio::task::spawn_blocking(move || {
                let formats = noc_locale::Formats::detect(&formats);
                version::print(&Editor::resolve(&editor), tools, &formats)
            })
            .await?)
        }
        DebugCommand::Hosts => {
            let context = Context::load(paths, config_path)?;
            hosts::run(&context).await
        }
        DebugCommand::Ls { location } => {
            let context = Context::load(paths, config_path)?;
            ls::run(&context, location.as_deref()).await
        }
    }
}

/// Scans the `ssh_config` files and prints what was skipped.
async fn discover(context: &Context) -> Result<Discovery> {
    let scanner = context.clone();
    let discovery = tokio::task::spawn_blocking(move || scanner.scan()).await?;
    for warning in &discovery.warnings {
        eprintln!("warning: {}", format::terminal_safe(&describe(warning)));
    }
    Ok(discovery)
}

/// Visible host aliases in config order.
async fn host_aliases(context: &Context) -> Result<Vec<String>> {
    let discovery = discover(context).await?;
    Ok(discovery
        .visible(&context.config().discovery.hide)
        .map(|host| host.alias.clone())
        .collect())
}
