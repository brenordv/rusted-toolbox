//! What a read of the archive sees.

use crate::archive::schema::META;
use anyhow::Context;
use redb::{ReadOnlyTable, ReadTransaction, ReadableTable};

/// Read access to the archive's meta table, from a read or from a write.
pub trait MetaRead {
    /// The value stored under `key`, or `None`.
    ///
    /// # Errors
    /// Fails when the meta table cannot be read.
    fn meta(&self, key: &str) -> anyhow::Result<Option<String>>;
}

/// One snapshot of the archive: its meta table, and the read transaction for
/// the tool's own tables.
pub struct ArchiveView<'a> {
    transaction: &'a ReadTransaction,
    meta: ReadOnlyTable<&'static str, &'static str>,
}

impl<'a> ArchiveView<'a> {
    pub(crate) fn open(transaction: &'a ReadTransaction) -> anyhow::Result<Self> {
        let meta = transaction
            .open_table(META)
            .context("Failed to open the archive's meta table")?;
        Ok(Self { transaction, meta })
    }

    /// The snapshot's read transaction.
    pub fn transaction(&self) -> &'a ReadTransaction {
        self.transaction
    }
}

impl MetaRead for ArchiveView<'_> {
    fn meta(&self, key: &str) -> anyhow::Result<Option<String>> {
        Ok(self
            .meta
            .get(key)
            .with_context(|| format!("Failed to read '{key}' from the archive's meta table"))?
            .map(|guard| guard.value().to_owned()))
    }
}
