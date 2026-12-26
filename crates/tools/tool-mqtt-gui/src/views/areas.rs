//! The switch between the window's sections: the toolbar's control, the chords `mod+1` to
//! `mod+3`, and where the keyboard focus and the scroll offsets go.

use super::message_list::{EXPORT_LIST, READ_LIST};
use super::publish::TOPIC_KEY;
use super::publish::sidebar::SCROLL_KEY;
use crate::app::dispatch;
use crate::state::{AppState, Focused, Input, ListSection, Section};
use common_gui_capture::views::export::FORM_SCROLL_KEY;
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

fn first_field(section: Section) -> &'static str {
    match section {
        Section::Read => READ_FIRST_KEY,
        Section::Export => EXPORT_FIRST_KEY,
        Section::Publish => TOPIC_KEY,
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
    // The focus leaves the switch first, so a layout that finds any focus finds it in the
    // section.
    tx.blur();
    if let Some(key) = s.enter_area() {
        tx.focus(key, true);
    }
}

/// Scrolls the list and the sidebar of `section`, which comes back into the window, to where they
/// were. A Read list that followed its newest row follows it again.
fn restore_scroll(s: &AppState, section: Section, tx: &mut Tx) {
    let scroll = &s.scroll;
    match section {
        Section::Read => scroll
            .list(ListSection::Read)
            .restore(READ_LIST.scroll_key, tx),
        Section::Export => {
            scroll
                .list(ListSection::Export)
                .restore(EXPORT_LIST.scroll_key, tx);
            scroll.search_form.restore(FORM_SCROLL_KEY, tx);
        }
        Section::Publish => scroll.publish_form.restore(SCROLL_KEY, tx),
    }
}

/// `area`, the content of the section in view, sending the focus to the section's first field
/// when a switch to the section left it nowhere.
pub fn entered(area: El, section: Section) -> El {
    area.on_layout_tx(move |s: &mut AppState, _: [f32; 4], tx: &mut Tx| {
        if s.area_laid_out(tx.focused().is_some()) {
            tx.focus(first_field(section), true);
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
