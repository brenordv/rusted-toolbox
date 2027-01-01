use crate::models::{CompareMode, CopyConfig, shown_path};
use crate::remote_target::RemoteTarget;
use anyhow::Context;
use clap::error::ErrorKind;
use clap::{CommandFactory, Parser};
use common_cli::common_tool_args::CommonToolArgs;
use common_cli::header_format::format_config_item;
use common_utils::string_utils::escape_for_terminal_display;
use std::ffi::OsString;
use std::path::{Path, PathBuf};

/// The variable that holds the name of the logged-in user.
#[cfg(windows)]
const USER_VARIABLE: &str = "USERNAME";
#[cfg(not(windows))]
const USER_VARIABLE: &str = "USER";

const USAGE: &str = "diffcp [OPTIONS] <SOURCE>... <DESTINATION>";

/// Copy files and folders to a remote machine over SSH.
///
/// Each file is written in place. A file that exists on the server is overwritten, unless `--sync` or
/// `--ignore-existing` skips it. The tool never deletes or renames a file on the server.
#[derive(Parser, Debug)]
#[command(
    author,
    version,
    about,
    long_about,
    override_usage = USAGE,
    arg_required_else_help = true
)]
struct CliArgs {
    // One list for both, because clap takes a SOURCE in front of an option as the DESTINATION when they
    // are two arguments.
    /// The local files and folders to copy, then the destination: `[user@]host:[path]`
    ///
    /// A SOURCE that is a folder needs `--recursive`. `docs` goes to the folder `docs` in the
    /// destination. `docs/` puts the content of the folder in the destination itself.
    ///
    /// The path of the DESTINATION is a folder. When it does not exist, the tool creates its last
    /// folder. For only one file, the path is the new name of the file, unless it ends in `/` or is a
    /// folder on the server. An empty path and `~` are your home folder on the server. Put an IPv6
    /// address in brackets: `user@[::1]:/path`. Without `user@`, the tool uses the name of the local
    /// user.
    #[arg(value_name = "PATH", required = true)]
    paths: Vec<PathBuf>,

    /// Copy folders with everything in them
    #[arg(short, long)]
    recursive: bool,

    /// Copy only files that are missing on the server, or whose size or modification time differs.
    /// Without --preserve-timestamp, a copied file gets the time of the copy, so the next --sync copies
    /// it again.
    #[arg(short, long)]
    sync: bool,

    /// With --sync: compare SHA-256 hashes instead of times. The hashes of the files on the server come
    /// from a program there
    #[arg(short, long, requires = "sync")]
    checksum: bool,

    /// After the copy, check the hash of each copied file on the server
    #[arg(short, long)]
    test: bool,

    /// Set the modification time of each copied file to the local one
    #[arg(short, long)]
    preserve_timestamp: bool,

    /// Copy only files that are missing on the server. Existing files are never compared. This option
    /// wins over --sync and --checksum
    #[arg(short, long)]
    ignore_existing: bool,

    /// Show what a run would do, and change nothing on the server
    #[arg(short, long)]
    dry_run: bool,

    // OpenSSH allows 10 sessions for one connection by default. Eight workers and the hash command stay
    // below that.
    /// How many files to upload at the same time, 1 to 8. The server starts one SFTP session for each
    /// of them
    #[arg(
        short,
        long,
        value_name = "N",
        default_value_t = 1,
        value_parser = clap::value_parser!(u8).range(1..=8)
    )]
    workers: u8,

    /// Show a progress bar on stderr. Without a terminal there is no bar
    #[arg(long)]
    progress: bool,

    /// SSH port of the server
    #[arg(
        short = 'P',
        long,
        value_name = "PORT",
        default_value_t = 22,
        value_parser = clap::value_parser!(u16).range(1..)
    )]
    port: u16,

    /// Private key file to log in with. The tool then tries no other key
    #[arg(long, value_name = "FILE")]
    identity: Option<PathBuf>,

    #[command(flatten)]
    common: CommonToolArgs,
}

/// Reads the command line `line`, which starts with the name of the program.
///
/// # Errors
/// When the line is wrong, or asks for the help or the version.
fn parse(
    line: impl IntoIterator<Item = impl Into<OsString> + Clone>,
) -> Result<(CopyConfig, CommonToolArgs), clap::Error> {
    let args = CliArgs::try_parse_from(line)?;
    let wrong = |kind, text: &str| CliArgs::command().error(kind, text);

    let mut sources = args.paths;
    let destination = sources.pop().filter(|_| !sources.is_empty());
    let Some(destination) = destination else {
        return Err(wrong(
            ErrorKind::MissingRequiredArgument,
            "give at least one <SOURCE>, and the <DESTINATION> after it",
        ));
    };
    let destination = parse_destination(&destination).map_err(|error| {
        let shown = shown_path(&destination);
        let text = format!("invalid value '{shown}' for '<DESTINATION>': {error}");
        wrong(ErrorKind::ValueValidation, &text)
    })?;
    let compare = if args.ignore_existing {
        CompareMode::Missing
    } else if args.checksum {
        CompareMode::Hashes
    } else if args.sync {
        CompareMode::Times
    } else {
        CompareMode::All
    };

    let config = CopyConfig {
        sources,
        destination,
        port: args.port,
        identity: args.identity,
        recursive: args.recursive,
        compare,
        verify: args.test,
        preserve_timestamp: args.preserve_timestamp,
        dry_run: args.dry_run,
        workers: args.workers.into(),
        progress: args.progress,
        verbose: args.common.verbose,
    };
    Ok((config, args.common))
}

fn parse_destination(text: &Path) -> anyhow::Result<RemoteTarget> {
    let text = text.to_str().context("it is not valid UTF-8")?;
    RemoteTarget::parse(text, std::env::var(USER_VARIABLE).ok())
}

/// Parses the command line, starts the logging, and returns the settings of the run. A wrong command
/// line prints its error and ends the program with exit code 2.
pub fn initialize() -> CopyConfig {
    let (config, common) = parse(std::env::args_os()).unwrap_or_else(|error| error.exit());

    common.app_boot_up(
        env!("CARGO_PKG_NAME"),
        env!("CARGO_PKG_VERSION"),
        true,
        false,
        Some(|| print_header(&config)),
    );
    config
}

fn print_header(config: &CopyConfig) {
    let path = escape_for_terminal_display(&config.destination.path);
    let identity = config.identity.as_deref().map(shown_path);

    for source in &config.sources {
        println!("{}", format_config_item("Source", shown_path(source)));
    }
    println!(
        "{}",
        format_config_item("Server", config.destination.account())
    );
    println!("{}", format_config_item("Port", config.port));
    println!("{}", format_config_item("Destination path", path));
    println!(
        "{}",
        format_config_item("Identity", identity.as_deref().unwrap_or("(default keys)"))
    );
    println!("{}", format_config_item("Recursive", config.recursive));
    println!("{}", format_config_item("Files to copy", config.compare));
    println!("{}", format_config_item("Check the copies", config.verify));
    println!(
        "{}",
        format_config_item("Preserve timestamp", config.preserve_timestamp)
    );
    println!("{}", format_config_item("Dry run", config.dry_run));
    println!("{}", format_config_item("Workers", config.workers));
    println!("{}", format_config_item("Progress bar", config.progress));
}

#[cfg(test)]
mod tests {
    use super::*;
    use rstest::rstest;

    fn config(line: &[&str]) -> CopyConfig {
        parse(line).unwrap().0
    }

    #[test]
    fn cli_definition_has_no_conflicting_flags() {
        CliArgs::command().debug_assert();
    }

    #[test]
    fn defaults_are_applied() {
        let config = config(&["diffcp", "a.txt", "ana@host:/srv"]);

        assert_eq!(config.sources, [PathBuf::from("a.txt")]);
        assert_eq!(config.destination.host, "host");
        assert_eq!(config.port, 22);
        assert_eq!(config.identity, None);
        assert!(!config.recursive);
        assert!(!config.preserve_timestamp);
        assert!(!config.verify);
        assert!(!config.dry_run);
        assert_eq!(config.workers, 1);
        assert!(!config.progress);
        assert!(!config.verbose);
    }

    #[rstest]
    #[case::no_flag(&[], CompareMode::All)]
    #[case::sync(&["-s"], CompareMode::Times)]
    #[case::long_sync(&["--sync"], CompareMode::Times)]
    #[case::ignore_existing(&["-i"], CompareMode::Missing)]
    #[case::long_ignore_existing(&["--ignore-existing"], CompareMode::Missing)]
    #[case::ignore_existing_wins(&["-s", "-i"], CompareMode::Missing)]
    #[case::checksum(&["-s", "-c"], CompareMode::Hashes)]
    #[case::long_checksum(&["--checksum", "--sync"], CompareMode::Hashes)]
    #[case::ignore_existing_wins_over_all(&["-s", "-c", "-i"], CompareMode::Missing)]
    fn the_flags_say_which_files_are_copied(#[case] flags: &[&str], #[case] expected: CompareMode) {
        let line = [&["diffcp"], flags, &["a.txt", "ana@host:"]].concat();

        assert_eq!(config(&line).compare, expected);
    }

    #[rstest]
    #[case::short("-d")]
    #[case::long("--dry-run")]
    fn a_dry_run_has_a_flag(#[case] flag: &str) {
        assert!(config(&["diffcp", flag, "a.txt", "ana@host:"]).dry_run);
    }

    #[rstest]
    #[case::short("-t")]
    #[case::long("--test")]
    fn the_check_of_the_copies_has_a_flag(#[case] flag: &str) {
        assert!(config(&["diffcp", flag, "a.txt", "ana@host:"]).verify);
    }

    #[rstest]
    #[case::fewest("-w", "1", 1)]
    #[case::short("-w", "4", 4)]
    #[case::long("--workers", "4", 4)]
    #[case::most("-w", "8", 8)]
    fn the_number_of_workers_is_read(
        #[case] flag: &str,
        #[case] value: &str,
        #[case] expected: usize,
    ) {
        let config = config(&["diffcp", flag, value, "a.txt", "ana@host:"]);

        assert_eq!(config.workers, expected);
    }

    #[test]
    fn the_progress_bar_has_a_flag() {
        assert!(config(&["diffcp", "--progress", "a.txt", "ana@host:"]).progress);
    }

    #[rstest]
    #[case::options_first(&["diffcp", "-r", "-p", "a.txt", "docs/", "ana@host:/srv"])]
    #[case::options_between(&["diffcp", "a.txt", "-r", "docs/", "-p", "ana@host:/srv"])]
    #[case::options_last(&["diffcp", "a.txt", "docs/", "ana@host:/srv", "-r", "-p"])]
    #[case::long_options(&[
        "diffcp", "a.txt", "docs/", "--recursive", "--preserve-timestamp", "ana@host:/srv"
    ])]
    fn the_last_path_is_the_destination_and_the_others_are_sources(#[case] line: &[&str]) {
        let config = config(line);

        let sources = [PathBuf::from("a.txt"), PathBuf::from("docs/")];
        assert_eq!(config.sources, sources);
        assert_eq!(config.destination.path, "/srv");
        assert!(config.recursive);
        assert!(config.preserve_timestamp);
    }

    #[test]
    fn port_and_identity_are_read() {
        let config = config(&[
            "diffcp",
            "-P",
            "2222",
            "--identity",
            "key-file",
            "a.txt",
            "ana@host:",
        ]);

        assert_eq!(config.port, 2222);
        assert_eq!(config.identity, Some(PathBuf::from("key-file")));
    }

    #[rstest]
    #[case::only_a_source(&["diffcp", "a.txt"], ErrorKind::MissingRequiredArgument)]
    #[case::only_a_destination(&["diffcp", "ana@host:"], ErrorKind::MissingRequiredArgument)]
    #[case::local_destination(&["diffcp", "a.txt", "some/folder"], ErrorKind::ValueValidation)]
    #[case::port_zero(&["diffcp", "-P", "0", "a.txt", "ana@host:"], ErrorKind::ValueValidation)]
    #[case::no_worker(&["diffcp", "-w", "0", "a.txt", "ana@host:"], ErrorKind::ValueValidation)]
    #[case::too_many_workers(
        &["diffcp", "-w", "9", "a.txt", "ana@host:"],
        ErrorKind::ValueValidation
    )]
    #[case::checksum_without_sync(
        &["diffcp", "-c", "a.txt", "ana@host:"],
        ErrorKind::MissingRequiredArgument
    )]
    #[case::checksum_with_ignore_existing_only(
        &["diffcp", "-c", "-i", "a.txt", "ana@host:"],
        ErrorKind::MissingRequiredArgument
    )]
    fn a_wrong_command_line_is_a_usage_error(#[case] line: &[&str], #[case] kind: ErrorKind) {
        let error = parse(line).unwrap_err();

        assert_eq!(error.kind(), kind);
        assert_eq!(error.exit_code(), 2);
    }

    #[rstest]
    #[case::one_path(
        &["diffcp", "a.txt"],
        "error: give at least one <SOURCE>, and the <DESTINATION> after it"
    )]
    #[case::one_source(
        &["diffcp", "a.txt", "some\u{1b}/folder"],
        r"error: invalid value 'some\u{1b}/folder' for '<DESTINATION>': the destination must be `user@host:/path`"
    )]
    #[case::two_sources(
        &["diffcp", "ana@host:", "a.txt", "b.txt"],
        "error: invalid value 'b.txt' for '<DESTINATION>': the destination must be `user@host:/path`"
    )]
    fn the_error_names_the_wrong_part_of_the_line(#[case] line: &[&str], #[case] expected: &str) {
        let error = parse(line).unwrap_err().to_string();

        assert!(error.starts_with(expected), "{error}");
        assert!(error.contains("Usage: diffcp [OPTIONS] <SOURCE>... <DESTINATION>"));
    }

    #[cfg(unix)]
    #[test]
    fn a_destination_that_is_not_utf8_is_a_usage_error() {
        use std::os::unix::ffi::OsStringExt;
        let destination = OsString::from_vec(b"ana@host:/caf\xe9".to_vec());

        let error = parse(["diffcp".into(), "a.txt".into(), destination]).unwrap_err();

        assert_eq!(error.kind(), ErrorKind::ValueValidation);
        assert!(error.to_string().contains("not valid UTF-8"), "{error}");
    }
}
