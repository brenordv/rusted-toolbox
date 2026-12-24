use super::*;
use crate::test_harness::builders::{
    HOME_BROKER, HOME_HOST, HOME_USER, factory_config, home_config, profile_home,
};
use rstest::rstest;

fn typed_password(form: &mut ConnectForm, text: &str) {
    form.password_edit_mut().replace_text(text);
}

fn home_form() -> ConnectForm {
    ConnectForm::from_config(&home_config(), &profile_home(HOME_BROKER))
}

#[test]
fn an_empty_form_is_the_cli_defaults_and_has_no_issues() {
    let form = ConnectForm::default();

    let (config, given) = form.to_config();

    assert_eq!(config, MqttConfig::defaults());
    assert!(given.password.is_none());
    assert!(form.issues().is_empty(), "{:?}", form.issues());
    assert_eq!(form.default_port(), 1883);
}

#[test]
fn a_loaded_config_survives_the_form() {
    for config in [home_config(), factory_config()] {
        let form = ConnectForm::from_config(&config, &profile_home(HOME_BROKER));

        assert_eq!(form.to_config().0, config);
        assert!(form.issues().is_empty(), "{:?}", form.issues());
    }
}

#[test]
fn a_relative_ca_file_opens_as_a_path_in_the_profile_folder_and_saves_relative_again() {
    let mut config = factory_config();
    config.target.tls = TlsConfig::CaFile {
        path: "ca.crt".to_owned(),
    };
    let home = profile_home(HOME_BROKER);

    let form = ConnectForm::from_config(&config, &home);
    let (mut saved, _) = form.to_config();
    relative_ca_file(&mut saved, home.dir());

    let placed = home.dir().join("ca.crt").display().to_string();
    assert_eq!(form.ca_file, Some(placed));
    assert_eq!(saved.target.tls, config.target.tls);
}

#[test]
fn a_ca_file_outside_the_profile_folder_is_saved_as_it_is() {
    let mut config = factory_config();
    let tls = TlsConfig::CaFile {
        path: Path::new("elsewhere").join("ca.crt").display().to_string(),
    };
    config.target.tls = tls.clone();

    relative_ca_file(&mut config, profile_home(HOME_BROKER).dir());

    assert_eq!(config.target.tls, tls);
}

#[rstest]
#[case::empty("")]
#[case::spaces("broker example")]
#[case::scheme("mqtt://broker.example")]
fn a_bad_host_is_refused_with_the_engines_words(#[case] host: &str) {
    let mut form = ConnectForm::default();
    form.host.replace_text(host);

    let issue = form.issues().host;

    assert_eq!(issue, check_host(host).err());
    assert!(issue.is_some());
}

#[rstest]
#[case::zero("0")]
#[case::text("mqtt")]
#[case::too_large("65536")]
fn a_bad_port_is_refused_with_the_engines_words(#[case] port: &str) {
    let mut form = ConnectForm::default();
    form.port.replace_text(port);

    assert_eq!(form.issues().port, check_port(0).err());
}

#[test]
fn a_password_without_a_user_name_is_refused_with_the_engines_words() {
    let mut form = ConnectForm::default();
    typed_password(&mut form, "marker-7");

    let issue = form.issues().password;

    assert!(issue.is_some());
    assert_eq!(issue, check_password_pairing(None, true).err());
}

#[rstest]
#[case::everything("#", true)]
#[case::one_level("a/+/b", true)]
#[case::two_lines("a/#\n\nb/+", true)]
#[case::hash_not_last("a/#/b", false)]
#[case::plus_in_a_level("a+", false)]
fn each_topic_filter_line_is_checked_by_the_engine(#[case] topics: &str, #[case] valid: bool) {
    let mut form = ConnectForm::default();
    form.topics.replace_text(topics);

    assert_eq!(form.issues().topics.is_none(), valid, "{topics}");
}

#[test]
fn a_bad_topic_filter_is_named_by_its_line_in_the_field() {
    let mut form = ConnectForm::default();
    form.topics.replace_text("home/#\n\na/#/b");

    let issue = form.issues().topics.unwrap();

    assert!(issue.starts_with("Line 3: "), "{issue}");
}

#[rstest]
#[case::empty("")]
#[case::blank_lines("\n  \n")]
fn a_session_needs_a_topic_filter(#[case] topics: &str) {
    let mut form = ConnectForm::default();
    form.topics.replace_text(topics);

    assert_eq!(
        form.issues().topics.as_deref(),
        Some("Add at least one topic filter")
    );
}

#[test]
fn message_files_need_a_folder_only_while_they_are_written() {
    let mut form = ConnectForm::default();
    form.received_msg_path.replace_text(" ");
    let off = form.issues().received_msg_path;

    form.disk_write = DiskWriteMode::AtEnd;

    assert_eq!(off, None);
    assert_eq!(
        form.issues().received_msg_path.as_deref(),
        Some("Enter a folder for message files")
    );
}

#[test]
fn a_blank_data_folder_is_refused() {
    let form = ConnectForm {
        data_folder: " ".to_owned(),
        ..ConnectForm::default()
    };

    assert_eq!(
        form.issues().data_folder.as_deref(),
        Some("Choose a data folder")
    );
}

#[test]
fn the_password_and_the_user_name_keep_their_spaces() {
    let mut form = ConnectForm::default();
    form.username.replace_text(" reader ");
    typed_password(&mut form, " marker 7 ");

    let (config, given) = form.to_config();

    assert_eq!(config.target.auth.username.as_deref(), Some(" reader "));
    let (password, source) = given.password.unwrap();
    assert_eq!(password.expose(), " marker 7 ");
    assert!(matches!(source, PasswordSource::Typed));
}

// Where the password would cross the network in the clear.

#[rstest]
#[case::remote_host("broker.example", false, true)]
#[case::localhost("localhost", false, false)]
#[case::upper_case("LOCALHOST", false, false)]
#[case::loopback("127.0.0.1", false, false)]
#[case::loopback_v6("::1", false, false)]
#[case::tls("broker.example", true, false)]
fn the_plain_text_notice_shows_for_a_typed_and_for_a_stored_password_alike(
    #[case] host: &str,
    #[case] tls_on: bool,
    #[case] shows: bool,
) {
    let mut typed = ConnectForm::default();
    typed.host.replace_text(host);
    typed.username.replace_text("reader");
    typed.tls_on = tls_on;
    let without_password = typed.plain_password_notice();
    typed_password(&mut typed, "marker-7");
    let mut config = home_config();
    config.target.host = host.to_owned();
    if tls_on {
        config.target.tls = TlsConfig::SystemRoots;
    }
    let stored = ConnectForm::from_config(&config, &profile_home(HOME_BROKER));

    assert_eq!(without_password, None);
    assert_eq!(typed.plain_password_notice().is_some(), shows);
    assert!(stored.password_is_stored());
    assert_eq!(stored.plain_password_notice().is_some(), shows);
}

// The stored password belongs to one broker and one user name.

fn edit_host(form: &mut ConnectForm) {
    form.host.replace_text("other.example");
}

fn edit_port(form: &mut ConnectForm) {
    form.port.replace_text("1884");
}

fn edit_username(form: &mut ConnectForm) {
    form.username.replace_text("writer");
}

#[rstest]
#[case::host(edit_host)]
#[case::port(edit_port)]
#[case::username(edit_username)]
fn editing_the_broker_or_the_user_name_drops_the_stored_password(
    #[case] edit: fn(&mut ConnectForm),
) {
    let mut form = home_form();
    let stored = form.password_is_stored();

    edit(&mut form);
    form.broker_edited();

    assert!(stored && !form.password_is_stored());
    assert_eq!(form.to_config().0.target.auth.stored, None);
}

#[test]
fn an_edit_that_names_the_same_broker_keeps_the_stored_password() {
    let mut form = home_form();

    form.host.replace_text(format!(" {HOME_HOST} "));
    form.port.replace_text("1883");
    form.broker_edited();

    assert!(form.password_is_stored());
}

#[test]
fn turning_tls_on_changes_the_default_port_and_with_it_the_stored_password() {
    let mut form = home_form();

    form.toggle_tls();

    assert_eq!(form.default_port(), 8883);
    assert!(!form.password_is_stored());
}

#[test]
fn typing_over_a_stored_password_makes_it_a_typed_one() {
    let mut form = home_form();

    typed_password(&mut form, "marker-7");

    assert!(form.password_is_typed() && !form.password_is_stored());
    assert!(form.to_config().1.password.is_some());
}

#[test]
fn a_save_that_landed_marks_the_typed_password_stored() {
    let mut form = home_form();
    typed_password(&mut form, "marker-7");
    let saved = form.pending_save();

    form.settle_after_save(&saved);

    assert!(form.password_is_stored() && !form.password_is_typed());
    assert!(form.password_edit().text.is_empty());
}

fn edit_password(form: &mut ConnectForm) {
    typed_password(form, "marker-8");
}

#[rstest]
#[case::password(edit_password)]
#[case::host(edit_host)]
#[case::username(edit_username)]
fn a_save_does_not_mark_what_was_edited_since_as_stored(#[case] edit: fn(&mut ConnectForm)) {
    let mut form = home_form();
    typed_password(&mut form, "marker-7");
    let saved = form.pending_save();

    edit(&mut form);
    form.settle_after_save(&saved);

    assert!(form.password_is_typed() && !form.password_is_stored());
}

#[test]
fn a_save_with_no_typed_password_leaves_the_stored_one() {
    let mut form = home_form();
    let saved = form.pending_save();

    form.settle_after_save(&saved);

    assert!(form.password_is_stored());
}

#[test]
fn debug_of_the_form_its_config_and_a_pending_save_shows_no_password() {
    let mut form = home_form();
    typed_password(&mut form, "marker-7");
    let (_, given) = form.to_config();

    let shown = format!("{form:?} {given:?} {:?}", form.pending_save());

    assert!(!shown.contains("marker"), "{shown}");
    assert!(!format!("{form:?}").contains(HOME_USER));
}
