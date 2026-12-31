use anyhow::{Context, Result};
use common_cli::tool_exit_helpers::{exit_error, exit_success};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use tracing::{debug, error, warn};

/// The level an interrupt is logged at.
#[derive(Debug, Clone, Copy)]
enum Notice {
    /// Shown at the tools' default log level, where it is often the only sign the interrupt
    /// registered while a tool winds down its work.
    Warn,
    /// Hidden at the default level and shown with `--log-level debug`.
    Debug,
}

/// Sets `shutdown` and logs the interrupt at `notice`'s level, then exits the process with
/// code 0 when `immediate_exit` is set.
fn on_interrupt(shutdown: &AtomicBool, immediate_exit: bool, notice: Notice) {
    // Set before the log line: with --log-to-console the line waits for stdout, which a tool
    // can hold locked for its whole run.
    shutdown.store(true, Ordering::Relaxed);
    match notice {
        Notice::Warn => warn!("Shutdown signal received, stopping"),
        Notice::Debug => debug!("Shutdown signal received, stopping"),
    }
    if immediate_exit {
        warn!("Application terminated by the user");
        exit_success();
    }
}

fn create_manual_shutdown_handler(immediate_exit: bool, notice: Notice) -> Result<Arc<AtomicBool>> {
    let shutdown = Arc::new(AtomicBool::new(false));
    let shutdown_clone = Arc::clone(&shutdown);

    ctrlc::set_handler(move || on_interrupt(&shutdown_clone, immediate_exit, notice))
        .context("failed to install the Ctrl-C handler")?;

    Ok(shutdown)
}

/// Installs the handler, or exits via `exit_error` with the failure logged when it can't.
fn install(immediate_exit: bool, notice: Notice) -> Arc<AtomicBool> {
    match create_manual_shutdown_handler(immediate_exit, notice) {
        Ok(signal) => signal,
        Err(e) => {
            error!(error = %format_args!("{e:#}"), "Failed to setup graceful shutdown");
            exit_error();
        }
    }
}

/// Installs a Ctrl-C (SIGINT) handler and returns a shared shutdown flag.
///
/// The interrupt is logged at warn level, so it shows under the tools' default logging.
///
/// With `immediate_exit` false, the handler flips the returned `AtomicBool` to `true` on
/// interrupt; the application polls it (for example, `while !flag.load(Ordering::Relaxed)`)
/// and winds down its own work. The flag starts `false`, and the handler only ever sets it to
/// `true`. An application that has handled one interrupt may store `false` to wait for the next.
///
/// With `immediate_exit` true, the handler exits the process itself, with code 0.
/// A script, therefore, cannot distinguish an interrupt from a normal success by exit code
/// alone; this is intentional while the mode has no callers
/// (`common_utils::constants::EXIT_CODE_INTERRUPTED_BY_USER` is available if an
/// interrupt ever needs a distinct exit code).
///
/// The handler installs once per process. A second call fails to register, and
/// the process then exits via `exit_error` with the failure printed to stderr.
pub fn setup_graceful_shutdown(immediate_exit: bool) -> Arc<AtomicBool> {
    install(immediate_exit, Notice::Warn)
}

/// Installs a Ctrl-C (SIGINT) handler and returns a shared shutdown flag, like
/// [`setup_graceful_shutdown`] with `immediate_exit` false, but logs the interrupt at debug
/// level: under the tools' default logging, Ctrl-C prints nothing.
///
/// The handler installs once per process, whichever of the two functions installs it. A
/// second call fails to register, and the process then exits via `exit_error` with the
/// failure printed to stderr.
pub fn setup_quiet_shutdown() -> Arc<AtomicBool> {
    install(false, Notice::Debug)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::{self, Write};
    use std::sync::Mutex;
    use tracing_subscriber::fmt::MakeWriter;

    #[derive(Clone, Default)]
    struct Captured(Arc<Mutex<Vec<u8>>>);

    impl Captured {
        fn lines(&self) -> Vec<String> {
            String::from_utf8(self.0.lock().unwrap().clone())
                .unwrap()
                .lines()
                .map(str::to_owned)
                .collect()
        }
    }

    impl Write for Captured {
        fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
            self.0.lock().unwrap().extend_from_slice(bytes);
            Ok(bytes.len())
        }

        fn flush(&mut self) -> io::Result<()> {
            Ok(())
        }
    }

    impl<'a> MakeWriter<'a> for Captured {
        type Writer = Captured;

        fn make_writer(&'a self) -> Self::Writer {
            self.clone()
        }
    }

    fn interrupt(notice: Notice) -> (Vec<String>, bool) {
        let captured = Captured::default();
        let shutdown = AtomicBool::new(false);
        let subscriber = tracing_subscriber::fmt()
            .with_writer(captured.clone())
            .with_ansi(false)
            .with_max_level(tracing::Level::DEBUG)
            .finish();

        tracing::subscriber::with_default(subscriber, || {
            on_interrupt(&shutdown, false, notice);
        });

        (captured.lines(), shutdown.load(Ordering::Relaxed))
    }

    #[test]
    fn the_flag_is_set_before_the_interrupt_is_logged() {
        let shutdown = Arc::new(AtomicBool::new(false));
        let flag_at_log = Arc::new(Mutex::new(Vec::new()));
        let writer = {
            let (shutdown, flag_at_log) = (Arc::clone(&shutdown), Arc::clone(&flag_at_log));
            move || {
                let flag = shutdown.load(Ordering::Relaxed);
                flag_at_log.lock().unwrap().push(flag);
                io::sink()
            }
        };
        let subscriber = tracing_subscriber::fmt().with_writer(writer).finish();

        tracing::subscriber::with_default(subscriber, || {
            on_interrupt(&shutdown, false, Notice::Warn);
        });

        assert_eq!(*flag_at_log.lock().unwrap(), [true]);
    }

    // This is the only test that installs the handler, since the ctrlc handler is
    // once-per-process. The signal-delivery path is not unit tested (delivering a
    // real SIGINT would kill the test runner), and neither is the error path (it
    // calls the diverging `exit_error`).
    #[test]
    fn setup_graceful_shutdown_returns_an_unset_flag() {
        let flag = setup_graceful_shutdown(false);

        assert!(!flag.load(Ordering::Relaxed));
    }

    #[test]
    fn an_interrupt_is_logged_at_its_notice_level_and_sets_the_flag() {
        let (warn_lines, warn_flag) = interrupt(Notice::Warn);
        let (debug_lines, debug_flag) = interrupt(Notice::Debug);

        assert_eq!(warn_lines.len(), 1, "{warn_lines:?}");
        assert!(warn_lines[0].contains("WARN"), "{warn_lines:?}");
        assert!(
            warn_lines[0].contains("Shutdown signal received"),
            "{warn_lines:?}"
        );
        assert!(warn_flag);
        assert_eq!(debug_lines.len(), 1, "{debug_lines:?}");
        assert!(debug_lines[0].contains("DEBUG"), "{debug_lines:?}");
        assert!(!debug_lines[0].contains("WARN"), "{debug_lines:?}");
        assert!(
            debug_lines[0].contains("Shutdown signal received"),
            "{debug_lines:?}"
        );
        assert!(debug_flag);
    }
}
