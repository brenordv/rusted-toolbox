//! mqtt-gui: a desktop window over the mqtt engine and archive, built on Rune.

pub mod app;
pub mod archive;
pub mod cli_utils;
#[cfg(feature = "demo")]
pub mod demo;
pub mod design;
pub mod form;
pub mod publish;
pub mod read;
pub mod services;
pub mod state;
pub mod tasks;
#[cfg(any(test, feature = "test-harness"))]
pub mod test_harness;
pub mod topic_text;
pub mod views;

use anyhow::{Context, Result};
use app::{build_app, watch_hooks};
use common_capture_store::workspace::{ConfigHome, Workspace};
use common_cli::app_logger::FileLogging;
use common_gui_rune::window::run_watched;
use mqtt_core::profiles::MQTT_WORKSPACE;
use mqtt_core::storage::archive::DEFAULT_DATA_FOLDER;
use services::ProdServices;
use state::AppState;
use std::path::Path;
use std::sync::Arc;
use tasks::new_slot;
use tracing::{info, warn};

/// Worker threads for the app's runtime: the session, archive work, and the UI tick are light.
pub const WORKER_THREADS: usize = 2;
/// What the window's event loop failing to start is reported with.
pub const WINDOW_FAILURE: &str = "Could not start the mqtt window";

/// Runs the window and returns what [`run_watched`] returned. Any quit ends the process inside
/// Rune with exit code 0; nothing returns then. That includes the quit after a window that could
/// not be created: the app keeps running without one until the watch of [`run_watched`] quits it.
/// The app starts without profiles when there is no workspace. Rune reads none of the process's
/// arguments.
///
/// # Errors
/// When the working directory cannot be read, the runtime or the window's event loop cannot
/// start, or the event loop loses its display.
pub fn run(file_logging: FileLogging) -> Result<Option<String>> {
    let launch_folder = std::env::current_dir().context("Failed to read the working directory")?;
    let workspace = locate_workspace();
    log_start(&file_logging, workspace.is_ok());
    let runtime = tokio::runtime::Builder::new_multi_thread()
        .worker_threads(WORKER_THREADS)
        .enable_all()
        .build()
        .context("Failed to start the async runtime")?;
    let folder = ConfigHome::CurrentFolder(launch_folder.clone()).data_paths(DEFAULT_DATA_FOLDER);
    let slot = Arc::new(new_slot(folder));

    let rt = runtime.handle().clone();
    let app = build_app(move |handle| {
        let services = ProdServices::new(handle, rt, slot);
        let mut state = AppState::new(Some(Box::new(services)), file_logging);
        state.set_launch(launch_folder, workspace);
        state
    });
    let ran = run_watched(app, watch_hooks(), WINDOW_FAILURE);
    // Dropping a runtime waits without limit for blocking work that has started (an at-end pass
    // the user chose not to wait for), which would keep the process alive with no window. The
    // quit path has waited for the archive's close, up to its bound, and every stored message is
    // committed.
    runtime.shutdown_background();
    ran
}

/// The profile workspace, or why there is none.
fn locate_workspace() -> Result<Workspace, String> {
    match Workspace::locate(&MQTT_WORKSPACE) {
        Ok((workspace, adoption)) => {
            if let Some(adoption) = adoption {
                adoption.report();
            }
            Ok(workspace)
        }
        Err(error) => {
            let reason = format!("{error:#}");
            warn!(reason = ?reason, "profiles are unavailable");
            Err(reason)
        }
    }
}

/// Logs that the app started: its version, the log file the boot opened, and whether profiles
/// are available.
pub fn log_start(file_logging: &FileLogging, workspace_ready: bool) {
    info!(
        version = env!("CARGO_PKG_VERSION"),
        log_file = ?log_file(file_logging),
        workspace = if workspace_ready { "ready" } else { "unavailable" },
        "mqtt-gui started"
    );
}

fn log_file(file_logging: &FileLogging) -> Option<&Path> {
    match file_logging {
        FileLogging::Writing(path) => Some(path),
        FileLogging::Off | FileLogging::Failed { .. } => None,
    }
}
