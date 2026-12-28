//! The Read sidebar: capture rules that decide which captured messages the list shows and the
//! message files hold.

use crate::app::dispatch;
use crate::read::{ReadInput, rules_editable};
use crate::state::{AppState, ConnectionState, Input};
use common_gui_capture::rules::{RulesForm, rule_count};
use common_gui_capture::views::rules::{RulesSlot, rules_fields};
use common_gui_rune::parts::{self, FormPaneKeys, KeepsFocus, form_pane};
use common_gui_rune::tokens::{SPACE_LG, SPACE_SM};
use rune::{Cx, El, col, row};
use rune_kit::{Badge, BadgeVariant, Button, ButtonVariant, Kit};

/// The capture rules' draft.
struct ReadRules;

impl RulesSlot<AppState> for ReadRules {
    fn form(s: &AppState) -> &RulesForm {
        &s.read.rules
    }

    fn form_mut(s: &mut AppState) -> &mut RulesForm {
        &mut s.read.rules
    }
}

/// The viewport the capture rules scroll in.
pub const SCROLL_KEY: &str = "capture-rules-scroll";

const FORM_KEYS: FormPaneKeys = FormPaneKeys {
    form: "capture-rules",
    scroll: SCROLL_KEY,
};

pub fn sidebar(s: &AppState, cx: &Cx<AppState>, k: &Kit, layer: &mut Vec<El>) -> El {
    let parsed = s.read.rules.parsed();
    let issues = parsed.as_ref().err().cloned().unwrap_or_default();
    let editable = rules_editable(&s.connection);
    let applicable = editable
        && parsed
            .as_ref()
            .is_ok_and(|draft| *draft != s.read.rules_applied);
    let clearable = editable && rule_count(&s.read.rules_applied) > 0;

    let header = row()
        .gap(SPACE_SM)
        .center_y()
        .child(parts::section_header(k, "Capture rules"))
        .child(
            Badge::new(rule_count(&s.read.rules_applied).to_string())
                .variant(BadgeVariant::Subtle)
                .build(k)
                .mt(SPACE_LG),
        );
    let form = col().child(header).child(parts::caption(
        k,
        "Rules apply to messages captured from now on. Rows already in the list stay.",
    ));
    let form = rules_fields::<_, ReadRules>(s, k, layer, &issues, form);
    let buttons = row()
        .gap(SPACE_SM)
        .child(
            Button::new("Apply rules")
                .variant(ButtonVariant::Submit)
                .disabled(!applicable)
                .on_press(|s: &mut AppState| dispatch(s, Input::Read(ReadInput::ApplyRules)))
                .build(k)
                .key("apply-rules")
                .keep_focus_while(clearable && !applicable),
        )
        .child(
            Button::new("Clear")
                .variant(ButtonVariant::Ghost)
                .disabled(!clearable)
                .on_press(|s: &mut AppState| dispatch(s, Input::Read(ReadInput::ClearRules)))
                .build(k)
                .key("clear-rules"),
        );
    let mut actions = vec![buttons];
    if let Some(note) = connection_note(&s.connection) {
        actions.push(parts::caption(k, note));
    }
    let scroll = &s.scroll.rules_form;
    form_pane(cx, k, FORM_KEYS, form, actions, Some(scroll))
}

/// Where applied rules go, when that is not the running session.
fn connection_note(connection: &ConnectionState) -> Option<&'static str> {
    match connection {
        ConnectionState::Connected { .. }
        | ConnectionState::Connecting {
            session: Some(_), ..
        } => None,
        ConnectionState::Connecting { session: None, .. } => {
            Some("Rules can change once connected.")
        }
        ConnectionState::Disconnected
        | ConnectionState::Stopping { .. }
        | ConnectionState::Failed(_) => Some("Rules apply when you connect."),
    }
}
