use crate::models::{InputSource, Selection, TotalMode, WcConfig};
use clap::Parser;
use common_cli::common_tool_args::CommonToolArgs;

/// Print newline, word, and byte counts for each FILE.
///
/// Mimics the GNU `wc` command. With more than one FILE, also prints a line with the total
/// counts. With no FILE, or when FILE is -, reads standard input.
#[derive(Parser, Debug)]
#[command(author, version, about, long_about, args_override_self = true)]
pub struct CliArgs {
    /// Print the byte counts
    #[arg(short = 'c', long = "bytes")]
    pub bytes: bool,

    /// Print the character counts
    #[arg(short = 'm', long = "chars")]
    pub chars: bool,

    /// Print the newline counts
    #[arg(short = 'l', long = "lines")]
    pub lines: bool,

    /// Print the maximum display width
    #[arg(short = 'L', long = "max-line-length")]
    pub max_line_length: bool,

    /// Print the word counts
    #[arg(short = 'w', long = "words")]
    pub words: bool,

    /// Read the input file names, separated by NUL, from file F; with `-`, read the names from
    /// standard input
    #[arg(long = "files0-from", value_name = "F", conflicts_with = "files")]
    pub files0_from: Option<String>,

    /// When to print a line with total counts
    #[arg(long = "total", value_name = "WHEN", value_enum, default_value_t = TotalMode::Auto)]
    pub total: TotalMode,

    /// Accepted for GNU compatibility; has no effect in this port
    #[arg(long = "debug")]
    pub debug: bool,

    /// Files to read; with none (or `-`) reads standard input
    #[arg(value_name = "FILE", num_args = 0..)]
    pub files: Vec<String>,

    #[command(flatten)]
    pub common: CommonToolArgs,
}

/// Turns the parsed arguments into a configuration. No count flag selects lines, words, and bytes.
pub fn build_wc_config(args: &CliArgs) -> WcConfig {
    let any = args.bytes || args.chars || args.lines || args.max_line_length || args.words;
    let selection = Selection {
        lines: args.lines || !any,
        words: args.words || !any,
        chars: args.chars,
        bytes: args.bytes || !any,
        max_line_length: args.max_line_length,
    };
    let source = match &args.files0_from {
        Some(name) => InputSource::NameList(name.clone()),
        None => InputSource::Operands(args.files.clone()),
    };
    WcConfig {
        selection,
        total: args.total,
        source,
    }
}

/// Parses the command line, starts the logging, and returns the configuration.
pub fn initialize() -> WcConfig {
    let args = CliArgs::parse();

    args.common.app_boot_up(
        env!("CARGO_PKG_NAME"),
        env!("CARGO_PKG_VERSION"),
        false,
        false,
        Some(|| {}),
    );

    build_wc_config(&args)
}

#[cfg(test)]
mod tests {
    use super::*;
    use clap::CommandFactory;
    use clap::error::ErrorKind;

    fn config(argv: &[&str]) -> WcConfig {
        build_wc_config(&CliArgs::try_parse_from(argv).unwrap())
    }

    #[test]
    fn cli_definition_has_no_conflicting_flags() {
        CliArgs::command().debug_assert();
    }

    #[test]
    fn no_count_flag_selects_lines_words_and_bytes() {
        let expected = WcConfig {
            selection: Selection {
                lines: true,
                words: true,
                chars: false,
                bytes: true,
                max_line_length: false,
            },
            total: TotalMode::Auto,
            source: InputSource::Operands(Vec::new()),
        };

        assert_eq!(config(&["wc"]), expected);
    }

    #[test]
    fn repeated_flags_are_accepted_and_the_last_total_wins() {
        let lines_only = Selection {
            lines: true,
            words: false,
            chars: false,
            bytes: false,
            max_line_length: false,
        };
        assert_eq!(config(&["wc", "--debug", "-l", "-l"]).selection, lines_only);

        let totals = config(&["wc", "--total=never", "--total=only"]);
        assert_eq!(totals.total, TotalMode::Only);
    }

    #[test]
    fn files_between_flags_are_all_kept() {
        let config = config(&["wc", "a", "-l", "b", "c", "-c", "d"]);

        let names = ["a", "b", "c", "d"].map(String::from).to_vec();
        assert_eq!(config.source, InputSource::Operands(names));
    }

    #[test]
    fn name_list_refuses_file_operands() {
        let error = CliArgs::try_parse_from(["wc", "--files0-from=x", "y"]).unwrap_err();

        assert_eq!(error.kind(), ErrorKind::ArgumentConflict);
    }
}
