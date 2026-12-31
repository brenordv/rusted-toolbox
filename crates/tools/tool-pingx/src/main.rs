mod cli_utils;
mod models;
mod pingx_app;

use crate::cli_utils::initialize;
use crate::pingx_app::run_ping;
use common_cli::stream_run::exit_from_outcome;
use common_cli::tool_exit_helpers::exit_error;
use common_signal_monitor::setup_graceful_shutdown::setup_graceful_shutdown;
use tracing::error;

#[tokio::main]
async fn main() {
    let args = match initialize() {
        Ok(a) => a,
        Err(e) => {
            error!("Invalid arguments: {:#}", e);
            exit_error();
        }
    };

    let shutdown = setup_graceful_shutdown(false);

    match run_ping(&args, &shutdown, &mut std::io::stdout()).await {
        Ok(outcome) => exit_from_outcome(outcome),
        Err(e) => {
            error!("Failed to ping target: {:#}", e);
            exit_error();
        }
    }
}
