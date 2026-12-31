//! The lines that a run prints, and its counts.

use crate::models::{CopyReason, LocalFile};
use anyhow::Error;
use common_cli::status_output::StatusOutput;
use common_utils::string_utils::{format_bytes_to_string, format_thousands};
use std::io::Write;
use tracing::error;

/// Counts what happens to the files and tells the user. Lines about the copy go to `out`, and errors
/// go to the log. A closed `out` changes nothing in the counts.
pub struct Report<W: Write> {
    out: StatusOutput<W>,
    verbose: bool,
    /// The number of files of the run. `None` until every file has a decision.
    files: Option<u64>,
    copied: u64,
    copied_bytes: u64,
    skipped: u64,
    failed: u64,
}

impl<W: Write> Report<W> {
    pub fn new(out: W, verbose: bool) -> Self {
        Self {
            out: StatusOutput::new(out),
            verbose,
            files: None,
            copied: 0,
            copied_bytes: 0,
            skipped: 0,
            failed: 0,
        }
    }

    /// Records that the tool knows what to do with each of the `files`.
    pub fn decided(&mut self, files: u64) {
        self.files = Some(files);
    }

    /// Says that the copy of `file` starts, when each file gets a line.
    pub fn copying(&mut self, file: &LocalFile, reason: CopyReason) {
        if self.verbose {
            let line = format!("copy {} ({reason})\n", file.shown_path());
            self.out.show(&line);
        }
    }

    pub fn copied(&mut self, bytes: u64) {
        self.copied += 1;
        self.copied_bytes += bytes;
    }

    /// Counts a file that was not copied and logs why.
    pub fn failed(&mut self, error: &Error) {
        self.failed += 1;
        error!("{error:#}");
    }

    pub fn all_ok(&self) -> bool {
        self.failed == 0
    }

    /// Prints the summary of a run that reached its end.
    pub fn finish(&mut self) {
        let line = format!("{}.\n", self.counts());
        self.out.show(&line);
    }

    /// Prints the summary of a run that ended before its last file.
    pub fn stopped_early(&mut self) {
        let line = match self.files {
            None => "Stopped early. No file was copied.\n".to_owned(),
            Some(files) => format!(
                "Stopped early. {}, not reached {}.\n",
                self.counts(),
                format_thousands(files - self.copied - self.skipped - self.failed)
            ),
        };
        self.out.show(&line);
    }

    fn counts(&self) -> String {
        format!(
            "Copied {} {} ({}), skipped {}, failed {}",
            format_thousands(self.copied),
            if self.copied == 1 { "file" } else { "files" },
            format_bytes_to_string(self.copied_bytes),
            format_thousands(self.skipped),
            format_thousands(self.failed)
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use anyhow::anyhow;
    use common_cli::test_writers::ClosedPipe;
    use std::path::PathBuf;

    fn file(path: &str) -> LocalFile {
        LocalFile {
            path: PathBuf::from(path),
            name: path.to_owned(),
            size: 0,
            modified: None,
            mode: None,
        }
    }

    fn printed(verbose: bool, use_report: impl FnOnce(&mut Report<&mut Vec<u8>>)) -> String {
        let mut out = Vec::new();
        use_report(&mut Report::new(&mut out, verbose));
        String::from_utf8(out).unwrap()
    }

    #[test]
    fn finish_prints_the_counts() {
        let text = printed(false, |report| {
            report.decided(1_205);
            for _ in 0..1_204 {
                report.copied(1024);
            }
            report.failed(&anyhow!("refused"));
            report.finish();
        });

        assert_eq!(text, "Copied 1,204 files (1.18 MB), skipped 0, failed 1.\n");
    }

    #[test]
    fn finish_says_file_for_one_file() {
        let text = printed(false, |report| {
            report.copied(5);
            report.finish();
        });

        assert_eq!(text, "Copied 1 file (5 bytes), skipped 0, failed 0.\n");
    }

    #[test]
    fn stopped_early_says_that_nothing_was_copied_before_the_files_are_decided() {
        let text = printed(false, |report| report.stopped_early());

        assert_eq!(text, "Stopped early. No file was copied.\n");
    }

    #[test]
    fn stopped_early_counts_the_files_that_were_not_reached() {
        let text = printed(false, |report| {
            report.decided(5_000);
            report.copied(1);
            report.failed(&anyhow!("refused"));
            report.stopped_early();
        });

        assert_eq!(
            text,
            "Stopped early. Copied 1 file (1 bytes), skipped 0, failed 1, not reached 4,998.\n"
        );
    }

    #[test]
    fn copying_prints_a_line_only_when_verbose() {
        let copy = |report: &mut Report<&mut Vec<u8>>| {
            report.copying(&file("a.txt"), CopyReason::New);
            report.copying(&file("b\u{1b}[2J.txt"), CopyReason::Overwrites);
        };

        assert_eq!(printed(false, copy), "");
        assert_eq!(
            printed(true, copy),
            "copy a.txt (new)\ncopy b\\u{1b}[2J.txt (overwrites)\n"
        );
    }

    #[test]
    fn a_closed_stdout_does_not_change_the_counts() {
        let mut report = Report::new(ClosedPipe, true);

        report.copying(&file("a.txt"), CopyReason::New);
        report.copied(5);
        report.finish();

        assert!(report.all_ok());
        assert_eq!(
            report.counts(),
            "Copied 1 file (5 bytes), skipped 0, failed 0"
        );
    }
}
