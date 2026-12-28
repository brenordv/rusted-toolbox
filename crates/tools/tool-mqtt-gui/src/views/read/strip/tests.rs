use super::*;
use crate::test_harness::builders::stats_of;

/// `topics` topics; the ones at the end of the alphabet sent the most messages, two topics to a
/// count.
fn many(topics: u64) -> StatsSnapshot {
    stats_of((0..topics).map(|n| (format!("plant/{n:03}"), 1 + n / 2)))
}

#[test]
fn the_popover_names_the_twenty_largest_topics_and_counts_the_rest() {
    let stats = many(600);

    let (top, others) = top_topics(&stats);

    let named: u64 = top.iter().map(|(_, received)| received).sum();
    assert_eq!(top.len(), 20);
    assert_eq!(
        top[..4],
        [
            ("plant/598", 300),
            ("plant/599", 300),
            ("plant/596", 299),
            ("plant/597", 299)
        ]
    );
    assert_eq!(others, stats.received - named);
}

#[test]
fn messages_of_topics_past_the_trackers_cap_count_as_other_topics() {
    let stats = StatsSnapshot {
        received: 12,
        untracked_source_events: 5,
        ..stats_of([("home/kitchen".to_owned(), 7)])
    };

    let (top, others) = top_topics(&stats);

    assert_eq!(top, [("home/kitchen", 7)]);
    assert_eq!(others, 5);
}

#[rstest::rstest]
#[case::every_topic_tracked(0, "1,000")]
#[case::past_the_cap(1, "1,000+")]
fn the_topics_tile_marks_a_count_that_stopped_at_the_cap(
    #[case] untracked: u64,
    #[case] expected: &str,
) {
    let stats = StatsSnapshot {
        untracked_source_events: untracked,
        ..many(1_000)
    };

    let tile = topics(&stats);

    assert_eq!(tile.text, expected);
}
