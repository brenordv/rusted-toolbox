use super::sidebar::{ACTIONS_KEY, EDGE_KEY, FORM_KEY, FORM_SCROLL_KEY};
use super::*;
use crate::archive::{ArchiveContext, ArchiveEffect};
use crate::inspector::{FeedbackKind, InspectorInput, InspectorState};
use crate::list::{RowSource, RowSummary, Step, TailState};
use crate::rules::{RulesSpec, TextMode, TimeMode};
use crate::test_records::TestRecord;
use crate::views::list::{ListHost, preview_column, time_column};
use crate::views::test_support::children_of;
use common_gui_rune::Ds;
use common_gui_rune::notices::Notices;
use common_gui_rune::test_harness::{
    bottom, element, has_key, has_text, is_disabled, press, rect, runtime_at, settle, text_visible,
};
use common_gui_rune::tokens::{SIDEBAR_WIDTH, SPACE_MD, TOOLBAR_HEIGHT, WORKSPACE_MIN};
use rune::{Cx, Runtime, el};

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
}

/// An app that is an archive section at the smallest window: a toolbar's band over the sidebar
/// and the results.
struct Host {
    ds: Ds,
    notices: Notices,
    archive: ArchiveState<TestRecord>,
    paths: DataPaths,
    extra: Extra,
    effects: Vec<ArchiveEffect<TestRecord, ()>>,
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
        match (&input, self.extra) {
            (ArchiveInput::SearchPressed, Extra::Invalid) => return,
            (_, Extra::Absent | Extra::Valid | Extra::Invalid) => {}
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
}

fn view(host: &Host, cx: &mut Cx<Host>) -> El {
    let k = host.ds.kit(true);
    let mut layer = Vec::new();
    let field = || el().key(EXTRA_KEY).w_full().h(EXTRA_HEIGHT);
    let extra = match host.extra {
        Extra::Absent => None,
        Extra::Valid => Some(field()),
        Extra::Invalid => Some(field().child(parts::issue(k, EXTRA_ISSUE))),
    };
    let extra_ok = host.extra != Extra::Invalid;
    let sidebar = export_sidebar(host, cx, k, &mut layer, &WORDS, extra, extra_ok);
    let content = export_content(host, k, true, &mut layer, &LIST, &WORDS);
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
        );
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
        effects: Vec::new(),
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
