//! The switch between the window's sections: the toolbar's control, the chords `mod+1` to
//! `mod+3`, and where the keyboard focus and the scroll offsets go.

use super::inspector::{EXPORT_INSPECTOR, READ_INSPECTOR};
use super::message_list::{EXPORT_LIST, READ_LIST};
use super::publish::sidebar::SCROLL_KEY;
use super::publish::{BODY_KEY, PUBLISH_KEY, TOPIC_KEY};
use super::sections;
use super::shell::TOOLBAR_KEYS;
use crate::app::dispatch;
use crate::state::{AppState, Focused, Input, ListSection, Section};
use common_gui_capture::views::export::FORM_SCROLL_KEY;
use common_gui_capture::views::search::SEARCH_KEY;
use common_gui_rune::keys::area_chord;
use common_gui_rune::parts::choice_switch;
use rune::{El, KeyEvent, Tx};
use rune_kit::Kit;

/// The section switch in the toolbar.
pub const SECTIONS_KEY: &str = "sections";
/// The Read section's first field: the trigger of its text rule picker.
pub const READ_FIRST_KEY: &str = "text-mode-trigger";
/// The Export section's first field: the trigger of its time rule picker.
pub const EXPORT_FIRST_KEY: &str = "time-mode-trigger";
/// The element key every text field's input has, whichever field it is.
const TEXT_INPUT_KEY: &str = "input";

/// The element keys the kit gives the segments of a segmented control. The section switch is the
/// first one in the window.
const SEGMENT_KEYS: [&str; Section::ALL.len()] = ["segment0", "segment1", "segment2"];

/// Where the focus goes in the section in view when nothing of it had the focus: the first field
/// of its sidebar, or of its content while the sidebar is closed. For a content with no field it
/// is the section's segment of the section switch.
fn first_field(s: &AppState) -> &'static str {
    match (s.section, s.sidebar.is_open()) {
        (Section::Read, true) => READ_FIRST_KEY,
        (Section::Export, true) => EXPORT_FIRST_KEY,
        (Section::Publish, true) => TOPIC_KEY,
        (Section::Publish, false) => BODY_KEY,
        (Section::Read, false) if sections::live_list_shows(s) => SEARCH_KEY,
        (Section::Read | Section::Export, false) => SEGMENT_KEYS[s.section.index()],
    }
}

/// The toolbar's section switch.
pub fn section_switch(s: &AppState, k: &Kit) -> El {
    choice_switch(
        k,
        SECTIONS_KEY,
        "Section",
        &Section::LABELS,
        s.section.index(),
        true,
        |s: &mut AppState, index: usize, tx: &mut Tx| {
            show_section(s, index, Focused::Outside, tx);
        },
    )
}

/// Shows the section at `index` and moves the focus into it; `focused` is what holds the focus
/// now. The section in view already changes nothing.
fn show_section(s: &mut AppState, index: usize, focused: Focused, tx: &mut Tx) {
    let Some(section) = Section::ALL.get(index).copied() else {
        return;
    };
    if s.section == section {
        return;
    }
    s.leave_area(focused);
    dispatch(s, Input::SectionPicked(section));
    restore_scroll(s, section, tx);
    // The focus leaves the switch first, so a layout that finds it on a segment finds it in the
    // section.
    tx.blur();
    // A running Publish can hold the focus, but it ignores every press. The first field, which takes
    // what the user types, gets the focus instead.
    let publishing = s.publish.run.is_running();
    if let Some(key) = s.enter_area()
        && !(publishing && key == PUBLISH_KEY)
    {
        tx.focus(key, true);
    }
}

/// Scrolls the list, the sidebar, and the inspector of `section`, which comes back into the
/// window, to where they were. A Read list that followed its newest row follows it again.
fn restore_scroll(s: &AppState, section: Section, tx: &mut Tx) {
    let scroll = &s.scroll;
    match section {
        Section::Read => {
            if s.read.list.tail().rows_from_bottom > 0 {
                scroll
                    .list(ListSection::Read)
                    .restore(READ_LIST.scroll_key, tx);
            }
            let inspector = &s.read.inspector.scroll;
            inspector.restore(READ_INSPECTOR.scroll_key, tx);
        }
        Section::Export => {
            scroll
                .list(ListSection::Export)
                .restore(EXPORT_LIST.scroll_key, tx);
            scroll.search_form.restore(FORM_SCROLL_KEY, tx);
            let inspector = &s.archive.inspector.scroll;
            inspector.restore(EXPORT_INSPECTOR.scroll_key, tx);
        }
        Section::Publish => scroll.publish_form.restore(SCROLL_KEY, tx),
    }
}

/// `area`, the content of the section in view, sending the focus to [`first_field`] when a switch
/// to the section left it nowhere.
pub fn entered(area: El) -> El {
    area.on_layout_tx(|s: &mut AppState, _: [f32; 4], tx: &mut Tx| {
        // When the field that had the focus leaves the window, Rune hands the focus to the nearest
        // control that is left, which can be one of the toolbar's.
        let landed = tx
            .focused()
            .is_some_and(|control| !TOOLBAR_KEYS.contains(&control));
        if s.area_laid_out(landed) {
            tx.focus(first_field(s), true);
        } else {
            tx.live_only();
        }
    })
}

/// The section chords as a pane of the section in view hears them from the control that holds
/// the focus.
pub fn area_keys(s: &mut AppState, key: &KeyEvent, tx: &mut Tx) -> bool {
    let focused = match tx.focused() {
        Some(TEXT_INPUT_KEY) => Focused::Field,
        Some(control) => Focused::Control(control.to_owned()),
        None => Focused::Outside,
    };
    chord(s, key, focused, tx)
}

/// The section chords as the window hears them: from a text field that passes them on, or from
/// a control outside the section.
pub fn window_area_keys(s: &mut AppState, key: &KeyEvent, tx: &mut Tx) -> bool {
    let focused = match tx.focused() {
        Some(TEXT_INPUT_KEY) => Focused::Field,
        Some(_) | None => Focused::Outside,
    };
    chord(s, key, focused, tx)
}

/// Shows the section `key`'s chord picks. True when `key` was one of the chords.
fn chord(s: &mut AppState, key: &KeyEvent, focused: Focused, tx: &mut Tx) -> bool {
    let Some(index) = area_chord(Section::ALL.len(), key, tx) else {
        return false;
    };
    show_section(s, index, focused, tx);
    true
}

/// `control`, a segmented control keyed `name`, hearing the section chords under its own key:
/// the focus sits on one of its segments, whose keys every segmented control shares.
pub fn named_control(control: El, name: &'static str) -> El {
    control.on_key(move |s: &mut AppState, key: &KeyEvent, tx: &mut Tx| {
        chord(s, key, Focused::Control(name.to_owned()), tx)
    })
}
