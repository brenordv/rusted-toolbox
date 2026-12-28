//! The names a tool gives its data: its binaries, its files in a data folder, and the words
//! for the two parts of a record's key.

use crate::export::one_line;
use std::borrow::Cow;

/// Most characters of a record's source that an error message shows.
const MAX_SOURCE_CHARS: usize = 200;

/// The tool whose data this is: its binaries, which messages and the writer thread's name
/// carry, and its file names in a data folder.
#[derive(Clone, Copy, Debug)]
pub struct ToolNames {
    /// The command-line binary.
    pub cli: &'static str,
    /// The windowed binary.
    pub gui: &'static str,
    /// The archive's file name in a data folder.
    pub archive_file: &'static str,
    /// The secrets file's name in a data folder.
    pub secrets_file: &'static str,
}

/// How messages name the two parts of a record's key ("partition 3, sequence 42").
#[derive(Clone, Copy, Debug)]
pub struct KeyNames {
    pub source: &'static str,
    pub number: &'static str,
}

impl KeyNames {
    /// A key as messages show it: `<source name> <source>, <number name> <number>`, with the
    /// source through [`display_source`].
    pub(crate) fn describe(&self, source: &str, number: i64) -> String {
        format!(
            "{} {}, {} {number}",
            self.source,
            display_source(source),
            self.number
        )
    }
}

/// A record's source part as error text shows it: on one line (see [`one_line`]), cut to 200
/// characters with `...` appended when longer. A short single-line source comes back borrowed
/// and unchanged.
pub fn display_source(source: &str) -> Cow<'_, str> {
    let line = one_line(source);
    match line.char_indices().nth(MAX_SOURCE_CHARS) {
        None => line,
        Some((cut, _)) => Cow::Owned(format!("{}...", &line[..cut])),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use rstest::rstest;

    #[rstest]
    #[case::short("3".to_owned(), "3".to_owned())]
    #[case::line_break("a\nb".to_owned(), "a\\nb".to_owned())]
    #[case::long("é".repeat(300), format!("{}...", "é".repeat(200)))]
    fn display_source_cuts_long_sources_and_folds_line_breaks(
        #[case] source: String,
        #[case] expected: String,
    ) {
        assert_eq!(display_source(&source), expected);
    }

    #[test]
    fn a_short_single_line_source_is_borrowed() {
        assert!(matches!(display_source("3"), Cow::Borrowed("3")));
    }

    #[test]
    fn a_key_is_described_with_the_tools_names() {
        let keys = KeyNames {
            source: "partition",
            number: "sequence",
        };

        assert_eq!(keys.describe("3", 42), "partition 3, sequence 42");
    }
}
