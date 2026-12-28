//! The view: a pure function of the state. Handlers dispatch inputs; nothing here does I/O.

mod areas;
mod connect;
pub mod details;
mod export;
mod inspector;
mod message_list;
mod read;
mod sections;
mod send;
pub(crate) mod shell;

pub use common_gui_capture::views::export::{
    BULK_METADATA_KEY, CONDENSE_KEY, LOCAL_TIME_KEY, SKIP_EXPORTED_KEY,
};
pub use connect::{CONNECTION_STRING_EXAMPLE_KEY, SAVE_STATUS_KEY, SAVE_STATUS_LINES, hints};
pub use inspector::{EXPORT_METADATA_KEY, READ_METADATA_KEY};
pub use read::PARTITIONS_SCROLL_KEY;
pub use send::sidebar::{CORRELATION_ID_KEY, COUNT_KEY, INTERVAL_KEY, PROPERTIES_KEY};
pub use send::template::{PLACEHOLDERS_KEY, REGENERATE_KEY, SWITCH_KEY};
pub use send::{BODY_KEY, SEND_BUTTON_KEY};
pub use shell::PILL_SCROLL_KEY;

use crate::state::{AppState, Section};
use common_gui_capture::views::search::SEARCH_KEY;
use common_gui_rune::keys::is_chord;
use common_gui_rune::notices::{details_sheet, fan_out_toasts, fold_toasts_on_escape, toast_stack};
use rune::{Cx, El, Key, KeyEvent, Tx};

/// What a destination line says for a typed connection string that names no usable hub.
pub(crate) const INVALID_CONNECTION_STRING: &str = "Not a valid connection string";

/// The window's root.
pub fn view(s: &AppState, cx: &mut Cx<AppState>) -> El {
    let dark = s.theme.dark(cx.system_dark());
    let k = s.theme.kit(dark);
    let mut layer = Vec::new();
    let body = shell::shell(s, cx, k, dark, &mut layer);
    connect::sheet(s, k, &mut layer);
    let sheet = s.sheet.map(|_| connect::SHEET_KEY);
    toast_stack(s, cx, k, sheet, &mut layer);
    // Last on the layer, so the details are the top modal, over the sheet and the toasts.
    details_sheet(s, k, &mut layer);
    rune_kit::root(body, layer)
}

/// Keys no focused control took: the Send shortcuts (`mod+enter` while the Send section shows,
/// `mod+1..3` to pick a section), `mod+f`, which focuses the Read section's quick search, `alt+t`,
/// which fans the toasts out and focuses the front card, and Escape, which folds them, else closes
/// the open popover. Over the sheet only `alt+t` works; over the error details none does.
pub fn window_key(s: &mut AppState, key: &KeyEvent, tx: &mut Tx) -> bool {
    if is_chord("alt+t", key, tx) {
        return fan_out_toasts(s, tx);
    }
    if s.sheet.is_some() || s.details().is_some() {
        return false;
    }
    if send::send_keys(s, key, tx) {
        return true;
    }
    if s.section == Section::Read && is_chord("mod+f", key, tx) {
        tx.focus(SEARCH_KEY, true);
        return true;
    }
    fold_toasts_on_escape(s, key, tx) || close_popover_on_escape(s, key)
}

/// Escape while a popover shows: closes the section's, else the connection pill's. The kit's
/// popover hears no key while focus stays on the control that opened it.
fn close_popover_on_escape(s: &mut AppState, key: &KeyEvent) -> bool {
    if !matches!(key.key, Key::Escape) {
        return false;
    }
    let of_section = match s.section {
        Section::Read => &mut s.read.partitions_open,
        Section::Export => &mut s.archive.options_open,
        Section::Send => &mut s.send.composer.common.placeholders_open,
    };
    std::mem::replace(of_section, false) || std::mem::replace(&mut s.pill_open, false)
}

#[cfg(test)]
mod tests;
