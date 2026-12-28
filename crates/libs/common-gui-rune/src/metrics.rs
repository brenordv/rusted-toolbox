//! The number words of a stat tile: counts with thousands separators, rates, durations, and how
//! long ago something happened, each as a [`Metric`].

use crate::parts::Metric;
use chrono::{DateTime, TimeDelta, Utc};
use common_utils::string_utils::format_thousands;
use std::time::Duration;

/// `12,345`.
pub fn count(value: u64) -> Metric {
    Metric {
        text: format_thousands(value),
        number: value as f64,
        warning: false,
    }
}

/// `312/s`, with one decimal under 10.
pub fn rate(per_second: f64) -> Metric {
    let text = if per_second < 10.0 {
        format!("{per_second:.1}/s")
    } else {
        format!("{}/s", format_thousands(per_second.round() as u64))
    };
    Metric {
        text,
        number: per_second,
        warning: false,
    }
}

/// How long ago the last message arrived, as of `now`: `45s ago`, or `None yet`;
/// warning-colored while the source is `quiet`.
pub fn last_message(at: Option<DateTime<Utc>>, now: DateTime<Utc>, quiet: bool) -> Metric {
    let Some(at) = at else {
        return Metric {
            text: "None yet".to_owned(),
            number: 0.0,
            warning: quiet,
        };
    };
    let ago = (now - at).max(TimeDelta::zero());
    Metric {
        text: format!("{} ago", short_duration(ago.num_seconds())),
        number: ago.num_seconds() as f64,
        warning: quiet,
    }
}

/// How long something has run, in [`short_duration`]'s words.
pub fn elapsed(elapsed: Duration) -> Metric {
    let seconds = i64::try_from(elapsed.as_secs()).unwrap_or(i64::MAX);
    Metric {
        text: short_duration(seconds),
        number: seconds as f64,
        warning: false,
    }
}

/// `45s`, `2m 14s`, `3h 05m`.
pub fn short_duration(seconds: i64) -> String {
    let seconds = seconds.max(0);
    match (seconds / 3_600, (seconds % 3_600) / 60, seconds % 60) {
        (0, 0, s) => format!("{s}s"),
        (0, m, s) => format!("{m}m {s:02}s"),
        (h, m, _) => format!("{h}h {m:02}m"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[rstest::rstest]
    #[case::zero(0, "0")]
    #[case::thousands(12_345, "12,345")]
    fn a_count_has_thousands_separators(#[case] value: u64, #[case] expected: &str) {
        let metric = count(value);

        assert_eq!(metric.text, expected);
        assert_eq!(metric.number, value as f64);
        assert!(!metric.warning);
    }

    #[rstest::rstest]
    #[case::one_decimal_under_ten(4.24, "4.2/s")]
    #[case::whole_from_ten(10.0, "10/s")]
    #[case::rounded(311.6, "312/s")]
    #[case::thousands(12_403.0, "12,403/s")]
    fn a_rate_drops_its_decimal_at_ten(#[case] per_second: f64, #[case] expected: &str) {
        assert_eq!(rate(per_second).text, expected);
    }

    #[rstest::rstest]
    #[case::none(None, false, "None yet", 0.0)]
    #[case::none_while_quiet(None, true, "None yet", 0.0)]
    #[case::seconds(Some(45), false, "45s ago", 45.0)]
    #[case::quiet(Some(134), true, "2m 14s ago", 134.0)]
    #[case::ahead_of_the_clock(Some(-5), false, "0s ago", 0.0)]
    fn the_last_message_says_how_long_ago_and_warns_while_quiet(
        #[case] seconds_ago: Option<i64>,
        #[case] quiet: bool,
        #[case] expected: &str,
        #[case] number: f64,
    ) {
        let now = Utc::now();
        let at = seconds_ago.map(|seconds| now - TimeDelta::seconds(seconds));

        let metric = last_message(at, now, quiet);

        assert_eq!(metric.text, expected);
        assert_eq!(metric.number, number);
        assert_eq!(metric.warning, quiet);
    }

    #[test]
    fn elapsed_reads_as_a_short_duration() {
        let metric = elapsed(Duration::from_millis(134_900));

        assert_eq!(metric.text, "2m 14s");
        assert_eq!(metric.number, 134.0);
    }

    #[rstest::rstest]
    #[case::negative(-1, "0s")]
    #[case::seconds(45, "45s")]
    #[case::just_under_a_minute(59, "59s")]
    #[case::a_minute(60, "1m 00s")]
    #[case::minutes(134, "2m 14s")]
    #[case::hours(11_100, "3h 05m")]
    fn a_short_duration_shows_its_two_largest_units(#[case] seconds: i64, #[case] expected: &str) {
        assert_eq!(short_duration(seconds), expected);
    }
}
