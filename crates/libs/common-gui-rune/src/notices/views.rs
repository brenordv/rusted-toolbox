//! The views of the notices: the toast stack, the error details sheet with the button that opens
//! it, and the rules that keep keyboard focus on a card that takes it.

use super::{Notices, ToastBody, ToastInput, ToastKind};
use crate::keys::is_chord;
use crate::motion;
use crate::parts::{self, SheetFrame};
use crate::toast::{
    TOAST_INSET_BOTTOM, TOAST_INSET_RIGHT, TOAST_WIDTH, ToastActions, ToastFace, card_key,
    close_key, details_key, inset_over_footer, stack_extent, toast, toast_of_control,
    toast_presence, toast_size,
};
use crate::tokens::{DETAILS_WIDTH, SPACE_SM, SPACE_XL};
use chrono::{DateTime, Utc};
use common_utils::string_utils::error_preview;
use rune::{Cx, El, Key, KeyEvent, ScrollSpec, Tx, col, el, row, spacer};
use rune_kit::toast_stack::VISIBLE;
use rune_kit::{Button, ButtonVariant, Kit, ScrollBar, ToastPlacement};
use tracing::debug;

/// The modal's key prefix: the panel is `details-dialog`.
pub const DETAILS_KEY: &str = "details";
/// The key of the Copy error button.
pub const COPY_KEY: &str = "details-copy";
/// The key of the Done button.
pub const DONE_KEY: &str = "details-done";

/// What an app state gives the notices views.
pub trait NoticeHost: Sized + 'static {
    /// The app's toasts and details modal.
    fn notices(&self) -> &Notices;
    /// Applies `input` through the app's own transition function, so its effects and focus
    /// rules run.
    fn notice(&mut self, input: NoticeInput);
}

/// What the notices views ask of the app.
#[derive(Debug)]
pub enum NoticeInput {
    Toast(ToastInput),
    /// Open the error details modal on the whole of `text`; `toast` names the card it opened
    /// from, if any.
    ShowDetails {
        title: String,
        text: String,
        toast: Option<u64>,
    },
    CloseDetails,
    /// The details modal's text reached the clipboard.
    DetailsCopied(DateTime<Utc>),
}

/// The error details modal while it is open: the whole text in a scroll view, Copy error, and
/// Done. Pushes the scrim and the sheet onto `layer`.
pub fn details_sheet<S: NoticeHost>(s: &S, k: &Kit, layer: &mut Vec<El>) {
    let Some(details) = s.notices().details() else {
        return;
    };
    let body = col()
        .key("details-scroll")
        .w_full()
        .shrink()
        .min_h(0.0)
        .scroll(ScrollSpec {
            stick_bottom: false,
        })
        .child(
            col()
                .key("details-text")
                .w_full()
                .px(SPACE_XL)
                .pt(SPACE_SM)
                .pb(SPACE_XL)
                .child(parts::body_text(k, &details.text)),
        )
        .scroll_bar(k);
    let copied = details.copied_until.is_some();
    let footer = row()
        .key("details-footer")
        .gap(SPACE_SM)
        .w_full()
        .center_y()
        .child(
            Button::new(if copied { "Copied" } else { "Copy error" })
                .variant(ButtonVariant::Neutral)
                .icon(if copied { k.glyph.check } else { k.glyph.copy })
                .on_press(copy_details::<S>)
                .build(k)
                .key(COPY_KEY),
        )
        .child(spacer())
        .child(
            Button::new("Done")
                .variant(ButtonVariant::Submit)
                .on_press(close_details::<S>)
                .build(k)
                .key(DONE_KEY)
                .default_button(),
        );
    parts::sheet(
        k,
        SheetFrame {
            key: DETAILS_KEY,
            title: &details.title,
            width: DETAILS_WIDTH,
        },
        close_details::<S>,
        body,
        footer,
        layer,
    );
}

/// Closes the modal. Toasts it held come in as it closes; when they folded or pushed out the
/// card it opened from, focus goes to the front card instead of back to that card.
fn close_details<S: NoticeHost>(s: &mut S, tx: &mut Tx) {
    let opener = s.notices().toast_hold();
    s.notice(NoticeInput::CloseDetails);
    return_toast_focus(s, tx, opener);
}

/// Copies exactly what the modal shows; a plain copy, since failure text holds no credential.
fn copy_details<S: NoticeHost>(s: &mut S, tx: &mut Tx) {
    let Some(details) = s.notices().details() else {
        return;
    };
    tx.copy(details.text.clone());
    s.notice(NoticeInput::DetailsCopied(Utc::now()));
}

/// A Ghost "View details" button keyed `key` that runs `open`.
pub fn details_button<S: 'static>(
    k: &Kit,
    key: &str,
    open: impl Fn(&mut S, &mut Tx) + 'static,
) -> El {
    Button::new("View details")
        .variant(ButtonVariant::Ghost)
        .on_press(open)
        .build(k)
        .key(key)
}

/// How a toast card names itself when it has no title of its own.
fn toast_title(kind: ToastKind) -> &'static str {
    match kind {
        ToastKind::Info => "Done",
        ToastKind::Danger => "Something failed",
    }
}

/// A card's face as the view builds it: its preview, whether it offers the whole text, and
/// its height.
struct CardFace {
    id: u64,
    title: &'static str,
    shown: String,
    details: bool,
    height: f32,
    pulse: Option<u64>,
}

fn card_face(k: &Kit, id: u64, body: &ToastBody) -> CardFace {
    let preview = error_preview(&body.text);
    let (height, overflow) = toast_size(k, &preview.shown);
    CardFace {
        id,
        title: body.title.unwrap_or(toast_title(body.kind)),
        details: preview.cut || overflow,
        shown: preview.shown,
        height,
        pulse: body.pulse,
    }
}

/// The toasts, bottom right: a stack with the newest card in front and up to two older ones
/// peeking above it, fanned out while the pointer is over it or after Alt+T. Cards come newest
/// first in the tree, so Tab and assistive technology go from the front card up the deck,
/// and paint oldest under. `sheet` is the key of the [`parts::sheet`] open under the toasts, if
/// any; the stack stays clear of its footer. Nothing limits how far up that puts the stack: over a
/// sheet with little room above its footer, tall cards pass the top of the window.
pub fn toast_stack<S: NoticeHost>(
    s: &S,
    cx: &Cx<S>,
    k: &Kit,
    sheet: Option<&str>,
    layer: &mut Vec<El>,
) {
    let stack = s.notices().toasts();
    if stack.entries().is_empty() {
        return;
    }
    let faces: Vec<CardFace> = stack
        .entries()
        .iter()
        .rev()
        .map(|entry| card_face(k, entry.id, &entry.options))
        .collect();
    // Every face comes from an entry and `place` asks only about entries, so the lookup finds
    // one; a miss would cost that card its height rather than the whole stack.
    let height = |id: u64| match faces.iter().find(|face| face.id == id) {
        Some(face) => face.height,
        None => {
            debug!(id, "no face for a toast; it takes no height");
            0.0
        }
    };
    let expanded = stack.stack().expanded();
    let heights: Vec<f32> = faces.iter().map(|face| face.height).collect();
    // The fanned-out height counts for a folded stack too, so the stack never moves off a footer
    // because the pointer fanned it out. A view that reads the window's size runs again on every
    // resize, so it is read only over a sheet.
    let inset = match sheet.and_then(|key| parts::sheet_footer(cx, key)) {
        Some(footer) => inset_over_footer(cx.window_size(), stack_extent(&heights, true), footer),
        None => TOAST_INSET_BOTTOM,
    };
    let mut region = el()
        .key("toast-stack")
        .role("region")
        .label("Notifications")
        .pin(None, None, Some(TOAST_INSET_RIGHT), Some(inset))
        .w(TOAST_WIDTH)
        .h(stack_extent(&heights, expanded))
        .motion(motion::CONTROL)
        .on_hover_change(|s: &mut S, inside: bool, tx: &mut Tx| {
            s.notice(NoticeInput::Toast(ToastInput::Pointer(inside)));
            keep_toast_focus(s, tx);
        })
        .modal_exempt(s.notices().details().is_none());
    let mut controls = Vec::new();
    for face in &faces {
        // Faces come from the stack's own entries, so `place` finds each one; with
        // `MAX_TOASTS` equal to the kit's `VISIBLE`, every entry also shows.
        let Some(placement) = stack.place(face.id, height) else {
            debug!(id = face.id, "a toast has no place in the stack");
            continue;
        };
        if !placement.visible {
            continue;
        }
        if placement.content {
            controls.extend(face.details.then(|| details_key(face.id)));
            controls.push(close_key(face.id));
        }
        region = region.child(card::<S>(k, face, placement));
    }
    layer.push(
        region.on_key(move |s: &mut S, pressed: &KeyEvent, tx: &mut Tx| {
            fold_toasts_on_escape(s, pressed, tx) || step_between_controls(&controls, pressed, tx)
        }),
    );
}

/// Tab and Shift+Tab on one of `controls`, the stack's controls from the front card up: focus
/// moves to the next or the previous one; false (the key passes on) past either end and for any
/// other key. A modal under the stack keeps Rune's own Tab inside itself, so without this step
/// Tab on the front card would skip the cards behind it.
fn step_between_controls(controls: &[String], pressed: &KeyEvent, tx: &mut Tx) -> bool {
    let back = is_chord("shift+tab", pressed, tx);
    if !back && !is_chord("tab", pressed, tx) {
        return false;
    }
    let focused = tx.focused();
    let Some(at) = controls
        .iter()
        .position(|control| Some(control.as_str()) == focused)
    else {
        return false;
    };
    let to = if back {
        at.checked_sub(1)
    } else {
        Some(at + 1)
    };
    let Some(control) = to.and_then(|to| controls.get(to)) else {
        return false;
    };
    tx.focus(control.as_str(), true);
    true
}

/// One card at `placement`, pinned to the stack's foot.
fn card<S: NoticeHost>(k: &Kit, face: &CardFace, placement: ToastPlacement) -> El {
    let id = face.id;
    // Visible cards are the first VISIBLE from the front, so the order is 1 to VISIBLE.
    let order = i16::try_from(VISIBLE.saturating_sub(placement.index)).unwrap_or(i16::MAX);
    toast(
        k,
        id,
        ToastFace {
            title: face.title,
            shown: &face.shown,
            details: face.details,
            pulse: face.pulse,
        },
        placement,
        ToastActions {
            close: move |s: &mut S, tx: &mut Tx| {
                s.notice(NoticeInput::Toast(ToastInput::Dismiss(id)));
                keep_toast_focus(s, tx);
            },
            details: move |s: &mut S, _: &mut Tx| open_toast(s, id),
        },
    )
    .pin(Some(0.0), None, None, Some(0.0))
    .offset(0.0, -placement.lift)
    .scale(placement.scale)
    .origin(0.5, 0.0)
    .motion(motion::CONTROL)
    .paint_order(order)
    .transition(toast_presence())
}

/// Opens the whole text of toast `id`, holding new toasts while it shows; nothing once the
/// toast closed.
fn open_toast<S: NoticeHost>(s: &mut S, id: u64) {
    let entries = s.notices().toasts().entries();
    let Some(toast) = entries.iter().find(|toast| toast.id == id) else {
        return;
    };
    let title = match toast.options.kind {
        ToastKind::Info => "Details",
        ToastKind::Danger => "Error details",
    };
    let text = toast.options.text.clone();
    s.notice(NoticeInput::ShowDetails {
        title: title.to_owned(),
        text,
        toast: Some(id),
    });
}

/// The toast whose control has focus; `None` for any other focus.
fn focused_toast(tx: &Tx) -> Option<u64> {
    tx.focused().and_then(toast_of_control)
}

/// Whether toast `id`'s controls show and take focus: it is in the stack, in front or with the
/// stack fanned out.
fn toast_controls_shown(notices: &Notices, id: u64) -> bool {
    let stack = notices.toasts();
    let present = stack.entries().iter().any(|entry| entry.id == id);
    let front = stack.front().map(|entry| entry.id) == Some(id);
    present && (front || stack.stack().expanded())
}

/// Focus to the front card's first control (View details, else Close), or nowhere when no
/// toast is left, showing the ring when the keyboard has been driving.
fn focus_front_toast(notices: &Notices, tx: &mut Tx) {
    match notices.toasts().front() {
        Some(front) => {
            let ring = tx.focus_visible();
            tx.focus(card_key(front.id), ring);
        }
        None => tx.blur(),
    }
}

/// Alt+T: fans the toasts out and focuses the front card's first control; false when there is
/// nothing to fan out (no toast, the window closed, a details modal open).
pub fn fan_out_toasts<S: NoticeHost>(s: &mut S, tx: &mut Tx) -> bool {
    s.notice(NoticeInput::Toast(ToastInput::Hotkey));
    let notices = s.notices();
    let fanned = notices.toasts().stack().expanded() && notices.details().is_none();
    if fanned {
        focus_front_toast(notices, tx);
    }
    fanned
}

/// Escape while the toasts are fanned out: folds them and keeps focus on a shown card; false
/// (the key passes on) for any other key or a folded stack.
pub fn fold_toasts_on_escape<S: NoticeHost>(s: &mut S, key: &KeyEvent, tx: &mut Tx) -> bool {
    let fold = matches!(key.key, Key::Escape) && s.notices().toasts().stack().expanded();
    if fold {
        s.notice(NoticeInput::Toast(ToastInput::Escape));
        keep_toast_focus(s, tx);
    }
    fold
}

/// Keeps focus on a toast control that takes it: focus on a control of a card that left, or
/// one folded behind the front, moves to the front card. Focus anywhere else stays.
pub fn keep_toast_focus<S: NoticeHost>(s: &S, tx: &mut Tx) {
    let Some(id) = focused_toast(tx) else {
        return;
    };
    if !toast_controls_shown(s.notices(), id) {
        focus_front_toast(s.notices(), tx);
    }
}

/// After the details modal opened from toast `opener` closed: when the toasts it held folded
/// that card behind the front or pushed it out, focus goes to the front card; otherwise the
/// modal hands focus back to the card's View details.
pub fn return_toast_focus<S: NoticeHost>(s: &S, tx: &mut Tx, opener: Option<u64>) {
    let Some(id) = opener else {
        return;
    };
    let notices = s.notices();
    if notices.details().is_some() || toast_controls_shown(notices, id) {
        return;
    }
    focus_front_toast(notices, tx);
}
