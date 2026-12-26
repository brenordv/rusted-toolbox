//! The view: a pure function of the state. Handlers dispatch inputs; nothing here does I/O.

mod connect;
pub(crate) mod details;
mod sections;
mod shell;

pub use connect::{
    CA_FILE_KEY, CHOOSE_CA_KEY, CLEAR_CA_KEY, CONNECT_KEY, HOST_KEY, NO_PASSWORD_KEY, PASSWORD_KEY,
    PASSWORD_NOTICE_KEY, PORT_KEY, QOS_KEY, SAVE_PROFILE_KEY, SAVE_STATUS_KEY, TLS_KEY, TOPICS_KEY,
    USERNAME_KEY,
};
pub use sections::{REFUSED_KEY, sentence};
pub use shell::{DISCONNECT_KEY, PILL_KEY, PILL_SCROLL_KEY};

use crate::state::{AppState, broker_line};
use common_gui_rune::keys::is_chord;
use common_gui_rune::notices::{details_sheet, fan_out_toasts, fold_toasts_on_escape, toast_stack};
use rune::{Cx, El, KeyEvent, Tx};

/// The window's title.
pub const OS_TITLE: &str = "mqtt";

/// The window's root.
pub fn view(s: &AppState, cx: &mut Cx<AppState>) -> El {
    let k = s.theme.kit(s.theme.dark(cx.system_dark()));
    let mut layer = Vec::new();
    let body = shell::shell(s, cx, k, &mut layer);
    connect::sheet(s, k, &mut layer);
    toast_stack(s, k, &mut layer);
    // Last on the layer, so the details are the top modal, over the sheet and the toasts.
    details_sheet(s, k, &mut layer);
    rune_kit::root(body, layer)
}

/// Keys no focused control took: `alt+t`, which fans the toasts out and focuses the front card,
/// and Escape, which folds them. Neither works while the sheet or the error details are open.
pub fn window_key(s: &mut AppState, key: &KeyEvent, tx: &mut Tx) -> bool {
    if s.sheet_open || s.notices().details().is_some() {
        return false;
    }
    if is_chord("alt+t", key, tx) {
        return fan_out_toasts(s, tx);
    }
    fold_toasts_on_escape(s, key, tx)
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
