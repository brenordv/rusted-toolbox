use crate::cli_utils::initialize;
use crate::get_lines_app::run;
use common_cli::stream_run::exit_from_outcome;
use common_cli::tool_exit_helpers::exit_error;
use common_signal_monitor::setup_graceful_shutdown::setup_graceful_shutdown;
use tracing::error;

mod cli_utils;
mod get_lines_app;
mod models;

/// Entry point for the get-lines tool.
///
/// Parses arguments, installs the Ctrl+C handler, runs the single-pass search, and maps the
/// outcome to a process exit code: `0` on completion, `1` on failure, `130` on interruption.
fn main() {
    let config = initialize();

    let shutdown_signal = setup_graceful_shutdown(false);

    match run(&config, shutdown_signal) {
        Ok(outcome) => exit_from_outcome(outcome),
        Err(error) => {
            error!("{:#}", error);
            exit_error();
        }
    }
}
