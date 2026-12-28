//! The switch between the sections: the toolbar's control, its chords, what each section keeps
//! while another one shows, and where the focus goes.

use super::builders::{
    answered, archived, at, broker_up, compose, message, publish, publish_at, publish_ended,
    publish_progress, received, state,
};
use super::scenes::{
    composed, failed, first_sheet, pick_pacing, reading, searched, session, toasts,
};
use super::{Harness, shared};
use crate::publish::PublishInput;
use crate::state::{Input, Section};
use crate::views::publish::sidebar::{COUNT_KEY, INTERVAL_KEY, QOS_KEY, RETAIN_KEY};
use crate::views::publish::{BODY_KEY, PUBLISH_KEY, TOPIC_KEY};
use crate::views::{
    CONNECT_TOOLBAR_KEY, EXPORT_FIRST_KEY, HOST_KEY, PILL_KEY, READ_FIRST_KEY, SECTIONS_KEY,
    TOPIC_FILTER_KEY,
};
use common_gui_capture::compose::PacingChoice;
use common_gui_capture::rules::{TextMode, TimeMode};
use common_gui_capture::views::search::SEARCH_KEY;
use common_gui_rune::tokens::{WORKSPACE_MIN, WORKSPACE_SIZE};
use mqtt_core::models::{MqttMessage, ReceivedMessage};
use mqtt_core::publisher::PublishEnd;
use mqtt_core::session::SessionEvent;
use rstest::rstest;
use rune::{Key, KeyEvent};

const PUBLISH_RUNNING: &str = "A publish is running";

fn focus_in(h: &Harness, key: &str) -> bool {
    h.has_key(key) && shared::focus_is_inside(&h.rt, key)
}

#[rstest]
#[case::read(Section::Read, "read", &["read-rules"])]
#[case::export(Section::Export, "export", &["export-empty", TOPIC_FILTER_KEY])]
#[case::publish(Section::Publish, "publish", &[BODY_KEY, TOPIC_KEY])]
fn a_press_on_the_switch_shows_the_section_with_its_own_sidebar(
    #[case] section: Section,
    #[case] content: &str,
    #[case] parts: &[&str],
    #[values(WORKSPACE_MIN, WORKSPACE_SIZE)] size: (f32, f32),
) {
    let elsewhere = match section {
        Section::Read => Section::Export,
        Section::Export | Section::Publish => Section::Read,
    };
    let mut h = Harness::new(state(), size);
    h.section_chord(elsewhere);
    let before = h.has_key(content);

    h.press_named(SECTIONS_KEY, Section::LABELS[section.index()]);

    assert!(!before && h.has_key(content));
    for key in parts {
        assert!(h.has_key(key), "{key} does not show");
    }
}

#[test]
fn the_switch_says_which_section_shows() {
    let mut h = Harness::new(state(), WORKSPACE_SIZE);

    let picked = Section::ALL.map(|section| {
        h.section_chord(section);
        let tree = h.a11y();
        shared::a11y_nodes(&tree)
            .into_iter()
            .filter(|node| node["role"] == "radio-button")
            .filter(|node| {
                Section::LABELS
                    .iter()
                    .any(|label| node["name"].as_str() == Some(label))
            })
            .filter(|node| {
                super::lists(node, "states", "checked") || super::lists(node, "states", "selected")
            })
            .filter_map(|node| node["name"].as_str().map(str::to_owned))
            .collect::<Vec<_>>()
    });

    assert_eq!(picked, [["Read"], ["Export"], ["Publish"]]);
}

#[test]
fn the_switch_and_the_connection_stay_apart_at_the_smallest_window() {
    let (h, _, _) = session(WORKSPACE_MIN);

    let [x, _, width, _] = shared::rect(&h.rt, SECTIONS_KEY);
    let pill = shared::rect(&h.rt, PILL_KEY);

    assert!(x + width <= pill[0], "{x} {width} {pill:?}");
}

#[test]
fn the_fields_the_results_and_the_body_are_as_they_were_after_a_look_elsewhere() {
    let mut h = searched(WORKSPACE_SIZE);
    h.type_into(TOPIC_FILTER_KEY, "home/#");
    wheel(&mut h, "archive-list", -900.0);
    let rows = |h: &Harness| {
        h.rt.elements()
            .into_iter()
            .filter(|element| element.visible[3] > 0.0)
            .filter_map(|element| element.key.map(|key| (key, element.rect)))
            .filter(|(key, _)| key.starts_with('s') && key[1..].parse::<i64>().is_ok())
            .collect::<Vec<_>>()
    };
    let scrolled = rows(&h);
    h.section_chord(Section::Publish);
    h.type_into(BODY_KEY, "21.4");

    for section in [
        Section::Read,
        Section::Export,
        Section::Publish,
        Section::Export,
    ] {
        h.section_chord(section);
    }

    assert!(!scrolled.iter().any(|(key, _)| key == "s1"), "{scrolled:?}");
    assert_eq!(rows(&h), scrolled);
    assert_eq!(h.state().topic_search.text, "home/#");
    assert_eq!(h.state().publish.composer.common.body.text, "21.4");
}

/// Turns the wheel by `dy` over the element keyed `key`.
fn wheel(h: &mut Harness, key: &str, dy: f32) {
    let [x, y, width, height] = shared::rect(&h.rt, key);
    h.rt.wheel(x + width / 2.0, y + height / 2.0, dy);
    shared::settle(&mut h.rt);
}

/// How far down the viewport keyed `viewport` shows `content`, which it holds.
fn offset(h: &Harness, viewport: &str, content: &str) -> f32 {
    shared::rect(&h.rt, viewport)[1] - shared::rect(&h.rt, content)[1]
}

#[rstest]
#[case::export(Section::Export, "archive-search-scroll", "archive-search")]
#[case::publish(Section::Publish, "publish-sidebar-scroll", "publish-form")]
fn a_sidebar_that_scrolls_is_where_it_was_after_a_look_elsewhere(
    #[case] section: Section,
    #[case] viewport: &str,
    #[case] form: &str,
) {
    let mut s = state();
    s.archive.form.time_mode = TimeMode::Between;
    s.archive.form.text_mode = TextMode::Contains;
    s.publish.composer.retain = true;
    s.publish.composer.common.pacing = PacingChoice::Paced;
    let mut h = Harness::new(s, WORKSPACE_MIN);
    h.section_chord(section);
    wheel(&mut h, viewport, -30.0);
    let before = offset(&h, viewport, form);

    h.section_chord(Section::Read);
    h.section_chord(section);

    assert!(before > 0.0, "the form fits and does not scroll");
    assert_eq!(offset(&h, viewport, form), before);
}

const READ_INSPECTOR: &str = "read-inspector-scroll";
const EXPORT_INSPECTOR: &str = "export-inspector-scroll";

#[test]
fn each_section_keeps_the_place_its_inspector_was_scrolled_to() {
    let tall = "line\n".repeat(200);
    let sent = publish("home/hall", tall.as_bytes());
    let (mut h, _) = reading(WORKSPACE_MIN, vec![received(sent, 1)]);
    h.press("s1");
    wheel(&mut h, READ_INSPECTOR, -60.0);
    let read = offset(&h, READ_INSPECTOR, "inspector");
    h.section_chord(Section::Export);
    search_again(&mut h);
    h.press("s1");
    let fresh = offset(&h, EXPORT_INSPECTOR, "inspector");
    wheel(&mut h, EXPORT_INSPECTOR, -90.0);
    let export = offset(&h, EXPORT_INSPECTOR, "inspector");

    h.section_chord(Section::Read);
    let read_again = offset(&h, READ_INSPECTOR, "inspector");
    h.section_chord(Section::Export);

    assert_eq!([read, fresh, export], [60.0, 0.0, 90.0]);
    assert_eq!(read_again, read);
    assert_eq!(offset(&h, EXPORT_INSPECTOR, "inspector"), export);
}

fn close_the_inspector(h: &mut Harness) {
    h.press("inspector-close");
}

fn search_again(h: &mut Harness) {
    h.press("archive-search-button");
    h.answer_archive(vec![tall_archived()], None);
}

fn change_the_folder_from_another_section(h: &mut Harness) {
    h.section_chord(Section::Read);
    h.deliver(Input::DataFolderPicked("elsewhere".into()));
    h.section_chord(Section::Export);
    search_again(h);
}

/// An archived message whose body is far taller than the window.
fn tall_archived() -> MqttMessage {
    let tall = "line\n".repeat(200);
    ReceivedMessage::from_publish(publish("home/hall", tall.as_bytes()), at()).with_sequence(1)
}

#[rstest]
#[case::closed(close_the_inspector)]
#[case::replaced_by_a_search(search_again)]
#[case::gone_while_out_of_view(change_the_folder_from_another_section)]
fn a_message_shown_after_the_last_one_went_starts_at_its_top(#[case] goes: fn(&mut Harness)) {
    let mut h = Harness::new(state(), WORKSPACE_MIN);
    h.section_chord(Section::Export);
    search_again(&mut h);
    h.press("s1");
    wheel(&mut h, EXPORT_INSPECTOR, -90.0);
    let scrolled = offset(&h, EXPORT_INSPECTOR, "inspector");

    goes(&mut h);
    let gone = !h.has_key(EXPORT_INSPECTOR);
    h.press("s1");
    let shown = offset(&h, EXPORT_INSPECTOR, "inspector");
    h.section_chord(Section::Read);
    h.section_chord(Section::Export);

    assert!(gone);
    assert_eq!([scrolled, shown], [90.0, 0.0]);
    assert_eq!(offset(&h, EXPORT_INSPECTOR, "inspector"), 0.0);
}

const READ_VIEWPORT: &str = "read-list";
const READ_ROWS: &str = "read-rows";

fn rows_of(sequences: std::ops::RangeInclusive<i64>) -> Vec<SessionEvent> {
    sequences.map(|n| message("home/hall", n)).collect()
}

#[test]
fn a_read_list_scrolled_away_from_its_end_stays_there_while_rows_land_out_of_view() {
    let (mut h, id) = reading(WORKSPACE_SIZE, rows_of(1..=200));
    wheel(&mut h, READ_VIEWPORT, 900.0);
    let before = offset(&h, READ_VIEWPORT, READ_ROWS);
    let ends = shared::bottom(&h.rt, READ_ROWS) > shared::bottom(&h.rt, READ_VIEWPORT) + 0.5;
    h.section_chord(Section::Export);
    h.rows_land(id, rows_of(201..=220));

    h.section_chord(Section::Read);

    assert!(ends && before > 0.0, "{before}");
    assert_eq!(offset(&h, READ_VIEWPORT, READ_ROWS), before);
}

#[test]
fn a_read_list_that_followed_its_end_follows_it_again_after_a_look_elsewhere() {
    let (mut h, id) = reading(WORKSPACE_SIZE, rows_of(1..=200));
    h.section_chord(Section::Export);
    h.rows_land(id, rows_of(201..=220));

    let gap = |h: &Harness| shared::bottom(&h.rt, READ_ROWS) - shared::bottom(&h.rt, READ_VIEWPORT);
    h.rt.key(KeyEvent {
        key: Key::Command('1'),
        mods: shared::command_mods(),
    });
    h.rt.frame(shared::FRAME);
    let first = gap(&h);
    h.rows_land(id, rows_of(221..=221));

    assert!(first.abs() < 0.5, "{first} from the end");
    assert!(gap(&h).abs() < 0.5, "{} from the end", gap(&h));
    assert!(h.has_key("s221"));
}

#[test]
fn new_results_that_land_out_of_view_start_at_their_top() {
    let mut h = searched(WORKSPACE_SIZE);
    wheel(&mut h, "archive-list", -900.0);
    h.press("archive-search-button");
    h.section_chord(Section::Read);
    let items = (1..=300)
        .map(|n| archived("home/hall/humidity", n))
        .collect();
    h.answer_archive(items, None);

    h.section_chord(Section::Export);

    assert!(shared::element(&h.rt, "s1").visible[3] > 0.0);
    assert_eq!(offset(&h, "archive-list", "archive-rows"), 0.0);
}

#[test]
fn results_of_another_data_folder_start_at_their_top() {
    let mut h = searched(WORKSPACE_SIZE);
    wheel(&mut h, "archive-list", -900.0);
    h.deliver(Input::DataFolderPicked("elsewhere".into()));
    h.section_chord(Section::Read);
    h.section_chord(Section::Export);
    h.press("archive-search-button");
    let items = (1..=300)
        .map(|n| archived("home/hall/humidity", n))
        .collect();

    h.answer_archive(items, None);

    assert_eq!(offset(&h, "archive-list", "archive-rows"), 0.0);
}

// Where the focus goes.

#[test]
fn a_chord_moves_the_focus_to_the_first_field_and_later_back_to_where_it_was() {
    let mut h = Harness::new(state(), WORKSPACE_SIZE);
    h.section_chord(Section::Export);
    let entered = focus_in(&h, EXPORT_FIRST_KEY);
    h.press(TOPIC_FILTER_KEY);

    h.section_chord(Section::Publish);
    let first = focus_in(&h, TOPIC_KEY);
    h.press(BODY_KEY);
    h.section_chord(Section::Export);
    let filter = focus_in(&h, TOPIC_FILTER_KEY);
    h.section_chord(Section::Publish);
    let body = focus_in(&h, BODY_KEY);
    h.section_chord(Section::Read);

    assert_eq!([entered, first, filter, body], [true; 4]);
    assert!(focus_in(&h, READ_FIRST_KEY));
}

#[test]
fn a_press_on_the_switch_lands_where_its_chord_does() {
    let mut h = Harness::new(state(), WORKSPACE_SIZE);
    let mut landed = Vec::new();

    for chord in [true, false] {
        h.section_chord(Section::Export);
        h.press(TOPIC_FILTER_KEY);
        h.section_chord(Section::Publish);
        if chord {
            h.section_chord(Section::Export);
        } else {
            h.press_named(SECTIONS_KEY, "Export");
        }
        landed.push(focus_in(&h, TOPIC_FILTER_KEY));
    }

    assert_eq!(landed, [true, true]);
}

#[test]
fn a_press_on_the_switch_moves_the_focus_to_the_first_field_of_a_fresh_section() {
    let mut h = Harness::new(state(), WORKSPACE_SIZE);

    h.press_named(SECTIONS_KEY, "Publish");
    let publish = focus_in(&h, TOPIC_KEY);
    h.press_named(SECTIONS_KEY, "Export");

    assert!(publish && focus_in(&h, EXPORT_FIRST_KEY));
}

#[rstest]
#[case::qos(QOS_KEY)]
#[case::retain(RETAIN_KEY)]
#[case::button(PUBLISH_KEY)]
fn a_control_that_is_no_text_field_gets_the_focus_back(#[case] key: &str) {
    let mut h = composed(WORKSPACE_SIZE);
    match key {
        QOS_KEY => h.press_named(QOS_KEY, "2"),
        _ => h.focus(key),
    }
    let before = focus_in(&h, key);

    h.section_chord(Section::Read);
    h.section_chord(Section::Publish);

    assert!(before && focus_in(&h, key), "{:?}", h.focused());
}

#[test]
fn a_button_of_the_export_inspector_gets_the_focus_back() {
    let mut h = searched(WORKSPACE_SIZE);
    h.press("s1");
    h.focus("copy-body");

    h.section_chord(Section::Publish);
    let shown = h.state().section;
    h.section_chord(Section::Export);

    assert_eq!(shown, Section::Publish);
    assert!(focus_in(&h, "copy-body"), "{:?}", h.focused());
}

#[test]
fn the_first_field_takes_the_focus_when_the_control_that_had_it_is_gone() {
    let mut h = composed(WORKSPACE_SIZE);
    pick_pacing(&mut h, "Paced");
    h.type_into(INTERVAL_KEY, "5");
    h.section_chord(Section::Read);
    h.rt.state.publish.composer.common.pacing = PacingChoice::Batched;

    h.section_chord(Section::Publish);

    assert!(focus_in(&h, TOPIC_KEY), "{:?}", h.focused());
}

#[test]
fn the_first_field_takes_the_focus_when_the_control_that_had_it_is_disabled() {
    let mut h = composed(WORKSPACE_SIZE);
    h.focus(PUBLISH_KEY);
    h.section_chord(Section::Read);
    h.deliver(Input::Publish(PublishInput::PublishPressed));

    h.section_chord(Section::Publish);

    assert!(focus_in(&h, TOPIC_KEY), "{:?}", h.focused());
}

#[test]
fn the_chord_of_the_section_in_view_moves_nothing() {
    let mut h = composed(WORKSPACE_SIZE);
    h.press(BODY_KEY);

    h.section_chord(Section::Publish);

    assert_eq!(h.state().section, Section::Publish);
    assert!(focus_in(&h, BODY_KEY), "{:?}", h.focused());
}

#[test]
fn a_chord_works_from_every_kind_of_place_the_focus_can_be() {
    let mut landed = Vec::new();

    for from in ["nothing", "toolbar", "field", "body", "trigger"] {
        let mut h = Harness::new(state(), WORKSPACE_SIZE);
        match from {
            "nothing" => {}
            "toolbar" => h.focus(CONNECT_TOOLBAR_KEY),
            "field" => {
                h.section_chord(Section::Publish);
                h.press(COUNT_KEY);
            }
            "body" => {
                h.section_chord(Section::Publish);
                h.press(BODY_KEY);
            }
            _ => h.focus(READ_FIRST_KEY),
        }
        h.section_chord(Section::Export);
        landed.push((from, h.state().section, focus_in(&h, EXPORT_FIRST_KEY)));
    }

    assert!(
        landed
            .iter()
            .all(|(_, section, focused)| *section == Section::Export && *focused),
        "{landed:?}"
    );
}

#[rstest]
#[case::toolbar_connect(None)]
#[case::toolbar_disconnect(Some(broker_up(false, 0)))]
fn chords_alone_move_the_focus_from_section_to_section(#[case] connected: Option<SessionEvent>) {
    let mut h = match connected {
        None => Harness::new(state(), WORKSPACE_SIZE),
        Some(event) => {
            let (mut h, id, _) = session(WORKSPACE_SIZE);
            h.session_events(id, vec![event]);
            h
        }
    };
    let mut landed = Vec::new();

    for (section, first) in [
        (Section::Publish, TOPIC_KEY),
        (Section::Export, EXPORT_FIRST_KEY),
        (Section::Publish, TOPIC_KEY),
        (Section::Read, READ_FIRST_KEY),
        (Section::Export, EXPORT_FIRST_KEY),
    ] {
        h.section_chord(section);
        landed.push((section, focus_in(&h, first), h.focused()));
    }

    assert!(landed.iter().all(|(_, first, _)| *first), "{landed:?}");
}

#[test]
fn a_chord_from_the_quick_search_of_read_shows_export_and_comes_back_to_it() {
    let (mut h, id, _) = session(WORKSPACE_SIZE);
    h.session_events(id, vec![broker_up(false, 0), answered(1, 0)]);
    h.rows_land(id, vec![message("home/hall", 1)]);
    h.mod_f();
    let searching = focus_in(&h, SEARCH_KEY);

    h.section_chord(Section::Export);
    let shown = h.state().section;
    h.section_chord(Section::Read);

    assert!(searching, "{:?}", h.focused());
    assert_eq!(shown, Section::Export);
    assert!(focus_in(&h, SEARCH_KEY), "{:?}", h.focused());
}

fn set_sidebar_open(h: &mut Harness, open: bool) {
    shared::deliver(&mut h.rt, move |s, _| {
        s.sidebar.set_open(open);
        true
    });
}

/// The accessible name of what has the focus.
fn focused_name(h: &Harness) -> Option<String> {
    h.rt.elements()
        .into_iter()
        .find(|element| element.focused)
        .and_then(|element| element.label)
}

#[rstest]
#[case::publish(Section::Publish, BODY_KEY)]
#[case::read_with_its_list(Section::Read, SEARCH_KEY)]
fn with_the_sidebar_closed_a_chord_moves_the_focus_to_the_first_field_of_the_content(
    #[case] section: Section,
    #[case] field: &str,
) {
    let (mut h, _) = reading(WORKSPACE_SIZE, vec![message("home/hall", 1)]);
    set_sidebar_open(&mut h, false);
    h.section_chord(Section::Export);

    h.section_chord(section);

    assert!(focus_in(&h, field), "{:?}", h.focused());
}

#[rstest]
#[case::read_without_a_session(Section::Read)]
#[case::export_before_a_search(Section::Export)]
fn with_the_sidebar_closed_and_no_field_in_the_content_the_focus_goes_to_the_switch(
    #[case] section: Section,
) {
    let mut h = Harness::new(state(), WORKSPACE_SIZE);
    set_sidebar_open(&mut h, false);
    h.section_chord(Section::Publish);

    h.section_chord(section);

    assert!(focus_in(&h, SECTIONS_KEY), "{:?}", h.focused());
    assert_eq!(
        focused_name(&h).as_deref(),
        Some(Section::LABELS[section.index()])
    );
}

#[test]
fn a_field_of_the_sidebar_that_had_the_focus_does_not_take_it_back_once_the_sidebar_is_closed() {
    let mut h = Harness::new(state(), WORKSPACE_SIZE);
    h.section_chord(Section::Publish);
    h.press(COUNT_KEY);
    let had_it = focus_in(&h, COUNT_KEY);
    h.section_chord(Section::Read);
    set_sidebar_open(&mut h, false);

    h.section_chord(Section::Publish);
    h.key(Key::Text("x".into()));

    assert!(had_it && focus_in(&h, BODY_KEY), "{:?}", h.focused());
    let composer = &h.state().publish.composer.common;
    assert_eq!(
        (composer.body.text.as_str(), composer.count.text.as_str()),
        ("x", "1")
    );
}

#[test]
fn no_chord_works_while_the_sheet_or_the_details_are_open() {
    let mut sheet = first_sheet(WORKSPACE_SIZE);
    sheet.press(HOST_KEY);
    let mut details = toasts(WORKSPACE_SIZE);
    details.press("toast-3-details");
    let open = details.state().notices().details().is_some();

    for h in [&mut sheet, &mut details] {
        let focused = h.focused();
        h.section_chord(Section::Export);
        h.section_chord(Section::Publish);
        h.mod_f();
        let kept = h.focused();
        // In the sheet this is its Connect, which closes it.
        h.mod_enter();

        assert_eq!(kept, focused);
        assert_eq!(h.state().section, Section::Read);
        assert!(!h.state().publish.run.is_running());
    }
    assert!(open);
}

#[test]
fn the_quick_search_chord_does_nothing_outside_read() {
    let mut h = composed(WORKSPACE_SIZE);
    h.press(BODY_KEY);

    h.mod_f();

    assert!(focus_in(&h, BODY_KEY));
}

// What the other sections say while a publish runs.

#[test]
fn every_section_says_why_connect_is_disabled_while_a_publish_runs() {
    let mut h = composed(WORKSPACE_MIN);
    let before = h.has_text(PUBLISH_RUNNING);
    h.mod_enter();
    let run = h.publish_asked().run;
    let mut shown = Vec::new();

    for section in Section::ALL {
        h.section_chord(section);
        shown.push((
            shared::text_visible(&h.rt, PUBLISH_RUNNING),
            shared::is_disabled(&h.rt, CONNECT_TOOLBAR_KEY),
        ));
    }
    let described = h.description_of(CONNECT_TOOLBAR_KEY);
    h.deliver(publish_at(run, publish_progress(1, 1)));
    h.deliver(publish_ended(run, 1, PublishEnd::Completed));

    assert!(!before);
    assert_eq!(shown, [(true, true); 3]);
    assert_eq!(described.as_deref(), Some(PUBLISH_RUNNING));
    assert!(!h.has_text(PUBLISH_RUNNING));
    assert!(!shared::is_disabled(&h.rt, CONNECT_TOOLBAR_KEY));
    assert_eq!(h.description_of(CONNECT_TOOLBAR_KEY), None);
}

#[test]
fn the_reason_under_the_toolbar_has_air_above_it_and_leaves_the_section_on_whole_points() {
    let mut h = composed(WORKSPACE_MIN);
    let top = shared::rect(&h.rt, "content")[1];

    h.mod_enter();
    shared::settle(&mut h.rt);

    let line =
        h.rt.elements()
            .iter()
            .find(|element| element.text.as_deref() == Some(PUBLISH_RUNNING))
            .map(|element| element.rect)
            .unwrap();
    let section = shared::rect(&h.rt, "section")[1];
    assert!(line[1] >= top + 4.0, "{line:?} {top}");
    assert!(line[1] + line[3] <= section, "{line:?} {section}");
    assert!((section - section.round()).abs() < 0.01, "{section}");
}

#[test]
fn a_publish_leaves_the_editor_where_it_is_from_its_start_to_its_end() {
    let mut h = composed(WORKSPACE_MIN);
    shared::settle(&mut h.rt);
    let before = shared::rect(&h.rt, BODY_KEY);
    h.mod_enter();
    let run = h.publish_asked().run;
    let preparing = shared::rect(&h.rt, BODY_KEY);
    h.deliver(publish_at(run, publish_progress(1, 1)));
    let publishing = shared::rect(&h.rt, BODY_KEY);
    let says = shared::text_visible(&h.rt, PUBLISH_RUNNING);

    h.deliver(publish_ended(run, 1, PublishEnd::Completed));

    assert!(says, "no publish runs");
    let after = shared::rect(&h.rt, BODY_KEY);
    assert_eq!([preparing, publishing, after], [before; 3]);
}

#[rstest]
#[case::read(Section::Read)]
#[case::export(Section::Export)]
fn a_section_that_publishes_nothing_gives_room_to_the_reason_only_while_a_publish_runs(
    #[case] section: Section,
) {
    let mut h = composed(WORKSPACE_MIN);
    let room = |h: &Harness| shared::rect(&h.rt, "section")[1] - shared::rect(&h.rt, "content")[1];
    h.section_chord(section);
    let before = room(&h);
    h.section_chord(Section::Publish);
    h.mod_enter();
    let run = h.publish_asked().run;

    h.section_chord(section);
    let during = room(&h);
    h.deliver(publish_ended(run, 1, PublishEnd::Completed));
    shared::settle(&mut h.rt);

    assert_eq!([before, during, room(&h)], [0.0, 28.0, 0.0]);
}

#[test]
fn a_failed_connection_offers_connect_only_once_the_publish_ended() {
    let mut h = failed(WORKSPACE_SIZE);
    let before = h.has_key("empty-connect");
    compose(&mut h.rt.state, "home/office", "21.4");
    h.section_chord(Section::Publish);
    h.mod_enter();
    let run = h.publish_asked().run;

    h.section_chord(Section::Read);
    let during = h.has_key("empty-connect");
    h.deliver(publish_ended(run, 1, PublishEnd::Completed));

    assert_eq!([before, during], [true, false]);
    assert!(h.has_key("empty-connect"));
}

#[test]
fn read_offers_no_connect_while_a_publish_runs() {
    let mut h = composed(WORKSPACE_SIZE);
    h.mod_enter();
    h.section_chord(Section::Read);
    let says = h.has_text("A publish is running; connect when it ends.");
    let offered = h.has_key("empty-connect");
    let run = h.publish_asked().run;

    h.deliver(publish_ended(run, 1, PublishEnd::Completed));

    assert!(says && !offered);
    assert!(h.has_key("empty-connect"));
    assert!(h.has_text("Connect to an MQTT broker to start reading."));
}
