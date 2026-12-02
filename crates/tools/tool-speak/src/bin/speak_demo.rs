//! speak demo mode: the speak window with services that call no server and play nothing, saving
//! to a settings file in a temporary folder.
//!
//! The scenario comes from `SPEAK_DEMO` (default `first-run`; also `configured`). Rune reads this
//! binary's arguments, so its agent flags work in debug builds: `--snap out.png`,
//! `--script file.json --video out.mp4 --realtime`, `--tree tree.json`. The folder is deleted on
//! exit.

use anyhow::Context;
use common_audio::Clip;
use common_audio::test_support::tone_wav;
use common_cli::app_logger::AppLogger;
use common_cli::tool_log_level::ToolLogLevel;
use common_gui_rune::window::run_demo;
use speak::config::locate_config;
use speak::gui::demo::{DemoServices, SCENARIO_VARIABLE, Scenario};
use speak::gui::{WINDOW_FAILURE, WORKER_THREADS, build_app, watch_hooks};
use std::process::ExitCode;
use std::rc::Rc;
use tracing::error;

fn main() -> ExitCode {
    let scenario = match Scenario::from_lookup(std::env::var(SCENARIO_VARIABLE)) {
        Ok(scenario) => scenario,
        Err(text) => {
            eprintln!("speak-demo: {text}");
            return ExitCode::FAILURE;
        }
    };
    AppLogger::new("speak-demo", ToolLogLevel::Info, false, false, false).init(false);

    match run(scenario) {
        Ok(()) => ExitCode::SUCCESS,
        Err(failure) => {
            error!(error = %format!("{failure:#}"), "speak-demo failed");
            eprintln!("speak-demo: {failure:#}");
            ExitCode::FAILURE
        }
    }
}

fn run(scenario: Scenario) -> anyhow::Result<()> {
    let root = tempfile::tempdir().context("Failed to create the demo folder")?;
    let runtime = tokio::runtime::Builder::new_multi_thread()
        .worker_threads(WORKER_THREADS)
        .enable_all()
        .build()
        .context("Failed to start the async runtime")?;
    let clip = Clip::from_bytes(tone_wav()).context("Failed to build the demo clip")?;
    let config_path = locate_config(root.path()).path();

    let rt = runtime.handle().clone();
    let app = build_app(scenario.config(), config_path, move |handle| {
        Rc::new(DemoServices::new(handle, rt, clip))
    });
    run_demo(app, watch_hooks(), WINDOW_FAILURE)
}
