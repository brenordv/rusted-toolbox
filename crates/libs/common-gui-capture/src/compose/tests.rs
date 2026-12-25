use super::*;
use rstest::rstest;

const EVENT_WORDS: ComposeWords = ComposeWords {
    one: "event",
    many: "events",
    body_over_cap: "Bodies over 1 MB don't fit this editor; use t send",
};
const MESSAGE_WORDS: ComposeWords = ComposeWords {
    one: "message",
    many: "messages",
    body_over_cap: "Bodies over 1 MB don't fit this editor; use t publish",
};

fn composer() -> BodyComposer {
    BodyComposer::new(&EVENT_WORDS)
}

fn with_template(body: &str) -> BodyComposer {
    let mut composer = composer();
    composer.body.replace_text(body);
    composer.set_template(true);
    composer
}

fn sample_text(composer: &BodyComposer) -> Option<String> {
    match composer.template() {
        TemplateState::Ready { sample, .. } => sample.clone().ok(),
        TemplateState::Off | TemplateState::OverCap | TemplateState::Invalid(_) => None,
    }
}

fn paced(interval: &str) -> BodyComposer {
    let mut composer = composer();
    composer.pacing = PacingChoice::Paced;
    composer.interval.replace_text(interval);
    composer
}

#[rstest]
#[case::zero("0")]
#[case::over_the_cap("1000001")]
#[case::letters("abc")]
#[case::signed("+5")]
#[case::empty("")]
#[case::past_u64("1234567890123456789012345")]
fn a_bad_count_is_its_issue(#[case] count: &str) {
    let mut composer = composer();
    composer.count.replace_text(count);

    let issues = composer.issues();

    assert_eq!(
        issues,
        BodyIssues {
            count: Some("Enter a number from 1 to 1,000,000".to_owned()),
            ..BodyIssues::default()
        }
    );
}

#[rstest]
#[case::zero("0")]
#[case::over_an_hour("3600001")]
#[case::letters("abc")]
#[case::signed("+5")]
#[case::empty("")]
fn a_bad_interval_is_its_issue_while_paced(#[case] interval: &str) {
    let composer = paced(interval);

    let issues = composer.issues();

    assert_eq!(
        issues,
        BodyIssues {
            interval: Some("Enter an interval from 1 to 3,600,000 ms (one hour)".to_owned()),
            ..BodyIssues::default()
        }
    );
}

#[test]
fn a_bad_interval_is_no_issue_while_batched() {
    let mut composer = paced("abc");
    composer.pacing = PacingChoice::Batched;

    let composed = composer.validate().unwrap();

    assert_eq!(composed.pacing, Pacing::batched());
}

#[test]
fn a_body_over_the_cap_is_its_issue() {
    let mut composer = composer();
    composer.body.replace_text("x".repeat(BODY_CAP + 1));

    let issues = composer.issues();

    assert!(issues.body.is_some());
    assert_eq!((issues.count, issues.interval), (None, None));
}

#[test]
fn a_body_at_the_cap_has_no_issue() {
    let mut composer = composer();
    composer.body.replace_text("x".repeat(BODY_CAP));

    assert!(composer.issues().is_empty());
}

#[test]
fn turning_the_switch_off_clears_the_template_issue() {
    let mut composer = with_template("{{person.fullname}}");

    composer.set_template(false);

    assert!(composer.issues().is_empty());
    assert!(!composer.template().is_on());
}

#[rstest]
#[case::events(
    &EVENT_WORDS,
    "Bodies over 1 MB don't fit this editor; use t send"
)]
#[case::messages(
    &MESSAGE_WORDS,
    "Bodies over 1 MB don't fit this editor; use t publish"
)]
fn a_template_body_over_the_cap_has_the_forms_own_cap_issue_and_no_compile_issue(
    #[case] words: &'static ComposeWords,
    #[case] expected: &str,
) {
    let mut composer = BodyComposer::new(words);
    composer
        .body
        .replace_text(format!("{{{{nope}}}}{}", "x".repeat(BODY_CAP)));
    composer.set_template(true);

    let issues = composer.issues();

    assert_eq!(
        issues,
        BodyIssues {
            body: Some(expected.to_owned()),
            ..BodyIssues::default()
        }
    );
}

#[rstest]
#[case::over_cap_shrinks_to_a_template("{{random.integer}}", Some(1), false)]
#[case::over_cap_shrinks_to_a_broken_template("{{nope}}", None, true)]
fn an_edit_that_brings_an_over_cap_body_under_the_cap_recompiles_it(
    #[case] body: &str,
    #[case] placeholders: Option<usize>,
    #[case] invalid: bool,
) {
    let mut composer = with_template(&"x".repeat(BODY_CAP + 1));
    let over_cap = matches!(composer.template(), TemplateState::OverCap);

    composer.body.replace_text(body);
    composer.refresh_template();

    let state = composer.template();
    assert!(over_cap);
    assert_eq!(
        state.template().map(|t| t.placeholder_count()),
        placeholders
    );
    assert_eq!(state.issue().is_some(), invalid);
}

#[test]
fn an_edit_while_the_switch_is_off_compiles_nothing() {
    let mut composer = composer();
    composer.body.replace_text("{{nope}}");

    composer.refresh_template();

    assert!(!composer.template().is_on());
    assert!(composer.issues().is_empty());
}

#[test]
fn regenerate_bumps_the_generation_of_a_compiled_template() {
    let mut composer = with_template("{{internet.password}}");

    let rendered = composer.regenerate();

    assert!(rendered);
    assert!(matches!(
        composer.template(),
        TemplateState::Ready { generation: 1, .. }
    ));
}

#[test]
fn the_sample_shows_the_number_the_next_event_gets_and_regenerate_keeps_it() {
    let mut composer = composer();
    composer.sequence().store(4, Ordering::Relaxed);
    composer.body.replace_text("n={{sequence}}");

    composer.set_template(true);
    let switched = sample_text(&composer);
    composer.body.replace_text("m={{sequence}}");
    composer.refresh_template();
    let edited = sample_text(&composer);
    composer.regenerate();

    assert_eq!(switched.as_deref(), Some("n=4"));
    assert_eq!(edited.as_deref(), Some("m=4"));
    assert_eq!(sample_text(&composer).as_deref(), Some("m=4"));
    assert_eq!(composer.sequence().load(Ordering::Relaxed), 4);
}

#[rstest]
#[case::zero(0, false)]
#[case::one(1, true)]
#[case::the_maximum(1_000_000, true)]
#[case::one_more(1_000_001, false)]
fn validate_takes_the_counts_the_pacing_rule_takes(#[case] count: u64, #[case] taken: bool) {
    let mut composer = composer();
    composer.count.replace_text(count.to_string());

    let composed = composer.validate();

    assert_eq!(checked_count(count).is_ok(), taken);
    assert_eq!(
        composed.map(|composed| composed.count),
        if taken {
            Ok(count)
        } else {
            Err(BodyIssues {
                count: Some("Enter a number from 1 to 1,000,000".to_owned()),
                ..BodyIssues::default()
            })
        }
    );
}

#[rstest]
#[case::zero(0, false)]
#[case::one_millisecond(1, true)]
#[case::one_hour(3_600_000, true)]
#[case::one_more(3_600_001, false)]
fn validate_takes_the_intervals_the_pacing_rule_takes(#[case] ms: u64, #[case] taken: bool) {
    let interval = Duration::from_millis(ms);

    let composed = paced(&ms.to_string()).validate();

    assert_eq!(Pacing::interval(interval).is_ok(), taken);
    assert_eq!(
        composed.map(|composed| composed.pacing.get()),
        if taken {
            Ok(Some(interval))
        } else {
            Err(BodyIssues {
                interval: Some("Enter an interval from 1 to 3,600,000 ms (one hour)".to_owned()),
                ..BodyIssues::default()
            })
        }
    );
}

#[test]
fn every_wrong_part_is_reported() {
    let mut composer = paced("abc");
    composer.count.replace_text("0");
    composer.body.replace_text("{{nope}}");
    composer.set_template(true);

    let issues = composer.validate().unwrap_err();

    assert!(issues.count.is_some() && issues.interval.is_some() && issues.body.is_some());
}

#[rstest]
#[case::one_event(1, &EVENT_WORDS, "1 event")]
#[case::many_events(1_000, &EVENT_WORDS, "1,000 events")]
#[case::one_message(1, &MESSAGE_WORDS, "1 message")]
#[case::no_messages(0, &MESSAGE_WORDS, "0 messages")]
fn units_uses_the_forms_own_words(
    #[case] count: u64,
    #[case] words: &ComposeWords,
    #[case] expected: &str,
) {
    assert_eq!(units(count, words), expected);
}

#[test]
fn debug_of_the_composer_shows_its_size_and_choices_and_no_text() {
    let mut composer = with_template("secret-body {{person.email}}");
    composer.count.replace_text("secret-count");

    let rendered = format!("{composer:?}");

    assert!(!rendered.contains("secret"), "{rendered}");
    assert!(rendered.contains("body_len: 28"), "{rendered}");
    assert!(rendered.contains("placeholders: 1"), "{rendered}");
}
