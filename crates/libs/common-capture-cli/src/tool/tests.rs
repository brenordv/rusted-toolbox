use crate::args::{BaseDataFolderArg, ProfileFlag, TimeFilterArgs, worded};
use crate::body::{compile_template, template_notices};
use crate::dry_run::{Printed, ending};
use crate::export::{self, ExportJob, ExportStore};
use crate::home::{Saving, load_home};
use crate::outcome::ConfigSource;
use crate::profiles::no_profiles;
use crate::render::{config_notice, config_source_name};
use crate::test_fixtures::{TestConfig, TestStorage, ZZ_WORDS};
use clap::{Args, Command};
use common_capture_store::config_file::{CONFIG_FILE_NAME, read_config};
use common_capture_store::export::{ExportOptions, ExportOutcome};
use common_capture_store::names::ToolNames;
use common_capture_store::search::SearchQuery;
use common_capture_store::workspace::{ConfigHome, Workspace};
use std::path::Path;
use std::sync::Arc;
use std::sync::atomic::AtomicBool;

const TEST_TOOL: ToolNames = ToolNames {
    cli: "t",
    gui: "t-gui",
    archive_file: "archive.redb",
    secrets_file: "keys.redb",
};

/// A store that no test opens.
#[derive(Clone)]
struct NoStore;

impl ExportStore for NoStore {
    fn export(
        &self,
        _query: &SearchQuery,
        _options: &ExportOptions,
        _progress: &mut dyn FnMut(&ExportOutcome),
        _cancel: &AtomicBool,
    ) -> anyhow::Result<ExportOutcome> {
        Ok(ExportOutcome::default())
    }

    async fn close(self) -> anyhow::Result<()> {
        Ok(())
    }
}

/// The error of a profile run in the workspace `root`, as text.
async fn profile_error(root: &Path, saving: Saving) -> String {
    load_home(
        Some("orders"),
        saving,
        true,
        root.join("here"),
        || Ok(Workspace::at(root.to_owned())),
        async |home: &ConfigHome| read_config::<TestConfig>(home.dir()).await,
        &ZZ_WORDS,
    )
    .await
    .unwrap_err()
    .to_string()
}

/// The help of every flag of the shared groups that `worded` sets.
fn worded_help() -> Vec<String> {
    let command = Command::new("t");
    let command = BaseDataFolderArg::augment_args(command);
    let command = ProfileFlag::augment_args(command);
    let command = worded(TimeFilterArgs::augment_args(command), &ZZ_WORDS);
    command
        .get_arguments()
        .filter_map(|arg| arg.get_help().map(ToString::to_string))
        .collect()
}

#[tokio::test]
async fn no_message_names_eh() {
    let root = tempfile::tempdir().unwrap();
    let missing_profile = root.path().join("none");
    let foreign = root.path().join("foreign");
    std::fs::create_dir_all(foreign.join("orders")).unwrap();
    std::fs::write(
        foreign.join("orders").join(CONFIG_FILE_NAME),
        r#"{"tool":"other"}"#,
    )
    .unwrap();
    let home = ConfigHome::CurrentFolder(root.path().to_owned());
    let job = ExportJob {
        paths: home.data_paths("no-archive-here"),
        home: home.clone(),
        export: Default::default(),
        filters: Default::default(),
        config_source: ConfigSource::Missing,
    };
    let no_archive = export::run(
        job,
        |_| Ok(NoStore),
        &TEST_TOOL,
        &ZZ_WORDS,
        &Arc::new(AtomicBool::new(false)),
    )
    .await
    .unwrap_err()
    .to_string();
    let template = compile_template(b"plain").unwrap();

    let mut messages = vec![
        profile_error(&missing_profile, Saving::No).await,
        profile_error(&missing_profile, Saving::NotOffered).await,
        profile_error(&foreign, Saving::Yes).await,
        no_archive,
        no_profiles(Path::new("workspace"), &ZZ_WORDS),
        config_source_name(ConfigSource::Foreign, &ZZ_WORDS),
        ending(&Printed::All, 2, &ZZ_WORDS).0,
        ending(&Printed::Interrupted(1), 2, &ZZ_WORDS).0,
        ending(&Printed::ReaderClosed(1), 2, &ZZ_WORDS).0,
    ];
    messages.extend(config_notice::<TestStorage>(
        ConfigSource::Foreign,
        None,
        None,
        &home,
        &ZZ_WORDS,
    ));
    messages.extend(template_notices(&template, &ZZ_WORDS));
    messages.extend(worded_help());

    let folder = root.path().display().to_string();
    for message in messages {
        let message = message.replace(&folder, "");
        assert!(message.contains("zz"), "{message}");
        let names_eh = message
            .split(|character: char| !character.is_alphanumeric())
            .any(|word| word.eq_ignore_ascii_case("eh"));
        assert!(!names_eh, "{message}");
    }
}
