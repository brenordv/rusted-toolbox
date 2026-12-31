use clap::ValueEnum;

/// When to print a line with the total counts.
#[derive(Debug, Clone, Copy, PartialEq, Eq, ValueEnum)]
pub enum TotalMode {
    Auto,
    Always,
    Only,
    Never,
}

impl TotalMode {
    /// Whether a run over `entry_count` inputs ends with the total counts.
    pub fn prints_total(self, entry_count: usize) -> bool {
        match self {
            TotalMode::Never => false,
            TotalMode::Auto => entry_count > 1,
            TotalMode::Always | TotalMode::Only => true,
        }
    }
}

/// The counts to print.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Selection {
    pub lines: bool,
    pub words: bool,
    pub chars: bool,
    pub bytes: bool,
    pub max_line_length: bool,
}

impl Selection {
    /// The selected counts, always in the order lines, words, chars, bytes, maximum line length.
    pub fn values(&self, counts: &Counts) -> Vec<u64> {
        [
            (self.lines, counts.lines),
            (self.words, counts.words),
            (self.chars, counts.chars),
            (self.bytes, counts.bytes),
            (self.max_line_length, counts.max_line_length),
        ]
        .into_iter()
        .filter_map(|(selected, value)| selected.then_some(value))
        .collect()
    }

    /// How many counts are selected.
    pub fn len(&self) -> usize {
        self.values(&Counts::default()).len()
    }
}

/// The counts of one input, or the totals of several.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Counts {
    pub lines: u64,
    pub words: u64,
    pub chars: u64,
    pub bytes: u64,
    pub max_line_length: u64,
}

impl Counts {
    /// Adds the counts of another input. A sum stops at `u64::MAX`, and the maximum line
    /// length is the larger of the two.
    pub fn add(&mut self, other: &Counts) {
        self.lines = self.lines.saturating_add(other.lines);
        self.words = self.words.saturating_add(other.words);
        self.chars = self.chars.saturating_add(other.chars);
        self.bytes = self.bytes.saturating_add(other.bytes);
        self.max_line_length = self.max_line_length.max(other.max_line_length);
    }
}

/// Where the names of the inputs come from.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum InputSource {
    /// The FILE operands; none means standard input.
    Operands(Vec<String>),
    /// A file with NUL-separated names; `-` means standard input.
    NameList(String),
}

/// What to count, and what to print.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WcConfig {
    pub selection: Selection,
    pub total: TotalMode,
    pub source: InputSource,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn values_keep_the_fixed_order() {
        let all = Selection {
            lines: true,
            words: true,
            chars: true,
            bytes: true,
            max_line_length: true,
        };
        let counts = Counts {
            lines: 1,
            words: 2,
            chars: 3,
            bytes: 4,
            max_line_length: 5,
        };

        assert_eq!(all.values(&counts), [1, 2, 3, 4, 5]);
    }

    #[test]
    fn add_saturates_the_sums_and_keeps_the_longest_line() {
        let mut totals = Counts {
            lines: u64::MAX,
            max_line_length: 7,
            ..Counts::default()
        };

        totals.add(&Counts {
            lines: 1,
            words: 2,
            max_line_length: 3,
            ..Counts::default()
        });

        let expected = Counts {
            lines: u64::MAX,
            words: 2,
            max_line_length: 7,
            ..Counts::default()
        };
        assert_eq!(totals, expected);
    }
}
