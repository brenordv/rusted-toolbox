//! The data folder's secrets file: a small redb database mapping a secret's
//! name to its value. It keeps a tool's secret values out of `config.json`
//! and out of git; it is not encrypted.

use crate::database::open_database;
use crate::names::ToolNames;
use crate::paths::DataPaths;
use anyhow::Context;
use common_utils::string_utils::SecretString;
use redb::{Database, ReadableDatabase, ReadableTable, TableDefinition};
use std::collections::BTreeSet;
use std::path::PathBuf;
use std::sync::{Mutex, PoisonError};

const SECRETS: TableDefinition<&str, &str> = TableDefinition::new("secrets");

/// An open secrets file. It is locked while open, so open it for one save or
/// one lookup and drop it.
pub struct SecretsStore {
    database: Database,
    path: PathBuf,
}

impl SecretsStore {
    /// Opens `tool`'s secrets file in the data folder, creating the folder and
    /// the file (owner-only on Unix) when missing.
    ///
    /// # Errors
    /// Fails when the folder or file cannot be created, or another process has
    /// the file open.
    pub fn open(paths: &DataPaths, tool: &ToolNames) -> anyhow::Result<Self> {
        paths.ensure_base(tool)?;
        let path = paths.secrets_db(tool);
        let database = open_database(&path, "secrets file", tool)?;
        Self::from_database(database, path)
    }

    /// The secrets file in `database`, with its table created when missing.
    /// `path` names the file in errors.
    ///
    /// # Errors
    /// Fails when the table cannot be created.
    pub(crate) fn from_database(database: Database, path: PathBuf) -> anyhow::Result<Self> {
        let transaction = database.begin_write().with_context(|| {
            format!("Failed to initialize the secrets file '{}'", path.display())
        })?;
        transaction.open_table(SECRETS).with_context(|| {
            format!("Failed to initialize the secrets file '{}'", path.display())
        })?;
        transaction.commit().with_context(|| {
            format!("Failed to initialize the secrets file '{}'", path.display())
        })?;

        Ok(Self { database, path })
    }

    /// The secret stored under `name`, or `None`.
    ///
    /// # Errors
    /// Fails when the secrets file cannot be read.
    pub fn get(&self, name: &str) -> anyhow::Result<Option<SecretString>> {
        let read = self
            .database
            .begin_read()
            .with_context(|| self.read_failed())?;
        let secrets = read
            .open_table(SECRETS)
            .with_context(|| self.read_failed())?;
        let stored = secrets.get(name).with_context(|| self.read_failed())?;

        Ok(stored.map(|guard| SecretString::from(guard.value().to_owned())))
    }

    /// Stores `value` under `name`, replacing any previous value.
    ///
    /// # Errors
    /// Fails when the secrets file cannot be written.
    pub fn put(&self, name: &str, value: &SecretString) -> anyhow::Result<()> {
        self.write(|secrets| {
            secrets.insert(name, value.expose())?;
            Ok(())
        })
    }

    /// Removes the secret stored under `name`, if any. The freed bytes are not
    /// scrubbed from the file.
    ///
    /// # Errors
    /// Fails when the secrets file cannot be written.
    pub fn remove(&self, name: &str) -> anyhow::Result<()> {
        self.write(|secrets| {
            secrets.remove(name)?;
            Ok(())
        })
    }

    /// Removes every stored secret whose name is not in `keep`. The freed
    /// bytes are not scrubbed from the file.
    ///
    /// # Errors
    /// Fails when the secrets file cannot be read or written.
    pub fn retain(&self, keep: &BTreeSet<String>) -> anyhow::Result<()> {
        for name in self.names()? {
            if !keep.contains(&name) {
                self.remove(&name)?;
            }
        }
        Ok(())
    }

    /// The names of every stored secret.
    ///
    /// # Errors
    /// Fails when the secrets file cannot be read.
    pub(crate) fn names(&self) -> anyhow::Result<Vec<String>> {
        let read = self
            .database
            .begin_read()
            .with_context(|| self.read_failed())?;
        let secrets = read
            .open_table(SECRETS)
            .with_context(|| self.read_failed())?;
        let mut names = Vec::new();
        for entry in secrets.iter().with_context(|| self.read_failed())? {
            let (name, _) = entry.with_context(|| self.read_failed())?;
            names.push(name.value().to_owned());
        }
        Ok(names)
    }

    fn write(
        &self,
        change: impl FnOnce(&mut redb::Table<'_, &'static str, &'static str>) -> anyhow::Result<()>,
    ) -> anyhow::Result<()> {
        let failed = || format!("Failed to write the secrets file '{}'", self.path.display());
        let transaction = self.database.begin_write().with_context(failed)?;
        {
            let mut secrets = transaction.open_table(SECRETS).with_context(failed)?;
            change(&mut secrets).with_context(failed)?;
        }
        transaction.commit().with_context(failed)
    }

    fn read_failed(&self) -> String {
        format!("Failed to read the secrets file '{}'", self.path.display())
    }
}

/// Every opening through [`open_secrets`] holds this gate, so two of them in one process never
/// collide on the file's lock. The guarded value is `()`, so a panic inside one opening does not
/// lock the next ones out.
static SECRETS_GATE: Mutex<()> = Mutex::new(());

/// Opens `tool`'s secrets file of `paths` and hands it to `use_store`, holding the gate until the
/// file is closed again. Blocking: call it from a blocking task, and never from inside
/// `use_store`.
///
/// # Errors
/// Fails when the secrets file cannot be opened, or with `use_store`'s error.
pub fn open_secrets<T>(
    paths: &DataPaths,
    tool: &ToolNames,
    use_store: impl FnOnce(&SecretsStore) -> anyhow::Result<T>,
) -> anyhow::Result<T> {
    let gate = SECRETS_GATE.lock().unwrap_or_else(PoisonError::into_inner);
    let store = SecretsStore::open(paths, tool)?;
    let result = use_store(&store);
    drop(store);
    drop(gate);
    result
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;

    const TOOL: ToolNames = ToolNames {
        cli: "tool",
        gui: "tool-gui",
        archive_file: "archive.redb",
        secrets_file: "tool-secrets.redb",
    };

    fn open(root: &tempfile::TempDir) -> SecretsStore {
        SecretsStore::open(&DataPaths::new(root.path().join("data")), &TOOL).unwrap()
    }

    #[test]
    fn a_stored_secret_reads_back_and_survives_a_reopen() {
        let root = tempfile::tempdir().unwrap();
        let secrets = open(&root);

        secrets
            .put("connection", &"a stored value".to_owned().into())
            .unwrap();
        drop(secrets);
        let reopened = open(&root);

        assert_eq!(
            reopened.get("connection").unwrap().unwrap().expose(),
            "a stored value"
        );
    }

    #[test]
    fn two_tools_in_one_data_folder_keep_separate_secrets() {
        const OTHER: ToolNames = ToolNames {
            secrets_file: "other-secrets.redb",
            ..TOOL
        };
        let root = tempfile::tempdir().unwrap();
        let paths = DataPaths::new(root.path().join("data"));
        let first = SecretsStore::open(&paths, &TOOL).unwrap();
        first.put("a", &"one".to_owned().into()).unwrap();

        let second = SecretsStore::open(&paths, &OTHER).unwrap();

        assert!(second.get("a").unwrap().is_none());
        assert_eq!(first.names().unwrap(), vec!["a".to_owned()]);
    }

    #[test]
    fn a_missing_secret_is_none() {
        let root = tempfile::tempdir().unwrap();

        assert!(open(&root).get("nothing").unwrap().is_none());
    }

    #[test]
    fn a_removed_secret_is_gone_and_others_stay() {
        let root = tempfile::tempdir().unwrap();
        let secrets = open(&root);
        secrets.put("a", &"one".to_owned().into()).unwrap();
        secrets.put("b", &"two".to_owned().into()).unwrap();

        secrets.remove("a").unwrap();

        assert_eq!(secrets.names().unwrap(), vec!["b".to_owned()]);
    }

    #[test]
    fn retain_keeps_only_the_named_secrets() {
        let root = tempfile::tempdir().unwrap();
        let secrets = open(&root);
        for name in ["a", "b", "c"] {
            secrets.put(name, &"value".to_owned().into()).unwrap();
        }

        secrets.retain(&BTreeSet::from(["a".to_owned()])).unwrap();

        assert_eq!(secrets.names().unwrap(), vec!["a".to_owned()]);
    }

    #[test]
    fn retain_never_reaches_another_tools_secrets_file() {
        const OTHER: ToolNames = ToolNames {
            secrets_file: "other-secrets.redb",
            ..TOOL
        };
        let root = tempfile::tempdir().unwrap();
        let paths = DataPaths::new(root.path().join("data"));
        let first = SecretsStore::open(&paths, &TOOL).unwrap();
        first.put("shared-name", &"one".to_owned().into()).unwrap();
        let second = SecretsStore::open(&paths, &OTHER).unwrap();
        second.put("shared-name", &"two".to_owned().into()).unwrap();

        first.retain(&BTreeSet::new()).unwrap();

        assert!(first.names().unwrap().is_empty());
        assert_eq!(second.get("shared-name").unwrap().unwrap().expose(), "two");
    }

    #[test]
    fn a_second_open_names_the_secrets_file() {
        let root = tempfile::tempdir().unwrap();
        let _first = open(&root);

        let error = SecretsStore::open(&DataPaths::new(root.path().join("data")), &TOOL)
            .err()
            .unwrap();

        assert!(
            error.to_string().contains("secrets file") && error.to_string().contains("in use"),
            "{error:#}"
        );
    }

    #[test]
    fn overlapping_gated_opens_both_succeed() {
        let root = tempfile::tempdir().unwrap();
        let paths = DataPaths::new(root.path().join("data"));
        let other = paths.clone();

        let results = std::thread::scope(|scope| {
            let first = scope.spawn(|| {
                open_secrets(&paths, &TOOL, |_| {
                    std::thread::sleep(Duration::from_millis(100));
                    Ok(())
                })
            });
            let second = scope.spawn(|| {
                std::thread::sleep(Duration::from_millis(20));
                open_secrets(&other, &TOOL, |_| Ok(()))
            });
            (first.join().unwrap(), second.join().unwrap())
        });

        assert!(results.0.is_ok() && results.1.is_ok(), "{results:?}");
    }

    #[test]
    fn a_panic_inside_a_gated_open_does_not_lock_the_next_one_out() {
        let root = tempfile::tempdir().unwrap();
        let paths = DataPaths::new(root.path().join("data"));
        let panicked = std::thread::scope(|scope| {
            scope
                .spawn(|| {
                    open_secrets(&paths, &TOOL, |_| -> anyhow::Result<()> {
                        panic!("inside")
                    })
                })
                .join()
                .is_err()
        });

        let next = open_secrets(&paths, &TOOL, |_| Ok(()));

        assert!(panicked);
        assert!(next.is_ok(), "{next:?}");
    }

    #[cfg(unix)]
    #[test]
    fn the_secrets_file_is_owner_only() {
        use std::os::unix::fs::PermissionsExt;

        let root = tempfile::tempdir().unwrap();
        drop(open(&root));

        let mode = std::fs::metadata(root.path().join("data").join("tool-secrets.redb"))
            .unwrap()
            .permissions()
            .mode();
        assert_eq!(mode & 0o777, 0o600);
    }
}
