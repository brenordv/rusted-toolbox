use super::*;
use crate::test_config::{READY_CONFIG, TestConfig, test_config};
use crate::test_support::failing_secrets;
use rstest::rstest;

const PASTED_SECRET: &str = "Endpoint=sb://x/;SharedAccessKey=pasted-secret";

fn config_path(dir: &tempfile::TempDir) -> PathBuf {
    dir.path().join(CONFIG_FILE_NAME)
}

async fn read(dir: &tempfile::TempDir) -> anyhow::Result<ConfigLoad<TestConfig>> {
    read_config::<TestConfig>(dir.path()).await
}

fn entries(dir: &tempfile::TempDir) -> Vec<std::ffi::OsString> {
    std::fs::read_dir(dir.path())
        .unwrap()
        .map(|entry| entry.unwrap().file_name())
        .collect()
}

#[tokio::test]
async fn a_saved_config_reads_back_equal() {
    let dir = tempfile::tempdir().unwrap();
    let config = test_config("orders");

    prepare_save(dir.path(), &config).unwrap().write().unwrap();
    let loaded = read(&dir).await.unwrap();

    assert_eq!(loaded, ConfigLoad::Loaded(Box::new(config)));
    let saved = std::fs::read_to_string(config_path(&dir)).unwrap();
    assert!(saved.ends_with("}\n"), "{saved}");
}

#[tokio::test]
async fn a_missing_config_is_missing() {
    let dir = tempfile::tempdir().unwrap();

    assert_eq!(read(&dir).await.unwrap(), ConfigLoad::Missing);
}

#[tokio::test]
async fn another_tools_config_is_foreign() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(config_path(&dir), r#"{"tool":"other","port":8080}"#).unwrap();

    assert_eq!(read(&dir).await.unwrap(), ConfigLoad::Foreign);
}

#[tokio::test]
async fn text_that_is_not_json_is_foreign() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(config_path(&dir), "{\n  // comment\n  \"tool\": \"t\"\n}").unwrap();

    assert_eq!(read(&dir).await.unwrap(), ConfigLoad::Foreign);
}

#[tokio::test]
async fn a_bom_prefixed_config_loads() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(config_path(&dir), format!("\u{FEFF}{READY_CONFIG}")).unwrap();

    let loaded = read(&dir).await.unwrap();

    assert_eq!(loaded, ConfigLoad::Loaded(Box::new(test_config("orders"))));
}

#[tokio::test]
async fn another_schema_version_fails_naming_both_versions() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(
        config_path(&dir),
        r#"{"tool":"t","schema_version":4,"name":"orders","auth":{"stored":"local-db"}}"#,
    )
    .unwrap();

    let error = read(&dir).await.unwrap_err().to_string();

    assert!(
        error.contains("schema version 4; this build reads version 3"),
        "{error}"
    );
}

#[tokio::test]
async fn a_config_of_a_newer_version_with_a_new_field_fails_naming_both_versions() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(
        config_path(&dir),
        r#"{"tool":"t","schema_version":4,"name":"orders","added_later":1,"auth":{}}"#,
    )
    .unwrap();

    let error = read(&dir).await.unwrap_err().to_string();

    assert!(
        error.contains("schema version 4; this build reads version 3"),
        "{error}"
    );
}

#[tokio::test]
async fn an_unknown_field_is_redacted() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(
        config_path(&dir),
        r#"{"tool":"t","schema_version":3,"name":"orders","SharedAccessKey=pasted":true,"auth":{"stored":"local-db"}}"#,
    )
    .unwrap();

    let error = format!("{:#}", read(&dir).await.unwrap_err());

    assert!(
        error.contains("is an t config, but it is not valid"),
        "{error}"
    );
    assert!(error.contains("unknown field `<redacted>`"), "{error}");
    assert!(error.contains("`name`"), "{error}");
    assert!(!error.contains("SharedAccessKey"), "{error}");
}

#[rstest]
#[case::a_string_where_an_object_is_expected(format!(
    r#"{{"tool":"t","schema_version":3,"name":"orders","auth":"{PASTED_SECRET}"}}"#
))]
#[case::a_string_where_a_number_is_expected(format!(
    r#"{{"tool":"t","schema_version":"{PASTED_SECRET}","name":"orders","auth":{{"stored":"local-db"}}}}"#
))]
#[case::a_list_where_a_string_is_expected(format!(
    r#"{{"tool":"t","schema_version":3,"name":["{PASTED_SECRET}"],"auth":{{"stored":"local-db"}}}}"#
))]
#[tokio::test]
async fn a_quoted_value_of_the_wrong_type_is_redacted(#[case] document: String) {
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(config_path(&dir), document).unwrap();

    let error = read(&dir).await.unwrap_err();

    for rendered in [
        format!("{error}"),
        format!("{error:#}"),
        format!("{error:?}"),
    ] {
        assert!(rendered.contains("invalid type"), "{rendered}");
        assert!(!rendered.contains("SharedAccessKey"), "{rendered}");
        assert!(!rendered.contains("pasted-secret"), "{rendered}");
    }
}

#[rstest]
#[case::an_escaped_quote(r#"invalid type: string "a\"pasted", expected u32"#)]
#[case::an_escaped_backslash_before_an_escaped_quote(
    r#"invalid type: string "a\\\"pasted", expected u32"#
)]
#[case::an_escaped_backslash_at_the_end(r#"invalid type: string "pasted\\", expected u32"#)]
fn redact_quoted_replaces_a_value_with_escapes_as_one(#[case] message: &str) {
    assert_eq!(
        redact_quoted(message),
        r#"invalid type: string "<redacted>", expected u32"#
    );
}

#[test]
fn redact_quoted_replaces_everything_after_an_open_quote() {
    assert_eq!(
        redact_quoted(r#"invalid value: "a\"pasted, expected u32"#),
        r#"invalid value: "<redacted>"#
    );
}

#[tokio::test]
async fn a_pasted_secret_with_an_escaped_quote_is_redacted_whole() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(
        config_path(&dir),
        r#"{"tool":"t","schema_version":3,"name":"orders","auth":"SharedAccessKey=\"pasted-secret"}"#,
    )
    .unwrap();

    let error = format!("{:#}", read(&dir).await.unwrap_err());

    assert!(error.contains("invalid type"), "{error}");
    assert!(!error.contains("pasted-secret"), "{error}");
}

#[rstest]
#[case::no_boundary(
    "unknown variant `Endpoint=sb://x/;SharedAccessKey=k at line 1",
    "unknown variant `<redacted>`"
)]
#[case::not_an_unknown_name("missing field `target` at line 1", "missing field `target` at line 1")]
fn redact_unknown_name_handles_messages_without_a_boundary(
    #[case] message: &str,
    #[case] expected: &str,
) {
    assert_eq!(redact_unknown_name(message), expected);
}

#[test]
fn prepare_save_refuses_a_config_without_the_marker() {
    let dir = tempfile::tempdir().unwrap();
    let mut config = test_config("orders");
    config.tool = "x".to_owned();

    let error = prepare_save(dir.path(), &config).unwrap_err().to_string();

    assert_eq!(
        error,
        "Refusing to save a config without \"tool\": \"t\" and schema version 3"
    );
    assert!(entries(&dir).is_empty());
}

#[test]
fn prepare_save_refuses_to_replace_another_tools_config() {
    let dir = tempfile::tempdir().unwrap();
    let existing = r#"{"tool":"other"}"#;
    std::fs::write(config_path(&dir), existing).unwrap();

    let error = prepare_save(dir.path(), &test_config("orders"))
        .unwrap_err()
        .to_string();

    assert!(
        error.contains("belongs to another tool (it has no \"tool\": \"t\")"),
        "{error}"
    );
    assert_eq!(
        std::fs::read_to_string(config_path(&dir)).unwrap(),
        existing
    );
}

#[test]
fn a_failed_write_leaves_the_old_config() {
    let dir = tempfile::tempdir().unwrap();
    let config = test_config("orders");
    let prepared = prepare_save(dir.path(), &config).unwrap();
    std::fs::create_dir(config_path(&dir)).unwrap();

    let error = prepared.write().unwrap_err().to_string();

    assert!(error.starts_with("Failed to save "), "{error}");
    assert!(config_path(&dir).is_dir());
    assert_eq!(entries(&dir), [CONFIG_FILE_NAME]);
}

#[test]
fn stored_secret_accepts_only_local_db() {
    let stored: StoredSecret = serde_json::from_str("\"local-db\"").unwrap();

    let error = serde_json::from_str::<StoredSecret>(&format!("\"{PASTED_SECRET}\""))
        .unwrap_err()
        .to_string();

    assert_eq!(stored, StoredSecret::LocalDb);
    assert!(
        error.starts_with(
            "auth.stored must be `local-db`; config.json never holds the secret itself"
        ),
        "{error}"
    );
    assert!(!error.contains("SharedAccessKey"), "{error}");
}

#[test]
fn disk_write_settings_place_the_inbound_folder_in_the_data_folder() {
    let settings = DiskWriteSettings {
        mode: DiskWriteMode::AtEnd,
        received_msg_path: "inbound".to_owned(),
        content_only: true,
    };

    let disk_write = settings.config(&DataPaths::new("data"));

    assert_eq!(disk_write.mode, DiskWriteMode::AtEnd);
    assert_eq!(disk_write.inbound_dir, Path::new("data").join("inbound"));
    assert!(disk_write.content_only);
}

/// A config named `n` uses the secret `secret-n` of the data folder `data`.
fn in_use(config: &TestConfig) -> SecretsInUse {
    SecretsInUse {
        data_folder: "data".to_owned(),
        names: BTreeSet::from([format!("secret-{}", config.name)]),
    }
}

fn save_with(dir: &tempfile::TempDir, name: &str, secrets: &SecretsStore, value: &str) {
    let config = test_config(name);
    prepare_save(dir.path(), &config)
        .unwrap()
        .write_with_secret(
            secrets,
            Some((&format!("secret-{name}"), &value.to_owned().into())),
            in_use,
        )
        .unwrap();
}

#[test]
fn a_save_removes_the_secret_only_the_replaced_config_used() {
    let dir = tempfile::tempdir().unwrap();
    let (secrets, _) = failing_secrets(None).unwrap();
    secrets
        .put("secret-of-another", &"theirs".to_owned().into())
        .unwrap();

    save_with(&dir, "first", &secrets, "one");
    save_with(&dir, "second", &secrets, "two");

    assert_eq!(
        secrets.names().unwrap(),
        ["secret-of-another", "secret-second"]
    );
}

#[test]
fn a_replaced_config_with_a_bom_still_names_its_secrets() {
    let dir = tempfile::tempdir().unwrap();
    let (secrets, _) = failing_secrets(None).unwrap();
    save_with(&dir, "first", &secrets, "one");
    let saved = std::fs::read_to_string(config_path(&dir)).unwrap();
    std::fs::write(config_path(&dir), format!("\u{FEFF}{saved}")).unwrap();

    save_with(&dir, "second", &secrets, "two");

    assert_eq!(secrets.names().unwrap(), ["secret-second"]);
}

#[test]
fn a_failed_write_over_a_config_keeps_the_secrets_of_both() {
    let dir = tempfile::tempdir().unwrap();
    let (secrets, _) = failing_secrets(None).unwrap();
    save_with(&dir, "first", &secrets, "one");
    let config = test_config("first");
    let prepared = prepare_save(dir.path(), &config).unwrap();
    std::fs::remove_file(config_path(&dir)).unwrap();
    std::fs::create_dir(config_path(&dir)).unwrap();

    let error = prepared
        .write_with_secret(
            &secrets,
            Some(("secret-first", &"changed".to_owned().into())),
            in_use,
        )
        .unwrap_err();

    assert!(error.to_string().starts_with("Failed to save "), "{error}");
    assert_eq!(
        secrets.get("secret-first").unwrap().unwrap().expose(),
        "one"
    );
}
