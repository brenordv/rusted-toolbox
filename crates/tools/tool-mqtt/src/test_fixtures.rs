//! What this crate's unit tests share: a run folder with a workspace beside it, and the
//! commands a command line resolves to there.

use crate::cli_utils::{resolve, try_parse_from};
use crate::models::{DryRun, Environment, MqttCommand, MqttExportRun, PublishJob, ReadJob};
use common_capture_store::secret_store::SecretsStore;
use common_capture_store::workspace::{ConfigHome, Profile, ProfileName, Workspace};
use mqtt_core::config::{MqttConfig, PasswordSource, SensitiveValues, save_config};
use mqtt_core::storage::archive::MQTT_TOOL;
use tempfile::TempDir;

/// A temp folder to run in and a temp workspace.
pub(crate) struct Fixture {
    pub folder: TempDir,
    pub workspace: TempDir,
}

impl Fixture {
    pub(crate) fn new() -> Self {
        Self {
            folder: tempfile::tempdir().unwrap(),
            workspace: tempfile::tempdir().unwrap(),
        }
    }

    pub(crate) fn workspace(&self) -> Workspace {
        Workspace::at(self.workspace.path().to_path_buf())
    }

    /// Resolves `tokens` (the program name first) with `environment`, as `initialize` does.
    pub(crate) async fn resolve_with(
        &self,
        tokens: &[&str],
        environment: &Environment,
    ) -> (Option<String>, anyhow::Result<MqttCommand>) {
        let args = try_parse_from(tokens).unwrap();
        resolve(
            args.command,
            args.common.verbose,
            environment,
            self.folder.path().to_path_buf(),
            || Ok(self.workspace()),
        )
        .await
    }

    /// The command `tokens` resolve to with no password in the environment.
    pub(crate) async fn command(&self, tokens: &[&str]) -> MqttCommand {
        self.resolve_with(tokens, &Environment::default())
            .await
            .1
            .unwrap()
    }

    /// The whole error chain `tokens` fail with, with no password in the environment.
    pub(crate) async fn error(&self, tokens: &[&str]) -> String {
        let error = self
            .resolve_with(tokens, &Environment::default())
            .await
            .1
            .unwrap_err();
        format!("{error:#}")
    }

    pub(crate) async fn read(&self, tokens: &[&str]) -> ReadJob {
        read_job(self.command(tokens).await)
    }

    pub(crate) async fn publish(&self, tokens: &[&str]) -> PublishJob {
        publish_job(self.command(tokens).await)
    }

    /// Saves `config` as the profile `name`, storing `password` when the config marks one.
    pub(crate) async fn save_profile(
        &self,
        name: &str,
        config: &MqttConfig,
        password: Option<&str>,
    ) -> Profile {
        let profile = self
            .workspace()
            .new_profile(&ProfileName::parse(name).unwrap())
            .await
            .unwrap();
        let paths =
            ConfigHome::Profile(profile.clone()).data_paths(&config.storage.base_data_folder);
        let secrets = SecretsStore::open(&paths, &MQTT_TOOL).unwrap();
        let given = SensitiveValues {
            password: password.map(|password| (password.to_owned().into(), PasswordSource::Flag)),
        };
        save_config(&profile, config, &secrets, &given).unwrap();
        profile
    }
}

pub(crate) fn environment_with(password: &str) -> Environment {
    Environment {
        password: Some(password.to_owned().into()),
    }
}

pub(crate) fn read_job(command: MqttCommand) -> ReadJob {
    match command {
        MqttCommand::Read(job) => *job,
        other => panic!("expected a read, got {other:?}"),
    }
}

pub(crate) fn publish_job(command: MqttCommand) -> PublishJob {
    match command {
        MqttCommand::Publish(job) => *job,
        other => panic!("expected a publish, got {other:?}"),
    }
}

pub(crate) fn dry_run(command: MqttCommand) -> DryRun {
    match command {
        MqttCommand::DryRun(run) => *run,
        other => panic!("expected a dry run, got {other:?}"),
    }
}

pub(crate) fn export_run(command: MqttCommand) -> MqttExportRun {
    match command {
        MqttCommand::Export(run) => *run,
        other => panic!("expected an export, got {other:?}"),
    }
}
