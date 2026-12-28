//! Profiles over a workspace nothing creates, for the profile models' and views' tests.

use crate::profiles::SecretLabel;
use crate::views::profiles::PickerWords;
use common_capture_store::config_file::ToolConfigFile;
use common_capture_store::workspace::{
    ConfigHome, Profile, ProfileEntry, ProfileName, ProfileState, Workspace,
};
use serde::{Deserialize, Serialize};
use std::path::PathBuf;

/// The words of a tool that saves in the folder it started in.
pub(crate) const SAVING_WORDS: PickerWords = PickerWords {
    launch: "Launch folder",
    list_command: "capture profile list",
    launch_saves: true,
};
/// The words of a tool that saves only into profiles.
pub(crate) const UNSAVED_WORDS: PickerWords = PickerWords {
    launch: "No profile",
    list_command: "mqtt profile list",
    launch_saves: false,
};

/// A profile that loads.
pub(crate) const ORDERS: &str = "orders";
/// Another profile that loads.
pub(crate) const BILLING: &str = "billing";
/// A profile folder whose `config.json` can't load.
pub(crate) const SCRATCH: &str = "scratch";

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct TestConfig {
    tool: String,
    schema_version: u32,
}

impl Default for TestConfig {
    fn default() -> Self {
        Self {
            tool: Self::TOOL_MARKER.to_owned(),
            schema_version: Self::SCHEMA_VERSION,
        }
    }
}

impl ToolConfigFile for TestConfig {
    const TOOL_MARKER: &'static str = "test-tool";
    const SCHEMA_VERSION: u32 = 1;

    fn tool(&self) -> &str {
        &self.tool
    }

    fn schema_version(&self) -> u32 {
        self.schema_version
    }
}

/// The one kind of typed secret the test tool has.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Password;

impl SecretLabel for Password {
    fn cleared(&self) -> &'static str {
        "The password you typed was cleared; it wasn't saved."
    }
}

pub(crate) fn launch_folder() -> PathBuf {
    PathBuf::from("test-launch")
}

pub(crate) fn launch_home() -> ConfigHome {
    ConfigHome::CurrentFolder(launch_folder())
}

pub(crate) fn test_workspace() -> Workspace {
    Workspace::at(PathBuf::from("test-workspace"))
}

/// The profile folder `name` of [`test_workspace`].
pub(crate) fn profile(name: &str) -> Profile {
    let name = ProfileName::parse(name).unwrap();
    tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap()
        .block_on(test_workspace().profile(&name))
        .unwrap()
}

pub(crate) fn profile_home(name: &str) -> ConfigHome {
    ConfigHome::Profile(profile(name))
}

pub(crate) fn ready(name: &str) -> ProfileEntry<TestConfig> {
    ProfileEntry {
        profile: profile(name),
        state: ProfileState::Ready(Box::default()),
    }
}

pub(crate) fn cannot_load(name: &str) -> ProfileEntry<TestConfig> {
    ProfileEntry {
        profile: profile(name),
        state: ProfileState::CannotLoad("missing field `target`".to_owned()),
    }
}

/// [`BILLING`] and [`ORDERS`] load, [`SCRATCH`] can't.
pub(crate) fn listing() -> Vec<ProfileEntry<TestConfig>> {
    vec![ready(BILLING), ready(ORDERS), cannot_load(SCRATCH)]
}
