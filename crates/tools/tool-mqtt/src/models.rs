//! Resolved run settings, the password taken from the environment, and how a run ends.

use common_capture::pacing::Pacing;
use common_capture_cli::body::BodySource;
use common_capture_cli::dry_run::DryRunJob;
use common_capture_cli::export::{ExportJob, ExportStore};
use common_capture_cli::outcome::{ConfigSource, RunOutcome, env_secret};
use common_capture_store::archive::Archive;
use common_capture_store::export::{ExportOptions, ExportOutcome};
use common_capture_store::paths::DataPaths;
use common_capture_store::search::{RecordPredicate, SearchQuery};
use common_capture_store::workspace::{ConfigHome, Workspace};
use common_utils::string_utils::SecretString;
use mqtt_core::config::{MqttConfig, SensitiveValues};
use mqtt_core::connection::{Qos, Topic, TopicFilter};
use mqtt_core::models::MqttMessage;
use mqtt_core::publisher::PublishPlan;
use mqtt_core::storage::layout::MqttLayout;
use std::fmt;
use std::sync::atomic::AtomicBool;

/// Environment variable holding the broker password.
pub(crate) const PASSWORD_ENV: &str = "MQTT_PASSWORD";

/// The password supplied through the environment. A variable that is unset, empty, or only
/// whitespace counts as absent.
#[derive(Clone, Debug, Default)]
pub(crate) struct Environment {
    pub password: Option<SecretString>,
}

impl Environment {
    /// Reads [`PASSWORD_ENV`] from the process environment.
    ///
    /// # Errors
    /// Fails when the variable is set to a value that is not valid Unicode.
    pub(crate) fn from_process() -> anyhow::Result<Self> {
        Ok(Self {
            password: env_secret(PASSWORD_ENV)?,
        })
    }
}

/// How a run ended.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Exit {
    /// Exit code 0.
    Success,
    /// Exit code 130.
    Interrupted,
    /// Exit code 1, for a failure the run has already shown to the user.
    Failed,
}

impl From<RunOutcome> for Exit {
    fn from(outcome: RunOutcome) -> Self {
        match outcome {
            RunOutcome::Completed => Self::Success,
            RunOutcome::Interrupted => Self::Interrupted,
        }
    }
}

/// The subcommand to run, with its settings resolved.
#[derive(Debug)]
pub(crate) enum MqttCommand {
    Read(Box<ReadJob>),
    Export(Box<MqttExportRun>),
    Publish(Box<PublishJob>),
    /// `publish --dry-run`: render the template, publish nothing.
    DryRun(Box<DryRun>),
    /// `profile list`: the saved profiles in this workspace.
    ProfileList(Workspace),
}

impl MqttCommand {
    /// The profile home of the run; `None` for a run without a profile.
    pub(crate) fn profile_home(&self) -> Option<&ConfigHome> {
        let home = match self {
            Self::Read(job) => &job.home,
            Self::Export(run) => &run.job.home,
            Self::Publish(job) => &job.home,
            Self::DryRun(_) | Self::ProfileList(_) => return None,
        };
        home.profile_name().map(|_| home)
    }
}

/// A read run: the merged configuration (flags over the profile over the defaults) and the
/// password given for it. `Debug` shows where the password came from, never its text.
#[derive(Clone, Debug)]
pub(crate) struct ReadJob {
    pub config: MqttConfig,
    /// Typed for this run and never saved; `None` gives each connection a generated id.
    pub client_id: Option<String>,
    pub given: SensitiveValues,
    pub save_config: bool,
    pub payload_only: bool,
    pub verbose: bool,
    /// The profile folder, or the current folder for a run without a profile.
    pub home: ConfigHome,
    /// The data folder, resolved from `home`.
    pub paths: DataPaths,
    pub config_source: ConfigSource,
}

/// A publish run. `Debug` shows the message by its length and the password by its source,
/// never the text of either.
pub(crate) struct PublishJob {
    /// The broker from the merge; every other setting is the profile's.
    pub config: MqttConfig,
    /// Typed for this run and never saved; `None` gives the connection a generated id.
    pub client_id: Option<String>,
    pub given: SensitiveValues,
    pub save_config: bool,
    /// The profile folder, or the current folder for a run without a profile.
    pub home: ConfigHome,
    /// The data folder, resolved from `home`.
    pub paths: DataPaths,
    pub config_source: ConfigSource,
    pub plan: PublishPlan,
    pub topic: Topic,
    pub qos: Qos,
    pub retain: bool,
    pub count: u64,
    pub pacing: Pacing,
    /// The size of the message as given (the source of the template under `--template`).
    pub message_len: usize,
    pub body_source: BodySource,
    /// The header's "Template" value.
    pub template_line: String,
    /// The notices a template run starts with, already escaped.
    pub template_notices: Vec<String>,
}

impl fmt::Debug for PublishJob {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("PublishJob")
            .field("config", &self.config)
            .field("client_id", &self.client_id.is_some())
            .field("given", &self.given)
            .field("save_config", &self.save_config)
            .field("home", &self.home)
            .field("paths", &self.paths)
            .field("config_source", &self.config_source)
            .field("plan", &self.plan)
            .field("message_len", &self.message_len)
            .field("body_source", &self.body_source)
            .field("template_line", &self.template_line)
            .finish_non_exhaustive()
    }
}

/// A dry run of a publish: the shared job and the topic the run names.
#[derive(Debug)]
pub(crate) struct DryRun {
    pub job: DryRunJob,
    pub topic: Topic,
}

/// An export run: the shared job and the topic filter, if any.
#[derive(Debug)]
pub(crate) struct MqttExportRun {
    pub job: ExportJob,
    pub topic: Option<TopicFilter>,
}

/// mqtt's archive as the export command reads it: the open archive and the topic condition.
#[derive(Clone)]
pub(crate) struct MqttExport {
    pub archive: Archive<MqttMessage>,
    pub also: Option<RecordPredicate<MqttMessage>>,
}

impl ExportStore for MqttExport {
    fn export(
        &self,
        query: &SearchQuery,
        options: &ExportOptions,
        progress: &mut dyn FnMut(&ExportOutcome),
        cancel: &AtomicBool,
    ) -> anyhow::Result<ExportOutcome> {
        let every_topic = |_: &MqttMessage| true;
        let also: &dyn Fn(&MqttMessage) -> bool = match &self.also {
            Some(predicate) => &**predicate,
            None => &every_topic,
        };
        self.archive
            .export(query, also, options, &MqttLayout, progress, cancel)
    }

    async fn close(self) -> anyhow::Result<()> {
        let Self { archive, also } = self;
        drop(also);
        archive.close().await
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn debug_of_the_environment_redacts_the_password() {
        let environment = Environment {
            password: Some("password-sentinel".to_owned().into()),
        };

        let rendered = format!("{environment:?}");

        assert!(!rendered.contains("password-sentinel"), "{rendered}");
    }

    #[test]
    fn a_run_outcome_maps_to_its_exit() {
        assert_eq!(Exit::from(RunOutcome::Completed), Exit::Success);
        assert_eq!(Exit::from(RunOutcome::Interrupted), Exit::Interrupted);
    }
}
