//! A session's live statistics as the window shows them: refreshed once a second, with whether
//! messages stopped arriving and whether the engine stopped reporting.

use chrono::{DateTime, TimeDelta, Utc};
use common_capture::stats::StatsSnapshot;
use std::time::Duration;
use tracing::{debug, info, warn};

/// A connected session with no message for this long is quiet.
pub const QUIET_AFTER: TimeDelta = TimeDelta::seconds(30);
/// No delivery for this many feedback intervals means the engine's feed stopped.
const STALE_INTERVALS: u32 = 3;

/// The statistics the strip shows, as of the last tick.
#[derive(Clone, Debug, PartialEq)]
pub struct ShownStats {
    pub stats: StatsSnapshot,
    pub at: DateTime<Utc>,
    /// Connected and no message for [`QUIET_AFTER`].
    pub quiet: bool,
}

/// The statistics of one session, last received and as shown.
#[derive(Debug)]
pub struct LiveStats {
    pub stats: Option<StatsSnapshot>,
    pub shown: Option<ShownStats>,
    pub last_delivery_at: Option<DateTime<Utc>>,
    pub feed_stale: bool,
    pub feedback_interval: Duration,
}

impl LiveStats {
    /// No statistics yet, from an engine that reports every `feedback_interval`.
    pub fn new(feedback_interval: Duration) -> Self {
        Self {
            stats: None,
            shown: None,
            last_delivery_at: None,
            feed_stale: false,
            feedback_interval,
        }
    }

    /// Records a delivery's arrival and statistics.
    pub fn delivered(&mut self, at: DateTime<Utc>, stats: Option<StatsSnapshot>) {
        self.last_delivery_at = Some(at);
        if let Some(stats) = stats {
            self.stats = Some(stats);
        }
    }

    /// The once-a-second refresh of `session`'s numbers and staleness; nothing changes while
    /// not `connected`. Returns whether anything shown changed.
    pub fn tick(&mut self, now: DateTime<Utc>, connected: bool, session: Option<u64>) -> bool {
        if !connected {
            return false;
        }
        let mut changed = false;
        if let Some(stats) = &self.stats {
            let since = stats.last_message_at.unwrap_or(stats.started_at);
            let shown = ShownStats {
                stats: stats.clone(),
                at: now,
                quiet: now - since > QUIET_AFTER,
            };
            if self.shown.as_ref().is_some_and(|s| s.quiet) != shown.quiet {
                debug!(session = ?session, quiet = shown.quiet, "the quiet state changed");
            }
            changed = self.shown.as_ref() != Some(&shown);
            self.shown = Some(shown);
        }
        changed | self.check_feed(now, session)
    }

    /// The 3 x feedback-interval rule, logged on each transition.
    fn check_feed(&mut self, now: DateTime<Utc>, session: Option<u64>) -> bool {
        let Some(last) = self.last_delivery_at else {
            return false;
        };
        let limit = TimeDelta::from_std(self.feedback_interval.saturating_mul(STALE_INTERVALS))
            .unwrap_or(TimeDelta::MAX);
        let silent = now - last;
        let stale = silent > limit;
        if stale == self.feed_stale {
            return false;
        }
        self.feed_stale = stale;
        if stale {
            warn!(
                session = ?session,
                silent_s = silent.num_seconds(),
                feedback_interval_s = self.feedback_interval.as_secs(),
                "no engine updates for 3x the feedback interval"
            );
        } else {
            info!(
                session = ?session,
                stale_ms = silent.num_milliseconds(),
                "engine updates resumed"
            );
        }
        true
    }
}

#[cfg(test)]
mod tests;
