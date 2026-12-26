//! `eh send` arguments and the run header.

use crate::cli_utils::{DataArgs, EH_WORDS, TargetArgs};
use crate::models::SendJob;
use crate::progress::{describe_auth, target_label};
use clap::{ArgGroup, Args};
use common_capture::pacing::{MAX_SEND_COUNT, MAX_SEND_INTERVAL_MS};
use common_capture_cli::body::{ArgText, BodyFlags, body_line, parse_arg_text, template_line};
use common_capture_cli::dry_run::DryRunJob;
use common_capture_cli::render::{command_lines, config_source_name, display, item};
use common_cli::header_format::format_config_item;
use std::collections::BTreeMap;
use std::path::PathBuf;

/// The two flags that give `eh send` its body.
pub(crate) const EH_BODY_FLAGS: BodyFlags = BodyFlags {
    inline: "--body",
    file: "--body-file",
};

/// The largest body `eh send` reads, in bytes: 20 MiB, above the largest
/// publication any Event Hubs tier accepts (20 MB on Dedicated). It guards
/// memory; the SDK refuses events far smaller than this.
pub(crate) const MAX_BODY_BYTES: u64 = 20 * 1024 * 1024;

/// The largest body one template render may produce, the same 20 MiB as a
/// body read from a file.
pub(crate) const RENDER_CAP: usize = MAX_BODY_BYTES as usize;

/// How many times `eh send` sends the body without `-n`.
pub(crate) const DEFAULT_SEND_COUNT: u64 = 1;

/// `eh send` arguments.
#[derive(Args, Debug)]
#[command(group = ArgGroup::new("body_source").required(true).multiple(false))]
pub(crate) struct SendArgs {
    #[command(flatten)]
    pub target: TargetArgs,

    #[command(flatten)]
    pub data: DataArgs,

    /// The event body, sent as UTF-8
    #[arg(
        long = "body",
        value_name = "TEXT",
        group = "body_source",
        value_parser = parse_arg_text
    )]
    pub body: Option<ArgText>,

    /// Read the event body from a file (sent byte for byte); `-` reads stdin
    #[arg(long = "body-file", value_name = "PATH", group = "body_source")]
    pub body_file: Option<PathBuf>,

    /// How many times to send the body
    #[arg(
        short = 'n',
        long = "count",
        value_name = "N",
        default_value_t = DEFAULT_SEND_COUNT,
        value_parser = clap::value_parser!(u64).range(1..=MAX_SEND_COUNT)
    )]
    pub count: u64,

    /// Partition key for every event; events with one key land in one
    /// partition, in order [default: the service picks]
    #[arg(long = "partition-key", value_name = "KEY")]
    pub partition_key: Option<String>,

    /// Content type of every event, e.g. application/json; trimmed, and a
    /// blank value sets none
    #[arg(long = "content-type", value_name = "TYPE")]
    pub content_type: Option<String>,

    /// An application property on every event, as KEY=VALUE (repeatable;
    /// split at the first =, key and value trimmed, each key once). Sent as
    /// plain text: never put a secret here
    // The value parser cannot fail: clap's own validation error would print
    // the raw value unescaped, so `send_job` parses these and reports through
    // main's escaped error path.
    #[arg(long = "property", value_name = "KEY=VALUE", value_parser = parse_arg_text)]
    pub properties: Vec<ArgText>,

    /// Correlation id of every event; trimmed, and a blank value sets none
    #[arg(long = "correlation-id", value_name = "ID", value_parser = parse_arg_text)]
    pub correlation_id: Option<ArgText>,

    /// Send one event every MS milliseconds (start to start) instead of in
    /// full batches
    #[arg(
        long = "interval-ms",
        value_name = "MS",
        value_parser = clap::value_parser!(u64).range(1..=MAX_SEND_INTERVAL_MS)
    )]
    pub interval_ms: Option<u64>,

    /// Send to the event hub recalled from config.json without naming it
    /// again
    #[arg(long = "yes")]
    pub yes: bool,

    /// Treat the body as a template: every {{type option=value}} placeholder
    /// gets a fresh mock value in each event, {{now}} and {{utc-now}} the time
    /// the event is built, {{sequence}} the event's number in the run from 0
    /// (see the list below)
    #[arg(long = "template")]
    pub template: bool,

    /// Print the rendered events instead of sending them; needs no event hub
    /// and reads no config.json
    #[arg(
        long = "dry-run",
        requires = "template",
        conflicts_with_all = [
            "save_config",
            "partition_key",
            "interval_ms",
            "yes",
            "properties",
            "correlation_id",
            "profile"
        ]
    )]
    pub dry_run: bool,
}

/// The most property keys the header names.
const HEADER_KEYS: usize = 5;

/// "none", or the count and the first [`HEADER_KEYS`] keys: "7: a, b, c, d,
/// e and 2 more". Values never show.
fn properties_line(properties: &BTreeMap<String, String>) -> String {
    if properties.is_empty() {
        return "none".to_owned();
    }
    let keys: Vec<&str> = properties
        .keys()
        .take(HEADER_KEYS)
        .map(String::as_str)
        .collect();
    let mut line = format!("{}: {}", properties.len(), keys.join(", "));
    if properties.len() > HEADER_KEYS {
        line.push_str(&format!(" and {} more", properties.len() - HEADER_KEYS));
    }
    line
}

/// The `--app-header` lines for a send run. The body is described by its
/// source and size, never its content.
pub(crate) fn send_header(job: &SendJob) -> Vec<String> {
    let config = &job.config;
    let routing = match job.plan.routing().key() {
        Some(key) => format!("partition key {}", display(key)),
        None => "automatic".to_owned(),
    };
    let pacing = match job.plan.pacing().get() {
        Some(interval) => format!("one event every {} ms", interval.as_millis()),
        None => "batched".to_owned(),
    };
    let mut lines = command_lines("send", &job.home);
    lines.extend([
        format_config_item("Target", target_label(&config.target)),
        format_config_item("Auth", describe_auth(&config.target.auth)),
        item("Data folder", job.paths.base().display()),
        item("Count", job.plan.count()),
        format_config_item("Routing", routing),
        item("Pacing", pacing),
        format_config_item(
            "Body",
            body_line(&job.body_source, job.event.body.len(), &EH_BODY_FLAGS),
        ),
        item("Template", template_line(job.template.as_deref())),
        item(
            "Content type",
            job.event.content_type.as_deref().unwrap_or("none"),
        ),
        item(
            "Correlation id",
            job.event.correlation_id.as_deref().unwrap_or("none"),
        ),
        item("Properties", properties_line(&job.event.properties)),
        item("Save config", job.save_config),
        item(
            "config.json",
            config_source_name(job.config_source, &EH_WORDS),
        ),
    ]);
    lines
}

/// The `--app-header` lines for a dry run.
pub(crate) fn dry_run_header(job: &DryRunJob) -> Vec<String> {
    vec![
        item("Command", "send --dry-run"),
        item("Count", job.count),
        format_config_item(
            "Body",
            body_line(&job.body_source, job.body_len, &EH_BODY_FLAGS),
        ),
        item("Template", template_line(Some(&job.template))),
    ]
}

#[cfg(test)]
mod tests;
