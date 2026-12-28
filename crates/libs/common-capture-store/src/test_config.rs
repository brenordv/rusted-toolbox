//! A config type for this crate's tests: marked `"t"`, schema version 3.

use crate::config_file::{StoredSecret, ToolConfigFile};
use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct TestConfig {
    pub tool: String,
    pub schema_version: u32,
    pub name: String,
    pub auth: TestAuth,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct TestAuth {
    pub stored: StoredSecret,
}

impl ToolConfigFile for TestConfig {
    const TOOL_MARKER: &'static str = "t";
    const SCHEMA_VERSION: u32 = 3;

    fn tool(&self) -> &str {
        &self.tool
    }

    fn schema_version(&self) -> u32 {
        self.schema_version
    }
}

/// A valid config named `name`.
pub(crate) fn test_config(name: &str) -> TestConfig {
    TestConfig {
        tool: TestConfig::TOOL_MARKER.to_owned(),
        schema_version: TestConfig::SCHEMA_VERSION,
        name: name.to_owned(),
        auth: TestAuth {
            stored: StoredSecret::LocalDb,
        },
    }
}

/// The JSON text of a valid config named `orders`.
pub(crate) const READY_CONFIG: &str =
    r#"{"tool":"t","schema_version":3,"name":"orders","auth":{"stored":"local-db"}}"#;
