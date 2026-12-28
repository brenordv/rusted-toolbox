//! What a save logs when it removes no old secret: the path of the `config.json`, and neither the
//! name nor the value of a secret. The only test in its binary, so it can install a global
//! subscriber.

use common_capture_store::config_file::StoredSecret;
use common_capture_store::test_support::failing_secrets;
use eh_core::connection::DEFAULT_CONSUMER_GROUP;
use eh_persistence::config::{
    AuthMethodConfig, CredentialKindConfig, SensitiveValues, TargetConfig, ToolConfig, save_config,
};
use std::io::Write;
use std::sync::atomic::Ordering;
use std::sync::{Arc, Mutex};

const CLIENT_ID: &str = "sentinel-client-4e2b";
const CLIENT_SECRET: &str = "sentinel-secret-9c1d";

#[derive(Clone, Default)]
struct SharedBuffer(Arc<Mutex<Vec<u8>>>);

impl SharedBuffer {
    /// The lines written since the last call.
    fn take(&self) -> Vec<String> {
        let bytes = std::mem::take(&mut *self.0.lock().unwrap());
        String::from_utf8(bytes)
            .unwrap()
            .lines()
            .map(str::to_owned)
            .collect()
    }
}

impl Write for SharedBuffer {
    fn write(&mut self, bytes: &[u8]) -> std::io::Result<usize> {
        self.0.lock().unwrap().extend_from_slice(bytes);
        Ok(bytes.len())
    }

    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

fn config(auth: AuthMethodConfig) -> ToolConfig {
    ToolConfig::new(TargetConfig {
        namespace: None,
        event_hub: None,
        consumer_group: DEFAULT_CONSUMER_GROUP.to_owned(),
        auth,
    })
}

fn assert_one_warning(lines: &[String], text: &str) {
    let warnings: Vec<_> = lines.iter().filter(|line| line.contains("WARN")).collect();
    assert_eq!(warnings.len(), 1, "{lines:?}");
    assert!(warnings[0].contains(text), "{lines:?}");
    assert!(warnings[0].contains("config.json"), "{lines:?}");
    for held in [CLIENT_ID, CLIENT_SECRET] {
        assert!(!lines.iter().any(|line| line.contains(held)), "{lines:?}");
    }
}

#[test]
fn a_save_that_removes_no_old_secret_warns_with_the_path_of_the_config_only() {
    let buffer = SharedBuffer::default();
    let writer = buffer.clone();
    tracing::subscriber::set_global_default(
        tracing_subscriber::fmt()
            .with_max_level(tracing::Level::TRACE)
            .with_ansi(false)
            .with_writer(move || writer.clone())
            .finish(),
    )
    .unwrap();
    let dir = tempfile::tempdir().unwrap();
    let (secrets, failing) = failing_secrets(None).unwrap();
    let client = config(AuthMethodConfig::Credential {
        credential: CredentialKindConfig::ClientSecret {
            tenant_id: "tenant".to_owned(),
            client_id: CLIENT_ID.to_owned(),
        },
    });
    std::fs::write(
        dir.path().join("config.json"),
        r#"{"tool":"eh","schema_version":2}"#,
    )
    .unwrap();

    save_config(
        dir.path(),
        &client,
        &secrets,
        &SensitiveValues {
            connection_string: None,
            client_secret: Some(CLIENT_SECRET.to_owned().into()),
        },
    )
    .unwrap();
    assert_one_warning(&buffer.take(), "no stored secret was removed");

    secrets
        .put("connection_string", &"stored".to_owned().into())
        .unwrap();
    failing.store(true, Ordering::SeqCst);
    save_config(
        dir.path(),
        &config(AuthMethodConfig::ConnectionString {
            stored: StoredSecret::LocalDb,
        }),
        &secrets,
        &SensitiveValues::default(),
    )
    .unwrap();
    assert_one_warning(&buffer.take(), "can remain in the secrets file");
}
