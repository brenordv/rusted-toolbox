use crate::models::{CopyConfig, shown_path};
use crate::remote_target::RemoteTarget;
use clap::Parser;
use common_cli::common_tool_args::CommonToolArgs;
use common_cli::header_format::format_config_item;
use common_utils::string_utils::escape_for_terminal_display;
use std::path::PathBuf;

/// The variable that holds the name of the logged-in user.
#[cfg(windows)]
const USER_VARIABLE: &str = "USERNAME";
#[cfg(not(windows))]
const USER_VARIABLE: &str = "USER";

/// Copy a file to a remote machine over SSH.
///
/// The file is written in place. A file that exists on the server is overwritten. The tool never
/// deletes or renames a file on the server.
#[derive(Parser, Debug)]
#[command(author, version, about, long_about, arg_required_else_help = true)]
struct CliArgs {
    /// The local file to copy
    #[arg(value_name = "SOURCE")]
    source: PathBuf,

    /// Where to copy it: `[user@]host:[path]`
    ///
    /// The path is a folder when it ends in `/`, or when it is a folder on the server. Otherwise it is
    /// the name of the new file. An empty path and `~` are your home folder on the server. Put an IPv6
    /// address in brackets: `user@[::1]:/path`. Without `user@`, the tool uses the name of the local
    /// user.
    #[arg(value_name = "DESTINATION", value_parser = parse_destination)]
    destination: RemoteTarget,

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

fn parse_destination(text: &str) -> anyhow::Result<RemoteTarget> {
    RemoteTarget::parse(text, std::env::var(USER_VARIABLE).ok())
}

/// Parses the command line, starts the logging, and returns the settings of the run. A wrong command
/// line prints its error and ends the program with exit code 2.
pub fn initialize() -> CopyConfig {
    let args = CliArgs::parse();
    let config = CopyConfig {
        source: args.source,
        destination: args.destination,
        port: args.port,
        identity: args.identity,
        verbose: args.common.verbose,
    };

    args.common.app_boot_up(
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

    println!(
        "{}",
        format_config_item("Source", shown_path(&config.source))
    );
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
}

#[cfg(test)]
mod tests {
    use super::*;
    use clap::CommandFactory;
    use clap::error::ErrorKind;
    use rstest::rstest;

    #[test]
    fn cli_definition_has_no_conflicting_flags() {
        CliArgs::command().debug_assert();
    }

    #[test]
    fn defaults_are_applied() {
        let args = CliArgs::try_parse_from(["diffcp", "a.txt", "ana@host:/srv"]).unwrap();

        assert_eq!(args.source, PathBuf::from("a.txt"));
        assert_eq!(args.destination.host, "host");
        assert_eq!(args.port, 22);
        assert_eq!(args.identity, None);
        assert!(!args.common.verbose);
    }

    #[test]
    fn port_and_identity_are_read() {
        let args = CliArgs::try_parse_from([
            "diffcp",
            "-P",
            "2222",
            "--identity",
            "key-file",
            "a.txt",
            "ana@host:",
        ])
        .unwrap();

        assert_eq!(args.port, 2222);
        assert_eq!(args.identity, Some(PathBuf::from("key-file")));
    }

    #[rstest]
    #[case::no_destination(&["diffcp", "a.txt"], ErrorKind::MissingRequiredArgument)]
    #[case::local_destination(&["diffcp", "a.txt", "some/folder"], ErrorKind::ValueValidation)]
    #[case::port_zero(&["diffcp", "-P", "0", "a.txt", "ana@host:"], ErrorKind::ValueValidation)]
    fn a_wrong_command_line_is_a_usage_error(#[case] args: &[&str], #[case] kind: ErrorKind) {
        let error = CliArgs::try_parse_from(args).unwrap_err();

        assert_eq!(error.kind(), kind);
        assert_eq!(error.exit_code(), 2);
    }

    #[test]
    fn a_wrong_destination_says_what_it_must_be() {
        let error = CliArgs::try_parse_from(["diffcp", "a.txt", "some/folder"]).unwrap_err();

        assert!(
            error.to_string().contains("must be `user@host:/path`"),
            "{error}"
        );
    }
}
