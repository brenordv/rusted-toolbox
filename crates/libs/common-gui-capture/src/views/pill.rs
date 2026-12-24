//! The rows of the connection pill's popover that every capture tool shows: the session log and
//! the log file.

use crate::session_log::{LogLine, SessionLog};
use common_cli::app_logger::FileLogging;
use common_gui_rune::notices::{NoticeHost, NoticeInput, details_button};
use common_gui_rune::parts;
use common_gui_rune::tokens::{SPACE_SM, TYPE_CAPTION};
use common_utils::string_utils::error_preview;
use rune::{El, Tx, col, text};
use rune_kit::Kit;

/// The popover's "Session log" section, newest first. A line cut short gets a View details
/// button keyed `log-details-{id}`, which opens the details sheet on the whole line under its
/// label; focus returns to the element keyed `pill_key`.
pub fn session_log_section<S: NoticeHost, K: 'static>(
    k: &Kit,
    log: &SessionLog<K>,
    label: fn(&LogLine<K>) -> String,
    log_of: fn(&S) -> &SessionLog<K>,
    pill_key: &'static str,
) -> El {
    let mut lines = col().gap(SPACE_SM).w_full();
    for line in log.lines().rev() {
        let name = label(line);
        let preview = error_preview(&line.text);
        lines = lines.child(parts::detail_row(k, &name, &preview.shown));
        if preview.cut {
            let id = line.id;
            lines = lines.child(
                details_button(
                    k,
                    &format!("log-details-{id}"),
                    move |s: &mut S, tx: &mut Tx| open_log_line(s, tx, id, label, log_of, pill_key),
                )
                .label(format!("View details: {name}")),
            );
        }
    }
    col()
        .gap(SPACE_SM)
        .w_full()
        .child(parts::section_header(k, "Session log"))
        .child(lines)
}

/// Opens the whole text of log line `id`; nothing (and no focus move) once it left the log.
fn open_log_line<S: NoticeHost, K>(
    s: &mut S,
    tx: &mut Tx,
    id: u64,
    label: fn(&LogLine<K>) -> String,
    log_of: fn(&S) -> &SessionLog<K>,
    pill_key: &'static str,
) {
    let Some(line) = log_of(s).lines().find(|line| line.id == id) else {
        return;
    };
    let (title, text) = (label(line), line.text.clone());
    // The popover closes as the modal opens; focus returns to the pill.
    tx.focus(pill_key, false);
    s.notice(NoticeInput::ShowDetails {
        title,
        text,
        toast: None,
    });
}

/// The "Log file" row: logging off, the file it writes, or the file it could not open with why.
pub fn log_file_row(k: &Kit, logging: &FileLogging) -> El {
    match logging {
        FileLogging::Off => parts::detail_row(k, "Log file", "Logging disabled"),
        FileLogging::Writing(path) => parts::detail_row(k, "Log file", &path.display().to_string()),
        FileLogging::Failed { path, error } => col()
            .gap(SPACE_SM)
            .child(parts::detail_row(
                k,
                "Log file (unavailable)",
                &path.display().to_string(),
            ))
            .child(
                text(error.clone())
                    .font(TYPE_CAPTION)
                    .color(k.c.text_muted)
                    .wrap(),
            ),
    }
}

#[cfg(test)]
mod tests;
