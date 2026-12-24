//! The workspace of mqtt's connection profiles.

use common_capture_store::workspace::WorkspaceSpec;

/// mqtt's workspace: the folder that the variable `MQTT_WORKSPACE` names (an absolute path), or
/// `<home>/.rusted-toolbox/mqtt/profiles`. It has no older folder to move profiles from.
pub const MQTT_WORKSPACE: WorkspaceSpec = WorkspaceSpec {
    env_var: "MQTT_WORKSPACE",
    tool_folder: "mqtt",
    legacy_home_folder: None,
    data_label: "mqtt's profiles",
};

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::{MqttConfig, save_config};
    use common_capture_store::secret_store::SecretsStore;
    use common_capture_store::workspace::{ConfigHome, ProfileName, Workspace};
    use std::ffi::OsString;

    #[test]
    fn the_default_workspace_is_in_the_toolbox_home_and_adopts_nothing() {
        let home = tempfile::tempdir().unwrap();

        let (workspace, adoption) =
            Workspace::locate_with(&MQTT_WORKSPACE, None, Some(home.path().to_path_buf())).unwrap();

        assert_eq!(
            workspace.root(),
            home.path()
                .join(".rusted-toolbox")
                .join("mqtt")
                .join("profiles")
        );
        assert!(adoption.is_none());
    }

    #[test]
    fn a_relative_workspace_variable_fails_naming_the_variable() {
        let error = Workspace::locate_with(&MQTT_WORKSPACE, Some(OsString::from("profiles")), None)
            .unwrap_err();

        assert!(
            error
                .to_string()
                .contains("MQTT_WORKSPACE must be an absolute folder path"),
            "{error:#}"
        );
    }

    #[tokio::test]
    async fn the_listing_holds_mqtt_profiles_and_skips_another_tools() {
        let root = tempfile::tempdir().unwrap();
        let workspace = Workspace::at(root.path().to_path_buf());
        let profile = workspace
            .new_profile(&ProfileName::parse("home-broker").unwrap())
            .await
            .unwrap();
        let config = MqttConfig::defaults();
        let paths =
            ConfigHome::Profile(profile.clone()).data_paths(&config.storage.base_data_folder);
        let secrets = SecretsStore::open(&paths, &crate::storage::archive::MQTT_TOOL).unwrap();
        save_config(&profile, &config, &secrets, &Default::default()).unwrap();
        let other = root.path().join("other-tool");
        std::fs::create_dir(&other).unwrap();
        std::fs::write(
            other.join("config.json"),
            r#"{"tool": "eh", "schema_version": 1}"#,
        )
        .unwrap();

        let entries = workspace.list::<MqttConfig>().await.unwrap();

        assert_eq!(entries.len(), 1);
        assert_eq!(entries[0].profile.name(), "home-broker");
        assert!(entries[0].state.is_ready());
        assert!(
            profile
                .dir()
                .join(".mqtt-data")
                .join("mqtt-secrets.redb")
                .is_file()
        );
    }
}
