use super::*;
use crate::tokens::{
    INSPECTOR_MAX, INSPECTOR_MIN, INSPECTOR_WIDTH, SIDEBAR_MAX, SIDEBAR_MIN, SIDEBAR_WIDTH,
};

fn sidebar(width: f32) -> PaneState {
    PaneState::new(SIDEBAR_WIDTH)
        .range(SIDEBAR_MIN, SIDEBAR_MAX)
        .with_width(width)
}

fn inspector(width: f32) -> PaneState {
    PaneState::new(INSPECTOR_WIDTH)
        .range(INSPECTOR_MIN, INSPECTOR_MAX)
        .with_width(width)
}

fn closed(mut pane: PaneState) -> PaneState {
    pane.set_open(false);
    pane
}

fn shown(sidebar: f32, inspector: f32) -> PaneFit {
    PaneFit {
        sidebar,
        inspector: Some(inspector),
    }
}

#[rstest::rstest]
#[case::room_for_both(1280.0, 264.0, 380.0, shown(264.0, 380.0))]
#[case::both_widest_at_the_smallest_window(960.0, 340.0, 560.0, shown(264.0, 320.0))]
#[case::the_inspector_gives_way_first(1100.0, 340.0, 560.0, shown(340.0, 384.0))]
#[case::under_the_minimums(800.0, 340.0, 560.0, shown(220.0, 320.0))]
fn both_panes_open_keep_the_content_minimum_where_the_window_allows(
    #[case] window: f32,
    #[case] sidebar_width: f32,
    #[case] inspector_width: f32,
    #[case] expected: PaneFit,
) {
    let fitted = fit(
        window,
        &sidebar(sidebar_width),
        Some(&inspector(inspector_width)),
    );

    assert_eq!(fitted, expected);
}

#[test]
fn a_fractional_window_gives_whole_points_and_keeps_the_content_minimum() {
    let window = 960.6;

    let fitted = fit(window, &sidebar(340.0), Some(&inspector(560.0)));

    let inspector_width = fitted.inspector.unwrap();
    assert_eq!(fitted.sidebar.fract(), 0.0);
    assert_eq!(inspector_width.fract(), 0.0);
    assert!(window - fitted.sidebar - inspector_width >= CONTENT_MIN);
}

#[test]
fn a_closed_sidebar_leaves_the_frame_inset_and_the_inspector_gives_the_rest() {
    let fitted = fit(940.0, &closed(sidebar(340.0)), Some(&inspector(560.0)));

    assert_eq!(fitted, shown(340.0, 556.0));
}

#[test]
fn a_closed_inspector_is_returned_as_stored_and_takes_nothing() {
    let fitted = fit(960.0, &sidebar(340.0), Some(&closed(inspector(560.0))));

    assert_eq!(fitted, shown(340.0, 560.0));
}

#[test]
fn a_section_without_an_inspector_keeps_the_sidebar() {
    let fitted = fit(960.0, &sidebar(340.0), None);

    assert_eq!(
        fitted,
        PaneFit {
            sidebar: 340.0,
            inspector: None,
        }
    );
}

#[rstest::rstest]
#[case::lowered_to_the_shown_width(Some(320.0), 320.0)]
#[case::before_the_first_layout(None, 560.0)]
fn holding_a_pane_takes_its_shown_width_when_there_is_one(
    #[case] shown: Option<f32>,
    #[case] expected: f32,
) {
    let mut pane = inspector(560.0);

    hold_shown(&mut pane, shown);

    assert_eq!(pane.width(), expected);
}
