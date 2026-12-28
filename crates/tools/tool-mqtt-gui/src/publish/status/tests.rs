use super::*;
use crate::publish::PublishInput;
use crate::state::{AppState, Effect, Input};
use crate::test_harness::builders::{
    HOME_BROKER, at, compose, connect, home_config, home_open, profile_home, publish_at,
    publish_ended, publish_progress, publish_summary, start_publish, state, with_profiles,
};
use chrono::TimeDelta;
use common_capture_store::config_file::ConfigLoad;
use common_gui_capture::compose::PacingChoice;
use mqtt_core::publisher::PublishProgress;
use rstest::rstest;

/// The phase, the phrase, and the detail of what `s` says.
fn said(s: &AppState) -> (Phase, String, Option<String>) {
    let Status {
        phase,
        phrase,
        detail,
    } = status(&s.publish, &s.destination(), s.profiles().loading());
    (phase, phrase, detail)
}

fn expect(phase: Phase, phrase: &str, detail: &str) -> (Phase, String, Option<String>) {
    (phase, phrase.to_owned(), Some(detail.to_owned()))
}

/// Ready to publish "21.4" to `home/office` on `localhost`, `count` times.
fn ready(count: &str) -> AppState {
    let mut s = state();
    compose(&mut s, "home/office", "21.4");
    s.publish.composer.common.count.replace_text(count);
    s
}

/// `ready(count)` with a run that stands at `progress`.
fn publishing(count: &str, progress: PublishProgress) -> AppState {
    let mut s = ready(count);
    let run = start_publish(&mut s).run;
    s.apply(publish_at(run, progress));
    s
}

fn stalled(sent: u64, confirmed: u64) -> PublishProgress {
    PublishProgress {
        stalled: true,
        ..publish_progress(sent, confirmed)
    }
}

#[test]
fn an_untouched_section_is_not_ready_and_a_filled_one_says_what_goes_where() {
    let untouched = said(&state());

    let filled = said(&ready("1"));

    assert_eq!(
        untouched,
        expect(Phase::NotReady, "Not ready to publish", "1 message · QoS 1")
    );
    assert_eq!(
        filled,
        expect(
            Phase::Ready,
            "Ready to publish",
            "1 message to home/office · QoS 1"
        )
    );
}

fn no_host(s: &mut AppState) {
    s.form.host.replace_text("");
}

fn no_user_for_the_password(s: &mut AppState) {
    s.form.password_edit_mut().replace_text("marker-7");
}

fn wildcard_topic(s: &mut AppState) {
    s.publish.composer.topic.replace_text("home/+");
}

fn no_count(s: &mut AppState) {
    s.publish.composer.common.count.replace_text("0");
}

fn no_interval(s: &mut AppState) {
    s.publish.composer.common.pacing = PacingChoice::Paced;
    s.publish.composer.common.interval.replace_text("0");
}

fn empty_body(s: &mut AppState) {
    s.publish.composer.common.body.replace_text("");
}

fn broken_template(s: &mut AppState) {
    s.publish
        .composer
        .common
        .body
        .replace_text("{{no-such-thing}}");
    s.publish.composer.common.set_template(true);
}

const TO_THE_OFFICE: &str = "1 message to home/office · QoS 1";

#[rstest]
#[case::no_broker(no_host, TO_THE_OFFICE)]
#[case::sign_in(no_user_for_the_password, TO_THE_OFFICE)]
#[case::topic(wildcard_topic, "1 message · QoS 1")]
#[case::count(no_count, "Messages to home/office · QoS 1")]
#[case::interval(no_interval, TO_THE_OFFICE)]
#[case::body(empty_body, TO_THE_OFFICE)]
#[case::template(broken_template, TO_THE_OFFICE)]
fn an_issue_no_press_showed_yet_makes_the_section_not_ready(
    #[case] spoil: fn(&mut AppState),
    #[case] detail: &str,
) {
    let mut s = ready("1");
    spoil(&mut s);

    let shown = said(&s);
    let refused = s.apply(Input::Publish(PublishInput::PublishPressed));

    assert_eq!(
        shown,
        expect(Phase::NotReady, "Not ready to publish", detail)
    );
    assert!(refused.effects.is_empty());
    assert_eq!(said(&s).0, Phase::Issues);
}

#[test]
fn while_a_profile_loads_the_section_is_not_ready_and_says_why() {
    let mut s = with_profiles(ready("1"));
    let before = said(&s).0;

    let picked = s.apply(Input::ProfilePicked(profile_home(HOME_BROKER)));
    let loading = said(&s);
    let press = s.apply(Input::Publish(PublishInput::PublishPressed));
    let [Effect::LoadProfile { request, .. }] = picked.effects.as_slice() else {
        panic!("the pick started no load: {:?}", picked.effects);
    };
    s.apply(Input::ProfileLoaded {
        request: *request,
        result: Ok(ConfigLoad::Loaded(Box::new(home_config()))),
    });

    assert!(press.effects.is_empty(), "{:?}", press.effects);
    assert_eq!(
        loading,
        expect(
            Phase::NotReady,
            "Not ready to publish",
            "A profile is loading"
        )
    );
    assert_eq!((before, said(&s).0), (Phase::Ready, Phase::Ready));
}

#[rstest]
#[case::one("21.4", "Fix 1 field to publish")]
#[case::two("", "Fix 2 fields to publish")]
fn a_press_with_issues_says_how_many_fields_need_fixing(
    #[case] body: &str,
    #[case] expected: &str,
) {
    let mut s = state();
    compose(&mut s, "", body);

    let out = s.apply(Input::Publish(PublishInput::PublishPressed));

    assert!(out.effects.is_empty());
    assert_eq!(
        said(&s),
        expect(Phase::Issues, "Some fields need fixing", expected)
    );
}

#[test]
fn a_session_whose_typed_password_is_gone_blocks_whatever_else_there_is_to_say() {
    let rt = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap();
    let mut s = home_open();
    s.form.password_edit_mut().replace_text("marker-7");
    connect(&mut s, &rt);

    let shown = said(&s);

    assert_eq!(
        shown,
        expect(
            Phase::Blocked,
            "Can't publish now",
            "The password you typed was cleared when reading started. Disconnect and type it \
             again to publish."
        )
    );
}

#[test]
fn a_run_that_prepares_names_the_broker_it_connects_to() {
    let mut s = ready("3");

    start_publish(&mut s);

    assert_eq!(
        said(&s),
        expect(Phase::Connecting, "Connecting", "localhost:1883")
    );
}

#[test]
fn a_run_that_publishes_shows_its_counts_and_how_long_it_runs() {
    let mut s = publishing("1500", publish_progress(1, 0));
    s.apply(publish_at(1, publish_progress(1_200, 1_100)));

    s.apply(Input::Tick(at() + TimeDelta::seconds(75)));

    assert_eq!(
        said(&s),
        expect(
            Phase::Publishing,
            "Publishing",
            "Published 1,200 of 1,500 · 1,100 confirmed · 1m 15s"
        )
    );
}

#[test]
fn at_qos_0_no_confirmations_are_counted() {
    let mut s = ready("3");
    s.publish.composer.qos = Qos::AtMostOnce;
    let run = start_publish(&mut s).run;

    s.apply(publish_at(run, publish_progress(2, 2)));

    assert_eq!(
        said(&s),
        expect(Phase::Publishing, "Publishing", "Published 2 of 3 · 0s")
    );
}

#[test]
fn a_stall_has_its_own_phrase_until_the_broker_confirms_again() {
    let mut s = publishing("3", publish_progress(2, 0));

    s.apply(publish_at(1, stalled(2, 1)));
    let waiting = said(&s);
    s.apply(publish_at(1, publish_progress(3, 2)));

    assert_eq!(
        waiting,
        expect(
            Phase::Waiting,
            "Waiting for the broker",
            "Published 2 of 3 · 1 confirmed · 0s"
        )
    );
    assert_eq!(
        said(&s),
        expect(
            Phase::Publishing,
            "Publishing",
            "Published 3 of 3 · 2 confirmed · 0s"
        )
    );
}

#[test]
fn a_paced_run_with_nothing_outstanding_never_waits_for_the_broker() {
    let mut s = publishing("3", publish_progress(1, 1));
    let mut phases = Vec::new();

    for (minute, sent) in [(2, 1), (3, 2), (5, 3)] {
        s.apply(publish_at(1, publish_progress(sent, sent)));
        s.apply(Input::Tick(at() + TimeDelta::minutes(minute)));
        phases.push(said(&s).0);
    }

    assert_eq!(phases, [Phase::Publishing; 3]);
}

#[test]
fn a_cancel_that_was_asked_for_wins_over_a_stall_and_over_connecting() {
    let mut preparing = ready("3");
    start_publish(&mut preparing);
    let mut waiting = publishing("3", stalled(2, 1));

    for s in [&mut preparing, &mut waiting] {
        s.apply(Input::Publish(PublishInput::CancelPressed));
    }

    assert_eq!(
        said(&preparing),
        expect(Phase::Canceling, "Canceling", "localhost:1883")
    );
    assert_eq!(
        said(&waiting),
        expect(
            Phase::Canceling,
            "Canceling",
            "Published 2 of 3 · 1 confirmed · 0s"
        )
    );
}

const ACK_LIMIT: &str = "The broker confirmed 1 of 3 publications and nothing more for 2 minutes; \
                         the others may or may not have arrived";

#[rstest]
#[case::completed(
    "3",
    PublishEnd::Completed,
    Phase::Completed,
    "Published 3 messages to home/office"
)]
#[case::one(
    "1",
    PublishEnd::Completed,
    Phase::Completed,
    "Published 1 message to home/office"
)]
#[case::cancelled("5", PublishEnd::Cancelled, Phase::Canceled, "Canceled after 3 of 5")]
#[case::acknowledgment_limit(
    "3",
    PublishEnd::Failed(ACK_LIMIT.to_owned()),
    Phase::Failed,
    "The publish failed: The broker confirmed 1 of 3 publications and nothing more for 2 minutes; \
     the others may or may not have arrived"
)]
fn an_end_is_one_line_with_nothing_beside_it(
    #[case] count: &str,
    #[case] end: PublishEnd,
    #[case] phase: Phase,
    #[case] phrase: &str,
) {
    let mut s = publishing(count, publish_progress(1, 0));
    let sent = count.parse::<u64>().unwrap().min(3);

    s.apply(publish_ended(1, sent, end));

    assert_eq!(said(&s), (phase, phrase.to_owned(), None));
}

#[test]
fn issues_after_a_run_come_before_how_it_ended() {
    let mut s = publishing("1", publish_progress(1, 1));
    s.apply(publish_ended(1, 1, PublishEnd::Completed));
    s.publish.composer.topic.replace_text("");

    s.apply(Input::Publish(PublishInput::PublishPressed));

    assert_eq!(said(&s).0, Phase::Issues);
}

#[test]
fn a_run_that_ended_still_shows_how_when_a_field_goes_wrong_before_the_next_press() {
    let mut s = publishing("1", publish_progress(1, 1));
    s.apply(publish_ended(1, 1, PublishEnd::Completed));

    s.publish.composer.topic.replace_text("");

    assert_eq!(said(&s).1, "Published 1 message to home/office");
}

#[test]
fn a_run_keeps_its_own_topic_and_broker_while_the_fields_change() {
    let mut s = ready("3");
    start_publish(&mut s);
    compose(&mut s, "other/topic", "0");
    s.form.host.replace_text("other.example");
    let connecting = said(&s);

    s.publish
        .finished(1, publish_summary(3, 3, PublishEnd::Completed));

    assert_eq!(connecting.2.as_deref(), Some("localhost:1883"));
    assert_eq!(said(&s).1, "Published 3 messages to home/office");
}

#[test]
fn a_long_topic_is_cut_in_the_middle() {
    let mut s = ready("1");
    let topic = format!("start/{}/end", "x".repeat(300));
    s.publish.composer.topic.replace_text(&topic);

    let (_, _, detail) = said(&s);

    let detail = detail.expect("the ready line has a detail");
    let shown = detail
        .strip_prefix("1 message to ")
        .and_then(|rest| rest.strip_suffix(" · QoS 1"))
        .unwrap_or_else(|| panic!("{detail}"));
    assert_eq!(shown.chars().count(), STATUS_TOPIC_CUT);
    assert!(shown.starts_with("start/") && shown.ends_with("/end"));
}
