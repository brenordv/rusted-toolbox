//! What `eh profile list` shows beside a profile that loads.

use crate::progress::{describe_auth, target_label};
use eh_persistence::config::{AuthMethodConfig, ToolConfig};

/// A ready profile's target and auth method, in the config notice's words.
pub(crate) fn describe(config: &ToolConfig) -> String {
    let auth = match &config.target.auth {
        AuthMethodConfig::ConnectionString { .. } => "connection string (stored)".to_owned(),
        auth @ (AuthMethodConfig::Credential { .. }
        | AuthMethodConfig::KeyVaultConnectionString { .. }) => describe_auth(auth),
    };
    format!("{}, auth {auth}", target_label(&config.target))
}

#[cfg(test)]
mod tests;
