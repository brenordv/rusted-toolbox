//! The view: a pure function of the state. Handlers dispatch inputs; nothing here does I/O.

mod areas;
mod connect;
pub(crate) mod details;
mod export;
mod inspector;
mod message_list;
pub mod publish;
mod read;
mod sections;
mod shell;

pub use areas::{EXPORT_FIRST_KEY, READ_FIRST_KEY, SECTIONS_KEY};
pub use common_gui_capture::views::export::{
    BULK_METADATA_KEY, CONDENSE_KEY, LOCAL_TIME_KEY, SKIP_EXPORTED_KEY,
};
pub use connect::{
    CA_FILE_KEY, CHOOSE_CA_KEY, CLEAR_CA_KEY, CONNECT_KEY, DONE_KEY, HOST_KEY, NO_PASSWORD_KEY,
    PASSWORD_KEY, PASSWORD_NOTICE_KEY, PORT_KEY, QOS_KEY, SAVE_PROFILE_KEY, SAVE_STATUS_KEY,
    TLS_KEY, TOPICS_KEY, USERNAME_KEY,
};
pub use export::TOPIC_FILTER_KEY;
pub use inspector::{EXPORT_METADATA_KEY, READ_METADATA_KEY};
pub use read::{REFUSED_KEY, TOPICS_SCROLL_KEY};
pub use sections::sentence;
pub use shell::{CONNECT_TOOLBAR_KEY, DISCONNECT_KEY, PILL_KEY, PILL_SCROLL_KEY};

use crate::state::{AppState, Section, broker_line};
use common_gui_capture::views::search::SEARCH_KEY;
use common_gui_rune::keys::is_chord;
use common_gui_rune::notices::{details_sheet, fan_out_toasts, fold_toasts_on_escape, toast_stack};
use rune::{Cx, El, Key, KeyEvent, Tx};

/// The window's title.
pub const OS_TITLE: &str = "mqtt";

/// The window's root.
pub fn view(s: &AppState, cx: &mut Cx<AppState>) -> El {
    let dark = s.theme.dark(cx.system_dark());
    let k = s.theme.kit(dark);
    let mut layer = Vec::new();
    let body = shell::shell(s, cx, k, dark, &mut layer);
    connect::sheet(s, k, &mut layer);
    toast_stack(s, k, &mut layer);
    // Last on the layer, so the details are the top modal, over the sheet and the toasts.
    details_sheet(s, k, &mut layer);
    rune_kit::root(body, layer)
}

/// Keys no focused control took: `mod+1` to `mod+3`, which show a section, `mod+enter`, which
/// publishes while the Publish section shows, `mod+f`, which focuses the Read section's quick
/// search, `alt+t`, which fans the toasts out and focuses the front card, and Escape, which folds
/// them, else closes the open popover. None works while the sheet or the error details are open.
pub fn window_key(s: &mut AppState, key: &KeyEvent, tx: &mut Tx) -> bool {
    if s.sheet.is_some() || s.notices().details().is_some() {
        return false;
    }
    if areas::window_area_keys(s, key, tx) || publish::publish_chord(s, key, tx) {
        return true;
    }
    if s.section == Section::Read && is_chord("mod+f", key, tx) {
        tx.focus(SEARCH_KEY, true);
        return true;
    }
    if is_chord("alt+t", key, tx) {
        return fan_out_toasts(s, tx);
    }
    fold_toasts_on_escape(s, key, tx) || close_popover_on_escape(s, key)
}

/// Escape while a popover shows: closes it. The kit's popover hears no key while focus stays on
/// the control that opened it.
fn close_popover_on_escape(s: &mut AppState, key: &KeyEvent) -> bool {
    if !matches!(key.key, Key::Escape) {
        return false;
    }
    let of_section = match s.section {
        Section::Read => &mut s.read.topics_open,
        Section::Export => &mut s.archive.options_open,
        Section::Publish => &mut s.publish.composer.common.placeholders_open,
    };
    let section_closed = std::mem::replace(of_section, false);
    let pill_closed = std::mem::replace(&mut s.pill_open, false);
    section_closed || pill_closed
}

/// The broker the form describes, as one safe line.
fn form_broker(s: &AppState) -> String {
    let issues = s.form.issues();
    if issues.host.is_some() || issues.port.is_some() {
        return "Not set".to_owned();
    }
    broker_line(&s.form.target())
}

#[cfg(test)]
mod tests;
