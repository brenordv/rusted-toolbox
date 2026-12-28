//! What a workspace window says on its own: the toasts and the error details modal, as one model
//! ([`Notices`]) and the views that draw it for any app state that hosts it ([`NoticeHost`]).
//!
//! The toasts are the kit's stack and the one clock it runs on, repeats that ring the front
//! card, the cap, and the hold that keeps a card alive while a details modal opened from it is
//! open. The stack's clock is one second per tick, so an info toast lasts six ticks and no
//! handler reads the wall clock for it. While the hold is on, new toasts wait in a queue and the
//! clock stops; the queue comes in, in order, once the modal closes.

mod views;

pub use views::{
    COPY_KEY, DETAILS_KEY, DONE_KEY, NoticeHost, NoticeInput, details_button, details_sheet,
    fan_out_toasts, fold_toasts_on_escape, keep_toast_focus, return_toast_focus, toast_stack,
};

use chrono::{DateTime, TimeDelta, Utc};
use common_utils::string_utils::display_lines;
use rune_kit::toast_stack::VISIBLE;
use rune_kit::{ToastEffect, ToastEvent, ToastStack};
use tracing::debug;

/// The most toasts in the stack; a newer one dismisses the oldest.
pub const MAX_TOASTS: usize = VISIBLE;
/// Clock seconds (ticks) an info toast stays; danger toasts stay until closed.
pub const INFO_TOAST_SECS: f64 = 6.0;
/// How long a "Copied" or "Exported" label stays.
pub const FEEDBACK_FOR: TimeDelta = TimeDelta::milliseconds(1_500);

/// How a toast looks.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ToastKind {
    Info,
    Danger,
}

/// What a toast shows: its kind, its title when it has its own (else its kind's), its whole
/// text, and the key of the ring its latest repeat mounts.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ToastBody {
    pub kind: ToastKind,
    pub title: Option<&'static str>,
    pub text: String,
    pub pulse: Option<u64>,
}

/// What the user does to the stack.
#[derive(Debug)]
pub enum ToastInput {
    /// A card's Close.
    Dismiss(u64),
    /// The pointer came onto the stack (`true`) or left it.
    Pointer(bool),
    /// Alt+T: fan the stack out.
    Hotkey,
    /// Escape: fold the stack.
    Escape,
}

/// The error details modal's content while it is open.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ErrorDetails {
    pub title: String,
    /// The whole failure text as the modal shows it and Copy error copies it.
    pub text: String,
    /// "Copied" shows until this instant.
    pub copied_until: Option<DateTime<Utc>>,
    /// The toast card the modal opened from, while that card is in the stack.
    pub toast: Option<u64>,
}

/// A toast raised while the hold is on, shown once it ends.
#[derive(Clone, Debug, PartialEq, Eq)]
struct HeldToast {
    kind: ToastKind,
    title: Option<&'static str>,
    text: String,
}

/// An app's toasts and its error details modal: the kit's stack, its clock, the ring counter,
/// the held queue, and the modal's content.
#[derive(Debug, Default)]
pub struct Notices {
    stack: ToastStack<ToastBody>,
    /// The stack's clock, in seconds: one per tick that runs it.
    clock: f64,
    /// The last ring key handed out; only goes up, so every repeat mounts a new ring.
    next_pulse: u64,
    /// Oldest first; empty whenever the hold is off and [`Notices::settle`] has run.
    held: Vec<HeldToast>,
    /// The error details modal; `None` while it is closed.
    details: Option<ErrorDetails>,
}

/// Where the stack stood before an input, to tell whether a card arrived or rang.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ToastMark {
    front: Option<u64>,
    pulse: u64,
}

/// What one step of the stack reported.
#[derive(Default)]
struct Stepped {
    closed: bool,
    pulsed: Option<u64>,
}

/// The stack key that coalesces copies: the kind, the title, and the text, so an info and a
/// danger toast with the same text, or two titles over one text, stay apart.
fn coalesce_key(kind: ToastKind, title: Option<&str>, text: &str) -> String {
    let kind = match kind {
        ToastKind::Info => "Info",
        ToastKind::Danger => "Danger",
    };
    let title = title.unwrap_or_default();
    format!("{kind}\u{1f}{title}\u{1f}{text}")
}

impl Notices {
    /// The toasts, oldest first.
    pub fn toasts(&self) -> &ToastStack<ToastBody> {
        &self.stack
    }

    /// The error details modal's content while it is open.
    pub fn details(&self) -> Option<&ErrorDetails> {
        self.details.as_ref()
    }

    /// The card the open details modal came from, while it is open: new toasts wait and the
    /// clock stops until it closes, so that card stays.
    pub fn toast_hold(&self) -> Option<u64> {
        self.details.as_ref().and_then(|details| details.toast)
    }

    /// How many toasts wait for the hold to end.
    pub fn held_toasts(&self) -> usize {
        self.held.len()
    }

    /// The stack's clock, in seconds.
    pub fn toast_clock(&self) -> f64 {
        self.clock
    }

    /// Shows a toast: a repeat of the front card's rings it, a copy further back moves to the
    /// front, and past [`MAX_TOASTS`] the oldest leave. While the hold is on it waits instead.
    pub fn toast(&mut self, kind: ToastKind, text: String) {
        self.toast_titled(kind, None, text);
    }

    /// [`Notices::toast`] with its own `title` in place of its kind's, when given.
    pub fn toast_titled(&mut self, kind: ToastKind, title: Option<&'static str>, text: String) {
        if self.toast_hold().is_some() {
            debug!("a toast waits for the details to close");
            self.held.push(HeldToast { kind, title, text });
            return;
        }
        self.show_toast(kind, title, text);
    }

    fn show_toast(&mut self, kind: ToastKind, title: Option<&'static str>, text: String) {
        let secs = match kind {
            ToastKind::Info => Some(INFO_TOAST_SECS),
            ToastKind::Danger => None,
        };
        let now = self.clock;
        let shown = self.step(ToastEvent::Shown {
            key: coalesce_key(kind, title, &text),
            options: ToastBody {
                kind,
                title,
                text,
                pulse: None,
            },
            secs,
            now,
        });
        while self.stack.entries().len() > MAX_TOASTS {
            let Some(oldest) = self.stack.entries().first().map(|entry| entry.id) else {
                break;
            };
            self.step(ToastEvent::Dismissed {
                id: Some(oldest),
                now,
            });
        }
        // The kit rings the front entry, which the cap never dismisses, so the lookup finds it.
        if let Some(id) = shown.pulsed {
            self.next_pulse += 1;
            let pulse = self.next_pulse;
            match self
                .stack
                .entries_mut()
                .iter_mut()
                .find(|entry| entry.id == id)
            {
                Some(entry) => entry.options.pulse = Some(pulse),
                None => debug!(id, "the toast that rang is gone"),
            }
        }
    }

    fn step(&mut self, event: ToastEvent<ToastBody>) -> Stepped {
        let mut stepped = Stepped::default();
        for effect in self.stack.step(event) {
            match effect {
                ToastEffect::Pulse(id) => stepped.pulsed = Some(id),
                ToastEffect::Closed(_) => stepped.closed = true,
                // The once-a-second tick already wakes the app.
                ToastEffect::WakeAt(_) => {}
            }
        }
        stepped
    }

    /// Applies what the user did to the stack; whether anything that shows changed. The pointer
    /// and the hotkey fan nothing out while the window is closed, which `window_closed` says.
    pub fn toast_input(&mut self, input: ToastInput, window_closed: bool) -> bool {
        let before = self.stack.stack();
        let now = self.clock;
        let empty = self.stack.entries().is_empty();
        match input {
            ToastInput::Dismiss(id) => {
                let present = self.stack.entries().iter().any(|e| e.id == id);
                if !present || self.details.is_some() {
                    debug!(id, present, "toast close ignored");
                    return false;
                }
                self.step(ToastEvent::Dismissed { id: Some(id), now });
                return true;
            }
            ToastInput::Pointer(true) => {
                if empty || window_closed {
                    return false;
                }
                self.step(ToastEvent::PointerOver { now });
            }
            // A modal from the stack would hand focus back to a card folded behind the front.
            ToastInput::Pointer(false) => {
                if self.details.is_some() {
                    return false;
                }
                self.step(ToastEvent::PointerLeft { now });
            }
            ToastInput::Hotkey => {
                if empty || window_closed || self.details.is_some() {
                    return false;
                }
                self.step(ToastEvent::Hotkey { now });
            }
            ToastInput::Escape => {
                self.step(ToastEvent::Escape { now });
            }
        }
        self.stack.stack() != before
    }

    /// Runs the stack's clock one second; true when a toast closed. The clock stands still
    /// while the hold is on.
    pub fn tick_toasts(&mut self) -> bool {
        if self.toast_hold().is_some() {
            return false;
        }
        self.clock += 1.0;
        let now = self.clock;
        self.step(ToastEvent::Tick { now }).closed
    }

    /// Folds the stack as the pointer leaving it would; the pointer can't be over a closed
    /// window.
    pub fn fold_toasts(&mut self) {
        let now = self.clock;
        self.step(ToastEvent::PointerLeft { now });
    }

    /// Where the stack stands now, for [`Notices::settle`] after an input.
    pub fn mark(&self) -> ToastMark {
        ToastMark {
            front: self.stack.front().map(|entry| entry.id),
            pulse: self.next_pulse,
        }
    }

    /// Shows what waited for the hold, once it is off; true when a card arrived or rang since
    /// `before`.
    pub fn settle(&mut self, before: ToastMark) -> bool {
        if self.toast_hold().is_none() && !self.held.is_empty() {
            let held = std::mem::take(&mut self.held);
            debug!(count = held.len(), "showing the toasts the details held");
            for toast in held {
                self.show_toast(toast.kind, toast.title, toast.text);
            }
        }
        self.mark() != before
    }

    /// Opens the details modal on `text`. A `toast` that names a card still in the stack holds
    /// new toasts until the modal closes. Details shown over open ones keep the card the modal
    /// first opened from, the card it hands focus back to.
    pub fn show_details(&mut self, title: String, text: &str, toast: Option<u64>) {
        let toast = match &self.details {
            Some(open) => open.toast,
            None => toast.filter(|id| self.stack.entries().iter().any(|e| e.id == *id)),
        };
        debug!(title = %title, chars = text.chars().count(), ?toast, "showing error details");
        self.details = Some(ErrorDetails {
            title,
            text: display_lines(text),
            copied_until: None,
            toast,
        });
    }

    /// Closes the details modal; false when none was open.
    pub fn close_details(&mut self) -> bool {
        self.details.take().is_some()
    }

    /// The modal's text reached the clipboard at `now`; false when no modal is open.
    pub fn details_copied(&mut self, now: DateTime<Utc>) -> bool {
        match &mut self.details {
            Some(details) => {
                details.copied_until = Some(now + FEEDBACK_FOR);
                true
            }
            None => false,
        }
    }

    /// Ends the "Copied" label once its time is up; true when that changed what shows.
    pub fn tick_details(&mut self, now: DateTime<Utc>) -> bool {
        let Some(details) = &mut self.details else {
            return false;
        };
        let due = details.copied_until.is_some_and(|until| now >= until);
        if due {
            details.copied_until = None;
        }
        due
    }
}

#[cfg(test)]
mod tests;
