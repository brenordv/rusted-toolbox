//! The connection sheet: the profile, the broker, how to sign in, what to read, storage, and
//! Save profile / Connect.

mod profile;

use super::shell::DISCONNECT_KEY;
use crate::app::dispatch;
use crate::design::{PORT_FIELD_WIDTH, TOPIC_FILTER_LINES};
use crate::form::{FieldIssues, QOS_CHOICES, QOS_LABELS};
use crate::state::{AppState, Input, SaveStatus, SaveTo, SheetPurpose};
use common_capture_store::export::DiskWriteMode;
use common_capture_store::workspace::ConfigHome;
use common_gui_capture::views::connect::{
    CHANGE_FOLDER_KEY, RECEIVED_PATH_KEY, SecretFieldWords, StorageSlot, StorageWords,
    secret_field, storage_group, typed_input_key,
};
use common_gui_capture::views::display_path;
use common_gui_rune::keys::type_newline;
use common_gui_rune::notices::ToastKind;
use common_gui_rune::parts::{
    self, EditorHeight, EditorSpec, KeepsFocus, LabelSide, LineFieldSpec, SheetFrame, StatusLines,
    Tone,
};
use common_gui_rune::tokens::{
    ISSUE_ROOM, SHEET_WIDTH, SPACE_MD, SPACE_SM, SPACE_XL, SPACE_XS, TYPE_MONO,
};
use common_utils::string_utils::error_preview;
use rune::{El, FileDialogOptions, KeyEvent, ScrollSpec, TextEdit, Tx, col, row, spacer};
use rune_kit::{Button, ButtonVariant, Kit, ScrollBar};
use std::fmt::Display;
use std::path::{Path, PathBuf};
use tracing::warn;

/// The sheet's key, the prefix of its parts' keys.
pub const SHEET_KEY: &str = "connect";
pub const HOST_KEY: &str = "host";
pub const PORT_KEY: &str = "port";
pub const TLS_KEY: &str = "use-tls";
/// The CA certificate row.
pub const CA_FILE_KEY: &str = "ca-file";
pub const CHOOSE_CA_KEY: &str = "choose-ca";
pub const CLEAR_CA_KEY: &str = "clear-ca";
pub const USERNAME_KEY: &str = "username";
pub const PASSWORD_KEY: &str = "password";
pub const NO_PASSWORD_KEY: &str = "no-password";
/// The warning that the password would cross the network in the clear.
pub const PASSWORD_NOTICE_KEY: &str = "password-notice";
pub const TOPICS_KEY: &str = "topics";
pub const QOS_KEY: &str = "qos";
/// The footer's save status caption.
pub const SAVE_STATUS_KEY: &str = "save-status";
/// The most lines the footer's save status caption shows.
const SAVE_STATUS_LINES: usize = 4;
pub const SAVE_PROFILE_KEY: &str = "save-profile";
/// The footer's Connect, the default button of a sheet opened to connect.
pub const CONNECT_KEY: &str = "sheet-connect";
/// The footer's Done, the default button of a sheet opened to choose where to publish.
pub const DONE_KEY: &str = "sheet-done";

/// The Storage group with its two issues.
const STORAGE_BLOCK: &str = "storage-group";

const TOPICS_HINT: &str = "One filter per line. + matches one level, # the rest.";

const PASSWORD_FIELD: SecretFieldWords = SecretFieldWords {
    key: PASSWORD_KEY,
    label: "Password",
    hint: "Leave both empty to connect anonymously.",
};

const STORAGE_WORDS: StorageWords = StorageWords {
    archive_note: "One data folder holds one archive. Keep one profile per data folder.",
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

/// The connection sheet while it is open. A closed sheet builds nothing, so its password field
/// is never mounted, focusable, or exposed to assistive technology.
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
        .child(broker_group(s, k, &issues))
        .child(sign_in_group(s, k, &issues));
    let title = match purpose {
        SheetPurpose::Connect => {
            body = body.child(read_group(s, k, &issues));
            parts::show_focused_editor::<AppState>(TOPICS_KEY, &s.form.topics, &mut overlays);
            "Connect to an MQTT broker"
        }
        SheetPurpose::PublishTarget => {
            if issues.topics.is_some() {
                body = body.child(hidden_topics_issue(k));
            }
            "Choose where to publish"
        }
    };
    let body = body.child(
        col()
            .key(STORAGE_BLOCK)
            .w_full()
            .child(storage_group::<AppState, FormStorage>(s, k, &STORAGE_WORDS)),
    );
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

/// A group of the sheet: its header over its controls.
fn group(k: &Kit, title: &str) -> El {
    col()
        .gap(SPACE_MD)
        .w_full()
        .child(parts::section_header(k, title))
}

/// A single-line field whose edits can make a stored password another broker's or user name's.
fn broker_field(
    k: &Kit,
    spec: LineFieldSpec<'_>,
    edit: &TextEdit,
    access: fn(&mut AppState) -> &mut TextEdit,
) -> El {
    let block = block_key(spec.key);
    parts::line_field(
        k,
        spec,
        edit,
        access,
        // The field takes no shortcut itself: the one that works over the sheet, Alt+T, is the
        // window's.
        |_: &mut AppState, _: &KeyEvent, _: &mut Tx| false,
        |s: &mut AppState, _: &mut Tx| s.form.broker_edited(),
    )
    .key(block)
}

/// The key of the block that holds the field keyed `key`, its label, and its issue.
fn block_key(key: &str) -> String {
    format!("{key}-group")
}

fn broker_group(s: &AppState, k: &Kit, issues: &FieldIssues) -> El {
    let form = &s.form;
    let host = broker_field(
        k,
        LineFieldSpec {
            key: HOST_KEY,
            label: "Host",
            placeholder: "",
            issue: issues.host.as_deref(),
        },
        &form.host,
        |s| &mut s.form.host,
    );
    let port = broker_field(
        k,
        LineFieldSpec {
            key: PORT_KEY,
            label: "Port",
            placeholder: &form.default_port().to_string(),
            issue: issues.port.as_deref(),
        },
        &form.port,
        |s| &mut s.form.port,
    );
    let broker = group(k, "Broker")
        .child(
            row()
                .gap(SPACE_SM)
                .w_full()
                .child(col().grow(1.0).min_w(0.0).child(host))
                .child(col().w(PORT_FIELD_WIDTH).child(port)),
        )
        .child(parts::labeled_switch(
            k,
            TLS_KEY,
            "Use TLS",
            LabelSide::Trailing,
            form.tls_on,
            |s: &mut AppState| s.form.toggle_tls(),
        ));
    if form.tls_on {
        broker.child(parts::reveal(ca_file(k, form.ca_file.as_deref())))
    } else {
        broker
    }
}

/// The CA certificate file with its picker, and what it does. Clear goes away with the file, so
/// its press moves the focus to the picker's button.
fn ca_file(k: &Kit, file: Option<&str>) -> El {
    let shown = match file {
        Some(path) => display_path(Path::new(path)),
        None => "None".to_owned(),
    };
    let mut line = row()
        .gap(SPACE_SM)
        .w_full()
        .items_end()
        .child(
            parts::detail_row(k, "CA certificate", &shown)
                .grow(1.0)
                .min_w(0.0),
        )
        .child(
            Button::new("Choose file…")
                .variant(ButtonVariant::Outline)
                .on_press(choose_ca_file)
                .build(k)
                .key(CHOOSE_CA_KEY),
        );
    if file.is_some() {
        line = line.child(
            Button::new("Clear")
                .variant(ButtonVariant::Ghost)
                .on_press(|s: &mut AppState, tx: &mut Tx| {
                    dispatch(s, Input::CaFileCleared);
                    let ring = tx.focus_visible();
                    tx.focus(CHOOSE_CA_KEY, ring);
                })
                .build(k)
                .key(CLEAR_CA_KEY),
        );
    }
    col()
        .key(CA_FILE_KEY)
        .gap(SPACE_XS)
        .w_full()
        .child(line)
        .child(parts::caption(
            k,
            "Also trusts this certificate authority, beside the system's trusted certificates.",
        ))
}

fn choose_ca_file(_: &mut AppState, tx: &mut Tx) {
    let options = FileDialogOptions {
        title: "Choose the CA certificate".to_owned(),
        ..FileDialogOptions::default()
    };
    tx.open_file(options, |s: &mut AppState, picked, _| {
        ca_file_answered(s, picked);
    });
}

/// The file picker's answer: a file, `None` when it was cancelled, or why it did not open.
pub(super) fn ca_file_answered(s: &mut AppState, picked: Result<Option<PathBuf>, impl Display>) {
    match picked {
        Ok(Some(file)) => dispatch(s, Input::CaFilePicked(file)),
        Ok(None) => {}
        Err(error) => {
            let error = error.to_string();
            warn!(error = ?error, "the file picker failed");
            s.toast(
                ToastKind::Danger,
                format!("Could not open the file picker: {error}"),
            );
        }
    }
}

/// The answer to a password the form no longer has, for a broker that takes the user name alone.
/// The press removes the button, so focus goes to the field it answered for.
fn no_password(k: &Kit) -> El {
    row().child(
        Button::new("No password")
            .variant(ButtonVariant::Outline)
            .on_press(|s: &mut AppState, tx: &mut Tx| {
                s.form.use_no_password();
                let ring = tx.focus_visible();
                tx.focus(typed_input_key(PASSWORD_KEY), ring);
            })
            .build(k)
            .key(NO_PASSWORD_KEY),
    )
}

fn sign_in_group(s: &AppState, k: &Kit, issues: &FieldIssues) -> El {
    let form = &s.form;
    let ask = issues.password.is_some() && form.password_is_missing();
    let mut sign_in = group(k, "Sign-in")
        .child(broker_field(
            k,
            LineFieldSpec {
                key: USERNAME_KEY,
                label: "User name (optional)",
                placeholder: "",
                issue: issues.username.as_deref(),
            },
            &form.username,
            |s| &mut s.form.username,
        ))
        .child(
            col()
                .key(block_key(PASSWORD_KEY))
                .w_full()
                .child(secret_field(
                    k,
                    &PASSWORD_FIELD,
                    form.password_is_stored(),
                    form.password_edit(),
                    issues.password.as_deref(),
                    |s: &mut AppState| s.form.password_edit_mut(),
                    ask.then(|| no_password(k)),
                )),
        );
    if let Some(notice) = form.plain_password_notice() {
        // Not a live region: it changes with each letter of the host.
        sign_in = sign_in.child(parts::warning(k, &notice).key(PASSWORD_NOTICE_KEY));
    }
    sign_in
}

fn read_group(s: &AppState, k: &Kit, issues: &FieldIssues) -> El {
    let form = &s.form;
    let mut topics = col()
        .key(block_key(TOPICS_KEY))
        .gap(SPACE_XS)
        .w_full()
        .child(parts::field_label(k, "Topic filters").a11y_hidden())
        .child(parts::lines_editor(
            k,
            EditorSpec {
                key: TOPICS_KEY,
                label: "Topic filters",
                placeholder: "home/+/temperature",
                description: Some(TOPICS_HINT),
                invalid: issues.topics.is_some(),
                height: EditorHeight::Fixed {
                    lines: TOPIC_FILTER_LINES,
                },
                font: TYPE_MONO,
            },
            &form.topics,
            |s: &mut AppState| &mut s.form.topics,
            |s: &mut AppState, key: &KeyEvent, _: &mut Tx| type_newline(&mut s.form.topics, key),
        ));
    if let Some(issue) = &issues.topics {
        topics = topics.child(parts::status_line(
            k,
            &format!("{TOPICS_KEY}-issue"),
            Tone::Danger,
            StatusLines::Wrap,
            issue,
        ));
    }
    let level = QOS_CHOICES
        .iter()
        .position(|qos| qos.level() == form.qos)
        .unwrap_or_default();
    let qos = col()
        .gap(SPACE_XS)
        .w_full()
        .child(parts::field_label(k, "QoS").a11y_hidden())
        .child(parts::choice_switch(
            k,
            QOS_KEY,
            "QoS",
            &QOS_LABELS,
            level,
            true,
            |s: &mut AppState, index: usize, _: &mut Tx| {
                if let Some(qos) = QOS_CHOICES.get(index) {
                    s.form.qos = qos.level();
                }
            },
        ));
    group(k, "Read")
        .child(topics.child(parts::caption(k, TOPICS_HINT)))
        .child(qos)
}

/// What refuses a save while the sheet does not show the topic filters that need fixing.
fn hidden_topics_issue(k: &Kit) -> El {
    parts::status_line(
        k,
        &block_key(TOPICS_KEY),
        Tone::Danger,
        StatusLines::Wrap,
        "The topic filters need fixing before a save. They are in the sheet that Connect opens.",
    )
}

fn footer(s: &AppState, k: &Kit, purpose: SheetPurpose) -> El {
    let caption = match &s.save_status {
        SaveStatus::Idle => None,
        SaveStatus::Saving(SaveTo::Home(_)) => {
            Some(format!("Saving profile {}", s.profile_label()))
        }
        SaveStatus::Saving(SaveTo::NewProfile { name, .. }) => {
            Some(format!("Saving profile {}", name.as_str()))
        }
        SaveStatus::Saved => s
            .form
            .is_as_saved()
            .then(|| format!("Saved profile {}", s.profile_label())),
        SaveStatus::Failed(error) => Some(error_preview(&format!("Not saved: {error}")).shown),
    };
    let status = match caption {
        Some(caption) => parts::footer_status(k, SAVE_STATUS_KEY, &caption, SAVE_STATUS_LINES),
        None => spacer(),
    };
    let mut footer = row()
        .key("connect-footer")
        .gap(SPACE_SM)
        .w_full()
        .center_y();
    footer = match purpose {
        SheetPurpose::Connect => footer.child(
            Button::new("Cancel")
                .variant(ButtonVariant::Ghost)
                .on_press(|s: &mut AppState| dispatch(s, Input::CloseSheet))
                .build(k)
                .key("cancel"),
        ),
        // The form keeps what was typed however the sheet closes, so there is nothing to cancel.
        SheetPurpose::PublishTarget => footer,
    };
    footer = footer.child(status);
    let profile_open = match s.home() {
        ConfigHome::Profile(_) => true,
        ConfigHome::CurrentFolder(_) => false,
    };
    if profile_open {
        footer = footer.child(
            Button::new("Save profile")
                .variant(ButtonVariant::Outline)
                .disabled(s.save_status.is_saving())
                .on_press(save_pressed)
                .build(k)
                .key(SAVE_PROFILE_KEY)
                .keep_focus_while(s.save_status.is_saving()),
        );
    }
    footer.child(match purpose {
        SheetPurpose::Connect => Button::new("Connect")
            .variant(ButtonVariant::Submit)
            .on_press(connect_pressed)
            .build(k)
            .key(CONNECT_KEY)
            .default_button(),
        SheetPurpose::PublishTarget => Button::new("Done")
            .variant(ButtonVariant::Submit)
            .on_press(|s: &mut AppState| dispatch(s, Input::CloseSheet))
            .build(k)
            .key(DONE_KEY)
            .default_button(),
    })
}

/// Connect. Starting a session closes the sheet and replaces the toolbar's Connect, which opened
/// it, so focus goes to the Disconnect that takes its place.
fn connect_pressed(s: &mut AppState, tx: &mut Tx) {
    dispatch(s, Input::ConnectPressed);
    if s.connection.is_active() {
        let ring = tx.focus_visible();
        tx.focus(DISCONNECT_KEY, ring);
    } else {
        show_first_issue(s, tx);
    }
}

fn save_pressed(s: &mut AppState, tx: &mut Tx) {
    dispatch(s, Input::SavePressed);
    show_first_issue(s, tx);
}

/// Moves focus to the first field with a shown issue, in the sheet's order, and scrolls the
/// sheet until the field and its issue show.
pub(super) fn show_first_issue(s: &AppState, tx: &mut Tx) {
    let issues = shown_issues(s);
    let field = |key: &str| (key.to_owned(), block_key(key));
    let storage = |key: &str| (key.to_owned(), STORAGE_BLOCK.to_owned());
    let first = [
        (&issues.host, field(HOST_KEY)),
        (&issues.port, field(PORT_KEY)),
        (&issues.username, field(USERNAME_KEY)),
        (
            &issues.password,
            (typed_input_key(PASSWORD_KEY), block_key(PASSWORD_KEY)),
        ),
        (&issues.topics, field(TOPICS_KEY)),
        (&issues.data_folder, storage(CHANGE_FOLDER_KEY)),
        (&issues.received_msg_path, storage(RECEIVED_PATH_KEY)),
    ]
    .into_iter()
    .find_map(|(issue, keys)| issue.is_some().then_some(keys));
    if let Some((control, block)) = first {
        tx.focus(control, true);
        tx.scroll_into_view(block);
    }
}
