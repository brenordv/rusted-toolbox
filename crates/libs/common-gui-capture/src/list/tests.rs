use super::*;
use crate::inspector::InspectorState;
use crate::test_records::{TestRecord, captured};
use common_cli::test_log::LogCapture;
use rstest::rstest;

struct Fixture {
    list: LiveList<TestRecord>,
    inspector: InspectorState<TestRecord>,
}

fn fixture() -> Fixture {
    Fixture {
        list: LiveList::new(),
        inspector: InspectorState::default(),
    }
}

impl Fixture {
    fn arrive(&mut self, bodies: &[&str]) {
        let start = self.list.rows.displayed().len() + self.list.rows.incoming_len();
        for (offset, body) in bodies.iter().enumerate() {
            self.list
                .push(captured("0", (start + offset) as i64, body), Some(1));
        }
    }

    fn arrive_and_flush(&mut self, bodies: &[&str]) {
        self.arrive(bodies);
        self.list.flush();
    }

    fn select(&mut self, row_key: &str) {
        let selected = self.list.selection(row_key).unwrap();
        self.inspector.select(selected);
    }

    fn step(&mut self, step: Step) {
        let target = self.list.step(step, self.inspector.selected.as_ref());
        self.inspector.select(target.unwrap());
    }

    fn selected_key(&self) -> &str {
        &self.inspector.selected.as_ref().unwrap().key_str
    }

    fn search(&mut self, text: &str, regex: bool) -> ListOutcome<TestRecord> {
        self.list.search_edit = TextEdit::new(text);
        self.list.search_regex = regex;
        self.list.search_edited()
    }

    fn visible(&self) -> Vec<u64> {
        match &self.list.search {
            SearchState::Active { visible, .. } => visible.clone(),
            SearchState::Off => panic!("the search is off"),
        }
    }
}

fn rebuild_request(out: ListOutcome<TestRecord>) -> RebuildRequest<TestRecord> {
    out.rebuilds.into_iter().next().expect("a rebuild")
}

fn landed(request: &RebuildRequest<TestRecord>) -> Rebuilt {
    let matches = request
        .rows
        .iter()
        .filter(|(_, message)| request.matcher.matches(message.as_ref()))
        .map(|(index, _)| *index)
        .collect();
    Rebuilt {
        generation: request.current,
        matcher: request.matcher.clone(),
        result: Ok(matches),
        upto: request.upto,
        follow_up: request.follow_up,
        scanned: request.rows.len(),
        elapsed_ms: 0,
    }
}

#[test]
fn arrived_rows_wait_for_a_flush_that_lands_them_without_motion() {
    let mut f = fixture();
    f.arrive(&["a", "b"]);

    let out = f.list.flush();
    let empty = f.list.flush();

    assert!(out.changed && out.rows_landed);
    assert_eq!(f.list.rows.displayed().len(), 2);
    assert!(!empty.changed && !empty.rows_landed);
}

#[test]
fn a_selection_keeps_its_message_after_its_row_is_evicted() {
    let mut f = fixture();
    f.list.rows = RowBuffer::with_caps(2, usize::MAX);
    f.arrive_and_flush(&["first", "second"]);
    f.select("p0-s0");

    f.arrive_and_flush(&["third"]);

    assert!(f.list.rows.by_key("p0-s0").is_none());
    assert_eq!(f.inspector.selected.as_ref().unwrap().message.body, "first");
    assert!(f.inspector.pane.is_open());
}

#[test]
fn a_pressed_row_that_left_the_list_selects_nothing() {
    let mut f = fixture();
    f.arrive_and_flush(&["a"]);

    assert!(f.list.selection("p0-s9").is_none());
}

#[test]
fn a_search_edit_snapshots_the_displayed_rows_up_to_the_last_one() {
    let mut f = fixture();
    f.arrive_and_flush(&["bacon", "eggs"]);
    f.arrive(&["late bacon"]);

    let request = rebuild_request(f.search("bacon", false));

    assert_eq!(request.rows.len(), 2);
    assert_eq!(request.upto, Some(1));
    assert_eq!(f.list.search.rebuilding(), Some(request.current));
}

#[test]
fn a_landed_search_shows_matches_including_rows_that_arrived_meanwhile() {
    let mut f = fixture();
    f.arrive_and_flush(&["bacon", "eggs"]);
    let request = rebuild_request(f.search("bacon", false));
    f.arrive_and_flush(&["late bacon", "late eggs"]);
    let epoch = f.list.rows.epoch;

    let out = f.list.rebuilt(landed(&request));

    assert!(out.changed);
    assert_eq!(f.visible(), [0, 2]);
    assert_eq!(f.list.len(), 2);
    assert!(f.list.rows.epoch > epoch);
}

#[test]
fn an_invalid_edit_leaves_the_pending_rebuild_to_land() {
    let mut f = fixture();
    f.arrive_and_flush(&["order-1", "eggs"]);
    let request = rebuild_request(f.search("order", true));
    let generation = f.list.generation.load(Ordering::Acquire);

    let invalid = f.search("order-(", true);
    f.list.rebuilt(landed(&request));

    assert!(invalid.rebuilds.is_empty());
    assert!(f.list.search_error.is_some());
    assert_eq!(f.list.generation.load(Ordering::Acquire), generation);
    assert_eq!(f.visible(), [0]);
    assert_eq!(f.list.search.rebuilding(), None);
}

#[test]
fn escape_during_a_rebuild_keeps_the_filter_off_when_the_result_lands() {
    let mut f = fixture();
    f.arrive_and_flush(&["bacon", "eggs"]);
    let request = rebuild_request(f.search("bacon", false));

    f.list.search_cleared();
    let out = f.list.rebuilt(landed(&request));

    assert!(!out.changed);
    assert!(matches!(f.list.search, SearchState::Off));
    assert_eq!(f.list.len(), 2);
}

#[test]
fn a_result_from_before_a_new_session_is_dropped() {
    let mut f = fixture();
    f.arrive_and_flush(&["bacon"]);
    let request = rebuild_request(f.search("bacon", false));

    f.list.restart();
    f.arrive_and_flush(&["bacon"]);
    rebuild_request(f.search("bacon", false));
    let out = f.list.rebuilt(landed(&request));

    assert!(!out.changed);
    assert!(f.list.search.rebuilding().is_some());
}

#[test]
fn a_flush_with_too_many_bytes_for_the_ui_thread_starts_a_rebuild() {
    let mut f = fixture();
    f.arrive_and_flush(&["bacon"]);
    let request = rebuild_request(f.search("bacon", false));
    f.list.rebuilt(landed(&request));
    let big = "bacon".repeat(UI_MATCH_BYTES / 5 + 1);

    f.arrive(&[&big]);
    let out = f.list.flush();

    let follow = rebuild_request(out);
    assert_eq!(follow.rows.len(), 2);
    assert_eq!(follow.upto, Some(1));
}

#[test]
fn a_small_flush_matches_new_rows_on_the_spot() {
    let mut f = fixture();
    f.arrive_and_flush(&["bacon"]);
    let request = rebuild_request(f.search("bacon", false));
    f.list.rebuilt(landed(&request));

    f.arrive_and_flush(&["eggs", "bacon again"]);

    assert_eq!(f.visible(), [0, 2]);
}

#[test]
fn the_regex_toggle_starts_a_new_rebuild() {
    let mut f = fixture();
    f.arrive_and_flush(&["order-7"]);
    f.search("order-\\d", false);

    let out = f.search("order-\\d", true);

    assert!(matches!(rebuild_request(out).matcher, Matcher::Regex(_)));
}

#[test]
fn moving_the_selection_walks_the_list_and_stops_at_its_ends() {
    let mut f = fixture();
    f.arrive_and_flush(&["a", "b", "c"]);

    f.step(Step::Up);
    let first = f.selected_key().to_owned();
    f.step(Step::Up);
    f.step(Step::First);
    f.step(Step::Up);
    let top = f.selected_key().to_owned();
    f.inspector.clear_selection();

    assert_eq!(first, "p0-s2");
    assert_eq!(top, "p0-s0");
    assert!(f.inspector.selected.is_none());
    assert!(!f.inspector.pane.is_open());
}

#[rstest]
#[case::up(Step::Up)]
#[case::down(Step::Down)]
#[case::first(Step::First)]
#[case::last(Step::Last)]
fn a_step_in_an_empty_list_selects_nothing(#[case] step: Step) {
    assert!(fixture().list.step(step, None).is_none());
}

#[test]
fn arrivals_out_of_view_grow_the_pill_until_the_bottom_is_reached() {
    let mut f = fixture();
    f.arrive_and_flush(&["a", "b", "c"]);
    f.list.visible_rows(1, 3);

    f.arrive_and_flush(&["d", "e"]);
    f.list.tick();
    let shows = f.list.tail.pill_shows();
    let flipped = f.list.visible_rows(5, 5);

    assert!(shows);
    assert_eq!(f.list.tail.shown_unseen, 0);
    assert!(flipped);
}

#[test]
fn the_pill_waits_for_two_rows_from_the_bottom() {
    let mut f = fixture();
    f.arrive_and_flush(&["a", "b"]);
    f.list.visible_rows(1, 2);
    f.arrive_and_flush(&["c"]);
    f.list.tick();

    f.list.visible_rows(1, 3);
    assert!(f.list.tail.pill_shows());
    f.list.visible_rows(2, 3);
    assert!(!f.list.tail.pill_shows());
}

#[test]
fn a_tick_with_no_new_arrivals_changes_nothing() {
    let mut f = fixture();
    f.arrive_and_flush(&["a", "b", "c"]);
    f.list.visible_rows(1, 3);
    f.arrive_and_flush(&["d"]);

    let first = f.list.tick();
    let second = f.list.tick();

    assert!(first);
    assert!(!second);
    assert_eq!(f.list.tail.shown_unseen, 1);
}

#[test]
fn starting_and_clearing_a_search_each_move_the_epoch() {
    let mut f = fixture();
    f.arrive_and_flush(&["bacon"]);
    let before = f.list.rows.epoch;

    f.search("bacon", false);
    let started = f.list.rows.epoch;
    f.list.search_cleared();

    assert!(started > before);
    assert!(f.list.rows.epoch > started);
}

#[test]
fn a_failed_rebuild_shows_every_row_and_says_why() {
    let mut f = fixture();
    f.arrive_and_flush(&["bacon", "eggs"]);
    let request = rebuild_request(f.search("bacon", false));

    let out = f.list.rebuilt(Rebuilt {
        result: Err("boom".to_owned()),
        ..landed(&request)
    });

    assert!(out.changed);
    assert!(matches!(f.list.search, SearchState::Off));
    assert_eq!(f.list.len(), 2);
    assert!(matches!(out.toasts.as_slice(), [(ToastKind::Danger, _)]));
    assert!(f.list.search_error.is_none());
}

#[test]
fn the_list_is_a_row_source_over_the_displayed_or_matching_rows() {
    let mut f = fixture();
    f.arrive_and_flush(&["bacon", "eggs"]);

    assert_eq!(RowSource::count(&f.list), 2);
    assert_eq!(RowSource::row(&f.list, 1).unwrap().key_str, "p0-s1");
    assert_eq!(RowSource::epoch(&f.list), f.list.rows.epoch);
}

#[test]
fn a_restart_empties_the_list_and_moves_the_same_generation_counter_on() {
    let mut f = fixture();
    let counter = Arc::clone(f.list.generation());
    f.arrive_and_flush(&["bacon", "eggs"]);
    f.search("(", true);
    f.search("bacon", false);
    f.list.search_regex = true;
    let before = counter.load(Ordering::Acquire);

    f.list.restart();

    assert!(Arc::ptr_eq(&counter, f.list.generation()));
    assert!(counter.load(Ordering::Acquire) > before);
    assert!(f.list.is_empty());
    assert!(matches!(f.list.search(), SearchState::Off));
    assert!(f.list.search_edit.text.is_empty());
    assert!(!f.list.search_regex && f.list.search_error.is_none());
}

#[test]
fn an_ended_list_is_empty_and_says_once_what_its_session_evicted() {
    let logs = LogCapture::start();
    let mut f = fixture();
    f.list.rows = RowBuffer::with_caps(2, usize::MAX);
    f.arrive_and_flush(&["bacon", "eggs", "more bacon"]);
    let request = rebuild_request(f.search("bacon", false));
    f.list.visible_rows(1, 2);
    f.arrive_and_flush(&["late"]);

    f.list.end(Some(7));
    let late = f.list.rebuilt(landed(&request));

    assert!(f.list.rows().displayed().is_empty());
    assert!(matches!(f.list.search(), SearchState::Off));
    assert!(f.list.search_edit.text.is_empty());
    assert_eq!(*f.list.tail(), TailState::default());
    assert!(!late.changed);
    let closed = logs.at("INFO", "the read list closed with the session");
    assert_eq!(closed.len(), 1, "{closed:?}");
    assert!(closed[0].contains("session=Some(7)"), "{closed:?}");
    assert!(closed[0].contains("rows_evicted=2"), "{closed:?}");
}

#[test]
fn the_first_eviction_of_each_session_is_logged_once() {
    let logs = LogCapture::start();
    let mut f = fixture();
    f.list.rows = RowBuffer::with_caps(1, usize::MAX);
    f.arrive(&["a", "b", "c"]);
    let first = logs.at("INFO", "the read list is full").len();

    f.list.restart();
    f.list.rows = RowBuffer::with_caps(1, usize::MAX);
    f.arrive(&["a", "b", "c"]);

    let all = logs.at("INFO", "the read list is full");
    assert_eq!(first, 1);
    assert_eq!(all.len(), 2, "{all:?}");
    assert!(all[0].contains("trigger=\"rows\""), "{all:?}");
}
