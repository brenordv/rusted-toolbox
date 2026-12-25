//! A side pane's form over the block that acts on it: the form scrolls when the pane is too short
//! for it, and the block stays in view.

use super::hairline;
use crate::scroll::ScrollMemory;
use crate::tokens::{ISSUE_ROOM, SPACE_LG, SPACE_MD, SPACE_SM, SPACE_XS};
use rune::{Cx, El, col};
use rune_kit::{Kit, ScrollBar, popover};

/// The block under the form of a [`form_pane`].
pub const FORM_ACTIONS_KEY: &str = "form-actions";
/// The hairline between a form that does not fit its [`form_pane`] and the block under it.
pub const FORM_EDGE_KEY: &str = "form-edge";

/// The keys of a [`form_pane`]'s form.
#[derive(Clone, Copy, Debug)]
pub struct FormPaneKeys {
    /// The form's column; its laid-out height is what the whole form needs.
    pub form: &'static str,
    /// The viewport the form scrolls in.
    pub scroll: &'static str,
}

/// `form`, a column of fields, over `actions`, its buttons and what they say of themselves. A
/// form taller than the pane scrolls, under a hairline, and a field that takes the focus from
/// the keyboard shows with its issue. `scroll` keeps the form's offset while the pane is away.
///
/// The parent must bound the pane's height.
pub fn form_pane<S>(
    cx: &Cx<S>,
    k: &Kit,
    keys: FormPaneKeys,
    form: El,
    actions: Vec<El>,
    scroll: Option<&ScrollMemory>,
) -> El {
    let form = form
        .key(keys.form)
        .w_full()
        .gap(SPACE_MD)
        .px(SPACE_LG)
        // With the actions' own top padding this is `SPACE_MD`; the part inside the viewport
        // keeps the last field's focus ring whole.
        .pb(SPACE_XS);
    let mut block = col()
        .key(FORM_ACTIONS_KEY)
        .w_full()
        .gap(SPACE_MD)
        .px(SPACE_LG)
        .pt(SPACE_SM)
        // Keeps the last line off the window's edge when the form takes all the height left.
        .pb(SPACE_XS)
        .children(actions);
    if overflows(cx, keys) {
        block = block.child(hairline(k).key(FORM_EDGE_KEY).pin(
            Some(0.0),
            Some(0.0),
            Some(0.0),
            None,
        ));
    }
    let mut viewport = popover::fit_scroll(form)
        .key(keys.scroll)
        .scroll_margin(ISSUE_ROOM);
    if let Some(scroll) = scroll {
        viewport = scroll.watch(viewport);
    }
    col()
        .w_full()
        .h_full()
        .min_h(0.0)
        .child(viewport.scroll_bar(k))
        .child(block)
}

/// Whether the form is taller than the viewport it was last laid out in.
fn overflows<S>(cx: &Cx<S>, keys: FormPaneKeys) -> bool {
    let height = |key| cx.layout_with(key, |rect| rect[3]);
    match (height(keys.form), height(keys.scroll)) {
        (Some(form), Some(viewport)) => form > viewport + 0.5,
        (None, _) | (_, None) => false,
    }
}
