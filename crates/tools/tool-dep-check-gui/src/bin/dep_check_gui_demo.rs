//! dep-check-gui demo mode: the dep-check window with services that make no request and answer
//! every check with a canned report for packages with made-up names.
//!
//! Rune reads this binary's arguments, so its agent flags work in debug builds:
//! `--snap out.png`, `--script file.json --video out.mp4 --realtime`, `--tree tree.json`.

use anyhow::Context;
use common_cli::app_logger::AppLogger;
use common_cli::tool_log_level::ToolLogLevel;
use common_gui_rune::window::run_demo;
use dep_check_gui::demo::DemoServices;
use dep_check_gui::{WINDOW_FAILURE, WORKER_THREADS, build_app, watch_hooks};
use std::process::ExitCode;
use std::rc::Rc;
use tracing::error;

fn main() -> ExitCode {
    AppLogger::new(
        "dep-check-gui-demo",
        ToolLogLevel::Info,
        false,
        false,
        false,
    )
    .init(false);

    match run() {
        Ok(()) => ExitCode::SUCCESS,
        Err(failure) => {
            error!(error = %format!("{failure:#}"), "dep-check-gui-demo failed");
            eprintln!("dep-check-gui-demo: {failure:#}");
            ExitCode::FAILURE
        }
    }
}

fn run() -> anyhow::Result<()> {
    let runtime = tokio::runtime::Builder::new_multi_thread()
        .worker_threads(WORKER_THREADS)
        .enable_all()
        .build()
        .context("Failed to start the async runtime")?;
    let rt = runtime.handle().clone();
    let app = build_app(move |handle| Rc::new(DemoServices::new(handle, rt)));
    let ran = run_demo(app, watch_hooks(), WINDOW_FAILURE);
    // A check still waiting on the runtime ends with the window.
    runtime.shutdown_background();
    ran
}
