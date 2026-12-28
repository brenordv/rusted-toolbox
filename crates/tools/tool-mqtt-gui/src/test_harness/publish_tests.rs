//! The Publish section: the composer, its keys, the action row, and the broker it publishes to.

use super::builders::{
    HOME_HOST, compose, home_open, publish_at, publish_ended, publish_progress, state,
    with_profiles,
};
use super::scenes::{answer_listing, composed, long_error, pick_pacing};
use super::services::ServiceCall;
use super::worst_cases::long_text;
use super::{Harness, shared};
use crate::publish::status::PASSWORD_GONE;
use crate::state::{AppState, Section, SheetPurpose};
use crate::views::publish::sidebar::{COUNT_KEY, INTERVAL_KEY, QOS_KEY, RETAIN_KEY, TARGET_KEY};
use crate::views::publish::{
    BODY_ISSUE_KEY, BODY_KEY, CANCEL_KEY, DETAIL_KEY, DETAILS_KEY, PHASE_KEY, PUBLISH_KEY,
    SIZE_KEY, TEMPLATE_KEYS, TOPIC_KEY,
};
use crate::views::{
    CONNECT_KEY, CONNECT_TOOLBAR_KEY, DISCONNECT_KEY, DONE_KEY, HOST_KEY, PASSWORD_KEY,
    SAVE_PROFILE_KEY, TOPICS_KEY,
};
use common_gui_capture::compose::BODY_CAP;
use common_gui_rune::notices::ToastKind;
use common_gui_rune::tokens::{WORKSPACE_MIN, WORKSPACE_SIZE};
use mqtt_core::connection::Qos;
use mqtt_core::publisher::{PublishEnd, PublishProgress};
use rstest::rstest;
use rune::Key;
use std::sync::Arc;
use std::sync::atomic::Ordering;

const SESSION_CAPTION: &str =
    "Publishing goes to the broker you're reading. Disconnect to change it.";
const PUBLISH_CAPTION: &str = "Wait for the publish to finish to change the broker.";
const RETAIN_CAPTION: &str =
    "A retained message replaces the topic's last one; an empty retained message clears it.";
const INTERVAL_CAPTION: &str = "One message per interval, start to start";
/// What the form says while the password it had is gone.
pub(super) const PASSWORD_ISSUE: &str = "Type the password again, or press No password";
const OVER_THE_LIMIT: &str =
    "Bodies over 1 MB don't fit this editor; use mqtt publish --message-file";
const TOPICS_REFUSE: &str =
    "The topic filters need fixing before a save. They are in the sheet that Connect opens.";

/// The Publish section over `s`.
pub(super) fn publish_section(s: AppState, size: (f32, f32)) -> Harness {
    let mut h = Harness::new(s, size);
    h.section_chord(Section::Publish);
    h
}

/// The words of the phase, as a screen reader hears them.
pub(super) fn phase(h: &Harness) -> String {
    h.label_of(PHASE_KEY).unwrap_or_default()
}

/// The text beside the phase.
pub(super) fn detail(h: &Harness) -> Vec<String> {
    texts_in(h, DETAIL_KEY)
}

/// The texts inside the element `key`, without those on their way out.
pub(super) fn texts_in(h: &Harness, key: &str) -> Vec<String> {
    let Some(block) =
        h.rt.elements()
            .into_iter()
            .find(|element| element.key.as_deref() == Some(key) && !element.exiting)
    else {
        return Vec::new();
    };
    let inside = format!("{}/", block.path);
    h.rt.elements()
        .into_iter()
        .filter(|element| element.path.starts_with(&inside) && !element.exiting)
        .filter_map(|element| element.text)
        .collect()
}

pub(super) fn stalled(sent: u64, confirmed: u64) -> PublishProgress {
    PublishProgress {
        stalled: true,
        ..publish_progress(sent, confirmed)
    }
}

#[test]
fn a_message_is_composed_and_published_three_times_from_the_body() {
    let mut h = publish_section(state(), WORKSPACE_SIZE);
    h.type_into(TOPIC_KEY, "home/office");
    h.type_into(COUNT_KEY, "3");
    h.type_into(BODY_KEY, "21.4");
    let ready = (phase(&h), detail(&h));

    h.mod_enter();
    let request = h.publish_asked();
    let connecting = (phase(&h), detail(&h));
    h.deliver(publish_at(request.run, publish_progress(1, 0)));
    let publishing = (phase(&h), detail(&h));
    h.deliver(publish_ended(request.run, 3, PublishEnd::Completed));

    let plan = format!("{:?}", request.plan);
    assert!(plan.contains("count: 3"), "{plan}");
    assert_eq!(
        ready,
        (
            "Ready to publish".to_owned(),
            vec!["3 messages to home/office · QoS 1".to_owned()]
        )
    );
    assert_eq!(
        connecting,
        ("Connecting".to_owned(), vec!["localhost:1883".to_owned()])
    );
    assert_eq!(
        publishing,
        (
            "Publishing".to_owned(),
            vec!["Published 1 of 3 · 0 confirmed · 0s".to_owned()]
        )
    );
    assert_eq!(phase(&h), "Published 3 messages to home/office");
    assert_eq!(detail(&h), Vec::<String>::new());
    assert!(!shared::is_disabled(&h.rt, PUBLISH_KEY) && !h.has_key(CANCEL_KEY));
}

#[test]
fn a_press_on_publish_runs_and_cancel_asks_the_run_to_stop() {
    let mut h = composed(WORKSPACE_SIZE);
    let idle_cancel = h.has_key(CANCEL_KEY);
    h.press(PUBLISH_KEY);
    let request = h.publish_asked();
    let running = shared::is_disabled(&h.rt, PUBLISH_KEY);

    h.press(CANCEL_KEY);
    let canceling = (
        phase(&h),
        h.label_of(CANCEL_KEY),
        shared::is_disabled(&h.rt, CANCEL_KEY),
    );
    h.deliver(publish_ended(request.run, 0, PublishEnd::Cancelled));

    assert!(!idle_cancel && running);
    assert!(request.cancel.load(Ordering::Acquire));
    assert_eq!(
        canceling,
        ("Canceling".to_owned(), Some("Canceling".to_owned()), true)
    );
    assert_eq!(phase(&h), "Canceled after 0 of 1");
}

#[test]
fn publish_and_its_cancel_keep_the_focus_until_the_run_ends() {
    let mut h = composed(WORKSPACE_SIZE);
    h.press(PUBLISH_KEY);
    let request = h.publish_asked();
    let running = (shared::is_disabled(&h.rt, PUBLISH_KEY), h.focused());

    h.press(CANCEL_KEY);
    let canceling = (shared::is_disabled(&h.rt, CANCEL_KEY), h.focused());
    h.deliver(publish_ended(request.run, 0, PublishEnd::Cancelled));
    let ended = (shared::is_disabled(&h.rt, PUBLISH_KEY), h.focused());

    let publish = Some(PUBLISH_KEY.to_owned());
    assert_eq!(
        [running, canceling, ended],
        [
            (true, publish.clone()),
            (true, Some(CANCEL_KEY.to_owned())),
            (false, publish)
        ]
    );
}

#[test]
fn a_finished_publish_leaves_the_focus_on_publish() {
    let mut h = composed(WORKSPACE_SIZE);
    h.press(PUBLISH_KEY);
    let run = h.publish_asked().run;

    h.deliver(publish_ended(run, 1, PublishEnd::Completed));

    assert!(!shared::is_disabled(&h.rt, PUBLISH_KEY));
    assert_eq!(h.focused().as_deref(), Some(PUBLISH_KEY));
}

#[test]
fn the_switches_reach_the_plan_and_say_what_they_do() {
    let mut h = composed(WORKSPACE_SIZE);
    let before = [RETAIN_CAPTION, INTERVAL_CAPTION].map(|text| h.has_text(text));
    h.press_named(QOS_KEY, "2");
    h.press(RETAIN_KEY);
    pick_pacing(&mut h, "Paced");

    h.press(PUBLISH_KEY);

    let plan = format!("{:?}", h.publish_asked().plan);
    assert!(plan.contains("qos: ExactlyOnce, retain: true"), "{plan}");
    assert_eq!(before, [false; 2]);
    assert!(h.has_text(RETAIN_CAPTION) && h.has_text(INTERVAL_CAPTION));
}

#[test]
fn a_failure_is_cut_in_place_and_whole_in_its_details() {
    let mut h = composed(WORKSPACE_MIN);
    h.press(PUBLISH_KEY);
    let run = h.publish_asked().run;
    let before = shared::rect(&h.rt, "publish-action-row");

    h.deliver(publish_ended(run, 0, PublishEnd::Failed(long_error())));
    let after = shared::rect(&h.rt, "publish-action-row");
    let said = phase(&h);
    let described = h.description_of(PHASE_KEY).unwrap();
    h.press(DETAILS_KEY);

    let details = h.state().notices().details().unwrap();
    assert!(said.starts_with("The publish failed: the broker sent an answer"));
    assert!(said.chars().count() < long_error().len());
    assert!(described.contains(long_error().trim_end()), "{described}");
    assert_eq!(details.title, "The publish failed");
    assert!(details.text.contains(long_error().trim_end()));
    assert_eq!(after, before, "the row keeps its height");
}

#[test]
fn a_short_failure_has_no_details() {
    let mut h = composed(WORKSPACE_SIZE);
    h.press(PUBLISH_KEY);
    let run = h.publish_asked().run;

    h.deliver(publish_ended(
        run,
        0,
        PublishEnd::Failed("refused".to_owned()),
    ));

    assert_eq!(phase(&h), "The publish failed: refused");
    assert!(!h.has_key(DETAILS_KEY));
}

#[test]
fn a_run_that_ends_while_another_section_shows_is_toasted_there() {
    let mut h = composed(WORKSPACE_SIZE);
    h.press(PUBLISH_KEY);
    let run = h.publish_asked().run;
    h.section_chord(Section::Export);

    h.deliver(publish_ended(run, 1, PublishEnd::Completed));

    let toasts = h.state().notices().toasts();
    let [toast] = toasts.entries() else {
        panic!("expected one toast");
    };
    assert_eq!(toast.options.kind, ToastKind::Info);
    assert!(h.has_text("Published 1 message to home/office"));
}

// Issues.

#[test]
fn a_press_with_issues_shows_them_beside_their_fields_and_focuses_the_first() {
    let mut h = publish_section(state(), WORKSPACE_MIN);
    h.type_into(TOPIC_KEY, "a/+");
    h.type_into(COUNT_KEY, "0");
    let early = h.has_text("The topic must not contain the wildcards + or #");

    h.press(PUBLISH_KEY);

    assert!(!early, "an untouched section shows no issue");
    assert!(h.take_calls().is_empty());
    assert_eq!(phase(&h), "Some fields need fixing");
    assert_eq!(detail(&h), ["Fix 3 fields to publish"]);
    assert!(h.has_text("The topic must not contain the wildcards + or #"));
    assert!(h.has_key(BODY_ISSUE_KEY));
    assert!(h.has_text("An empty message only clears a retained message; turn on Retain"));
    assert!(shared::focus_is_inside(&h.rt, TOPIC_KEY));
}

fn bad_host(s: &mut AppState) {
    s.form.host.replace_text("");
}

fn bad_topic(s: &mut AppState) {
    s.publish.composer.topic.replace_text("");
}

pub(super) fn bad_count(s: &mut AppState) {
    s.publish.composer.common.count.replace_text("1000001");
}

pub(super) fn bad_interval(s: &mut AppState) {
    let common = &mut s.publish.composer.common;
    common.pacing = common_gui_capture::compose::PacingChoice::Paced;
    common.interval.replace_text("0");
}

fn bad_body(s: &mut AppState) {
    s.publish.composer.common.body.replace_text("");
}

#[rstest]
#[case::broker(bad_host, TARGET_KEY)]
#[case::topic(bad_topic, TOPIC_KEY)]
#[case::count(bad_count, COUNT_KEY)]
#[case::interval(bad_interval, INTERVAL_KEY)]
#[case::body(bad_body, BODY_KEY)]
fn the_focus_goes_to_the_part_with_the_issue_and_both_show(
    #[case] spoil: fn(&mut AppState),
    #[case] key: &str,
) {
    let mut s = state();
    compose(&mut s, "home/office", "21.4");
    s.publish.composer.retain = key != BODY_KEY;
    spoil(&mut s);
    let mut h = publish_section(s, WORKSPACE_MIN);

    h.press(PUBLISH_KEY);

    assert!(
        shared::focus_is_inside(&h.rt, key),
        "focus is on {:?}",
        h.focused()
    );
    assert_eq!(detail(&h), ["Fix 1 field to publish"]);
    let hidden: Vec<_> =
        h.rt.elements()
            .into_iter()
            .filter(|element| {
                element.focused
                    || element
                        .key
                        .as_deref()
                        .is_some_and(|key| key.ends_with("-issue"))
            })
            .filter(|element| element.visible[3] + 0.5 < element.rect[3])
            .map(|element| (element.path, element.rect, element.visible))
            .collect();
    assert!(hidden.is_empty(), "{hidden:?}");
}

#[test]
fn an_empty_retained_message_says_what_it_clears() {
    let mut s = state();
    compose(&mut s, "home/office", "");
    s.publish.composer.retain = true;
    let mut h = publish_section(s, WORKSPACE_SIZE);
    let ready = detail(&h);

    h.press(PUBLISH_KEY);

    assert_eq!(ready, ["Clear the retained message on home/office"]);
    assert_eq!(h.publish_asked().run, 1);
}

// Keys.

#[test]
fn return_types_a_newline_in_the_body_and_does_nothing_in_the_other_fields() {
    let mut h = composed(WORKSPACE_SIZE);
    for key in [TOPIC_KEY, COUNT_KEY] {
        h.press(key);
        h.key(Key::Enter);
    }
    let started = h.take_calls().len();

    h.press(BODY_KEY);
    h.key(Key::End);
    h.key(Key::Enter);
    h.rt.paste("22");
    shared::settle(&mut h.rt);

    assert_eq!(started, 0);
    assert_eq!(h.state().publish.composer.common.body.text, "21.4\n22");
    assert_eq!(h.state().publish.composer.topic.text, "home/office");
    assert!(h.take_calls().is_empty());
}

#[rstest]
#[case::topic(TOPIC_KEY)]
#[case::count(COUNT_KEY)]
#[case::interval(INTERVAL_KEY)]
#[case::body(BODY_KEY)]
fn mod_enter_publishes_from_each_text_field(#[case] key: &str) {
    let mut h = composed(WORKSPACE_SIZE);
    pick_pacing(&mut h, "Paced");
    h.press(key);

    h.mod_enter();

    assert_eq!(h.publish_asked().run, 1);
}

#[test]
fn mod_enter_publishes_once_and_only_in_this_section() {
    let mut h = composed(WORKSPACE_SIZE);
    h.section_chord(Section::Read);
    h.mod_enter();
    let elsewhere = h.take_calls().len();
    h.section_chord(Section::Publish);

    h.mod_enter();
    h.mod_enter();

    assert_eq!(elsewhere, 0);
    assert_eq!(h.publish_asked().run, 1);
}

#[test]
fn mod_enter_publishes_nothing_while_the_error_details_are_open() {
    let mut h = composed(WORKSPACE_SIZE);
    h.press(PUBLISH_KEY);
    let run = h.publish_asked().run;
    h.deliver(publish_ended(run, 0, PublishEnd::Failed(long_error())));
    h.press(DETAILS_KEY);

    h.mod_enter();

    assert!(h.state().notices().details().is_some());
    assert!(h.take_calls().is_empty());
}

#[test]
fn escape_closes_the_placeholder_list() {
    let mut h = composed(WORKSPACE_SIZE);
    h.press(TEMPLATE_KEYS.switch);
    h.press(TEMPLATE_KEYS.placeholders);
    let open = h.state().publish.composer.common.placeholders_open;

    h.key(Key::Escape);

    assert!(open && !h.state().publish.composer.common.placeholders_open);
}

// The template and the size.

#[test]
fn a_template_shows_a_sample_that_follows_the_body_and_regenerates() {
    let mut h = composed(WORKSPACE_SIZE);
    let before = h.has_key(TEMPLATE_KEYS.area);
    h.press(TEMPLATE_KEYS.switch);
    h.type_into(BODY_KEY, "n{{random.guid}}");
    let sample = |h: &Harness| {
        h.rt.elements()
            .into_iter()
            .filter_map(|element| element.text)
            .find(|text| text.starts_with('n') && text.len() == 37)
    };
    let first = sample(&h);

    h.press(TEMPLATE_KEYS.regenerate);
    let second = sample(&h);
    h.press(PUBLISH_KEY);

    assert!(!before && first.is_some() && second.is_some());
    assert_ne!(first, second);
    let plan = format!("{:?}", h.publish_asked().plan);
    assert!(plan.contains("body: \"template\""), "{plan}");
}

#[test]
fn return_in_a_template_updates_the_sample() {
    let mut h = composed(WORKSPACE_SIZE);
    h.press(TEMPLATE_KEYS.switch);
    h.type_into(BODY_KEY, "a");
    let before = texts_in(&h, TEMPLATE_KEYS.area);

    h.key(Key::Enter);

    let after = texts_in(&h, TEMPLATE_KEYS.area);
    assert!(before.iter().any(|text| text == "a"), "{before:?}");
    assert!(after.iter().any(|text| text == "a\n"), "{after:?}");
}

#[test]
fn the_caption_row_counts_the_bodys_bytes() {
    let mut h = composed(WORKSPACE_SIZE);
    let size = |h: &Harness| shared::element(&h.rt, SIZE_KEY).text.unwrap();
    let before = size(&h);

    h.type_into(BODY_KEY, "21.4 °C");

    assert_eq!((before.as_str(), size(&h).as_str()), ("4 bytes", "8 bytes"));
}

#[test]
fn a_body_over_the_limit_colors_its_size_and_a_press_says_what_takes_it() {
    let mut s = state();
    compose(&mut s, "home/office", &long_text(BODY_CAP / 16));
    let mut h = publish_section(s, WORKSPACE_SIZE);
    let color = |h: &Harness| shared::element(&h.rt, SIZE_KEY).text_color.unwrap();
    let at_the_limit = color(&h);

    h.rt.state.publish.composer.common.body.text.push('x');
    h.rt.invalidate();
    shared::settle(&mut h.rt);
    h.press(PUBLISH_KEY);

    let colors = &h.state().theme.kit(true).c;
    assert_eq!(at_the_limit, colors.text_muted);
    assert_eq!(color(&h), colors.danger.fg);
    assert!(h.has_text(OVER_THE_LIMIT));
    assert!(h.take_calls().is_empty());
}

// Where it goes.

#[rstest]
#[case::to_connect(
    Section::Read,
    CONNECT_TOOLBAR_KEY,
    "Connect to an MQTT broker",
    "Connect"
)]
#[case::to_publish(Section::Publish, TARGET_KEY, "Choose where to publish", "Done")]
fn the_sheet_says_what_it_is_open_for_and_what_its_button_does(
    #[case] section: Section,
    #[case] opener: &str,
    #[case] title: &str,
    #[case] action: &str,
) {
    let mut h = Harness::new(state(), WORKSPACE_SIZE);
    h.section_chord(section);

    h.press(opener);

    let button = [CONNECT_KEY, DONE_KEY].map(|key| h.has_key(key).then(|| h.label_of(key)));
    assert_eq!(h.label_of("connect-dialog").as_deref(), Some(title));
    assert!(shared::text_visible(&h.rt, title));
    assert_eq!(
        button.into_iter().flatten().collect::<Vec<_>>(),
        [Some(action.to_owned())]
    );
}

#[test]
fn the_broker_sheet_opens_for_publishing_and_done_goes_back_to_its_button() {
    let mut h = publish_section(with_profiles(state()), WORKSPACE_SIZE);
    let shown = h.has_text("localhost:1883");
    let label = h.label_of(TARGET_KEY);
    h.press(TARGET_KEY);
    answer_listing(&mut h, Ok(super::builders::listing()));
    let open = h.state().sheet;
    let parts = [CONNECT_KEY, TOPICS_KEY, HOST_KEY, DONE_KEY].map(|key| h.has_key(key));
    h.type_into(HOST_KEY, "other.example");
    let started = h.take_calls().len();

    h.press(DONE_KEY);

    assert!(shown);
    assert_eq!(label.as_deref(), Some("Edit…"));
    assert_eq!(open, Some(SheetPurpose::PublishTarget));
    assert_eq!(parts, [false, false, true, true]);
    assert_eq!((started, h.state().sheet), (0, None));
    assert_eq!(h.focused().as_deref(), Some(TARGET_KEY));
    assert!(h.has_text("other.example:1883"));
}

#[test]
fn a_host_the_stored_password_does_not_belong_to_shows_with_the_issue_until_it_is_typed_again() {
    let mut h = publish_section(home_open(), WORKSPACE_SIZE);
    let shown = h.has_text("broker.example:1883");
    h.press(TARGET_KEY);
    h.type_into(HOST_KEY, "other.example");
    h.press(DONE_KEY);
    let kept = h.has_text("other.example:1883") && !h.has_text("No broker yet");
    let asked = h.has_text(PASSWORD_ISSUE);
    h.press(TARGET_KEY);
    h.type_into(PASSWORD_KEY, "marker-7");

    h.press(DONE_KEY);

    assert!(shown && kept && asked);
    assert!(h.has_text("other.example:1883"));
    assert!(!h.has_text(PASSWORD_ISSUE));
}

#[test]
fn return_and_escape_close_the_publish_sheet_and_connect_to_nothing() {
    for key in [Key::Enter, Key::Escape] {
        let mut h = Harness::new(home_open(), WORKSPACE_SIZE);
        h.section_chord(Section::Publish);
        h.press(TARGET_KEY);
        h.take_calls();
        h.press(HOST_KEY);

        h.key(key);

        assert_eq!(h.state().sheet, None);
        assert!(h.take_calls().is_empty());
        assert_eq!(h.focused().as_deref(), Some(TARGET_KEY));
    }
}

#[test]
fn a_save_that_topic_filters_out_of_view_refuse_says_where_they_are() {
    let mut s = home_open();
    s.form.topics.replace_text("home/#/kitchen");
    let mut h = publish_section(s, WORKSPACE_SIZE);
    h.press(TARGET_KEY);
    let early = h.has_text(TOPICS_REFUSE);

    h.press(SAVE_PROFILE_KEY);

    assert!(!early);
    assert!(shared::text_visible(&h.rt, TOPICS_REFUSE));
    assert!(!h.state().save_status.is_saving());
}

#[test]
fn a_form_with_no_broker_offers_to_set_one_up() {
    let mut s = state();
    s.form.host.replace_text("");

    let h = publish_section(s, WORKSPACE_SIZE);

    assert!(h.has_text("No broker yet"));
    assert_eq!(h.label_of(TARGET_KEY).as_deref(), Some("Set up…"));
}

#[test]
fn a_session_keeps_its_broker_and_says_why_it_cannot_change() {
    let mut h = Harness::new(home_open(), WORKSPACE_SIZE);
    h.start_session();
    h.rt.state.form.host.replace_text("typed.example");
    h.section_chord(Section::Publish);
    compose(&mut h.rt.state, "home/office", "21.4");
    let caption = h.has_text(SESSION_CAPTION);
    let locked = shared::is_disabled(&h.rt, TARGET_KEY);
    let described = h.description_of(TARGET_KEY);
    let named = h.has_text("broker.example:1883");

    h.mod_enter();

    let request = h.publish_asked();
    let session = h.state().connection.target().unwrap();
    assert!(caption && locked && named);
    assert_eq!(request.target.config.target.host, HOME_HOST);
    assert!(Arc::ptr_eq(&request.target.config, session));
    assert!(h.has_text(PUBLISH_CAPTION));
    assert!(!h.has_text(SESSION_CAPTION));
    assert_eq!(described.as_deref(), Some(SESSION_CAPTION));
    assert_eq!(
        h.description_of(TARGET_KEY).as_deref(),
        Some(PUBLISH_CAPTION)
    );
}

/// The Publish section of a session that signed in with a typed password.
fn typed_password_session(size: (f32, f32)) -> Harness {
    let mut s = home_open();
    s.form.password_edit_mut().replace_text("marker-7");
    compose(&mut s, "home/office", "21.4");
    let mut h = Harness::new(s, size);
    h.start_session();
    h.section_chord(Section::Publish);
    h
}

#[rstest]
#[case::smallest(WORKSPACE_MIN)]
#[case::default_size(WORKSPACE_SIZE)]
fn a_typed_password_that_is_gone_disables_publish_and_shows_why(#[case] size: (f32, f32)) {
    let mut h = typed_password_session(size);
    let disabled = shared::is_disabled(&h.rt, PUBLISH_KEY);
    let said = (phase(&h), detail(&h));

    h.press(PUBLISH_KEY);
    h.mod_enter();

    assert!(disabled && h.take_calls().is_empty());
    assert_eq!(
        h.description_of(PUBLISH_KEY).as_deref(),
        Some(PASSWORD_GONE)
    );
    assert_eq!(
        said,
        (
            "Can't publish now".to_owned(),
            vec![PASSWORD_GONE.to_owned()]
        )
    );
    let reason =
        h.rt.elements()
            .into_iter()
            .find(|element| element.text.as_deref() == Some(PASSWORD_GONE))
            .unwrap();
    let button = shared::rect(&h.rt, PUBLISH_KEY);
    assert!(reason.visible[3] + 0.5 >= reason.rect[3], "{reason:?}");
    assert!(reason.rect[0] + reason.rect[2] <= button[0] + 0.5);
    assert!(reason.rect[1] + reason.rect[3] <= size.1 + 0.5);
}

#[test]
fn qos_0_counts_no_confirmations() {
    let mut h = composed(WORKSPACE_SIZE);
    h.press_named(QOS_KEY, "0");
    h.mod_enter();
    let run = h.publish_asked().run;

    h.deliver(publish_at(run, publish_progress(1, 0)));

    assert_eq!(h.state().publish.composer.qos, Qos::AtMostOnce);
    assert_eq!(detail(&h), ["Published 1 of 1 · 0s"]);
}

#[test]
fn a_session_that_starts_and_ends_changes_the_broker_of_the_section() {
    let mut h = composed(WORKSPACE_SIZE);
    let before = shared::is_disabled(&h.rt, TARGET_KEY);

    let (id, _commands) = h.start_session();
    let during = shared::is_disabled(&h.rt, TARGET_KEY);
    h.press(DISCONNECT_KEY);
    h.deliver(super::builders::stopped(id));

    assert_eq!([before, during], [false, true]);
    assert!(!shared::is_disabled(&h.rt, TARGET_KEY));
    assert!(!h.has_text(SESSION_CAPTION));
    assert!(
        h.take_calls()
            .iter()
            .any(|call| matches!(call, ServiceCall::StopSession(_)))
    );
}
