//! The Publish section: the body editor over the action row, which says where the section stands
//! and holds Publish.

pub mod sidebar;

use super::areas;
use crate::app::dispatch;
use crate::design::STATUS_TOPIC_CUT;
use crate::publish::compose::{COMPOSE_WORDS, PublishField};
use crate::publish::run::{PublishRun, outcome_line};
use crate::publish::status::{self, NO_CONFIRMATION, PASSWORD_GONE, Phase, Status};
use crate::publish::{Destination, PublishInput};
use crate::state::{AppState, Input, Section};
use common_gui_capture::compose::{BODY_CAP, BodyComposer};
use common_gui_capture::views::compose::{
    ComposerSlot, TemplateKeys, template_sample, template_switch,
};
use common_gui_rune::keys::{is_chord, type_newline};
use common_gui_rune::notices::{NoticeHost, NoticeInput, details_button};
use common_gui_rune::parts::KeepsFocus;
use common_gui_rune::tokens::{
    CAPTION_ROW_HEIGHT, ICON_SIZE, SPACE_LG, SPACE_SM, TYPE_BODY, TYPE_BODY_NUM, TYPE_CAPTION,
    TYPE_LABEL,
};
use common_gui_rune::{motion, parts};
use common_utils::string_utils::{display_line, error_preview, format_bytes_to_string};
use rune::{El, KeyEvent, LiveRegion, Transition, Tx, col, icon, row, spacer, text};
use rune_kit::{Button, ButtonVariant, Kit, Spinner};
pub use sidebar::TOPIC_KEY;

/// The body editor.
pub const BODY_KEY: &str = "publish-body";
pub const PUBLISH_KEY: &str = "publish-button";
pub const CANCEL_KEY: &str = "publish-cancel";
/// The action row's phrase, a live region.
pub const PHASE_KEY: &str = "publish-phase";
/// What stands beside the phrase.
pub const DETAIL_KEY: &str = "publish-detail";
/// View details of a failure cut short.
pub const DETAILS_KEY: &str = "publish-details";
/// The body's size in the caption row.
pub const SIZE_KEY: &str = "publish-size";
/// The issue under the body editor.
pub const BODY_ISSUE_KEY: &str = "publish-body-issue";
const BODY_LABEL: &str = "Message body";

/// The parts of the Template switch.
pub const TEMPLATE_KEYS: TemplateKeys = TemplateKeys {
    switch: "publish-template-switch",
    placeholders: "publish-placeholders",
    list: "publish-placeholder-list",
    sample: "publish-sample",
    regenerate: "publish-regenerate",
    area: "publish-sample-area",
};

/// The Publish section's composer.
struct PublishComposer;

impl ComposerSlot<AppState> for PublishComposer {
    fn composer(s: &AppState) -> &BodyComposer {
        &s.publish.composer.common
    }

    fn composer_mut(s: &mut AppState) -> &mut BodyComposer {
        &mut s.publish.composer.common
    }
}

/// The element focus moves to for `field`.
fn field_key(field: PublishField) -> &'static str {
    match field {
        PublishField::Broker => sidebar::TARGET_KEY,
        PublishField::Topic => TOPIC_KEY,
        PublishField::Count => sidebar::COUNT_KEY,
        PublishField::Interval => sidebar::INTERVAL_KEY,
        PublishField::Body => BODY_KEY,
    }
}

/// The element that holds `field` with its issue.
fn issue_block_key(field: PublishField) -> String {
    match field {
        PublishField::Broker => sidebar::DESTINATION_KEY.to_owned(),
        PublishField::Topic | PublishField::Count | PublishField::Interval => {
            format!("{}-group", field_key(field))
        }
        PublishField::Body => BODY_KEY.to_owned(),
    }
}

/// Presses Publish and moves focus to the first part with an issue, if the press found any,
/// scrolling the sidebar until that part and its issue show.
fn press_publish(s: &mut AppState, tx: &mut Tx) {
    dispatch(s, Input::Publish(PublishInput::PublishPressed));
    if let Some(field) = s.publish.take_focus() {
        tx.focus(field_key(field), true);
        tx.scroll_into_view(issue_block_key(field));
    }
}

/// `mod+enter` as Publish, while the section shows. True when `key` was it and acted.
pub fn publish_chord(s: &mut AppState, key: &KeyEvent, tx: &mut Tx) -> bool {
    if s.section != Section::Publish || !is_chord("mod+enter", key, tx) {
        return false;
    }
    press_publish(s, tx);
    true
}

/// The shortcuts that work while typing in the section's fields.
fn field_keys(s: &mut AppState, key: &KeyEvent, tx: &mut Tx) -> bool {
    publish_chord(s, key, tx) || areas::area_keys(s, key, tx)
}

/// The body editor's keys: the shortcuts, and Return typing a newline (the section has no default
/// button), after which the template follows the new text. The field's change hook does not run
/// for this edit.
fn body_keys(s: &mut AppState, key: &KeyEvent, tx: &mut Tx) -> bool {
    if field_keys(s, key, tx) {
        return true;
    }
    let composer = &mut s.publish.composer.common;
    let typed = type_newline(&mut composer.body, key);
    if typed {
        composer.refresh_template();
    }
    typed
}

pub fn content(s: &AppState, k: &Kit, layer: &mut Vec<El>) -> El {
    let destination = s.destination();
    let composer = &s.publish.composer.common;
    let issue = s
        .publish
        .shown_issues(destination.issue())
        .body
        .map(|issue| display_line(issue.chars()));
    let editor = parts::body_editor(
        k,
        (BODY_KEY, BODY_LABEL),
        &composer.body,
        issue.is_some(),
        |s: &mut AppState| &mut s.publish.composer.common.body,
        body_keys,
        |s: &mut AppState, _: &mut Tx| s.publish.composer.common.refresh_template(),
    );
    let mut body = col()
        .key("publish-body-area")
        .w_full()
        .grow(1.0)
        .min_h(0.0)
        .gap(SPACE_SM)
        .px(SPACE_LG)
        .pb(SPACE_LG)
        .child(editor);
    if let Some(issue) = &issue {
        body = body.child(parts::issue(k, issue).key(BODY_ISSUE_KEY));
    }
    let sample = template_sample::<AppState, PublishComposer>(s, k, &TEMPLATE_KEYS, &COMPOSE_WORDS);
    if let Some(sample) = sample {
        body = body.child(parts::reveal(sample));
    }
    col()
        .key("publish-content")
        .w_full()
        .h_full()
        .min_h(0.0)
        .child(caption_row(s, k, layer))
        .child(body)
        .child(action_row(s, k, &destination))
}

/// The row over the editor: its label, the Template switch, and the body's size.
fn caption_row(s: &AppState, k: &Kit, layer: &mut Vec<El>) -> El {
    let bytes = s.publish.composer.common.body.text.len();
    let size = text(format_bytes_to_string(bytes as u64))
        .key(SIZE_KEY)
        .font(TYPE_CAPTION)
        .color(if bytes > BODY_CAP {
            k.c.danger.fg
        } else {
            k.c.text_muted
        });
    row()
        .key("publish-body-caption")
        .w_full()
        .h(CAPTION_ROW_HEIGHT)
        .gap(SPACE_LG)
        .center_y()
        .px(SPACE_LG)
        .mt(SPACE_LG)
        .mb(SPACE_SM)
        .child(text(BODY_LABEL).font(TYPE_LABEL).color(k.c.text_base))
        .child(template_switch::<AppState, PublishComposer>(
            s,
            k,
            layer,
            &TEMPLATE_KEYS,
        ))
        .child(spacer())
        .child(size)
}

/// The fixed row under the body: where the section stands, Cancel while a run goes on, and
/// Publish.
fn action_row(s: &AppState, k: &Kit, destination: &Destination) -> El {
    let run = &s.publish.run;
    let status = status::status(&s.publish, destination, s.profiles().loading());
    let mut buttons = Vec::new();
    if run.is_running() {
        let requested = run.cancel_requested();
        buttons.push(
            Button::new(if requested { "Canceling" } else { "Cancel" })
                .variant(ButtonVariant::Outline)
                .disabled(requested)
                .on_press(|s: &mut AppState| {
                    dispatch(s, Input::Publish(PublishInput::CancelPressed));
                })
                .build(k)
                .key(CANCEL_KEY)
                .keep_focus_while(requested),
        );
    }
    if status.phase == Phase::Failed && error_preview(&status.phrase).cut {
        buttons.push(details_button(k, DETAILS_KEY, open_failure));
    }
    let blocked = destination.is_blocked();
    let mut publish = Button::new("Publish")
        .variant(ButtonVariant::Submit)
        .disabled(run.is_running() || blocked)
        .on_press(press_publish)
        .build(k)
        .key(PUBLISH_KEY)
        .keep_focus_while(run.is_running());
    if blocked {
        publish = publish.description(PASSWORD_GONE);
    }
    buttons.push(publish);
    parts::action_row(
        k,
        "publish-action-row",
        Some(status_line(k, &status)),
        buttons,
    )
}

/// The phrase in its live region, and beside it the detail, which is plain text: it can change
/// with every letter typed and every second.
fn status_line(k: &Kit, status: &Status) -> El {
    let Status {
        phase,
        phrase,
        detail,
    } = status;
    let preview = error_preview(phrase);
    let mut live = row()
        .key(PHASE_KEY)
        .role("status")
        .label(preview.shown.as_str())
        .live_region(LiveRegion::Polite)
        .min_w(0.0)
        .child(phrase_line(k, *phase, &preview.shown).a11y_hidden());
    if preview.cut {
        live = live.description(display_line(phrase.chars()));
    }
    // Beside a detail the phrase keeps its width and the detail gives way.
    if detail.is_none() {
        live = live.shrink();
    }
    let mut line = row()
        .key("publish-status")
        .w_full()
        .min_w(0.0)
        .gap(SPACE_SM)
        .center_y()
        .child(live);
    if let Some(detail) = detail {
        line = line.child(detail_block(k, *phase, detail));
    }
    line
}

/// `el`, of phase `phase`, fading in as the phase starts and out as it ends.
fn swapped(el: El, phase: Phase) -> El {
    el.key(format!("{phase:?}"))
        .transition(Transition::opacity().springs(motion::CONTROL_PAIR))
}

fn phrase_line(k: &Kit, phase: Phase, phrase: &str) -> El {
    let line = row().min_w(0.0).shrink().gap(SPACE_SM).center_y();
    let words = text(phrase).font(TYPE_BODY).color(k.c.text_base);
    let line = match phase {
        Phase::Connecting | Phase::Publishing | Phase::Waiting | Phase::Canceling => {
            line.child(Spinner::new().build(k)).child(words)
        }
        Phase::Completed => line
            .child(icon(k.glyph.check, ICON_SIZE).color(k.c.success.fg))
            .child(words.truncate().shrink().min_w(0.0)),
        // Two lines of a caption fit the row, so a failure does not make it taller.
        Phase::Failed => line.child(parts::issue(k, phrase).selectable(true).shrink().min_w(0.0)),
        Phase::Issues | Phase::Blocked | Phase::NotReady | Phase::Ready | Phase::Canceled => {
            line.child(words)
        }
    };
    swapped(line, phase)
}

fn detail_block(k: &Kit, phase: Phase, detail: &str) -> El {
    let counts = || {
        text(detail)
            .font(TYPE_BODY_NUM)
            .color(k.c.text_muted)
            .truncate()
            .min_w(0.0)
    };
    let block = col().min_w(0.0).shrink();
    let block = match phase {
        Phase::Issues => block.child(parts::issue(k, detail)),
        Phase::Blocked => block.child(parts::caption(k, detail)),
        Phase::Waiting => block
            .child(counts())
            .child(parts::warning(k, NO_CONFIRMATION)),
        Phase::NotReady
        | Phase::Ready
        | Phase::Connecting
        | Phase::Publishing
        | Phase::Canceling
        | Phase::Completed
        | Phase::Canceled
        | Phase::Failed => block.child(counts()),
    };
    row()
        .key(DETAIL_KEY)
        .min_w(0.0)
        .shrink()
        .child(swapped(block, phase))
}

/// Opens the whole failure of the run that ended; nothing once another run started.
fn open_failure(s: &mut AppState, _: &mut Tx) {
    let text = match &s.publish.run {
        PublishRun::Done { asked, summary, .. } => outcome_line(asked, summary, STATUS_TOPIC_CUT),
        PublishRun::Idle | PublishRun::Preparing { .. } | PublishRun::Publishing { .. } => return,
    };
    s.notice(NoticeInput::ShowDetails {
        title: "The publish failed".to_owned(),
        text,
        toast: None,
    });
}
