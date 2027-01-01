use super::*;
use crate::views::test_support::{press_labeled, top_of_text, with_role};
use common_cli::test_log::LogCapture;
use common_gui_rune::Ds;
use common_gui_rune::test_harness::{
    answer_dialog, deliver, focus_is_inside, has_text, is_disabled, press, press_key, runtime_at,
    type_into,
};
use rstest::rstest;
use rune::{Cx, FileDialogKind, Key, Runtime};
use std::path::Path;

const SIZE: (f32, f32) = (640.0, 800.0);
const LOCK: &str = "The data folder can change once the session ends.";
const PASSWORD: SecretFieldWords = SecretFieldWords {
    key: "password",
    label: "Password",
    hint: "Kept in the data folder when you save.",
};
const EXTRA: &str = "An example line";
const STORAGE: StorageWords = StorageWords {
    archive_note: "One data folder holds one archive.",
};

/// An app that is one secret field and the Storage group.
struct Host {
    ds: Ds,
    password: TextEdit,
    stored: bool,
    password_issue: Option<&'static str>,
    lock: Option<&'static str>,
    mode: DiskWriteMode,
    received: TextEdit,
    issues: (Option<String>, Option<String>),
    folder: PathBuf,
    picker_error: Option<String>,
}

impl Default for Host {
    fn default() -> Self {
        Self {
            ds: Ds::new(),
            password: TextEdit::new("").secure(),
            stored: false,
            password_issue: None,
            lock: None,
            mode: DiskWriteMode::Off,
            received: TextEdit::new("inbound"),
            issues: (None, None),
            folder: PathBuf::from("captures"),
            picker_error: None,
        }
    }
}

struct TestStorage;

impl StorageSlot<Host> for TestStorage {
    fn folder_text(s: &Host) -> String {
        s.folder.display().to_string()
    }

    fn lock(s: &Host) -> Option<&'static str> {
        s.lock
    }

    fn disk_write(s: &Host) -> DiskWriteMode {
        s.mode
    }

    fn set_disk_write(s: &mut Host, mode: DiskWriteMode) {
        s.mode = mode;
    }

    fn received_path(s: &Host) -> &TextEdit {
        &s.received
    }

    fn received_path_mut(s: &mut Host) -> &mut TextEdit {
        &mut s.received
    }

    fn issues(s: &Host) -> (Option<String>, Option<String>) {
        s.issues.clone()
    }

    fn folder_picked(s: &mut Host, folder: PathBuf) {
        s.folder = folder;
    }

    fn picker_failed(s: &mut Host, error: String) {
        s.picker_error = Some(error);
    }
}

fn view(host: &Host, _: &mut Cx<Host>) -> El {
    let k = host.ds.kit(true);
    let password = secret_field(
        k,
        &PASSWORD,
        host.stored,
        &host.password,
        host.password_issue,
        |host: &mut Host| {
            host.stored = false;
            &mut host.password
        },
        Some(parts::caption(k, EXTRA)),
    );
    let body = col()
        .w_full()
        .child(password)
        .child(storage_group::<Host, TestStorage>(host, k, &STORAGE));
    rune_kit::root(body, Vec::new())
}

fn show(host: Host) -> Runtime<Host> {
    runtime_at(host, view, SIZE)
}

#[test]
fn a_typed_secret_shows_its_issue_then_its_hint_then_the_apps_row() {
    let rt = show(Host {
        password_issue: Some("Type the password."),
        ..Host::default()
    });

    let order = [
        top_of_text(&rt, "Type the password."),
        top_of_text(&rt, PASSWORD.hint),
        top_of_text(&rt, EXTRA),
    ];

    assert!(
        order.is_sorted_by(|above, below| above < below),
        "{order:?}"
    );
    assert!(!has_text(&rt, "Saved in local store"));
}

#[test]
fn show_reveals_a_typed_secret_and_hide_hides_it() {
    let mut rt = show(Host::default());
    type_into(&mut rt, "password", "hunter2");
    let hidden_first = !rt.state.password.is_revealed();

    press_labeled(&mut rt, "button", "Show");
    let shown = rt.state.password.is_revealed();
    press_labeled(&mut rt, "button", "Hide");

    assert_eq!(rt.state.password.text, "hunter2");
    assert!(hidden_first && shown);
    assert!(!rt.state.password.is_revealed());
}

#[test]
fn a_stored_secret_offers_only_replace_which_makes_it_typed() {
    let mut rt = show(Host {
        stored: true,
        ..Host::default()
    });
    let stored_shows = has_text(&rt, "Saved in local store")
        && !has_text(&rt, PASSWORD.hint)
        && !has_text(&rt, EXTRA);

    press_labeled(&mut rt, "button", "Replace");

    assert!(stored_shows);
    assert!(!rt.state.stored);
    assert!(has_text(&rt, PASSWORD.hint));
    assert!(!has_text(&rt, "Saved in local store"));
}

fn press_replace(rt: &mut Runtime<Host>) {
    press_labeled(rt, "button", "Replace");
}

/// Tabs to Replace and presses it with Space.
///
/// # Panics
/// When Tab does not reach it.
fn press_replace_with_the_keyboard(rt: &mut Runtime<Host>) {
    let on_replace = |rt: &Runtime<Host>| {
        with_role(rt, "button")
            .iter()
            .any(|button| button.focused && button.label.as_deref() == Some("Replace"))
    };
    for _ in 0..5 {
        press_key(rt, Key::Tab);
        if on_replace(rt) {
            press_key(rt, Key::Text(" ".into()));
            return;
        }
    }
    panic!("Tab does not reach Replace");
}

#[rstest]
#[case::pointer(press_replace, false)]
#[case::keyboard(press_replace_with_the_keyboard, true)]
fn replace_moves_the_focus_to_the_field_it_opens(
    #[case] replace: fn(&mut Runtime<Host>),
    #[case] ring: bool,
) {
    let mut rt = show(Host {
        stored: true,
        ..Host::default()
    });

    replace(&mut rt);

    let ringed = rt
        .elements()
        .iter()
        .any(|element| element.focused && element.focus_visible);
    assert!(!rt.state.stored);
    assert!(focus_is_inside(&rt, &typed_input_key(PASSWORD.key)));
    assert_eq!(ringed, ring);
}

#[test]
fn a_held_data_folder_disables_change_and_says_why() {
    let rt = show(Host {
        lock: Some(LOCK),
        ..Host::default()
    });

    assert!(is_disabled(&rt, CHANGE_FOLDER_KEY));
    assert!(has_text(&rt, LOCK));
    assert!(has_text(&rt, STORAGE.archive_note));
}

#[test]
fn change_hands_on_the_picked_folder_and_a_cancel_changes_nothing() {
    let mut rt = show(Host::default());

    press(&mut rt, CHANGE_FOLDER_KEY);
    answer_dialog(&mut rt, FileDialogKind::Folder, None);
    let after_cancel = rt.state.folder.clone();
    press(&mut rt, CHANGE_FOLDER_KEY);
    answer_dialog(&mut rt, FileDialogKind::Folder, Some(Path::new("other")));

    assert_eq!(after_cancel, Path::new("captures"));
    assert_eq!(rt.state.folder, Path::new("other"));
    assert!(has_text(&rt, "other"));
    assert!(rt.state.picker_error.is_none());
}

#[test]
fn a_folder_picker_that_cannot_open_is_logged_and_handed_on() {
    let log = LogCapture::start();
    let mut host = Host::default();

    folder_answered::<Host, TestStorage>(&mut host, Err("no portal"));

    assert_eq!(host.picker_error.as_deref(), Some("no portal"));
    assert_eq!(host.folder, Path::new("captures"));
    let lines = log.at("WARN", "the folder picker failed");
    assert_eq!(lines.len(), 1, "{lines:?}");
    assert!(lines[0].contains("no portal"), "{}", lines[0]);
}

#[test]
fn the_message_files_folder_shows_only_while_files_are_written() {
    let mut rt = show(Host::default());
    let off = has_text(&rt, "Message files folder");

    press_labeled(&mut rt, "radio", "At end");
    let on = has_text(&rt, "Message files folder");
    let mode = rt.state.mode;
    press_labeled(&mut rt, "radio", "Off");

    assert!(!off && on);
    assert_eq!(mode, DiskWriteMode::AtEnd);
    assert_eq!(rt.state.mode, DiskWriteMode::Off);
}

#[test]
fn the_storage_issues_show_under_what_they_are_about() {
    let mut rt = show(Host {
        issues: (
            Some("Pick a data folder.".to_owned()),
            Some("Type a folder.".to_owned()),
        ),
        ..Host::default()
    });
    let folder_issue_while_off = has_text(&rt, "Type a folder.");

    deliver(&mut rt, |host, _| {
        host.mode = DiskWriteMode::Immediate;
        true
    });

    assert!(!folder_issue_while_off);
    assert!(top_of_text(&rt, "Pick a data folder.") > top_of_text(&rt, STORAGE.archive_note));
    assert!(top_of_text(&rt, "Type a folder.") > top_of_text(&rt, "Pick a data folder."));
}
