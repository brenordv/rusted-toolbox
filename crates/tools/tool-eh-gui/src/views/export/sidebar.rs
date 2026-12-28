//! The Export sidebar: the archive search form.

use crate::app::dispatch;
use crate::archive::ArchiveInput;
use crate::state::{AppState, Input};
use common_gui_capture::rules::RulesForm;
use common_gui_capture::views::rules::{RulesSlot, rules_fields};
use common_gui_rune::parts;
use common_gui_rune::tokens::{SPACE_LG, SPACE_MD, SPACE_SM};
use rune::{El, col, row};
use rune_kit::{Button, ButtonVariant, Kit};

/// The archive search's draft.
struct ExportRules;

impl RulesSlot<AppState> for ExportRules {
    fn form(s: &AppState) -> &RulesForm {
        &s.archive.form
    }

    fn form_mut(s: &mut AppState) -> &mut RulesForm {
        &mut s.archive.form
    }
}

pub fn sidebar(s: &AppState, k: &Kit, layer: &mut Vec<El>) -> El {
    let archive = &s.archive;
    let issues = archive.form.parsed().err().unwrap_or_default();
    let form = col()
        .key("archive-search")
        .gap(SPACE_MD)
        .px(SPACE_LG)
        .child(parts::section_header(k, "Search archive"))
        .child(parts::caption(
            k,
            "Find archived messages by enqueue time, text, or both.",
        ));
    let search = Button::new("Search")
        .variant(if archive.fetch_in_flight() {
            ButtonVariant::Loading
        } else {
            ButtonVariant::Submit
        })
        .disabled(!archive.searchable())
        .on_press(|s: &mut AppState| dispatch(s, Input::Archive(ArchiveInput::SearchPressed)))
        .build(k)
        .key("archive-search-button");
    let clear = Button::new("Clear")
        .variant(ButtonVariant::Ghost)
        .on_press(|s: &mut AppState| dispatch(s, Input::Archive(ArchiveInput::ClearForm)))
        .build(k)
        .key("archive-clear");
    rules_fields::<_, ExportRules>(s, k, layer, &issues, form)
        .child(row().gap(SPACE_SM).child(search).child(clear))
        .child(parts::caption(k, "Works without a connection."))
}
