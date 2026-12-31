use common_cli::stream_run::exit_from_result;
use diffcp::cli_utils::initialize;
use diffcp::connection::Environment;
use diffcp::diffcp_app::run;

#[tokio::main]
async fn main() {
    let config = initialize();

    let result = match Environment::from_system() {
        Ok(environment) => Ok(run(&config, &environment, std::io::stdout()).await),
        Err(error) => Err(error),
    };
    exit_from_result(result);
}
