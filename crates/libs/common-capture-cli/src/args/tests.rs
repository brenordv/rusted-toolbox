use super::*;
use crate::test_fixtures::EH_WORDS;
use clap::error::ErrorKind;
use clap::{Arg, CommandFactory, Parser, Subcommand};

/// A command with every shared flag group under two subcommands, and once
/// more under a subcommand of a subcommand.
#[derive(Parser, Debug)]
#[command(name = "t")]
struct TestCli {
    #[command(subcommand)]
    command: TestCommand,
}

#[derive(Subcommand, Debug)]
enum TestCommand {
    Read(ReadLike),
    Export(ExportLike),
    Nested(NestedArgs),
}

#[derive(Args, Debug)]
struct ReadLike {
    #[command(flatten)]
    base: BaseDataFolderArg,
    #[command(flatten)]
    profile: ProfileFlag,
    #[command(flatten)]
    text: TextFilterArgs,
    #[command(flatten)]
    time: TimeFilterArgs,
    #[command(flatten)]
    disk: DiskArgs,
}

#[derive(Args, Debug)]
struct ExportLike {
    #[command(flatten)]
    base: BaseDataFolderArg,
    #[command(flatten)]
    profile: ProfileFlag,
    #[command(flatten)]
    flags: ExportFlags,
    #[command(flatten)]
    text: TextFilterArgs,
    #[command(flatten)]
    time: TimeFilterArgs,
}

#[derive(Args, Debug)]
struct NestedArgs {
    #[command(subcommand)]
    command: NestedCommand,
}

#[derive(Subcommand, Debug)]
enum NestedCommand {
    Deep(ReadLike),
}

/// The help eh shows for each shared flag that `worded` sets, by flag id.
const EH_HELP: [(&str, &str); 8] = [
    ("older_than", "Only events enqueued before TIME"),
    ("older_or_equal", "Only events enqueued at or before TIME"),
    ("newer_than", "Only events enqueued after TIME"),
    ("newer_or_equal", "Only events enqueued at or after TIME"),
    (
        "during",
        "Only events enqueued during the hour, minute, or second TIME names (12:00:00 is the \
         hour, 12:34:00 the minute, 12:34:56 the second); a full timestamp is required",
    ),
    (
        "between",
        "Only events enqueued from START to END, both included",
    ),
    (
        "base_data_folder",
        "Data folder holding the archive and the secrets file [default: .eh-data]",
    ),
    ("profile", EH_WORDS.profile_help),
];

fn flag<'a>(command: &'a Command, id: &str) -> &'a Arg {
    command
        .get_arguments()
        .find(|arg| arg.get_id() == id)
        .unwrap()
}

fn help_of(command: &Command, id: &str) -> String {
    flag(command, id).get_help().unwrap().to_string()
}

/// Every flag id of `command` and of its subcommands at any depth, in order.
fn flag_ids(command: &Command) -> Vec<String> {
    let mut ids: Vec<String> = command
        .get_arguments()
        .map(|arg| arg.get_id().to_string())
        .collect();
    for subcommand in command.get_subcommands() {
        ids.extend(flag_ids(subcommand));
    }
    ids
}

#[test]
fn worded_sets_time_data_and_profile_help() {
    let command = worded(TestCli::command(), &EH_WORDS);

    for subcommand in ["read", "export"] {
        let subcommand = command.find_subcommand(subcommand).unwrap();
        for (id, expected) in EH_HELP {
            assert_eq!(help_of(subcommand, id), expected, "{id}");
            assert!(flag(subcommand, id).get_long_help().is_none(), "{id}");
        }
    }
}

#[test]
fn worded_sets_the_long_help_of_a_flag_that_has_one() {
    let command = Command::new("t").arg(
        Arg::new("profile")
            .long("profile")
            .help("short")
            .long_help("long"),
    );

    let command = worded(command, &EH_WORDS);

    let profile = flag(&command, "profile");
    assert_eq!(
        profile.get_help().unwrap().to_string(),
        EH_WORDS.profile_help
    );
    assert_eq!(
        profile.get_long_help().unwrap().to_string(),
        EH_WORDS.profile_help
    );
}

#[test]
fn worded_reaches_nested_subcommands() {
    let command = worded(TestCli::command(), &EH_WORDS);

    let deep = command
        .find_subcommand("nested")
        .unwrap()
        .find_subcommand("deep")
        .unwrap();

    for (id, expected) in EH_HELP {
        assert_eq!(help_of(deep, id), expected, "{id}");
    }
}

#[test]
fn worded_keeps_flag_order() {
    let before = flag_ids(&TestCli::command());

    let after = flag_ids(&worded(TestCli::command(), &EH_WORDS));

    assert_eq!(after, before);
    assert!(before.len() > EH_HELP.len(), "{before:?}");
}

#[test]
fn a_tool_that_skips_worded_shows_neutral_help() {
    let command = TestCli::command();

    let read = command.find_subcommand("read").unwrap();

    assert_eq!(
        help_of(read, "older_than"),
        "Only messages whose time is before TIME"
    );
    assert_eq!(
        help_of(read, "base_data_folder"),
        "Data folder holding the archive and the secrets file"
    );
    assert_eq!(
        help_of(read, "profile"),
        "Use the saved profile NAME (its config.json and data folder)"
    );
}

#[test]
fn profile_flag_conflicts_with_base_data_folder() {
    worded(TestCli::command(), &EH_WORDS).debug_assert();

    let error = worded(TestCli::command(), &EH_WORDS)
        .try_get_matches_from(["t", "export", "--profile", "p", "-b", "x"])
        .unwrap_err();

    assert_eq!(error.kind(), ErrorKind::ArgumentConflict);
}
