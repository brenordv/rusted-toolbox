//! Captures this thread's log lines for a test.

use std::io::{self, Write};
use std::sync::{Arc, Mutex, OnceLock};
use tracing::subscriber::{DefaultGuard, NoSubscriber};
use tracing_subscriber::fmt::MakeWriter;

/// A second dispatcher that lives as long as the process. While only one dispatcher exists,
/// tracing decides a callsite's interest from the thread that reaches it first, so a test thread
/// with no capture would turn a callsite off for the thread that has one. With two alive, the
/// interest comes from every dispatcher.
static KEEPER: OnceLock<tracing::Dispatch> = OnceLock::new();

#[derive(Clone, Default)]
struct Buffer(Arc<Mutex<Vec<u8>>>);

impl Write for Buffer {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        self.0.lock().unwrap().extend_from_slice(bytes);
        Ok(bytes.len())
    }

    fn flush(&mut self) -> io::Result<()> {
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
    pub fn start() -> Self {
        KEEPER.get_or_init(|| tracing::Dispatch::new(NoSubscriber::new()));
        let buffer = Buffer::default();
        let subscriber = tracing_subscriber::fmt()
            .with_writer(buffer.clone())
            .with_ansi(false)
            .without_time()
            .with_max_level(tracing::Level::TRACE)
            .finish();
        Self {
            buffer,
            _guard: tracing::subscriber::set_default(subscriber),
        }
    }

    /// The lines at `level` ("INFO", "WARN", ...) that hold `text`.
    ///
    /// # Panics
    /// When a thread died while it wrote a line, and when the log is not UTF-8.
    pub fn at(&self, level: &str, text: &str) -> Vec<String> {
        let bytes = self.buffer.0.lock().unwrap().clone();
        String::from_utf8(bytes)
            .unwrap()
            .lines()
            .filter(|line| line.trim_start().starts_with(level) && line.contains(text))
            .map(str::to_owned)
            .collect()
    }
}
