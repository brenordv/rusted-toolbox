use super::bar::PHASE_KEY;
use super::sidebar::{FORM_KEY, FORM_SCROLL_KEY};
use super::*;
use crate::archive::test_support::{cursor, messages, page};
use crate::archive::{ArchiveContext, ArchiveEffect};
use crate::inspector::{FeedbackKind, InspectorInput, InspectorState};
use crate::list::{RowSource, RowSummary, Step, TailState};
use crate::rules::{RulesSpec, TextMode, TimeMode};
use crate::test_records::TestRecord;
use crate::views::list::{ListHost, preview_column, time_column};
use crate::views::test_support::children_of;
use common_capture_store::export::ExportOutcome;
use common_gui_rune::Ds;
use common_gui_rune::notices::Notices;
use common_gui_rune::parts::{FORM_ACTIONS_KEY as ACTIONS_KEY, FORM_EDGE_KEY as EDGE_KEY};
use common_gui_rune::test_harness::{
    a11y_node, bottom, command, deliver, element, focus_is_inside, has_key, has_text, is_disabled,
    press, press_key, rect, runtime_at, settle, text_visible,
};
use common_gui_rune::tokens::{
    INSPECTOR_MIN, SIDEBAR_WIDTH, SPACE_LG, SPACE_MD, TOOLBAR_HEIGHT, WORKSPACE_MIN,
};
use rstest::rstest;
use rune::{Cx, ElementInfo, Key, KeyEvent, Mods, Runtime, TextEdit, el};
use rune_kit::TextField;

/// A laid-out edge counts as the same within this many points.
const CLOSE: f32 = 0.5;
const SEARCH_KEY: &str = "archive-search-button";
const SIDEBAR_KEY: &str = "sidebar";
const EXTRA_KEY: &str = "extra";
const EXTRA_ISSUE: &str = "That is not a topic filter";
const EXTRA_HEIGHT: f32 = 120.0;

const WORDS: ArchiveWords = ArchiveWords {
    sidebar_caption: "Find archived messages by the time they arrived, text, or both.",
    empty_body: "Pick a time window or text first.",
};

static LIST: ListSpec<TestRecord> = ListSpec {
    columns: &[time_column("Received"), preview_column(1.0, 0.0)],
    rows_key: "archive-rows",
    scroll_key: "archive-scroll",
    focus_key: "archive-list",
    follow_tail: false,
    row_label: |row: &RowSummary<TestRecord>| row.key_str.clone(),
};

/// The app's own search field.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Extra {
    Absent,
    Valid,
    Invalid,
    /// A text field over the host's `topic`, with an issue while that is empty.
    Topic,
}

/// An app that is an archive section at the smallest window: a toolbar's band over the sidebar
/// and the results.
struct Host {
    ds: Ds,
    notices: Notices,
    archive: ArchiveState<TestRecord>,
    paths: DataPaths,
    extra: Extra,
    topic: TextEdit,
    effects: Vec<ArchiveEffect<TestRecord, ()>>,
    /// Whether another section of the app shows instead.
    away: bool,
    /// Whether an inspector's pane takes its least width beside the results.
    inspector: bool,
    list_scroll: ScrollMemory,
    search_scroll: ScrollMemory,
}

impl Host {
    fn extra_ok(&self) -> bool {
        match self.extra {
            Extra::Absent | Extra::Valid => true,
            Extra::Invalid => false,
            Extra::Topic => !self.topic.text.is_empty(),
        }
    }
}

impl ListHost<TestRecord> for Host {
    type Section = ();

    fn rows(&self, (): ()) -> &dyn RowSource<TestRecord> {
        &self.archive
    }

    fn inspector(&self, (): ()) -> &InspectorState<TestRecord> {
        &self.archive.inspector
    }

    fn tail(&self, (): ()) -> Option<&TailState> {
        None
    }

    fn kit(&self, dark: bool) -> &Kit {
        self.ds.kit(dark)
    }

    fn select(&mut self, (): (), row_key: String) {
        self.archive_input(ArchiveInput::Select(row_key));
    }

    fn step(&mut self, (): (), step: Step) {
        self.archive_input(ArchiveInput::Move(step));
    }

    fn clear_selection(&mut self, (): ()) {
        self.archive_input(ArchiveInput::ClearSelection);
    }

    fn list_scroll(&self, (): ()) -> Option<&ScrollMemory> {
        Some(&self.list_scroll)
    }

    fn visible_rows(&mut self, (): (), end: usize) -> bool {
        self.archive_input(ArchiveInput::VisibleRows { end });
        false
    }

    fn copied(&mut self, (): (), kind: FeedbackKind) {
        panic!("the section copies nothing by itself, not even {kind:?}")
    }
}

impl InspectorHost<TestRecord> for Host {
    fn inspector_mut(&mut self, (): ()) -> &mut InspectorState<TestRecord> {
        &mut self.archive.inspector
    }

    fn inspector_input(&mut self, (): (), input: InspectorInput<(String, i64)>) {
        self.archive_input(ArchiveInput::Inspector(input));
    }
}

impl NoticeHost for Host {
    fn notices(&self) -> &Notices {
        &self.notices
    }

    fn notice(&mut self, input: NoticeInput) {
        panic!("nothing here asks for {input:?}")
    }
}

impl ArchiveHost<TestRecord> for Host {
    fn export_section(&self) {}

    fn archive(&self) -> &ArchiveState<TestRecord> {
        &self.archive
    }

    fn archive_mut(&mut self) -> &mut ArchiveState<TestRecord> {
        &mut self.archive
    }

    fn archive_input(&mut self, input: ArchiveInput<TestRecord>) {
        if matches!(input, ArchiveInput::SearchPressed) && !self.extra_ok() {
            return;
        }
        let cx = ArchiveContext {
            section: (),
            paths: &self.paths,
            also: None,
        };
        let out = self.archive.apply(input, cx);
        self.effects.extend(out.effects);
    }

    fn data_paths(&self) -> DataPaths {
        self.paths.clone()
    }

    fn logs_to_file(&self) -> bool {
        false
    }

    fn search_scroll(&self) -> Option<&ScrollMemory> {
        Some(&self.search_scroll)
    }
}

fn view(host: &Host, cx: &mut Cx<Host>) -> El {
    if host.away {
        return el();
    }
    let k = host.ds.kit(true);
    let mut layer = Vec::new();
    let field = || el().key(EXTRA_KEY).w_full().h(EXTRA_HEIGHT);
    let extra = match host.extra {
        Extra::Absent => None,
        Extra::Valid => Some(field()),
        Extra::Invalid => Some(field().child(parts::issue(k, EXTRA_ISSUE))),
        Extra::Topic => {
            let topic = TextField::new("Topic filter", &host.topic)
                .on_edit(|host: &mut Host| &mut host.topic);
            let topic = if host.extra_ok() {
                topic
            } else {
                topic.error(EXTRA_ISSUE)
            };
            Some(topic.build(k))
        }
    };
    let sidebar = export_sidebar(host, cx, k, &mut layer, &WORDS, extra, host.extra_ok());
    let content = export_content(host, cx, k, true, &mut layer, &LIST, &WORDS);
    let panes = row()
        .w_full()
        .h(WORKSPACE_MIN.1 - TOOLBAR_HEIGHT)
        .child(
            col()
                .key(SIDEBAR_KEY)
                .w(SIDEBAR_WIDTH)
                .h_full()
                .min_h(0.0)
                .child(sidebar),
        )
        .child(
            col()
                .grow(1.0)
                .min_w(0.0)
                .h_full()
                .min_h(0.0)
                .child(content),
        )
        .children(host.inspector.then(|| el().w(INSPECTOR_MIN).h_full()));
    let window = col()
        .w_full()
        .h_full()
        .child(el().w_full().h(TOOLBAR_HEIGHT))
        .child(panes);
    rune_kit::root(window, layer)
}

fn showing(extra: Extra, edit: impl FnOnce(&mut ArchiveState<TestRecord>)) -> Runtime<Host> {
    let mut archive = ArchiveState::new(RulesSpec { time: true });
    edit(&mut archive);
    let host = Host {
        ds: Ds::new(),
        notices: Notices::default(),
        archive,
        paths: DataPaths::new("captures"),
        extra,
        topic: TextEdit::new(""),
        effects: Vec::new(),
        away: false,
        inspector: false,
        list_scroll: ScrollMemory::default(),
        search_scroll: ScrollMemory::default(),
    };
    let mut rt = runtime_at(host, view, WORKSPACE_MIN);
    settle(&mut rt);
    rt
}

/// Every field a time window and a text condition show, each holding a value.
fn widest_rules(archive: &mut ArchiveState<TestRecord>) {
    let form = &mut archive.form;
    form.time_mode = TimeMode::Between;
    form.time_start.replace_text("2026-01-01T00:00:00Z");
    form.time_end.replace_text("2026-01-02T00:00:00Z");
    form.text_mode = TextMode::Contains;
    form.text.replace_text("order");
    assert!(form.parsed().is_ok());
}

#[test]
fn the_apps_own_sentences_say_what_a_search_finds_and_what_to_do_first() {
    let rt = showing(Extra::Absent, |_| {});

    assert!(has_text(&rt, WORDS.sidebar_caption));
    assert!(has_key(&rt, "export-empty") && has_text(&rt, WORDS.empty_body));
}

#[test]
fn a_form_that_fits_has_the_search_button_right_under_it_and_no_edge() {
    let rt = showing(Extra::Absent, widest_rules);

    let form = element(&rt, FORM_KEY);
    let last = children_of(&rt, &form.path).pop().unwrap();
    let last_bottom = last.rect[1] + last.rect[3];
    let gap = rect(&rt, SEARCH_KEY)[1] - last_bottom;
    assert!((gap - SPACE_MD).abs() < CLOSE, "{gap}");
    let viewport = rect(&rt, FORM_SCROLL_KEY);
    assert!((viewport[3] - form.rect[3]).abs() < CLOSE, "{viewport:?}");
    assert!(bottom(&rt, ACTIONS_KEY) <= WORKSPACE_MIN.1 + CLOSE);
    assert!(!has_key(&rt, EDGE_KEY));
}

#[test]
fn a_form_too_tall_for_the_sidebar_scrolls_above_a_search_button_that_stays() {
    let mut rt = showing(Extra::Valid, widest_rules);

    let viewport_bottom = bottom(&rt, FORM_SCROLL_KEY);
    let form_height = rect(&rt, FORM_KEY)[3];
    let extra_before = bottom(&rt, EXTRA_KEY);
    let [x, y, width, height] = rect(&rt, FORM_SCROLL_KEY);
    rt.wheel(x + width / 2.0, y + height / 2.0, -2_000.0);
    settle(&mut rt);

    assert!(form_height > height + CLOSE, "{form_height} in {height}");
    assert!(viewport_bottom <= rect(&rt, ACTIONS_KEY)[1] + CLOSE);
    assert!(bottom(&rt, SEARCH_KEY) <= WORKSPACE_MIN.1);
    assert!(bottom(&rt, ACTIONS_KEY) <= WORKSPACE_MIN.1 + CLOSE);
    assert!(extra_before > viewport_bottom + CLOSE, "{extra_before}");
    let extra_after = bottom(&rt, EXTRA_KEY);
    assert!(extra_after <= viewport_bottom + CLOSE, "{extra_after}");
}

#[test]
fn a_form_too_tall_for_the_sidebar_ends_at_an_edge_as_wide_as_the_sidebar() {
    let rt = showing(Extra::Valid, widest_rules);

    let [x, y, width, _] = rect(&rt, EDGE_KEY);
    let [sidebar_x, _, sidebar_width, _] = rect(&rt, SIDEBAR_KEY);
    assert!((x - sidebar_x).abs() < CLOSE, "{x}");
    assert!((width - sidebar_width).abs() < CLOSE, "{width}");
    assert!((y - bottom(&rt, FORM_SCROLL_KEY)).abs() < CLOSE, "{y}");
}

/// Presses Tab until focus is in the form's last field.
fn tab_to_the_last_field(rt: &mut Runtime<Host>) {
    for _ in 0..20 {
        press_key(rt, Key::Tab);
        let form = element(rt, FORM_KEY).path;
        let last = children_of(rt, &form).pop().unwrap();
        if focused(rt).is_some_and(|field| field.path.starts_with(&format!("{}/", last.path))) {
            return;
        }
    }
    panic!("Tab did not reach the last field");
}

fn focused(rt: &Runtime<Host>) -> Option<ElementInfo> {
    rt.elements().into_iter().find(|element| element.focused)
}

/// Whether the focused field and the issue that holds `issue` both show in full.
fn field_and_issue_show(rt: &Runtime<Host>, issue: &str) -> bool {
    let whole = |element: &ElementInfo| element.visible[3] + CLOSE >= element.rect[3];
    let text = rt.elements().into_iter().find(|element| {
        element
            .text
            .as_deref()
            .is_some_and(|text| text.contains(issue))
    });
    focused(rt).is_some_and(|field| whole(&field)) && text.is_some_and(|text| whole(&text))
}

fn scroll_the_form_to_its_top(rt: &mut Runtime<Host>) {
    let [x, y, width, height] = rect(rt, FORM_SCROLL_KEY);
    rt.wheel(x + width / 2.0, y + height / 2.0, 2_000.0);
    settle(rt);
}

fn type_text(rt: &mut Runtime<Host>, text: &str) {
    rt.paste(text);
    settle(rt);
}

/// The widest rules with no keyword and no time that can be read, so every field holds an issue
/// and the form is too tall for the sidebar.
fn no_keyword(archive: &mut ArchiveState<TestRecord>) {
    widest_rules(archive);
    archive.form.time_start.replace_text("yesterday");
    archive.form.time_end.replace_text("today");
    archive.form.text.replace_text("");
}

#[rstest]
#[case::of_the_rules(Extra::Absent, no_keyword, "Enter one or more keywords")]
#[case::of_the_apps_own(Extra::Topic, widest_rules, EXTRA_ISSUE)]
fn a_last_field_that_tab_reaches_shows_with_its_issue(
    #[case] extra: Extra,
    #[case] edit: fn(&mut ArchiveState<TestRecord>),
    #[case] issue: &str,
) {
    let mut rt = showing(extra, edit);
    let before = text_visible(&rt, issue);

    tab_to_the_last_field(&mut rt);

    assert!(!before, "the issue showed before the field had focus");
    assert!(field_and_issue_show(&rt, issue));
}

#[rstest]
#[case::of_the_rules(Extra::Absent, no_keyword, "Enter one or more keywords")]
#[case::of_the_apps_own(Extra::Topic, widest_rules, EXTRA_ISSUE)]
fn an_issue_that_typing_brings_to_the_last_field_shows_with_it(
    #[case] extra: Extra,
    #[case] edit: fn(&mut ArchiveState<TestRecord>),
    #[case] issue: &str,
) {
    let mut rt = showing(extra, edit);
    tab_to_the_last_field(&mut rt);
    type_text(&mut rt, "a");
    scroll_the_form_to_its_top(&mut rt);
    let before = has_text(&rt, issue);

    press_key(&mut rt, Key::Backspace);

    assert!(!before, "the typed text already had an issue");
    assert!(field_and_issue_show(&rt, issue));
}

#[test]
fn the_whole_error_of_a_pattern_shows_with_its_field_while_it_is_typed() {
    let mut rt = showing(Extra::Absent, |archive| {
        widest_rules(archive);
        archive.form.text_mode = TextMode::Regex;
    });
    tab_to_the_last_field(&mut rt);
    command(&mut rt, Key::Command('a'));

    type_text(&mut rt, "order-(north|south");

    assert!(field_and_issue_show(&rt, "error: unclosed group"));
}

#[test]
fn an_issue_in_the_apps_own_field_disables_search_and_the_app_refuses_the_press() {
    let mut rt = showing(Extra::Invalid, |_| {});
    let disabled = is_disabled(&rt, SEARCH_KEY);
    let reason_shows = text_visible(&rt, EXTRA_ISSUE);

    press(&mut rt, SEARCH_KEY);
    rt.state.archive_input(ArchiveInput::SearchPressed);

    assert!(disabled && reason_shows);
    assert!(rt.state.effects.is_empty());
    assert!(!rt.state.archive.searched());
}

#[test]
fn a_valid_field_of_the_apps_own_lets_the_search_run() {
    let mut rt = showing(Extra::Valid, |_| {});
    let disabled = is_disabled(&rt, SEARCH_KEY);

    press(&mut rt, SEARCH_KEY);

    assert!(!disabled);
    assert!(matches!(
        rt.state.effects.as_slice(),
        [ArchiveEffect::Search(_)]
    ));
}

/// Applies `inputs` in order, as the app would.
fn apply_all(
    archive: &mut ArchiveState<TestRecord>,
    inputs: impl IntoIterator<Item = ArchiveInput<TestRecord>>,
) {
    let paths = DataPaths::new("captures");
    for input in inputs {
        let cx = ArchiveContext {
            section: (),
            paths: &paths,
            also: None,
        };
        archive.apply(input, cx);
    }
}

/// A search with `count` matches, all loaded.
fn matches_loaded(archive: &mut ArchiveState<TestRecord>, count: usize) {
    let landed = ArchiveInput::PageLoaded {
        generation: 1,
        elapsed_ms: 1,
        result: Ok(page(messages(count), None)),
    };
    apply_all(archive, [ArchiveInput::SearchPressed, landed]);
}

fn three_matches(archive: &mut ArchiveState<TestRecord>) {
    matches_loaded(archive, 3);
}

/// A search whose second page could not be read.
fn a_failed_second_page(archive: &mut ArchiveState<TestRecord>) {
    a_failed_page_after(archive, 3);
}

/// A search with `count` matches loaded and a next page that could not be read.
fn a_failed_page_after(archive: &mut ArchiveState<TestRecord>, count: usize) {
    let loaded = |result| ArchiveInput::PageLoaded {
        generation: 1,
        elapsed_ms: 1,
        result,
    };
    let first = loaded(Ok(page(messages(count), Some(cursor()))));
    let second = loaded(Err("read failed".to_owned()));
    apply_all(archive, [ArchiveInput::SearchPressed, first, second]);
}

/// How far down the viewport keyed `viewport` shows `content`, which it holds.
fn offset(rt: &Runtime<Host>, viewport: &str, content: &str) -> f32 {
    rect(rt, viewport)[1] - rect(rt, content)[1]
}

#[test]
fn the_results_and_the_form_come_back_where_their_scroll_memories_say() {
    let mut rt = showing(Extra::Valid, |archive| {
        widest_rules(archive);
        matches_loaded(archive, 100);
    });
    let viewports = [
        (LIST.scroll_key, LIST.rows_key),
        (FORM_SCROLL_KEY, FORM_KEY),
    ];
    for (viewport, _) in viewports {
        let [x, y, width, height] = rect(&rt, viewport);
        rt.wheel(x + width / 2.0, y + height / 2.0, -40.0);
        settle(&mut rt);
    }
    let before = viewports.map(|(viewport, content)| offset(&rt, viewport, content));

    deliver(&mut rt, |host, _| {
        host.away = true;
        true
    });
    deliver(&mut rt, |host, tx| {
        host.away = false;
        host.list_scroll.restore(LIST.scroll_key, tx);
        host.search_scroll.restore(FORM_SCROLL_KEY, tx);
        true
    });

    assert_eq!(before, [40.0; 2]);
    let after = viewports.map(|(viewport, content)| offset(&rt, viewport, content));
    assert_eq!(after, before);
}

/// Puts the focus in the form's field labeled `label` with a press.
fn focus_field(rt: &mut Runtime<Host>, label: &str) {
    let inside = format!("{}/", element(rt, FORM_KEY).path);
    let [x, y, width, height] = rt
        .elements()
        .into_iter()
        .find(|element| {
            element.path.starts_with(&inside) && element.label.as_deref() == Some(label)
        })
        .unwrap_or_else(|| panic!("no field labeled {label}"))
        .rect;
    rt.pointer_down(x + width / 2.0, y + height / 2.0);
    rt.pointer_up(x + width / 2.0, y + height / 2.0);
    settle(rt);
}

/// Return with no modifier.
fn return_key() -> KeyEvent {
    KeyEvent {
        key: Key::Enter,
        mods: Mods::default(),
    }
}

#[rstest]
#[case::start("Start")]
#[case::end("End")]
#[case::keywords("Keywords or pattern")]
fn return_in_a_field_of_the_form_starts_one_search(#[case] label: &str) {
    let mut rt = showing(Extra::Absent, widest_rules);
    focus_field(&mut rt, label);

    rt.key(return_key());
    for _ in 0..3 {
        rt.repeat_key(return_key());
    }
    settle(&mut rt);

    assert!(
        matches!(rt.state.effects.as_slice(), [ArchiveEffect::Search(_)]),
        "{:?}",
        rt.state.effects
    );
    assert!(has_key(&rt, "export-searching"));
}

#[test]
fn a_held_return_starts_no_search_once_the_last_one_ended() {
    let mut rt = showing(Extra::Absent, widest_rules);
    focus_field(&mut rt, "Start");
    press_key(&mut rt, Key::Enter);
    let landed = ArchiveInput::PageLoaded {
        generation: 1,
        elapsed_ms: 1,
        result: Ok(page(messages(3), None)),
    };
    deliver(&mut rt, |host, _| {
        host.archive_input(landed);
        true
    });

    rt.repeat_key(return_key());
    settle(&mut rt);

    assert_eq!(rt.state.effects.len(), 1, "{:?}", rt.state.effects);
    assert!(has_text(&rt, "3 matches"));
}

#[test]
fn return_with_another_modifier_starts_no_search() {
    let mut rt = showing(Extra::Absent, widest_rules);
    focus_field(&mut rt, "Start");

    command(&mut rt, Key::Enter);

    assert!(rt.state.effects.is_empty(), "{:?}", rt.state.effects);
}

#[test]
fn return_starts_no_search_while_a_field_has_an_issue() {
    let mut rt = showing(Extra::Absent, |archive| {
        widest_rules(archive);
        archive.form.time_end.replace_text("today");
    });
    focus_field(&mut rt, "Start");

    press_key(&mut rt, Key::Enter);

    assert!(rt.state.effects.is_empty(), "{:?}", rt.state.effects);
}

#[test]
fn return_starts_no_search_while_a_page_loads() {
    let mut rt = showing(Extra::Absent, |archive| {
        widest_rules(archive);
        apply_all(archive, [ArchiveInput::SearchPressed]);
    });
    let loading = rt.state.archive.fetch_in_flight();
    focus_field(&mut rt, "Start");

    press_key(&mut rt, Key::Enter);

    assert!(loading);
    assert!(rt.state.effects.is_empty(), "{:?}", rt.state.effects);
}

#[test]
fn clear_empties_the_form_on_screen_and_keeps_the_results() {
    let mut rt = showing(Extra::Absent, |archive| {
        widest_rules(archive);
        three_matches(archive);
    });
    let fields = ["Start", "End", "Keywords or pattern"];
    let before = fields.map(|label| has_text(&rt, label));

    press(&mut rt, "archive-clear");

    assert_eq!(before, [true; 3]);
    assert_eq!(fields.map(|label| has_text(&rt, label)), [false; 3]);
    assert!(has_text(&rt, "3 matches"));
}

#[rstest]
#[case::one(1, "1 match")]
#[case::two(2, "2 matches")]
fn the_line_over_the_results_counts_the_matches(#[case] count: usize, #[case] expected: &str) {
    let rt = showing(Extra::Absent, |archive| matches_loaded(archive, count));

    let elements = rt.elements();

    let lines: Vec<_> = elements
        .iter()
        .filter_map(|element| element.text.as_deref())
        .filter(|text| text.starts_with(char::is_numeric) && text.contains("match"))
        .collect();
    assert_eq!(lines, [expected]);
}

#[test]
fn retry_reads_the_failed_page_again_in_place_of_its_error() {
    let mut rt = showing(Extra::Absent, a_failed_second_page);
    let failed = text_visible(&rt, "Couldn't load more results");

    press(&mut rt, "retry-page");

    assert!(failed);
    assert!(!has_text(&rt, "Couldn't load more results"));
    assert!(has_text(&rt, "3 loaded"));
    assert!(
        matches!(
            rt.state.effects.as_slice(),
            [ArchiveEffect::Search(request)] if request.query.after.is_some()
        ),
        "{:?}",
        rt.state.effects
    );
}

fn no_export(_: &mut ArchiveState<TestRecord>) {}

/// Counts as wide as an export gives them.
fn wide_counts() -> ExportOutcome {
    ExportOutcome {
        exported: 1_234_567,
        skipped: 1_234_567,
        failed: 1_234_567,
        ..ExportOutcome::default()
    }
}

fn export_running(archive: &mut ArchiveState<TestRecord>) {
    let progress = ArchiveInput::BulkProgress {
        export: 1,
        counts: wide_counts(),
    };
    apply_all(archive, [ArchiveInput::BulkExportPressed, progress]);
}

fn export_ended(archive: &mut ArchiveState<TestRecord>, result: Result<ExportOutcome, String>) {
    let done = ArchiveInput::BulkDone {
        export: 1,
        elapsed_ms: 1,
        result,
    };
    apply_all(archive, [ArchiveInput::BulkExportPressed, done]);
}

fn export_with_failures(archive: &mut ArchiveState<TestRecord>) {
    let outcome = ExportOutcome {
        first_error: Some("the file could not be written; ".repeat(20)),
        ..wide_counts()
    };
    export_ended(archive, Ok(outcome));
}

/// An export stopped by an error that has no space to break a line at.
fn export_stopped(archive: &mut ArchiveState<TestRecord>) {
    export_ended(archive, Err("exports".repeat(60)));
}

fn export_canceling(archive: &mut ArchiveState<TestRecord>) {
    export_running(archive);
    apply_all(archive, [ArchiveInput::CancelBulk]);
}

fn export_complete(archive: &mut ArchiveState<TestRecord>) {
    let outcome = ExportOutcome {
        failed: 0,
        ..wide_counts()
    };
    export_ended(archive, Ok(outcome));
}

fn export_canceled(archive: &mut ArchiveState<TestRecord>) {
    let outcome = ExportOutcome {
        failed: 0,
        cancelled: true,
        ..wide_counts()
    };
    export_ended(archive, Ok(outcome));
}

fn export_canceled_with_failures(archive: &mut ArchiveState<TestRecord>) {
    let outcome = ExportOutcome {
        cancelled: true,
        ..wide_counts()
    };
    export_ended(archive, Ok(outcome));
}

/// What a screen reader hears as the bulk export moves on: the name of the bar's live region,
/// which holds nothing else that is read out.
fn announced(rt: &Runtime<Host>) -> Option<String> {
    let tree = common_gui_rune::test_harness::a11y_json(rt);
    let node = a11y_node(&tree, PHASE_KEY)?;
    let states = node["states"].as_array().unwrap();
    assert!(
        states.iter().any(|state| state == "live-polite"),
        "{states:?}"
    );
    assert!(
        node["children"].as_array().is_none_or(Vec::is_empty),
        "{node}"
    );
    node["name"].as_str().map(ToOwned::to_owned)
}

#[rstest]
#[case::at_rest(no_export, None)]
#[case::running(export_running, Some("Exporting"))]
#[case::canceling(export_canceling, Some("Canceling the export"))]
#[case::complete(export_complete, Some("Export complete"))]
#[case::canceled(export_canceled, Some("Export canceled"))]
#[case::with_failures(export_with_failures, Some("Export ended with failures"))]
#[case::canceled_with_failures(export_canceled_with_failures, Some("Export ended with failures"))]
#[case::stopped(export_stopped, Some("Export stopped"))]
fn a_screen_reader_hears_each_phase_of_the_export_and_none_of_its_counts(
    #[case] bulk: fn(&mut ArchiveState<TestRecord>),
    #[case] expected: Option<&str>,
) {
    let rt = showing(Extra::Absent, |archive| {
        three_matches(archive);
        bulk(archive);
    });

    assert_eq!(announced(&rt).as_deref(), expected);
}

#[test]
fn the_live_region_of_a_running_export_is_the_one_that_says_how_it_ended() {
    let mut rt = showing(Extra::Absent, |archive| {
        three_matches(archive);
        export_running(archive);
    });
    let running = element(&rt, PHASE_KEY).path;

    deliver(&mut rt, |host, _| {
        host.archive_input(ArchiveInput::BulkDone {
            export: 1,
            elapsed_ms: 1,
            result: Ok(ExportOutcome::default()),
        });
        true
    });

    assert_eq!(element(&rt, PHASE_KEY).path, running);
    assert_eq!(announced(&rt).as_deref(), Some("Export complete"));
}

fn open_the_inspector(rt: &mut Runtime<Host>) {
    deliver(rt, |host, _| {
        host.inspector = true;
        true
    });
}

fn scroll_the_results_to_their_end(rt: &mut Runtime<Host>) {
    let [x, y, width, height] = rect(rt, LIST.scroll_key);
    rt.wheel(x + width / 2.0, y + height / 2.0, -20_000.0);
    settle(rt);
}

#[rstest]
fn retry_at_the_end_of_the_results_takes_the_press_and_no_export_starts(
    #[values(no_export, export_running, export_with_failures)] bulk: fn(
        &mut ArchiveState<TestRecord>,
    ),
    #[values(false, true)] inspector: bool,
) {
    let mut rt = showing(Extra::Absent, |archive| {
        a_failed_page_after(archive, 100);
        bulk(archive);
    });
    if inspector {
        open_the_inspector(&mut rt);
    }
    scroll_the_results_to_their_end(&mut rt);
    let bar = rect(&rt, BAR_KEY)[1];
    let ends = [LIST.rows_key, "results-footer"].map(|key| bottom(&rt, key));

    press(&mut rt, "retry-page");

    assert!(ends.iter().all(|end| *end <= bar), "{ends:?} {bar}");
    assert!(
        matches!(
            rt.state.effects.as_slice(),
            [ArchiveEffect::Search(request)] if request.query.after.is_some()
        ),
        "{:?}",
        rt.state.effects
    );
}

#[rstest]
#[case::at_rest(no_export)]
#[case::running(export_running)]
#[case::with_failures(export_with_failures)]
#[case::stopped(export_stopped)]
fn the_bar_keeps_its_margins_and_its_parts_inside_beside_the_inspector(
    #[case] bulk: fn(&mut ArchiveState<TestRecord>),
) {
    let mut rt = showing(Extra::Absent, |archive| {
        three_matches(archive);
        bulk(archive);
    });

    open_the_inspector(&mut rt);

    let area = rect(&rt, "export-content");
    let bar = element(&rt, BAR_KEY);
    let end = |rect: [f32; 4]| rect[0] + rect[2];
    assert!(bar.rect[0] >= area[0] + SPACE_LG - CLOSE, "{:?}", bar.rect);
    assert!(end(bar.rect) <= end(area) - SPACE_LG + CLOSE, "{area:?}");
    let inside = format!("{}/", bar.path);
    for part in rt.elements() {
        if part.path.starts_with(&inside) {
            let fits = part.rect[0] >= bar.rect[0]
                && end(part.rect) <= end(bar.rect)
                && part.rect[1] >= bar.rect[1]
                && part.rect[1] + part.rect[3] <= bar.rect[1] + bar.rect[3];
            assert!(fits, "{part:?} leaves {:?}", bar.rect);
        }
    }
}

/// The rect of the bar's text that holds `needle`.
fn bar_text(rt: &Runtime<Host>, needle: &str) -> [f32; 4] {
    rt.elements()
        .into_iter()
        .find(|element| {
            element
                .text
                .as_deref()
                .is_some_and(|text| text.contains(needle))
        })
        .map(|element| element.rect)
        .unwrap()
}

#[rstest]
#[case::running(export_running, "bulk-cancel", &["Exported 1,234,567"])]
#[case::with_failures(export_with_failures, "bulk-details", &["Exported 1,234,567", "could not"])]
#[case::stopped(export_stopped, "bulk-details", &["exportsexports"])]
fn the_bars_text_takes_more_lines_beside_the_inspector_and_ends_before_the_buttons(
    #[case] bulk: fn(&mut ArchiveState<TestRecord>),
    #[case] first_button: &str,
    #[case] texts: &[&str],
) {
    let mut rt = showing(Extra::Absent, |archive| {
        three_matches(archive);
        bulk(archive);
    });
    let before: Vec<f32> = texts.iter().map(|text| bar_text(&rt, text)[3]).collect();

    open_the_inspector(&mut rt);

    let buttons = rect(&rt, first_button)[0];
    for (text, before) in texts.iter().zip(before) {
        let [x, _, width, height] = bar_text(&rt, text);
        assert!(height > before + CLOSE, "{text}: {height} from {before}");
        assert!(x + width <= buttons, "{text}: {x} {width} {buttons}");
    }
}

/// A press outside the options closes them before it reaches a button, so only the keyboard
/// starts an export while they are open.
#[test]
fn an_export_started_with_the_options_open_closes_them_for_good() {
    let mut rt = showing(Extra::Absent, three_matches);
    press(&mut rt, "bulk-options");
    let open = has_key(&rt, "bulk-options-panel");

    press_key(&mut rt, Key::Tab);
    assert!(focus_is_inside(&rt, "bulk-export"));
    press_key(&mut rt, Key::Text(" ".into()));
    let running = has_key(&rt, "bulk-cancel");
    deliver(&mut rt, |host, _| {
        host.archive_input(ArchiveInput::BulkDone {
            export: 1,
            elapsed_ms: 1,
            result: Ok(ExportOutcome::default()),
        });
        true
    });
    press(&mut rt, "bulk-done");

    assert!(open && running);
    assert!(has_key(&rt, "bulk-options"));
    assert!(!has_key(&rt, "bulk-options-panel"));
}
