//! The window's toasts, and how a commit that shows one moves.

use super::{AppState, Motion, Outcome};
use common_gui_rune::notices::{Notices, ToastBody, ToastKind, ToastMark};
use rune_kit::ToastStack;

/// A commit that shows a toast moves, though no input may have caused it; one that asked to
/// land at once still does.
fn toast_motion(motion: Motion) -> Motion {
    match motion {
        Motion::Still | Motion::Animated => Motion::Animated,
        Motion::Instant => Motion::Instant,
    }
}

impl AppState {
    /// The toasts and the error details modal.
    pub fn notices(&self) -> &Notices {
        &self.notices
    }

    /// The toasts, oldest first.
    pub fn toasts(&self) -> &ToastStack<ToastBody> {
        self.notices.toasts()
    }

    /// The card the open details modal came from, while it is open: new toasts wait and the
    /// clock stops until it closes, so that card stays.
    pub fn toast_hold(&self) -> Option<u64> {
        self.notices.toast_hold()
    }

    /// How many toasts wait for the hold to end.
    pub fn held_toasts(&self) -> usize {
        self.notices.held_toasts()
    }

    /// The stack's clock, in seconds.
    pub fn toast_clock(&self) -> f64 {
        self.notices.toast_clock()
    }

    /// Shows a toast, or holds it while the details modal of another is open.
    pub fn toast(&mut self, kind: ToastKind, text: String) {
        self.notices.toast(kind, text);
    }

    /// [`AppState::toast`] with its own `title` in place of its kind's, when given.
    pub fn toast_titled(&mut self, kind: ToastKind, title: Option<&'static str>, text: String) {
        self.notices.toast_titled(kind, title, text);
    }

    /// Shows what waited for the hold, once it is off; then, when a card arrived or rang since
    /// `before`, the commit changes and moves.
    pub(super) fn settle_toasts(&mut self, before: ToastMark, out: &mut Outcome) {
        if self.notices.settle(before) {
            out.changed = true;
            out.motion = toast_motion(out.motion);
        }
    }
}

#[cfg(test)]
mod tests;
