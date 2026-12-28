use super::*;
use rstest::rstest;
use rune_kit::{ToastStackState, ToastTimer};

mod view_tests;

fn danger(n: &mut Notices, text: &str) {
    n.toast(ToastKind::Danger, text.to_owned());
}

fn info(n: &mut Notices, text: &str) {
    n.toast(ToastKind::Info, text.to_owned());
}

/// Three danger cards, oldest first: a, b, c.
fn three() -> Notices {
    let mut n = Notices::default();
    for text in ["a", "b", "c"] {
        danger(&mut n, text);
    }
    n
}

fn texts(n: &Notices) -> Vec<&str> {
    n.toasts()
        .entries()
        .iter()
        .map(|entry| entry.options.text.as_str())
        .collect()
}

fn id_of(n: &Notices, text: &str) -> u64 {
    n.toasts()
        .entries()
        .iter()
        .find(|entry| entry.options.text == text)
        .map(|entry| entry.id)
        .unwrap()
}

fn open_details(n: &mut Notices, toast: Option<u64>) {
    n.show_details("Error details".to_owned(), "whole text", toast);
}

#[test]
fn an_info_toast_is_timed_and_a_danger_toast_stays() {
    let mut n = Notices::default();

    info(&mut n, "done");
    danger(&mut n, "broken");

    let timers: Vec<ToastTimer> = n.toasts().entries().iter().map(|e| e.timer).collect();
    assert_eq!(
        timers,
        [
            ToastTimer::Running {
                due: INFO_TOAST_SECS
            },
            ToastTimer::Forever
        ]
    );
}

#[test]
fn an_info_toast_closes_on_its_sixth_tick() {
    let mut n = Notices::default();
    info(&mut n, "done");

    let closed: Vec<bool> = (0..6).map(|_| n.tick_toasts()).collect();

    assert_eq!(closed, [false, false, false, false, false, true]);
    assert!(n.toasts().entries().is_empty());
}

#[test]
fn a_repeat_rings_the_front_card_with_a_new_ring_each_time() {
    let mut n = Notices::default();
    danger(&mut n, "broken");

    danger(&mut n, "broken");
    let first = n.toasts().front().unwrap().options.pulse;
    danger(&mut n, "broken");
    let second = n.toasts().front().unwrap().options.pulse;

    assert_eq!(texts(&n), ["broken"]);
    assert_eq!((first, second), (Some(1), Some(2)));
}

#[test]
fn a_copy_further_back_moves_to_the_front() {
    let mut n = three();

    danger(&mut n, "a");

    assert_eq!(texts(&n), ["b", "c", "a"]);
}

#[test]
fn past_the_cap_the_oldest_leaves() {
    let mut n = three();

    danger(&mut n, "d");

    assert_eq!(n.toasts().entries().len(), MAX_TOASTS);
    assert_eq!(texts(&n), ["b", "c", "d"]);
}

#[test]
fn kinds_and_titles_keep_the_same_text_apart() {
    let mut n = Notices::default();

    info(&mut n, "same");
    danger(&mut n, "same");
    n.toast_titled(ToastKind::Info, Some("Saved"), "same".to_owned());

    let faces: Vec<_> = n
        .toasts()
        .entries()
        .iter()
        .map(|entry| (entry.options.kind, entry.options.title))
        .collect();
    assert_eq!(
        faces,
        [
            (ToastKind::Info, None),
            (ToastKind::Danger, None),
            (ToastKind::Info, Some("Saved"))
        ]
    );
}

#[test]
fn a_dismissed_card_leaves_and_an_absent_one_is_refused() {
    let mut n = three();
    let b = id_of(&n, "b");

    let gone = n.toast_input(ToastInput::Dismiss(b), false);
    let absent = n.toast_input(ToastInput::Dismiss(b), false);

    assert!(gone);
    assert!(!absent);
    assert_eq!(texts(&n), ["a", "c"]);
}

#[test]
fn a_card_does_not_close_while_the_details_are_open() {
    let mut n = three();
    let b = id_of(&n, "b");
    open_details(&mut n, None);

    let dismissed = n.toast_input(ToastInput::Dismiss(b), false);

    assert!(!dismissed);
    assert_eq!(texts(&n), ["a", "b", "c"]);
}

#[rstest]
#[case::pointer(ToastInput::Pointer(true))]
#[case::hotkey(ToastInput::Hotkey)]
fn the_stack_fans_out_and_escape_folds_it(#[case] open: ToastInput) {
    let mut n = three();

    let opened = n.toast_input(open, false);
    let fanned = n.toasts().stack();
    let folded = n.toast_input(ToastInput::Escape, false);
    let folded_again = n.toast_input(ToastInput::Escape, false);

    assert_eq!((opened, folded, folded_again), (true, true, false));
    assert_eq!(fanned, ToastStackState::Expanded);
    assert_eq!(n.toasts().stack(), ToastStackState::Collapsed);
}

#[rstest]
#[case::pointer_with_the_window_closed(three(), ToastInput::Pointer(true), true)]
#[case::hotkey_with_the_window_closed(three(), ToastInput::Hotkey, true)]
#[case::pointer_with_no_toast(Notices::default(), ToastInput::Pointer(true), false)]
#[case::hotkey_with_no_toast(Notices::default(), ToastInput::Hotkey, false)]
fn nothing_fans_out_with_the_window_closed_or_no_toast(
    #[case] mut n: Notices,
    #[case] open: ToastInput,
    #[case] window_closed: bool,
) {
    let changed = n.toast_input(open, window_closed);

    assert!(!changed);
    assert_eq!(n.toasts().stack(), ToastStackState::Collapsed);
}

#[test]
fn open_details_refuse_the_hotkey_and_the_pointer_leaving() {
    let mut n = three();
    n.toast_input(ToastInput::Pointer(true), false);
    open_details(&mut n, None);

    let hotkey = n.toast_input(ToastInput::Hotkey, false);
    let left = n.toast_input(ToastInput::Pointer(false), false);
    let while_open = n.toasts().stack();
    n.close_details();
    let left_after = n.toast_input(ToastInput::Pointer(false), false);

    assert_eq!((hotkey, left, left_after), (false, false, true));
    assert_eq!(while_open, ToastStackState::Expanded);
}

#[test]
fn folding_folds_a_fanned_out_stack() {
    let mut n = three();
    n.toast_input(ToastInput::Pointer(true), false);

    n.fold_toasts();

    assert_eq!(n.toasts().stack(), ToastStackState::Collapsed);
}

#[test]
fn the_hold_stops_the_clock_and_queues_until_settle_shows_the_queue_in_order() {
    let mut n = three();
    let c = id_of(&n, "c");
    open_details(&mut n, Some(c));
    let clock = n.toast_clock();

    n.toast_titled(ToastKind::Info, Some("Saved"), "x".to_owned());
    danger(&mut n, "y");
    let ticked = n.tick_toasts();
    let held = (texts(&n).join(","), n.held_toasts(), n.toast_hold());
    let before = n.mark();
    let settled_under_hold = n.settle(before);
    n.close_details();
    let settled = n.settle(before);

    assert_eq!(held, ("a,b,c".to_owned(), 2, Some(c)));
    assert!(!ticked);
    assert_eq!(n.toast_clock(), clock);
    assert!(!settled_under_hold);
    assert!(settled);
    assert_eq!(texts(&n), ["c", "x", "y"]);
    assert_eq!(n.toasts().entries()[1].options.title, Some("Saved"));
    assert_eq!(n.held_toasts(), 0);
}

#[test]
fn settle_reports_an_arrival_and_a_ring_and_nothing_else() {
    let mut n = Notices::default();

    let empty = n.mark();
    let nothing = n.settle(empty);
    danger(&mut n, "a");
    let arrived = n.settle(empty);
    let shown = n.mark();
    danger(&mut n, "a");
    let rang = n.settle(shown);

    assert_eq!((nothing, arrived, rang), (false, true, true));
}

#[rstest]
#[case::another_card(true)]
#[case::no_card(false)]
fn details_shown_over_open_ones_keep_the_first_card(#[case] names_another: bool) {
    let mut n = three();
    let (a, b) = (id_of(&n, "a"), id_of(&n, "b"));
    open_details(&mut n, Some(a));

    open_details(&mut n, names_another.then_some(b));

    assert_eq!(n.toast_hold(), Some(a));
}

#[test]
fn details_naming_a_card_that_left_hold_nothing() {
    let mut n = Notices::default();

    open_details(&mut n, Some(42));
    danger(&mut n, "broken");

    assert_eq!(n.toast_hold(), None);
    assert_eq!(texts(&n), ["broken"]);
}

#[test]
fn details_keep_line_breaks_and_map_what_a_line_cannot_show() {
    let mut n = Notices::default();

    n.show_details(
        "Failed".to_owned(),
        "first\u{202E} line\r\nsecond\tline",
        None,
    );

    assert_eq!(
        n.details(),
        Some(&ErrorDetails {
            title: "Failed".to_owned(),
            text: "first  line\nsecond line".to_owned(),
            copied_until: None,
            toast: None,
        })
    );
}

#[test]
fn closing_the_details_says_whether_any_were_open() {
    let mut n = Notices::default();
    open_details(&mut n, None);

    let first = n.close_details();
    let second = n.close_details();

    assert_eq!((first, second), (true, false));
    assert_eq!(n.details(), None);
}

#[test]
fn a_copy_with_no_details_open_changes_nothing() {
    let mut n = Notices::default();

    let copied = n.details_copied(Utc::now());
    let ticked = n.tick_details(Utc::now());

    assert_eq!((copied, ticked), (false, false));
    assert_eq!(n.details(), None);
}

#[test]
fn copied_ends_at_its_time_and_not_a_millisecond_before() {
    let mut n = Notices::default();
    open_details(&mut n, None);
    let at = Utc::now();

    let copied = n.details_copied(at);
    let early = n.tick_details(at + FEEDBACK_FOR - TimeDelta::milliseconds(1));
    let still = n.details().unwrap().copied_until;
    let due = n.tick_details(at + FEEDBACK_FOR);

    assert_eq!((copied, early, due), (true, false, true));
    assert_eq!(still, Some(at + FEEDBACK_FOR));
    assert_eq!(n.details().unwrap().copied_until, None);
}
