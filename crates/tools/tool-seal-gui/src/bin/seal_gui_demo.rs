//! seal-gui demo mode: the seal window over a settings file in a temporary folder, with the real
//! worker. It reads no environment variable for paths, so no settings file of the user's is
//! read or moved.
//!
//! Rune reads this binary's arguments, so its agent flags work in debug builds:
//! `--snap out.png`, `--script file.json --video out.mp4 --realtime`, `--tree tree.json`. The
//! folder is deleted on exit.

use anyhow::Context;
use common_cli::app_logger::{AppLogger, FileLogging};
use common_cli::tool_log_level::ToolLogLevel;
use common_gui_rune::window::run_demo;
use seal_gui::config::ConfigStore;
use seal_gui::seal_gui_app::run_with;
use std::process::ExitCode;
use tracing::error;

fn main() -> ExitCode {
    AppLogger::new("seal-gui-demo", ToolLogLevel::Info, false, false, false).init(false);

    match run() {
        Ok(()) => ExitCode::SUCCESS,
        Err(failure) => {
            error!(error = %format!("{failure:#}"), "seal-gui-demo failed");
            eprintln!("seal-gui-demo: {failure:#}");
            ExitCode::FAILURE
        }
    }
}

fn run() -> anyhow::Result<()> {
    let root = tempfile::tempdir().context("Failed to create the demo folder")?;
    let boot = ConfigStore::boot(Some(root.path().to_path_buf()), |_| None);
    run_with(boot, FileLogging::Off, |app, hooks, context| {
        run_demo(app, hooks, context).map(|()| None)
    })?;
    Ok(())
}
