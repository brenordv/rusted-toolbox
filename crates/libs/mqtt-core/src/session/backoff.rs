//! The reconnect backoff and the once-per-distinct-error logging of a retried connection.

use std::time::Duration;
use tracing::{debug, info};

/// The first retry delay after a failed connection; doubled for each failure after it.
pub const INITIAL_RECONNECT_DELAY: Duration = Duration::from_millis(500);

/// The longest retry delay.
pub const MAX_RECONNECT_DELAY: Duration = Duration::from_secs(30);

/// The delay after `current`: twice as long, at most [`MAX_RECONNECT_DELAY`].
pub fn next_delay(current: Duration) -> Duration {
    current.saturating_mul(2).min(MAX_RECONNECT_DELAY)
}

/// Logs a failed connection once per distinct error: the first occurrence at `info`, identical
/// repeats at `debug`, so a dead broker does not fill the log with one line per retry.
/// `last_error` holds the text logged before; clear it when the connection recovers.
pub fn log_connection_error(
    rendered: String,
    retry_in: Duration,
    attempt: u32,
    last_error: &mut Option<String>,
) {
    let retry_in_ms = u64::try_from(retry_in.as_millis()).unwrap_or(u64::MAX);
    if last_error.as_deref() == Some(rendered.as_str()) {
        debug!(error = %rendered, retry_in_ms, attempt, "Broker connection error repeated");
    } else {
        info!(
            error = %rendered,
            retry_in_ms,
            attempt,
            "Broker connection error; retrying with backoff"
        );
        *last_error = Some(rendered);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use common_cli::test_log::LogCapture;

    #[test]
    fn log_connection_error_remembers_the_last_distinct_error() {
        let mut last_error = None;
        let retry_in = Duration::from_millis(500);

        log_connection_error("refused".to_string(), retry_in, 1, &mut last_error);
        assert_eq!(last_error.as_deref(), Some("refused"));

        log_connection_error("refused".to_string(), retry_in, 2, &mut last_error);
        assert_eq!(last_error.as_deref(), Some("refused"));

        log_connection_error("timeout".to_string(), retry_in, 3, &mut last_error);
        assert_eq!(last_error.as_deref(), Some("timeout"));
    }

    #[test]
    fn a_distinct_error_logs_at_info_and_its_repeat_at_debug() {
        let logs = LogCapture::start();
        let mut last_error = None;

        log_connection_error(
            "refused".to_owned(),
            Duration::from_secs(1),
            1,
            &mut last_error,
        );
        log_connection_error(
            "refused".to_owned(),
            Duration::from_secs(2),
            2,
            &mut last_error,
        );
        log_connection_error(
            "timeout".to_owned(),
            Duration::from_secs(4),
            3,
            &mut last_error,
        );

        let first = logs.at("INFO", "Broker connection error; retrying with backoff");
        let repeats = logs.at("DEBUG", "Broker connection error repeated");
        assert_eq!(first.len(), 2, "{first:?}");
        assert!(first[0].contains("error=refused"), "{first:?}");
        assert!(first[0].contains("retry_in_ms=1000"), "{first:?}");
        assert!(first[0].contains("attempt=1"), "{first:?}");
        assert!(first[1].contains("error=timeout"), "{first:?}");
        assert_eq!(repeats.len(), 1, "{repeats:?}");
        assert!(repeats[0].contains("attempt=2"), "{repeats:?}");
        assert!(logs.at("ERROR", "").is_empty());
    }

    #[test]
    fn the_delay_doubles_up_to_30_seconds() {
        assert_eq!(next_delay(INITIAL_RECONNECT_DELAY), Duration::from_secs(1));
        assert_eq!(next_delay(Duration::from_secs(16)), MAX_RECONNECT_DELAY);
        assert_eq!(next_delay(MAX_RECONNECT_DELAY), MAX_RECONNECT_DELAY);
        assert_eq!(next_delay(Duration::MAX), MAX_RECONNECT_DELAY);
    }
}
