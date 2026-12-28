//! The widths of the sidebar and the inspectors, fitted to the window.

use super::{AppState, ListSection};
use common_gui_rune::panes::{PaneFit, fit, hold_shown};
use rune_kit::PaneState;

impl AppState {
    /// The widths the sidebar and the inspector of the section in view show at in a window
    /// `window` points wide.
    pub fn pane_fit(&self, window: f32) -> PaneFit {
        let inspector = self.section.list().map(|section| match section {
            ListSection::Read => &self.read.inspector.pane,
            ListSection::Export => &self.archive.inspector.pane,
        });
        fit(window, &self.sidebar, inspector)
    }

    /// The sidebar, its stored width first lowered to the width it shows at `window_width`, so a
    /// drag on its edge starts from what the user sees.
    pub fn held_pane(&mut self) -> &mut PaneState {
        let shown = self
            .window_width
            .map(|window| self.pane_fit(window).sidebar);
        hold_shown(&mut self.sidebar, shown);
        &mut self.sidebar
    }

    /// The Read inspector, held like [`held_pane`](Self::held_pane) holds the sidebar.
    pub fn held_inspector(&mut self) -> &mut PaneState {
        let shown = self.shown_inspector();
        hold_shown(&mut self.read.inspector.pane, shown);
        &mut self.read.inspector.pane
    }

    /// The Export inspector, held the same way.
    pub fn held_export_inspector(&mut self) -> &mut PaneState {
        let shown = self.shown_inspector();
        hold_shown(&mut self.archive.inspector.pane, shown);
        &mut self.archive.inspector.pane
    }

    /// The width the inspector of the section in view shows at.
    fn shown_inspector(&self) -> Option<f32> {
        self.window_width
            .and_then(|window| self.pane_fit(window).inspector)
    }
}
