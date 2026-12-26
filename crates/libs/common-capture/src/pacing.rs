//! How fast a run sends, and the limits on a run's count and interval.

use std::time::Duration;

/// The most events one run sends.
pub const MAX_SEND_COUNT: u64 = 1_000_000;
/// The longest pause between two paced events, in milliseconds.
pub const MAX_SEND_INTERVAL_MS: u64 = 3_600_000;
/// The longest pause between two paced events.
pub const MAX_SEND_INTERVAL: Duration = Duration::from_millis(MAX_SEND_INTERVAL_MS);

/// How fast a run sends: as many events per batch as fit, or one event at a
/// time with a fixed interval between the starts of two sends.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Pacing {
    interval: Option<Duration>,
}

impl Pacing {
    /// As fast as batches go.
    pub fn batched() -> Self {
        Self::default()
    }

    /// One event per batch, each send starting `interval` after the previous
    /// one started (later when a send takes longer than that).
    ///
    /// # Errors
    /// Fails when `interval` is under 1 ms or above [`MAX_SEND_INTERVAL`].
    pub fn interval(interval: Duration) -> anyhow::Result<Self> {
        if interval < Duration::from_millis(1) || interval > MAX_SEND_INTERVAL {
            anyhow::bail!(
                "The interval must be between 1 ms and {MAX_SEND_INTERVAL_MS} ms (one hour)"
            );
        }
        Ok(Self {
            interval: Some(interval),
        })
    }

    /// The interval between sends, when the run is paced.
    pub fn get(self) -> Option<Duration> {
        self.interval
    }

    /// "batched" or "every <n> ms".
    pub fn describe(self) -> String {
        match self.interval {
            Some(interval) => format!("every {} ms", interval.as_millis()),
            None => "batched".to_owned(),
        }
    }
}

/// `count` when it is between 1 and [`MAX_SEND_COUNT`].
///
/// # Errors
/// Fails when `count` is 0 or above [`MAX_SEND_COUNT`].
pub fn checked_count(count: u64) -> anyhow::Result<u64> {
    if !(1..=MAX_SEND_COUNT).contains(&count) {
        anyhow::bail!("The count must be between 1 and {MAX_SEND_COUNT}");
    }
    Ok(count)
}

#[cfg(test)]
mod tests {
    use super::*;
    use rstest::rstest;

    #[rstest]
    #[case::zero(Duration::ZERO)]
    #[case::under_a_millisecond(Duration::from_micros(999))]
    #[case::over_the_maximum(MAX_SEND_INTERVAL + Duration::from_millis(1))]
    fn intervals_outside_the_bounds_are_refused(#[case] interval: Duration) {
        let error = Pacing::interval(interval).unwrap_err();

        assert!(
            error.to_string().contains("between 1 ms and 3600000 ms"),
            "{error:#}"
        );
    }

    #[rstest]
    #[case::one_millisecond(Duration::from_millis(1))]
    #[case::the_maximum(MAX_SEND_INTERVAL)]
    fn intervals_on_the_bounds_are_accepted(#[case] interval: Duration) {
        assert_eq!(Pacing::interval(interval).unwrap().get(), Some(interval));
    }

    #[test]
    fn pacing_describes_itself_for_logs_and_headers() {
        assert_eq!(Pacing::batched().describe(), "batched");
        assert_eq!(
            Pacing::interval(Duration::from_millis(250))
                .unwrap()
                .describe(),
            "every 250 ms"
        );
    }

    #[rstest]
    #[case::one(1)]
    #[case::the_maximum(MAX_SEND_COUNT)]
    fn checked_count_accepts_the_bounds(#[case] count: u64) {
        assert_eq!(checked_count(count).unwrap(), count);
    }

    #[rstest]
    #[case::zero(0)]
    #[case::over_the_maximum(MAX_SEND_COUNT + 1)]
    fn checked_count_refuses_outside_the_bounds(#[case] count: u64) {
        let error = checked_count(count).unwrap_err();

        assert!(
            error.to_string().contains("between 1 and 1000000"),
            "{error:#}"
        );
    }
}
