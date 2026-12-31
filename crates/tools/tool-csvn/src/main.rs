use crate::cli_utils::initialize;
use crate::csvn_app::process_file;
use crate::models::CsvNConfig;
use common_cli::stream_run::exit_from_outcome;
use common_cli::tool_exit_helpers::exit_error;
use common_signal_monitor::setup_graceful_shutdown::setup_graceful_shutdown;
use tracing::error;

mod cli_utils;
mod csvn_app;
mod models;

fn main() {
    const CSVN_APP_NAME: &str = env!("CARGO_PKG_NAME");

    let args: CsvNConfig = match initialize() {
        Ok(a) => a,
        Err(e) => {
            // Logging is not installed yet at this point, so report on stderr directly.
            eprintln!("{} failed to parse arguments: {}", CSVN_APP_NAME, e);
            exit_error();
        }
    };

    // Set up a graceful shutdown
    let shutdown_signal = setup_graceful_shutdown(false);

    match process_file(&args, &shutdown_signal) {
        Ok(outcome) => exit_from_outcome(outcome),
        Err(e) => {
            error!("{} failed to execute: {:#}", CSVN_APP_NAME, e);
            exit_error();
        }
    }
}
