//! alert demo mode: the alert window with a fixed message and no sound.
//!
//! Rune reads this binary's arguments, so its agent flags work in debug builds:
//! `--snap out.png`, `--script file.json --video out.mp4 --realtime`, `--tree tree.json`.

use alert::alert_app::{ALERT_WINDOW_FAILURE, alert_app, alert_hooks};
use alert::models::AlertSpec;
use common_cli::app_logger::AppLogger;
use common_cli::tool_log_level::ToolLogLevel;
use common_gui_rune::window::run_demo;
use std::process::ExitCode;
use tracing::error;

const DEMO_TITLE: &str = "Build finished";
const DEMO_BODY: &str = "The release build finished in 3 minutes with no warnings.";

fn main() -> ExitCode {
    AppLogger::new("alert-demo", ToolLogLevel::Info, false, false, false).init(false);

    let spec = AlertSpec {
        title: Some(DEMO_TITLE.to_owned()),
        body: DEMO_BODY.to_owned(),
        sound: None,
    };
    match run_demo(alert_app(spec), alert_hooks(), ALERT_WINDOW_FAILURE) {
        Ok(()) => ExitCode::SUCCESS,
        Err(failure) => {
            error!(error = %format!("{failure:#}"), "alert-demo failed");
            eprintln!("alert-demo: {failure:#}");
            ExitCode::FAILURE
        }
    }
}
