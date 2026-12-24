//! The flag groups capture tools share. A tool flattens the groups it offers into its own
//! argument structs and passes its built command through [`worded`], which gives the flags
//! the tool's help text.

use crate::settings::parse_regex;
use crate::tool::ToolWords;
use chrono::{DateTime, Utc};
use clap::{Args, Command, ValueEnum};
use common_capture::filters::{
    TextFilter, TimeWindow, parse_time, parse_time_with_granularity, parse_window,
};
use common_capture_store::export::{DiskWriteMode, ExportFormat};

/// `-b`/`--base-data-folder`.
#[derive(Args, Debug, Default)]
pub struct BaseDataFolderArg {
    /// Data folder holding the archive and the secrets file
    #[arg(short = 'b', long = "base-data-folder", value_name = "PATH")]
    pub base_data_folder: Option<String>,
}

/// `--profile NAME`.
#[derive(Args, Debug, Default)]
pub struct ProfileFlag {
    /// Use the saved profile NAME (its config.json and data folder)
    // A plain String: the name rules are checked after clap, because a clap
    // value-parser error prints the raw value unescaped.
    #[arg(
        long = "profile",
        value_name = "NAME",
        conflicts_with = "base_data_folder"
    )]
    pub profile: Option<String>,
}

/// Body text conditions.
#[derive(Args, Debug, Default)]
pub struct TextFilterArgs {
    /// Comma-separated keywords; a message matches when its body contains any
    /// of them, ignoring case. Spaces around a keyword and empty items are
    /// ignored
    #[arg(long = "dump-filter", value_name = "KEYWORDS", value_delimiter = ',')]
    pub dump_filter: Option<Vec<String>>,

    /// Regular expression matched against the body, ignoring case unless the
    /// pattern starts with (?-i)
    #[arg(
        long = "filter-regex",
        value_name = "PATTERN",
        value_parser = parse_regex,
        conflicts_with = "dump_filter"
    )]
    pub filter_regex: Option<TextFilter>,
}

/// Time conditions; at most one per run.
#[derive(Args, Debug, Default)]
#[group(id = "time_filter", multiple = false)]
pub struct TimeFilterArgs {
    /// Only messages whose time is before TIME
    #[arg(long = "older-than", value_name = "TIME", value_parser = parse_time)]
    pub older_than: Option<DateTime<Utc>>,

    /// Only messages whose time is at or before TIME
    #[arg(long = "older-or-equal", value_name = "TIME", value_parser = parse_time)]
    pub older_or_equal: Option<DateTime<Utc>>,

    /// Only messages whose time is after TIME
    #[arg(long = "newer-than", value_name = "TIME", value_parser = parse_time)]
    pub newer_than: Option<DateTime<Utc>>,

    /// Only messages whose time is at or after TIME
    #[arg(long = "newer-or-equal", value_name = "TIME", value_parser = parse_time)]
    pub newer_or_equal: Option<DateTime<Utc>>,

    /// Only messages whose time is in the hour, minute, or second TIME names
    /// (12:00:00 is the hour, 12:34:00 the minute, 12:34:56 the second); a
    /// full timestamp is required
    #[arg(long = "during", value_name = "TIME", value_parser = parse_time_with_granularity)]
    pub during: Option<DateTime<Utc>>,

    /// Only messages whose time is from START to END, both included
    #[arg(long = "between", value_name = "START..END", value_parser = parse_window)]
    pub between: Option<TimeWindow>,
}

/// The flags that write message files during a capture.
#[derive(Args, Debug, Default)]
pub struct DiskArgs {
    /// Also write matching messages to files: as they arrive, or when the run
    /// ends [default: off]
    #[arg(long = "disk-mode", value_enum, value_name = "MODE")]
    pub disk_mode: Option<DiskModeArg>,

    /// Folder for message files, relative to the data folder unless absolute
    /// [default: inbound]
    #[arg(short = 'r', long = "received-msg-path", value_name = "PATH")]
    pub received_msg_path: Option<String>,

    /// Write only the message body to message files
    #[arg(long = "dump-content-only")]
    pub dump_content_only: bool,
}

/// The flags of an export, without the data folder and the filters.
#[derive(Args, Debug, Default)]
pub struct ExportFlags {
    /// File format [default: txt]
    #[arg(short = 'f', long = "export-format", value_enum, value_name = "FORMAT")]
    pub format: Option<FormatArg>,

    /// Folder for exported files, relative to the data folder unless absolute
    /// [default: exports]
    #[arg(long = "export-folder", value_name = "PATH")]
    pub export_folder: Option<String>,

    /// One file per month instead of one file per message
    #[arg(long = "condense-output")]
    pub condense_output: bool,

    /// Write the details (txt) or metadata columns (csv, json) with the body
    /// [default: true]
    #[arg(long = "include-metadata", value_name = "BOOL")]
    pub include_metadata: Option<bool>,

    /// Date folders and file names in local time instead of UTC
    #[arg(long = "use-local-time")]
    pub use_local_time: bool,

    /// Export messages again even when the export log says they were exported
    #[arg(short = 'i', long = "ignore-export-log")]
    pub ignore_export_log: bool,
}

/// `--disk-mode` values.
#[derive(Clone, Copy, Debug, PartialEq, Eq, ValueEnum)]
pub enum DiskModeArg {
    Off,
    Immediate,
    AtEnd,
}

impl From<DiskModeArg> for DiskWriteMode {
    fn from(mode: DiskModeArg) -> Self {
        match mode {
            DiskModeArg::Off => Self::Off,
            DiskModeArg::Immediate => Self::Immediate,
            DiskModeArg::AtEnd => Self::AtEnd,
        }
    }
}

/// `--export-format` values.
#[derive(Clone, Copy, Debug, PartialEq, Eq, ValueEnum)]
pub enum FormatArg {
    Txt,
    Csv,
    Json,
}

impl From<FormatArg> for ExportFormat {
    fn from(format: FormatArg) -> Self {
        match format {
            FormatArg::Txt => Self::Txt,
            FormatArg::Csv => Self::Csv,
            FormatArg::Json => Self::Json,
        }
    }
}

/// Sets the help of every shared flag that names the tool or its data, on `command` and on
/// its subcommands at any depth: the six time flags (from `words.units` and
/// `words.time_verb`), `-b` (from `words.data_folder`), and `--profile`
/// (`words.profile_help`). Flags are matched by their id; their order and everything else is
/// kept. A flag that carries a long help gets the same text there, so `-h` and `--help`
/// agree; a flag without one stays without, because a long help on any flag makes clap print
/// the whole `--help` of its command in the long layout.
pub fn worded(command: Command, words: &ToolWords) -> Command {
    command
        .mut_args(|arg| match flag_help(arg.get_id().as_str(), words) {
            Some(help) if arg.get_long_help().is_some() => arg.help(help.clone()).long_help(help),
            Some(help) => arg.help(help),
            None => arg,
        })
        .mut_subcommands(|subcommand| worded(subcommand, words))
}

/// The tool's help for the shared flag with this id; `None` for any other flag.
fn flag_help(id: &str, words: &ToolWords) -> Option<String> {
    let ToolWords {
        units, time_verb, ..
    } = words;
    match id {
        "older_than" => Some(format!("Only {units} {time_verb} before TIME")),
        "older_or_equal" => Some(format!("Only {units} {time_verb} at or before TIME")),
        "newer_than" => Some(format!("Only {units} {time_verb} after TIME")),
        "newer_or_equal" => Some(format!("Only {units} {time_verb} at or after TIME")),
        "during" => Some(format!(
            "Only {units} {time_verb} during the hour, minute, or second TIME names (12:00:00 \
             is the hour, 12:34:00 the minute, 12:34:56 the second); a full timestamp is required"
        )),
        "between" => Some(format!(
            "Only {units} {time_verb} from START to END, both included"
        )),
        "base_data_folder" => Some(format!(
            "Data folder holding the archive and the secrets file [default: {}]",
            words.data_folder
        )),
        "profile" => Some(words.profile_help.to_owned()),
        _ => None,
    }
}

#[cfg(test)]
mod tests;
