//! Archives and secrets files whose writes fail on demand, for tests of what
//! follows a failed write: an archive or a secrets file over a backend that
//! can be switched to fail, and an archive whose writer thread dies on its
//! first batch. [`raw`] reaches the shared tables directly, and
//! [`secret_names`] lists a secrets file.

use crate::archive::writer::test_writers::spawn_panicking;
use crate::archive::{Archive, ArchiveSpec};
use crate::database::open_database;
use crate::paths::DataPaths;
use crate::secret_store::SecretsStore;
use anyhow::Context;
use common_capture::record::CaptureRecord;
use redb::backends::InMemoryBackend;
use redb::{BackendError, Builder, StorageBackend};
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

/// An in-memory backend whose writes can be switched to fail.
#[derive(Debug)]
struct FailingBackend {
    inner: InMemoryBackend,
    failing: Arc<AtomicBool>,
    /// The bytes whose commit sets `failing`.
    last_stored: Option<Vec<u8>>,
    /// Whether `last_stored` was written and waits for its commit.
    last_written: AtomicBool,
}

impl FailingBackend {
    /// The backend and the flag that makes its writes fail. The flag also sets
    /// itself after the commit that stores `last_stored`.
    fn new(last_stored: Option<&str>) -> (Self, Arc<AtomicBool>) {
        let failing = Arc::new(AtomicBool::new(false));
        let backend = Self {
            inner: InMemoryBackend::new(),
            failing: Arc::clone(&failing),
            last_stored: last_stored.map(|text| text.as_bytes().to_vec()),
            last_written: AtomicBool::new(false),
        };
        (backend, failing)
    }

    fn holds_last_stored(&self, data: &[u8]) -> bool {
        self.last_stored
            .as_ref()
            .is_some_and(|last| data.windows(last.len()).any(|window| window == last))
    }

    fn check(&self) -> Result<(), std::io::Error> {
        if self.failing.load(Ordering::SeqCst) {
            Err(std::io::Error::other("simulated disk failure"))
        } else {
            Ok(())
        }
    }
}

impl StorageBackend for FailingBackend {
    fn len(&self) -> Result<u64, BackendError> {
        self.inner.len()
    }

    fn read(&self, offset: u64, out: &mut [u8]) -> Result<(), BackendError> {
        self.inner.read(offset, out)
    }

    fn set_len(&self, len: u64) -> Result<(), BackendError> {
        self.check()?;
        self.inner.set_len(len)
    }

    fn sync_data(&self) -> Result<(), BackendError> {
        self.check()?;
        self.inner.sync_data()?;
        if self.last_written.load(Ordering::SeqCst) {
            self.failing.store(true, Ordering::SeqCst);
        }
        Ok(())
    }

    fn write(&self, offset: u64, data: &[u8]) -> Result<(), BackendError> {
        self.check()?;
        if self.holds_last_stored(data) {
            self.last_written.store(true, Ordering::SeqCst);
        }
        self.inner.write(offset, data)
    }
}

/// An in-memory archive named `memory-archive`, whose writes fail with
/// "simulated disk failure" once the returned flag is set.
///
/// # Errors
/// Fails when the in-memory database cannot be created.
pub fn failing_archive<R: CaptureRecord>(
    spec: &'static ArchiveSpec,
) -> anyhow::Result<(Archive<R>, Arc<AtomicBool>)> {
    let (backend, failing) = FailingBackend::new(None);
    let database = Builder::new()
        .create_with_backend(backend)
        .context("Failed to create the in-memory archive")?;
    let archive = Archive::from_database(database, PathBuf::from("memory-archive"), spec)?;
    Ok((archive, failing))
}

/// An in-memory secrets file named `memory-secrets`, whose writes fail with
/// "simulated disk failure" once the returned flag is set. With `last_stored`,
/// the flag sets itself after the write that stores that value.
///
/// # Errors
/// Fails when the in-memory database cannot be created.
pub fn failing_secrets(
    last_stored: Option<&str>,
) -> anyhow::Result<(SecretsStore, Arc<AtomicBool>)> {
    let (backend, failing) = FailingBackend::new(last_stored);
    let database = Builder::new()
        .create_with_backend(backend)
        .context("Failed to create the in-memory secrets file")?;
    let secrets = SecretsStore::from_database(database, PathBuf::from("memory-secrets"))?;
    Ok((secrets, failing))
}

/// Opens the archive file of `paths`, creating the data folder when missing,
/// with a writer thread that panics with "simulated writer bug" on its first
/// batch. The file holds the lock a real open would, and no archive tables
/// until a real open creates them.
///
/// # Errors
/// Fails when the data folder or the file cannot be opened, or the writer
/// thread cannot start.
pub fn archive_with_dead_writer<R: CaptureRecord>(
    paths: &DataPaths,
    spec: &'static ArchiveSpec,
) -> anyhow::Result<Archive<R>> {
    paths.ensure_base(&spec.tool)?;
    let path = paths.archive_db(&spec.tool);
    let database = Arc::new(open_database(&path, "archive", &spec.tool)?);
    let writer = spawn_panicking(Arc::clone(&database), path.clone(), spec)?;
    Ok(Archive::from_parts(writer, database, path, spec))
}

/// The names of every secret in `secrets`.
///
/// # Errors
/// Fails when the secrets file cannot be read.
pub fn secret_names(secrets: &SecretsStore) -> anyhow::Result<Vec<String>> {
    secrets.names()
}

pub mod raw {
    //! Direct access to the shared tables and to the archive's internals.

    use crate::archive::writer::{
        Applied, ArchiveTxn, ClosureWrite, PendingWrite, apply_batch, settle_all,
    };
    use crate::archive::{Archive, schema};
    use crate::export::{DiskWriter, ExportLayout};
    use crate::names::KeyNames;
    use anyhow::Context;
    use common_capture::record::CaptureRecord;
    use redb::{Database, ReadTransaction, TableDefinition};
    use std::sync::{Arc, Mutex};

    pub const META: TableDefinition<&str, &str> = schema::META;
    pub const MESSAGES: TableDefinition<(&str, i64), &[u8]> = schema::MESSAGES;
    pub const BY_TIME: TableDefinition<(i64, &str, i64), ()> = schema::BY_TIME;
    pub const EXPORT_LOG: TableDefinition<(&str, i64), i64> = schema::EXPORT_LOG;
    pub const SCHEMA_VERSION_KEY: &str = schema::SCHEMA_VERSION_KEY;
    pub const NO_TIME: i64 = schema::NO_TIME;

    /// The archive's database, shared with it.
    pub fn database<R: CaptureRecord>(archive: &Archive<R>) -> Arc<Database> {
        Arc::clone(archive.database())
    }

    /// A read transaction on the archive's database.
    ///
    /// # Errors
    /// Fails when the read cannot start.
    pub fn begin_read<R: CaptureRecord>(archive: &Archive<R>) -> anyhow::Result<ReadTransaction> {
        archive.begin_read()
    }

    /// Writes `bytes` at `key` in the messages table, and nothing to the
    /// time index.
    ///
    /// # Errors
    /// Fails when the table cannot be written.
    pub fn write_raw_record<R: CaptureRecord>(
        archive: &Archive<R>,
        key: (&str, i64),
        bytes: &[u8],
    ) -> anyhow::Result<()> {
        let transaction = archive.database().begin_write()?;
        transaction.open_table(MESSAGES)?.insert(key, bytes)?;
        transaction.commit()?;
        Ok(())
    }

    /// Removes the record at `key` from the messages table, and leaves its
    /// time-index entry.
    ///
    /// # Errors
    /// Fails when the table cannot be written.
    pub fn remove_record<R: CaptureRecord>(
        archive: &Archive<R>,
        key: (&str, i64),
    ) -> anyhow::Result<()> {
        let transaction = archive.database().begin_write()?;
        transaction.open_table(MESSAGES)?.remove(key)?;
        transaction.commit()?;
        Ok(())
    }

    /// The stored bytes of `record`.
    ///
    /// # Errors
    /// Fails when `record` cannot be serialized.
    pub fn encode_record<R: CaptureRecord>(record: &R, keys: &KeyNames) -> anyhow::Result<Vec<u8>> {
        schema::encode_record(record, keys)
    }

    /// The record that `bytes` stores at the key.
    ///
    /// # Errors
    /// Fails when `bytes` is not a stored record.
    pub fn decode_record<R: CaptureRecord>(
        keys: &KeyNames,
        source: &str,
        number: i64,
        bytes: &[u8],
    ) -> anyhow::Result<R> {
        schema::decode_record(keys, source, number, bytes)
    }

    /// The time-index key of `record`.
    pub fn time_key<R: CaptureRecord>(record: &R) -> i64 {
        schema::time_key(record)
    }

    /// The keys a disk writer holds for its next finish.
    pub fn pending_keys<R: CaptureRecord, L: ExportLayout<R> + Send + 'static>(
        disk: &DiskWriter<R, L>,
    ) -> Arc<Mutex<Vec<(String, i64)>>> {
        disk.pending_list()
    }

    /// One write of [`write_in_one_batch`].
    pub type BatchWrite<R, T> =
        Box<dyn FnOnce(&mut ArchiveTxn<'_, R>) -> anyhow::Result<Applied<T>> + Send>;

    /// Applies `writes` in order in one transaction, outside the writer
    /// thread, and returns each write's answer.
    ///
    /// # Errors
    /// Fails when the transaction fails; nothing is written then.
    pub fn write_in_one_batch<R: CaptureRecord, T: Send + 'static>(
        archive: &Archive<R>,
        writes: Vec<BatchWrite<R, T>>,
    ) -> anyhow::Result<Vec<anyhow::Result<T>>> {
        let mut batch: Vec<Box<dyn PendingWrite<R>>> = Vec::new();
        let mut replies = Vec::new();
        for write in writes {
            let (request, reply) = ClosureWrite::new(write);
            batch.push(Box::new(request));
            replies.push(reply);
        }

        apply_batch(archive.database(), &mut batch, archive.spec().keys)?;
        settle_all(batch, None);
        replies
            .into_iter()
            .map(|mut reply| reply.try_recv().context("A write was not answered"))
            .collect()
    }
}
