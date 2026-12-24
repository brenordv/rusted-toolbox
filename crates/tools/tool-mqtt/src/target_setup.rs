//! Turning a run's merged configuration into the broker target it connects to, saving the
//! profile first when asked.

use anyhow::bail;
use common_capture_cli::render::{Renderer, display};
use common_capture_store::paths::DataPaths;
use common_capture_store::secret_store::SecretsStore;
use common_capture_store::workspace::{ConfigHome, Profile};
use mqtt_core::config::{MqttConfig, SensitiveValues, save_config};
use mqtt_core::connection::BrokerTarget;
use mqtt_core::storage::archive::MQTT_TOOL;
use std::io::Write;

/// What [`prepare_target`] works from.
pub(crate) struct TargetSetup<'a> {
    pub config: &'a MqttConfig,
    /// The password given by flag or environment.
    pub given: &'a SensitiveValues,
    /// Typed for this run; never saved.
    pub client_id: Option<&'a str>,
    pub paths: &'a DataPaths,
    pub save_config: bool,
    /// The profile folder, where `config.json` is saved.
    pub home: &'a ConfigHome,
}

/// Builds the broker target, opening the secrets file only when the profile is saved or its
/// stored password is needed, and saves the profile first when `save_config` is set. Prints
/// the saved notice, and the notice for a password that would cross the network without TLS.
///
/// # Errors
/// Fails when `save_config` is set without a profile, when the secrets file cannot be opened
/// or read, when saving fails, when the profile marks a password as stored and the secrets
/// file has none, and when a value of the target breaks its rule or the CA file cannot be
/// read.
pub(crate) async fn prepare_target<O: Write, E: Write>(
    setup: &TargetSetup<'_>,
    renderer: &mut Renderer<O, E>,
) -> anyhow::Result<BrokerTarget> {
    let config = setup.config;
    let profile = profile_of(setup.home);
    let client_id = setup.client_id.map(str::to_owned);
    let save_to = match (setup.save_config, profile) {
        (true, None) => bail!("--save-config needs --profile NAME"),
        (true, Some(profile)) => Some(profile),
        (false, _) => None,
    };
    let input = if save_to.is_none() && !config.needs_stored_secret(setup.given) {
        config.target_input(profile, setup.given, None, client_id)?
    } else {
        let secrets = SecretsStore::open(setup.paths, &MQTT_TOOL)?;
        if let Some(profile) = save_to {
            save_config(profile, config, &secrets, setup.given)?;
            renderer.notice(&saved_notice(config, setup.given, setup.paths, profile));
        }
        config.target_input(profile, setup.given, Some(&secrets), client_id)?
    };

    let target = BrokerTarget::resolve(input).await?;
    if let Some(notice) = target.plain_password_notice() {
        renderer.notice(&format!(
            "{} Add --tls if the broker offers it.",
            display(notice)
        ));
    }
    Ok(target)
}

fn profile_of(home: &ConfigHome) -> Option<&Profile> {
    match home {
        ConfigHome::Profile(profile) => Some(profile),
        ConfigHome::CurrentFolder(_) => None,
    }
}

/// The stderr line for a saved profile. It names the secrets file when the save stored the
/// password given for this run.
pub(crate) fn saved_notice(
    config: &MqttConfig,
    given: &SensitiveValues,
    paths: &DataPaths,
    profile: &Profile,
) -> String {
    let saved = format!("Saved profile {}", display(profile.name()));
    if given.password.is_none() || config.target.auth.stored.is_none() {
        return saved;
    }
    format!(
        "{saved}; the password is stored in '{}' (not encrypted)",
        display(paths.secrets_db(&MQTT_TOOL).display().to_string())
    )
}

#[cfg(test)]
mod tests;
