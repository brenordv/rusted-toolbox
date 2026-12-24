use super::builders::{state, with_profiles};
use super::scenes::{first_sheet, home_sheet, issues_sheet, plain_password_sheet, sheet_over};
use super::services::ServiceCall;
use super::{Harness, shared};
use crate::views::{
    CA_FILE_KEY, CHOOSE_CA_KEY, CLEAR_CA_KEY, CONNECT_KEY, HOST_KEY, PASSWORD_KEY,
    PASSWORD_NOTICE_KEY, PORT_KEY, QOS_KEY, TLS_KEY, USERNAME_KEY,
};
use common_gui_rune::tokens::WORKSPACE_SIZE;
use rstest::rstest;
use rune::FileDialogKind;
use std::path::Path;

const NOTICE: &str =
    "The password is sent without TLS to broker.example; anyone on the network path can read it.";

#[test]
fn a_closed_sheet_mounts_no_password_field() {
    let mut h = first_sheet(WORKSPACE_SIZE);
    let open = h.has_key(PASSWORD_KEY);

    h.press("cancel");

    assert!(open && !h.has_key(PASSWORD_KEY) && !h.has_key(HOST_KEY));
}

#[test]
fn the_sheet_starts_with_the_same_values_as_the_command_line() {
    let h = first_sheet(WORKSPACE_SIZE);

    assert_eq!(h.state().form.host.text, "localhost");
    assert!(shown_port(&h).as_deref() == Some("1883"), "{:#}", h.a11y());
    assert!(h.has_text("One filter per line. + matches one level, # the rest."));
    assert!(h.has_text("Leave both empty to connect anonymously."));
    assert!(!h.has_key(PASSWORD_NOTICE_KEY));
}

#[test]
fn tls_shows_the_ca_row_and_the_tls_port() {
    let mut h = first_sheet(WORKSPACE_SIZE);
    let before = h.has_key(CA_FILE_KEY);

    h.press(TLS_KEY);

    assert!(!before && h.has_key(CA_FILE_KEY));
    assert_eq!(shown_port(&h).as_deref(), Some("8883"));
    assert!(h.has_text("None") && !h.has_key(CLEAR_CA_KEY));
}

/// The placeholder of the port field.
fn shown_port(h: &Harness) -> Option<String> {
    let tree = h.a11y();
    let port = shared::a11y_nodes(&tree)
        .into_iter()
        .find(|node| node["name"] == "Port")?;
    port["placeholder"].as_str().map(str::to_owned)
}

#[test]
fn a_ca_file_is_picked_with_the_file_dialog_and_cleared() {
    let mut h = first_sheet(WORKSPACE_SIZE);
    h.press(TLS_KEY);
    h.press(CHOOSE_CA_KEY);

    h.answer_dialog(FileDialogKind::Open, Some(Path::new("ca.crt")));
    let picked = h.state().form.ca_file.clone();
    h.press(CLEAR_CA_KEY);

    assert_eq!(picked.as_deref(), Some("ca.crt"));
    assert_eq!(h.state().form.ca_file, None);
}

#[test]
fn a_cancelled_file_dialog_changes_nothing() {
    let mut h = first_sheet(WORKSPACE_SIZE);
    h.press(TLS_KEY);
    h.press(CHOOSE_CA_KEY);

    h.answer_dialog(FileDialogKind::Open, None);

    assert_eq!(h.state().form.ca_file, None);
}

#[test]
fn a_password_that_would_cross_in_the_clear_is_warned_about_until_tls_is_on() {
    let mut h = plain_password_sheet(WORKSPACE_SIZE);
    let warned = h.has_text(NOTICE);
    let tree = h.a11y();
    let announced = shared::a11y_nodes(&tree)
        .into_iter()
        .filter(|node| super::lists(node, "states", "live-polite"))
        .any(|node| node.to_string().contains("without TLS"));

    h.press(TLS_KEY);

    assert!(warned && !h.has_key(PASSWORD_NOTICE_KEY));
    assert!(!announced, "the warning follows each letter of the host");
}

#[test]
fn a_stored_password_is_warned_about_the_same_way() {
    let h = home_sheet(WORKSPACE_SIZE);

    assert!(h.has_text("Saved in local store"));
    assert!(h.has_text(NOTICE));
}

#[rstest]
#[case::host(HOST_KEY, "other.example")]
#[case::port(PORT_KEY, "1884")]
#[case::username(USERNAME_KEY, "writer")]
fn typing_another_broker_or_user_name_drops_the_stored_password(
    #[case] key: &str,
    #[case] text: &str,
) {
    let mut h = home_sheet(WORKSPACE_SIZE);
    let stored = h.state().form.password_is_stored();

    h.type_into(key, text);

    assert!(stored && !h.state().form.password_is_stored());
    assert!(!h.has_text("Saved in local store"));
}

#[test]
fn the_qos_of_the_switch_reaches_the_connect() {
    let mut h = first_sheet(WORKSPACE_SIZE);
    h.scroll_to(QOS_KEY);
    h.press_named(QOS_KEY, "2");

    h.press(CONNECT_KEY);

    let calls = h.take_calls();
    let [ServiceCall::PrepareSession { request, .. }] = calls.as_slice() else {
        panic!("expected one PrepareSession, got {calls:?}");
    };
    assert_eq!(request.config.read.qos, 2);
}

#[test]
fn every_issue_shows_beside_its_field() {
    let h = issues_sheet(WORKSPACE_SIZE);
    let issues = h.state().form.issues();

    for issue in [
        issues.host,
        issues.port,
        issues.password,
        issues.topics,
        issues.data_folder,
        issues.received_msg_path,
    ] {
        let issue = issue.unwrap();
        assert!(h.has_text(&issue), "{issue} does not show");
    }
}

#[test]
fn the_data_folder_picker_moves_the_archive() {
    let mut h = first_sheet(WORKSPACE_SIZE);
    h.press("change-folder");

    h.answer_dialog(FileDialogKind::Folder, Some(Path::new("elsewhere")));

    let calls = h.take_calls();
    assert!(
        matches!(calls.as_slice(), [ServiceCall::SwitchDataFolder(paths)]
            if *paths == h.state().data_paths()),
        "{calls:?}"
    );
}

#[rstest]
#[case::hidden(false)]
#[case::revealed(true)]
fn a_typed_password_reaches_neither_the_tree_nor_the_elements(#[case] revealed: bool) {
    let mut h = first_sheet(WORKSPACE_SIZE);
    let edit = h.rt.state.form.password_edit_mut();
    edit.replace_text("marker-7");
    edit.set_revealed(revealed);
    h.rt.invalidate();
    shared::settle(&mut h.rt);

    let tree = h.a11y().to_string();
    let elements = format!("{:?}", h.rt.elements());

    assert!(h.has_key(PASSWORD_KEY) && h.state().form.password_is_typed());
    assert!(!tree.contains("marker-7") && !elements.contains("marker-7"));
}

#[test]
fn the_sheet_hides_the_window_behind_it_from_assistive_technology() {
    let mut h: Harness = sheet_over(with_profiles(state()), WORKSPACE_SIZE, Ok(Vec::new()));
    let tree = h.a11y();

    h.press("cancel");

    assert!(shared::a11y_node(&tree, "pill").is_none());
    assert!(shared::a11y_node(&h.a11y(), "pill").is_some());
}
