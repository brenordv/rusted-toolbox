//! The archive's writer thread. It owns every capture-side write: it takes
//! whatever requests are queued, applies them in one write transaction,
//! commits once at redb's default `Durability::Immediate`, and only then
//! answers each request. Async callers never touch redb or wait on an fsync on
//! a runtime thread.

use crate::archive::ArchiveSpec;
use crate::archive::schema::{
    BY_TIME, MESSAGES, META, NO_TIME, decode_record, encode_record, time_key,
};
use crate::archive::view::MetaRead;
use crate::names::KeyNames;
use anyhow::{Context, anyhow};
use chrono::{DateTime, Utc};
use common_capture::record::{CaptureRecord, StoreOutcome};
use redb::{Database, ReadableTable, Table, WriteTransaction};
use std::marker::PhantomData;
use std::panic::AssertUnwindSafe;
use std::path::{Path, PathBuf};
use std::sync::mpsc::{Receiver, Sender, channel};
use std::sync::{Arc, OnceLock};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};
use tokio::sync::oneshot;
use tracing::{debug, info, trace, warn};

/// Most requests applied in one transaction.
const MAX_BATCH: usize = 256;
/// A batch slower than this (waiting for the write lock plus writing and
/// committing) is reported.
const SLOW_BATCH: Duration = Duration::from_secs(2);
/// At most one slow-batch warning per this interval.
const SLOW_BATCH_WARNING_INTERVAL: Duration = Duration::from_secs(60);

type Reply<T> = oneshot::Sender<anyhow::Result<T>>;

/// The answer a write gives for itself.
pub enum Applied<T> {
    /// The write was applied.
    Done(T),
    /// The write was refused. A write that answers this must have written nothing: the
    /// batch still commits, and the caller gets this error.
    Refused(anyhow::Error),
}

/// One queued write. `apply` runs once, in the batch's transaction; `settle`
/// answers once.
pub(crate) trait PendingWrite<R>: Send {
    /// Applies the write. `Err` only for a storage failure, which fails the
    /// batch.
    fn apply(&mut self, txn: &mut ArchiveTxn<'_, R>) -> anyhow::Result<()>;

    /// Answers the request: with `failure` when the batch failed, otherwise
    /// with its own outcome.
    fn settle(self: Box<Self>, failure: Option<&str>);
}

/// A queued write as a closure. `outcome` starts as an error and is replaced
/// when the closure is applied, so a request is never answered with a success
/// it did not get.
pub(crate) struct ClosureWrite<R, T, F> {
    apply: Option<F>,
    outcome: anyhow::Result<T>,
    reply: Reply<T>,
    record: PhantomData<fn(&R)>,
}

impl<R, T, F> ClosureWrite<R, T, F>
where
    R: CaptureRecord,
    T: Send + 'static,
    F: FnOnce(&mut ArchiveTxn<'_, R>) -> anyhow::Result<Applied<T>> + Send + 'static,
{
    pub(crate) fn new(apply: F) -> (Self, oneshot::Receiver<anyhow::Result<T>>) {
        let (reply, receiver) = oneshot::channel();
        let request = Self {
            apply: Some(apply),
            outcome: Err(not_applied()),
            reply,
            record: PhantomData,
        };
        (request, receiver)
    }
}

impl<R, T, F> PendingWrite<R> for ClosureWrite<R, T, F>
where
    R: CaptureRecord,
    T: Send + 'static,
    F: FnOnce(&mut ArchiveTxn<'_, R>) -> anyhow::Result<Applied<T>> + Send + 'static,
{
    fn apply(&mut self, txn: &mut ArchiveTxn<'_, R>) -> anyhow::Result<()> {
        if let Some(apply) = self.apply.take() {
            self.outcome = match apply(txn)? {
                Applied::Done(value) => Ok(value),
                Applied::Refused(refused) => Err(refused),
            };
        }
        Ok(())
    }

    fn settle(self: Box<Self>, failure: Option<&str>) {
        answer(self.reply, settled(self.outcome, failure));
    }
}

fn not_applied() -> anyhow::Error {
    anyhow!("The archive writer did not apply this request")
}

fn settled<T>(outcome: anyhow::Result<T>, failure: Option<&str>) -> anyhow::Result<T> {
    match failure {
        Some(cause) => Err(anyhow!(cause.to_owned())),
        None => outcome,
    }
}

fn answer<T>(reply: Reply<T>, result: anyhow::Result<T>) {
    if reply.send(result).is_err() {
        // Best-effort: the caller dropped its future (it stopped waiting, as
        // when a run future is dropped); the write itself is already settled.
        debug!("An archive write finished after its caller stopped waiting");
    }
}

enum WriterMessage<R> {
    Request(Box<dyn PendingWrite<R>>),
    Shutdown,
}

/// The running writer thread. Dropping it asks the thread to finish the
/// requests already queued and waits for it to exit.
pub(crate) struct WriterHandle<R> {
    sender: Sender<WriterMessage<R>>,
    thread: Option<JoinHandle<()>>,
    /// Why the writer thread died, once it has.
    stopped: Arc<OnceLock<String>>,
    /// Why a batch failed, once one has. Only the writer thread sets it, before it answers the
    /// failed batch.
    failed: Arc<OnceLock<String>>,
    path: PathBuf,
}

/// Applies one batch of requests to the database.
type ApplyBatch<R> =
    fn(&Database, &mut [Box<dyn PendingWrite<R>>], KeyNames) -> anyhow::Result<BatchTiming>;

impl<R: CaptureRecord> WriterHandle<R> {
    /// Starts the writer thread for the archive at `path`.
    pub(crate) fn spawn(
        database: Arc<Database>,
        path: PathBuf,
        spec: &ArchiveSpec,
    ) -> anyhow::Result<Self> {
        Self::spawn_with(database, path, spec, apply_batch)
    }

    fn spawn_with(
        database: Arc<Database>,
        path: PathBuf,
        spec: &ArchiveSpec,
        apply: ApplyBatch<R>,
    ) -> anyhow::Result<Self> {
        let (sender, receiver) = channel();
        let stopped = Arc::new(OnceLock::new());
        let thread_stopped = Arc::clone(&stopped);
        let failed = Arc::new(OnceLock::new());
        let thread_failed = Arc::clone(&failed);
        let thread_path = path.clone();
        let keys = spec.keys;
        let dispatch = tracing::dispatcher::get_default(Clone::clone);
        let thread = std::thread::Builder::new()
            .name(format!("{}-archive-writer", spec.tool.cli))
            .spawn(move || {
                tracing::dispatcher::with_default(&dispatch, || {
                    // The database is never touched again after a panic: the
                    // thread records the cause and exits.
                    let result = std::panic::catch_unwind(AssertUnwindSafe(|| {
                        let causes = FailureCauses {
                            stopped: &thread_stopped,
                            failed: &thread_failed,
                        };
                        let batches = Batches { apply, keys };
                        run_writer(&database, &receiver, &thread_path, causes, batches);
                    }));
                    if let Err(panic) = result {
                        record_panic(&thread_stopped, &thread_path, panic.as_ref());
                    }
                });
            })
            .with_context(|| {
                format!(
                    "Failed to start the writer thread for the archive '{}'",
                    path.display()
                )
            })?;

        Ok(Self {
            sender,
            thread: Some(thread),
            stopped,
            failed,
            path,
        })
    }

    /// Why this writer applies no more requests: the cause of its failed batch, or of its
    /// death. `None` while it still writes.
    pub(crate) fn write_failure(&self) -> Option<String> {
        self.failed.get().or_else(|| self.stopped.get()).cloned()
    }

    /// Queues `request`. Fails when the writer has stopped.
    pub(crate) fn submit(&self, request: Box<dyn PendingWrite<R>>) -> anyhow::Result<()> {
        self.sender
            .send(WriterMessage::Request(request))
            .map_err(|_| self.stopped_error())
    }

    /// The error a caller gets when the writer is gone.
    pub(crate) fn stopped_error(&self) -> anyhow::Error {
        let cause = self
            .stopped
            .get()
            .map_or("it exited unexpectedly", String::as_str);
        anyhow!(
            "The archive writer for '{}' stopped: {cause}",
            self.path.display()
        )
    }

    /// Asks the writer to finish the queued requests, waits for it to exit,
    /// and reports a writer that died instead.
    pub(crate) fn stop(mut self) -> anyhow::Result<()> {
        self.shut_down();
        match self.stopped.get() {
            Some(_) => Err(self.stopped_error()),
            None => Ok(()),
        }
    }
}

impl<R> WriterHandle<R> {
    fn shut_down(&mut self) {
        let Some(thread) = self.thread.take() else {
            return;
        };
        if self.sender.send(WriterMessage::Shutdown).is_err() {
            // Best-effort: the writer already exited, so there is nothing to
            // tell it; joining below still collects it.
            debug!(path = %self.path.display(), "The archive writer had already exited");
        }
        if thread.join().is_err() {
            // Best-effort: the writer's own panic handler already recorded and
            // logged the cause; this only notes that the join saw it.
            warn!(path = %self.path.display(), "The archive writer thread ended abnormally");
        }
    }
}

impl<R> Drop for WriterHandle<R> {
    fn drop(&mut self) {
        self.shut_down();
    }
}

/// Logs a writer panic and keeps its cause for the errors callers get.
/// Returns the cause.
fn record_panic(
    stopped: &OnceLock<String>,
    path: &Path,
    panic: &(dyn std::any::Any + Send),
) -> String {
    let cause = panic_message(panic);
    warn!(
        path = %path.display(),
        cause = %cause,
        "The archive writer stopped unexpectedly"
    );
    stopped.get_or_init(|| cause.clone());
    cause
}

fn panic_message(panic: &(dyn std::any::Any + Send)) -> String {
    if let Some(text) = panic.downcast_ref::<&str>() {
        (*text).to_owned()
    } else if let Some(text) = panic.downcast_ref::<String>() {
        text.clone()
    } else {
        "a panic without a message".to_owned()
    }
}

/// Per-run writer statistics, logged once when the writer exits.
#[derive(Default)]
struct WriterCounters {
    items: u64,
    batches: u64,
    max_batch: usize,
    lock_wait: Duration,
    commit_total: Duration,
    commit_max: Duration,
    last_slow_warning: Option<Instant>,
}

impl WriterCounters {
    fn record(&mut self, path: &Path, items: usize, timing: BatchTiming) {
        self.items += items as u64;
        self.batches += 1;
        self.max_batch = self.max_batch.max(items);
        self.lock_wait += timing.lock_wait;
        self.commit_total += timing.write;
        self.commit_max = self.commit_max.max(timing.write);
        trace!(
            items,
            elapsed_ms = timing.write.as_millis(),
            "Committed an archive batch"
        );

        let elapsed = timing.lock_wait + timing.write;
        let warning_due = self
            .last_slow_warning
            .is_none_or(|last| last.elapsed() >= SLOW_BATCH_WARNING_INTERVAL);
        if elapsed >= SLOW_BATCH && warning_due {
            warn!(
                path = %path.display(),
                elapsed_ms = elapsed.as_millis(),
                lock_wait_ms = timing.lock_wait.as_millis(),
                "An archive write was slow; is the disk busy or the file being scanned?"
            );
            self.last_slow_warning = Some(Instant::now());
        }
    }

    fn log_summary(&self, path: &Path) {
        info!(
            path = %path.display(),
            items = self.items,
            batches = self.batches,
            max_batch = self.max_batch,
            lock_wait_ms = self.lock_wait.as_millis(),
            commit_total_ms = self.commit_total.as_millis(),
            commit_max_ms = self.commit_max.as_millis(),
            "The archive writer stopped"
        );
    }
}

#[derive(Clone, Copy)]
pub(crate) struct BatchTiming {
    lock_wait: Duration,
    write: Duration,
}

/// The cells the writer thread records its failures in.
#[derive(Clone, Copy)]
struct FailureCauses<'a> {
    stopped: &'a OnceLock<String>,
    failed: &'a OnceLock<String>,
}

/// How the writer thread applies a batch, and the key names its errors use.
struct Batches<R> {
    apply: ApplyBatch<R>,
    keys: KeyNames,
}

/// The writer loop: block for one request, take whatever else is queued,
/// apply them together, answer, repeat until shut down. A panic while
/// applying a batch answers that batch with its cause and ends the loop. A
/// batch that fails is answered with its cause, and so is every later one;
/// each cause is recorded before the batch is answered.
fn run_writer<R>(
    database: &Database,
    receiver: &Receiver<WriterMessage<R>>,
    path: &Path,
    causes: FailureCauses<'_>,
    batches: Batches<R>,
) {
    let mut counters = WriterCounters::default();
    let mut shutting_down = false;

    while !shutting_down {
        let Ok(first) = receiver.recv() else {
            break;
        };
        let mut batch = Vec::new();
        let mut next = Some(first);
        while let Some(message) = next {
            match message {
                WriterMessage::Request(request) => batch.push(request),
                WriterMessage::Shutdown => shutting_down = true,
            }
            next = if shutting_down || batch.len() >= MAX_BATCH {
                None
            } else {
                receiver.try_recv().ok()
            };
        }
        if batch.is_empty() {
            continue;
        }

        if let Some(cause) = causes.failed.get() {
            let message = format!(
                "Writing to the archive '{}' failed earlier: {cause}",
                path.display()
            );
            settle_all(batch, Some(&message));
            continue;
        }

        let items = batch.len();
        let applied = std::panic::catch_unwind(AssertUnwindSafe(|| {
            (batches.apply)(database, &mut batch, batches.keys)
        }));
        match applied {
            Ok(Ok(timing)) => {
                counters.record(path, items, timing);
                settle_all(batch, None);
            }
            Err(panic) => {
                let cause = record_panic(causes.stopped, path, panic.as_ref());
                let message = format!(
                    "The archive writer for '{}' stopped: {cause}",
                    path.display()
                );
                settle_all(batch, Some(&message));
                break;
            }
            Ok(Err(error)) => {
                let cause = format!("{error:#}");
                warn!(path = %path.display(), error = %cause, "Writing to the archive failed");
                let message = format!(
                    "Writing to the archive '{}' failed: {cause}",
                    path.display()
                );
                causes.failed.get_or_init(|| cause);
                settle_all(batch, Some(&message));
            }
        }
    }

    counters.log_summary(path);
}

pub(crate) fn settle_all<R>(batch: Vec<Box<dyn PendingWrite<R>>>, failure: Option<&str>) {
    for request in batch {
        request.settle(failure);
    }
}

/// Applies every request in one transaction and commits it. A request that
/// answers [`Applied::Refused`] gets its own error and writes nothing; a
/// storage failure fails the whole batch.
pub(crate) fn apply_batch<R: CaptureRecord>(
    database: &Database,
    batch: &mut [Box<dyn PendingWrite<R>>],
    keys: KeyNames,
) -> anyhow::Result<BatchTiming> {
    let started = Instant::now();
    let transaction = database
        .begin_write()
        .context("Failed to start an archive write transaction")?;
    let lock_wait = started.elapsed();

    {
        let mut txn = ArchiveTxn::open(&transaction, keys)?;
        for request in batch.iter_mut() {
            request.apply(&mut txn)?;
        }
    }
    transaction
        .commit()
        .context("Failed to commit an archive write transaction")?;

    Ok(BatchTiming {
        lock_wait,
        write: started.elapsed() - lock_wait,
    })
}

/// What one write sees of its batch: the shared tables, open for the whole
/// batch, and the batch's transaction for the tool's own tables. A read
/// through it returns what earlier writes of the same batch wrote, before
/// anything is committed.
///
/// Each method returns `Err` only for a storage failure, which fails the
/// batch.
pub struct ArchiveTxn<'txn, R> {
    meta: Table<'txn, &'static str, &'static str>,
    messages: Table<'txn, (&'static str, i64), &'static [u8]>,
    by_time: Table<'txn, (i64, &'static str, i64), ()>,
    transaction: &'txn WriteTransaction,
    keys: KeyNames,
    record: PhantomData<fn(&R)>,
}

impl<'txn, R: CaptureRecord> ArchiveTxn<'txn, R> {
    fn open(transaction: &'txn WriteTransaction, keys: KeyNames) -> anyhow::Result<Self> {
        Ok(Self {
            meta: transaction
                .open_table(META)
                .context("Failed to open the archive's meta table")?,
            messages: transaction
                .open_table(MESSAGES)
                .context("Failed to open the archive's messages table")?,
            by_time: transaction
                .open_table(BY_TIME)
                .context("Failed to open the archive's time index")?,
            transaction,
            keys,
            record: PhantomData,
        })
    }

    /// The record stored at `key`. A stored value that does not decode is a
    /// refusal: the inner `Err`, and nothing may overwrite it.
    ///
    /// # Errors
    /// Fails when the messages table cannot be read.
    pub fn existing(&self, key: (&str, i64)) -> anyhow::Result<anyhow::Result<Option<R>>> {
        let stored = self
            .messages
            .get(key)
            .context("Failed to read a stored message")?;
        Ok(stored
            .map(|guard| decode_record(&self.keys, key.0, key.1, guard.value()))
            .transpose())
    }

    /// Writes `record` and its time-index entry. `replacing` is the record it
    /// overwrites, when there is one: its time-index entry is removed first
    /// when its time differs.
    ///
    /// # Errors
    /// Fails when `record` cannot be encoded or a table cannot be written.
    pub fn put(&mut self, record: &R, replacing: Option<&R>) -> anyhow::Result<()> {
        let (source, number) = record.key_parts();
        let encoded = encode_record(record, &self.keys)?;
        if let Some(stored) = replacing {
            let stored_time_key = time_key(stored);
            if stored_time_key != time_key(record) {
                self.by_time
                    .remove((stored_time_key, source, number))
                    .context("Failed to remove a stale time-index entry")?;
            }
        }

        self.messages
            .insert((source, number), encoded.as_slice())
            .context("Failed to insert a message")?;
        self.by_time
            .insert((time_key(record), source, number), ())
            .context("Failed to insert a time-index entry")?;
        Ok(())
    }

    /// Stores `record` under its key. With `dedup` and a record already there,
    /// nothing is written and the outcome is not newly stored; otherwise the
    /// record is written, over the one there when there is one. A stored
    /// value that does not decode is a refusal.
    ///
    /// # Errors
    /// Fails when a table cannot be read or written.
    pub fn insert(&mut self, record: &R, dedup: bool) -> anyhow::Result<Applied<StoreOutcome>> {
        let existing = match self.existing(record.key_parts())? {
            Ok(existing) => existing,
            Err(refused) => return Ok(Applied::Refused(refused)),
        };
        if dedup && existing.is_some() {
            return Ok(Applied::Done(StoreOutcome {
                newly_stored: false,
            }));
        }
        self.put(record, existing.as_ref())?;

        Ok(Applied::Done(StoreOutcome { newly_stored: true }))
    }

    /// Writes `value` under `key` in the archive's meta table.
    ///
    /// # Errors
    /// Fails when the meta table cannot be written.
    pub fn set_meta(&mut self, key: &str, value: &str) -> anyhow::Result<()> {
        self.meta
            .insert(key, value)
            .with_context(|| format!("Failed to write '{key}' to the archive's meta table"))?;
        Ok(())
    }

    /// The earliest record time in the time index; records without a time
    /// sort first under their own key and are skipped.
    ///
    /// # Errors
    /// Fails when the time index cannot be read.
    pub fn earliest_time(&self) -> anyhow::Result<Option<DateTime<Utc>>> {
        let first = self
            .by_time
            .range((NO_TIME + 1, "", i64::MIN)..)
            .context("Failed to read the archive's time index")?
            .next()
            .transpose()
            .context("Failed to read the archive's time index")?;
        Ok(first.and_then(|(key, _)| DateTime::from_timestamp_millis(key.value().0)))
    }

    /// The batch's transaction, for the tool's own tables only. The batch
    /// holds `meta`, `messages`, and `by_time` open, and redb refuses to open
    /// a table twice in one transaction, so opening one of them here fails
    /// the batch.
    pub fn transaction(&self) -> &'txn WriteTransaction {
        self.transaction
    }
}

impl<R: CaptureRecord> MetaRead for ArchiveTxn<'_, R> {
    fn meta(&self, key: &str) -> anyhow::Result<Option<String>> {
        Ok(self
            .meta
            .get(key)
            .with_context(|| format!("Failed to read '{key}' from the archive's meta table"))?
            .map(|guard| guard.value().to_owned()))
    }
}

#[cfg(any(test, feature = "test-support"))]
pub(crate) mod test_writers {
    //! Writer replacements that make the writer-death path reachable.

    use super::*;

    /// Starts a writer that panics with "simulated writer bug" when it
    /// applies its first batch.
    pub(crate) fn spawn_panicking<R: CaptureRecord>(
        database: Arc<Database>,
        path: PathBuf,
        spec: &ArchiveSpec,
    ) -> anyhow::Result<WriterHandle<R>> {
        WriterHandle::spawn_with(database, path, spec, |_, _, _| {
            panic!("simulated writer bug")
        })
    }
}
