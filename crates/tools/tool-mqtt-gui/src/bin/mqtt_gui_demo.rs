//! mqtt-gui demo mode: the real window over a made-up broker and a temporary folder.
//!
//! The scenario comes from `MQTT_GUI_DEMO` (default `live`). Rune reads this binary's arguments,
//! so its agent flags work in debug builds: `--snap out.png`, `--script file.json`,
//! `--tree tree.json`, `--trace run.jsonl`, `--scene dark`. The folder is deleted on exit.

use anyhow::Context;
use common_cli::app_logger::AppLogger;
use common_cli::tool_log_level::ToolLogLevel;
use common_gui_rune::window::run_demo;
use mqtt_gui::app::{build_app, watch_hooks};
use mqtt_gui::demo::{self, DemoServices, Scenario, profiles};
use mqtt_gui::tasks::new_slot;
use mqtt_gui::{WINDOW_FAILURE, WORKER_THREADS};
use std::process::ExitCode;
use std::sync::Arc;
use tracing::error;

fn main() -> ExitCode {
    let scenario = match Scenario::from_env() {
        Ok(scenario) => scenario,
        Err(text) => {
            eprintln!("mqtt-gui-demo: {text}");
            return ExitCode::FAILURE;
        }
    };
    AppLogger::new("mqtt-gui-demo", ToolLogLevel::Info, false, false, false).init(false);

    match run(scenario) {
        Ok(()) => ExitCode::SUCCESS,
        Err(failure) => {
            error!(error = ?format!("{failure:#}"), "mqtt-gui-demo failed");
            eprintln!("mqtt-gui-demo: {failure:#}");
            ExitCode::FAILURE
        }
    }
}

fn run(scenario: Scenario) -> anyhow::Result<()> {
    let root = tempfile::tempdir().context("Failed to create the demo's folder")?;
    let runtime = tokio::runtime::Builder::new_multi_thread()
        .worker_threads(WORKER_THREADS)
        .enable_all()
        .build()
        .context("Failed to start the async runtime")?;
    if scenario.seeds_profiles() {
        runtime
            .block_on(profiles::seed_profiles(root.path()))
            .context("Failed to seed the demo profiles")?;
    }
    let slot = Arc::new(new_slot(demo::data_paths(root.path())));
    if scenario.seeds_archive() {
        runtime
            .block_on(demo::seed_archive(&slot, root.path()))
            .context("Failed to fill the demo archive")?;
    }
    let rt = runtime.handle().clone();
    let path = root.path().to_path_buf();

    let app = build_app(move |handle| {
        let services = DemoServices::new(handle, rt.clone(), slot, path.clone(), scenario);
        demo::initial_state(scenario, &path, Box::new(services), &rt)
    });
    run_demo(app, watch_hooks(), WINDOW_FAILURE)
}
