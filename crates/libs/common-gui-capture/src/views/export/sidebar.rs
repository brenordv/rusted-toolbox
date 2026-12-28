//! The archive search sidebar: the search form over the row that runs it.

use super::{ArchiveHost, ArchiveWords};
use crate::archive::ArchiveInput;
use crate::list::ListRecord;
use crate::rules::RulesForm;
use crate::views::rules::{RulesSlot, rules_fields};
use common_gui_rune::keys::is_submit;
use common_gui_rune::parts::{self, FormPaneKeys, KeepsFocus, form_pane};
use common_gui_rune::tokens::SPACE_SM;
use rune::{Cx, El, KeyEvent, Tx, col, row};
use rune_kit::{Button, ButtonVariant, Kit};
use std::marker::PhantomData;

/// The form's column.
pub(super) const FORM_KEY: &str = "archive-search";
/// The viewport the form scrolls in.
pub const FORM_SCROLL_KEY: &str = "archive-search-scroll";

/// The archive search's draft in its host.
struct ArchiveRules<R>(PhantomData<R>);

impl<S: ArchiveHost<R>, R: ListRecord> RulesSlot<S> for ArchiveRules<R> {
    fn form(s: &S) -> &RulesForm {
        &s.archive().form
    }

    fn form_mut(s: &mut S) -> &mut RulesForm {
        &mut s.archive_mut().form
    }

    fn submitted(s: &mut S) {
        s.archive_input(ArchiveInput::SearchPressed);
    }
}

/// The key hook of a field that an app adds to the search form: a fresh Return starts the search,
/// as it does in the form's own fields. True when `key` was one.
pub fn search_on_return<S: ArchiveHost<R>, R: ListRecord>(
    s: &mut S,
    key: &KeyEvent,
    tx: &mut Tx,
) -> bool {
    let submit = is_submit(key, tx);
    if submit {
        s.archive_input(ArchiveInput::SearchPressed);
    }
    submit
}

/// The search form in a [`form_pane`] over Search and Clear. The form is a header, the tool's
/// caption, the rules fields, and `extra`, a field of the app's own. `extra_ok` is false while
/// `extra` holds an issue, which disables Search; the app refuses the press in that state too.
/// A fresh Return in a field of the form searches; `extra` does it with [`search_on_return`].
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
        .key("archive-search-button")
        .keep_focus_while(archive.fetch_in_flight());
    let clear = Button::new("Clear")
        .variant(ButtonVariant::Ghost)
        .on_press(|s: &mut S| s.archive_input(ArchiveInput::ClearForm))
        .build(k)
        .key("archive-clear");
    let keys = FormPaneKeys {
        form: FORM_KEY,
        scroll: FORM_SCROLL_KEY,
    };
    let actions = vec![
        row().gap(SPACE_SM).child(search).child(clear),
        parts::caption(k, "Works without a connection."),
    ];
    form_pane(cx, k, keys, form, actions, s.search_scroll())
}
