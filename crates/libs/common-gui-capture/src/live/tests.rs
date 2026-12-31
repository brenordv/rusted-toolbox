use super::*;
use common_cli::test_log::LogCapture;

fn live() -> LiveStats {
    LiveStats::new(Duration::from_secs(1))
}

fn stats_at(last_message: Option<DateTime<Utc>>) -> StatsSnapshot {
    StatsSnapshot {
        received: 5,
        last_message_at: last_message,
        started_at: Utc::now() - TimeDelta::minutes(5),
        ..StatsSnapshot::default()
    }
}

#[test]
fn shown_statistics_change_only_on_a_tick() {
    let mut live = live();
    let now = Utc::now();

    live.delivered(now, Some(stats_at(Some(now))));
    let before = live.shown.clone();
    let changed = live.tick(now, true, Some(1));

    assert!(before.is_none());
    assert!(changed);
    assert_eq!(live.shown.as_ref().unwrap().stats.received, 5);
}

#[test]
fn statistics_do_not_move_while_not_connected() {
    let mut live = live();
    let now = Utc::now();
    live.delivered(now, Some(stats_at(Some(now))));

    let changed = live.tick(now + TimeDelta::minutes(1), false, Some(1));

    assert!(!changed);
    assert!(live.shown.is_none());
    assert!(!live.feed_stale);
}

#[test]
fn a_session_with_no_message_for_thirty_seconds_is_quiet() {
    let logs = LogCapture::start();
    let mut live = live();
    let now = Utc::now();
    live.delivered(now, Some(stats_at(Some(now - TimeDelta::seconds(31)))));

    live.tick(now, true, Some(3));
    live.tick(now, true, Some(3));

    assert!(live.shown.as_ref().unwrap().quiet);
    let noted = logs.at("DEBUG", "the quiet state changed");
    assert_eq!(noted.len(), 1, "{noted:?}");
    assert!(noted[0].contains("session=Some(3)"), "{noted:?}");
    assert!(noted[0].contains("quiet=true"), "{noted:?}");
}

#[test]
fn no_delivery_for_three_intervals_marks_the_feed_stale_until_one_arrives() {
    let mut live = live();
    let start = Utc::now();
    live.delivered(start, None);

    let fresh = live.tick(start + TimeDelta::seconds(2), true, Some(1));
    let stale_tick = live.tick(start + TimeDelta::seconds(4), true, Some(1));
    let stale = live.feed_stale;
    live.delivered(start + TimeDelta::seconds(5), None);
    live.tick(start + TimeDelta::seconds(5), true, Some(1));

    assert!(!fresh);
    assert!(stale && stale_tick);
    assert!(!live.feed_stale);
}

#[test]
fn a_feed_with_the_longest_interval_is_never_stale() {
    let mut live = LiveStats::new(Duration::from_secs(u64::MAX));
    let start = Utc::now();
    live.delivered(start, None);

    live.tick(start + TimeDelta::days(365), true, Some(1));

    assert!(!live.feed_stale);
}

#[test]
fn a_stale_feed_and_its_return_are_each_logged_once_with_the_session() {
    let logs = LogCapture::start();
    let mut live = live();
    let start = Utc::now();
    live.delivered(start, None);

    live.tick(start + TimeDelta::seconds(4), true, Some(9));
    live.tick(start + TimeDelta::seconds(5), true, Some(9));
    live.delivered(start + TimeDelta::seconds(6), None);
    live.tick(start + TimeDelta::seconds(6), true, Some(9));

    let stopped = logs.at("WARN", "no engine updates for 3x the feedback interval");
    let resumed = logs.at("INFO", "engine updates resumed");
    assert_eq!(stopped.len(), 1, "{stopped:?}");
    assert!(stopped[0].contains("session=Some(9)"), "{stopped:?}");
    assert!(stopped[0].contains("silent_s=4"), "{stopped:?}");
    assert_eq!(resumed.len(), 1, "{resumed:?}");
}
