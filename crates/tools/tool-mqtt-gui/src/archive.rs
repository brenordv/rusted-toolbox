//! The Export section's model: the archive search over mqtt's messages, with a topic filter
//! beside the shared rules.

use crate::state::ListSection;
use common_capture_store::search::RecordPredicate;
use common_gui_capture::archive;
use common_gui_capture::rules::RulesSpec;
use common_utils::string_utils::non_blank;
use mqtt_core::connection::TopicFilter;
use mqtt_core::models::MqttMessage;
use mqtt_core::storage::search::topic_predicate;

/// Something that happened in the Export section.
pub type ArchiveInput = archive::ArchiveInput<MqttMessage>;
/// Work the Export section asks for.
pub type ArchiveEffect = archive::ArchiveEffect<MqttMessage, ListSection>;
/// The Export section's state.
pub type ArchiveState = archive::ArchiveState<MqttMessage>;
/// A page read of an archive search.
pub type PageRequest = archive::PageRequest<MqttMessage>;
/// A bulk export of every match of a search.
pub type BulkRequest = archive::BulkRequest<MqttMessage>;
/// What the Export section's list shows.
pub type Results = archive::Results<MqttMessage>;

/// An archive search takes a time window beside its text condition.
pub const SEARCH_SPEC: RulesSpec = RulesSpec { time: true };

/// The condition the Topic filter field's `text` puts on a search; a blank field puts none.
///
/// # Errors
/// Returns what is wrong with a text that is not a topic filter.
pub fn topic_condition(text: &str) -> Result<Option<RecordPredicate<MqttMessage>>, String> {
    if non_blank(text).is_none() {
        return Ok(None);
    }
    TopicFilter::parse(text)
        .map(|filter| Some(topic_predicate(filter)))
        .map_err(|error| format!("{error:#}"))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_harness::builders::archived;
    use rstest::rstest;

    #[rstest]
    #[case::one_level("home/+/temperature", "home/kitchen/temperature", true)]
    #[case::one_level_only("home/+/temperature", "home/attic/north/temperature", false)]
    #[case::every_level("home/#", "home/attic/north/temperature", true)]
    #[case::another_case("Home/#", "home/attic", false)]
    fn a_filter_keeps_the_messages_of_its_topics(
        #[case] text: &str,
        #[case] topic: &str,
        #[case] kept: bool,
    ) {
        let condition = topic_condition(text).unwrap().unwrap();

        assert_eq!(condition(&archived(topic, 1)), kept);
    }

    #[rstest]
    #[case::empty("")]
    #[case::blank("  ")]
    fn a_blank_field_puts_no_condition_on_a_search(#[case] text: &str) {
        assert!(topic_condition(text).unwrap().is_none());
    }

    #[rstest]
    #[case::level_after_the_end("home/#/kitchen")]
    #[case::wildcard_in_a_level("home/kit+")]
    fn a_text_that_is_no_topic_filter_says_what_is_wrong(#[case] text: &str) {
        let issue = topic_condition(text).err().unwrap();

        assert!(issue.contains("misplaced wildcard"), "{issue}");
    }
}
