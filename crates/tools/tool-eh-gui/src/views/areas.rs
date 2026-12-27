//! The switch between the window's sections, and where the lists, the sidebars, and the inspectors
//! are scrolled to when one comes back.

use super::inspector::{EXPORT_INSPECTOR, READ_INSPECTOR};
use super::message_list::{EXPORT_LIST, READ_LIST};
use super::read::rules;
use super::send::sidebar;
use crate::app::dispatch;
use crate::state::{AppState, Input, ListSection, Section};
use common_gui_capture::views::export::FORM_SCROLL_KEY;
use rune::Tx;

/// Shows the section at `index`, scrolled to where it was. The section in view already changes
/// nothing.
pub fn show_section(s: &mut AppState, index: usize, tx: &mut Tx) {
    let Some(section) = Section::ALL.get(index).copied() else {
        return;
    };
    if s.section == section {
        return;
    }
    dispatch(s, Input::SectionPicked(section));
    restore_scroll(s, section, tx);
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
            scroll.rules_form.restore(rules::SCROLL_KEY, tx);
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
        Section::Send => scroll.send_form.restore(sidebar::SCROLL_KEY, tx),
    }
}
