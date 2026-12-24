use crate::EH_WORKSPACE;
use crate::config::ToolConfig;
use common_capture_store::config_file::CONFIG_FILE_NAME;
use common_capture_store::workspace::{
    ProfileEntry, ProfileName, ProfileState, ProfilesAdoption, Workspace,
};
use common_file_utils::adoption::Adoption;
use rstest::rstest;
use std::ffi::OsString;
use std::path::{Path, PathBuf};

const NOT_A_PROFILE_NAME: &str = "the folder name is not a valid profile name: rename it";
const READY_CONFIG: &str = r#"{"tool":"eh","schema_version":1,"target":{"namespace":"orders.servicebus.windows.net","event_hub":"orders","auth":{"method":"credential","credential":{"kind":"developer-tools"}}}}"#;
const PASTED_SECRET: &str = "SharedAccessKey=pasted-secret";

fn invalid_config() -> String {
    format!(
        r#"{{"tool":"eh","schema_version":1,"target":{{"auth":{{"method":"Endpoint=sb://x/;{PASTED_SECRET}"}}}}}}"#
    )
}

fn profile_folder(root: &Path, name: &str, config: Option<&str>) {
    let dir = root.join(name);
    std::fs::create_dir_all(&dir).unwrap();
    if let Some(config) = config {
        std::fs::write(dir.join(CONFIG_FILE_NAME), config).unwrap();
    }
}

fn name(text: &str) -> ProfileName {
    ProfileName::parse(text).unwrap()
}

#[test]
fn an_absolute_workspace_variable_wins_over_the_home_folder() {
    let root = tempfile::tempdir().unwrap();

    let (workspace, adoption) = Workspace::locate_with(
        &EH_WORKSPACE,
        Some(root.path().as_os_str().to_owned()),
        Some(PathBuf::from("home")),
    )
    .unwrap();

    assert_eq!(workspace.root(), root.path());
    assert!(adoption.is_none());
}

#[test]
fn under_the_workspace_variable_profiles_in_the_old_folder_stay_where_they_are() {
    let root = tempfile::tempdir().unwrap();
    let home = tempfile::tempdir().unwrap();
    let old = home.path().join(".eh").join("profiles");
    profile_folder(&old, "orders", Some(READY_CONFIG));

    let (workspace, adoption) = Workspace::locate_with(
        &EH_WORKSPACE,
        Some(root.path().as_os_str().to_owned()),
        Some(home.path().to_owned()),
    )
    .unwrap();

    assert_eq!(workspace.root(), root.path());
    assert!(adoption.is_none());
    assert!(old.join("orders").join(CONFIG_FILE_NAME).is_file());
    assert!(!home.path().join(".rusted-toolbox").exists());
}

#[test]
fn a_relative_workspace_variable_is_refused_naming_it() {
    let error = Workspace::locate_with(
        &EH_WORKSPACE,
        Some(OsString::from("profiles")),
        Some(PathBuf::from("home")),
    )
    .unwrap_err()
    .to_string();

    assert!(
        error.contains("EH_WORKSPACE must be an absolute folder path"),
        "{error}"
    );
}

#[rstest]
#[case::unset(None)]
#[case::empty(Some(OsString::new()))]
fn without_the_variable_the_workspace_is_in_the_toolbox_home(#[case] variable: Option<OsString>) {
    let home = tempfile::tempdir().unwrap();

    let (workspace, adoption) =
        Workspace::locate_with(&EH_WORKSPACE, variable, Some(home.path().to_owned())).unwrap();

    assert_eq!(
        workspace.root(),
        home.path()
            .join(".rusted-toolbox")
            .join("eh")
            .join("profiles")
    );
    assert!(matches!(
        adoption.as_ref().map(ProfilesAdoption::adoption),
        Some(Adoption::Nothing)
    ));
}

#[tokio::test]
async fn profiles_only_in_the_old_folder_move_to_the_toolbox_home_and_list_from_there() {
    let home = tempfile::tempdir().unwrap();
    let old = home.path().join(".eh").join("profiles");
    profile_folder(&old, "orders", Some(READY_CONFIG));
    std::fs::create_dir_all(home.path().join(".eh").join("logs")).unwrap();

    let (workspace, adoption) =
        Workspace::locate_with(&EH_WORKSPACE, None, Some(home.path().to_owned())).unwrap();

    let new = home
        .path()
        .join(".rusted-toolbox")
        .join("eh")
        .join("profiles");
    assert_eq!(workspace.root(), new);
    assert!(matches!(
        adoption.as_ref().map(ProfilesAdoption::adoption),
        Some(Adoption::Moved { .. })
    ));
    let names: Vec<String> = workspace
        .list::<ToolConfig>()
        .await
        .unwrap()
        .into_iter()
        .map(|entry| entry.profile.name().to_owned())
        .collect();
    assert_eq!(names, ["orders"]);
    assert!(!old.exists());
    assert!(home.path().join(".eh").join("logs").is_dir());
}

#[test]
fn profiles_that_cannot_move_keep_the_old_folder_as_the_workspace() {
    let home = tempfile::tempdir().unwrap();
    let old = home.path().join(".eh").join("profiles");
    profile_folder(&old, "orders", Some(READY_CONFIG));
    let toolbox = home.path().join(".rusted-toolbox");
    std::fs::create_dir_all(&toolbox).unwrap();
    std::fs::write(toolbox.join("eh"), b"a file where eh's folder goes").unwrap();

    let (workspace, adoption) =
        Workspace::locate_with(&EH_WORKSPACE, None, Some(home.path().to_owned())).unwrap();

    assert_eq!(workspace.root(), old);
    assert!(matches!(
        adoption.as_ref().map(ProfilesAdoption::adoption),
        Some(Adoption::KeptLegacy { .. })
    ));
    assert!(old.join("orders").join(CONFIG_FILE_NAME).is_file());
}

#[rstest]
#[case::no_home(None)]
#[case::relative_home(Some(PathBuf::from("home")))]
fn without_the_variable_or_a_home_folder_locating_fails_naming_the_variable(
    #[case] home: Option<PathBuf>,
) {
    let error = Workspace::locate_with(&EH_WORKSPACE, None, home)
        .unwrap_err()
        .to_string();

    assert!(error.contains("set EH_WORKSPACE"), "{error}");
}

#[tokio::test]
async fn a_profile_in_a_missing_workspace_is_a_folder_under_the_root() {
    let root = tempfile::tempdir().unwrap();
    let workspace = Workspace::at(root.path().join("missing"));

    let profile = workspace.profile(&name("orders")).await.unwrap();

    assert_eq!(profile.name(), "orders");
    assert_eq!(profile.dir(), root.path().join("missing").join("orders"));
}

#[tokio::test]
async fn an_existing_folder_is_found_ignoring_case_and_keeps_its_spelling() {
    let root = tempfile::tempdir().unwrap();
    profile_folder(root.path(), "Orders", None);

    let profile = Workspace::at(root.path().to_owned())
        .profile(&name("orders"))
        .await
        .unwrap();

    assert_eq!(profile.name(), "Orders");
    assert_eq!(profile.dir(), root.path().join("Orders"));
}

#[tokio::test]
async fn a_file_with_the_profile_name_is_not_the_profile_folder() {
    let root = tempfile::tempdir().unwrap();
    std::fs::write(root.path().join("ORDERS"), "x").unwrap();

    let profile = Workspace::at(root.path().to_owned())
        .profile(&name("orders"))
        .await
        .unwrap();

    assert_eq!(profile.dir(), root.path().join("orders"));
}

#[tokio::test]
async fn a_workspace_root_that_is_a_file_fails_to_find_a_profile() {
    let root = tempfile::tempdir().unwrap();
    let file = root.path().join("not-a-folder");
    std::fs::write(&file, "x").unwrap();

    let error = Workspace::at(file)
        .profile(&name("orders"))
        .await
        .unwrap_err();

    assert!(
        error.to_string().contains("Failed to list the workspace"),
        "{error:#}"
    );
}

#[cfg(target_os = "linux")]
#[tokio::test]
async fn two_folders_that_match_ignoring_case_fail_naming_both() {
    let root = tempfile::tempdir().unwrap();
    profile_folder(root.path(), "Orders", None);
    profile_folder(root.path(), "orders", None);

    let error = Workspace::at(root.path().to_owned())
        .profile(&name("ORDERS"))
        .await
        .unwrap_err()
        .to_string();

    assert_eq!(
        error,
        "Two profile folders match ORDERS ignoring case: 'Orders' and 'orders'; rename one"
    );
}

#[tokio::test]
async fn a_new_profile_creates_its_folder_and_a_missing_root() {
    let root = tempfile::tempdir().unwrap();
    let workspace = Workspace::at(root.path().join("missing"));

    let profile = workspace.new_profile(&name("orders-new")).await.unwrap();

    assert_eq!(profile.name(), "orders-new");
    assert_eq!(
        profile.dir(),
        root.path().join("missing").join("orders-new")
    );
    assert!(profile.dir().is_dir());
}

#[cfg(unix)]
#[tokio::test]
async fn a_new_profile_folder_and_its_new_root_have_no_group_or_other_bits() {
    use std::os::unix::fs::PermissionsExt;

    let root = tempfile::tempdir().unwrap();
    let workspace = Workspace::at(root.path().join("missing"));

    let profile = workspace.new_profile(&name("orders-new")).await.unwrap();

    for dir in [workspace.root(), profile.dir()] {
        let mode = std::fs::metadata(dir).unwrap().permissions().mode();
        assert_eq!(mode & 0o077, 0, "{}", dir.display());
    }
}

#[tokio::test]
async fn a_folder_without_a_config_is_reused_with_its_spelling() {
    let root = tempfile::tempdir().unwrap();
    profile_folder(root.path(), "Orders", None);

    let profile = Workspace::at(root.path().to_owned())
        .new_profile(&name("orders"))
        .await
        .unwrap();

    assert_eq!(profile.name(), "Orders");
    assert_eq!(profile.dir(), root.path().join("Orders"));
}

#[tokio::test]
async fn a_folder_holding_a_config_is_refused_naming_the_profile() {
    let root = tempfile::tempdir().unwrap();
    profile_folder(root.path(), "orders", Some(READY_CONFIG));

    let error = Workspace::at(root.path().to_owned())
        .new_profile(&name("ORDERS"))
        .await
        .unwrap_err()
        .to_string();

    assert!(
        error.starts_with("A profile named orders already exists in "),
        "{error}"
    );
    let kept = std::fs::read_to_string(root.path().join("orders").join(CONFIG_FILE_NAME)).unwrap();
    assert_eq!(kept, READY_CONFIG);
}

#[tokio::test]
async fn a_file_named_like_the_new_profile_fails_naming_its_path() {
    let root = tempfile::tempdir().unwrap();
    let file = root.path().join("orders");
    std::fs::write(&file, "x").unwrap();

    let error = Workspace::at(root.path().to_owned())
        .new_profile(&name("orders"))
        .await
        .unwrap_err();

    assert!(
        format!("{error:#}").contains(&file.display().to_string()),
        "{error:#}"
    );
    assert!(file.is_file());
}

#[tokio::test]
async fn a_missing_workspace_lists_nothing() {
    let root = tempfile::tempdir().unwrap();

    let entries = Workspace::at(root.path().join("missing"))
        .list::<ToolConfig>()
        .await
        .unwrap();

    assert!(entries.is_empty());
}

#[tokio::test]
async fn a_workspace_root_that_is_a_file_fails_to_list() {
    let root = tempfile::tempdir().unwrap();
    let file = root.path().join("not-a-folder");
    std::fs::write(&file, "x").unwrap();

    let error = Workspace::at(file).list::<ToolConfig>().await.unwrap_err();

    assert!(
        error.to_string().contains("Failed to list the workspace"),
        "{error:#}"
    );
}

fn listed(entries: &[ProfileEntry<ToolConfig>]) -> Vec<(&str, Option<&str>)> {
    entries
        .iter()
        .map(|entry| {
            let reason = match &entry.state {
                ProfileState::Ready(_) => None,
                ProfileState::CannotLoad(reason) => Some(reason.as_str()),
            };
            (entry.profile.name(), reason)
        })
        .collect()
}

#[tokio::test]
async fn listing_shows_eh_profiles_sorted_ignoring_case_and_skips_the_rest() {
    let root = tempfile::tempdir().unwrap();
    profile_folder(root.path(), "orders", Some(READY_CONFIG));
    profile_folder(root.path(), "Billing", Some(READY_CONFIG));
    profile_folder(root.path(), "empty", None);
    profile_folder(root.path(), "other-tool", Some(r#"{"tool":"other"}"#));
    profile_folder(root.path(), "My Orders", Some(READY_CONFIG));
    std::fs::write(root.path().join("notes.txt"), "x").unwrap();

    let entries = Workspace::at(root.path().to_owned())
        .list::<ToolConfig>()
        .await
        .unwrap();

    assert_eq!(
        listed(&entries),
        [
            ("Billing", None),
            ("My Orders", Some(NOT_A_PROFILE_NAME)),
            ("orders", None),
        ]
    );
    assert_eq!(entries[2].profile.dir(), root.path().join("orders"));
}

#[tokio::test]
async fn a_profile_whose_config_is_invalid_is_listed_with_the_redacted_reason() {
    let root = tempfile::tempdir().unwrap();
    profile_folder(root.path(), "scratch", Some(&invalid_config()));

    let entries = Workspace::at(root.path().to_owned())
        .list::<ToolConfig>()
        .await
        .unwrap();

    let [entry] = entries.as_slice() else {
        panic!("expected one entry, got {entries:?}");
    };
    let ProfileState::CannotLoad(reason) = &entry.state else {
        panic!("expected a profile that cannot load, got {entry:?}");
    };
    assert!(
        reason.contains("is an eh config, but it is not valid"),
        "{reason}"
    );
    assert!(!reason.contains(PASTED_SECRET), "{reason}");
}

#[tokio::test]
async fn a_ready_profile_carries_its_config() {
    let root = tempfile::tempdir().unwrap();
    profile_folder(root.path(), "orders", Some(READY_CONFIG));

    let entries = Workspace::at(root.path().to_owned())
        .list::<ToolConfig>()
        .await
        .unwrap();

    let ProfileState::Ready(config) = &entries[0].state else {
        panic!("expected a ready profile, got {entries:?}");
    };
    assert_eq!(config.target.event_hub.as_deref(), Some("orders"));
}

#[cfg(unix)]
#[tokio::test]
async fn a_link_to_nowhere_is_skipped() {
    let root = tempfile::tempdir().unwrap();
    profile_folder(root.path(), "orders", Some(READY_CONFIG));
    std::os::unix::fs::symlink(root.path().join("nowhere"), root.path().join("dangling")).unwrap();

    let entries = Workspace::at(root.path().to_owned())
        .list::<ToolConfig>()
        .await
        .unwrap();

    assert_eq!(listed(&entries), [("orders", None)]);
}
