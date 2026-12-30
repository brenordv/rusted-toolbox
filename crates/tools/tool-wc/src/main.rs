mod cli_utils;
mod counting;
mod models;
mod wc_app;

use crate::cli_utils::initialize;
use common_cli::stream_run::exit_from_result;
use common_signal_monitor::setup_graceful_shutdown::setup_quiet_shutdown;
use std::io;

fn main() {
    let config = initialize();

    let shutdown = setup_quiet_shutdown();
    let mut out = io::stdout();

    exit_from_result(wc_app::run(&config, &shutdown, &mut out));
}
