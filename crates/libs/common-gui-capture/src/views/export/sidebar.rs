//! The archive search sidebar: the search form over the row that runs it.

use super::{ArchiveHost, ArchiveWords};
use crate::archive::ArchiveInput;
use crate::list::ListRecord;
use crate::rules::RulesForm;
use crate::views::rules::{RulesSlot, rules_fields};
use common_gui_rune::parts;
use common_gui_rune::tokens::{SPACE_LG, SPACE_MD, SPACE_SM, SPACE_XS};
use rune::{Cx, El, col, row};
use rune_kit::{Button, ButtonVariant, Kit, ScrollBar, popover};
use std::marker::PhantomData;

/// The form's column; its laid-out height is what the whole form needs.
pub(super) const FORM_KEY: &str = "archive-search";
/// The viewport the form scrolls in.
pub const FORM_SCROLL_KEY: &str = "archive-search-scroll";
/// The block under the form, with Search and Clear.
pub(super) const ACTIONS_KEY: &str = "archive-search-actions";
/// The hairline between a form that does not fit and the block under it.
pub(super) const EDGE_KEY: &str = "archive-search-edge";

/// The room the form's scroll keeps under a field that takes focus from the keyboard or is
/// typed in, so the field's issue shows with it. It holds an issue of four lines, the length of
/// a regular expression's parse error.
const ISSUE_ROOM: f32 = 96.0;

/// The archive search's draft in its host.
struct ArchiveRules<R>(PhantomData<R>);

impl<S: ArchiveHost<R>, R: ListRecord> RulesSlot<S> for ArchiveRules<R> {
    fn form(s: &S) -> &RulesForm {
        &s.archive().form
    }

    fn form_mut(s: &mut S) -> &mut RulesForm {
        &mut s.archive_mut().form
    }
}

/// The search form, then Search and Clear. The form is a header, the tool's caption, the rules
/// fields, and `extra`, a field of the app's own; it scrolls when the sidebar is too short for
/// it, under a hairline, while the buttons stay in view. `extra_ok` is false while `extra` holds
/// an issue, which disables Search; the app refuses the press in that state too.
///
/// The parent must bound the sidebar's height.
pub fn export_sidebar<S: ArchiveHost<R>, R: ListRecord>(
    s: &S,
    cx: &Cx<S>,
    k: &Kit,
    layer: &mut Vec<El>,
    words: &ArchiveWords,
    extra: Option<El>,
    extra_ok: bool,
) -> El {
    let archive = s.archive();
    let issues = archive.form.parsed().err().unwrap_or_default();
    let form = col()
        .key(FORM_KEY)
        .w_full()
        .gap(SPACE_MD)
        .px(SPACE_LG)
        // With the actions' own top padding this is `SPACE_MD`; the part inside the viewport
        // keeps the last field's focus ring whole.
        .pb(SPACE_XS)
        .child(parts::section_header(k, "Search archive"))
        .child(parts::caption(k, words.sidebar_caption));
    let mut form = rules_fields::<S, ArchiveRules<R>>(s, k, layer, &issues, form);
    if let Some(extra) = extra {
        form = form.child(extra);
    }
    let search = Button::new("Search")
        .variant(if archive.fetch_in_flight() {
            ButtonVariant::Loading
        } else {
            ButtonVariant::Submit
        })
        .disabled(!(archive.searchable() && extra_ok))
        .on_press(|s: &mut S| s.archive_input(ArchiveInput::SearchPressed))
        .build(k)
        .key("archive-search-button");
    let clear = Button::new("Clear")
        .variant(ButtonVariant::Ghost)
        .on_press(|s: &mut S| s.archive_input(ArchiveInput::ClearForm))
        .build(k)
        .key("archive-clear");
    let mut actions = col()
        .key(ACTIONS_KEY)
        .w_full()
        .gap(SPACE_MD)
        .px(SPACE_LG)
        .pt(SPACE_SM)
        // Keeps the caption off the window's edge when the form takes all the height left.
        .pb(SPACE_XS)
        .child(row().gap(SPACE_SM).child(search).child(clear))
        .child(parts::caption(k, "Works without a connection."));
    if overflows(cx) {
        actions = actions.child(parts::hairline(k).key(EDGE_KEY).pin(
            Some(0.0),
            Some(0.0),
            Some(0.0),
            None,
        ));
    }
    let mut viewport = popover::fit_scroll(form)
        .key(FORM_SCROLL_KEY)
        .scroll_margin(ISSUE_ROOM);
    if let Some(scroll) = s.search_scroll() {
        viewport = scroll.watch(viewport);
    }
    col()
        .w_full()
        .h_full()
        .min_h(0.0)
        .child(viewport.scroll_bar(k))
        .child(actions)
}

/// Whether the form is taller than the viewport it was last laid out in.
fn overflows<S>(cx: &Cx<S>) -> bool {
    let height = |key| cx.layout_with(key, |rect| rect[3]);
    match (height(FORM_KEY), height(FORM_SCROLL_KEY)) {
        (Some(form), Some(viewport)) => form > viewport + 0.5,
        (None, _) | (_, None) => false,
    }
}
