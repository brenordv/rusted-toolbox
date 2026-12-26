//! Searching the archive by topic: a topic-filter matcher that is safe on any stored topic, and
//! the record condition built from it.

use crate::connection::TopicFilter;
use crate::models::MqttMessage;
use common_capture_store::search::RecordPredicate;
use std::sync::Arc;

const LEVEL_SEPARATOR: char = '/';
const SINGLE_LEVEL: &str = "+";
const MULTI_LEVEL: &str = "#";

/// Whether `topic` matches `filter` under MQTT 3.1.1 section 4.7, level by level:
///
/// - both are split on `/`, and an empty level is a level;
/// - `+` matches exactly one level, an empty one included;
/// - `#` matches every remaining level, none included, so `sport/#` matches `sport`;
/// - any other filter level matches the same text only;
/// - a topic that starts with `$` matches no filter whose first level is `+` or `#`.
///
/// It never panics, whatever text `topic` holds. `filter` is the text of a [`TopicFilter`], so
/// `#` is its last level when it has one.
pub fn topic_matches(topic: &str, filter: &str) -> bool {
    let mut filter_levels = filter.split(LEVEL_SEPARATOR).peekable();
    let starts_with_wildcard = filter_levels
        .peek()
        .is_some_and(|level| *level == SINGLE_LEVEL || *level == MULTI_LEVEL);
    if topic.starts_with('$') && starts_with_wildcard {
        return false;
    }

    let mut topic_levels = topic.split(LEVEL_SEPARATOR);
    for filter_level in filter_levels {
        if filter_level == MULTI_LEVEL {
            return true;
        }
        match topic_levels.next() {
            Some(topic_level) if filter_level == SINGLE_LEVEL || filter_level == topic_level => {}
            Some(_) | None => return false,
        }
    }

    topic_levels.next().is_none()
}

/// The condition that keeps the archived messages whose topic matches `filter`. Pass it to the
/// archive's `search` and `export` as `&*predicate`.
pub fn topic_predicate(filter: TopicFilter) -> RecordPredicate<MqttMessage> {
    Arc::new(move |message: &MqttMessage| topic_matches(&message.topic, filter.as_str()))
}

#[cfg(test)]
mod tests {
    use super::*;
    use rstest::rstest;

    #[rstest]
    #[case::a_dollar_sign_after_the_first_level_is_plain("a/$b", "#", true)]
    #[case::plus_fills_one_level("sensors/kitchen/temp", "sensors/+/temp", true)]
    #[case::plus_is_not_two_levels("sensors/a/b/temp", "sensors/+/temp", false)]
    #[case::hash_matches_the_parent("sensors", "sensors/#", true)]
    #[case::hash_matches_one_level("sensors/a", "sensors/#", true)]
    #[case::hash_matches_many_levels("sensors/a/b", "sensors/#", true)]
    #[case::hash_needs_the_prefix("sensor", "sensors/#", false)]
    #[case::hash_alone_one_level("a", "#", true)]
    #[case::hash_alone_many_levels("a/b/c", "#", true)]
    #[case::hash_alone_skips_dollar_topics("$SYS/x", "#", false)]
    #[case::leading_plus_skips_dollar_topics("$SYS/x", "+/x", false)]
    #[case::literal_dollar_filter("$SYS/broker/uptime", "$SYS/#", true)]
    #[case::literal_dollar_level_then_plus("$SYS/x", "$SYS/+", true)]
    #[case::multi_byte_literal("温度/x", "温度/#", true)]
    #[case::multi_byte_under_hash("温度/x", "#", true)]
    #[case::plus_matches_an_empty_level("a//b", "a/+/b", true)]
    #[case::plus_matches_an_empty_first_level("/a", "+/a", true)]
    #[case::literal_is_not_a_prefix("a/b", "a", false)]
    #[case::literal_exact("a/b", "a/b", true)]
    #[case::literal_differs_by_case("a/B", "a/b", false)]
    #[case::topic_shorter_than_filter("a", "a/b", false)]
    #[case::trailing_empty_level_is_a_level("a/", "a", false)]
    #[case::plus_matches_a_trailing_empty_level("a/", "a/+", true)]
    #[case::plus_needs_a_level("a", "a/+", false)]
    fn topic_matches_follows_the_level_rules(
        #[case] topic: &str,
        #[case] filter: &str,
        #[case] expected: bool,
    ) {
        assert_eq!(topic_matches(topic, filter), expected);
    }
}
