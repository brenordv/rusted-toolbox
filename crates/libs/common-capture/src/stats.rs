//! Live capture statistics, kept UI-free: a capture run records, consumers read
//! [`StatsSnapshot`]s.

use chrono::{DateTime, Utc};
use serde::Serialize;
use std::borrow::Cow;
use std::collections::BTreeMap;
use std::num::NonZeroUsize;
use std::sync::{Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};

/// Longest source key the tracker keeps, in bytes, before the `...` marker.
pub const MAX_SOURCE_KEY_BYTES: usize = 256;

/// Ends a source key that was cut at [`MAX_SOURCE_KEY_BYTES`].
const CUT_MARKER: &str = "...";

/// Shortest window whose rate can be the peak. A few events in a window of milliseconds give a
/// rate that no second of the run had.
const PEAK_WINDOW: Duration = Duration::from_millis(500);

/// A point-in-time copy of the capture counters and rates.
#[derive(Clone, Debug, Default, PartialEq, Serialize)]
pub struct StatsSnapshot {
    /// Events read from the service, including duplicates and unkeyable ones.
    pub received: u64,
    /// Events the sink stored for the first time.
    pub stored: u64,
    /// Events already processed this run (a re-delivery after a reconnect) or
    /// already in the sink.
    pub duplicated: u64,
    /// Stored events the capture filters did not pass (including events with
    /// no time of their own under a time filter).
    pub filtered_out: u64,
    /// Events without a sequence number, which cannot be keyed or stored.
    pub unkeyable: u64,
    /// Message and skip events dropped because the consumer lagged; capture
    /// itself never drops.
    pub ui_dropped: u64,
    /// Per source (a partition id or a topic, for example), at most the
    /// tracker's cap of them.
    pub per_source: BTreeMap<String, SourceStats>,
    /// Events from sources first seen after the cap was reached; counted in
    /// `received` and nowhere per source. Always 0 for an uncapped tracker.
    pub untracked_source_events: u64,
    /// Events received per second since the previous snapshot.
    pub current_rate: f64,
    /// Events received per second since the run started.
    pub average_rate: f64,
    /// Highest rate over at least 500 ms seen this run, or `average_rate` when that is higher.
    pub peak_rate: f64,
    pub last_message_at: Option<DateTime<Utc>>,
    pub started_at: DateTime<Utc>,
    pub elapsed: Duration,
}

/// Per-source progress: the local receive time shows whether the source is
/// still delivering, and the record's own time shows how far behind the head
/// it is.
#[derive(Clone, Debug, Default, PartialEq, Serialize)]
pub struct SourceStats {
    pub received: u64,
    /// Local clock.
    pub last_received_at: Option<DateTime<Utc>>,
    /// The record's own time when it has one (a broker's enqueue time, for
    /// example).
    pub last_record_time: Option<DateTime<Utc>>,
}

/// Thread-safe accumulator behind [`StatsSnapshot`].
#[derive(Debug)]
pub struct StatsTracker {
    started_at: DateTime<Utc>,
    started: Instant,
    source_cap: Option<NonZeroUsize>,
    state: Mutex<TrackerState>,
}

#[derive(Debug, Default)]
struct TrackerState {
    received: u64,
    stored: u64,
    duplicated: u64,
    filtered_out: u64,
    unkeyable: u64,
    ui_dropped: u64,
    per_source: BTreeMap<String, SourceStats>,
    untracked_source_events: u64,
    last_message_at: Option<DateTime<Utc>>,
    /// Starts at the previous snapshot and gives the current rate.
    current: RateWindow,
    /// Starts at the first snapshot [`PEAK_WINDOW`] or more after its last start, so it can cover
    /// several snapshots.
    peak: RateWindow,
    /// Highest rate over a full peak window; 0 before the first one.
    peak_rate: f64,
}

/// The time and the received count from which a rate is computed.
#[derive(Clone, Copy, Debug, Default)]
struct RateWindow {
    /// `None`: the start of the run.
    since: Option<Instant>,
    received_at_start: u64,
}

impl RateWindow {
    /// The length of the window at `now`, and the events per second in it, for a run that
    /// started at `run_start` and has received `received` events.
    fn measure(&self, run_start: Instant, now: Instant, received: u64) -> (Duration, f64) {
        let length = now.saturating_duration_since(self.since.unwrap_or(run_start));
        (
            length,
            per_second(received - self.received_at_start, length),
        )
    }
}

impl StatsTracker {
    /// Starts a tracker whose run began at `started_at` (wall clock) and now.
    /// It keeps every source it sees.
    pub fn new(started_at: DateTime<Utc>) -> Self {
        Self::with_cap(started_at, None)
    }

    /// Starts a tracker like [`new`](Self::new) that keeps at most `cap`
    /// sources. Events from a source first seen once `cap` sources are kept
    /// count in `received` and `untracked_source_events` only; a kept source
    /// is never dropped.
    pub fn with_source_cap(started_at: DateTime<Utc>, cap: NonZeroUsize) -> Self {
        Self::with_cap(started_at, Some(cap))
    }

    fn with_cap(started_at: DateTime<Utc>, source_cap: Option<NonZeroUsize>) -> Self {
        Self {
            started_at,
            started: Instant::now(),
            source_cap,
            state: Mutex::new(TrackerState::default()),
        }
    }

    /// Records one event read from `source`, received locally at
    /// `received_at`, with `record_time` as the record's own time. A source
    /// longer than [`MAX_SOURCE_KEY_BYTES`] counts under its first bytes, cut
    /// on a character boundary, followed by `...`.
    pub fn record_received(
        &self,
        source: &str,
        received_at: DateTime<Utc>,
        record_time: Option<DateTime<Utc>>,
    ) {
        let mut state = self.lock();
        state.received += 1;
        state.last_message_at = Some(received_at);

        let key = source_key(source);
        let cap_reached = self
            .source_cap
            .is_some_and(|cap| state.per_source.len() >= cap.get());
        let TrackerState {
            per_source,
            untracked_source_events,
            ..
        } = &mut *state;
        let tracked = match per_source.get_mut(key.as_ref()) {
            Some(tracked) => tracked,
            None if cap_reached => {
                *untracked_source_events += 1;
                return;
            }
            None => per_source.entry(key.into_owned()).or_default(),
        };
        tracked.received += 1;
        tracked.last_received_at = Some(received_at);
        if record_time.is_some() {
            tracked.last_record_time = record_time;
        }
    }

    pub fn record_stored(&self) {
        self.lock().stored += 1;
    }

    pub fn record_duplicate(&self) {
        self.lock().duplicated += 1;
    }

    pub fn record_filtered(&self) {
        self.lock().filtered_out += 1;
    }

    pub fn record_unkeyable(&self) {
        self.lock().unkeyable += 1;
    }

    pub fn record_ui_dropped(&self) {
        self.lock().ui_dropped += 1;
    }

    /// Returns the current numbers and starts a new rate window, so the next
    /// snapshot's `current_rate` covers only the time since this one.
    pub fn snapshot(&self) -> StatsSnapshot {
        self.snapshot_at(Instant::now())
    }

    fn snapshot_at(&self, now: Instant) -> StatsSnapshot {
        let elapsed = now.saturating_duration_since(self.started);
        let mut state = self.lock();

        let received = state.received;
        let next_window = RateWindow {
            since: Some(now),
            received_at_start: received,
        };
        let average_rate = per_second(received, elapsed);
        let (_, current_rate) = state.current.measure(self.started, now, received);
        let (peak_length, rate) = state.peak.measure(self.started, now, received);
        if peak_length >= PEAK_WINDOW {
            state.peak_rate = state.peak_rate.max(rate);
            state.peak = next_window;
        }
        state.current = next_window;

        StatsSnapshot {
            received: state.received,
            stored: state.stored,
            duplicated: state.duplicated,
            filtered_out: state.filtered_out,
            unkeyable: state.unkeyable,
            ui_dropped: state.ui_dropped,
            per_source: state.per_source.clone(),
            untracked_source_events: state.untracked_source_events,
            current_rate,
            average_rate,
            peak_rate: state.peak_rate.max(average_rate),
            last_message_at: state.last_message_at,
            started_at: self.started_at,
            elapsed,
        }
    }

    fn lock(&self) -> MutexGuard<'_, TrackerState> {
        // Every critical section is a few counter updates that leave the state
        // consistent, so a panic elsewhere while holding the lock cannot leave
        // a half-written state; recovering the guard keeps statistics flowing.
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

/// The key `source` counts under: `source` itself up to
/// [`MAX_SOURCE_KEY_BYTES`], otherwise its longest prefix of at most that many
/// bytes that ends on a character boundary, followed by `...`.
fn source_key(source: &str) -> Cow<'_, str> {
    if source.len() <= MAX_SOURCE_KEY_BYTES {
        return Cow::Borrowed(source);
    }
    let cut = source.floor_char_boundary(MAX_SOURCE_KEY_BYTES);

    Cow::Owned(format!("{}{CUT_MARKER}", &source[..cut]))
}

fn per_second(count: u64, over: Duration) -> f64 {
    let seconds = over.as_secs_f64();
    if seconds > 0.0 {
        count as f64 / seconds
    } else {
        0.0
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use rstest::rstest;

    fn capped(cap: usize) -> StatsTracker {
        StatsTracker::with_source_cap(Utc::now(), NonZeroUsize::new(cap).unwrap())
    }

    fn receive(tracker: &StatsTracker, source: &str) {
        tracker.record_received(source, Utc::now(), None);
    }

    #[test]
    fn counters_accumulate_into_the_snapshot() {
        let tracker = StatsTracker::new(Utc::now());
        let received_at = Utc::now();
        let enqueued_at = received_at - chrono::Duration::seconds(5);

        tracker.record_received("0", received_at, Some(enqueued_at));
        tracker.record_received("1", received_at, None);
        tracker.record_stored();
        tracker.record_duplicate();
        tracker.record_filtered();
        tracker.record_unkeyable();
        tracker.record_ui_dropped();
        let snapshot = tracker.snapshot();

        assert_eq!(snapshot.received, 2);
        assert_eq!(snapshot.stored, 1);
        assert_eq!(snapshot.duplicated, 1);
        assert_eq!(snapshot.filtered_out, 1);
        assert_eq!(snapshot.unkeyable, 1);
        assert_eq!(snapshot.ui_dropped, 1);
        assert_eq!(snapshot.last_message_at, Some(received_at));
        assert_eq!(
            snapshot.per_source["0"],
            SourceStats {
                received: 1,
                last_received_at: Some(received_at),
                last_record_time: Some(enqueued_at),
            }
        );
        assert_eq!(snapshot.per_source["1"].last_record_time, None);
    }

    #[test]
    fn current_rate_covers_only_the_window_since_the_previous_snapshot() {
        let tracker = StatsTracker::new(Utc::now());
        let start = tracker.started;
        for _ in 0..10 {
            tracker.record_received("0", Utc::now(), None);
        }

        let first = tracker.snapshot_at(start + Duration::from_secs(2));
        let second = tracker.snapshot_at(start + Duration::from_secs(4));

        assert_eq!(first.current_rate, 5.0);
        assert_eq!(second.current_rate, 0.0);
        assert_eq!(second.peak_rate, 5.0);
        assert_eq!(second.average_rate, 2.5);
    }

    #[rstest]
    #[case::a_burst_in_a_short_last_window(100, 1000, 5, 2, 104.8)]
    #[case::a_run_that_starts_late_and_ends_early(0, 1000, 700, 300, 538.5)]
    #[case::a_short_last_window_below_the_peak(100, 1000, 1, 300, 100.0)]
    #[case::a_last_window_just_under_the_limit(100, 1000, 400, 499, 333.6)]
    #[case::a_last_window_at_the_limit(100, 1000, 400, 500, 800.0)]
    #[case::a_run_shorter_than_one_window(30, 100, 0, 100, 150.0)]
    fn the_peak_rate_comes_from_full_windows_or_the_average(
        #[case] first: u32,
        #[case] first_ms: u64,
        #[case] last: u32,
        #[case] last_ms: u64,
        #[case] expected: f64,
    ) {
        let tracker = StatsTracker::new(Utc::now());
        let first_end = tracker.started + Duration::from_millis(first_ms);

        (0..first).for_each(|_| receive(&tracker, "0"));
        tracker.snapshot_at(first_end);
        (0..last).for_each(|_| receive(&tracker, "0"));
        let snapshot = tracker.snapshot_at(first_end + Duration::from_millis(last_ms));

        assert!(
            (snapshot.peak_rate - expected).abs() < 0.05,
            "{} is not {expected}",
            snapshot.peak_rate
        );
    }

    #[rstest]
    #[case::each_100_ms(100, 200.0)]
    #[case::each_300_ms(300, 100.0)]
    #[case::each_second(1000, 100.0)]
    fn the_peak_does_not_need_snapshots_half_a_second_apart(
        #[case] interval_ms: u64,
        #[case] expected: f64,
    ) {
        let tracker = StatsTracker::new(Utc::now());
        // 100 events in the half second after the first second of a run of 6 seconds.
        let arrivals = || (0..100).map(|event| 1000 + event * 5);
        let mut snapshot = StatsSnapshot::default();

        for round in 1..=6000 / interval_ms {
            let now_ms = round * interval_ms;
            arrivals()
                .filter(|at| (now_ms - interval_ms..now_ms).contains(at))
                .for_each(|_| receive(&tracker, "0"));
            snapshot = tracker.snapshot_at(tracker.started + Duration::from_millis(now_ms));
        }

        assert!(
            (snapshot.peak_rate - expected).abs() < 0.05,
            "{} is not {expected}",
            snapshot.peak_rate
        );
    }

    #[test]
    fn a_snapshot_at_the_start_instant_reports_zero_rates() {
        let tracker = StatsTracker::new(Utc::now());
        tracker.record_received("0", Utc::now(), None);

        let snapshot = tracker.snapshot_at(tracker.started);

        assert_eq!(snapshot.current_rate, 0.0);
        assert_eq!(snapshot.average_rate, 0.0);
    }

    #[test]
    fn a_poisoned_lock_keeps_recording() {
        let tracker = std::sync::Arc::new(StatsTracker::new(Utc::now()));
        let poisoner = std::sync::Arc::clone(&tracker);
        let _ = std::thread::spawn(move || {
            let _guard = poisoner.state.lock().unwrap();
            panic!("poison the stats lock");
        })
        .join();

        tracker.record_stored();

        assert_eq!(tracker.snapshot().stored, 1);
    }

    #[test]
    fn a_capped_tracker_keeps_the_first_sources_and_counts_the_rest() {
        let tracker = capped(2);

        receive(&tracker, "a");
        receive(&tracker, "b");
        receive(&tracker, "c");
        receive(&tracker, "a");
        let snapshot = tracker.snapshot();

        assert_eq!(
            snapshot.per_source.keys().collect::<Vec<_>>(),
            vec!["a", "b"]
        );
        assert_eq!(snapshot.per_source["a"].received, 2);
        assert_eq!(snapshot.per_source["b"].received, 1);
        assert_eq!(snapshot.untracked_source_events, 1);
        assert_eq!(snapshot.received, 4);
    }

    #[test]
    fn a_tracked_source_keeps_counting_after_the_cap_is_reached() {
        let tracker = capped(1);

        receive(&tracker, "a");
        receive(&tracker, "b");
        receive(&tracker, "a");
        receive(&tracker, "a");

        assert_eq!(tracker.snapshot().per_source["a"].received, 3);
    }

    #[test]
    fn an_uncapped_tracker_never_counts_untracked_events() {
        let tracker = StatsTracker::new(Utc::now());

        (0..100).for_each(|source| receive(&tracker, &source.to_string()));
        let snapshot = tracker.snapshot();

        assert_eq!(snapshot.per_source.len(), 100);
        assert_eq!(snapshot.untracked_source_events, 0);
    }

    #[rstest]
    #[case::at_the_limit("s".repeat(256), "s".repeat(256))]
    #[case::one_byte_over("s".repeat(257), format!("{}...", "s".repeat(256)))]
    fn a_source_key_is_cut_at_256_bytes(#[case] source: String, #[case] expected: String) {
        let tracker = StatsTracker::new(Utc::now());

        receive(&tracker, &source);

        assert_eq!(
            tracker.snapshot().per_source.keys().collect::<Vec<_>>(),
            vec![&expected]
        );
    }

    #[test]
    fn a_cut_key_lands_on_a_character_boundary() {
        let tracker = StatsTracker::new(Utc::now());
        let source = format!("{}温", "s".repeat(255));

        receive(&tracker, &source);

        assert_eq!(
            tracker.snapshot().per_source.keys().collect::<Vec<_>>(),
            vec![&format!("{}...", "s".repeat(255))]
        );
    }

    #[test]
    fn long_sources_sharing_their_first_256_bytes_count_together() {
        let tracker = StatsTracker::new(Utc::now());
        let shared = "s".repeat(256);

        receive(&tracker, &format!("{shared}{}", "a".repeat(44)));
        receive(&tracker, &format!("{shared}{}", "b".repeat(44)));
        let snapshot = tracker.snapshot();

        assert_eq!(
            snapshot
                .per_source
                .values()
                .map(|stats| stats.received)
                .collect::<Vec<_>>(),
            vec![2]
        );
        assert_eq!(snapshot.received, 2);
    }
}
