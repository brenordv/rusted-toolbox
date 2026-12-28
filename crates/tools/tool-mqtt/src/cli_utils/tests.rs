use super::*;
use clap::error::ErrorKind;
use rstest::rstest;

mod resolving;

const PASSWORD: &str = "password-sentinel";
const MESSAGE: &str = "message-sentinel";

fn parse_error(argv: &[&str]) -> ErrorKind {
    try_parse_from(argv).unwrap_err().kind()
}

/// What clap prints for `argv`: a help text or a usage error, wrapped at 100 columns.
fn printed(argv: &[&str]) -> String {
    command()
        .term_width(100)
        .try_get_matches_from(argv)
        .unwrap_err()
        .render()
        .to_string()
}

/// `text` with each line ending as a line feed, as git can check a snapshot file out with
/// either ending.
fn unix_lines(text: &str) -> String {
    text.replace("\r\n", "\n")
}

#[rstest]
#[case::mqtt_long(&["mqtt", "--help"], include_str!("../../tests/help/mqtt.long.txt"))]
#[case::mqtt_short(&["mqtt", "-h"], include_str!("../../tests/help/mqtt.short.txt"))]
#[case::read_long(&["mqtt", "read", "--help"], include_str!("../../tests/help/read.txt"))]
#[case::read_short(&["mqtt", "read", "-h"], include_str!("../../tests/help/read.txt"))]
#[case::export_long(&["mqtt", "export", "--help"], include_str!("../../tests/help/export.txt"))]
#[case::export_short(&["mqtt", "export", "-h"], include_str!("../../tests/help/export.txt"))]
#[case::publish_long(
    &["mqtt", "publish", "--help"],
    include_str!("../../tests/help/publish.long.txt")
)]
#[case::publish_short(
    &["mqtt", "publish", "-h"],
    include_str!("../../tests/help/publish.short.txt")
)]
#[case::profile_long(&["mqtt", "profile", "--help"], include_str!("../../tests/help/profile.txt"))]
#[case::profile_short(&["mqtt", "profile", "-h"], include_str!("../../tests/help/profile.txt"))]
#[case::profile_list_long(
    &["mqtt", "profile", "list", "--help"],
    include_str!("../../tests/help/profile_list.txt")
)]
#[case::profile_list_short(
    &["mqtt", "profile", "list", "-h"],
    include_str!("../../tests/help/profile_list.txt")
)]
fn help_text_matches_its_snapshot(#[case] argv: &[&str], #[case] expected: &str) {
    assert_eq!(printed(argv), unix_lines(expected));
}

#[test]
fn cli_definition_has_no_conflicting_flags() {
    command().debug_assert();
}

#[test]
fn bare_invocation_shows_help() {
    assert_eq!(
        parse_error(&["mqtt"]),
        ErrorKind::DisplayHelpOnMissingArgumentOrSubcommand
    );
}

#[test]
fn read_and_export_parse_with_no_flags() {
    let read = try_parse_from(["mqtt", "read"]).unwrap();
    let export = try_parse_from(["mqtt", "export"]).unwrap();

    assert!(matches!(read.command, Commands::Read(_)));
    assert!(matches!(export.command, Commands::Export(_)));
}

#[rstest]
#[case::nothing(&["mqtt", "publish"])]
#[case::no_topic(&["mqtt", "publish", "-m", "x"])]
#[case::no_message(&["mqtt", "publish", "-t", "a"])]
fn publish_needs_a_topic_and_a_message(#[case] argv: &[&str]) {
    assert_eq!(parse_error(argv), ErrorKind::MissingRequiredArgument);
}

#[test]
fn publish_takes_one_message_source() {
    let argv = [
        "mqtt",
        "publish",
        "-t",
        "a",
        "-m",
        "x",
        "--message-file",
        "f",
    ];

    assert_eq!(parse_error(&argv), ErrorKind::ArgumentConflict);
}

#[rstest]
#[case::reads("reads")]
#[case::post("post")]
#[case::send("send")]
fn the_old_subcommand_names_are_unknown(#[case] name: &str) {
    assert_eq!(parse_error(&["mqtt", name]), ErrorKind::InvalidSubcommand);
}

#[rstest]
#[case::host_as_o(&["-o", "x"])]
#[case::password_as_a(&["-a", "x"])]
#[case::yes(&["--yes"])]
#[case::no_config(&["--no-config"])]
#[case::keep_alive(&["--keep-alive", "5"])]
fn the_old_flags_are_unknown(#[case] flags: &[&str], #[values("read", "publish")] command: &str) {
    let mut argv = vec!["mqtt", command, "-t", "a"];
    if command == "publish" {
        argv.extend(["-m", "x"]);
    }
    argv.extend(flags);

    assert_eq!(parse_error(&argv), ErrorKind::UnknownArgument);
}

#[rstest]
#[case::older_than("--older-than")]
#[case::between("--between")]
fn read_has_no_time_filters(#[case] flag: &str) {
    assert_eq!(
        parse_error(&["mqtt", "read", flag, "2026-07-02"]),
        ErrorKind::UnknownArgument
    );
}

#[test]
fn port_zero_is_refused() {
    assert_eq!(
        parse_error(&["mqtt", "read", "-p", "0"]),
        ErrorKind::ValueValidation
    );
}

#[rstest]
#[case::read(&["mqtt", "read", "--save-config"])]
#[case::publish(&["mqtt", "publish", "-t", "a", "-m", "x", "--save-config"])]
fn save_config_needs_a_profile(#[case] argv: &[&str]) {
    let error = try_parse_from(argv).unwrap_err();

    assert_eq!(error.kind(), ErrorKind::MissingRequiredArgument);
    assert!(error.to_string().contains("--profile <NAME>"), "{error}");
}

#[test]
fn a_profile_conflicts_with_a_data_folder() {
    assert_eq!(
        parse_error(&["mqtt", "export", "--profile", "p", "-b", "x"]),
        ErrorKind::ArgumentConflict
    );
}

#[test]
fn a_dry_run_requires_a_template() {
    let error = try_parse_from(["mqtt", "publish", "-t", "a", "-m", "x", "--dry-run"]).unwrap_err();

    assert_eq!(error.kind(), ErrorKind::MissingRequiredArgument);
    assert!(error.to_string().contains("--template"), "{error}");
}

#[rstest]
#[case::save_config(&["--profile", "p", "--save-config"])]
#[case::interval(&["--interval-ms", "10"])]
#[case::profile(&["--profile", "p"])]
#[case::retain(&["--retain"])]
fn a_dry_run_conflicts_with_what_only_a_real_run_uses(#[case] flags: &[&str]) {
    let mut argv = vec![
        "mqtt",
        "publish",
        "-t",
        "a",
        "-m",
        "x",
        "--template",
        "--dry-run",
    ];
    argv.extend(flags);

    assert_eq!(parse_error(&argv), ErrorKind::ArgumentConflict);
}

#[rstest]
#[case::zero("0")]
#[case::over_the_maximum("1000001")]
fn a_count_outside_the_bounds_is_refused(#[case] count: &str) {
    assert_eq!(
        parse_error(&["mqtt", "publish", "-t", "a", "-m", "x", "-n", count]),
        ErrorKind::ValueValidation
    );
}

#[rstest]
#[case::zero("0")]
#[case::over_an_hour("3600001")]
fn an_interval_outside_the_bounds_is_refused(#[case] interval: &str) {
    let argv = [
        "mqtt",
        "publish",
        "-t",
        "a",
        "-m",
        "x",
        "--interval-ms",
        interval,
    ];

    assert_eq!(parse_error(&argv), ErrorKind::ValueValidation);
}

#[test]
fn a_qos_of_3_is_refused() {
    assert_eq!(
        parse_error(&["mqtt", "read", "-q", "3"]),
        ErrorKind::InvalidValue
    );
}

#[test]
fn the_export_help_words_the_time_flags_for_mqtt() {
    let help = printed(&["mqtt", "export", "--help"]);

    assert!(
        help.contains("Only messages received before TIME"),
        "{help}"
    );
}

#[rstest]
#[case::read("read")]
#[case::export("export")]
#[case::publish("publish")]
fn the_data_flags_are_worded_for_mqtt(#[case] subcommand: &str) {
    let help = printed(&["mqtt", subcommand, "--help"]);

    assert!(help.contains(".mqtt-data]"), "{help}");
    assert!(help.contains("Use the saved profile NAME"), "{help}");
    assert!(!help.contains("this folder's config.json"), "{help}");
}

#[test]
fn debug_of_the_parsed_command_line_holds_neither_the_password_nor_the_message() {
    let args = try_parse_from([
        "mqtt",
        "publish",
        "-t",
        "a",
        "-u",
        "ana",
        "--password",
        PASSWORD,
        "-m",
        MESSAGE,
    ])
    .unwrap();

    let shown = format!("{args:?}");

    assert!(!shown.contains(PASSWORD), "{shown}");
    assert!(!shown.contains(MESSAGE), "{shown}");
}
