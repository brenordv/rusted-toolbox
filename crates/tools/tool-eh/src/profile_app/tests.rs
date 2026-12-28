use super::*;
use crate::cli_utils::EH_WORDS;
use common_capture_cli::profiles::list_text;
use common_capture_store::config_file::CONFIG_FILE_NAME;
use common_capture_store::workspace::Workspace;
use std::path::Path;

const CREDENTIAL_CONFIG: &str = r#"{"tool":"eh","schema_version":1,"target":{"namespace":"billing.servicebus.windows.net","event_hub":"invoices","auth":{"method":"credential","credential":{"kind":"developer-tools"}}}}"#;
const STRING_CONFIG: &str = r#"{"tool":"eh","schema_version":1,"target":{"event_hub":"orders","auth":{"method":"connection-string","stored":"local-db"}}}"#;

fn profile_folder(root: &Path, name: &str, config: &str) {
    let dir = root.join(name);
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join(CONFIG_FILE_NAME), config).unwrap();
}

async fn listing(root: &Path) -> String {
    let entries = Workspace::at(root.to_owned())
        .list::<ToolConfig>()
        .await
        .unwrap();
    list_text(root, &entries, describe, &EH_WORDS)
}

#[tokio::test]
async fn each_profile_shows_its_target_and_auth_with_names_aligned() {
    let root = tempfile::tempdir().unwrap();
    profile_folder(root.path(), "billing-prod", CREDENTIAL_CONFIG);
    profile_folder(root.path(), "orders", STRING_CONFIG);

    let text = listing(root.path()).await;

    assert_eq!(
        text,
        format!(
            "Profiles in '{}':\n  \
             billing-prod  namespace billing.servicebus.windows.net, event hub invoices, auth \
             developer tools credential\n  \
             orders        namespace (from the connection string), event hub orders, auth \
             connection string (stored)\n",
            root.path().display()
        )
    );
}
