//! Status and progress text on stdout for a tool whose product is a file.
//!
//! The text only informs, so a stdout that stops working never ends the run: the file must
//! still be written to its end.

use crate::broken_pipe::{BrokenPipe, write_and_flush};
use anyhow::Error;
use std::io::Write;
use tracing::{debug, warn};

/// Shows status text until the first write fails, then stays quiet for the rest of the run.
pub struct StatusOutput<W: Write> {
    out: W,
    lost: bool,
}

impl<W: Write> StatusOutput<W> {
    pub fn new(out: W) -> Self {
        StatusOutput { out, lost: false }
    }

    /// Writes `text` as it is and flushes it, so a line that ends in `\r` shows at once.
    pub fn show(&mut self, text: &str) {
        if self.lost {
            return;
        }
        if let Err(error) = write_and_flush(&mut self.out, text.as_bytes()) {
            log_lost_text("status output", &error);
            self.lost = true;
        }
    }
}

/// Logs that text which only informs was not printed: a debug line when the consumer closed the
/// pipe, a warning for every other failure.
pub fn log_lost_text(what: &str, error: &Error) {
    if error.is::<BrokenPipe>() {
        debug!(what, "Text skipped: stdout closed by the consumer");
    } else {
        warn!(what, error = %format!("{error:#}"), "Text not printed: cannot write to stdout");
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::ErrorKind;

    /// Counts the writes and fails each of them.
    struct CountsFailedWrites(ErrorKind, usize);

    impl Write for CountsFailedWrites {
        fn write(&mut self, _: &[u8]) -> std::io::Result<usize> {
            self.1 += 1;
            Err(self.0.into())
        }

        fn flush(&mut self) -> std::io::Result<()> {
            Ok(())
        }
    }

    #[test]
    fn show_writes_the_text_as_it_is() {
        let mut out: Vec<u8> = Vec::new();
        let mut status = StatusOutput::new(&mut out);

        status.show("10 lines\r");
        status.show("done\n");

        assert_eq!(out, b"10 lines\rdone\n");
    }

    #[test]
    fn show_stops_writing_after_the_first_failure() {
        for kind in [ErrorKind::BrokenPipe, ErrorKind::StorageFull] {
            let mut out = CountsFailedWrites(kind, 0);
            let mut status = StatusOutput::new(&mut out);

            status.show("one");
            status.show("two");

            assert_eq!(out.1, 1, "{kind:?}");
        }
    }
}
