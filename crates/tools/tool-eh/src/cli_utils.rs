use crate::interactive::{self, Start};
use crate::models::{EhCommand, Environment, ReadJob};
use crate::progress::{describe_auth, target_label};
use crate::send_cli::{EH_BODY_FLAGS, MAX_BODY_BYTES, SendArgs, dry_run_header, send_header};
use crate::settings::{read_job, send_job};
use anyhow::Result;
use clap::{Args, CommandFactory, FromArgMatches, Parser, Subcommand, ValueEnum};
use common_capture_cli::args::{
    BaseDataFolderArg, DiskArgs, ExportFlags, ProfileFlag, TextFilterArgs, TimeFilterArgs, worded,
};
use common_capture_cli::body::{compile_template, load_body, template_help};
use common_capture_cli::dry_run::DryRunJob;
use common_capture_cli::export::ExportJob;
use common_capture_cli::home::{LoadedHome, Saving, load_home};
use common_capture_cli::outcome::ConfigSource;
use common_capture_cli::profiles::{ProfileArgs, ProfileCommand, profile_header};
use common_capture_cli::render::{
    command_lines, config_source_name, describe_text_filter, describe_time_filter, disk_mode_name,
    display, item,
};
use common_capture_cli::settings::export_job;
use common_capture_cli::tool::ToolWords;
use common_capture_store::workspace::{ConfigHome, ProfilesAdoption, Workspace};
use common_cli::common_tool_args::CommonToolArgs;
use common_cli::header_format::format_config_item;
use common_utils::file_system::get_current_dir;
use common_utils::string_utils::SecretString;
use eh_persistence::EH_WORKSPACE;
use eh_persistence::config::{ToolConfig, load_config};
use std::sync::Arc;
use tracing::info;

/// The words eh's shared flags and messages use.
pub(crate) const EH_WORDS: ToolWords = ToolWords {
    name: "eh",
    read_command: "eh read",
    save_flags: "<target flags>",
    unit: "event",
    time_verb: "enqueued",
    units: "events",
    data_folder: ".eh-data",
    profile_help: "Use the saved profile NAME (its config.json and data folder) instead of this \
                   folder's config.json; with --save-config, save to it, creating it if needed",
};

/// The help of `--profile` on `export`, which has no `--save-config`.
const EXPORT_PROFILE_HELP: &str = "Use the saved profile NAME (its config.json and data folder) \
                                   instead of this folder's config.json";

/// eh's command line, with the shared flags worded for eh.
pub(crate) fn command() -> clap::Command {
    worded(CliArgs::command(), &EH_WORDS).mut_subcommand("export", |export| {
        export.mut_arg("profile", |profile| profile.help(EXPORT_PROFILE_HELP))
    })
}

/// Parses the process's command line. On a usage error, `--help`, or
/// `--version`, prints what clap prints and exits as clap does.
pub(crate) fn parse_process_args() -> CliArgs {
    try_parse_from(std::env::args_os()).unwrap_or_else(|error| error.exit())
}

/// Parses `tokens` (the program name first) as eh's command line.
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

/// Azure Event Hubs CLI: captures events into a local archive, exports them,
/// and sends test events.
///
/// `read` captures events from an event hub into the data folder's archive
/// (optionally writing message files as it goes), `export` writes archived
/// events to txt, csv, or json files, and `send` publishes one body a given
/// number of times. The shared flags
/// (`--app-header`, `--verbose`, `--log-level`, ...) go before the
/// subcommand: `eh --verbose read ...`.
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
    /// Capture events from an event hub into the local archive
    #[command(after_help = "Examples:\n  \
        eh read -e orders                (connection string in EH_CONNECTION_STRING)\n  \
        eh read --auth developer --namespace my-ns.servicebus.windows.net -e orders -g 'my-group'\n  \
        eh read --auth developer --keyvault-url https://my-vault.vault.azure.net --keyvault-secret eh-orders\n  \
        eh --verbose read --newer-than 2026-07-02T12:00:00Z --dump-filter error,timeout\n\n\
        Timestamps are RFC3339 (2026-07-02T12:34:56Z) or a date (2026-07-02, midnight UTC).")]
    Read(Box<ReadArgs>),

    /// Export archived events to txt, csv, or json files
    #[command(after_help = "Examples:\n  \
        eh export\n  \
        eh export -f csv --include-metadata false --export-folder out\n  \
        eh export --between 2026-07-02T00:00:00Z..2026-07-02T23:59:59Z --filter-regex 'order-\\d+'")]
    Export(Box<ExportArgs>),

    /// Send test events to an event hub
    #[command(after_help = "Examples:\n  \
        eh send -e orders --body '{\"orderId\": 1}' --content-type application/json\n  \
        eh send --body-file order.json -n 500\n  \
        eh send --body-file - --partition-key customer-17 < event.json\n  \
        eh send -e orders --body ping -n 600 --interval-ms 1000\n  \
        eh send --template --dry-run -n 3 --body '{\"id\": {{random.integer min=1 max=999}}}'\n\n\
        A target recalled from config.json must be named again with --namespace and -e, or \
        confirmed with --yes.", after_long_help = template_help())]
    Send(Box<SendArgs>),

    /// Saved connection profiles in the workspace
    #[command(after_help = "Examples:\n  \
        eh profile list\n  \
        eh read --profile orders-dev --save-config -e orders   (saves it; string in EH_CONNECTION_STRING)\n  \
        eh read --profile orders-dev\n\n\
        The workspace is EH_WORKSPACE (an absolute folder path), or .rusted-toolbox/eh/profiles \
        in your home folder.")]
    Profile(ProfileArgs),
}

/// Where the event hub is and how to authenticate to it.
#[derive(Args, Debug, Default)]
pub(crate) struct TargetArgs {
    /// Event hub connection string. Visible in the process list and shell
    /// history: prefer the EH_CONNECTION_STRING environment variable, or pass
    /// it once with --save-config. E.g.
    /// 'Endpoint=sb://my-ns.servicebus.windows.net/;SharedAccessKeyName=my-policy;SharedAccessKey=...;EntityPath=orders'
    #[arg(short = 's', long = "connection-string", value_name = "STRING")]
    pub connection_string: Option<SecretString>,

    /// Fully qualified namespace, e.g. my-ns.servicebus.windows.net
    #[arg(long = "namespace", value_name = "FQNS")]
    pub namespace: Option<String>,

    /// Event hub name, e.g. orders
    #[arg(short = 'e', long = "entity-path", value_name = "NAME")]
    pub event_hub: Option<String>,

    /// Authentication method; with --keyvault-url it is the credential used
    /// for the vault
    #[arg(long = "auth", value_enum, value_name = "METHOD")]
    pub auth: Option<AuthArg>,

    /// Directory (tenant) ID of the service principal's app registration
    /// (--auth client-secret); the secret comes from EH_CLIENT_SECRET or the
    /// saved secrets
    #[arg(long = "tenant-id", value_name = "ID")]
    pub tenant_id: Option<String>,

    /// Application (client) ID of the service principal's app registration
    /// (--auth client-secret)
    #[arg(long = "client-id", value_name = "ID")]
    pub client_id: Option<String>,

    /// Key Vault holding the connection string, e.g.
    /// https://my-vault.vault.azure.net
    #[arg(long = "keyvault-url", value_name = "URL")]
    pub keyvault_url: Option<String>,

    /// Name of the Key Vault secret holding the connection string, e.g.
    /// eh-orders
    #[arg(long = "keyvault-secret", value_name = "NAME")]
    pub keyvault_secret: Option<String>,

    /// Save this run's settings to config.json (secrets go to the data
    /// folder's secrets file, not encrypted), then continue
    #[arg(long = "save-config")]
    pub save_config: bool,
}

impl TargetArgs {
    /// Whether any flag that selects the auth method was given.
    pub(crate) fn has_auth_flags(&self) -> bool {
        self.connection_string.is_some()
            || self.auth.is_some()
            || self.keyvault_url.is_some()
            || self.keyvault_secret.is_some()
            || self.tenant_id.is_some()
            || self.client_id.is_some()
    }
}

/// The authentication method named by `--auth`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, ValueEnum)]
pub(crate) enum AuthArg {
    ConnectionString,
    /// The local developer tools (Azure CLI, Azure Developer CLI)
    Developer,
    /// The system-assigned managed identity
    ManagedIdentity,
    /// A service principal: --tenant-id, --client-id, and EH_CLIENT_SECRET
    ClientSecret,
}

impl AuthArg {
    pub(crate) fn flag_value(self) -> &'static str {
        match self {
            Self::ConnectionString => "connection-string",
            Self::Developer => "developer",
            Self::ManagedIdentity => "managed-identity",
            Self::ClientSecret => "client-secret",
        }
    }
}

/// The data folder and which `config.json` to read.
#[derive(Args, Debug, Default)]
pub(crate) struct DataArgs {
    #[command(flatten)]
    pub base: BaseDataFolderArg,

    /// Ignore config.json in the current folder
    #[arg(long = "no-config", conflicts_with = "profile")]
    pub no_config: bool,

    #[command(flatten)]
    pub profile: ProfileFlag,
}

/// `eh read` arguments.
#[derive(Args, Debug, Default)]
pub(crate) struct ReadArgs {
    #[command(flatten)]
    pub target: TargetArgs,

    #[command(flatten)]
    pub data: DataArgs,

    /// Consumer group, e.g. eh-local [default: $Default]
    #[arg(short = 'g', long = "consumer-group", value_name = "NAME")]
    pub consumer_group: Option<String>,

    /// Partition to read; repeat for several [default: all]
    #[arg(short = 'p', long = "partition", value_name = "ID")]
    pub partitions: Vec<String>,

    /// Start from the time filter or the earliest event instead of the stored
    /// checkpoint, and store every event again
    #[arg(short = 'i', long = "ignore-checkpoint")]
    pub ignore_checkpoint: bool,

    /// Seconds between progress updates [default: 1]
    #[arg(
        long = "feedback-interval",
        value_name = "SECONDS",
        value_parser = clap::value_parser!(u64).range(1..)
    )]
    pub feedback_interval: Option<u64>,

    #[command(flatten)]
    pub text: TextFilterArgs,

    #[command(flatten)]
    pub time: TimeFilterArgs,

    #[command(flatten)]
    pub disk: DiskArgs,
}

/// `eh export` arguments.
#[derive(Args, Debug, Default)]
pub(crate) struct ExportArgs {
    #[command(flatten)]
    pub data: DataArgs,

    #[command(flatten)]
    pub flags: ExportFlags,

    #[command(flatten)]
    pub text: TextFilterArgs,

    #[command(flatten)]
    pub time: TimeFilterArgs,
}

/// Parses the command line (for a bare `eh` in a terminal, the one the menu
/// builds), loads `config.json` (from the current folder or a profile),
/// merges and validates the settings, and boots logging (printing the header
/// from the merged settings when `--app-header` is set). The config notice
/// prints to stderr whether or not the merge succeeds. A menu that ends
/// without a run returns that ending.
///
/// # Errors
/// Fails when the menu fails, when an environment variable is not Unicode,
/// when the profile cannot be found, when `config.json` cannot be read or is
/// an invalid eh config, or when the merged settings are invalid.
pub async fn initialize() -> Result<Start<EhCommand>> {
    let (args, menu_adoption) = match interactive::command_line().await? {
        Start::Run(run) => run,
        Start::Cancelled => return Ok(Start::Cancelled),
        Start::Interrupted => return Ok(Start::Interrupted),
    };
    let mut command_adoption = None;
    let (notice, resolved) =
        resolve(args.command, args.common.verbose, &mut command_adoption).await;
    let adoption = ProfilesAdoption::to_report(menu_adoption, command_adoption);

    match resolved {
        Ok(command) => {
            args.common.app_boot_up(
                env!("CARGO_PKG_NAME"),
                env!("CARGO_PKG_VERSION"),
                true,
                false,
                Some(|| print_header(&command)),
            );
            report_adoption(adoption.as_ref());
            if let Some(home) = command.home()
                && let Some(name) = home.profile_name()
            {
                info!(profile = %name, dir = %home.dir().display(), "Using profile");
            }
            print_notice(notice.as_deref());
            Ok(Start::Run(command))
        }
        Err(error) => {
            args.common.app_boot_up(
                env!("CARGO_PKG_NAME"),
                env!("CARGO_PKG_VERSION"),
                true,
                false,
                None::<fn()>,
            );
            report_adoption(adoption.as_ref());
            print_notice(notice.as_deref());
            Err(error)
        }
    }
}

/// Logs what became of profiles in eh's old workspace folder, when the workspace was located.
pub(crate) fn report_adoption(adoption: Option<&ProfilesAdoption>) {
    if let Some(adoption) = adoption {
        adoption.report();
    }
}

/// `locate`, keeping the adoption it found in `found`, for a caller that takes a workspace
/// alone.
pub(crate) fn keeping_adoption<'a>(
    locate: impl FnOnce() -> Result<(Workspace, Option<ProfilesAdoption>)> + 'a,
    found: &'a mut Option<ProfilesAdoption>,
) -> impl FnOnce() -> Result<Workspace> + 'a {
    move || {
        let (workspace, adoption) = locate()?;
        *found = adoption;
        Ok(workspace)
    }
}

/// Loads `config.json` and merges it with the arguments. Returns the config
/// notice (when there is one to show) alongside the result; when the workspace was located,
/// what became of profiles in its old folder is left in `adoption`.
async fn resolve(
    command: Commands,
    verbose: bool,
    adoption: &mut Option<ProfilesAdoption>,
) -> (Option<String>, Result<EhCommand>) {
    let environment = match Environment::from_process() {
        Ok(environment) => environment,
        Err(error) => return (None, Err(error)),
    };
    match command {
        Commands::Read(args) => {
            let loaded = home_for(
                &args.data,
                saving(args.target.save_config),
                !args.data.no_config,
                adoption,
            )
            .await;
            with_home(loaded, |home, recalled, source| {
                read_job(*args, recalled, &environment, verbose, home, source)
                    .map(|job| EhCommand::Read(Box::new(job)))
            })
        }
        Commands::Export(args) => {
            let loaded = home_for(
                &args.data,
                Saving::NotOffered,
                !args.data.no_config,
                adoption,
            )
            .await;
            with_home(loaded, |home, recalled, source| {
                let args = *args;
                export_job(
                    args.data.base.base_data_folder,
                    args.flags,
                    &args.text,
                    &args.time,
                    recalled.map(|config| &config.storage),
                    home,
                    source,
                )
                .map(|job| EhCommand::Export(Box::new(job)))
            })
        }
        Commands::Send(args) => {
            // A dry run resolves no target, so it never reads config.json.
            let read_config = !(args.data.no_config || args.dry_run);
            let loaded = home_for(
                &args.data,
                saving(args.target.save_config),
                read_config,
                adoption,
            )
            .await;
            with_home(loaded, |home, recalled, source| {
                send_command(*args, recalled, &environment, home, source)
            })
        }
        Commands::Profile(args) => match args.command {
            ProfileCommand::List => (
                None,
                keeping_adoption(|| Workspace::locate(&EH_WORKSPACE), adoption)()
                    .map(EhCommand::ProfileList),
            ),
        },
    }
}

fn saving(save_config: bool) -> Saving {
    if save_config { Saving::Yes } else { Saving::No }
}

/// The run's config home in the process's current folder or workspace. When the workspace is
/// located, what became of profiles in its old folder is left in `adoption`.
async fn home_for(
    data: &DataArgs,
    saving: Saving,
    read_config: bool,
    adoption: &mut Option<ProfilesAdoption>,
) -> Result<LoadedHome<ToolConfig>> {
    load_home(
        data.profile.profile.as_deref(),
        saving,
        read_config,
        get_current_dir(),
        keeping_adoption(|| Workspace::locate(&EH_WORKSPACE), adoption),
        async |home: &ConfigHome| load_config(home.dir()).await,
        &EH_WORDS,
    )
    .await
}

/// The config notice and the command `build` makes from a loaded home.
fn with_home(
    loaded: Result<LoadedHome<ToolConfig>>,
    build: impl FnOnce(ConfigHome, Option<&ToolConfig>, ConfigSource) -> Result<EhCommand>,
) -> (Option<String>, Result<EhCommand>) {
    match loaded {
        Ok((home, recalled, source)) => (
            config_notice(source, recalled.as_ref(), &home),
            build(home, recalled.as_ref(), source),
        ),
        Err(error) => (None, Err(error)),
    }
}

/// Loads the body, compiles it under `--template`, and builds the send or
/// the dry run. A body or template error returns before any target is
/// resolved.
fn send_command(
    args: SendArgs,
    recalled: Option<&ToolConfig>,
    environment: &Environment,
    home: ConfigHome,
    source: ConfigSource,
) -> Result<EhCommand> {
    let body = load_body(
        args.body.as_ref(),
        args.body_file.as_deref(),
        MAX_BODY_BYTES,
        &EH_BODY_FLAGS,
    )?;
    let template = if args.template {
        Some(Arc::new(compile_template(&body.0)?))
    } else {
        None
    };
    match (args.dry_run, template) {
        (true, Some(template)) => Ok(EhCommand::DryRun(Box::new(DryRunJob {
            template,
            count: args.count,
            body_len: body.0.len(),
            body_source: body.1,
        }))),
        (true, None) => anyhow::bail!("--dry-run needs --template"),
        (false, template) => send_job(args, body, template, recalled, environment, home, source)
            .map(|job| EhCommand::Send(Box::new(job))),
    }
}

fn print_notice(notice: Option<&str>) {
    if let Some(notice) = notice {
        eprintln!("{notice}");
    }
}

/// The stderr line saying what `config.json` contributed. A recalled config
/// is shown in full (target and folders) because a cloned repository can
/// ship one. A profile's line names the profile and its data folder as
/// resolved inside the profile folder.
pub(crate) fn config_notice(
    source: ConfigSource,
    recalled: Option<&ToolConfig>,
    home: &ConfigHome,
) -> Option<String> {
    let settings = recalled.map(|config| {
        format!(
            "{}, auth {}, consumer group {}",
            target_label(&config.target),
            describe_auth(&config.target.auth),
            display(&config.target.consumer_group),
        )
    });
    common_capture_cli::render::config_notice(
        source,
        settings.as_deref(),
        recalled.map(|config| &config.storage),
        home,
        &EH_WORDS,
    )
}

/// Prints the tool's runtime configuration under `--app-header`. Secrets
/// never appear: the auth line names the method only.
fn print_header(command: &EhCommand) {
    let lines = match command {
        EhCommand::Read(job) => read_header(job),
        EhCommand::Export(job) => export_header(job),
        EhCommand::Send(job) => send_header(job),
        EhCommand::DryRun(job) => dry_run_header(job),
        EhCommand::ProfileList(workspace) => profile_header(workspace),
    };
    for line in lines {
        println!("{line}");
    }
}

pub(crate) fn read_header(job: &ReadJob) -> Vec<String> {
    let config = &job.config;
    let capture = &config.capture;
    let disk_write = &config.storage.disk_write;
    let partitions = match &capture.partitions {
        Some(partitions) => partitions.join(", "),
        None => "all".to_owned(),
    };
    let mut lines = command_lines("read", &job.home);
    lines.extend([
        format_config_item("Target", target_label(&config.target)),
        format_config_item("Auth", describe_auth(&config.target.auth)),
        item("Consumer group", &config.target.consumer_group),
        item("Partitions", partitions),
        item("Ignore checkpoint", capture.ignore_checkpoint),
        item(
            "Feedback interval",
            format!("{} s", capture.feedback_interval_secs),
        ),
        format_config_item(
            "Time filter",
            describe_time_filter(capture.filters.time.as_ref()),
        ),
        format_config_item(
            "Text filter",
            describe_text_filter(capture.filters.text.as_ref()),
        ),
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
        item(
            "config.json",
            config_source_name(job.config_source, &EH_WORDS),
        ),
    ]);
    lines
}

/// The `--app-header` lines for `export`: the shared lines, then what
/// happened to `config.json`.
pub(crate) fn export_header(job: &ExportJob) -> Vec<String> {
    let mut lines = common_capture_cli::render::export_header(job);
    lines.push(item(
        "config.json",
        config_source_name(job.config_source, &EH_WORDS),
    ));
    lines
}

#[cfg(test)]
mod tests;
