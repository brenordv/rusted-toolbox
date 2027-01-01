use common_cli::stream_run::exit_from_result;
use common_signal_monitor::setup_graceful_shutdown::setup_quiet_shutdown;
use diffcp::cli_utils::initialize;
use diffcp::connection::Environment;
use diffcp::diffcp_app::run;

#[tokio::main]
async fn main() {
    let config = initialize();

    let result = match Environment::from_system() {
        Ok(environment) => Ok(run(
            &config,
            &environment,
            std::io::stdout(),
            setup_quiet_shutdown,
        )
        .await),
        Err(error) => Err(error),
    };
    exit_from_result(result);
}
