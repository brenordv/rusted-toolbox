use crate::cli_utils::initialize;
use crate::http_app::start_server;
use common_cli::tool_exit_helpers::exit_error;
use tracing::error;

mod access_log;
mod cli_utils;
mod conditional;
mod http_app;
mod models;
mod range;
mod reachable;
mod shown_path;
mod zip_stream;

#[tokio::main]
async fn main() {
    let config = initialize();

    if let Err(e) = start_server(config).await {
        error!("{e:#}");
        exit_error();
    }
}
