use crate::cli_utils::initialize;

use crate::models::FromArgs;
use common_cli::broken_pipe::{BrokenPipe, flush_out, write_out};
use common_cli::tool_exit_helpers::{exit_error, exit_success};
use common_mock_data::generate_mock_data;
use common_mock_data::models::MockOptions;
use tracing::{debug, error};

mod cli_utils;
mod models;

fn main() {
    let args = initialize();

    let options = MockOptions::from_args(&args);

    let result = match generate_mock_data(&options) {
        Ok(result) => result,
        Err(e) => {
            error!("Failed to generate mock data: {}", e);
            exit_error();
        }
    };

    let mut stdout = std::io::stdout();
    let written = write_out(&mut stdout, format!("{result}\n").as_bytes())
        .and_then(|()| flush_out(&mut stdout));
    match written {
        Ok(()) => exit_success(),
        Err(e) if e.is::<BrokenPipe>() => {
            debug!("value not printed: output pipe closed by the consumer");
            exit_success();
        }
        Err(e) => {
            error!("{:#}", e);
            exit_error();
        }
    }
}
