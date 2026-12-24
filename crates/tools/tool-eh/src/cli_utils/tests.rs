use super::*;
use clap::error::ErrorKind;
use common_capture::filters::TextFilter;
use common_capture_cli::args::{DiskModeArg, FormatArg};
use common_capture_store::config_file::StoredSecret;
use common_capture_store::paths::DataPaths;
use common_capture_store::workspace::{ProfileName, Workspace};
use eh_core::connection::DEFAULT_CONSUMER_GROUP;
use eh_persistence::config::{
    AuthMethodConfig, CredentialKindConfig, SensitiveValues, TargetConfig,
};
use std::path::{Path, PathBuf};

fn parse(argv: &[&str]) -> CliArgs {
    try_parse_from(argv).unwrap()
}

fn parse_error(argv: &[&str]) -> ErrorKind {
    try_parse_from(argv).unwrap_err().kind()
}

fn read_args(argv: &[&str]) -> ReadArgs {
    match parse(argv).command {
        Commands::Read(args) => *args,
        Commands::Export(_) | Commands::Send(_) | Commands::Profile(_) => {
            panic!("expected the read subcommand")
        }
    }
}

fn export_args(argv: &[&str]) -> ExportArgs {
    match parse(argv).command {
        Commands::Export(args) => *args,
        Commands::Read(_) | Commands::Send(_) | Commands::Profile(_) => {
            panic!("expected the export subcommand")
        }
    }
}

fn send_args(argv: &[&str]) -> SendArgs {
    match parse(argv).command {
        Commands::Send(args) => *args,
        Commands::Read(_) | Commands::Export(_) | Commands::Profile(_) => {
            panic!("expected the send subcommand")
        }
    }
}

fn here() -> ConfigHome {
    ConfigHome::CurrentFolder(PathBuf::from("."))
}

/// A profile home named `name` under the workspace `root`, as the workspace
/// finds it.
async fn profile_home(root: &Path, name: &str) -> ConfigHome {
    let profile = Workspace::at(root.to_owned())
        .profile(&ProfileName::parse(name).unwrap())
        .await
        .unwrap();
    ConfigHome::Profile(profile)
}

const HOSTILE: &str = "orders\r\u{1b}]52;c;cHduZWQ=\u{7}";

fn hostile_config() -> ToolConfig {
    let mut config = ToolConfig::new(TargetConfig {
        namespace: Some(HOSTILE.to_owned()),
        event_hub: Some("orders".to_owned()),
        consumer_group: DEFAULT_CONSUMER_GROUP.to_owned(),
        auth: AuthMethodConfig::Credential {
            credential: CredentialKindConfig::DeveloperTools,
        },
    });
    config.storage.base_data_folder = HOSTILE.to_owned();
    config
}

fn assert_escaped(rendered: &str) {
    assert!(!rendered.contains('\u{1b}'), "{rendered:?}");
    assert!(!rendered.contains('\r'), "{rendered:?}");
    assert!(!rendered.contains('\u{7}'), "{rendered:?}");
    assert!(rendered.contains("\\u{1b}"), "{rendered:?}");
}

/// What clap prints for `argv`: the help text or the usage error, laid out
/// for a width of 100 columns whatever the terminal is.
fn printed(argv: &[&str]) -> String {
    command()
        .term_width(100)
        .try_get_matches_from(argv)
        .unwrap_err()
        .render()
        .to_string()
}

/// The words of `text` in order. A workspace build turns on clap's wrapping
/// of long help lines and a build of eh alone does not, so the snapshots are
/// compared by their words: every flag, value, and sentence, in order,
/// without the line breaks.
fn words(text: &str) -> Vec<&str> {
    text.split_whitespace().collect()
}

#[rstest::rstest]
#[case::eh_long(&["eh", "--help"], include_str!("../../tests/help/eh.long.txt"))]
#[case::eh_short(&["eh", "-h"], include_str!("../../tests/help/eh.short.txt"))]
#[case::read_long(&["eh", "read", "--help"], include_str!("../../tests/help/read.long.txt"))]
#[case::read_short(&["eh", "read", "-h"], include_str!("../../tests/help/read.short.txt"))]
#[case::export_long(&["eh", "export", "--help"], include_str!("../../tests/help/export.txt"))]
#[case::export_short(&["eh", "export", "-h"], include_str!("../../tests/help/export.txt"))]
#[case::send_long(&["eh", "send", "--help"], include_str!("../../tests/help/send.long.txt"))]
#[case::send_short(&["eh", "send", "-h"], include_str!("../../tests/help/send.short.txt"))]
#[case::profile_long(&["eh", "profile", "--help"], include_str!("../../tests/help/profile.txt"))]
#[case::profile_short(&["eh", "profile", "-h"], include_str!("../../tests/help/profile.txt"))]
#[case::profile_list_long(
    &["eh", "profile", "list", "--help"],
    include_str!("../../tests/help/profile_list.txt")
)]
#[case::profile_list_short(
    &["eh", "profile", "list", "-h"],
    include_str!("../../tests/help/profile_list.txt")
)]
fn help_text_matches_its_snapshot(#[case] argv: &[&str], #[case] expected: &str) {
    assert_eq!(words(&printed(argv)), words(expected));
}

#[rstest::rstest]
#[case::profile_then_data_folder(
    &["eh", "read", "--profile", "p", "-b", "x"],
    include_str!("../../tests/help/conflict_profile_then_data_folder.txt")
)]
#[case::data_folder_then_profile(
    &["eh", "read", "-b", "x", "--profile", "p"],
    include_str!("../../tests/help/conflict_data_folder_then_profile.txt")
)]
#[case::profile_then_no_config(
    &["eh", "export", "--profile", "p", "--no-config"],
    include_str!("../../tests/help/conflict_profile_then_no_config.txt")
)]
#[case::no_config_then_profile(
    &["eh", "export", "--no-config", "--profile", "p"],
    include_str!("../../tests/help/conflict_no_config_then_profile.txt")
)]
fn a_profile_conflict_error_matches_its_snapshot(#[case] argv: &[&str], #[case] expected: &str) {
    assert_eq!(words(&printed(argv)), words(expected));
}

#[test]
fn cli_definition_has_no_conflicting_flags() {
    command().debug_assert();
}

#[test]
fn bare_invocation_shows_help() {
    assert_eq!(
        parse_error(&["eh"]),
        ErrorKind::DisplayHelpOnMissingArgumentOrSubcommand
    );
}

#[test]
fn shared_flags_go_before_the_subcommand() {
    let args = parse(&["eh", "--verbose", "--app-header", "read"]);

    assert!(args.common.verbose);
    assert!(args.common.app_header);
}

#[test]
fn shared_flags_after_the_subcommand_are_a_usage_error() {
    assert_eq!(
        parse_error(&["eh", "read", "--verbose"]),
        ErrorKind::UnknownArgument
    );
}

#[test]
fn read_flags_land_in_their_fields() {
    let args = read_args(&[
        "eh",
        "read",
        "-s",
        "Endpoint=sb://x/;SharedAccessKey=k",
        "-e",
        "orders",
        "-g",
        "group",
        "-b",
        "data",
        "-p",
        "0",
        "-p",
        "2",
        "-i",
        "--feedback-interval",
        "3",
        "--dump-filter",
        "a,b",
        "--newer-than",
        "2026-07-02",
        "--disk-mode",
        "at-end",
        "-r",
        "dumps",
        "--dump-content-only",
        "--save-config",
    ]);

    assert_eq!(
        args.target.connection_string.unwrap().expose(),
        "Endpoint=sb://x/;SharedAccessKey=k"
    );
    assert_eq!(args.target.event_hub.as_deref(), Some("orders"));
    assert_eq!(args.consumer_group.as_deref(), Some("group"));
    assert!(args.target.save_config);
    assert_eq!(args.data.base.base_data_folder.as_deref(), Some("data"));
    assert_eq!(args.partitions, ["0", "2"]);
    assert!(args.ignore_checkpoint);
    assert_eq!(args.feedback_interval, Some(3));
    assert_eq!(
        args.text.dump_filter,
        Some(vec!["a".to_owned(), "b".to_owned()])
    );
    assert!(args.time.newer_than.is_some());
    assert_eq!(args.disk.disk_mode, Some(DiskModeArg::AtEnd));
    assert_eq!(args.disk.received_msg_path.as_deref(), Some("dumps"));
    assert!(args.disk.dump_content_only);
}

#[test]
fn flags_config_json_can_supply_stay_unset_when_not_given() {
    let args = read_args(&["eh", "read"]);

    assert!(args.consumer_group.is_none());
    assert!(args.data.base.base_data_folder.is_none());
    assert!(args.feedback_interval.is_none());
    assert!(args.disk.disk_mode.is_none());
    assert!(args.disk.received_msg_path.is_none());
}

#[test]
fn export_flags_land_in_their_fields() {
    let args = export_args(&[
        "eh",
        "export",
        "-f",
        "csv",
        "--include-metadata",
        "false",
        "--export-folder",
        "out",
        "--condense-output",
        "--use-local-time",
        "-i",
        "--filter-regex",
        "order-\\d+",
        "--between",
        "2026-07-02..2026-07-03",
    ]);

    assert_eq!(args.flags.format, Some(FormatArg::Csv));
    assert_eq!(args.flags.include_metadata, Some(false));
    assert_eq!(args.flags.export_folder.as_deref(), Some("out"));
    assert!(args.flags.condense_output);
    assert!(args.flags.use_local_time);
    assert!(args.flags.ignore_export_log);
    assert!(args.text.filter_regex.is_some());
    assert!(args.time.between.is_some());
}

#[rstest::rstest]
#[case::two_time_filters(&["eh", "read", "--newer-than", "2026-07-02", "--older-than", "2026-07-03"])]
#[case::both_text_filters(&["eh", "export", "--dump-filter", "a", "--filter-regex", "b"])]
fn conflicting_filters_are_a_usage_error(#[case] argv: &[&str]) {
    assert_eq!(parse_error(argv), ErrorKind::ArgumentConflict);
}

#[rstest::rstest]
#[case::trailing_comma(&["--dump-filter", "a,"], &["a"])]
#[case::repeated_flag(&["--dump-filter", "a", "--dump-filter", "b"], &["a", "b"])]
fn dump_filter_values_from_the_command_line_end_as_keywords(
    #[case] filter_flags: &[&str],
    #[case] expected: &[&str],
) {
    let mut argv = vec![
        "eh",
        "read",
        "--auth",
        "developer",
        "--namespace",
        "orders.servicebus.windows.net",
        "-e",
        "orders",
    ];
    argv.extend_from_slice(filter_flags);

    let job = read_job(
        read_args(&argv),
        None,
        &Environment::default(),
        false,
        here(),
        ConfigSource::Missing,
    )
    .unwrap();

    assert_eq!(
        job.config.capture.filters.text,
        Some(TextFilter::Contains(
            expected.iter().map(|value| (*value).to_owned()).collect()
        ))
    );
}

#[test]
fn include_metadata_takes_only_true_or_false() {
    assert_eq!(
        parse_error(&["eh", "export", "--include-metadata", "yes"]),
        ErrorKind::InvalidValue
    );
}

#[rstest::rstest]
#[case::zero_feedback_interval(&["eh", "read", "--feedback-interval", "0"])]
#[case::bad_timestamp(&["eh", "read", "--older-than", "noon"])]
#[case::date_for_during(&["eh", "read", "--during", "2026-07-02"])]
#[case::bad_regex(&["eh", "read", "--filter-regex", "(unclosed"])]
fn invalid_values_are_a_usage_error(#[case] argv: &[&str]) {
    assert_eq!(parse_error(argv), ErrorKind::ValueValidation);
}

#[test]
fn send_flags_land_in_their_fields() {
    let args = send_args(&[
        "eh",
        "send",
        "-e",
        "orders",
        "--body",
        "{}",
        "-n",
        "500",
        "--partition-key",
        "customer-17",
        "--content-type",
        "application/json",
        "--interval-ms",
        "250",
        "--yes",
    ]);

    assert_eq!(args.target.event_hub.as_deref(), Some("orders"));
    assert_eq!(args.body.map(|body| body.0).as_deref(), Some("{}"));
    assert_eq!(args.count, 500);
    assert_eq!(args.partition_key.as_deref(), Some("customer-17"));
    assert_eq!(args.content_type.as_deref(), Some("application/json"));
    assert_eq!(args.interval_ms, Some(250));
    assert!(args.yes);
}

#[test]
fn repeated_property_flags_arrive_raw_in_order_with_the_correlation_id() {
    let args = send_args(&[
        "eh",
        "send",
        "--body",
        "x",
        "--property",
        "c=d",
        "--property",
        "no equals sign",
        "--correlation-id",
        "trace-1",
    ]);

    let properties: Vec<&str> = args.properties.iter().map(|text| text.0.as_str()).collect();
    assert_eq!(properties, ["c=d", "no equals sign"]);
    assert_eq!(
        args.correlation_id.map(|id| id.0).as_deref(),
        Some("trace-1")
    );
}

#[test]
fn a_bad_property_fails_before_any_target_is_named() {
    let error = send_command_for(&["eh", "send", "--body", "x", "--property", "ab"]).unwrap_err();

    assert_eq!(
        format!("{error:#}"),
        "--property 1: no '=' (write it as key=value)"
    );
}

#[test]
fn send_defaults_to_one_batched_event() {
    let args = send_args(&["eh", "send", "--body-file", "-"]);

    assert_eq!(args.count, 1);
    assert_eq!(args.interval_ms, None);
    assert_eq!(args.body_file.as_deref(), Some(std::path::Path::new("-")));
}

#[rstest::rstest]
#[case::no_body(&["eh", "send"], ErrorKind::MissingRequiredArgument)]
#[case::two_bodies(&["eh", "send", "--body", "x", "--body-file", "y"], ErrorKind::ArgumentConflict)]
#[case::zero_count(&["eh", "send", "--body", "x", "-n", "0"], ErrorKind::ValueValidation)]
#[case::count_over_the_maximum(&["eh", "send", "--body", "x", "-n", "1000001"], ErrorKind::ValueValidation)]
#[case::zero_interval(&["eh", "send", "--body", "x", "--interval-ms", "0"], ErrorKind::ValueValidation)]
#[case::interval_over_the_maximum(&["eh", "send", "--body", "x", "--interval-ms", "3600001"], ErrorKind::ValueValidation)]
#[case::consumer_group(&["eh", "send", "--body", "x", "-g", "group"], ErrorKind::UnknownArgument)]
#[case::partition_id(&["eh", "send", "--body", "x", "--partition", "0"], ErrorKind::UnknownArgument)]
#[case::dry_run_without_template(&["eh", "send", "--body", "x", "--dry-run"], ErrorKind::MissingRequiredArgument)]
#[case::dry_run_with_save_config(&["eh", "send", "--body", "x", "--template", "--dry-run", "--save-config"], ErrorKind::ArgumentConflict)]
#[case::dry_run_with_partition_key(&["eh", "send", "--body", "x", "--template", "--dry-run", "--partition-key", "k"], ErrorKind::ArgumentConflict)]
#[case::dry_run_with_interval(&["eh", "send", "--body", "x", "--template", "--dry-run", "--interval-ms", "5"], ErrorKind::ArgumentConflict)]
#[case::dry_run_with_yes(&["eh", "send", "--body", "x", "--template", "--dry-run", "--yes"], ErrorKind::ArgumentConflict)]
#[case::dry_run_with_property(&["eh", "send", "--body", "x", "--template", "--dry-run", "--property", "a=b"], ErrorKind::ArgumentConflict)]
#[case::dry_run_with_correlation_id(&["eh", "send", "--body", "x", "--template", "--dry-run", "--correlation-id", "c"], ErrorKind::ArgumentConflict)]
fn bad_send_arguments_are_usage_errors(#[case] argv: &[&str], #[case] expected: ErrorKind) {
    assert_eq!(parse_error(argv), expected);
}

fn send_command_for(argv: &[&str]) -> Result<EhCommand> {
    send_command(
        send_args(argv),
        None,
        &Environment::default(),
        here(),
        ConfigSource::Missing,
    )
}

#[test]
fn a_template_dry_run_resolves_to_a_dry_run_without_a_target() {
    let command = send_command_for(&[
        "eh",
        "send",
        "--template",
        "--dry-run",
        "-n",
        "3",
        "--body",
        "{{random.integer}} {{person.email}}",
    ])
    .unwrap();

    let EhCommand::DryRun(job) = command else {
        panic!("expected a dry run, got {command:?}");
    };
    assert_eq!(job.count, 3);
    assert_eq!(job.template.placeholder_count(), 2);
}

#[test]
fn a_template_send_carries_the_compiled_template_and_the_source_body() {
    let command = send_command_for(&[
        "eh",
        "send",
        "--auth",
        "developer",
        "--namespace",
        "orders.servicebus.windows.net",
        "-e",
        "orders",
        "--template",
        "--body",
        "{{random.integer}}",
    ])
    .unwrap();

    let EhCommand::Send(job) = command else {
        panic!("expected a send, got {command:?}");
    };
    assert_eq!(job.event.body, b"{{random.integer}}");
    assert_eq!(job.template.map(|t| t.placeholder_count()), Some(1));
}

#[test]
fn a_send_without_template_keeps_the_braces_literal() {
    let command = send_command_for(&[
        "eh",
        "send",
        "--auth",
        "developer",
        "--namespace",
        "orders.servicebus.windows.net",
        "-e",
        "orders",
        "--body",
        "{{person.email}}",
    ])
    .unwrap();

    let EhCommand::Send(job) = command else {
        panic!("expected a send, got {command:?}");
    };
    assert!(job.template.is_none());
    assert_eq!(job.event.body, b"{{person.email}}");
}

#[test]
fn a_template_that_does_not_compile_fails_naming_the_position_before_any_target() {
    let error = send_command_for(&["eh", "send", "--template", "--body", "{{person.fullname}}"])
        .unwrap_err();

    assert_eq!(
        format!("{error:#}"),
        "The --template body does not compile: line 1, column 1: unknown type 'person.fullname'"
    );
}

#[test]
fn a_dry_run_flag_without_a_template_is_refused() {
    let mut args = send_args(&["eh", "send", "--body", "x", "--template", "--dry-run"]);
    args.template = false;

    let error = send_command(
        args,
        None,
        &Environment::default(),
        here(),
        ConfigSource::Missing,
    )
    .unwrap_err();

    assert_eq!(error.to_string(), "--dry-run needs --template");
}

#[test]
fn the_send_long_help_lists_placeholders_and_options() {
    let mut command = command();
    let help = command
        .find_subcommand_mut("send")
        .unwrap()
        .render_long_help()
        .to_string();

    assert!(help.contains("person: person.first-name"), "{help}");
    assert!(help.contains("commerce.product-description"), "{help}");
    assert!(help.contains("min=N max=N"), "{help}");
    assert!(help.contains("clock: now, utc-now"), "{help}");
    assert!(help.contains("counter: sequence"), "{help}");
    assert!(help.contains("random.guid"), "{help}");
    assert!(help.contains("escape=json: every placeholder"), "{help}");
    assert!(help.contains("sequence: escape only"), "{help}");
}

#[test]
fn the_count_and_interval_maximums_are_accepted() {
    let args = send_args(&[
        "eh",
        "send",
        "--body",
        "x",
        "-n",
        "1000000",
        "--interval-ms",
        "3600000",
    ]);

    assert_eq!(args.count, 1_000_000);
    assert_eq!(args.interval_ms, Some(3_600_000));
}

#[test]
fn debug_of_the_parsed_arguments_redacts_the_connection_string() {
    let args = parse(&["eh", "read", "-s", "Endpoint=sb://x/;SharedAccessKey=k"]);

    let rendered = format!("{args:?}");

    assert!(!rendered.contains("SharedAccessKey"), "{rendered}");
}

#[test]
fn a_foreign_config_gets_a_one_line_notice() {
    assert_eq!(
        config_notice(ConfigSource::Foreign, None, &here()).as_deref(),
        Some("config.json here is not an eh config; ignored")
    );
}

#[rstest::rstest]
#[case::missing(ConfigSource::Missing)]
#[case::disabled(ConfigSource::Disabled)]
fn no_config_means_no_notice(#[case] source: ConfigSource) {
    assert_eq!(config_notice(source, None, &here()), None);
}

#[test]
fn a_recalled_config_notice_shows_target_and_folders() {
    let config = ToolConfig::new(TargetConfig {
        namespace: None,
        event_hub: Some("orders".to_owned()),
        consumer_group: DEFAULT_CONSUMER_GROUP.to_owned(),
        auth: AuthMethodConfig::ConnectionString {
            stored: StoredSecret::LocalDb,
        },
    });

    let notice = config_notice(ConfigSource::Loaded, Some(&config), &here()).unwrap();

    assert_eq!(
        notice,
        "Using config.json: namespace (from the connection string), event hub orders, auth \
         connection string, consumer group $Default, data folder .eh-data, dump folder inbound \
         (flags override these)"
    );
}

#[test]
fn hostile_config_values_are_escaped_in_the_notice() {
    let notice = config_notice(ConfigSource::Loaded, Some(&hostile_config()), &here()).unwrap();

    assert_escaped(&notice);
}

fn read_job_at(config: ToolConfig, home: ConfigHome) -> ReadJob {
    ReadJob {
        paths: home.data_paths(&config.storage.base_data_folder),
        config,
        secrets: SensitiveValues::default(),
        save_config: false,
        verbose: false,
        home,
        config_source: ConfigSource::Loaded,
    }
}

fn export_job_at(home: ConfigHome) -> ExportJob {
    ExportJob {
        paths: home.data_paths("data"),
        home,
        export: Default::default(),
        filters: Default::default(),
        config_source: ConfigSource::Missing,
    }
}

#[test]
fn hostile_config_values_are_escaped_in_the_read_header() {
    let job = read_job_at(hostile_config(), here());

    let header = read_header(&job).join("\n");

    assert_escaped(&header);
    assert!(
        header.contains("  - Auth: developer tools credential"),
        "{header}"
    );
}

#[test]
fn the_export_header_names_the_resolved_export_folder() {
    let job = export_job_at(here());

    let header = export_header(&job).join("\n");

    let expected = PathBuf::from("data").join("exports").display().to_string();
    assert!(
        header.contains(&format!("  - Export folder: {expected}")),
        "{header}"
    );
    assert!(header.contains("  - config.json: none"), "{header}");
    assert!(!header.contains("  - Profile:"), "{header}");
}

fn developer_config() -> ToolConfig {
    ToolConfig::new(TargetConfig {
        namespace: Some("orders.servicebus.windows.net".to_owned()),
        event_hub: Some("orders".to_owned()),
        consumer_group: DEFAULT_CONSUMER_GROUP.to_owned(),
        auth: AuthMethodConfig::Credential {
            credential: CredentialKindConfig::DeveloperTools,
        },
    })
}

#[test]
fn without_a_profile_the_read_header_folders_are_the_configured_text() {
    let job = read_job_at(developer_config(), here());

    let header = read_header(&job).join("\n");

    let dump = Path::new(".eh-data").join("inbound").display().to_string();
    assert!(header.contains("  - Data folder: .eh-data\n"), "{header}");
    assert!(
        header.contains(&format!("  - Dump folder: {dump}\n")),
        "{header}"
    );
    assert!(!header.contains("  - Profile:"), "{header}");
}

#[tokio::test]
async fn a_profile_puts_every_header_folder_inside_the_profile_folder() {
    let root = tempfile::tempdir().unwrap();
    let home = profile_home(root.path(), "orders-dev").await;
    let data = root.path().join("orders-dev").join(".eh-data");

    let read = read_header(&read_job_at(developer_config(), home.clone())).join("\n");
    let export = export_header(&export_job_at(home)).join("\n");

    assert!(read.contains("  - Profile: orders-dev"), "{read}");
    assert!(
        read.contains(&format!("  - Data folder: {}", data.display())),
        "{read}"
    );
    assert!(
        read.contains(&format!(
            "  - Dump folder: {}",
            data.join("inbound").display()
        )),
        "{read}"
    );
    let export_folder = root.path().join("orders-dev").join("data").join("exports");
    assert!(export.contains("  - Profile: orders-dev"), "{export}");
    assert!(
        export.contains(&format!("  - Export folder: {}", export_folder.display())),
        "{export}"
    );
}

#[tokio::test]
async fn a_profile_notice_names_the_profile_and_its_resolved_folders() {
    let root = tempfile::tempdir().unwrap();
    let home = profile_home(root.path(), "orders-dev").await;
    let data = root.path().join("orders-dev").join(".eh-data");

    let notice = config_notice(ConfigSource::Loaded, Some(&developer_config()), &home).unwrap();

    assert_eq!(
        notice,
        format!(
            "Using profile orders-dev: namespace orders.servicebus.windows.net, event hub orders, \
             auth developer tools credential, consumer group $Default, data folder '{}', dump \
             folder '{}' (flags override these)",
            data.display(),
            data.join("inbound").display()
        )
    );
}

#[tokio::test]
async fn hostile_values_are_escaped_in_a_profile_notice_and_header() {
    let root = tempfile::tempdir().unwrap();
    let home = profile_home(root.path(), "orders").await;

    let notice = config_notice(ConfigSource::Loaded, Some(&hostile_config()), &home).unwrap();
    let header = read_header(&read_job_at(hostile_config(), home)).join("\n");

    assert_escaped(&notice);
    assert_escaped(&header);
}

#[test]
fn the_profile_flag_parses_on_every_data_subcommand() {
    let read = read_args(&["eh", "read", "--profile", "p"]);
    let export = export_args(&["eh", "export", "--profile", "p"]);
    let send = send_args(&["eh", "send", "--body", "x", "--profile", "p"]);

    for data in [&read.data, &export.data, &send.data] {
        assert_eq!(data.profile.profile.as_deref(), Some("p"));
    }
}

#[test]
fn profile_list_parses() {
    let args = parse(&["eh", "profile", "list"]);

    assert!(matches!(
        args.command,
        Commands::Profile(ProfileArgs {
            command: ProfileCommand::List
        })
    ));
}

#[rstest::rstest]
#[case::with_a_data_folder(&["eh", "read", "--profile", "p", "-b", "x"])]
#[case::with_no_config(&["eh", "export", "--profile", "p", "--no-config"])]
#[case::with_a_dry_run(&["eh", "send", "--template", "--dry-run", "--body", "x", "--profile", "p"])]
fn the_profile_flag_conflicts_with_the_flags_that_read_no_profile(#[case] argv: &[&str]) {
    assert_eq!(parse_error(argv), ErrorKind::ArgumentConflict);
}

#[test]
fn the_profile_list_header_names_the_workspace() {
    let root = tempfile::tempdir().unwrap();

    let header = profile_header(&Workspace::at(root.path().to_owned())).join("\n");

    assert!(header.contains("  - Command: profile list"), "{header}");
    assert!(
        header.contains(&format!("  - Workspace: {}", root.path().display())),
        "{header}"
    );
}

#[test]
fn a_saved_run_without_a_profile_keeps_a_relative_data_folder_relative() {
    let job = read_job(
        ReadArgs {
            target: TargetArgs {
                auth: Some(AuthArg::Developer),
                namespace: Some("orders.servicebus.windows.net".to_owned()),
                event_hub: Some("orders".to_owned()),
                ..TargetArgs::default()
            },
            ..ReadArgs::default()
        },
        None,
        &Environment::default(),
        false,
        ConfigHome::CurrentFolder(PathBuf::from("work")),
        ConfigSource::Missing,
    )
    .unwrap();

    assert_eq!(job.paths, DataPaths::new(".eh-data"));
    assert_eq!(job.config.storage.base_data_folder, ".eh-data");
}
