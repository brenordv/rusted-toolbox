//! The bulk export bar: export every match of the last search, with its options, its live
//! counts, Cancel, and the result.

use super::{ArchiveHost, show_details};
use crate::archive::{ArchiveInput, BulkExport, Results, counts_line, run_failed, stopped_text};
use crate::list::ListRecord;
use crate::views::inspector::{CSV_CAPTION, FORMAT_LABELS, FORMATS};
use common_capture_store::export::{ExportFormat, ExportOutcome};
use common_gui_rune::notices::details_button;
use common_gui_rune::parts::{self, KeepsFocus, LabelSide};
use common_gui_rune::tokens::{SPACE_MD, SPACE_SM, SPACE_XS};
use common_utils::string_utils::error_preview;
use rune::{El, FileDialogOptions, LiveRegion, Tx, col, row};
use rune_kit::{Button, ButtonVariant, Kit, Placement, SegmentedControl, Spinner, popover};

pub(super) const BAR_KEY: &str = "bulk-bar";
/// The live region that says which phase the export is in.
pub(super) const PHASE_KEY: &str = "bulk-phase";

/// The bar, when it shows: while an export runs or after it ended, and with results to export.
/// Its text wraps in a parent too narrow for one line.
pub fn bulk_bar<S: ArchiveHost<R>, R: ListRecord>(
    s: &S,
    k: &Kit,
    layer: &mut Vec<El>,
) -> Option<El> {
    let archive = s.archive();
    let children = match &archive.bulk {
        BulkExport::Idle => {
            let has_rows = match &archive.results {
                Results::Shown { rows, .. } => !rows.is_empty(),
                Results::NotSearched | Results::Loading { .. } | Results::Unavailable { .. } => {
                    false
                }
            };
            if !has_rows {
                return None;
            }
            idle(s, k, layer)
        }
        BulkExport::Running {
            counts,
            cancel_requested,
            ..
        } => {
            let (phrase, cancel) = if *cancel_requested {
                ("Canceling the export", "Canceling")
            } else {
                ("Exporting", "Cancel")
            };
            let spinner = Spinner::new().build(k).a11y_hidden();
            let counts = parts::live_numbers(k, &counts_line(counts))
                .wrap()
                .shrink()
                .min_w(0.0);
            vec![
                status(phase(phrase).pr(SPACE_MD).child(spinner), counts),
                Button::new(cancel)
                    .variant(ButtonVariant::Outline)
                    .disabled(*cancel_requested)
                    .on_press(|s: &mut S| s.archive_input(ArchiveInput::CancelBulk))
                    .build(k)
                    .key("bulk-cancel")
                    .keep_focus_while(*cancel_requested),
            ]
        }
        BulkExport::Done { result, .. } => {
            let mut summary = col().gap(SPACE_SM).shrink().min_w(0.0);
            let mut cut = false;
            match result {
                Ok(outcome) => {
                    let mut line = counts_line(outcome);
                    if outcome.cancelled {
                        line = format!("Canceled · {line}");
                    }
                    summary = summary.child(parts::live_numbers(k, &line).wrap());
                    if run_failed(result)
                        && let Some(error) = &outcome.first_error
                    {
                        let preview = error_preview(error);
                        cut = preview.cut;
                        summary = summary.child(error_line(k, &preview.shown));
                        if s.logs_to_file() {
                            summary = summary
                                .child(parts::caption(k, "Every failure is in the log file."));
                        }
                    }
                }
                Err(error) => {
                    let preview = error_preview(&stopped_text(error));
                    cut = preview.cut;
                    summary = summary.child(error_line(k, &preview.shown));
                }
            }
            let mut children = vec![status(phase(ended_phrase(result)), summary)];
            if cut {
                children.push(details_button(k, "bulk-details", open_bulk_error::<S, R>));
            }
            children.push(
                Button::new("Done")
                    .variant(ButtonVariant::Neutral)
                    .on_press(|s: &mut S| s.archive_input(ArchiveInput::DismissBulk))
                    .build(k)
                    .key("bulk-done"),
            );
            children
        }
    };
    let bar = parts::floating_bar(k, BAR_KEY, children)
        .max_w(720.0)
        .shrink()
        .min_w(0.0);
    Some(bar)
}

/// The live region that tells assistive technology `phrase`, a fixed one for each phase.
fn phase(phrase: &str) -> El {
    row()
        .key(PHASE_KEY)
        .role("status")
        .label(phrase)
        .live_region(LiveRegion::Polite)
}

/// `phase` with `text` beside it. The text stays out of the live region: it holds counts that
/// go up, and a region reads out every change inside it.
fn status(phase: El, text: El) -> El {
    row()
        .key("bulk-status")
        .shrink()
        .min_w(0.0)
        .center_y()
        .child(phase)
        .child(text)
}

/// The phrase for an export that ended with `result`.
fn ended_phrase(result: &Result<ExportOutcome, String>) -> &'static str {
    match result {
        Err(_) => "Export stopped",
        Ok(_) if run_failed(result) => "Export ended with failures",
        Ok(outcome) if outcome.cancelled => "Export canceled",
        Ok(_) => "Export complete",
    }
}

/// An error as a caption that breaks inside a word too, since a file path has no spaces.
fn error_line(k: &Kit, error: &str) -> El {
    parts::caption(k, error).wrap_anywhere()
}

/// Opens the whole first failure of the ended export; nothing once its result is gone.
fn open_bulk_error<S: ArchiveHost<R>, R: ListRecord>(s: &mut S, _: &mut Tx) {
    let (title, text) = match &s.archive().bulk {
        BulkExport::Done { result, .. } => match result {
            Ok(outcome) => match &outcome.first_error {
                Some(error) => ("The export failed", error.clone()),
                None => return,
            },
            Err(error) => ("The export stopped", stopped_text(error)),
        },
        BulkExport::Idle | BulkExport::Running { .. } => return,
    };
    show_details(s, title, text);
}

/// The export options' "Include metadata" switch.
pub const BULK_METADATA_KEY: &str = "bulk-metadata";
/// The export options' "One file per month" switch.
pub const CONDENSE_KEY: &str = "bulk-condense";
/// The export options' "Local time" switch.
pub const LOCAL_TIME_KEY: &str = "bulk-local-time";
/// The export options' "Skip already exported" switch.
pub const SKIP_EXPORTED_KEY: &str = "bulk-skip-exported";

/// The element the options popover anchors to.
const OPTIONS_ANCHOR: &str = "bulk-options-trigger";

fn close_options<S: ArchiveHost<R>, R: ListRecord>(s: &mut S) {
    s.archive_mut().options_open = false;
}

fn idle<S: ArchiveHost<R>, R: ListRecord>(s: &S, k: &Kit, layer: &mut Vec<El>) -> Vec<El> {
    let open = s.archive().options_open;
    let trigger = row().key(OPTIONS_ANCHOR).child(
        Button::new("Options")
            .variant(ButtonVariant::Ghost)
            .expanded(open)
            .on_press(|s: &mut S| {
                let archive = s.archive_mut();
                archive.options_open = !archive.options_open;
            })
            .build(k)
            .key("bulk-options"),
    );
    if open {
        layer.push(rune_kit::scrim("bulk-options-scrim", close_options::<S, R>));
        let panel = parts::form_popover(
            k,
            OPTIONS_ANCHOR,
            "Export options",
            options(s, k),
            close_options::<S, R>,
        );
        layer.push(popover::anchored(
            k,
            panel,
            OPTIONS_ANCHOR,
            Placement::Top,
            SPACE_XS,
        ));
    }
    vec![
        trigger,
        Button::new("Export all matches")
            .variant(ButtonVariant::Submit)
            .on_press(|s: &mut S| {
                close_options(s);
                s.archive_input(ArchiveInput::BulkExportPressed);
            })
            .build(k)
            .key("bulk-export"),
    ]
}

fn options<S: ArchiveHost<R>, R: ListRecord>(s: &S, k: &Kit) -> El {
    let options = &s.archive().options;
    let index = FORMATS.iter().position(|format| *format == options.format);
    let switch = |key: &str, label: &str, on: bool, toggle: fn(&mut S)| {
        parts::labeled_switch(k, key, label, LabelSide::Leading, on, toggle)
    };
    let destination = options.destination(&s.data_paths());
    let mut panel = col()
        .key("bulk-options-panel")
        .gap(SPACE_MD)
        .w_full()
        .child(
            SegmentedControl::new(&FORMAT_LABELS, index)
                .label("Format")
                .fit()
                .on_pick(|s: &mut S, index: usize, _| {
                    if let Some(format) = FORMATS.get(index) {
                        s.archive_mut().options.format = *format;
                    }
                })
                .build(k),
        );
    if options.format == ExportFormat::Csv {
        panel = panel.child(parts::caption(k, CSV_CAPTION));
    }
    panel
        .child(switch(
            BULK_METADATA_KEY,
            "Include metadata",
            options.metadata,
            |s| flip(&mut s.archive_mut().options.metadata),
        ))
        .child(switch(
            CONDENSE_KEY,
            "One file per month",
            options.condense,
            |s| flip(&mut s.archive_mut().options.condense),
        ))
        .child(switch(
            LOCAL_TIME_KEY,
            "Local time",
            options.local_time,
            |s| flip(&mut s.archive_mut().options.local_time),
        ))
        .child(switch(
            SKIP_EXPORTED_KEY,
            "Skip already exported",
            options.skip_exported,
            |s| flip(&mut s.archive_mut().options.skip_exported),
        ))
        .child(parts::caption(
            k,
            "An exported message is skipped when its file is in the destination. With One file per \
             month, every exported message is skipped.",
        ))
        .child(
            row()
                .w_full()
                .gap(SPACE_SM)
                .items_end()
                .child(
                    parts::detail_row(k, "Destination", &destination.display().to_string())
                        .grow(1.0)
                        .min_w(0.0),
                )
                .child(
                    Button::new("Change")
                        .variant(ButtonVariant::Outline)
                        .on_press(pick_destination::<S, R>)
                        .build(k)
                        .key("bulk-destination"),
                ),
        )
}

fn flip(on: &mut bool) {
    *on = !*on;
}

fn pick_destination<S: ArchiveHost<R>, R: ListRecord>(_: &mut S, tx: &mut Tx) {
    let options = FileDialogOptions {
        title: "Export the matches into".to_owned(),
        ..FileDialogOptions::default()
    };
    tx.open_folder(options, |s: &mut S, picked, _| match picked {
        Ok(Some(folder)) => s.archive_input(ArchiveInput::DestinationPicked(folder)),
        Ok(None) => {}
        Err(error) => s.archive_input(ArchiveInput::DestinationFailed(error.to_string())),
    });
}
