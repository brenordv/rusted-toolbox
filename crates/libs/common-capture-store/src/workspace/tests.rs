use super::*;
use crate::test_config::{READY_CONFIG, TestConfig};
use common_file_utils::adoption::KeptReason;
use rstest::rstest;

const SPEC: WorkspaceSpec = WorkspaceSpec {
    env_var: "T_WORKSPACE",
    tool_folder: "t",
    legacy_home_folder: None,
    data_label: "t's profiles",
};

fn profile_folder(root: &Path, name: &str, config: Option<&str>) {
    let dir = root.join(name);
    std::fs::create_dir_all(&dir).unwrap();
    if let Some(config) = config {
        std::fs::write(dir.join(CONFIG_FILE_NAME), config).unwrap();
    }
}

#[rstest]
#[case::plain("orders")]
#[case::mixed("Orders-Dev_2")]
#[case::one_letter("a")]
#[case::dotted("a.b")]
#[case::longest(&"a".repeat(64))]
#[case::device_prefix_longer("com10")]
#[case::device_word_inside("console")]
#[case::device_word_start("nullable")]
fn a_valid_name_parses(#[case] text: &str) {
    assert_eq!(ProfileName::parse(text).unwrap().as_str(), text);
}

#[rstest]
#[case::empty("")]
#[case::too_long(&"a".repeat(65))]
#[case::hidden(".hidden")]
#[case::parent("..")]
#[case::flag_like("-x")]
#[case::underscore_first("_x")]
#[case::trailing_dot("a.")]
#[case::space("a b")]
#[case::slash("a/b")]
#[case::backslash("a\\b")]
#[case::colon("a:b")]
#[case::star("a*")]
#[case::non_ascii("é")]
#[case::control("a\u{1b}")]
fn a_name_outside_the_allow_list_is_refused_without_quoting_it(#[case] text: &str) {
    let error = ProfileName::parse(text).unwrap_err().to_string();

    assert!(error.starts_with("A profile name uses letters"), "{error}");
    assert!(text.is_empty() || !error.contains(text), "{error}");
}

#[rstest]
#[case::lower("con")]
#[case::upper("CON")]
#[case::with_extension("nul.txt")]
#[case::mixed_case("Com1")]
#[case::two_extensions("lpt9.tar.gz")]
fn a_windows_device_name_is_refused(#[case] text: &str) {
    let error = ProfileName::parse(text).unwrap_err().to_string();

    assert_eq!(
        error,
        format!("{text} is a device name on Windows; pick another name")
    );
}

#[test]
fn a_spec_without_a_legacy_folder_never_adopts() {
    let home = tempfile::tempdir().unwrap();

    let (workspace, adoption) =
        Workspace::locate_with(&SPEC, None, Some(home.path().to_owned())).unwrap();

    assert_eq!(
        workspace.root(),
        home.path()
            .join(".rusted-toolbox")
            .join("t")
            .join("profiles")
    );
    assert!(adoption.is_none());
}

#[test]
fn the_variable_named_by_the_spec_wins_and_is_named_in_errors() {
    let root = tempfile::tempdir().unwrap();
    let home = Some(PathBuf::from("home"));

    let (workspace, adoption) = Workspace::locate_with(
        &SPEC,
        Some(root.path().as_os_str().to_owned()),
        home.clone(),
    )
    .unwrap();
    let error = Workspace::locate_with(&SPEC, Some(OsString::from("profiles")), home)
        .unwrap_err()
        .to_string();

    assert_eq!(workspace.root(), root.path());
    assert!(adoption.is_none());
    assert_eq!(
        error,
        "T_WORKSPACE must be an absolute folder path; it is 'profiles'"
    );
}

fn looked(adoption: Adoption) -> Option<ProfilesAdoption> {
    Some(ProfilesAdoption {
        target: PathBuf::from("new"),
        adoption,
        data_label: SPEC.data_label,
    })
}

fn moved() -> Adoption {
    Adoption::Moved {
        from: PathBuf::from("old"),
    }
}

fn kept() -> Adoption {
    Adoption::KeptLegacy {
        legacy: PathBuf::from("old"),
        reason: KeptReason::SymbolicLink,
    }
}

#[rstest]
#[case::the_earlier_look_moved_them(looked(moved()), looked(Adoption::AlreadyThere), "moved")]
#[case::the_later_look_moved_them(looked(kept()), looked(moved()), "moved")]
#[case::only_the_earlier_look_ran(looked(moved()), None, "moved")]
#[case::only_the_later_look_ran(None, looked(kept()), "kept")]
#[case::both_kept_them(looked(kept()), looked(kept()), "kept")]
#[case::nothing_anywhere(looked(Adoption::Nothing), looked(Adoption::Nothing), "quiet")]
fn the_outcome_reported_is_the_later_look_unless_it_has_nothing_to_tell(
    #[case] earlier: Option<ProfilesAdoption>,
    #[case] later: Option<ProfilesAdoption>,
    #[case] expected: &str,
) {
    let reported = ProfilesAdoption::to_report(earlier, later).unwrap();

    let kind = match reported.adoption() {
        Adoption::Moved { .. } => "moved",
        Adoption::KeptLegacy { .. } => "kept",
        Adoption::OldNameLeft { .. } => "old name left",
        Adoption::BothPresent { .. } => "both",
        Adoption::Nothing | Adoption::AlreadyThere => "quiet",
    };
    assert_eq!(kind, expected);
}

#[tokio::test]
async fn listing_keeps_only_this_tools_configs() {
    let root = tempfile::tempdir().unwrap();
    profile_folder(root.path(), "orders", Some(READY_CONFIG));
    profile_folder(
        root.path(),
        "another-tool",
        Some(r#"{"tool":"eh","schema_version":1}"#),
    );
    profile_folder(root.path(), "empty", None);

    let entries = Workspace::at(root.path().to_owned())
        .list::<TestConfig>()
        .await
        .unwrap();

    let [entry] = entries.as_slice() else {
        panic!("expected one entry, got {entries:?}");
    };
    assert_eq!(entry.profile.name(), "orders");
    assert!(entry.state.is_ready());
}

#[test]
fn under_the_current_folder_a_data_folder_is_kept_as_given() {
    let absolute = tempfile::tempdir().unwrap();
    let home = ConfigHome::CurrentFolder(PathBuf::from("work"));

    assert_eq!(home.data_paths(".eh-data"), DataPaths::new(".eh-data"));
    assert_eq!(
        home.data_paths(absolute.path().to_str().unwrap()).base(),
        absolute.path()
    );
    assert_eq!(home.profile_name(), None);
    assert_eq!(home.dir(), Path::new("work"));
}

#[test]
fn under_a_profile_a_relative_data_folder_sits_inside_the_profile_folder() {
    let absolute = tempfile::tempdir().unwrap();
    let home = ConfigHome::Profile(Profile {
        name: "orders".to_owned(),
        dir: PathBuf::from("profiles").join("orders"),
    });

    assert_eq!(
        home.data_paths(".eh-data").base(),
        Path::new("profiles").join("orders").join(".eh-data")
    );
    assert_eq!(
        home.data_paths(absolute.path().to_str().unwrap()).base(),
        absolute.path()
    );
    assert_eq!(home.profile_name(), Some("orders"));
}

#[test]
fn the_current_folder_uses_a_recalled_folder_only_when_it_stays_inside() {
    let outside = tempfile::tempdir().unwrap();
    let home = ConfigHome::CurrentFolder(PathBuf::from("work"));

    assert!(home.uses_recalled_folder(".eh-data"));
    assert!(!home.uses_recalled_folder(outside.path().to_str().unwrap()));
    assert!(!home.uses_recalled_folder("../elsewhere"));
}

#[test]
fn a_profile_uses_any_recalled_folder() {
    let outside = tempfile::tempdir().unwrap();
    let home = ConfigHome::Profile(Profile {
        name: "orders".to_owned(),
        dir: PathBuf::from("profiles").join("orders"),
    });

    assert!(home.uses_recalled_folder(".eh-data"));
    assert!(home.uses_recalled_folder(outside.path().to_str().unwrap()));
}
