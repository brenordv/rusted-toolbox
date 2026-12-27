//! What stays readable and free to press where room is short: the sheet's footer under toasts, the
//! list's columns beside the inspector, and the counts in the statistics tiles.

use super::sweep_tests::{export_selected, orders_form, read_selected};
use super::worst_cases::{long_save_failure, long_text};
use super::{Harness, inside_window, rect};
use crate::state::Input;
use common_capture::stats::StatsSnapshot;
use common_gui_rune::notices::ToastInput;
use common_gui_rune::test_harness::{number_color, overlap, texts_past_the_right_edge, tooltip_of};
use common_gui_rune::tokens::{WORKSPACE_MIN, WORKSPACE_SIZE};
use rstest::rstest;

/// The sheet after three saves that each failed with a long reason, with a toast for each.
fn three_failed_saves(size: (f32, f32)) -> Harness {
    let mut h = long_save_failure(size);
    for nth in 2..=3 {
        h.deliver(Input::ConfigSaved(Err(format!("{nth}: {}", long_text()))));
    }
    assert_eq!(h.state().toasts().entries().len(), 3);
    h
}

#[rstest]
fn toasts_leave_the_buttons_of_the_sheet_free(
    #[values(WORKSPACE_MIN, WORKSPACE_SIZE)] size: (f32, f32),
    #[values(false, true)] fanned_out: bool,
) {
    let mut h = three_failed_saves(size);
    if fanned_out {
        h.deliver(Input::Toast(ToastInput::Hotkey));
    }

    let stack = rect(&h.rt, "toast-stack");
    let under: Vec<_> = ["cancel", "save-config", "sheet-connect"]
        .into_iter()
        .filter(|key| overlap(stack, rect(&h.rt, key)))
        .collect();

    assert_eq!(
        h.state().toasts().stack().expanded(),
        fanned_out,
        "{stack:?}"
    );
    assert!(under.is_empty(), "{under:?} under {stack:?}");
    assert!(inside_window(stack, size), "{stack:?}");
}

#[rstest]
#[case::read_smallest(read_selected, WORKSPACE_MIN, false)]
#[case::read_default_size(read_selected, WORKSPACE_SIZE, true)]
#[case::export_smallest(export_selected, WORKSPACE_MIN, false)]
#[case::export_default_size(export_selected, WORKSPACE_SIZE, true)]
fn beside_the_inspector_the_list_shows_a_preview_only_where_it_can_be_read(
    #[case] build: fn((f32, f32)) -> Harness,
    #[case] size: (f32, f32),
    #[case] shows: bool,
) {
    let h = build(size);

    assert_eq!(h.has_text("Preview"), shows);
    assert!(h.has_key("inspector"));
}

#[test]
fn the_preview_leaves_and_comes_back_as_the_window_is_resized() {
    let mut h = read_selected(WORKSPACE_SIZE);

    let shows = [WORKSPACE_MIN, WORKSPACE_SIZE].map(|size| {
        h.resize(size);
        h.has_text("Preview")
    });

    assert_eq!(shows, [false, true]);
}

/// A connected window whose tiles each count `n` events.
fn counts(size: (f32, f32), n: u64) -> Harness {
    let mut h = Harness::new(orders_form(), size);
    let (session, _) = h.start_session(4);
    let stats = StatsSnapshot {
        received: n,
        stored: n,
        duplicated: n,
        filtered_out: n,
        ui_dropped: n,
        ..StatsSnapshot::default()
    };
    h.capture(session, Vec::new(), Some(stats));
    h.tick();
    h
}

#[test]
fn counts_of_nine_digits_fit_their_tiles_at_the_smallest_window() {
    let h = counts(WORKSPACE_MIN, 395_061_692);

    for tile in [
        "stat-received",
        "stat-stored",
        "stat-duplicated",
        "stat-filtered",
        "stat-ui-dropped",
    ] {
        let past = texts_past_the_right_edge(&h.rt, tile);
        assert_eq!(past, Vec::<String>::new(), "{tile}");
    }
}

#[test]
fn a_window_that_skipped_no_rows_has_no_tile_for_them() {
    let h = counts(WORKSPACE_SIZE, 0);

    assert!(h.has_key("stat-received"));
    assert!(!h.has_key("stat-ui-dropped"));
}

#[test]
fn the_count_of_skipped_rows_has_the_warning_color() {
    let h = counts(WORKSPACE_SIZE, 1);

    let color = number_color(&h.rt, "stat-ui-dropped-value");

    assert_eq!(color, h.state().theme.kit(true).c.warning.fg);
}

#[test]
fn a_short_count_reads_whole_in_the_tooltip_of_its_tile() {
    let mut h = counts(WORKSPACE_SIZE, 395_061_692);

    let received = h.label_of("stat-received");
    let stored = tooltip_of(&mut h.rt, "stat-stored").map(|(text, _)| text);
    let dropped = tooltip_of(&mut h.rt, "stat-ui-dropped").map(|(text, _)| text);

    assert_eq!(received.as_deref(), Some("Received 395,061,692"));
    assert_eq!(stored.as_deref(), Some("395,061,692"));
    let dropped = dropped.unwrap();
    assert!(
        dropped.starts_with("395,061,692. The list skipped some messages"),
        "{dropped}"
    );
}
