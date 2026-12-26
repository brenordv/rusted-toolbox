//! The content minimum: how wide a workspace window's side panes show beside a content area that
//! keeps [`CONTENT_MIN`], and the width a drag on a pane's edge starts from.

use crate::tokens::{CONTENT_MIN, FRAME_INSET};
use rune_kit::PaneState;

/// Pane widths as shown.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PaneFit {
    pub sidebar: f32,
    /// `None` for a section without an inspector.
    pub inspector: Option<f32>,
}

/// Shown widths for `sidebar` and `inspector` in a window `window` points wide, so the content
/// keeps [`CONTENT_MIN`]: the inspector gives way first, down to its minimum, then the sidebar,
/// down to its own. Whole points, never above a stored width or below a pane's minimum. A
/// closed pane's width is its stored one.
pub fn fit(window: f32, sidebar: &PaneState, inspector: Option<&PaneState>) -> PaneFit {
    let open_inspector = inspector.filter(|pane| pane.is_open());
    let sides_without_pane =
        f32::from(u8::from(!sidebar.is_open()) + u8::from(open_inspector.is_none()));
    let need = sidebar.shown_width()
        + inspector.map_or(0.0, PaneState::shown_width)
        + FRAME_INSET * sides_without_pane
        + CONTENT_MIN;
    let mut excess = (need - window).max(0.0);
    let inspector_width = inspector.map(|pane| match open_inspector {
        Some(open) => give_way(open, &mut excess),
        None => pane.width(),
    });
    let sidebar_width = if sidebar.is_open() {
        give_way(sidebar, &mut excess)
    } else {
        sidebar.width()
    };
    PaneFit {
        sidebar: sidebar_width,
        inspector: inspector_width,
    }
}

/// `pane`'s width after giving up as much of `excess` as its minimum allows, floored to a whole
/// point; what it gave comes off `excess`.
fn give_way(pane: &PaneState, excess: &mut f32) -> f32 {
    let given = excess.min(pane.width() - pane.min_width());
    *excess -= given;
    (pane.width() - given).floor().max(pane.min_width())
}

/// Lowers `pane`'s stored width to `shown`, the width it shows at, so a drag on its edge starts
/// where the edge is; `None` (no layout yet) leaves it as stored.
pub fn hold_shown(pane: &mut PaneState, shown: Option<f32>) {
    if let Some(shown) = shown {
        pane.set_width(shown);
    }
}

#[cfg(test)]
mod tests;
