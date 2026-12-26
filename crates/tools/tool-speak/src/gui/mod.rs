//! The speak window (`--gui`): Compose, to try a text against the speech server, and
//! Settings, to say where that server is.

#[cfg(feature = "demo")]
pub mod demo;
pub mod services;
pub mod state;
#[cfg(test)]
pub(crate) mod test_support;
pub mod views;

use crate::config::{self, SpeakConfig};
use crate::design::{WINDOW_MIN, WINDOW_SIZE};
use crate::speech_client::SpeechClient;
use anyhow::{Context, Result};
use common_gui_rune::window::{WatchHooks, run_watched};
use rune::{App, AppHandle, AppSpec};
use services::{ProdServices, Services};
use state::SpeakState;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use tokio::runtime::Runtime;
use tracing::info;

/// The request and file work of a window runs on this many threads.
pub const WORKER_THREADS: usize = 2;
/// What a failed start of the speak window is reported with: no event loop, or no window.
pub const WINDOW_FAILURE: &str = "Could not start the speak window";

/// The settings at `path` as the window starts with them; `Ok(None)` on a first run.
///
/// # Errors
/// When the file exists and cannot be loaded; the error names the path. The window then never
/// opens, so nothing overwrites a file speak could not read.
pub fn startup_config(runtime: &Runtime, path: &Path) -> Result<Option<SpeakConfig>> {
    let config = runtime.block_on(config::load(path))?;
    if config.is_some() {
        info!(path = %path.display(), "config loaded");
    }
    Ok(config)
}

/// Runs the speak window over the settings at `config_path` and returns what [`run_watched`]
/// returned. Closing the window ends the process inside Rune with exit code 0; nothing returns
/// then. Rune reads no process arguments: clap owns the command line.
///
/// # Errors
/// When the settings file cannot be loaded, the runtime, the HTTP client, or the window's event
/// loop cannot start, the event loop loses its display, or the window cannot be created.
pub fn run(config_path: PathBuf) -> Result<Option<String>> {
    let runtime = tokio::runtime::Builder::new_multi_thread()
        .worker_threads(WORKER_THREADS)
        .enable_all()
        .build()
        .context("Failed to start the async runtime")?;
    let config = startup_config(&runtime, &config_path)?;
    let client = SpeechClient::new()?;

    let rt = runtime.handle().clone();
    let app = build_app(config, config_path, move |handle| {
        Rc::new(ProdServices::new(handle, rt, client))
    });
    run_watched(app, watch_hooks(), WINDOW_FAILURE)
}

/// The speak window over `config`, saving to `config_path`, with the services
/// `make_services` builds from the window's handle when its first state is made.
pub fn build_app(
    config: Option<SpeakConfig>,
    config_path: PathBuf,
    make_services: impl FnOnce(AppHandle<SpeakState>) -> Rc<dyn Services> + 'static,
) -> App<SpeakState> {
    let mut spec = AppSpec::new(
        views::OS_TITLE,
        WINDOW_SIZE,
        SpeakState::detached,
        views::view,
    );
    spec.min_size = Some(WINDOW_MIN);
    spec.on_key = Some(views::window_key);
    let app = App::new(spec);
    let handle = app.handle();
    app.init(move || SpeakState::new(config, config_path, Some(make_services(handle))))
}

/// What the speak window does when it first shows and when the system appearance changes.
pub fn watch_hooks() -> WatchHooks<SpeakState> {
    WatchHooks {
        shown: views::shown,
        appearance: views::set_appearance,
    }
}

#[cfg(test)]
mod tests;
