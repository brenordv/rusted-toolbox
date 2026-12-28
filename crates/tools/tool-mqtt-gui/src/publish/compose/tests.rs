use super::*;
use common_gui_capture::compose::{PacingChoice, count_issue, interval_issue};
use rstest::rstest;

/// A composer whose every part is valid: "21.4" to `home/office`, once.
fn ready() -> Composer {
    let mut composer = Composer::default();
    composer.topic.replace_text("home/office");
    composer.common.body.replace_text("21.4");
    composer
}

/// Why `composer` can't publish to a broker that is ready.
fn issues(composer: &Composer) -> PublishIssues {
    *composer
        .compose(Ok(()))
        .expect_err("the composer has issues")
}

fn count_of(composer: &Composer) -> u64 {
    composer
        .compose(Ok(()))
        .unwrap_or_else(|issues| panic!("{issues:?}"))
        .1
        .count
}

#[test]
fn an_untouched_composer_publishes_once_at_qos_1_and_not_retained() {
    let composer = Composer::default();

    assert_eq!(composer.common.count(), Some(1));
    assert_eq!(composer.qos, Qos::AtLeastOnce);
    assert!(!composer.retain);
    assert_eq!(composer.common.pacing, PacingChoice::Batched);
}

#[rstest]
#[case::empty("", "The topic is empty")]
#[case::wildcard("a/+", "The topic must not contain the wildcards + or #")]
fn a_topic_that_cannot_be_published_to_is_the_only_issue(
    #[case] topic: &str,
    #[case] expected: &str,
) {
    let mut composer = ready();
    composer.topic.replace_text(topic);

    let issues = issues(&composer);

    assert_eq!(issues.topic.as_deref(), Some(expected));
    assert_eq!(
        (issues.len(), issues.first()),
        (1, Some(PublishField::Topic))
    );
}

#[test]
fn a_missing_broker_is_the_first_of_the_issues_and_each_part_counts() {
    let mut composer = Composer::default();
    composer.common.pacing = PacingChoice::Paced;
    composer.common.count.replace_text("0");
    composer.common.interval.replace_text("0");

    let issues = *composer
        .compose::<()>(Err("Set up the broker first".to_owned()))
        .unwrap_err();

    assert_eq!(issues.broker.as_deref(), Some("Set up the broker first"));
    assert_eq!(issues.first(), Some(PublishField::Broker));
    assert_eq!(issues.len(), 5);
}

#[rstest]
#[case::count("count", PublishField::Count)]
#[case::interval("interval", PublishField::Interval)]
#[case::body("body", PublishField::Body)]
fn the_first_issue_names_the_part_that_is_wrong(
    #[case] wrong: &str,
    #[case] expected: PublishField,
) {
    let mut composer = ready();
    composer.common.pacing = PacingChoice::Paced;
    match wrong {
        "count" => composer.common.count.replace_text("0"),
        "interval" => composer.common.interval.replace_text("0"),
        _ => composer.common.body.replace_text(""),
    }

    assert_eq!(issues(&composer).first(), Some(expected));
}

#[test]
fn an_empty_body_needs_retain() {
    let mut composer = ready();
    composer.common.body.replace_text("");
    let refused = issues(&composer);

    composer.retain = true;
    let count = count_of(&composer);

    assert_eq!(
        refused.body.as_deref(),
        Some("An empty message only clears a retained message; turn on Retain")
    );
    assert_eq!(count, 1);
}

#[rstest]
#[case::zero("0", None)]
#[case::one("1", Some(1))]
#[case::most("1000000", Some(1_000_000))]
#[case::over("1000001", None)]
fn a_count_is_a_whole_number_up_to_a_million(#[case] typed: &str, #[case] expected: Option<u64>) {
    let mut composer = ready();
    composer.common.count.replace_text(typed);

    match expected {
        Some(count) => assert_eq!(count_of(&composer), count),
        None => assert_eq!(issues(&composer).count, Some(count_issue())),
    }
}

#[test]
fn an_interval_only_matters_when_paced() {
    let mut composer = ready();
    composer.common.interval.replace_text("0");
    let batched = count_of(&composer);

    composer.common.pacing = PacingChoice::Paced;
    let paced = issues(&composer);

    assert_eq!(batched, 1);
    assert_eq!(paced.interval, Some(interval_issue()));
    assert_eq!(paced.len(), 1);
}

#[test]
fn a_template_that_does_not_compile_is_an_issue_of_the_body() {
    let mut composer = ready();
    composer.common.body.replace_text("{{no-such-thing}}");
    composer.common.set_template(true);

    let issues = issues(&composer);

    assert!(issues.body.is_some());
    assert_eq!(issues.len(), 1);
}

/// The plan's body, count, QoS, and retain as its `Debug` shows them.
fn plan(composer: &Composer) -> String {
    let (_, composed) = composer
        .compose(Ok(()))
        .unwrap_or_else(|issues| panic!("{issues:?}"));
    format!("{:?}", composed.plan)
}

#[test]
fn a_plan_takes_every_field() {
    let mut composer = ready();
    composer.common.count.replace_text("7");
    composer.qos = Qos::ExactlyOnce;
    composer.retain = true;

    assert_eq!(
        plan(&composer),
        "PublishPlan { topic_bytes: 11, body: \"4 bytes\", count: 7, qos: ExactlyOnce, \
         retain: true, .. }"
    );
}

#[test]
fn a_template_is_rendered_and_a_body_with_template_off_goes_as_typed() {
    let mut composer = ready();
    composer.common.body.replace_text("{{sequence}}");
    let fixed = plan(&composer);

    composer.common.set_template(true);
    let template = plan(&composer);

    assert!(fixed.contains("body: \"12 bytes\""), "{fixed}");
    assert!(template.contains("body: \"template\""), "{template}");
}

#[rstest]
#[case::one("1", Qos::AtLeastOnce, false, "1 message to home/office · QoS 1")]
#[case::many(
    "1500",
    Qos::AtMostOnce,
    false,
    "1,500 messages to home/office · QoS 0"
)]
#[case::retained(
    "2",
    Qos::ExactlyOnce,
    true,
    "2 messages to home/office · QoS 2 · retained"
)]
#[case::no_count("many", Qos::AtLeastOnce, false, "Messages to home/office · QoS 1")]
fn the_idle_line_says_how_much_goes_where_and_how(
    #[case] count: &str,
    #[case] qos: Qos,
    #[case] retain: bool,
    #[case] expected: &str,
) {
    let mut composer = ready();
    composer.common.count.replace_text(count);
    composer.qos = qos;
    composer.retain = retain;

    assert_eq!(composer.summary("home/office"), expected);
}

#[rstest]
#[case::with_a_topic("home/office", "Clear the retained message on home/office")]
#[case::without_one("", "Clear the retained message")]
fn an_empty_retained_message_is_said_to_clear(#[case] topic: &str, #[case] expected: &str) {
    let mut composer = ready();
    composer.topic.replace_text(topic);
    composer.common.body.replace_text("");
    composer.retain = true;

    assert_eq!(composer.summary(topic), expected);
}

#[test]
fn the_idle_line_leaves_out_a_topic_that_is_not_valid() {
    let mut composer = ready();
    composer.topic.replace_text("a/+");

    assert_eq!(composer.summary("a/+"), "1 message · QoS 1");
}

#[test]
fn debug_shows_no_topic_and_no_body() {
    let mut composer = Composer::default();
    composer.topic.replace_text("marker/topic");
    composer.common.body.replace_text("marker-body");

    let shown = format!("{composer:?} {:?}", composer.compose(Ok(())));

    assert!(!shown.contains("marker"), "{shown}");
}
