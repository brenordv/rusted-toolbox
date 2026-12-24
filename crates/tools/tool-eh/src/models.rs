//! Resolved run settings and the secrets taken from the environment.

use common_capture_cli::body::BodySource;
use common_capture_cli::dry_run::DryRunJob;
use common_capture_cli::export::ExportJob;
use common_capture_cli::outcome::{ConfigSource, env_secret};
use common_capture_store::paths::DataPaths;
use common_capture_store::workspace::{ConfigHome, Workspace};
use common_mock_data::template::Template;
use common_utils::string_utils::SecretString;
use eh_core::producer::{OutgoingEvent, SendPlan};
use eh_persistence::config::{SensitiveValues, ToolConfig};
use std::sync::Arc;

/// Environment variable holding the event hub connection string.
pub const CONNECTION_STRING_ENV: &str = "EH_CONNECTION_STRING";
/// Environment variable holding a service principal's client secret.
pub const CLIENT_SECRET_ENV: &str = "EH_CLIENT_SECRET";

/// Secrets supplied through the environment. A variable that is unset,
/// empty, or only whitespace counts as absent.
#[derive(Clone, Debug, Default)]
pub struct Environment {
    pub connection_string: Option<SecretString>,
    pub client_secret: Option<SecretString>,
}

impl Environment {
    /// Reads [`CONNECTION_STRING_ENV`] and [`CLIENT_SECRET_ENV`] from the
    /// process environment.
    ///
    /// # Errors
    /// Fails when either variable is set to a value that is not valid
    /// Unicode.
    pub fn from_process() -> anyhow::Result<Self> {
        Ok(Self {
            connection_string: env_secret(CONNECTION_STRING_ENV)?,
            client_secret: env_secret(CLIENT_SECRET_ENV)?,
        })
    }
}

/// The subcommand to run, with its settings resolved.
#[derive(Debug)]
pub enum EhCommand {
    Read(Box<ReadJob>),
    Export(Box<ExportJob>),
    Send(Box<SendJob>),
    /// `send --dry-run`: render the template, send nothing.
    DryRun(Box<DryRunJob>),
    /// `profile list`: the saved profiles in this workspace.
    ProfileList(Workspace),
}

impl EhCommand {
    /// Where the run's `config.json` lives; `None` for a run that reads none.
    pub fn home(&self) -> Option<&ConfigHome> {
        match self {
            Self::Read(job) => Some(&job.home),
            Self::Export(job) => Some(&job.home),
            Self::Send(job) => Some(&job.home),
            Self::DryRun(_) | Self::ProfileList(_) => None,
        }
    }
}

/// A send run: the merged configuration, the secrets given for it, and what
/// to send. `Debug` never shows the body or a secret.
#[derive(Clone, Debug)]
pub struct SendJob {
    /// The target merged as for `read`; every other setting is the recalled
    /// config's (only the data folder can change).
    pub config: ToolConfig,
    pub secrets: SensitiveValues,
    pub save_config: bool,
    /// Where `config.json` is read and saved.
    pub home: ConfigHome,
    /// The data folder, resolved from `home`.
    pub paths: DataPaths,
    pub config_source: ConfigSource,
    pub plan: SendPlan,
    /// The body as given (the template's source under `--template`) and the
    /// content type.
    pub event: OutgoingEvent,
    /// With `--template`, the body compiled; each event is a fresh render.
    pub template: Option<Arc<Template>>,
    pub body_source: BodySource,
}

/// A capture run: the merged configuration (flags over `config.json` over
/// defaults) and the secrets given for it.
#[derive(Clone, Debug)]
pub struct ReadJob {
    pub config: ToolConfig,
    /// Secrets given by flag or environment; only the ones the auth method
    /// uses are present.
    pub secrets: SensitiveValues,
    pub save_config: bool,
    pub verbose: bool,
    /// Where `config.json` is read and saved.
    pub home: ConfigHome,
    /// The data folder, resolved from `home`.
    pub paths: DataPaths,
    pub config_source: ConfigSource,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn debug_of_the_environment_redacts_both_secrets() {
        let environment = Environment {
            connection_string: Some("Endpoint=sb://x/;SharedAccessKey=abc".to_owned().into()),
            client_secret: Some("client-secret-value".to_owned().into()),
        };

        let rendered = format!("{environment:?}");

        assert!(!rendered.contains("SharedAccessKey"), "{rendered}");
        assert!(!rendered.contains("client-secret-value"), "{rendered}");
    }
}
