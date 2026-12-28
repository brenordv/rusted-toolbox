//! The connection sheet: the profile, auth method, the fields it needs, storage, and Save /
//! Connect.

pub mod hints;
mod profile;

use super::details;
use crate::app::dispatch;
use crate::design;
use crate::form::{AuthChoice, CredentialChoice, FieldIssues, SecretSource};
use crate::state::{
    AppState, Input, RECALLED_FIELD, SaveStatus, SaveTo, SheetPurpose, error_preview,
};
use common_capture_store::export::DiskWriteMode;
use common_gui_capture::views::connect::{
    SecretFieldWords, StorageSlot, StorageWords, secret_field, storage_group,
};
use common_gui_capture::views::display_path;
use common_gui_rune::notices::{ToastKind, details_button};
use common_gui_rune::parts::{self, KeepsFocus, SheetFrame};
use common_gui_rune::tokens::{ISSUE_ROOM, SHEET_WIDTH, SPACE_MD, SPACE_SM, SPACE_XL, SPACE_XS};
use rune::{El, ScrollSpec, TextEdit, Tx, col, row, spacer};
use rune_kit::{Button, ButtonVariant, Kit, ScrollBar, SegmentedControl, TextField};
use std::path::PathBuf;

/// The sheet's key, the prefix of its parts' keys.
pub const SHEET_KEY: &str = "connect";
/// The key of the footer's save status caption.
pub const SAVE_STATUS_KEY: &str = "save-status";
/// The most lines the footer's save status caption shows.
pub const SAVE_STATUS_LINES: usize = 4;
/// The key of the connection string's example line.
pub const CONNECTION_STRING_EXAMPLE_KEY: &str = "connection-string-example";

type EditAccess = fn(&mut AppState) -> &mut TextEdit;

const CONNECTION_STRING_FIELD: SecretFieldWords = SecretFieldWords {
    key: "connection-string",
    label: "Connection string",
    hint: hints::CONNECTION_STRING,
};

const CLIENT_SECRET_FIELD: SecretFieldWords = SecretFieldWords {
    key: "client-secret",
    label: "Client secret",
    hint: hints::CLIENT_SECRET,
};

const STORAGE_WORDS: StorageWords = StorageWords {
    archive_note: "One data folder holds the archive of one event hub. Keep one config.json per \
                   data folder.",
};

/// The form's data folder and message files.
struct FormStorage;

impl StorageSlot<AppState> for FormStorage {
    fn folder_text(s: &AppState) -> String {
        display_path(s.data_paths().base())
    }

    fn lock(s: &AppState) -> Option<&'static str> {
        s.data_folder_lock()
    }

    fn disk_write(s: &AppState) -> DiskWriteMode {
        s.form.disk_write
    }

    fn set_disk_write(s: &mut AppState, mode: DiskWriteMode) {
        s.form.disk_write = mode;
    }

    fn received_path(s: &AppState) -> &TextEdit {
        &s.form.received_msg_path
    }

    fn received_path_mut(s: &mut AppState) -> &mut TextEdit {
        &mut s.form.received_msg_path
    }

    fn issues(s: &AppState) -> (Option<String>, Option<String>) {
        let issues = shown_issues(s);
        (issues.data_folder, issues.received_msg_path)
    }

    fn folder_picked(s: &mut AppState, folder: PathBuf) {
        dispatch(s, Input::DataFolderPicked(folder));
    }

    fn picker_failed(s: &mut AppState, error: String) {
        s.toast(
            ToastKind::Danger,
            format!("Could not open the folder picker: {error}"),
        );
    }
}

/// The form's issues once a press asked for them; none before.
fn shown_issues(s: &AppState) -> FieldIssues {
    if s.show_issues {
        s.form.issues()
    } else {
        FieldIssues::default()
    }
}

/// The connection sheet while it is open. A closed sheet builds nothing, so its secret fields
/// are never mounted, focusable, or exposed to assistive technology.
pub fn sheet(s: &AppState, k: &Kit, layer: &mut Vec<El>) {
    let Some(purpose) = s.sheet else {
        return;
    };
    let issues = shown_issues(s);
    // The kit paints overlays in the order they are pushed, and the sheet pushes its scrim
    // after the body is built, so the picker's list goes on after the sheet.
    let mut overlays = Vec::new();
    let mut body = col()
        .key("connect-form")
        .w_full()
        .gap(SPACE_MD)
        .px(SPACE_XL)
        .pt(SPACE_SM)
        .pb(SPACE_XL)
        .child(profile::group(s, k, &mut overlays))
        .child(with_hint(
            k,
            SegmentedControl::new(&AuthChoice::LABELS, Some(s.form.auth.index()))
                .label("Sign-in method")
                .fit()
                .on_pick(|s: &mut AppState, index: usize, _| {
                    if let Some(auth) = AuthChoice::ALL.get(index) {
                        s.form.set_auth(*auth);
                    }
                })
                .build(k),
            hints::sign_in(s.form.auth),
        ));
    if let Some(caption) = &s.config_caption {
        let preview = error_preview(caption);
        body = body.child(parts::caption(k, &preview.shown));
        if preview.cut {
            body = body.child(details_button(k, "config-details", open_config_caption));
        }
    }
    body = method_fields(s, k, &issues, body)
        .child(with_hint(
            k,
            field(
                k,
                "Consumer group",
                &s.form.consumer_group,
                &issues.consumer_group,
                |s| &mut s.form.consumer_group,
            ),
            hints::CONSUMER_GROUP,
        ))
        .child(storage_group::<AppState, FormStorage>(s, k, &STORAGE_WORDS));

    let scroller = col()
        .key("connect-scroll")
        .w_full()
        .shrink()
        .min_h(0.0)
        .scroll(ScrollSpec {
            stick_bottom: false,
        })
        .scroll_margin(ISSUE_ROOM)
        .child(body)
        .scroll_bar(k);
    let title = match purpose {
        SheetPurpose::Connect => "Connect to an event hub",
        SheetPurpose::SendTarget => "Choose where to send",
    };
    parts::sheet(
        k,
        SheetFrame {
            key: SHEET_KEY,
            title,
            width: SHEET_WIDTH,
        },
        |s: &mut AppState, _: &mut Tx| dispatch(s, Input::CloseSheet),
        scroller,
        footer(s, k, purpose),
        layer,
    );
    layer.extend(overlays);
}

/// Opens the whole config.json caption; nothing once the caption is gone.
fn open_config_caption(s: &mut AppState, _: &mut rune::Tx) {
    let Some(caption) = s.config_caption.clone() else {
        return;
    };
    details::show(s, "config.json", &caption);
}

fn method_fields(s: &AppState, k: &Kit, issues: &FieldIssues, mut body: El) -> El {
    let form = &s.form;
    match form.auth {
        AuthChoice::ConnectionString => {
            body = body.child(secret(
                k,
                &CONNECTION_STRING_FIELD,
                &form.connection_string,
                &issues.connection_string,
                |s| s.form.connection_string.edit_mut(),
                Some(
                    design::example(k, hints::CONNECTION_STRING_EXAMPLE)
                        .key(CONNECTION_STRING_EXAMPLE_KEY),
                ),
            ));
        }
        AuthChoice::Credential => {}
        AuthChoice::KeyVault => {
            body = body
                .child(with_hint(
                    k,
                    field(k, "Vault URL", &form.vault_url, &issues.vault_url, |s| {
                        &mut s.form.vault_url
                    }),
                    hints::VAULT_URL,
                ))
                .child(with_hint(
                    k,
                    field(
                        k,
                        "Secret name",
                        &form.secret_name,
                        &issues.secret_name,
                        |s| &mut s.form.secret_name,
                    ),
                    hints::SECRET_NAME,
                ));
        }
    }
    let names_note = match form.auth {
        AuthChoice::Credential => "Namespace",
        AuthChoice::ConnectionString | AuthChoice::KeyVault => "Namespace (optional)",
    };
    let marks = s.recall_marks();
    let namespace = field(k, names_note, &form.namespace, &issues.namespace, |s| {
        &mut s.form.namespace
    });
    let event_hub = field(k, "Event hub", &form.event_hub, &issues.event_hub, |s| {
        &mut s.form.event_hub
    });
    body = body
        .child(recall_marked(
            k,
            namespace,
            marks.namespace && issues.namespace.is_none(),
            hints::namespace(form.auth),
        ))
        .child(recall_marked(
            k,
            event_hub,
            marks.event_hub && issues.event_hub.is_none(),
            hints::event_hub(form.auth),
        ));
    if form.auth != AuthChoice::ConnectionString {
        body = body.child(credential(s, k, issues));
    }
    body
}

/// A name field, then [`RECALLED_FIELD`] as a muted caption while `marked`, then `hint`. The
/// field always sits first in the same column, so the mark coming or going never remounts it.
fn recall_marked(k: &Kit, field: El, marked: bool, hint: &str) -> El {
    let mut group = col().gap(SPACE_XS).w_full().child(field);
    if marked {
        group = group.child(parts::caption(k, RECALLED_FIELD));
    }
    group.child(parts::caption(k, hint))
}

/// `control` with `hint` as a muted caption under it. The control always sits first in the
/// column, so a hint that changes with a pick never remounts it.
fn with_hint(k: &Kit, control: El, hint: &str) -> El {
    col()
        .gap(SPACE_XS)
        .w_full()
        .child(control)
        .child(parts::caption(k, hint))
}

fn credential(s: &AppState, k: &Kit, issues: &FieldIssues) -> El {
    let form = &s.form;
    let mut group = col().gap(SPACE_MD).w_full().child(with_hint(
        k,
        SegmentedControl::new(&CredentialChoice::LABELS, Some(form.credential.index()))
            .label("Azure credential")
            .fit()
            .on_pick(|s: &mut AppState, index: usize, _| {
                if let Some(credential) = CredentialChoice::ALL.get(index) {
                    s.form.credential = *credential;
                }
            })
            .build(k),
        hints::credential(form.credential),
    ));
    if form.uses_client_secret() {
        group = group
            .child(with_hint(
                k,
                field(k, "Tenant id", &form.tenant_id, &issues.tenant_id, |s| {
                    &mut s.form.tenant_id
                }),
                hints::TENANT_ID,
            ))
            .child(with_hint(
                k,
                field(k, "Client id", &form.client_id, &issues.client_id, |s| {
                    &mut s.form.client_id
                }),
                hints::CLIENT_ID,
            ))
            .child(secret(
                k,
                &CLIENT_SECRET_FIELD,
                &form.client_secret,
                &issues.client_secret,
                |s| s.form.client_secret.edit_mut(),
                None,
            ));
    }
    group
}

fn footer(s: &AppState, k: &Kit, purpose: SheetPurpose) -> El {
    let caption = match &s.save_status {
        SaveStatus::Idle => None,
        SaveStatus::Saving(SaveTo::Home(_)) => Some("Saving config.json".to_owned()),
        SaveStatus::Saving(SaveTo::NewProfile { name, .. }) => {
            Some(format!("Saving profile {}", name.as_str()))
        }
        SaveStatus::Saved => s.form.is_as_saved().then(|| "Saved config.json".to_owned()),
        SaveStatus::Failed(error) => Some(error_preview(&format!("Not saved: {error}")).shown),
    };
    let status = match caption {
        Some(caption) => parts::footer_status(k, SAVE_STATUS_KEY, &caption, SAVE_STATUS_LINES),
        None => spacer(),
    };
    row()
        .key("connect-footer")
        .gap(SPACE_SM)
        .w_full()
        .center_y()
        .child(
            Button::new("Cancel")
                .variant(ButtonVariant::Ghost)
                .on_press(|s: &mut AppState| dispatch(s, Input::CloseSheet))
                .build(k)
                .key("cancel"),
        )
        .child(status)
        .child(
            Button::new("Save config")
                .variant(ButtonVariant::Outline)
                .disabled(s.save_status.is_saving())
                .on_press(|s: &mut AppState| dispatch(s, Input::SavePressed))
                .build(k)
                .key("save-config")
                .keep_focus_while(s.save_status.is_saving()),
        )
        .child(match purpose {
            SheetPurpose::Connect => Button::new("Connect")
                .variant(ButtonVariant::Submit)
                .on_press(|s: &mut AppState| dispatch(s, Input::ConnectPressed))
                .build(k)
                .key("sheet-connect")
                .default_button(),
            SheetPurpose::SendTarget => Button::new("Done")
                .variant(ButtonVariant::Submit)
                .on_press(|s: &mut AppState| dispatch(s, Input::CloseSheet))
                .build(k)
                .key("sheet-done")
                .default_button(),
        })
}

fn field(k: &Kit, label: &str, edit: &TextEdit, issue: &Option<String>, access: EditAccess) -> El {
    let mut field = TextField::new(label, edit).on_edit(access);
    if let Some(issue) = issue {
        field = field.error(issue.clone());
    }
    field.build(k)
}

/// The shared secret field over `source`; `example` goes under the typed field's hint.
fn secret(
    k: &Kit,
    words: &SecretFieldWords,
    source: &SecretSource,
    issue: &Option<String>,
    access: EditAccess,
    example: Option<El>,
) -> El {
    secret_field(
        k,
        words,
        source.is_stored(),
        source.edit(),
        issue.as_deref(),
        access,
        example,
    )
}
