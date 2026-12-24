//! The workspace: one folder holding a tool's saved connection profiles, one
//! subfolder each. A profile folder looks like any working folder: a
//! `config.json` and, beside it, the data folder that config names.

use crate::config_file::{CONFIG_FILE_NAME, ConfigLoad, ToolConfigFile, read_config};
use crate::paths::{DataPaths, plain_relative};
use anyhow::{Context, bail};
use common_file_utils::adoption::{Adoption, Shape, adopt};
use common_file_utils::permissions::create_dir_all_owner_only;
use common_utils::file_system::{get_user_home_folder, toolbox_home_with};
use std::ffi::OsString;
use std::io::ErrorKind;
use std::path::{Path, PathBuf};
use tracing::debug;

/// The workspace folder inside a tool's folder in the toolbox home, and inside
/// a [`WorkspaceSpec::legacy_home_folder`].
const PROFILES_FOLDER: &str = "profiles";
/// The longest profile name, in characters.
const MAX_NAME_LENGTH: usize = 64;
/// Windows device names. A file name whose part before the first `.` is one
/// of these opens the device, so `nul.txt` is `NUL`.
const DEVICE_NAMES: [&str; 22] = [
    "CON", "PRN", "AUX", "NUL", "COM1", "COM2", "COM3", "COM4", "COM5", "COM6", "COM7", "COM8",
    "COM9", "LPT1", "LPT2", "LPT3", "LPT4", "LPT5", "LPT6", "LPT7", "LPT8", "LPT9",
];
const NOT_A_PROFILE_NAME: &str = "the folder name is not a valid profile name: rename it";

/// What a tool's workspace is called and where it lives.
#[derive(Clone, Copy, Debug)]
pub struct WorkspaceSpec {
    /// Environment variable naming the workspace folder (an absolute path).
    pub env_var: &'static str,
    /// The tool's folder in the toolbox home; the default workspace is
    /// `<home>/.rusted-toolbox/<tool_folder>/profiles`.
    pub tool_folder: &'static str,
    /// The folder under the home folder that held the workspace before the
    /// toolbox home; its `profiles` folder is adopted when the default
    /// workspace is located. `None`: there is nothing to adopt.
    pub legacy_home_folder: Option<&'static str>,
    /// What the profiles are called in the line that reports moving them.
    pub data_label: &'static str,
}

/// A profile name that is safe as a folder name on Windows, macOS, and
/// Linux: 1 to 64 ASCII letters, digits, `-`, `_`, and `.`, starting with a
/// letter or digit, not ending with `.`, and not a Windows device name. It
/// holds no separator, `..`, or drive prefix, so joining it under a folder
/// stays in that folder.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ProfileName(String);

impl ProfileName {
    /// Checks `text` against the name rules.
    ///
    /// # Errors
    /// Fails when `text` breaks a rule, naming the rule. The message quotes
    /// `text` only when every character is allowed.
    pub fn parse(text: &str) -> anyhow::Result<Self> {
        let bytes = text.as_bytes();
        let well_formed = (1..=MAX_NAME_LENGTH).contains(&bytes.len())
            && bytes
                .iter()
                .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_' | b'.'))
            && bytes.first().is_some_and(u8::is_ascii_alphanumeric)
            && !text.ends_with('.');
        if !well_formed {
            bail!(
                "A profile name uses letters, digits, '-', '_', and '.', starts with a letter or \
                 digit, does not end with '.', and has at most {MAX_NAME_LENGTH} characters"
            );
        }
        let stem = text.split('.').next().unwrap_or(text);
        if DEVICE_NAMES
            .iter()
            .any(|device| device.eq_ignore_ascii_case(stem))
        {
            bail!("{text} is a device name on Windows; pick another name");
        }
        Ok(Self(text.to_owned()))
    }

    /// The name as given.
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

/// One profile folder in the workspace, whether or not it exists yet.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Profile {
    name: String,
    dir: PathBuf,
}

impl Profile {
    /// The name as the folder spells it, or as given for a folder that does
    /// not exist yet.
    pub fn name(&self) -> &str {
        &self.name
    }

    /// The profile folder: `<workspace>/<name>`.
    pub fn dir(&self) -> &Path {
        &self.dir
    }
}

/// What listing found in one profile folder, for a tool whose config is `C`.
#[derive(Clone, Debug)]
pub enum ProfileState<C> {
    Ready(Box<C>),
    /// The folder holds the tool's `config.json`, but it cannot be used; the
    /// text says why.
    CannotLoad(String),
}

impl<C> ProfileState<C> {
    /// Whether the folder's `config.json` can be used.
    pub fn is_ready(&self) -> bool {
        match self {
            Self::Ready(_) => true,
            Self::CannotLoad(_) => false,
        }
    }
}

/// A profile folder and what its `config.json` holds.
#[derive(Clone, Debug)]
pub struct ProfileEntry<C> {
    /// The folder, named as it is on disk.
    pub profile: Profile,
    /// Whether its `config.json` can be used.
    pub state: ProfileState<C>,
}

/// The folder that holds the profiles.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Workspace {
    root: PathBuf,
}

/// A direct subfolder of the workspace root.
struct Subfolder {
    name: OsString,
    path: PathBuf,
}

/// What became of the profiles in a [`WorkspaceSpec::legacy_home_folder`] when
/// the default workspace was located.
#[derive(Debug)]
pub struct ProfilesAdoption {
    target: PathBuf,
    adoption: Adoption,
    data_label: &'static str,
}

impl ProfilesAdoption {
    /// What was found and done.
    pub fn adoption(&self) -> &Adoption {
        &self.adoption
    }

    /// Logs profiles moved from the old folder, or left there, at `warn`.
    pub fn report(&self) {
        self.adoption.report(self.data_label, &self.target);
    }

    /// The one to report for a run that located the workspace twice, `earlier` and then
    /// `later`: the later look, which saw the folders last, unless it had nothing to tell (the
    /// earlier look made the move it then found done), in which case the earlier one.
    pub fn to_report(earlier: Option<Self>, later: Option<Self>) -> Option<Self> {
        match later {
            Some(later) if !later.adoption.is_quiet() => Some(later),
            later => earlier.or(later),
        }
    }
}

impl Workspace {
    /// The workspace at the variable `spec.env_var` names, or, when the variable is unset or
    /// empty, the default one: `<home>/.rusted-toolbox/<spec.tool_folder>/profiles`. When the
    /// spec names a legacy folder, profiles only in `<home>/<legacy folder>/profiles` are moved
    /// to the default workspace first (one rename of the whole folder); when they cannot be,
    /// the old folder stays the workspace. The adoption is `None` under the variable (a folder
    /// the user chose is never moved) and when the spec names no legacy folder.
    ///
    /// # Errors
    /// Fails when the variable is set to a path that is not absolute, or
    /// when it is unset and there is no home folder.
    pub fn locate(spec: &WorkspaceSpec) -> anyhow::Result<(Self, Option<ProfilesAdoption>)> {
        Self::locate_with(spec, std::env::var_os(spec.env_var), get_user_home_folder())
    }

    /// [`Workspace::locate`] with `variable` as the value of the variable `spec.env_var` names
    /// and `home` as the home folder.
    ///
    /// # Errors
    /// Fails when `variable` is a path that is not absolute, or when it is `None` or empty and
    /// `home` is `None` or not absolute.
    pub fn locate_with(
        spec: &WorkspaceSpec,
        variable: Option<OsString>,
        home: Option<PathBuf>,
    ) -> anyhow::Result<(Self, Option<ProfilesAdoption>)> {
        let env_var = spec.env_var;
        if let Some(value) = variable.filter(|value| !value.is_empty()) {
            let root = PathBuf::from(value);
            if !root.is_absolute() {
                bail!(
                    "{env_var} must be an absolute folder path; it is '{}'",
                    root.display()
                );
            }
            return Ok((Self::at(root), None));
        }
        let Some(toolbox) = toolbox_home_with(home.clone()) else {
            bail!(
                "No home folder was found to keep profiles in; set {env_var} to an absolute \
                 folder path"
            );
        };
        let target = toolbox.join(spec.tool_folder).join(PROFILES_FOLDER);
        let Some(legacy_home_folder) = spec.legacy_home_folder else {
            return Ok((Self::at(target), None));
        };
        let legacy = home.map(|home| home.join(legacy_home_folder).join(PROFILES_FOLDER));
        let adoption = adopt(legacy.as_deref(), &target, Shape::Folder);
        let workspace = Self::at(adoption.path_in_use(&target));
        Ok((
            workspace,
            Some(ProfilesAdoption {
                target,
                adoption,
                data_label: spec.data_label,
            }),
        ))
    }

    /// The workspace whose profile folders sit directly under `root`.
    pub fn at(root: PathBuf) -> Self {
        Self { root }
    }

    /// The folder that holds the profile folders.
    pub fn root(&self) -> &Path {
        &self.root
    }

    /// The folder a profile named `name` has or would have: an existing
    /// folder whose name matches ignoring ASCII case, else `<root>/<name>`.
    ///
    /// # Errors
    /// Fails when the root exists but cannot be listed, or when two folders
    /// match `name` ignoring case.
    pub async fn profile(&self, name: &ProfileName) -> anyhow::Result<Profile> {
        let mut matching: Vec<Subfolder> = self
            .subfolders()
            .await?
            .into_iter()
            .filter(|folder| {
                folder
                    .name
                    .to_str()
                    .is_some_and(|folder_name| folder_name.eq_ignore_ascii_case(name.as_str()))
            })
            .collect();
        matching.sort_by(|first, second| first.name.cmp(&second.name));
        match matching.as_slice() {
            [] => Ok(Profile {
                name: name.as_str().to_owned(),
                dir: self.root.join(name.as_str()),
            }),
            [folder] => Ok(Profile {
                name: folder.name.to_string_lossy().into_owned(),
                dir: folder.path.clone(),
            }),
            [first, second, ..] => bail!(
                "Two profile folders match {} ignoring case: '{}' and '{}'; rename one",
                name.as_str(),
                first.name.to_string_lossy(),
                second.name.to_string_lossy()
            ),
        }
    }

    /// The folder for a new profile named `name`, created when missing (with the root, when
    /// that is missing too; owner-only on Unix): an existing folder whose name matches
    /// ignoring ASCII case and that holds no `config.json` is used as it is, else
    /// `<root>/<name>`.
    ///
    /// # Errors
    /// Fails when the root exists but cannot be listed, when two folders match `name` ignoring
    /// case, when the folder already holds a `config.json` or cannot be checked for one, and
    /// when the folder cannot be created.
    pub async fn new_profile(&self, name: &ProfileName) -> anyhow::Result<Profile> {
        let profile = self.profile(name).await?;
        let config = profile.dir.join(CONFIG_FILE_NAME);
        let taken = tokio::fs::try_exists(&config)
            .await
            .with_context(|| format!("Failed to check for '{}'", config.display()))?;
        if taken {
            bail!(
                "A profile named {} already exists in '{}'",
                profile.name,
                self.root.display()
            );
        }
        let dir = profile.dir.clone();
        let reused = tokio::task::spawn_blocking(move || {
            // Only the log line reads it, so a folder that can't be inspected counts as new.
            let reused = dir.is_dir();
            create_dir_all_owner_only(&dir).with_context(|| {
                format!("Failed to create the profile folder '{}'", dir.display())
            })?;
            anyhow::Ok(reused)
        })
        .await
        .context("Creating the profile folder stopped unexpectedly")??;
        debug!(path = %profile.dir.display(), reused, "profile folder ready");
        Ok(profile)
    }

    /// Every profile folder of the tool whose config is `C`: a subfolder
    /// holding that tool's `config.json`, including one whose name or config
    /// cannot be used. Sorted by name ignoring ASCII case. A missing root
    /// lists nothing. Nothing is logged per profile.
    ///
    /// # Errors
    /// Fails when the root exists but cannot be listed.
    pub async fn list<C: ToolConfigFile>(&self) -> anyhow::Result<Vec<ProfileEntry<C>>> {
        let mut entries = Vec::new();
        for folder in self.subfolders().await? {
            let valid_name = folder
                .name
                .to_str()
                .is_some_and(|text| ProfileName::parse(text).is_ok());
            let state = match (read_config::<C>(&folder.path).await, valid_name) {
                (Ok(ConfigLoad::Missing | ConfigLoad::Foreign), _) => {
                    debug!(
                        path = %folder.path.display(),
                        "Skipped a workspace folder without an {} config.json",
                        C::TOOL_MARKER
                    );
                    continue;
                }
                (Ok(ConfigLoad::Loaded(_)) | Err(_), false) => {
                    ProfileState::CannotLoad(NOT_A_PROFILE_NAME.to_owned())
                }
                (Ok(ConfigLoad::Loaded(config)), true) => ProfileState::Ready(config),
                (Err(error), true) => ProfileState::CannotLoad(format!("{error:#}")),
            };
            entries.push(ProfileEntry {
                profile: Profile {
                    name: folder.name.to_string_lossy().into_owned(),
                    dir: folder.path,
                },
                state,
            });
        }
        entries.sort_by_cached_key(|entry| {
            (
                entry.profile.name.to_ascii_lowercase(),
                entry.profile.name.clone(),
            )
        });
        let ready = entries
            .iter()
            .filter(|entry| entry.state.is_ready())
            .count();
        debug!(
            ready,
            cannot_load = entries.len() - ready,
            "Listed profiles"
        );
        Ok(entries)
    }

    /// The root's direct subfolders, links followed. A missing root has
    /// none.
    async fn subfolders(&self) -> anyhow::Result<Vec<Subfolder>> {
        let listing_error = || format!("Failed to list the workspace '{}'", self.root.display());
        let mut entries = match tokio::fs::read_dir(&self.root).await {
            Ok(entries) => entries,
            Err(error) if error.kind() == ErrorKind::NotFound => return Ok(Vec::new()),
            Err(error) => return Err(anyhow::Error::new(error).context(listing_error())),
        };
        let mut folders = Vec::new();
        while let Some(entry) = entries.next_entry().await.with_context(listing_error)? {
            let path = entry.path();
            // An entry that is not a folder, or that cannot be inspected (a
            // link to nowhere), holds no profile; one such entry must not
            // hide the others.
            match tokio::fs::metadata(&path).await {
                Ok(metadata) if metadata.is_dir() => folders.push(Subfolder {
                    name: entry.file_name(),
                    path,
                }),
                Ok(_) => debug!(
                    path = %path.display(),
                    "Skipped a workspace entry that is not a folder"
                ),
                Err(error) => debug!(
                    path = %path.display(),
                    error = %error,
                    "Skipped a workspace entry that cannot be inspected"
                ),
            }
        }
        Ok(folders)
    }
}

/// The folder a run's `config.json` is read from and saved to.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ConfigHome {
    /// The folder the tool was started in.
    CurrentFolder(PathBuf),
    Profile(Profile),
}

impl ConfigHome {
    /// The folder `config.json` is read from and saved to.
    pub fn dir(&self) -> &Path {
        match self {
            Self::CurrentFolder(dir) => dir,
            Self::Profile(profile) => profile.dir(),
        }
    }

    /// The profile's name; `None` for the current folder.
    pub fn profile_name(&self) -> Option<&str> {
        match self {
            Self::CurrentFolder(_) => None,
            Self::Profile(profile) => Some(profile.name()),
        }
    }

    /// The data folder `base_data_folder` names from this home. Under a
    /// profile, a relative folder sits inside the profile folder; under the
    /// current folder it stays relative, so it resolves against the folder
    /// the tool was started in. An absolute folder is kept as given.
    pub fn data_paths(&self, base_data_folder: &str) -> DataPaths {
        match self {
            Self::CurrentFolder(_) => DataPaths::new(base_data_folder),
            Self::Profile(profile) => DataPaths::new(profile.dir().join(base_data_folder)),
        }
    }

    /// Whether this home uses `folder`, a folder its `config.json` names (the data folder, the
    /// export folder, or the received message path). A profile uses any folder: it sits in the
    /// user's own workspace. The current folder uses only a [`plain_relative`] one, which stays
    /// inside it: its `config.json` can come with a cloned repository, and an absolute, climbing,
    /// or network folder there would send the archive, the secrets file, or exported messages
    /// somewhere the user never chose. The check reads the text only; the folder is not touched.
    ///
    /// The guard is for a `config.json` in the current folder. A tool that reads no
    /// `config.json` there has no recalled folder under the current folder, so the check never
    /// refuses a folder for that tool.
    pub fn uses_recalled_folder(&self, folder: &str) -> bool {
        match self {
            Self::CurrentFolder(_) => plain_relative(folder),
            Self::Profile(_) => true,
        }
    }
}

#[cfg(test)]
mod tests;
