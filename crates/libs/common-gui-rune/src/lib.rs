//! The tool-neutral part of the workspace's Rune design system: the two kits with their
//! overrides, the surface ladder, tokens, motion roles, the parts the kit lacks, the toasts and
//! error details of a workspace window, the Lucide icons, the system appearance, and a window
//! watch for small apps.
//!
//! A view takes a `Kit` from [`Theme::kit`] and the tokens here, and never builds a color or a
//! spring of its own. A color, size, radius, or spring literal belongs in this crate or in a
//! tool's own design module, never in a view.

pub mod appearance;
#[cfg(any(test, feature = "test-harness"))]
pub mod contrast;
mod ds;
pub mod icons;
pub mod keys;
pub mod metrics;
pub mod motion;
pub mod notices;
pub mod panes;
pub mod parts;
pub mod scroll;
#[cfg(any(test, feature = "test-harness"))]
pub mod test_harness;
pub mod text;
mod theme;
pub mod toast;
pub mod tokens;
pub mod window;

pub use ds::{
    Ds, Surface, drop_fill, floating_tint, selected_secondary_text, selection_fill, surface,
};
pub use theme::Theme;
