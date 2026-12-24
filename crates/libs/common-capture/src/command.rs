//! The commands every running capture takes.

use crate::filters::CaptureFilters;

/// A command for a running capture: stop it, or replace its filters.
pub trait CaptureCommand: Send + 'static {
    /// The command that stops the capture.
    fn stop() -> Self;

    /// The command that replaces the capture's filters with `filters`.
    fn update_filters(filters: CaptureFilters) -> Self;
}
