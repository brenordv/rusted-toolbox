//! Choosing where a run's `config.json` lives (the current folder, or a
//! saved profile with `--profile`) and reading it.

use crate::outcome::ConfigSource;
use crate::tool::ToolWords;
use anyhow::{Result, bail};
use common_capture_store::config_file::{CONFIG_FILE_NAME, ConfigLoad, ToolConfigFile};
use common_capture_store::workspace::{ConfigHome, ProfileName, Workspace};
use std::path::PathBuf;

/// A run's config home, the `config.json` recalled from it, and what
/// happened to that file.
pub type LoadedHome<C> = (ConfigHome, Option<C>, ConfigSource);

/// Whether a subcommand offers `--save-config` and whether it was given.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Saving {
    /// The subcommand has no `--save-config`.
    NotOffered,
    No,
    /// `--save-config`: a profile that does not exist yet is created.
    Yes,
}

/// The run's config home, the `config.json` recalled from it, and what
/// happened to that file. Without a `profile`, the home is `current_folder`
/// and its `config.json` is read only when `read_config` is set. With one,
/// the home is the profile `locate` finds, and its `config.json` is always
/// read. `load` is the tool's own reader of the `config.json` in a home.
///
/// # Errors
/// Fails when the profile name breaks the name rules, when the workspace
/// cannot be found or listed, when the profile does not exist and the run
/// does not save it, when the profile folder's `config.json` belongs to
/// another tool, and when `load` fails.
pub async fn load_home<C: ToolConfigFile>(
    profile: Option<&str>,
    saving: Saving,
    read_config: bool,
    current_folder: PathBuf,
    locate: impl FnOnce() -> Result<Workspace>,
    load: impl AsyncFnOnce(&ConfigHome) -> Result<ConfigLoad<C>>,
    words: &ToolWords,
) -> Result<LoadedHome<C>> {
    let Some(name) = profile else {
        let home = ConfigHome::CurrentFolder(current_folder);
        let (recalled, source) = if read_config {
            recall(load(&home).await?)
        } else {
            (None, ConfigSource::Disabled)
        };
        return Ok((home, recalled, source));
    };

    let name = ProfileName::parse(name)?;
    let workspace = locate()?;
    let home = ConfigHome::Profile(workspace.profile(&name).await?);
    let loaded = load(&home).await?;
    match (loaded, saving) {
        (ConfigLoad::Loaded(config), Saving::NotOffered | Saving::No | Saving::Yes) => {
            Ok((home, Some(*config), ConfigSource::Loaded))
        }
        (ConfigLoad::Missing, Saving::Yes) => Ok((home, None, ConfigSource::Missing)),
        (ConfigLoad::Missing, Saving::No | Saving::NotOffered) => {
            bail!(no_profile(&name, &workspace, saving, words))
        }
        (ConfigLoad::Foreign, Saving::NotOffered | Saving::No | Saving::Yes) => bail!(
            "'{}' is not an {name} config; a profile folder holds {name}'s config.json",
            home.dir().join(CONFIG_FILE_NAME).display(),
            name = words.name
        ),
    }
}

fn recall<C>(loaded: ConfigLoad<C>) -> (Option<C>, ConfigSource) {
    match loaded {
        ConfigLoad::Missing => (None, ConfigSource::Missing),
        ConfigLoad::Foreign => (None, ConfigSource::Foreign),
        ConfigLoad::Loaded(config) => (Some(*config), ConfigSource::Loaded),
    }
}

/// The error for a profile that does not exist, telling a run that can save
/// how to create it.
fn no_profile(
    name: &ProfileName,
    workspace: &Workspace,
    saving: Saving,
    words: &ToolWords,
) -> String {
    let name = name.as_str();
    let missing = format!(
        "No profile named {name} in '{}'. `{} profile list` shows the saved ones",
        workspace.root().display(),
        words.name
    );
    match saving {
        Saving::NotOffered => missing,
        Saving::No | Saving::Yes => {
            format!("{missing}; add --save-config to save this run as profile {name}")
        }
    }
}

#[cfg(test)]
mod tests;
