use crate::models::{
    DryRun, Environment, MqttCommand, MqttExportRun, PASSWORD_ENV, PublishJob, ReadJob,
};
use crate::profile_describe::{broker_label, describe};
use crate::settings::{MQTT_BODY_FLAGS, Sources, export_run, publish_command, read_job};
use anyhow::{Result, bail};
use clap::{ArgGroup, Args, CommandFactory, FromArgMatches, Parser, Subcommand, ValueEnum};
use common_capture::pacing::{MAX_SEND_COUNT, MAX_SEND_INTERVAL_MS};
use common_capture_cli::args::{
    BaseDataFolderArg, DiskArgs, ExportFlags, ProfileFlag, TextFilterArgs, TimeFilterArgs, worded,
};
use common_capture_cli::body::{ArgText, body_line, parse_arg_text, template_help, template_line};
use common_capture_cli::home::{LoadedHome, Saving, load_home};
use common_capture_cli::outcome::ConfigSource;
use common_capture_cli::profiles::{ProfileArgs, ProfileCommand, profile_header};
use common_capture_cli::render::{
    command_lines, config_source_name, describe_text_filter, disk_mode_name, display, item,
};
use common_capture_cli::tool::ToolWords;
use common_capture_store::config_file::ConfigLoad;
use common_capture_store::workspace::{ConfigHome, Workspace};
use common_cli::common_tool_args::CommonToolArgs;
use common_cli::header_format::format_config_item;
use common_utils::file_system::get_current_dir;
use common_utils::string_utils::SecretString;
use mqtt_core::config::{MqttConfig, PasswordSource, SensitiveValues, TlsConfig, load_config};
use mqtt_core::connection::Qos;
use mqtt_core::profiles::MQTT_WORKSPACE;
use std::path::PathBuf;
use tracing::info;

/// The words mqtt's shared flags and messages use.
pub(crate) const MQTT_WORDS: ToolWords = ToolWords {
    name: "mqtt",
    read_command: "mqtt read",
    save_flags: "--host HOST [--username NAME]",
    unit: "message",
    time_verb: "received",
    units: "messages",
    data_folder: ".mqtt-data",
    profile_help: "Use the saved profile NAME (its config.json and data folder); with \
                   --save-config, save this run's settings to it, creating it if needed",
};

/// How many times `mqtt publish` publishes the message without `-n`.
const DEFAULT_PUBLISH_COUNT: u64 = 1;

/// The help of `--profile` on `export`, which has no `--save-config`.
const EXPORT_PROFILE_HELP: &str = "Use the saved profile NAME (its config.json and data folder)";

/// mqtt's command line, with the shared flags worded for mqtt.
pub(crate) fn command() -> clap::Command {
    worded(CliArgs::command(), &MQTT_WORDS).mut_subcommand("export", |export| {
        export.mut_arg("profile", |profile| profile.help(EXPORT_PROFILE_HELP))
    })
}

/// Parses the process's command line. On a usage error, `--help`, or `--version`, prints what
/// clap prints and exits as clap does.
fn parse_process_args() -> CliArgs {
    try_parse_from(std::env::args_os()).unwrap_or_else(|error| error.exit())
}

/// Parses `tokens` (the program name first) as mqtt's command line.
///
/// # Errors
/// Fails with clap's error for a usage error, `--help`, or `--version`.
pub(crate) fn try_parse_from<I, T>(tokens: I) -> Result<CliArgs, clap::Error>
where
    I: IntoIterator<Item = T>,
    T: Into<std::ffi::OsString> + Clone,
{
    let mut matches = command().try_get_matches_from(tokens)?;
    CliArgs::from_arg_matches_mut(&mut matches).map_err(|error| error.format(&mut command()))
}

/// MQTT CLI: read a broker's topics into a local archive, export what was read, and publish.
///
/// `read` subscribes to topic filters, stores every message in the data folder's archive, and
/// prints the messages that pass the text filter. `export` writes archived messages to txt,
/// csv, or json files. `publish` sends one message, or a template, a given number of times.
/// Settings come from the flags, or from a saved profile with `--profile`. The shared flags
/// (`--app-header`, `--verbose`, `--log-level`, ...) go before the subcommand: `mqtt
/// --app-header read ...`.
#[derive(Parser, Debug)]
#[command(author, version, about, long_about, arg_required_else_help = true)]
pub(crate) struct CliArgs {
    #[command(subcommand)]
    pub(crate) command: Commands,

    #[command(flatten)]
    pub(crate) common: CommonToolArgs,
}

#[derive(Subcommand, Debug)]
pub(crate) enum Commands {
    /// Subscribe to topic filters, store every message in the local archive, and print them
    #[command(after_help = "Examples:\n  \
        mqtt read                                   (every topic on localhost:1883)\n  \
        mqtt read -H broker.example --tls -u ana -t 'home/+/temp'   (password in MQTT_PASSWORD)\n  \
        mqtt read -t 'home/#' --payload-only | jq .\n  \
        mqtt read --profile home --dump-filter error,timeout\n\n\
        Ctrl-C ends the read. Every message goes to the archive; the text filter chooses the \
        messages that print and go to message files.")]
    Read(Box<ReadArgs>),

    /// Export archived messages to txt, csv, or json files
    #[command(after_help = "Examples:\n  \
        mqtt export\n  \
        mqtt export -f csv --include-metadata false --export-folder out\n  \
        mqtt export -t 'home/+/temp' --between 2026-07-02T00:00:00Z..2026-07-02T23:59:59Z\n\n\
        Timestamps are RFC3339 (2026-07-02T12:34:56Z) or a date (2026-07-02, midnight UTC). \
        The time of a message is the time mqtt received it.")]
    Export(Box<MqttExportArgs>),

    /// Publish one message, or a template, a given number of times
    #[command(after_help = "Examples:\n  \
        mqtt publish -t home/office/temp -m 21.5\n  \
        mqtt publish -H broker.example --tls -t home/office/temp --message-file reading.json\n  \
        mqtt publish -t home/office/temp -m 21.5 --retain\n  \
        mqtt publish -t home/office/temp -m '' --retain        (clears the retained message)\n  \
        mqtt publish -t demo/ping -m ping -n 60 --interval-ms 1000\n  \
        mqtt publish -t demo/x --template --dry-run -n 3 -m '{\"id\": {{sequence}}}'", after_long_help = template_help())]
    Publish(Box<PublishArgs>),

    /// Saved connection profiles in the workspace
    #[command(after_help = "Examples:\n  \
        mqtt profile list\n  \
        mqtt read --profile home --save-config -H broker.example -u ana   (saves it; password in MQTT_PASSWORD)\n  \
        mqtt read --profile home\n\n\
        The workspace is MQTT_WORKSPACE (an absolute folder path), or \
        .rusted-toolbox/mqtt/profiles in your home folder.")]
    Profile(ProfileArgs),
}

/// Where the broker is and how to sign in to it.
#[derive(Args, Debug, Default)]
pub(crate) struct ConnectionArgs {
    /// Broker host name or IP address [default: localhost]
    #[arg(short = 'H', long = "host", value_name = "HOST")]
    pub host: Option<String>,

    /// Broker port [default: 1883, or 8883 with TLS]
    #[arg(
        short = 'p',
        long = "port",
        value_name = "PORT",
        value_parser = clap::value_parser!(u16).range(1..)
    )]
    pub port: Option<u16>,

    /// Connect with TLS and check the broker's certificate against the system's trusted roots
    #[arg(long = "tls")]
    pub tls: bool,

    /// Also trust this CA (PEM, one certificate); implies --tls
    #[arg(long = "ca-file", value_name = "PATH")]
    pub ca_file: Option<String>,

    /// User name [default: anonymous]
    #[arg(short = 'u', long = "username", value_name = "NAME")]
    pub username: Option<String>,

    /// Password; needs a user name. Visible in the process list and shell history: prefer the
    /// MQTT_PASSWORD environment variable, or save it once with --profile NAME --save-config
    #[arg(long = "password", value_name = "SECRET")]
    pub password: Option<SecretString>,

    /// Client id for this run; never saved [default: mqtt plus 16 hex characters, new for each run]
    #[arg(long = "client-id", value_name = "ID")]
    pub client_id: Option<String>,

    /// Save this run's settings to the profile (the password goes to the secrets file of its
    /// data folder, not encrypted), then continue
    #[arg(long = "save-config", requires = "profile")]
    pub save_config: bool,
}

/// The `--qos` values.
#[derive(Clone, Copy, Debug, PartialEq, Eq, ValueEnum)]
pub(crate) enum QosArg {
    #[value(name = "0")]
    Zero,
    #[value(name = "1")]
    One,
    #[value(name = "2")]
    Two,
}

impl From<QosArg> for Qos {
    fn from(qos: QosArg) -> Self {
        match qos {
            QosArg::Zero => Self::AtMostOnce,
            QosArg::One => Self::AtLeastOnce,
            QosArg::Two => Self::ExactlyOnce,
        }
    }
}

/// `mqtt read` arguments.
#[derive(Args, Debug, Default)]
pub(crate) struct ReadArgs {
    #[command(flatten)]
    pub connection: ConnectionArgs,

    #[command(flatten)]
    pub base: BaseDataFolderArg,

    #[command(flatten)]
    pub profile: ProfileFlag,

    /// Topic filter to subscribe to; repeat for several. + matches one level, # every level
    /// below [default: #]
    #[arg(short = 't', long = "topic", value_name = "FILTER")]
    pub topics: Vec<String>,

    /// QoS asked for on every subscription [default: 0]
    #[arg(short = 'q', long = "qos", value_enum, value_name = "QOS")]
    pub qos: Option<QosArg>,

    /// Print the payload alone, without the topic and the tab before it
    #[arg(long = "payload-only")]
    pub payload_only: bool,

    #[command(flatten)]
    pub text: TextFilterArgs,

    #[command(flatten)]
    pub disk: DiskArgs,
}

/// `mqtt export` arguments.
#[derive(Args, Debug, Default)]
pub(crate) struct MqttExportArgs {
    #[command(flatten)]
    pub base: BaseDataFolderArg,

    #[command(flatten)]
    pub profile: ProfileFlag,

    #[command(flatten)]
    pub flags: ExportFlags,

    #[command(flatten)]
    pub text: TextFilterArgs,

    #[command(flatten)]
    pub time: TimeFilterArgs,

    /// Only messages whose topic matches this topic filter [default: every topic]
    #[arg(short = 't', long = "topic", value_name = "FILTER")]
    pub topic: Option<String>,
}

/// `mqtt publish` arguments.
#[derive(Args, Debug)]
#[command(group = ArgGroup::new("message_source").required(true).multiple(false))]
pub(crate) struct PublishArgs {
    #[command(flatten)]
    pub connection: ConnectionArgs,

    #[command(flatten)]
    pub base: BaseDataFolderArg,

    #[command(flatten)]
    pub profile: ProfileFlag,

    /// Topic to publish to; a topic name, without wildcards
    #[arg(short = 't', long = "topic", value_name = "TOPIC")]
    pub topic: String,

    /// The message, sent as UTF-8
    #[arg(
        short = 'm',
        long = "message",
        value_name = "TEXT",
        group = "message_source",
        value_parser = parse_arg_text
    )]
    pub message: Option<ArgText>,

    /// Read the message from a file (sent byte for byte); `-` reads stdin
    #[arg(long = "message-file", value_name = "PATH", group = "message_source")]
    pub message_file: Option<PathBuf>,

    /// How many times to publish the message
    #[arg(
        short = 'n',
        long = "count",
        value_name = "N",
        default_value_t = DEFAULT_PUBLISH_COUNT,
        value_parser = clap::value_parser!(u64).range(1..=MAX_SEND_COUNT)
    )]
    pub count: u64,

    /// Publish one message every MS milliseconds (start to start) instead of as fast as the
    /// broker confirms
    #[arg(
        long = "interval-ms",
        value_name = "MS",
        value_parser = clap::value_parser!(u64).range(1..=MAX_SEND_INTERVAL_MS)
    )]
    pub interval_ms: Option<u64>,

    /// QoS of every publication [default: 1]
    #[arg(short = 'q', long = "qos", value_enum, value_name = "QOS")]
    pub qos: Option<QosArg>,

    /// Ask the broker to keep the message as the topic's retained message; with an empty
    /// message, clear the retained message
    #[arg(long = "retain")]
    pub retain: bool,

    /// Treat the message as a template: every {{type option=value}} placeholder gets a fresh
    /// mock value in each message, {{now}} and {{utc-now}} the time the message is built,
    /// {{sequence}} the message's number in the run from 0 (see the list below)
    #[arg(long = "template")]
    pub template: bool,

    /// Print the rendered messages instead of publishing them; connects to nothing and reads
    /// no profile
    #[arg(
        long = "dry-run",
        requires = "template",
        conflicts_with_all = ["save_config", "interval_ms", "profile", "retain"]
    )]
    pub dry_run: bool,
}

/// Parses the command line, loads the profile's `config.json` when `--profile` names one,
/// merges and validates the settings, and boots logging (printing the header from the merged
/// settings when `--app-header` is set). The profile notice prints to stderr whether or not
/// the merge succeeds.
///
/// # Errors
/// Fails when `MQTT_PASSWORD` is not Unicode, when the profile cannot be found, when its
/// `config.json` cannot be read or is not a valid mqtt config, or when the merged settings are
/// invalid.
pub(crate) async fn initialize() -> Result<MqttCommand> {
    let args = parse_process_args();
    let (notice, resolved) = match Environment::from_process() {
        Ok(environment) => {
            resolve(
                args.command,
                args.common.verbose,
                &environment,
                get_current_dir(),
                locate_workspace,
            )
            .await
        }
        Err(error) => (None, Err(error)),
    };

    match resolved {
        Ok(command) => {
            args.common.app_boot_up(
                env!("CARGO_PKG_NAME"),
                env!("CARGO_PKG_VERSION"),
                true,
                false,
                Some(|| print_header(&command)),
            );
            if let Some(home) = command.profile_home()
                && let Some(name) = home.profile_name()
            {
                info!(profile = %name, dir = %home.dir().display(), "Using profile");
            }
            print_notice(notice.as_deref());
            Ok(command)
        }
        Err(error) => {
            args.common.app_boot_up(
                env!("CARGO_PKG_NAME"),
                env!("CARGO_PKG_VERSION"),
                true,
                false,
                None::<fn()>,
            );
            print_notice(notice.as_deref());
            Err(error)
        }
    }
}

/// mqtt's workspace. It has no older folder to take profiles from, so there is nothing to
/// report beside it.
fn locate_workspace() -> Result<Workspace> {
    Workspace::locate(&MQTT_WORKSPACE).map(|(workspace, _)| workspace)
}

/// Loads the profile's `config.json` when the command names a profile and merges it with the
/// arguments. A run without a profile reads no `config.json`: `current_folder` only anchors
/// its data folder. Returns the profile notice (when there is one to show) alongside the
/// result.
pub(crate) async fn resolve(
    command: Commands,
    verbose: bool,
    environment: &Environment,
    current_folder: PathBuf,
    locate: impl FnOnce() -> Result<Workspace>,
) -> (Option<String>, Result<MqttCommand>) {
    match command {
        Commands::Read(args) => {
            let loaded = home_for(
                &args.profile,
                saving(args.connection.save_config),
                current_folder.clone(),
                locate,
            )
            .await;
            with_home(loaded, |home, recalled, source| {
                let sources = Sources {
                    recalled,
                    environment,
                    current_folder: &current_folder,
                };
                read_job(*args, sources, verbose, home, source)
                    .map(|job| MqttCommand::Read(Box::new(job)))
            })
        }
        Commands::Export(args) => {
            let loaded = home_for(&args.profile, Saving::NotOffered, current_folder, locate).await;
            with_home(loaded, |home, recalled, source| {
                export_run(*args, recalled, home, source)
                    .map(|run| MqttCommand::Export(Box::new(run)))
            })
        }
        Commands::Publish(args) => {
            let loaded = home_for(
                &args.profile,
                saving(args.connection.save_config),
                current_folder.clone(),
                locate,
            )
            .await;
            with_home(loaded, |home, recalled, source| {
                let sources = Sources {
                    recalled,
                    environment,
                    current_folder: &current_folder,
                };
                publish_command(*args, sources, home, source)
            })
        }
        Commands::Profile(args) => match args.command {
            ProfileCommand::List => (None, locate().map(MqttCommand::ProfileList)),
        },
    }
}

fn saving(save_config: bool) -> Saving {
    if save_config { Saving::Yes } else { Saving::No }
}

/// The run's home: the profile `--profile` names, else `current_folder`, whose `config.json`
/// is never read.
async fn home_for(
    profile: &ProfileFlag,
    saving: Saving,
    current_folder: PathBuf,
    locate: impl FnOnce() -> Result<Workspace>,
) -> Result<LoadedHome<MqttConfig>> {
    load_home(
        profile.profile.as_deref(),
        saving,
        false,
        current_folder,
        locate,
        load_profile_config,
        &MQTT_WORDS,
    )
    .await
}

/// Reads the `config.json` of a profile home.
///
/// # Errors
/// Fails as [`load_config`] does, and for a home that is not a profile: mqtt keeps settings
/// only in profiles.
pub(crate) async fn load_profile_config(home: &ConfigHome) -> Result<ConfigLoad<MqttConfig>> {
    match home {
        ConfigHome::Profile(profile) => load_config(profile).await,
        ConfigHome::CurrentFolder(_) => {
            bail!("mqtt reads a config.json only from a profile (--profile NAME)")
        }
    }
}

/// The profile notice and the command `build` makes from a loaded home.
fn with_home(
    loaded: Result<LoadedHome<MqttConfig>>,
    build: impl FnOnce(ConfigHome, Option<&MqttConfig>, ConfigSource) -> Result<MqttCommand>,
) -> (Option<String>, Result<MqttCommand>) {
    match loaded {
        Ok((home, recalled, source)) => (
            profile_notice(source, recalled.as_ref(), &home),
            build(home, recalled.as_ref(), source),
        ),
        Err(error) => (None, Err(error)),
    }
}

fn print_notice(notice: Option<&str>) {
    if let Some(notice) = notice {
        eprintln!("{notice}");
    }
}

/// The stderr line saying what a profile's `config.json` contributed: the broker, how it signs
/// in, and the folders as resolved inside the profile folder.
pub(crate) fn profile_notice(
    source: ConfigSource,
    recalled: Option<&MqttConfig>,
    home: &ConfigHome,
) -> Option<String> {
    let settings = recalled.map(describe);
    common_capture_cli::render::config_notice(
        source,
        settings.as_deref(),
        recalled.map(|config| &config.storage),
        home,
        &MQTT_WORDS,
    )
}

/// Prints the tool's runtime configuration under `--app-header`. The password and the message
/// never appear.
fn print_header(command: &MqttCommand) {
    let lines = match command {
        MqttCommand::Read(job) => read_header(job),
        MqttCommand::Export(run) => export_header(run),
        MqttCommand::Publish(job) => publish_header(job),
        MqttCommand::DryRun(run) => dry_run_header(run),
        MqttCommand::ProfileList(workspace) => profile_header(workspace),
    };
    for line in lines {
        println!("{line}");
    }
}

/// The header's "TLS" value.
fn tls_line(tls: &TlsConfig) -> String {
    match tls {
        TlsConfig::Off => "off".to_owned(),
        TlsConfig::SystemRoots => "on (system roots)".to_owned(),
        TlsConfig::CaFile { path } => {
            format!("on (system roots and CA file {})", display(path))
        }
    }
}

/// The header's "Auth" value: who signs in and where the password comes from, never the
/// password.
pub(crate) fn auth_line(config: &MqttConfig, given: &SensitiveValues) -> String {
    let Some(username) = &config.target.auth.username else {
        return "anonymous".to_owned();
    };
    let user = format!("user {}", display(username));
    let source = match &given.password {
        Some((_, PasswordSource::Flag)) => "--password",
        Some((_, PasswordSource::Environment)) => PASSWORD_ENV,
        Some((_, PasswordSource::Typed)) => "a password field",
        None if config.needs_stored_secret(given) => "the secrets file",
        None => return user,
    };
    format!("{user}, password from {source}")
}

/// The header lines that name the connection: the broker, TLS, who signs in, and the client
/// id.
fn connection_lines(
    config: &MqttConfig,
    given: &SensitiveValues,
    client_id: Option<&str>,
) -> [String; 4] {
    [
        format_config_item("Broker", broker_label(&config.target)),
        format_config_item("TLS", tls_line(&config.target.tls)),
        format_config_item("Auth", auth_line(config, given)),
        item("Client id", client_id.unwrap_or("generated per run")),
    ]
}

/// The header's `config.json` line, which only a run with a profile has.
fn config_line(home: &ConfigHome, source: ConfigSource) -> Option<String> {
    home.profile_name()
        .map(|_| item("config.json", config_source_name(source, &MQTT_WORDS)))
}

pub(crate) fn read_header(job: &ReadJob) -> Vec<String> {
    let config = &job.config;
    let disk_write = &config.storage.disk_write;
    let output = if job.payload_only {
        "payload only"
    } else {
        "topic and payload"
    };
    let mut lines = command_lines("read", &job.home);
    lines.extend(connection_lines(
        config,
        &job.given,
        job.client_id.as_deref(),
    ));
    lines.extend([
        item("Topics", config.read.topics.join(", ")),
        item("QoS", config.read.qos),
        format_config_item(
            "Text filter",
            describe_text_filter(config.read.filters.text.as_ref()),
        ),
        item("Output", output),
        item("Data folder", job.paths.base().display()),
        item("Disk mode", disk_mode_name(disk_write.mode)),
        item(
            "Dump folder",
            job.paths
                .inbound_dir(&disk_write.received_msg_path)
                .display(),
        ),
        item("Dump content only", disk_write.content_only),
        item("Save config", job.save_config),
    ]);
    lines.extend(config_line(&job.home, job.config_source));
    lines
}

/// The `--app-header` lines for a publish run. The message is described by its source and
/// size, never its content.
pub(crate) fn publish_header(job: &PublishJob) -> Vec<String> {
    let interval = match job.pacing.get() {
        Some(interval) => format!("one message every {} ms", interval.as_millis()),
        None => "as fast as the broker confirms".to_owned(),
    };
    let mut lines = command_lines("publish", &job.home);
    lines.extend(connection_lines(
        &job.config,
        &job.given,
        job.client_id.as_deref(),
    ));
    lines.extend([
        item("Topic", job.topic.as_str()),
        item("QoS", job.qos.level()),
        item("Retain", job.retain),
        format_config_item(
            "Message",
            body_line(&job.body_source, job.message_len, &MQTT_BODY_FLAGS),
        ),
        item("Count", job.count),
        item("Interval", interval),
        item("Template", &job.template_line),
        item("Data folder", job.paths.base().display()),
        item("Save config", job.save_config),
    ]);
    lines.extend(config_line(&job.home, job.config_source));
    lines
}

/// The `--app-header` lines for a dry run.
pub(crate) fn dry_run_header(run: &DryRun) -> Vec<String> {
    let job = &run.job;
    vec![
        item("Command", "publish --dry-run"),
        item("Topic", run.topic.as_str()),
        format_config_item(
            "Message",
            body_line(&job.body_source, job.body_len, &MQTT_BODY_FLAGS),
        ),
        item("Count", job.count),
        item("Template", template_line(Some(&job.template))),
    ]
}

/// The `--app-header` lines for `export`: the shared lines, the topic filter, and what
/// happened to the profile's `config.json`.
pub(crate) fn export_header(run: &MqttExportRun) -> Vec<String> {
    let topic = run
        .topic
        .as_ref()
        .map_or("every topic", |filter| filter.as_str());
    let mut lines = common_capture_cli::render::export_header(&run.job);
    lines.push(item("Topic filter", topic));
    lines.extend(config_line(&run.job.home, run.job.config_source));
    lines
}

#[cfg(test)]
mod tests;
