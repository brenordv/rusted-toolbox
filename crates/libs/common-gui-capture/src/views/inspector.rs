//! The inspector pane: the selected message's title, metadata, and body, copy, and export. The
//! app gives the title, the time line, the badge, and the metadata of its record.

use super::list::{ListHost, copy_selected_body};
use super::whole_text_tooltip;
use crate::body::ShownBody;
use crate::inspector::{
    ExportPhase, FeedbackKind, InspectorInput, InspectorState, export_file_name, record_json,
};
use crate::list::{ListRecord, Selected};
use common_capture_store::export::ExportFormat;
use common_gui_rune::parts::{self, KeepsFocus, LabelSide};
use common_gui_rune::tokens::{SPACE_LG, SPACE_MD, SPACE_SM, TYPE_MONO, TYPE_TITLE};
use rune::{El, FileDialogOptions, ScrollSpec, Tx, col, el, row, text};
use rune_kit::{
    Button, ButtonVariant, IconButton, IconButtonVariant, Kit, ScrollBar, SegmentedControl,
};

/// The export formats in picker order, with their labels.
pub const FORMATS: [ExportFormat; 3] = [ExportFormat::Txt, ExportFormat::Csv, ExportFormat::Json];
pub const FORMAT_LABELS: [&str; 3] = ["txt", "csv", "json"];
/// The caption under a csv pick.
pub const CSV_CAPTION: &str =
    "Spreadsheet apps may run cells that start with =, +, - or @ as formulas.";

/// An inspector's title: `lead` is cut in its middle when the row is too narrow for it, with
/// the whole of it as the tooltip; `tail` follows it and is never cut.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TitleParts {
    pub lead: String,
    pub tail: String,
}

/// What an inspector shows of an app's record, held in a `static` per section.
pub struct InspectorSpec<R: ListRecord> {
    pub title: fn(&R) -> TitleParts,
    /// The line under the title: when the record was sent or received.
    pub time_line: fn(&R) -> String,
    /// A warning for a body that is not the exact payload.
    pub badge: fn(&R) -> Option<&'static str>,
    /// The metadata card.
    pub metadata: fn(&Kit, &Selected<R>) -> El,
    /// The name the save dialog offers for the record's file, without its extension.
    pub file_stem: fn(&R) -> String,
    /// The Metadata switch's key.
    pub metadata_switch_key: &'static str,
    /// The key of the viewport the inspector scrolls in, one for each section, so no section
    /// shows its inspector where another one was scrolled to.
    pub scroll_key: &'static str,
}

/// An app state whose message lists each have an inspector.
pub trait InspectorHost<R: ListRecord>: ListHost<R> {
    fn inspector_mut(&mut self, section: Self::Section) -> &mut InspectorState<R>;

    /// Applies `input` to `section`'s inspector and runs what it asks for.
    fn inspector_input(&mut self, section: Self::Section, input: InspectorInput<R::Key>);
}

/// The inspector pane's content: `section`'s selected message, or nothing while none is
/// selected (the pane is closed then).
pub fn inspector_pane<S: InspectorHost<R>, R: ListRecord>(
    s: &S,
    k: &Kit,
    section: S::Section,
    spec: &'static InspectorSpec<R>,
) -> El {
    let state = s.inspector(section);
    let Some(selected) = &state.selected else {
        return el().key("inspector-empty");
    };
    let message = selected.message.as_ref();
    let close = IconButton::new(k.glyph.close)
        .variant(IconButtonVariant::Ghost)
        .label("Close")
        .on_press(move |s: &mut S| s.clear_selection(section))
        .build(k)
        .key("inspector-close");
    let mut pane = col()
        .key("inspector")
        .w_full()
        .gap(SPACE_MD)
        .padding(SPACE_LG)
        .child(
            row()
                .w_full()
                .gap(SPACE_SM)
                .center_y()
                .child(title(k, &(spec.title)(message)))
                .child(close),
        )
        .child(
            text((spec.time_line)(message))
                .font(TYPE_MONO)
                .color(k.c.text_muted)
                .wrap()
                .selectable(true),
        );
    if let Some(badge) = (spec.badge)(message) {
        pane = pane.child(parts::warning_badge(k, badge));
    }
    let pane = pane
        .child((spec.metadata)(k, selected))
        .child(actions::<S, R>(state, k, selected, section))
        .child(export::<S, R>(state, k, section, spec))
        .child(body(k, selected.shown()));
    let viewport = col()
        .key(spec.scroll_key)
        .w_full()
        .h_full()
        .min_h(0.0)
        .scroll(ScrollSpec {
            stick_bottom: false,
        })
        .child(pane);
    state.scroll.watch(viewport).scroll_bar(k)
}

/// The title taking the row's free width: the lead, then the tail right beside it.
fn title(k: &Kit, title: &TitleParts) -> El {
    let part = |value: &str| text(value).font(TYPE_TITLE).color(k.c.text_base);
    let lead = part(&title.lead)
        .min_w(0.0)
        .shrink()
        .truncate_middle()
        .help_when_truncated(whole_text_tooltip(&title.lead));
    let mut line = row()
        .key("inspector-title")
        .grow(1.0)
        .min_w(0.0)
        .child(lead);
    if !title.tail.is_empty() {
        line = line.child(part(&title.tail));
    }
    line
}

fn actions<S: InspectorHost<R>, R: ListRecord>(
    state: &InspectorState<R>,
    k: &Kit,
    selected: &Selected<R>,
    section: S::Section,
) -> El {
    let shows = |kind| {
        state
            .feedback
            .as_ref()
            .is_some_and(|feedback| feedback.shows(&selected.key, kind))
    };
    let label =
        |kind, idle: &'static str, done: &'static str| if shows(kind) { done } else { idle };
    row()
        .gap(SPACE_SM)
        .child(
            Button::new(label(FeedbackKind::CopiedBody, "Copy body", "Copied"))
                .variant(ButtonVariant::Neutral)
                .icon(if shows(FeedbackKind::CopiedBody) {
                    k.glyph.check
                } else {
                    k.glyph.copy
                })
                .on_press(move |s: &mut S, tx: &mut Tx| {
                    copy_selected_body(s, tx, section);
                })
                .build(k)
                .key("copy-body"),
        )
        .child(
            Button::new(label(FeedbackKind::CopiedJson, "Copy as JSON", "Copied"))
                .variant(ButtonVariant::Neutral)
                .on_press(move |s: &mut S, tx: &mut Tx| copy_json(s, tx, section))
                .build(k)
                .key("copy-json"),
        )
}

fn copy_json<S: InspectorHost<R>, R: ListRecord>(s: &mut S, tx: &mut Tx, section: S::Section) {
    let Some(selected) = &s.inspector(section).selected else {
        return;
    };
    match record_json(selected.message.as_ref()) {
        Ok(json) => {
            tx.copy(json);
            s.copied(section, FeedbackKind::CopiedJson);
        }
        Err(error) => s.inspector_input(section, InspectorInput::CopyFailed(error)),
    }
}

fn export<S: InspectorHost<R>, R: ListRecord>(
    state: &InspectorState<R>,
    k: &Kit,
    section: S::Section,
    spec: &'static InspectorSpec<R>,
) -> El {
    let index = FORMATS.iter().position(|format| *format == state.format);
    let exported = state.selected.as_ref().is_some_and(|selected| {
        state
            .feedback
            .as_ref()
            .is_some_and(|feedback| feedback.shows(&selected.key, FeedbackKind::Exported))
    });
    let label = match (&state.export, exported) {
        (ExportPhase::Running { .. }, _) => "Exporting",
        (ExportPhase::Idle | ExportPhase::Picking { .. }, true) => "Exported",
        (ExportPhase::Idle | ExportPhase::Picking { .. }, false) => "Export…",
    };
    let mut group = col()
        .key("export-one")
        .gap(SPACE_SM)
        .w_full()
        .child(
            row()
                .gap(SPACE_SM)
                .center_y()
                .child(
                    SegmentedControl::new(&FORMAT_LABELS, index)
                        .label("Export format")
                        .fit()
                        .on_pick(move |s: &mut S, index: usize, _| {
                            if let Some(format) = FORMATS.get(index) {
                                s.inspector_mut(section).format = *format;
                            }
                        })
                        .build(k),
                )
                .child(parts::labeled_switch(
                    k,
                    spec.metadata_switch_key,
                    "Metadata",
                    LabelSide::Leading,
                    state.metadata,
                    move |s: &mut S| {
                        let inspector = s.inspector_mut(section);
                        inspector.metadata = !inspector.metadata;
                    },
                )),
        )
        .child(
            Button::new(label)
                .variant(ButtonVariant::Outline)
                .disabled(!state.export.is_idle())
                .on_press(move |s: &mut S, tx: &mut Tx| {
                    open_export_dialog(s, tx, section, spec.file_stem);
                })
                .build(k)
                .key("export-message")
                .keep_focus_while(!state.export.is_idle()),
        );
    if state.format == ExportFormat::Csv {
        group = group.child(parts::caption(k, CSV_CAPTION));
    }
    group
}

/// Starts an export of the selection and opens the save dialog for it, offering the name
/// `file_stem` gives; does nothing while an export is already picking or writing.
fn open_export_dialog<S: InspectorHost<R>, R: ListRecord>(
    s: &mut S,
    tx: &mut Tx,
    section: S::Section,
    file_stem: fn(&R) -> String,
) {
    if !s.inspector(section).export.is_idle() {
        return;
    }
    s.inspector_input(section, InspectorInput::ExportPressed);
    let state = s.inspector(section);
    let (owner, key, format) = match &state.export {
        ExportPhase::Picking {
            owner, key, picks, ..
        } => (*owner, key.clone(), picks.format),
        ExportPhase::Idle | ExportPhase::Running { .. } => return,
    };
    let file_name = state
        .selected
        .as_ref()
        .map(|selected| export_file_name(&file_stem(&selected.message), format));
    let options = FileDialogOptions {
        title: "Export the message".to_owned(),
        file_name,
        ..FileDialogOptions::default()
    };
    tx.save_file(options, move |s: &mut S, answer, _| {
        let answer = answer.map_err(|error| error.to_string());
        s.inspector_input(
            section,
            InspectorInput::ExportAnswered { owner, key, answer },
        );
    });
}

fn body(k: &Kit, shown: &ShownBody) -> El {
    let mut area = col().key("inspector-body").w_full().gap(SPACE_SM);
    if let Some(caption) = shown.caption() {
        area = area.child(parts::caption(k, caption));
    }
    area.child(parts::body_text(k, shown.text()))
}

#[cfg(test)]
mod tests;
