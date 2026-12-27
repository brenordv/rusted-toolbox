use crate::models::{DepCheckArgs, ExitCode, Format, Input};
use clap::Parser;
use clap::error::ErrorKind;
use common_cli::broken_pipe::{BrokenPipe, write_out};
use common_cli::common_tool_args::CommonToolArgsNoVerbose;
use common_cli::tool_log_level::ToolLogLevel;
use common_utils::string_utils::display_lines;
use dep_check_core::ecosystem::Ecosystem;
use std::ffi::OsString;
use std::io::Write;
use std::path::PathBuf;

/// The tool and its version, as the report names it.
pub const TOOL: &str = concat!("dep-check ", env!("CARGO_PKG_VERSION"));
/// The `User-Agent` of every request.
pub const USER_AGENT: &str = concat!(
    "dep-check/",
    env!("CARGO_PKG_VERSION"),
    " (+https://github.com/brenordv/rusted-toolbox)"
);

/// The three forms of the command line, as the help and every usage error show them.
const USAGE: &str = "dep-check [OPTIONS] --ecosystem <ECOSYSTEM> [PACKAGE]...
       dep-check [OPTIONS] --file <PATH>
       dep-check [OPTIONS] --all [--follow-links]";

/// The refusal for flags that do not name one way to give the packages.
pub const ONE_INPUT: &str = "give the packages one way: --ecosystem with a package list, --file, or --all; --follow-links goes with --all";

/// Checks packages of one ecosystem for known vulnerabilities.
///
/// Asks OSV.dev, deps.dev, and the GitHub Advisory Database about each package and prints one
/// merged report. A package without a version is checked at its latest version. With no PACKAGE, the packages are read
/// from stdin, one per line. With --file the packages come from one lock or project file, and
/// with --all from every such file under the current folder. No flag changes which services
/// are asked or where.
///
/// Exit codes: 0 nothing found, 1 vulnerabilities found, 2 usage or input error, 3 some
/// packages could not be checked or are not known, 4 no service answered.
#[derive(Parser, Debug)]
#[command(author, version, about, long_about, override_usage = USAGE)]
pub struct CliArgs {
    /// Packages as name or name@version; read from stdin, one per line, when none is given
    pub packages: Vec<String>,

    /// The packages' ecosystem: cargo, nuget, pypi, npm, rubygems (also rust, crates,
    /// crates.io, dotnet, csharp, c#, python, pip, node, javascript, js, typescript, ts, ruby,
    /// gem)
    #[arg(
        short,
        long,
        value_name = "ECOSYSTEM",
        value_parser = parse_ecosystem,
        required_unless_present_any = ["file", "all"]
    )]
    pub ecosystem: Option<Ecosystem>,

    /// Check the packages of one lock or project file: Cargo.lock, package-lock.json, uv.lock,
    /// pyproject.toml, a pip requirements file (*.txt), *.csproj, or *.props
    #[arg(long, value_name = "PATH", conflicts_with_all = ["all", "ecosystem", "packages"])]
    pub file: Option<PathBuf>,

    /// Check every lock and project file under the current folder
    #[arg(long, conflicts_with_all = ["file", "ecosystem", "packages"])]
    pub all: bool,

    /// With --all, follow links. A link can point outside the folder, so use this flag only
    /// for a project you trust
    #[arg(long, requires = "all", conflicts_with_all = ["file", "ecosystem", "packages"])]
    pub follow_links: bool,

    /// Output format
    #[arg(short, long, value_enum, default_value_t = Format::Text)]
    pub format: Format,

    #[command(flatten)]
    pub common: CommonToolArgsNoVerbose,
}

impl CliArgs {
    /// The parsed values without the logging flags.
    ///
    /// # Errors
    /// A usage error when the flags do not name exactly one way to give the packages.
    pub fn into_args(self) -> Result<DepCheckArgs, EarlyExit> {
        let no_packages = self.packages.is_empty();
        let input = match (self.ecosystem, self.file, self.all) {
            (Some(ecosystem), None, false) if !self.follow_links => Input::Packages {
                ecosystem,
                packages: self.packages,
            },
            (None, Some(path), false) if no_packages && !self.follow_links => Input::File(path),
            (None, None, true) if no_packages => Input::All {
                follow_links: self.follow_links,
            },
            _ => return Err(EarlyExit::usage(ONE_INPUT.to_owned())),
        };
        Ok(DepCheckArgs {
            input,
            format: self.format,
        })
    }
}

fn parse_ecosystem(text: &str) -> Result<Ecosystem, String> {
    text.parse::<Ecosystem>()
}

/// Refuses the flags that would put something other than the report on stdout when it holds
/// JSON: log lines (`--log-to-console`) and the header block (`--app-header`).
///
/// # Errors
/// The line to show, naming the flag.
pub fn check_stdout(args: &CliArgs) -> Result<(), String> {
    if args.format != Format::Json {
        return Ok(());
    }
    if args.common.log_to_stdout {
        return Err(
            "--log-to-console writes log lines to stdout, which holds the JSON report; leave it out, or use --log-to-file".to_owned(),
        );
    }
    if args.common.app_header {
        return Err(
            "--app-header prints to stdout, which holds the JSON report; leave it out with --format json".to_owned(),
        );
    }
    Ok(())
}

/// What to print, and where, when the command line ends the run before a check.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EarlyExit {
    pub text: String,
    /// Help and the version go to stdout; everything else to stderr.
    pub to_stdout: bool,
    pub code: i32,
}

impl EarlyExit {
    fn usage(text: String) -> Self {
        Self {
            text,
            to_stdout: false,
            code: ExitCode::Usage.code(),
        }
    }

    /// Writes the text and a line end to `out`, and gives the code to exit with: the one the
    /// command line earned, also when the reader closed the pipe, or 4 when `out` cannot be
    /// written.
    pub fn print<W: Write>(&self, out: &mut W) -> i32 {
        match write_out(out, format!("{}\n", self.text).as_bytes()) {
            Ok(()) => self.code,
            Err(error) if error.is::<BrokenPipe>() => self.code,
            Err(_) => ExitCode::Failed.code(),
        }
    }
}

/// The refusal for `--help` or `--version` among other arguments.
pub const HELP_STANDS_ALONE: &str = "--help and --version must stand alone; to check a package list that may hold a dash name, put the packages after --";

/// Parses `argv` (the program name first) without exiting.
///
/// `--help` and `--version` are honored only as the one argument: in a package list built by a
/// script they would otherwise print and exit 0 with nothing checked. clap's error text is put
/// on clean lines, since it quotes the argument it refused.
///
/// # Errors
/// What to print and the code to exit with, when the run ends here.
pub fn parse_command_line<I, T>(argv: I) -> Result<CliArgs, EarlyExit>
where
    I: IntoIterator<Item = T>,
    T: Into<OsString> + Clone,
{
    let argv: Vec<OsString> = argv.into_iter().map(Into::into).collect();
    let error = match CliArgs::try_parse_from(&argv) {
        Ok(args) => {
            check_stdout(&args).map_err(EarlyExit::usage)?;
            return Ok(args);
        }
        Err(error) => error,
    };
    let text = display_lines(&error.to_string());
    match error.kind() {
        ErrorKind::DisplayHelp | ErrorKind::DisplayVersion if argv.len() == 2 => Err(EarlyExit {
            text,
            to_stdout: true,
            code: error.exit_code(),
        }),
        ErrorKind::DisplayHelp | ErrorKind::DisplayVersion => {
            Err(EarlyExit::usage(HELP_STANDS_ALONE.to_owned()))
        }
        // clap's ErrorKind is non-exhaustive; every other kind is a usage error clap words itself.
        _ => Err(EarlyExit {
            text,
            to_stdout: false,
            code: error.exit_code(),
        }),
    }
}

/// Parses the command line, refuses flags that would mix with a JSON report, and boots logging
/// at the house default: warnings and errors on stderr.
///
/// # Errors
/// What to print and the code to exit with when the run ends before a check; logging is not
/// booted then.
pub fn initialize() -> Result<DepCheckArgs, EarlyExit> {
    let cli = parse_command_line(std::env::args_os())?;
    let common = cli.common.clone();
    let args = cli.into_args()?;
    common.app_boot_up_with_level(
        env!("CARGO_PKG_NAME"),
        env!("CARGO_PKG_VERSION"),
        ToolLogLevel::Warn,
        "<unused>",
        false,
        None::<fn()>,
    );
    Ok(args)
}

#[cfg(test)]
mod tests {
    use super::*;
    use clap::CommandFactory;
    use common_cli::test_writers::{ClosedPipe, FailingDisk};
    use dep_check_core::ecosystem::ALIASES;
    use rstest::rstest;

    fn ecosystem_help_words() -> Vec<String> {
        let command = CliArgs::command();
        let ecosystem = command
            .get_arguments()
            .find(|argument| argument.get_id() == "ecosystem")
            .unwrap();
        ecosystem
            .get_help()
            .unwrap()
            .to_string()
            .split(|c: char| c.is_whitespace() || matches!(c, ',' | '(' | ')' | ':'))
            .filter(|word| !word.is_empty())
            .map(str::to_owned)
            .collect()
    }

    #[rstest]
    #[case::help(&["dep-check", "--help"])]
    #[case::short_help(&["dep-check", "-h"])]
    #[case::version(&["dep-check", "--version"])]
    #[case::short_version(&["dep-check", "-V"])]
    fn help_or_version_alone_prints_to_stdout_and_exits_0(#[case] command_line: &[&str]) {
        let early = parse_command_line(command_line).unwrap_err();

        assert_eq!((early.to_stdout, early.code), (true, 0));
    }

    #[rstest]
    #[case::version_among_packages(&["dep-check", "-e", "cargo", "tokio@1.20.0", "--version"])]
    #[case::help_among_packages(&["dep-check", "-e", "cargo", "-h", "serde"])]
    #[case::help_after_the_ecosystem(&["dep-check", "-e", "cargo", "--help"])]
    fn help_or_version_among_other_arguments_is_a_usage_error(#[case] command_line: &[&str]) {
        let early = parse_command_line(command_line).unwrap_err();

        assert_eq!(
            early,
            EarlyExit {
                text: HELP_STANDS_ALONE.to_owned(),
                to_stdout: false,
                code: 2
            }
        );
    }

    #[test]
    fn an_early_exit_keeps_its_code_on_a_closed_pipe_and_gives_4_on_a_failed_write() {
        let help = parse_command_line(["dep-check", "--help"]).unwrap_err();
        let mut written = Vec::new();

        assert_eq!(help.print(&mut written), 0);
        assert_eq!(
            String::from_utf8(written).unwrap(),
            help.text.clone() + "\n"
        );
        assert_eq!(help.print(&mut ClosedPipe), 0);
        assert_eq!(help.print(&mut FailingDisk), 4);
    }

    #[test]
    fn a_dash_name_after_the_separator_is_a_package() {
        let args = parse_command_line(["dep-check", "-e", "cargo", "--", "--help"]).unwrap();

        assert_eq!(args.packages, ["--help"]);
    }

    #[test]
    fn a_refused_argument_is_shown_on_clean_lines() {
        let early =
            parse_command_line(["dep-check", "-e", "cargo", "--x\u{1b}]0;owned\u{7}"]).unwrap_err();

        assert_eq!((early.to_stdout, early.code), (false, 2));
        assert!(!early.text.contains('\u{1b}'), "{:?}", early.text);
        assert!(!early.text.contains('\u{7}'), "{:?}", early.text);
    }

    #[test]
    fn a_json_run_with_log_lines_on_stdout_is_a_usage_error() {
        let early = parse_command_line([
            "dep-check",
            "-e",
            "cargo",
            "--format",
            "json",
            "--log-to-console",
        ])
        .unwrap_err();

        assert_eq!((early.to_stdout, early.code), (false, 2));
        assert!(early.text.starts_with("--log-to-console"), "{}", early.text);
    }

    #[test]
    fn cli_definition_has_no_conflicting_flags() {
        CliArgs::command().debug_assert();
    }

    #[rstest]
    #[case::short(&["dep-check", "-e", "cargo", "a", "b"], Ecosystem::Cargo, 2)]
    #[case::long_alias(&["dep-check", "--ecosystem", "rust", "a"], Ecosystem::Cargo, 1)]
    #[case::no_packages(&["dep-check", "-e", "npm"], Ecosystem::Npm, 0)]
    fn ecosystem_and_packages_parse(
        #[case] command_line: &[&str],
        #[case] ecosystem: Ecosystem,
        #[case] packages: usize,
    ) {
        let args = CliArgs::try_parse_from(command_line)
            .unwrap()
            .into_args()
            .unwrap();

        let Input::Packages {
            ecosystem: parsed,
            packages: list,
        } = args.input
        else {
            panic!("not a package list: {:?}", args.input);
        };
        assert_eq!((parsed, list.len()), (ecosystem, packages));
    }

    #[test]
    fn every_ecosystem_word_parses_and_is_in_the_help() {
        let help = ecosystem_help_words();

        for (alias, ecosystem) in ALIASES {
            let args = CliArgs::try_parse_from(["dep-check", "-e", alias]).unwrap();
            assert_eq!(args.ecosystem, Some(*ecosystem), "{alias}");
            assert!(
                help.iter().any(|word| word == alias),
                "{alias} is not a word of the --ecosystem help: {help:?}"
            );
        }
    }

    #[test]
    fn a_missing_ecosystem_is_a_usage_error() {
        let error = CliArgs::try_parse_from(["dep-check", "serde"]).unwrap_err();

        assert_eq!(error.kind(), ErrorKind::MissingRequiredArgument);
    }

    #[test]
    fn an_unknown_ecosystem_lists_the_five() {
        let error = CliArgs::try_parse_from(["dep-check", "-e", "cobol", "x"]).unwrap_err();

        assert!(
            error
                .to_string()
                .contains("use one of: cargo, nuget, pypi, npm, rubygems"),
            "{error}"
        );
    }

    #[rstest]
    #[case::default(&["dep-check", "-e", "cargo"], Format::Text)]
    #[case::json(&["dep-check", "-e", "cargo", "--format", "json"], Format::Json)]
    #[case::short(&["dep-check", "-e", "cargo", "-f", "json"], Format::Json)]
    fn the_format_parses_and_defaults_to_text(
        #[case] command_line: &[&str],
        #[case] format: Format,
    ) {
        let args = CliArgs::try_parse_from(command_line).unwrap();

        assert_eq!(args.format, format);
    }

    #[rstest]
    #[case::log_to_console("--log-to-console", "--log-to-console")]
    #[case::app_header("--app-header", "--app-header")]
    fn json_refuses_a_flag_that_writes_to_stdout(#[case] flag: &str, #[case] named: &str) {
        let args = CliArgs::try_parse_from(["dep-check", "-e", "cargo", "--format", "json", flag])
            .unwrap();

        let refused = check_stdout(&args).unwrap_err();

        assert!(refused.starts_with(named), "{refused}");
    }

    #[rstest]
    #[case::log_to_console("--log-to-console")]
    #[case::app_header("--app-header")]
    fn text_takes_the_flags_json_refuses(#[case] flag: &str) {
        let args = CliArgs::try_parse_from(["dep-check", "-e", "cargo", flag]).unwrap();

        assert_eq!(check_stdout(&args), Ok(()));
    }

    #[test]
    fn a_missing_ecosystem_names_the_flag_and_shows_the_three_forms() {
        let early = parse_command_line(["dep-check", "serde"]).unwrap_err();

        assert_eq!((early.to_stdout, early.code), (false, 2));
        assert!(
            early.text.contains("--ecosystem <ECOSYSTEM>"),
            "{}",
            early.text
        );
        for form in [
            "dep-check [OPTIONS] --file <PATH>",
            "dep-check [OPTIONS] --all [--follow-links]",
        ] {
            assert!(early.text.contains(form), "{}", early.text);
        }
    }

    #[test]
    fn a_file_parses_to_its_path() {
        let args = CliArgs::try_parse_from(["dep-check", "--file", "src/Cargo.lock"])
            .unwrap()
            .into_args()
            .unwrap();

        assert_eq!(args.input, Input::File(PathBuf::from("src/Cargo.lock")));
    }

    #[rstest]
    #[case::alone(&["dep-check", "--all"], false)]
    #[case::following_links(&["dep-check", "--all", "--follow-links"], true)]
    fn all_parses_with_and_without_follow_links(
        #[case] command_line: &[&str],
        #[case] follow_links: bool,
    ) {
        let args = CliArgs::try_parse_from(command_line)
            .unwrap()
            .into_args()
            .unwrap();

        assert_eq!(args.input, Input::All { follow_links });
    }

    #[rstest]
    #[case::file_with_an_ecosystem(&["dep-check", "--file", "Cargo.lock", "-e", "cargo"])]
    #[case::file_with_packages(&["dep-check", "--file", "Cargo.lock", "serde"])]
    #[case::file_with_all(&["dep-check", "--file", "Cargo.lock", "--all"])]
    #[case::all_with_an_ecosystem(&["dep-check", "--all", "-e", "cargo"])]
    #[case::all_with_packages(&["dep-check", "--all", "serde"])]
    #[case::follow_links_with_a_file(&["dep-check", "--file", "Cargo.lock", "--follow-links"])]
    #[case::follow_links_with_an_ecosystem(&["dep-check", "-e", "cargo", "--follow-links"])]
    fn two_ways_to_give_the_packages_are_a_usage_error(#[case] command_line: &[&str]) {
        let error = CliArgs::try_parse_from(command_line).unwrap_err();

        assert_eq!(error.kind(), ErrorKind::ArgumentConflict);
    }

    #[test]
    fn follow_links_alone_is_a_usage_error() {
        let error = CliArgs::try_parse_from(["dep-check", "--follow-links"]).unwrap_err();

        assert_eq!(error.kind(), ErrorKind::MissingRequiredArgument);
    }

    fn cli(ecosystem: Option<Ecosystem>, file: Option<&str>, all: bool) -> CliArgs {
        CliArgs {
            packages: Vec::new(),
            ecosystem,
            file: file.map(PathBuf::from),
            all,
            follow_links: false,
            format: Format::Text,
            common: CommonToolArgsNoVerbose::default(),
        }
    }

    #[rstest]
    #[case::no_input(cli(None, None, false))]
    #[case::file_and_all(cli(None, Some("Cargo.lock"), true))]
    #[case::ecosystem_and_file(cli(Some(Ecosystem::Cargo), Some("Cargo.lock"), false))]
    #[case::ecosystem_and_all(cli(Some(Ecosystem::Cargo), None, true))]
    #[case::file_with_packages(CliArgs {
        packages: vec!["serde".to_owned()],
        ..cli(None, Some("Cargo.lock"), false)
    })]
    #[case::all_with_packages(CliArgs {
        packages: vec!["serde".to_owned()],
        ..cli(None, None, true)
    })]
    #[case::follow_links_with_a_file(CliArgs {
        follow_links: true,
        ..cli(None, Some("Cargo.lock"), false)
    })]
    #[case::follow_links_with_an_ecosystem(CliArgs {
        follow_links: true,
        ..cli(Some(Ecosystem::Cargo), None, false)
    })]
    fn values_that_name_no_single_input_are_a_usage_error(#[case] values: CliArgs) {
        let early = values.into_args().unwrap_err();

        assert_eq!(
            early,
            EarlyExit {
                text: ONE_INPUT.to_owned(),
                to_stdout: false,
                code: 2
            }
        );
    }

    #[rstest]
    #[case::osv_url("--osv-url")]
    #[case::base_url("--base-url")]
    #[case::url("--url")]
    #[case::server("--server")]
    fn no_flag_points_a_query_elsewhere(#[case] flag: &str) {
        let result = CliArgs::try_parse_from(["dep-check", "-e", "cargo", flag, "x", "serde"]);

        assert_eq!(result.unwrap_err().kind(), ErrorKind::UnknownArgument);
    }
}
