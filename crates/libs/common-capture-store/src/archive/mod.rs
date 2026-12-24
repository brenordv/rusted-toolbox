//! The record archive: one redb database per data folder, holding captured
//! records, a time index, the export log, and whatever tables its tool adds.

pub(crate) mod schema;
mod view;
pub(crate) mod writer;

pub use view::{ArchiveView, MetaRead};
pub use writer::{Applied, ArchiveTxn};

use crate::database::open_database;
use crate::names::{KeyNames, ToolNames};
use crate::paths::DataPaths;
use anyhow::Context;
use common_capture::record::CaptureRecord;
use redb::{
    Database, ReadTransaction, ReadableDatabase, ReadableTable, TableHandle, WriteTransaction,
};
use schema::{BY_TIME, EXPORT_LOG, MESSAGES, META, SCHEMA_VERSION_KEY, decode_record};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use tracing::{info, warn};
use writer::{ClosureWrite, WriterHandle};

/// What a tool's archive is: whose it is, how its messages name a record's
/// key, its schema version, and its own tables.
#[derive(Debug)]
pub struct ArchiveSpec {
    pub tool: ToolNames,
    pub keys: KeyNames,
    /// Written to `meta.schema_version` when the archive is created, and
    /// required when it is opened.
    pub schema_version: &'static str,
    /// Creates the tool's own tables, in the transaction that creates the
    /// shared ones. It must not create `meta`, `messages`, `by_time`, or
    /// `export_log`: those four names are the archive's.
    pub create_tool_tables: fn(&WriteTransaction) -> anyhow::Result<()>,
}

/// A handle to an open archive. Clones share one database and one writer
/// thread; the archive file stays locked until the last handle is closed or
/// dropped.
///
/// The synchronous methods read the database directly and block; call them
/// from `spawn_blocking` when on an async runtime. Dropping the last handle
/// also blocks while the writer finishes; async callers use
/// [`close`](Self::close) instead.
pub struct Archive<R: CaptureRecord> {
    inner: Arc<Inner<R>>,
}

impl<R: CaptureRecord> Clone for Archive<R> {
    fn clone(&self) -> Self {
        Self {
            inner: Arc::clone(&self.inner),
        }
    }
}

/// The shared state. Field order is drop order: the writer stops (and
/// releases its database reference) before the database itself is dropped,
/// which flushes it and releases the file lock.
struct Inner<R> {
    writer: WriterHandle<R>,
    database: Arc<Database>,
    path: PathBuf,
    spec: &'static ArchiveSpec,
}

impl<R: CaptureRecord> Archive<R> {
    /// Opens the data folder's archive, creating the folder and the file when
    /// missing, and starts its writer thread.
    ///
    /// # Errors
    /// Fails when the folder or file cannot be created, when another process
    /// (or another handle in this one) has the archive open, when the file is
    /// a redb database that is not an archive, or when it has a schema version
    /// other than the spec's.
    pub fn open(paths: &DataPaths, spec: &'static ArchiveSpec) -> anyhow::Result<Self> {
        paths.ensure_base(&spec.tool)?;
        let path = paths.archive_db(&spec.tool);
        let database = open_database(&path, "archive", &spec.tool)?;

        Self::from_database(database, path, spec)
    }

    pub(crate) fn from_database(
        database: Database,
        path: PathBuf,
        spec: &'static ArchiveSpec,
    ) -> anyhow::Result<Self> {
        let created = prepare_schema(&database, &path, spec)?;
        let database = Arc::new(database);
        let writer = WriterHandle::spawn(Arc::clone(&database), path.clone(), spec)?;
        info!(path = %path.display(), created, "Opened the archive");

        Ok(Self::from_parts(writer, database, path, spec))
    }

    pub(crate) fn from_parts(
        writer: WriterHandle<R>,
        database: Arc<Database>,
        path: PathBuf,
        spec: &'static ArchiveSpec,
    ) -> Self {
        Self {
            inner: Arc::new(Inner {
                writer,
                database,
                path,
                spec,
            }),
        }
    }

    /// Returns the record stored under `key`, or `None`.
    ///
    /// # Errors
    /// Fails when the archive cannot be read or the stored value does not
    /// decode.
    pub fn get(&self, key: (&str, i64)) -> anyhow::Result<Option<R>> {
        let read = self.begin_read()?;
        let messages = read
            .open_table(MESSAGES)
            .context("Failed to open the archive's messages table")?;
        let stored = messages
            .get(key)
            .context("Failed to read a stored message")?;

        stored
            .map(|guard| decode_record(&self.inner.spec.keys, key.0, key.1, guard.value()))
            .transpose()
    }

    /// Runs `f` on one snapshot of the archive and returns its answer. This
    /// blocks.
    ///
    /// # Errors
    /// Fails when the archive cannot be read, or with the error `f` returns.
    pub fn read<T>(
        &self,
        f: impl FnOnce(&ArchiveView<'_>) -> anyhow::Result<T>,
    ) -> anyhow::Result<T> {
        read_snapshot(&self.inner.database, &self.inner.path, f)
    }

    /// Runs `f` on one snapshot of the archive, on a blocking thread that
    /// holds only the database, never a handle. A read whose caller stopped
    /// waiting therefore never counts as an open handle.
    ///
    /// # Errors
    /// Fails when the archive cannot be read, when the blocking thread stops
    /// before it answers, or with the error `f` returns.
    pub async fn read_detached<T: Send + 'static>(
        &self,
        f: impl FnOnce(&ArchiveView<'_>) -> anyhow::Result<T> + Send + 'static,
    ) -> anyhow::Result<T> {
        let database = Arc::clone(&self.inner.database);
        let path = self.inner.path.clone();

        tokio::task::spawn_blocking(move || read_snapshot(&database, &path, f))
            .await
            .context("Reading the archive stopped unexpectedly")?
    }

    /// Runs `f` in the writer thread's next batch and returns its answer. A
    /// batch is one transaction, committed once, so `f` sees what earlier
    /// writes of its batch wrote, and nothing is answered before the commit.
    ///
    /// The two failures `f` can report are not interchangeable:
    ///
    /// - `Err` is only for a storage failure that redb reported. It fails
    ///   every write of the batch, and every later write to the archive, by
    ///   every handle, fails with the same cause until the archive is
    ///   reopened.
    /// - `Ok(Applied::Refused(..))` is for anything `f` finds wrong in the
    ///   data: a meta value that does not parse, a key that already holds
    ///   another record, a counter that would go backwards. `f` must decide
    ///   it before its first write, because the batch still commits. Only
    ///   this caller gets the error.
    ///
    /// A panic in `f` stops the writer for every handle.
    ///
    /// # Errors
    /// Fails with the refusal, with the batch's storage failure, or with the
    /// writer thread's cause of death.
    pub async fn write<T: Send + 'static>(
        &self,
        f: impl FnOnce(&mut ArchiveTxn<'_, R>) -> anyhow::Result<Applied<T>> + Send + 'static,
    ) -> anyhow::Result<T> {
        let (request, reply) = ClosureWrite::new(f);
        self.inner.writer.submit(Box::new(request))?;
        reply.await.map_err(|_| self.inner.writer.stopped_error())?
    }

    /// Stops the writer, closes the database, and releases the file lock,
    /// returning any error from closing. Only the last handle can close. When
    /// a detached read whose caller stopped waiting still holds the database,
    /// this returns at once and the lock is released when that read finishes.
    ///
    /// # Errors
    /// Fails when other handles to the archive are still open (this handle is
    /// consumed either way), when the writer had died, or when redb reports an
    /// error while closing.
    pub async fn close(self) -> anyhow::Result<()> {
        let path = self.inner.path.clone();
        let inner = Arc::into_inner(self.inner).with_context(|| {
            format!(
                "Other handles to the archive '{}' are still open; close them first",
                path.display()
            )
        })?;

        tokio::task::spawn_blocking(move || inner.shut_down())
            .await
            .with_context(|| {
                format!(
                    "Closing the archive '{}' stopped unexpectedly",
                    path.display()
                )
            })?
    }

    /// Why the archive takes no more writes through this handle and its
    /// clones: the cause of the batch that failed, or of the writer thread's
    /// death. `None` while writes still work. Reads work either way.
    pub fn write_failure(&self) -> Option<String> {
        self.inner.writer.write_failure()
    }

    /// Whether no clone of this handle is alive, so [`close`](Self::close)
    /// on it would release the archive.
    pub fn is_last_handle(&self) -> bool {
        Arc::strong_count(&self.inner) == 1
    }

    /// The archive file.
    pub fn path(&self) -> &Path {
        &self.inner.path
    }

    /// The spec the archive was opened with.
    pub fn spec(&self) -> &'static ArchiveSpec {
        self.inner.spec
    }

    pub(crate) fn begin_read(&self) -> anyhow::Result<ReadTransaction> {
        begin_read(&self.inner.database, &self.inner.path)
    }

    pub(crate) fn database(&self) -> &Arc<Database> {
        &self.inner.database
    }
}

impl<R: CaptureRecord> Inner<R> {
    fn shut_down(self) -> anyhow::Result<()> {
        let Inner {
            writer,
            database,
            path,
            spec: _,
        } = self;
        writer.stop()?;
        match Arc::into_inner(database) {
            Some(database) => database
                .close()
                .with_context(|| format!("Failed to close the archive '{}'", path.display())),
            None => {
                // A detached read abandoned by its caller still holds the
                // database; it closes (and releases the lock) when that read
                // finishes, which is moments away.
                warn!(
                    path = %path.display(),
                    "The archive is still being read; it closes when that read finishes"
                );
                Ok(())
            }
        }
    }
}

fn begin_read(database: &Database, path: &Path) -> anyhow::Result<ReadTransaction> {
    database
        .begin_read()
        .with_context(|| format!("Failed to start a read of the archive '{}'", path.display()))
}

fn read_snapshot<T>(
    database: &Database,
    path: &Path,
    f: impl FnOnce(&ArchiveView<'_>) -> anyhow::Result<T>,
) -> anyhow::Result<T> {
    let read = begin_read(database, path)?;
    let view = ArchiveView::open(&read)?;

    f(&view)
}

/// Creates the archive's tables in a new database, or checks that an existing
/// one is an archive of the spec's tool and version. Returns `true` when it
/// created them.
fn prepare_schema(database: &Database, path: &Path, spec: &ArchiveSpec) -> anyhow::Result<bool> {
    let read = database
        .begin_read()
        .with_context(|| format!("Failed to read '{}'", path.display()))?;
    let tables: Vec<String> = read
        .list_tables()
        .with_context(|| format!("Failed to list the tables of '{}'", path.display()))?
        .map(|table| table.name().to_owned())
        .collect();
    let has_multimap_tables = read
        .list_multimap_tables()
        .with_context(|| format!("Failed to list the tables of '{}'", path.display()))?
        .next()
        .is_some();

    if tables.is_empty() && !has_multimap_tables {
        drop(read);
        create_schema(database, path, spec)?;
        return Ok(true);
    }
    let cli = spec.tool.cli;
    if !tables.iter().any(|name| name == META.name()) {
        anyhow::bail!(
            "'{}' is a redb file but not an {cli} archive",
            path.display()
        );
    }

    let meta = read
        .open_table(META)
        .with_context(|| format!("Failed to open the meta table of '{}'", path.display()))?;
    let version = meta
        .get(SCHEMA_VERSION_KEY)
        .with_context(|| format!("Failed to read the schema version of '{}'", path.display()))?
        .map(|guard| guard.value().to_owned());
    let expected = spec.schema_version;
    match version.as_deref() {
        Some(found) if found == expected => Ok(false),
        Some(other) => anyhow::bail!(
            "The archive '{}' has schema version {other}; this build reads version \
             {expected} (written by a newer {cli}?)",
            path.display()
        ),
        None => anyhow::bail!(
            "'{}' has no schema version, so it is not an {cli} archive",
            path.display()
        ),
    }
}

fn create_schema(database: &Database, path: &Path, spec: &ArchiveSpec) -> anyhow::Result<()> {
    let transaction = database
        .begin_write()
        .with_context(|| format!("Failed to initialize '{}'", path.display()))?;
    {
        let mut meta = transaction.open_table(META)?;
        meta.insert(SCHEMA_VERSION_KEY, spec.schema_version)?;
        transaction.open_table(MESSAGES)?;
        transaction.open_table(BY_TIME)?;
        transaction.open_table(EXPORT_LOG)?;
    }
    (spec.create_tool_tables)(&transaction)?;

    transaction
        .commit()
        .with_context(|| format!("Failed to initialize '{}'", path.display()))
}

#[cfg(test)]
mod tests;
