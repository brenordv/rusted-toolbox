//! The lines that a run prints, and its counts.

use crate::models::FileCopy;
use crate::progress::Progress;
use anyhow::{Error, anyhow};
use common_cli::status_output::StatusOutput;
use common_utils::string_utils::{
    escape_for_terminal_display, format_bytes_to_string, format_thousands,
};
use std::collections::BTreeMap;
use std::io::Write;
use tracing::error;

/// Counts what happens to the files and tells the user. Lines about the copy go to `out`, and errors
/// go to the log. A closed `out` changes nothing in the counts.
///
/// Every file ends in one of the counts. Until then it waits.
pub struct Report<W: Write> {
    out: StatusOutput<W>,
    verbose: bool,
    /// Whether the run only says what it would do. A file that would be copied counts as copied.
    dry_run: bool,
    /// The number of files without a result. `None` until every file has a decision.
    waiting: Option<u64>,
    /// The files that are open on the server: the path there, and both paths as text.
    open: BTreeMap<String, String>,
    copied: u64,
    copied_bytes: u64,
    /// How many of the copied files passed the check on the server. `None` when the run checks none.
    verified: Option<u64>,
    skipped: u64,
    failed: u64,
    progress: Progress,
}

impl<W: Write> Report<W> {
    pub fn new(out: W, verbose: bool, dry_run: bool) -> Self {
        Self {
            out: StatusOutput::new(out),
            verbose,
            dry_run,
            waiting: None,
            open: BTreeMap::new(),
            copied: 0,
            copied_bytes: 0,
            verified: None,
            skipped: 0,
            failed: 0,
            progress: Progress::hidden(),
        }
    }

    /// The progress bar of the run. A line that is printed while it shows must go through its
    /// [`print`](Progress::print).
    pub fn progress(&self) -> &Progress {
        &self.progress
    }

    /// Makes the summary tell how many copied files passed the check on the server.
    pub fn count_checks(&mut self) {
        self.verified = Some(0);
    }

    /// Records that the tool knows what the server has of the `files`. They wait for their result.
    pub fn decided(&mut self, files: u64) {
        self.waiting = Some(files);
    }

    /// Counts entries that are never copied. They are no files that wait.
    pub fn skipped(&mut self, entries: u64) {
        self.skipped += entries;
    }

    /// Counts a file that waits and is not copied, because the server keeps what it has.
    pub fn left_alone(&mut self) {
        self.settle(1);
        self.skipped += 1;
    }

    /// Says that the folder `path` is created on the server.
    pub fn creating(&mut self, path: &str) {
        self.action(&format!(
            "create folder {}",
            escape_for_terminal_display(path)
        ));
    }

    /// Says that a copy starts.
    pub fn copying(&mut self, copy: &FileCopy) {
        self.action(&format!(
            "copy {} ({})",
            copy.local.shown_path(),
            copy.reason
        ));
    }

    /// Prints a line about one action, when each action gets one.
    fn action(&mut self, text: &str) {
        let line = if self.dry_run {
            format!("would {text}\n")
        } else if self.verbose {
            format!("{text}\n")
        } else {
            return;
        };
        self.progress.print(|| self.out.show(&line));
    }

    fn log(&self, error: &Error) {
        self.progress.print(|| error!("{error:#}"));
    }

    /// Records that the file of `copy` is open on the server. Until it has a result, it is incomplete
    /// there.
    pub fn opening(&mut self, copy: &FileCopy) {
        self.open.insert(copy.remote.clone(), copy.paths());
    }

    /// Counts a file that arrived.
    pub fn copied(&mut self, copy: &FileCopy, bytes: u64) {
        self.open.remove(&copy.remote);
        self.settle(1);
        self.copied += 1;
        self.copied_bytes += bytes;
    }

    /// Counts a file that did not arrive and logs why.
    pub fn copy_failed(&mut self, copy: &FileCopy, error: &Error) {
        self.open.remove(&copy.remote);
        self.failed(1, error);
    }

    /// Counts a copied file that passed the check on the server.
    pub fn verified(&mut self) {
        if let Some(verified) = &mut self.verified {
            *verified += 1;
        }
    }

    /// Turns `files` that were counted as copied, with their `bytes`, into failed ones, and logs why.
    pub fn failed_after_the_copy(&mut self, files: u64, bytes: u64, error: &Error) {
        self.copied -= files;
        self.copied_bytes -= bytes;
        self.failed += files;
        self.log(error);
    }

    /// Counts a file or folder that cannot be copied, with the `files` in it that wait, and logs why.
    /// Without such files it counts as one.
    pub fn failed(&mut self, files: u64, error: &Error) {
        self.settle(files);
        self.failed += files.max(1);
        self.log(error);
    }

    fn settle(&mut self, files: u64) {
        if let Some(waiting) = &mut self.waiting {
            *waiting -= files;
        }
    }

    pub fn all_ok(&self) -> bool {
        self.failed == 0
    }

    /// Prints the summary of a run that reached its end.
    pub fn finish(&mut self) {
        let mut line = format!("{}.", self.counts());
        if let Some(verified) = self.verified {
            line += &format!(" Verified {}.", format_thousands(verified));
        }
        self.out.show(&format!("{line}\n"));
    }

    /// Counts each file that is still open on the server as failed, and logs that it is incomplete.
    pub fn close_incomplete_files(&mut self) {
        for paths in std::mem::take(&mut self.open).into_values() {
            let error = anyhow!("cannot copy {paths}: the file is incomplete on the server");
            self.failed(1, &error);
        }
    }

    /// Prints the summary of a run that ended before its last file. A dry run that ends there does not
    /// know yet what it would copy.
    pub fn stopped_early(&mut self) {
        let waiting = self.waiting.filter(|_| !self.dry_run);
        let Some(waiting) = waiting else {
            self.out.show("Stopped early. No file was copied.\n");
            return;
        };
        let mut line = format!(
            "Stopped early. {}, not reached {}.",
            self.counts(),
            format_thousands(waiting)
        );
        if let Some(verified) = self.verified {
            let unknown = self.copied - verified;
            line += &format!(" Not verified {}.", format_thousands(unknown));
        }
        self.out.show(&format!("{line}\n"));
    }

    fn counts(&self) -> String {
        format!(
            "{} {} ({}), skipped {}, failed {}",
            if self.dry_run { "Would copy" } else { "Copied" },
            count_files(self.copied),
            format_bytes_to_string(self.copied_bytes),
            format_thousands(self.skipped),
            format_thousands(self.failed)
        )
    }
}

/// `count` with the right form of "file".
pub fn count_files(count: u64) -> String {
    let noun = if count == 1 { "file" } else { "files" };
    format!("{} {noun}", format_thousands(count))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::models::CopyReason;
    use crate::test_support::{Screen, file_copy};
    use common_cli::test_log::LogCapture;
    use common_cli::test_writers::ClosedPipe;
    use rstest::rstest;

    fn printed(verbose: bool, use_report: impl FnOnce(&mut Report<&mut Vec<u8>>)) -> String {
        let mut out = Vec::new();
        use_report(&mut Report::new(&mut out, verbose, false));
        String::from_utf8(out).unwrap()
    }

    #[test]
    fn finish_prints_the_counts() {
        let text = printed(false, |report| {
            report.decided(1_205);
            for _ in 0..1_204 {
                report.copied(&file_copy("a.txt", CopyReason::New), 1024);
            }
            report.failed(1, &anyhow!("refused"));
            report.finish();
        });

        assert_eq!(text, "Copied 1,204 files (1.18 MB), skipped 0, failed 1.\n");
    }

    #[test]
    fn finish_says_file_for_one_file() {
        let text = printed(false, |report| {
            report.copied(&file_copy("a.txt", CopyReason::New), 5);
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
            report.copied(&file_copy("a.txt", CopyReason::New), 1);
            report.failed(1, &anyhow!("refused"));
            report.stopped_early();
        });

        assert_eq!(
            text,
            "Stopped early. Copied 1 file (1 bytes), skipped 0, failed 1, not reached 4,998.\n"
        );
    }

    #[test]
    fn a_failed_folder_counts_its_files_and_an_empty_one_counts_as_one() {
        let text = printed(false, |report| {
            report.skipped(2);
            report.failed(0, &anyhow!("a broken link"));
            report.decided(10);
            report.failed(7, &anyhow!("a folder with files"));
            report.failed(0, &anyhow!("an empty folder"));
            report.stopped_early();
        });

        assert_eq!(
            text,
            "Stopped early. Copied 0 files (0 bytes), skipped 2, failed 9, not reached 3.\n"
        );
    }

    #[test]
    fn a_file_that_is_left_alone_moves_from_waiting_to_skipped() {
        let text = printed(true, |report| {
            report.skipped(2);
            report.decided(10);
            report.left_alone();
            report.stopped_early();
            assert!(report.all_ok());
        });

        assert_eq!(
            text,
            "Stopped early. Copied 0 files (0 bytes), skipped 3, failed 0, not reached 9.\n"
        );
    }

    #[test]
    fn a_failure_after_the_copy_moves_the_file_from_copied_to_failed() {
        let text = printed(false, |report| {
            report.decided(2);
            report.copied(&file_copy("a.txt", CopyReason::New), 5);
            report.copied(&file_copy("b.txt", CopyReason::New), 7);
            report.failed_after_the_copy(1, 7, &anyhow!("the time was refused"));
            report.finish();
        });

        assert_eq!(text, "Copied 1 file (5 bytes), skipped 0, failed 1.\n");
    }

    /// Copies three files with 1, 2, and 4 bytes, and checks them.
    fn checked(use_report: impl FnOnce(&mut Report<&mut Vec<u8>>)) -> String {
        printed(false, |report| {
            report.count_checks();
            report.decided(4);
            for bytes in [1, 2, 4] {
                report.copied(&file_copy("a.txt", CopyReason::New), bytes);
            }
            use_report(report);
        })
    }

    #[test]
    fn finish_tells_how_many_files_passed_the_check() {
        let text = checked(|report| {
            report.verified();
            report.failed_after_the_copy(1, 2, &anyhow!("another hash"));
            report.verified();
            report.finish();
            assert!(!report.all_ok());
        });

        assert_eq!(
            text,
            "Copied 2 files (5 bytes), skipped 0, failed 1. Verified 2.\n"
        );
    }

    #[test]
    fn several_files_can_fail_together_after_the_copy() {
        let text = checked(|report| {
            report.failed_after_the_copy(3, 7, &anyhow!("no answer"));
            report.finish();
        });

        assert_eq!(
            text,
            "Copied 0 files (0 bytes), skipped 0, failed 3. Verified 0.\n"
        );
    }

    #[test]
    fn stopped_early_tells_how_many_files_were_not_checked() {
        let text = checked(|report| {
            report.verified();
            report.stopped_early();
        });

        assert_eq!(
            text,
            "Stopped early. Copied 3 files (7 bytes), skipped 0, failed 0, not reached 1. Not \
             verified 2.\n"
        );
    }

    #[test]
    fn a_dry_run_that_stops_early_has_no_counts() {
        let mut out = Vec::new();
        let mut report = Report::new(&mut out, false, true);

        report.decided(3);
        report.stopped_early();

        assert_eq!(
            String::from_utf8(out).unwrap(),
            "Stopped early. No file was copied.\n"
        );
    }

    #[test]
    fn only_a_file_that_is_still_open_is_incomplete() {
        let copies =
            ["copied.txt", "refused.txt", "open.txt"].map(|name| file_copy(name, CopyReason::New));
        let log = LogCapture::start_with_log_records();

        let text = printed(false, |report| {
            report.decided(4);
            for copy in &copies {
                report.opening(copy);
            }
            report.copied(&copies[0], 5);
            report.copy_failed(&copies[1], &anyhow!("refused"));
            report.close_incomplete_files();
            report.close_incomplete_files();
            report.stopped_early();
        });

        assert_eq!(
            text,
            "Stopped early. Copied 1 file (5 bytes), skipped 0, failed 2, not reached 1.\n"
        );
        let incomplete = log.at("ERROR", "incomplete on the server");
        assert_eq!(incomplete.len(), 1, "{incomplete:?}");
        assert!(
            incomplete[0].contains("open.txt to /srv/open.txt on the server"),
            "{incomplete:?}"
        );
    }

    #[test]
    fn each_action_prints_a_line_only_when_verbose() {
        let act = |report: &mut Report<&mut Vec<u8>>| {
            report.creating("/srv/new\u{1b}[2J");
            report.copying(&file_copy("a.txt", CopyReason::New));
            report.copying(&file_copy("b\u{1b}[2J.txt", CopyReason::Overwrites));
        };

        assert_eq!(printed(false, act), "");
        assert_eq!(
            printed(true, act),
            "create folder /srv/new\\u{1b}[2J\n\
             copy a.txt (new)\n\
             copy b\\u{1b}[2J.txt (overwrites)\n"
        );
    }

    #[rstest]
    fn a_dry_run_says_what_it_would_do(#[values(true, false)] verbose: bool) {
        let copy = file_copy("a.txt", CopyReason::SizeDiffers);
        let mut out = Vec::new();
        let mut report = Report::new(&mut out, verbose, true);

        report.creating("/srv/new");
        report.copying(&copy);
        report.copied(&copy, 5);
        report.finish();

        assert_eq!(
            String::from_utf8(out).unwrap(),
            "would create folder /srv/new\n\
             would copy a.txt (size differs)\n\
             Would copy 1 file (5 bytes), skipped 0, failed 0.\n"
        );
    }

    #[test]
    fn the_progress_bar_is_away_while_a_line_is_printed() {
        let copy = file_copy("a.txt", CopyReason::New);
        let screen = Screen::default();
        let mut report = Report::new(std::io::sink(), true, false);
        report.progress().draw_on(&screen);
        report.progress().step("Creating folders");

        report.creating("/srv/new");
        assert_eq!(screen.times_cleared(), 1);
        report.copying(&copy);
        assert_eq!(screen.times_cleared(), 2);
        report.failed(1, &anyhow!("refused"));
        assert_eq!(screen.times_cleared(), 3);
        report.copied(&copy, 5);
        report.failed_after_the_copy(1, 5, &anyhow!("the time was refused"));
        assert_eq!(screen.times_cleared(), 4);
    }

    #[test]
    fn a_closed_stdout_does_not_change_the_counts() {
        let copy = file_copy("a.txt", CopyReason::New);
        let mut report = Report::new(ClosedPipe, true, false);

        report.copying(&copy);
        report.copied(&copy, 5);
        report.finish();

        assert!(report.all_ok());
        assert_eq!(
            report.counts(),
            "Copied 1 file (5 bytes), skipped 0, failed 0"
        );
    }
}
