//! What each section keeps while another one shows: where its list, its sidebar, and its inspector
//! are scrolled to. What every section says while a send runs.

use super::builders::{ORDERS, export_results, send_running, send_state, state};
use super::services::ServiceCall;
use super::{FRAME, Harness, a11y_node, command_mods, element, rect, settle, text_visible};
use crate::archive::ArchiveInput;
use crate::archive::test_support::{messages, page};
use crate::form::SecretSource;
use crate::read::test_support::captured;
use crate::send::SendInput;
use crate::send::compose::RoutingChoice;
use crate::state::{Input, Section};
use crate::views::BODY_KEY;
use crate::views::shell::SECTIONS_KEY;
use common_gui_capture::compose::PacingChoice;
use common_gui_capture::rules::{TextMode, TimeMode};
use common_gui_rune::test_harness::{bottom, is_disabled};
use common_gui_rune::tokens::{WORKSPACE_MIN, WORKSPACE_SIZE};
use eh_core::models::CapturedMessage;
use eh_core::producer::{SendEnd, SendSummary};
use rstest::rstest;
use rune::{Key, KeyEvent};
use std::time::Duration;

const READ_VIEWPORT: &str = "read-list";
const READ_ROWS: &str = "read-rows";
const EXPORT_VIEWPORT: &str = "archive-list";
const EXPORT_ROWS: &str = "archive-rows";

/// Shows `section` as its chord does.
fn show(h: &mut Harness, section: Section) {
    let digit = match section {
        Section::Read => '1',
        Section::Export => '2',
        Section::Send => '3',
    };
    h.command(Key::Command(digit));
    assert_eq!(h.state().section, section);
}

/// Turns the wheel by `dy` over the element keyed `key`.
fn wheel(h: &mut Harness, key: &str, dy: f32) {
    let [x, y, width, height] = rect(&h.rt, key);
    h.rt.wheel(x + width / 2.0, y + height / 2.0, dy);
    settle(&mut h.rt);
}

/// How far down the viewport keyed `viewport` shows `content`, which it holds.
fn offset(h: &Harness, viewport: &str, content: &str) -> f32 {
    rect(&h.rt, viewport)[1] - rect(&h.rt, content)[1]
}

fn rows_of(sequences: std::ops::RangeInclusive<i64>) -> Vec<CapturedMessage> {
    sequences.map(|n| captured("0", n, "body")).collect()
}

/// A session whose list shows two hundred messages, and its id.
fn reading() -> (Harness, u64) {
    let mut s = state();
    s.form.connection_string.edit_mut().replace_text(ORDERS);
    let mut h = Harness::new(s, WORKSPACE_SIZE);
    let (session, _) = h.start_session(4);
    h.capture(session, rows_of(1..=200), None);
    (h, session)
}

fn searched() -> Harness {
    Harness::new(export_results(200, false).0, WORKSPACE_SIZE)
}

/// Answers the search asked for last with `count` rows.
fn answer_search(h: &mut Harness, count: usize) {
    let searches = h
        .calls
        .take_where(|call| matches!(call, ServiceCall::SearchArchive(_)));
    let Some(ServiceCall::SearchArchive(request)) = searches.into_iter().last() else {
        panic!("no search was asked for");
    };
    h.deliver(Input::Archive(ArchiveInput::PageLoaded {
        generation: request.generation,
        elapsed_ms: 1,
        result: Ok(page(messages(count), None)),
    }));
}

#[test]
fn a_read_list_scrolled_away_from_its_end_stays_there_while_rows_land_out_of_view() {
    let (mut h, session) = reading();
    wheel(&mut h, READ_VIEWPORT, 900.0);
    let before = offset(&h, READ_VIEWPORT, READ_ROWS);
    let away = bottom(&h.rt, READ_ROWS) > bottom(&h.rt, READ_VIEWPORT) + 0.5;
    show(&mut h, Section::Export);
    h.capture(session, rows_of(201..=220), None);

    show(&mut h, Section::Read);

    assert!(away && before > 0.0, "{before}");
    assert_eq!(offset(&h, READ_VIEWPORT, READ_ROWS), before);
}

#[test]
fn a_read_list_that_followed_its_end_follows_it_again_after_a_look_elsewhere() {
    let (mut h, session) = reading();
    show(&mut h, Section::Export);
    h.capture(session, rows_of(201..=220), None);

    let gap = |h: &Harness| bottom(&h.rt, READ_ROWS) - bottom(&h.rt, READ_VIEWPORT);
    h.rt.key(KeyEvent {
        key: Key::Command('1'),
        mods: command_mods(),
    });
    h.rt.frame(FRAME);
    let first = gap(&h);
    h.capture(session, rows_of(221..=221), None);

    assert!(first.abs() < 0.5, "{first} from the end");
    assert!(gap(&h).abs() < 0.5, "{} from the end", gap(&h));
    assert!(h.has_key("p0-s221"));
}

#[test]
fn the_results_keep_their_place_after_a_press_on_the_switch() {
    let mut h = searched();
    wheel(&mut h, EXPORT_VIEWPORT, -900.0);
    let before = offset(&h, EXPORT_VIEWPORT, EXPORT_ROWS);

    h.press_named(SECTIONS_KEY, "Send");
    h.press_named(SECTIONS_KEY, "Export");

    assert!(before > 0.0, "the results never scrolled");
    assert_eq!(offset(&h, EXPORT_VIEWPORT, EXPORT_ROWS), before);
}

#[test]
fn new_results_that_land_out_of_view_start_at_their_top() {
    let mut h = searched();
    wheel(&mut h, EXPORT_VIEWPORT, -900.0);
    h.press("archive-search-button");
    show(&mut h, Section::Read);
    answer_search(&mut h, 200);

    show(&mut h, Section::Export);

    assert!(element(&h.rt, "p0-s0").visible[3] > 0.0);
    assert_eq!(offset(&h, EXPORT_VIEWPORT, EXPORT_ROWS), 0.0);
}

#[rstest]
#[case::read(Section::Read, "capture-rules-scroll", "capture-rules")]
#[case::export(Section::Export, "archive-search-scroll", "archive-search")]
#[case::send(Section::Send, "send-sidebar-scroll", "send-form")]
fn a_sidebar_that_scrolls_is_where_it_was_after_a_look_elsewhere(
    #[case] section: Section,
    #[case] viewport: &str,
    #[case] form: &str,
) {
    let elsewhere = match section {
        Section::Read => Section::Export,
        Section::Export | Section::Send => Section::Read,
    };
    let mut s = state();
    for rules in [&mut s.read.rules, &mut s.archive.form] {
        rules.time_mode = TimeMode::Between;
        rules.text_mode = TextMode::Contains;
    }
    s.send.composer.routing = RoutingChoice::PartitionKey;
    s.send.composer.common.pacing = PacingChoice::Paced;
    let mut h = Harness::new(s, WORKSPACE_MIN);
    show(&mut h, section);
    wheel(&mut h, viewport, -30.0);
    let before = offset(&h, viewport, form);

    show(&mut h, elsewhere);
    show(&mut h, section);

    assert!(before > 0.0, "the form fits and does not scroll");
    assert_eq!(offset(&h, viewport, form), before);
}

const SEND_RUNNING: &str = "A send is running";

/// The accessible description of the toolbar's Connect.
fn connect_description(h: &Harness) -> Option<String> {
    let tree = h.a11y();
    a11y_node(&tree, "connect")?["description"]
        .as_str()
        .map(str::to_owned)
}

fn send_ended(run: u64) -> Input {
    Input::Send(SendInput::Finished {
        run,
        summary: SendSummary {
            sent: 1,
            batches: 1,
            elapsed: Duration::from_secs(1),
            end: SendEnd::Completed,
        },
        close_error: None,
    })
}

#[test]
fn every_section_says_why_connect_is_disabled_while_a_send_runs() {
    let mut h = Harness::new(send_state().0, WORKSPACE_MIN);
    let before = h.has_text(SEND_RUNNING);
    let run = send_running(&mut h.rt.state, false);
    let mut shown = Vec::new();

    for section in Section::ALL {
        show(&mut h, section);
        shown.push((
            text_visible(&h.rt, SEND_RUNNING),
            is_disabled(&h.rt, "connect"),
        ));
    }
    let described = connect_description(&h);
    h.deliver(send_ended(run));

    assert!(!before);
    assert_eq!(shown, [(true, true); 3]);
    assert_eq!(described.as_deref(), Some(SEND_RUNNING));
    assert!(!h.has_text(SEND_RUNNING));
    assert!(!is_disabled(&h.rt, "connect"));
    assert_eq!(connect_description(&h), None);
}

#[test]
fn a_send_beside_a_running_session_leaves_nothing_to_explain() {
    let mut s = send_state().0;
    s.form.connection_string = SecretSource::stored();
    let mut h = Harness::new(s, WORKSPACE_MIN);
    h.start_session(1);
    send_running(&mut h.rt.state, false);
    h.rt.invalidate();
    h.settle();

    assert!(h.state().send.is_running());
    assert!(!is_disabled(&h.rt, "disconnect"));
    assert!(!h.has_text(SEND_RUNNING));
}

#[test]
fn a_send_leaves_the_editor_where_it_is_from_its_start_to_its_end() {
    let mut h = Harness::new(send_state().0, WORKSPACE_MIN);
    show(&mut h, Section::Send);
    let before = rect(&h.rt, BODY_KEY);
    let run = send_running(&mut h.rt.state, false);
    h.rt.invalidate();
    h.settle();
    let sending = rect(&h.rt, BODY_KEY);
    let says = text_visible(&h.rt, SEND_RUNNING);

    h.deliver(send_ended(run));

    assert!(says, "nothing says that a send runs");
    assert_eq!([sending, rect(&h.rt, BODY_KEY)], [before; 2]);
}

#[test]
fn an_inspector_shows_its_message_where_it_was_scrolled_to() {
    const VIEWPORT: &str = "read-inspector-scroll";
    let mut s = state();
    s.form.connection_string.edit_mut().replace_text(ORDERS);
    let mut h = Harness::new(s, WORKSPACE_MIN);
    let (session, _) = h.start_session(4);
    h.capture(session, vec![captured("0", 1, &"line\n".repeat(200))], None);
    h.press("p0-s1");
    wheel(&mut h, VIEWPORT, -60.0);
    let before = offset(&h, VIEWPORT, "inspector");

    show(&mut h, Section::Export);
    show(&mut h, Section::Read);

    assert_eq!(before, 60.0);
    assert_eq!(offset(&h, VIEWPORT, "inspector"), before);
}
