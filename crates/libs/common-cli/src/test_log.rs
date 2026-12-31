//! Captures this thread's log lines for a test.

use std::io::{Result, Write};
use std::sync::{Arc, Mutex, OnceLock, PoisonError};
use tracing::Dispatch;
use tracing::dispatcher::{self, DefaultGuard};
use tracing::subscriber::NoSubscriber;
use tracing_subscriber::fmt::MakeWriter;
use tracing_subscriber::util::SubscriberInitExt;

/// A second dispatcher that lives as long as the process. While only one dispatcher exists,
/// tracing decides a callsite's interest from the thread that reaches it first, so a test thread
/// with no capture would turn a callsite off for the thread that has one. With two alive, the
/// interest comes from every dispatcher.
static KEEPER: OnceLock<Dispatch> = OnceLock::new();

#[derive(Clone, Default)]
struct Buffer(Arc<Mutex<Vec<u8>>>);

impl Write for Buffer {
    fn write(&mut self, bytes: &[u8]) -> Result<usize> {
        self.0
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .extend_from_slice(bytes);
        Ok(bytes.len())
    }

    fn flush(&mut self) -> Result<()> {
        Ok(())
    }
}

impl<'a> MakeWriter<'a> for Buffer {
    type Writer = Buffer;

    fn make_writer(&'a self) -> Self::Writer {
        self.clone()
    }
}

/// The log lines written on this thread while it lives, at every level.
pub struct LogCapture {
    buffer: Buffer,
    _guard: DefaultGuard,
}

impl LogCapture {
    /// Captures what this thread logs through `tracing`.
    pub fn start() -> Self {
        Self::over(|dispatch| dispatcher::set_default(&dispatch))
    }

    /// Like [`start`](Self::start), and also captures what dependencies log through the `log`
    /// crate. The bridge between the two stays on until the process ends, and then every capture of
    /// the process gets those lines. Use only this function in a test program that uses it once.
    pub fn start_with_log_records() -> Self {
        Self::over(SubscriberInitExt::set_default)
    }

    fn over(set_default: impl FnOnce(Dispatch) -> DefaultGuard) -> Self {
        KEEPER.get_or_init(|| Dispatch::new(NoSubscriber::new()));
        let buffer = Buffer::default();
        let subscriber = tracing_subscriber::fmt()
            .with_writer(buffer.clone())
            .with_ansi(false)
            .without_time()
            .with_max_level(tracing::Level::TRACE)
            .finish();
        Self {
            buffer,
            _guard: set_default(Dispatch::new(subscriber)),
        }
    }

    pub fn lines(&self) -> Vec<String> {
        let bytes = self.buffer.0.lock().unwrap_or_else(PoisonError::into_inner);
        String::from_utf8_lossy(&bytes)
            .lines()
            .map(str::to_owned)
            .collect()
    }

    /// The lines that hold `text`.
    pub fn with(&self, text: &str) -> Vec<String> {
        self.lines()
            .into_iter()
            .filter(|line| line.contains(text))
            .collect()
    }

    /// The lines at `level` ("INFO", "WARN", ...) that hold `text`.
    pub fn at(&self, level: &str, text: &str) -> Vec<String> {
        self.with(text)
            .into_iter()
            .filter(|line| line.trim_start().starts_with(level))
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use tracing::{trace, warn};

    #[test]
    fn a_capture_has_the_lines_of_every_level_while_it_lives() {
        warn!("before");
        let log = LogCapture::start();

        trace!("a small thing");
        warn!("a small problem");
        warn!("a WARN of another kind");

        assert_eq!(log.lines().len(), 3, "{:?}", log.lines());
        assert_eq!(log.with("small").len(), 2);
        assert_eq!(log.at("WARN", "small").len(), 1);
        assert_eq!(log.at("WARN", "").len(), 2);
        assert_eq!(log.at("TRACE", "").len(), 1);
    }

    #[test]
    fn a_capture_has_no_line_of_another_thread() {
        let log = LogCapture::start();

        std::thread::spawn(|| warn!("elsewhere")).join().unwrap();

        assert!(log.lines().is_empty(), "{:?}", log.lines());
    }
}
