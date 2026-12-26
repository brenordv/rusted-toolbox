//! The demo's profile workspace: two profiles that load and one that can't, written under the
//! demo's temporary root.

use crate::services::{CreateRequest, create_profile};
use anyhow::Context;
use common_capture_store::config_file::{CONFIG_FILE_NAME, StoredSecret};
use common_capture_store::workspace::{ProfileName, Workspace};
use common_utils::string_utils::SecretString;
use mqtt_core::config::{
    AuthConfig, MqttConfig, PasswordSource, SensitiveValues, TargetConfig, TlsConfig,
};
use std::path::Path;
use tracing::debug;

/// The workspace folder inside the demo's root.
const WORKSPACE_FOLDER: &str = "workspace";
/// A profile with a user name and a stored password.
pub const HOME_LAB: &str = "home-lab";
/// A profile over TLS with two topic filters.
pub const FACTORY_FLOOR: &str = "factory-floor";
/// A profile folder whose `config.json` is marked mqtt's but is not valid.
const OLD_GARAGE: &str = "old-garage";
/// What [`OLD_GARAGE`] holds: mqtt's marker and a host that is not text.
const BROKEN_CONFIG: &str =
    "{\"tool\": \"mqtt\", \"schema_version\": 1, \"target\": {\"host\": 7}}\n";
/// A made-up password; it opens nothing.
const DEMO_PASSWORD: &str = "demo";

/// The demo's workspace: `<root>/workspace`, empty until [`seed_profiles`] fills it.
pub fn workspace(root: &Path) -> Workspace {
    Workspace::at(root.join(WORKSPACE_FOLDER))
}

/// Writes the demo's profiles. Each data folder stays inside its profile folder.
///
/// # Errors
/// Fails when a folder, a secrets file, or a `config.json` cannot be written.
pub async fn seed_profiles(root: &Path) -> anyhow::Result<()> {
    let workspace = workspace(root);
    let mut home = MqttConfig::new(TargetConfig {
        auth: AuthConfig {
            username: Some("sensors".to_owned()),
            stored: Some(StoredSecret::LocalDb),
        },
        ..TargetConfig::default()
    });
    home.read.topics = vec!["home/#".to_owned()];
    let password = SecretString::from(DEMO_PASSWORD.to_owned());
    let given = SensitiveValues {
        password: Some((password, PasswordSource::Typed)),
    };
    save(&workspace, HOME_LAB, home, given).await?;

    let mut factory = MqttConfig::new(TargetConfig {
        host: "broker.factory.example".to_owned(),
        tls: TlsConfig::SystemRoots,
        ..TargetConfig::default()
    });
    factory.read.topics = vec!["line/+/temperature".to_owned(), "line/+/state".to_owned()];
    factory.read.qos = 1;
    let given = SensitiveValues::default();
    save(&workspace, FACTORY_FLOOR, factory, given).await?;

    let broken = workspace.root().join(OLD_GARAGE);
    std::fs::create_dir_all(&broken).context("Failed to create the demo's broken profile")?;
    std::fs::write(broken.join(CONFIG_FILE_NAME), BROKEN_CONFIG)
        .context("Failed to write the demo's broken profile")?;
    debug!("seeded the demo profiles");
    Ok(())
}

async fn save(
    workspace: &Workspace,
    name: &str,
    config: MqttConfig,
    given: SensitiveValues,
) -> anyhow::Result<()> {
    let request = CreateRequest {
        request: 0,
        workspace: workspace.clone(),
        name: ProfileName::parse(name)?,
        config,
        given,
        stored_from: None,
    };
    create_profile(request)
        .await
        .with_context(|| format!("Failed to save the demo profile {name}"))?;
    Ok(())
}
