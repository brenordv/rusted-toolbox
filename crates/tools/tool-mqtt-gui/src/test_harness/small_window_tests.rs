//! What stays readable and free to press where room is short: the sheet's footer under toasts, the
//! list's columns beside the inspector, and counts of many digits in the statistics tiles.

use super::scenes::{inspecting, long_error, save_failed};
use super::worst_cases::counts;
use super::{Harness, shared};
use crate::state::Input;
use crate::views::{CONNECT_KEY, SAVE_PROFILE_KEY};
use common_gui_rune::notices::ToastInput;
use common_gui_rune::tokens::{WORKSPACE_MIN, WORKSPACE_SIZE};
use rstest::rstest;

/// The sheet after three saves that each failed with a long reason, with a toast for each.
fn three_failed_saves(size: (f32, f32)) -> Harness {
    let mut h = save_failed(size);
    for nth in 2..=3 {
        h.deliver(Input::SavePressed);
        h.deliver(Input::ConfigSaved(Err(format!("{nth}: {}", long_error()))));
    }
    assert_eq!(h.state().notices().toasts().entries().len(), 3);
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

    let stack = shared::rect(&h.rt, "toast-stack");
    let under: Vec<_> = ["cancel", SAVE_PROFILE_KEY, CONNECT_KEY]
        .into_iter()
        .filter(|key| shared::overlap(stack, shared::rect(&h.rt, key)))
        .collect();

    assert_eq!(
        h.state().notices().toasts().stack().expanded(),
        fanned_out,
        "{stack:?}"
    );
    assert!(under.is_empty(), "{under:?} under {stack:?}");
    assert!(shared::inside_window(stack, size), "{stack:?}");
}

#[rstest]
#[case::smallest(WORKSPACE_MIN, false)]
#[case::default_size(WORKSPACE_SIZE, true)]
fn beside_the_inspector_the_list_shows_a_preview_only_where_it_can_be_read(
    #[case] size: (f32, f32),
    #[case] shows: bool,
) {
    let h = inspecting(size);

    assert_eq!(h.has_text("Preview"), shows);
    assert!(h.has_key("read-inspector-scroll"));
}

#[test]
fn counts_of_nine_digits_fit_their_tiles_at_the_smallest_window() {
    let h = counts(WORKSPACE_MIN, 395_061_692);

    for tile in [
        "stat-received",
        "stat-stored",
        "stat-filtered",
        "stat-ui-dropped",
    ] {
        let past = shared::texts_past_the_right_edge(&h.rt, tile);
        assert_eq!(past, Vec::<String>::new(), "{tile}");
    }
}

#[test]
fn a_short_count_reads_whole_in_the_name_and_the_tooltip_of_its_tile() {
    let mut h = counts(WORKSPACE_SIZE, 395_061_692);

    let names = ["stat-received", "stat-stored", "stat-ui-dropped"].map(|tile| h.name_of(tile));
    let stored = shared::tooltip_of(&mut h.rt, "stat-stored").map(|(text, _)| text);
    let dropped = shared::tooltip_of(&mut h.rt, "stat-ui-dropped").map(|(text, _)| text);

    assert_eq!(
        names.map(Option::unwrap),
        [
            "Received 395,061,692",
            "Stored 395,061,692",
            "UI dropped 395,061,692"
        ]
    );
    assert_eq!(stored.as_deref(), Some("395,061,692"));
    let dropped = dropped.unwrap();
    assert!(
        dropped.starts_with("395,061,692. Messages the window missed"),
        "{dropped}"
    );
}
