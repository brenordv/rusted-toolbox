//! The connect sheet's shared pieces: a secret field that is typed or stored, and the Storage
//! group (the data folder and the message files).

use common_capture_store::export::DiskWriteMode;
use common_gui_rune::parts;
use common_gui_rune::tokens::{SPACE_MD, SPACE_SM};
use rune::{El, FileDialogOptions, TextEdit, Tx, col, row};
use rune_kit::{
    Button, ButtonVariant, IconButton, IconButtonVariant, Kit, SegmentedControl, TextField,
    TextInput,
};
use std::fmt::Display;
use std::path::PathBuf;
use tracing::warn;

/// Change, beside the data folder.
pub const CHANGE_FOLDER_KEY: &str = "change-folder";
/// The folder the message files go to, while they are written.
pub const RECEIVED_PATH_KEY: &str = "received-path";
const DISK_WRITE_LABELS: [&str; 3] = ["Off", "Immediate", "At end"];
/// The disk-write modes in the order of [`DISK_WRITE_LABELS`].
const DISK_WRITE_MODES: [DiskWriteMode; 3] = [
    DiskWriteMode::Off,
    DiskWriteMode::Immediate,
    DiskWriteMode::AtEnd,
];

fn disk_write_index(mode: DiskWriteMode) -> usize {
    match mode {
        DiskWriteMode::Off => 0,
        DiskWriteMode::Immediate => 1,
        DiskWriteMode::AtEnd => 2,
    }
}

/// The words a secret field shows.
#[derive(Clone, Copy, Debug)]
pub struct SecretFieldWords {
    /// The key of the typed input with its issue, or of the stored row.
    pub key: &'static str,
    pub label: &'static str,
    /// The muted caption under the typed field.
    pub hint: &'static str,
}

/// The key of the input of the typed [`secret_field`] keyed `key`.
pub fn typed_input_key(key: &str) -> String {
    format!("{key}-input")
}

/// A secret field: typed (hidden, with Show and Hide, then its issue, its hint, and `extra`)
/// or, when `stored`, a note with Replace and nothing to type, so no hint. `access` gives the
/// field to edit; Replace calls it too, so it must turn a stored secret into a typed one. The
/// press removes Replace, so focus goes to the input that takes its place.
pub fn secret_field<S: 'static>(
    k: &Kit,
    words: &SecretFieldWords,
    stored: bool,
    edit: &TextEdit,
    issue: Option<&str>,
    access: fn(&mut S) -> &mut TextEdit,
    extra: Option<El>,
) -> El {
    let SecretFieldWords { key, label, hint } = *words;
    if stored {
        return row()
            .key(key)
            .gap(SPACE_SM)
            .w_full()
            .items_end()
            .child(parts::detail_row(k, label, "Saved in local store").grow(1.0))
            .child(
                Button::new("Replace")
                    .variant(ButtonVariant::Outline)
                    .on_press(move |s: &mut S, tx: &mut Tx| {
                        access(s);
                        let ring = tx.focus_visible();
                        tx.focus(typed_input_key(key), ring);
                    })
                    .build(k),
            );
    }

    let revealed = edit.is_revealed();
    let toggle = IconButton::new(if revealed {
        k.glyph.eye_off
    } else {
        k.glyph.eye
    })
    .variant(IconButtonVariant::Ghost)
    .label(if revealed { "Hide" } else { "Show" })
    .on_press(move |s: &mut S| {
        let edit = access(s);
        let shown = edit.is_revealed();
        edit.set_revealed(!shown);
    })
    .build(k);
    let mut field = col().key(key).gap(SPACE_SM).w_full().child(
        TextInput::new(edit)
            .secure()
            .revealed(revealed)
            .label(label)
            .width(None)
            .placeholder(label)
            .invalid(issue.is_some())
            .trailing(toggle)
            .on_edit(access)
            .build(k)
            .key(typed_input_key(key)),
    );
    if let Some(issue) = issue {
        field = field.child(parts::caption(k, issue));
    }
    let mut group = col()
        .gap(SPACE_SM)
        .w_full()
        .child(field)
        .child(parts::caption(k, hint));
    if let Some(extra) = extra {
        group = group.child(extra);
    }
    group
}

/// The Storage group's tool words.
#[derive(Clone, Copy, Debug)]
pub struct StorageWords {
    /// What one data folder holds, under the data folder.
    pub archive_note: &'static str,
}

/// Where an app state keeps what the Storage group shows, named by a type with no value.
pub trait StorageSlot<S: 'static>: 'static {
    /// The data folder as the group shows it.
    fn folder_text(s: &S) -> String;
    /// What holds the data folder now, if anything: Change is disabled meanwhile, with this
    /// reason shown.
    fn lock(s: &S) -> Option<&'static str>;
    fn disk_write(s: &S) -> DiskWriteMode;
    fn set_disk_write(s: &mut S, mode: DiskWriteMode);
    /// The message files folder field.
    fn received_path(s: &S) -> &TextEdit;
    fn received_path_mut(s: &mut S) -> &mut TextEdit;
    /// The issues to show: the data folder's, and the message files folder's.
    fn issues(s: &S) -> (Option<String>, Option<String>);
    fn folder_picked(s: &mut S, folder: PathBuf);
    /// The folder picker could not open, for `error`.
    fn picker_failed(s: &mut S, error: String);
}

/// The Storage group: the data folder with Change (disabled with the lock's reason while
/// something holds the folder), the archive note, the message files mode, and, unless that is
/// Off, the folder the files go to.
pub fn storage_group<S: 'static, F: StorageSlot<S>>(s: &S, k: &Kit, words: &StorageWords) -> El {
    let lock = F::lock(s);
    let mode = F::disk_write(s);
    let (folder_issue, received_issue) = F::issues(s);
    let mut group = col()
        .gap(SPACE_MD)
        .w_full()
        .child(parts::section_header(k, "Storage"))
        .child(
            row()
                .gap(SPACE_SM)
                .w_full()
                .items_end()
                .child(parts::detail_row(k, "Data folder", &F::folder_text(s)).grow(1.0))
                .child(
                    Button::new("Change")
                        .variant(ButtonVariant::Outline)
                        .disabled(lock.is_some())
                        .on_press(choose_data_folder::<S, F>)
                        .build(k)
                        .key(CHANGE_FOLDER_KEY),
                ),
        );
    if let Some(reason) = lock {
        group = group.child(parts::caption(k, reason));
    }
    group = group.child(parts::caption(k, words.archive_note));
    if let Some(issue) = &folder_issue {
        group = group.child(parts::caption(k, issue));
    }
    group = group.child(
        SegmentedControl::new(&DISK_WRITE_LABELS, Some(disk_write_index(mode)))
            .label("Message files")
            .fit()
            .on_pick(|s: &mut S, index: usize, _: &mut Tx| {
                if let Some(mode) = DISK_WRITE_MODES.get(index) {
                    F::set_disk_write(s, *mode);
                }
            })
            .build(k),
    );
    if mode != DiskWriteMode::Off {
        let mut field = TextField::new("Message files folder", F::received_path(s))
            .on_edit(F::received_path_mut);
        if let Some(issue) = received_issue {
            field = field.error(issue);
        }
        group = group.child(field.build(k).key(RECEIVED_PATH_KEY));
    }
    group
}

fn choose_data_folder<S: 'static, F: StorageSlot<S>>(_: &mut S, tx: &mut Tx) {
    let options = FileDialogOptions {
        title: "Choose the data folder".to_owned(),
        ..FileDialogOptions::default()
    };
    tx.open_folder(options, |s: &mut S, picked, _| {
        folder_answered::<S, F>(s, picked);
    });
}

/// The folder picker's answer: a folder, `None` when it was cancelled, or why it did not open.
fn folder_answered<S: 'static, F: StorageSlot<S>>(
    s: &mut S,
    picked: Result<Option<PathBuf>, impl Display>,
) {
    match picked {
        Ok(Some(folder)) => F::folder_picked(s, folder),
        Ok(None) => {}
        Err(error) => {
            warn!(error = %error, "the folder picker failed");
            F::picker_failed(s, error.to_string());
        }
    }
}

#[cfg(test)]
mod tests;
