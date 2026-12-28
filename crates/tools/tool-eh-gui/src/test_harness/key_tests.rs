use super::builders::{ORDERS, export_results, state, template_state};
use super::services::ServiceCall;
use super::{Harness, focused_key};
use crate::read::test_support::captured;
use crate::state::{AppState, Input, SheetPurpose};
use crate::views::PLACEHOLDERS_KEY;
use common_gui_capture::rules::{TextMode, rule_count};
use common_gui_capture::views::search::SEARCH_KEY;
use common_gui_rune::tokens::WORKSPACE_SIZE;
use rstest::rstest;
use rune::Key;

const KEYWORDS: &str = "Keywords or pattern";

fn disconnected() -> Harness {
    Harness::new(state(), WORKSPACE_SIZE)
}

/// Three captured messages of a running session, in the Read section.
fn reading() -> Harness {
    let mut s = state();
    s.form.connection_string.edit_mut().replace_text(ORDERS);
    let mut h = Harness::new(s, WORKSPACE_SIZE);
    let (session, _) = h.start_session(4);
    let messages = (0..3).map(|sequence| captured("0", sequence, "body"));
    h.capture(session, messages.collect(), None);
    h
}

fn exporting() -> Harness {
    Harness::new(export_results(3, false).0, WORKSPACE_SIZE)
}

fn templating() -> Harness {
    Harness::new(template_state("{{person.email}}").0, WORKSPACE_SIZE)
}

#[rstest]
#[case::pill(disconnected(), "pill", |s: &AppState| s.pill_open)]
#[case::partitions(reading(), "stat-received", |s: &AppState| s.read.partitions_open)]
#[case::export_options(exporting(), "bulk-options", |s: &AppState| s.archive.options_open)]
#[case::placeholders(
    templating(),
    PLACEHOLDERS_KEY,
    |s: &AppState| s.send.composer.common.placeholders_open
)]
fn escape_closes_the_open_popover(
    #[case] mut h: Harness,
    #[case] trigger: &str,
    #[case] open: fn(&AppState) -> bool,
) {
    h.press(trigger);
    let opened = open(h.state());

    h.key(Key::Escape);

    assert!(opened, "{trigger} opened nothing");
    assert!(!open(h.state()), "still open after Escape");
}

#[rstest]
#[case::partitions(reading(), "stat-received", |s: &AppState| s.read.partitions_open)]
#[case::export_options(exporting(), "bulk-options", |s: &AppState| s.archive.options_open)]
#[case::placeholders(
    templating(),
    PLACEHOLDERS_KEY,
    |s: &AppState| s.send.composer.common.placeholders_open
)]
fn escape_closes_the_popover_of_the_section_before_the_pills(
    #[case] mut h: Harness,
    #[case] trigger: &str,
    #[case] open: fn(&AppState) -> bool,
) {
    let shown = |h: &Harness| (open(h.state()), h.state().pill_open);
    h.press(trigger);
    h.activate("pill");
    let both = shown(&h);

    h.key(Key::Escape);
    let after_one = shown(&h);
    h.key(Key::Escape);

    assert_eq!(both, (true, true));
    assert_eq!(after_one, (false, true));
    assert_eq!(shown(&h), (false, false));
}

#[test]
fn escape_folds_the_toasts_before_it_closes_a_popover() {
    let mut h = super::toast_tests::three(WORKSPACE_SIZE);
    h.press("pill");
    h.hover("toast-stack");
    let before = (h.state().toasts().stack().expanded(), h.state().pill_open);

    h.key(Key::Escape);
    let first = (h.state().toasts().stack().expanded(), h.state().pill_open);
    h.key(Key::Escape);

    assert_eq!(before, (true, true));
    assert_eq!(first, (false, true));
    assert!(!h.state().pill_open);
}

#[test]
fn return_in_the_search_forms_keywords_starts_a_search_and_in_the_capture_rules_nothing() {
    let mut h = exporting();
    for rules in [&mut h.rt.state.read.rules, &mut h.rt.state.archive.form] {
        rules.text_mode = TextMode::Contains;
        rules.text.replace_text("order");
    }
    h.rt.invalidate();
    h.settle();

    h.press_named("archive-search", KEYWORDS);
    h.key(Key::Enter);
    let searched = h.take_calls();
    h.command(Key::Command('1'));
    h.press_named("capture-rules", KEYWORDS);
    h.key(Key::Enter);

    assert!(
        matches!(searched.as_slice(), [ServiceCall::SearchArchive(_)]),
        "{searched:?}"
    );
    assert!(h.take_calls().is_empty());
    assert_eq!(rule_count(&h.state().read.rules_applied), 0);
}

#[rstest]
#[case::the_sheet(Input::OpenSheet(SheetPurpose::Connect))]
#[case::the_error_details(Input::ShowDetails {
    title: "Error details".to_owned(),
    text: "why".to_owned(),
    toast: None,
})]
fn mod_f_does_nothing_behind_a_modal(#[case] modal: Input) {
    let mut h = reading();
    h.deliver(modal);
    let before = focused_key(&h.rt);

    h.command(Key::Command('f'));
    h.rt.paste("zzz");
    h.settle();

    assert_eq!(focused_key(&h.rt), before);
    assert_eq!(h.state().read.list.search_edit.text, "");
}

#[test]
fn mod_f_in_the_export_section_does_not_reach_the_read_search() {
    let mut h = reading();
    h.command(Key::Command('2'));

    h.command(Key::Command('f'));
    h.command(Key::Command('1'));

    assert!(h.has_key(SEARCH_KEY));
    assert!(!h.state().read.list.search_edit.focused);
}
