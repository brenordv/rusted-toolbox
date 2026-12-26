//! What eh-gui adds to the shared design system, `common-gui-rune`: its own columns and sizes,
//! and a part only its connect sheet draws. Views take a [`Kit`] from
//! [`Ds::kit`](common_gui_rune::Ds::kit), use the shared tokens, motion roles, and parts, and
//! never build a color or a spring of their own.
//!
//! Review rules (each is a defect):
//!
//! 1. A color, size, radius, shadow, or spring literal outside `design/` and `common-gui-rune`.
//! 2. An animation outside the motion roles, or a spring instead of a role.
//! 3. Any bounce; any per-row arrival animation; a number that animates more than once a second.
//! 4. More than one `Submit` button on a surface; tint on anything neither interactive nor live.
//! 5. Frosted material anywhere except the floating overlays.
//! 6. A text style outside `common_gui_rune::tokens`' type roles; a copyable value not in
//!    `TYPE_MONO`.
//! 7. File, network, or archive work in a view, a handler, or `on_close`.
//! 8. A toast for something the UI already shows; a credential reaching the clipboard.

use common_gui_rune::tokens::TYPE_MONO;
use rune::{El, text};
use rune_kit::Kit;

/// Message list column widths; the preview takes the rest.
pub const COLUMN_ENQUEUED: f32 = 104.0;
pub const COLUMN_PARTITION: f32 = 64.0;
pub const COLUMN_SEQUENCE: f32 = 88.0;
/// The lines the Send properties editor shows before it scrolls; the box never grows past them.
pub const PROPERTY_LINES: f32 = 4.0;

/// An example value on its own line under a hint: muted monospace that breaks anywhere, since a
/// value such as a connection string has no spaces to break at. Not selectable: it shows the
/// shape of a value, not one to copy.
pub fn example(k: &Kit, line: &str) -> El {
    text(line)
        .font(TYPE_MONO)
        .color(k.c.text_muted)
        .wrap_anywhere()
}

#[cfg(test)]
mod tests;
