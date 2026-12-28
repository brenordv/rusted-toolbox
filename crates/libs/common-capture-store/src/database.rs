//! Opening a redb file of a data folder.

use crate::names::ToolNames;
use anyhow::{Context, anyhow};
use common_file_utils::permissions::open_owner_only;
use redb::backends::FileBackend;
use redb::{Builder, Database, DatabaseError};
use std::fs::OpenOptions;
use std::path::Path;

/// Opens (or creates) the redb file at `path` through an owner-only handle,
/// so a new file is 0o600 on Unix and an existing one is tightened before
/// redb reads it. `label` names the file in errors ("archive", "secrets
/// file"), and `tool` names the binaries that can hold its lock.
///
/// # Errors
/// Fails when the file cannot be opened, when another process (or another
/// handle in this one) has it open, or when it is not a redb database.
pub fn open_database(path: &Path, label: &str, tool: &ToolNames) -> anyhow::Result<Database> {
    let mut options = OpenOptions::new();
    options.create(true).read(true).write(true).truncate(false);
    let file = open_owner_only(&mut options, path)
        .with_context(|| format!("Failed to open the {label} '{}'", path.display()))?;
    let backend = FileBackend::new(file);

    Builder::new()
        .create_with_backend(backend)
        .map_err(|error| open_error(path, label, tool, error))
}

fn open_error(path: &Path, label: &str, tool: &ToolNames, error: DatabaseError) -> anyhow::Error {
    match error {
        DatabaseError::DatabaseAlreadyOpen => anyhow!(
            "The {label} '{}' is in use by another {cli} or {gui} (an {gui} may still be \
             finishing a session after its window closed). Close it and try again.",
            path.display(),
            cli = tool.cli,
            gui = tool.gui
        ),
        other => anyhow::Error::new(other)
            .context(format!("Failed to open the {label} '{}'", path.display())),
    }
}
