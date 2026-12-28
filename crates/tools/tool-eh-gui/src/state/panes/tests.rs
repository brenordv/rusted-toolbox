use super::*;
use crate::form::ConnectForm;
use crate::state::Section;
use common_cli::app_logger::FileLogging;
use common_gui_rune::tokens::{INSPECTOR_MAX, INSPECTOR_MIN, SIDEBAR_MAX, SIDEBAR_WIDTH};

/// The Read section at a 960 pt window with the sidebar and both inspectors open at their
/// widest.
fn widest_at_the_smallest_window() -> AppState {
    let mut s = AppState::new(None, ConnectForm::default(), None, FileLogging::Off);
    s.window_width = Some(960.0);
    s.sidebar.set_width(SIDEBAR_MAX);
    for pane in [&mut s.read.inspector.pane, &mut s.archive.inspector.pane] {
        pane.set_width(INSPECTOR_MAX);
        pane.set_open(true);
    }
    s
}

#[test]
fn holding_an_inspector_lowers_it_to_its_shown_width_and_leaves_the_sidebar() {
    let mut s = widest_at_the_smallest_window();

    let held = s.held_pane(Pane::Inspector(ListSection::Read)).width();

    assert_eq!(held, INSPECTOR_MIN);
    assert_eq!(s.sidebar.width(), SIDEBAR_MAX);
}

#[test]
fn holding_the_sidebar_lowers_it_to_its_shown_width_and_leaves_the_inspector() {
    let mut s = widest_at_the_smallest_window();

    let held = s.held_pane(Pane::Sidebar).width();

    assert_eq!(held, SIDEBAR_WIDTH);
    assert_eq!(s.read.inspector.pane.width(), INSPECTOR_MAX);
}

#[test]
fn holding_the_export_inspector_fits_it_against_its_own_section() {
    let mut s = widest_at_the_smallest_window();
    s.archive.inspector.pane.set_width(400.0);
    s.read.inspector.pane.set_open(false);

    let held = s.held_pane(Pane::Inspector(ListSection::Export)).width();

    assert_eq!(held, INSPECTOR_MIN);
}

#[test]
fn holding_a_pane_before_the_first_layout_leaves_it_as_stored() {
    let mut s = widest_at_the_smallest_window();
    s.window_width = None;

    let held = s.held_pane(Pane::Sidebar).width();

    assert_eq!(held, SIDEBAR_MAX);
}

#[test]
fn holding_a_closed_inspector_leaves_it_as_stored() {
    let mut s = widest_at_the_smallest_window();
    s.read.inspector.pane.set_open(false);
    s.archive.inspector.pane.set_open(false);
    s.window_width = Some(700.0);

    let held = s.held_pane(Pane::Inspector(ListSection::Read)).width();

    assert_eq!(held, INSPECTOR_MAX);
}

#[test]
fn holding_the_sidebar_in_the_send_section_keeps_it_as_stored() {
    let mut s = widest_at_the_smallest_window();
    s.section = Section::Send;

    let held = s.held_pane(Pane::Sidebar).width();

    assert_eq!(held, SIDEBAR_MAX);
}
