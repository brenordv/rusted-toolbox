mod cli_utils;
mod models;
mod profile_describe;
mod publish_app;
mod read_app;
mod settings;
mod target_setup;
#[cfg(test)]
mod test_fixtures;

use crate::cli_utils::{MQTT_WORDS, initialize};
use crate::models::{Exit, MqttCommand, MqttExport, MqttExportRun};
use common_capture_cli::outcome::rendered_error;
use common_capture_cli::{dry_run, export, profiles};
use common_cli::tool_exit_helpers::{exit_error, exit_success, exit_with_code};
use common_signal_monitor::setup_graceful_shutdown::setup_graceful_shutdown;
use common_utils::constants::EXIT_CODE_INTERRUPTED_BY_USER;
use mqtt_core::config::MqttConfig;
use mqtt_core::connection::MAX_PAYLOAD_BYTES;
use mqtt_core::storage::archive::{MQTT_TOOL, open_archive};
use mqtt_core::storage::search::topic_predicate;
use tracing::error;

/// MQTT CLI.
///
/// Parses the arguments and, with `--profile`, the profile's `config.json`, installs the
/// Ctrl-C handler, and runs `read`, `export`, `publish`, a `publish --dry-run`, or `profile
/// list`. Exit codes: 0 on success, including a read that Ctrl-C or a closed stdout ended; 1
/// on any failure; 130 when Ctrl-C interrupted an export, a publish, a dry run, or the at-end
/// message files of a read.
#[tokio::main]
async fn main() {
    let command = match initialize().await {
        Ok(command) => command,
        Err(error) => fail(&error),
    };

    let shutdown = setup_graceful_shutdown(false);
    let exit = match command {
        MqttCommand::Read(job) => read_app::run(*job, &shutdown).await,
        MqttCommand::Export(run) => {
            let MqttExportRun { job, topic } = *run;
            export::run(
                job,
                |paths| {
                    Ok(MqttExport {
                        archive: open_archive(paths)?,
                        also: topic.map(topic_predicate),
                    })
                },
                &MQTT_TOOL,
                &MQTT_WORDS,
                &shutdown,
            )
            .await
            .map(Exit::from)
        }
        MqttCommand::Publish(job) => publish_app::run(*job, &shutdown).await.map(Exit::from),
        MqttCommand::DryRun(run) => {
            dry_run::run(run.job, MAX_PAYLOAD_BYTES, &MQTT_WORDS, &shutdown).map(Exit::from)
        }
        MqttCommand::ProfileList(workspace) => {
            profiles::run::<MqttConfig>(&workspace, profile_describe::describe, &MQTT_WORDS)
                .await
                .map(Exit::from)
        }
    };

    match exit {
        Ok(Exit::Success) => exit_success(),
        Ok(Exit::Interrupted) => exit_with_code(EXIT_CODE_INTERRUPTED_BY_USER),
        Ok(Exit::Failed) => exit_error(),
        Err(error) => fail(&error),
    }
}

/// Reports `error` once and exits 1.
fn fail(error: &anyhow::Error) -> ! {
    error!("{}", rendered_error(error));
    exit_error();
}
