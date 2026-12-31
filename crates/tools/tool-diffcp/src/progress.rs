//! The progress bar of a run.

use crate::report::count_files;
use anyhow::{Context, Result};
use common_utils::string_utils::format_thousands;
use indicatif::{ProgressBar, ProgressDrawTarget, ProgressStyle};
use std::time::Duration;

/// How often the line is drawn again while nothing else changes it.
const TICK: Duration = Duration::from_millis(100);

const UPLOAD_TEMPLATE: &str =
    "{wide_bar} {bytes}/{total_bytes}, {bytes_per_sec}, {eta} left, {msg}";

/// One line on stderr that tells how far a run is. All clones are the same line. A hidden line counts
/// like a visible one.
#[derive(Clone)]
pub struct Progress {
    bar: ProgressBar,
}

impl Progress {
    pub fn hidden() -> Self {
        Self {
            bar: ProgressBar::hidden().with_style(ProgressStyle::default_spinner()),
        }
    }

    /// Shows the line until [`end`](Self::end). It stays hidden when stderr is not a terminal.
    pub fn show(&self) {
        self.bar.set_draw_target(ProgressDrawTarget::stderr());
        self.bar.enable_steady_tick(TICK);
    }

    /// Names a step of the run. The line does not tell how much of it is done.
    pub fn step(&self, name: &'static str) {
        self.bar.set_style(ProgressStyle::default_spinner());
        self.bar.set_message(name);
    }

    /// Turns the line into a bar for the upload of `files`, which have `bytes` in all.
    ///
    /// # Errors
    /// When the bar has no valid form.
    pub fn upload(&self, files: u64, bytes: u64) -> Result<()> {
        let style = ProgressStyle::with_template(UPLOAD_TEMPLATE)
            .context("cannot draw the progress bar")?;
        self.bar.set_length(bytes);
        // The time before the upload says nothing about its speed.
        self.bar.reset_eta();
        self.files_done(0, files);
        self.bar.set_style(style);
        Ok(())
    }

    /// Tells how many files of an upload have a result.
    pub fn files_done(&self, done: u64, files: u64) {
        let text = format!("{} of {}", format_thousands(done), count_files(files));
        self.bar.set_message(text);
    }

    /// The part of the bar that belongs to one file with `size` bytes.
    pub fn file(&self, size: u64) -> FileProgress {
        FileProgress {
            progress: self.clone(),
            left: size,
        }
    }

    /// Takes the line away, calls `print`, which writes other lines to the terminal, and draws the line
    /// again. `print` must not use this progress, because that would wait forever.
    pub fn print(&self, print: impl FnOnce()) {
        // A paused terminal makes `print` wait, and `suspend` makes each change of the line wait with it.
        if self.bar.is_hidden() {
            print();
        } else {
            self.bar.suspend(print);
        }
    }

    /// Removes the line. It does not come back.
    pub fn end(&self) {
        self.bar.finish_and_clear();
    }
}

/// The part of the bar that belongs to one file. It has the size that the file had before the upload, no
/// matter what happens to the file, so the bar is full when every file has a result.
pub struct FileProgress {
    progress: Progress,
    left: u64,
}

impl FileProgress {
    /// Counts `bytes` that were sent.
    pub fn sent(&mut self, bytes: u64) {
        let part = bytes.min(self.left);
        self.left -= part;
        self.progress.bar.inc(part);
    }

    /// Counts what is left of the file, because it has a result.
    pub fn end(self) {
        self.progress.bar.inc(self.left);
    }

    /// Like [`Progress::print`].
    pub fn print(&self, print: impl FnOnce()) {
        self.progress.print(print);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_support::Screen;
    use rstest::rstest;
    use std::io::IsTerminal;
    use std::sync::mpsc::channel;
    use std::thread;

    impl Progress {
        /// Draws the line on `screen`.
        pub fn draw_on(&self, screen: &Screen) {
            let target = ProgressDrawTarget::term_like(Box::new(screen.clone()));
            self.bar.set_draw_target(target);
        }

        /// The bytes that count as done, and all bytes.
        pub fn bytes(&self) -> (u64, Option<u64>) {
            (self.bar.position(), self.bar.length())
        }
    }

    #[test]
    fn the_line_is_only_for_a_terminal() {
        let progress = Progress::hidden();
        assert!(progress.bar.is_hidden());

        progress.show();

        assert!(progress.bar.is_hidden() || std::io::stderr().is_terminal());
        progress.end();
    }

    #[test]
    fn the_line_names_the_step_and_then_counts_the_upload() {
        let screen = Screen::default();
        let progress = Progress::hidden();
        progress.draw_on(&screen);

        progress.step("Creating folders");
        assert!(screen.text().contains("Creating folders"), "{screen:?}");

        progress.upload(5_000, 2048).unwrap();
        progress.file(1024).end();
        progress.files_done(1_204, 5_000);
        for part in ["1.00 KiB/2.00 KiB, ", "/s, ", " left, 1,204 of 5,000 files"] {
            assert!(screen.text().contains(part), "{part} in {screen:?}");
        }

        progress.step("Checking the copies");
        assert!(
            screen.text().ends_with(" Checking the copies"),
            "{screen:?}"
        );
    }

    #[test]
    fn the_line_is_away_while_another_line_is_printed_and_after_the_end() {
        let screen = Screen::default();
        let progress = Progress::hidden();
        progress.draw_on(&screen);
        progress.step("Creating folders");

        let mut during_the_print = None;
        progress.print(|| during_the_print = Some(screen.text()));

        assert_eq!(during_the_print.as_deref(), Some(""));
        assert!(screen.text().contains("Creating folders"), "{screen:?}");

        progress.end();
        assert_eq!(screen.text(), "");
        progress.print(|| {});
        progress.file(5).end();
        assert_eq!(screen.text(), "", "the line came back");
    }

    #[test]
    fn a_hidden_line_does_not_stop_the_other_lines() {
        let mut is_printed = false;

        Progress::hidden().print(|| is_printed = true);

        assert!(is_printed);
    }

    #[test]
    fn an_upload_continues_while_a_line_is_printed_next_to_a_hidden_line() {
        let progress = Progress::hidden();
        let mut file = progress.file(5);
        let (sender, counted) = channel();

        progress.print(|| {
            thread::spawn(move || {
                file.sent(5);
                sender.send(())
            });
            counted
                .recv_timeout(Duration::from_secs(30))
                .expect("the upload waits for the end of the print");
        });

        assert_eq!(progress.bytes(), (5, None));
    }

    #[rstest]
    #[case::nothing_was_sent(&[], 0)]
    #[case::a_part_was_sent(&[3, 2], 5)]
    #[case::everything_was_sent(&[4, 6], 10)]
    #[case::the_file_got_longer(&[4, 6, 7], 10)]
    fn a_file_has_its_first_size_in_the_bar(#[case] sent: &[u64], #[case] before_the_end: u64) {
        let progress = Progress::hidden();
        progress.upload(2, 25).unwrap();
        let mut file = progress.file(10);

        for bytes in sent {
            file.sent(*bytes);
        }

        assert_eq!(progress.bytes(), (before_the_end, Some(25)));
        file.end();
        assert_eq!(progress.bytes(), (10, Some(25)));
    }
}
