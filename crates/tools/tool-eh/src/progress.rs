//! eh's terminal text: the target and auth descriptions, the read progress
//! line, message previews, and the block that ends a capture run. Every value
//! that came from outside the program (event data, `config.json`, error text)
//! is escaped before it reaches the terminal.

use chrono::Local;
use common_capture::stats::StatsSnapshot;
use common_capture_cli::render::{LineStyle, Renderer, display, format_elapsed, truncate};
use common_capture_store::export::ExportOutcome;
use eh_core::engine::{EngineEvent, PartitionEnd, RunEnd, RunSummary};
use eh_core::models::CapturedMessage;
use eh_persistence::config::{AuthMethodConfig, CredentialKindConfig, TargetConfig};
use std::io::Write;

const FROM_CONNECTION_STRING: &str = "(from the connection string)";

/// `namespace/hub`, with "(from the connection string)" or "(not set)" for a
/// part that is not known before connecting.
pub(crate) fn target_label(target: &TargetConfig) -> String {
    let fallback = match target.auth {
        AuthMethodConfig::ConnectionString { .. }
        | AuthMethodConfig::KeyVaultConnectionString { .. } => FROM_CONNECTION_STRING,
        AuthMethodConfig::Credential { .. } => "(not set)",
    };
    let part = |value: &Option<String>| {
        value
            .as_deref()
            .map_or_else(|| fallback.to_owned(), display)
    };

    format!(
        "namespace {}, event hub {}",
        part(&target.namespace),
        part(&target.event_hub)
    )
}

/// The auth method by name, never a secret.
pub(crate) fn describe_auth(auth: &AuthMethodConfig) -> String {
    match auth {
        AuthMethodConfig::ConnectionString { .. } => "connection string".to_owned(),
        AuthMethodConfig::Credential { credential } => describe_credential(credential),
        AuthMethodConfig::KeyVaultConnectionString {
            vault_url,
            secret_name,
            credential,
        } => format!(
            "Key Vault secret {} in {} via {}",
            display(secret_name),
            display(vault_url),
            describe_credential(credential)
        ),
    }
}

fn describe_credential(credential: &CredentialKindConfig) -> String {
    match credential {
        CredentialKindConfig::DeveloperTools => "developer tools credential".to_owned(),
        CredentialKindConfig::ManagedIdentity => "managed identity".to_owned(),
        CredentialKindConfig::ClientSecret {
            tenant_id,
            client_id,
        } => format!(
            "client secret (tenant {}, client {})",
            display(tenant_id),
            display(client_id)
        ),
    }
}

/// The stderr line shown while the run connects, naming `consumer_group`
/// when there is one.
pub(crate) fn connecting_notice(target: &TargetConfig, consumer_group: Option<&str>) -> String {
    match (&target.auth, consumer_group) {
        (AuthMethodConfig::KeyVaultConnectionString { .. }, Some(group)) => format!(
            "Connecting (connection string from Key Vault, consumer group {})...",
            display(group)
        ),
        (AuthMethodConfig::KeyVaultConnectionString { .. }, None) => {
            "Connecting (connection string from Key Vault)...".to_owned()
        }
        (
            AuthMethodConfig::ConnectionString { .. } | AuthMethodConfig::Credential { .. },
            Some(group),
        ) => format!(
            "Connecting to {} (consumer group {})...",
            target_label(target),
            display(group)
        ),
        (AuthMethodConfig::ConnectionString { .. } | AuthMethodConfig::Credential { .. }, None) => {
            format!("Connecting to {}...", target_label(target))
        }
    }
}

/// The live read progress line.
pub(crate) fn progress_line(snapshot: &StatsSnapshot) -> String {
    let last = snapshot.last_message_at.map_or_else(
        || "never".to_owned(),
        |time| {
            time.with_timezone(&Local)
                .format("%H:%M:%S%.3f")
                .to_string()
        },
    );
    format!(
        "Received: {} | Stored: {} | Duplicated: {} | Filtered: {} | Rate: {:.2} msg/s | \
         Runtime: {} | Last: {last}",
        snapshot.received,
        snapshot.stored,
        snapshot.duplicated,
        snapshot.filtered_out,
        snapshot.current_rate,
        format_elapsed(snapshot.elapsed),
    )
}

/// One line describing a captured message: position, size, and the start of
/// its body, escaped and cut to `width` characters.
pub(crate) fn preview_line(message: &CapturedMessage, width: usize) -> String {
    let body: String = message.body.chars().take(width).collect();
    let line = format!(
        "Partition/Sequence: {}/{} | Bytes: {} | Preview: {}",
        display(&message.key.partition_id),
        message.key.sequence_number,
        message.body.len(),
        display(body)
    );
    truncate(&line, width)
}

/// The block printed when a capture run ends.
pub(crate) fn read_summary_block(summary: &RunSummary, at_end: Option<&ExportOutcome>) -> String {
    let stats = &summary.stats;
    let ended = match &summary.end {
        RunEnd::Completed => "completed".to_owned(),
        RunEnd::Stopped => "stopped on request".to_owned(),
        RunEnd::Failed(reason) => format!("failed: {}", display(reason)),
    };
    let mut block = format!(
        "Run ended: {ended}\n\
         Received: {} | Stored: {} | Duplicated: {} | Filtered out: {} | Unkeyable: {} | \
         UI dropped: {}\n\
         Average rate: {:.2} msg/s | Peak rate: {:.2} msg/s | Elapsed: {}\n",
        stats.received,
        stats.stored,
        stats.duplicated,
        stats.filtered_out,
        stats.unkeyable,
        stats.ui_dropped,
        stats.average_rate,
        stats.peak_rate,
        format_elapsed(stats.elapsed),
    );
    if !summary.partitions.is_empty() {
        block.push_str("Partitions:\n");
        for (partition_id, end) in &summary.partitions {
            block.push_str(&format!(
                "  - {}: {}\n",
                display(partition_id),
                display(end.to_string())
            ));
        }
    }
    if let Some(outcome) = at_end {
        block.push_str(&format!(
            "Message files written at the end: {}, failed: {}\n",
            outcome.exported, outcome.failed
        ));
        if let Some(first_error) = &outcome.first_error {
            block.push_str(&format!("First failure: {}\n", display(first_error)));
        }
    }
    block
}

/// Shows one engine event: the partition list, a preview with `--verbose`,
/// and how a partition ended unless it was stopped. Errors are not shown
/// here: a partition's failure arrives again as its end, and a run that
/// cannot start returns its error to the caller.
pub(crate) fn render_engine_event<O: Write, E: Write>(
    renderer: &mut Renderer<O, E>,
    event: &EngineEvent,
) {
    match event {
        EngineEvent::Started { partitions } => {
            renderer.notice(&format!(
                "Reading partitions: {}",
                display(partitions.join(", "))
            ));
        }
        EngineEvent::Message(message) => preview(renderer, message),
        EngineEvent::Skipped { .. } | EngineEvent::Error { .. } => {}
        EngineEvent::PartitionEnded { partition_id, end } => match end {
            PartitionEnd::Stopped => {}
            PartitionEnd::UpperBoundPassed
            | PartitionEnd::NothingLeftInWindow
            | PartitionEnd::Failed(_) => renderer.notice(&format!(
                "Partition {} {}",
                display(partition_id),
                display(end.to_string())
            )),
        },
    }
}

/// Writes the preview of `message` with `--verbose`. Best-effort, as the
/// renderer's other output: a capture goes on when the terminal fails.
fn preview<O: Write, E: Write>(renderer: &mut Renderer<O, E>, message: &CapturedMessage) {
    if !renderer.verbose() {
        return;
    }
    let line = preview_line(message, renderer.width().saturating_sub(1));
    if let Err(error) = renderer.line(&line, LineStyle::Blue) {
        renderer.note_write_failure(&error);
    }
}

#[cfg(test)]
mod tests;
