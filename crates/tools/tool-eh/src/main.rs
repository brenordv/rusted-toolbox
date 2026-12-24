mod cli_utils;
mod event_loop;
mod interactive;
mod models;
mod profile_app;
mod progress;
mod read_app;
mod send_app;
mod send_cli;
mod settings;
mod target_setup;

use crate::cli_utils::{EH_WORDS, initialize};
use crate::interactive::Start;
use crate::models::EhCommand;
use crate::send_cli::RENDER_CAP;
use common_capture_cli::export::ExportStore;
use common_capture_cli::outcome::{RunOutcome, rendered_error};
use common_capture_cli::{dry_run, export, profiles};
use common_capture_store::export::{ExportOptions, ExportOutcome};
use common_capture_store::search::SearchQuery;
use common_cli::tool_exit_helpers::{exit_error, exit_success, exit_with_code};
use common_signal_monitor::setup_graceful_shutdown::setup_graceful_shutdown;
use common_utils::constants::EXIT_CODE_INTERRUPTED_BY_USER;
use eh_core::tls::install_crypto_provider;
use eh_persistence::EH_TOOL;
use eh_persistence::config::ToolConfig;
use eh_persistence::store::MessageStore;
use std::sync::atomic::AtomicBool;
use tracing::error;

/// Azure Event Hubs CLI.
///
/// Parses the arguments (or, with none in a terminal, asks for them in a
/// menu) and `config.json`, installs the Ctrl-C handler, and runs `read`,
/// `export`, `send`, a `send --dry-run`, or `profile list`. Exit codes: 0 on
/// success or a cancelled menu, 1 on any failure (including a partition that
/// failed during a stopped run), 130 when interrupted cleanly or by Ctrl-C in
/// the menu.
#[tokio::main]
async fn main() {
    // A build can enable more than one rustls provider, which leaves rustls no default for
    // the Event Hubs connection to use; this sets one before anything connects.
    install_crypto_provider();
    let command = match initialize().await {
        Ok(Start::Run(command)) => command,
        Ok(Start::Cancelled) => {
            eprintln!("Cancelled; nothing ran.");
            exit_success()
        }
        Ok(Start::Interrupted) => exit_with_code(EXIT_CODE_INTERRUPTED_BY_USER),
        Err(error) => fail(&error),
    };

    let shutdown = setup_graceful_shutdown(false);
    let outcome = match command {
        EhCommand::Read(job) => read_app::run(*job, &shutdown).await,
        EhCommand::Export(job) => {
            export::run(
                *job,
                |paths| MessageStore::open(paths).map(EhExport),
                &EH_TOOL,
                &EH_WORDS,
                &shutdown,
            )
            .await
        }
        EhCommand::Send(job) => send_app::run(*job, &shutdown).await,
        EhCommand::DryRun(job) => dry_run::run(*job, RENDER_CAP, &EH_WORDS, &shutdown),
        EhCommand::ProfileList(workspace) => {
            profiles::run::<ToolConfig>(&workspace, profile_app::describe, &EH_WORDS).await
        }
    };

    match outcome {
        Ok(RunOutcome::Completed) => exit_success(),
        Ok(RunOutcome::Interrupted) => exit_with_code(EXIT_CODE_INTERRUPTED_BY_USER),
        Err(error) => fail(&error),
    }
}

/// eh's archive as the export command reads it.
#[derive(Clone)]
struct EhExport(MessageStore);

impl ExportStore for EhExport {
    fn export(
        &self,
        query: &SearchQuery,
        options: &ExportOptions,
        progress: &mut dyn FnMut(&ExportOutcome),
        cancel: &AtomicBool,
    ) -> anyhow::Result<ExportOutcome> {
        self.0.export(query, options, progress, cancel)
    }

    async fn close(self) -> anyhow::Result<()> {
        self.0.close().await
    }
}

/// Reports `error` once and exits 1.
fn fail(error: &anyhow::Error) -> ! {
    error!("{}", rendered_error(error));
    exit_error();
}
