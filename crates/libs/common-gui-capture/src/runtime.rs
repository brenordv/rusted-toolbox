//! Helpers that carry background answers from the tokio runtime to the app's state on the UI
//! thread, the background work of a message list and of an archive search, and what a session's
//! start and the app's quit wait for.

use crate::archive::{BulkRequest, PageRequest, progress_due};
use crate::inspector::{ExportOneRequest, ExportPicks, InspectorInput};
use crate::list::ListRecord;
use crate::search::{REBUILD_DEBOUNCE, RebuildRequest, Rebuilt, scan_result};
use crate::store_slot::{ArchiveAccess, StoreSlot};
use anyhow::Context;
use chrono::{DateTime, Utc};
use common_capture_store::export::{ExportOptions, ExportOutcome};
use common_capture_store::paths::DataPaths;
use common_capture_store::search::{RecordPredicate, SearchPage};
use rune::{AppHandle, Tx};
use std::future::Future;
use std::ops::ControlFlow;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::{Duration, Instant};
use tokio::runtime::Handle;
use tokio::sync::oneshot;
use tokio::task::JoinError;
use tokio::time::MissedTickBehavior;
use tracing::{debug, error, info_span, trace, warn};

/// An app state background work can post inputs to.
pub trait ShellApp: 'static {
    type Input: Send + 'static;

    /// Applies `input`, moves its commit as it asks, and runs its effects and focus rules;
    /// returns whether anything the view reads changed.
    fn apply_input(&mut self, tx: &mut Tx, input: Self::Input) -> bool;

    /// The input the once-a-second tick posts at `now`.
    fn tick_input(now: DateTime<Utc>) -> Self::Input;
}

/// An app with a live message list.
pub trait ReadApp: ShellApp {
    /// The input that moves arrived rows onto the list.
    fn list_flush_input() -> Self::Input;
}

/// An app with an archive search section.
pub trait ArchiveApp<R: ListRecord>: ShellApp {
    /// The input that carries a page of search `generation`, or why it could not be read.
    fn page_loaded(
        generation: u64,
        elapsed_ms: u128,
        result: Result<SearchPage<R>, String>,
    ) -> Self::Input;

    /// The input that carries the counts of bulk export `export` so far.
    fn bulk_progress(export: u64, counts: ExportOutcome) -> Self::Input;

    /// The input that carries the end of bulk export `export`.
    fn bulk_done(
        export: u64,
        elapsed_ms: u128,
        result: Result<ExportOutcome, String>,
    ) -> Self::Input;
}

/// Applies `input` on the UI thread through [`ShellApp::apply_input`].
pub fn apply_from_runtime<A: ShellApp>(handle: &AppHandle<A>, input: A::Input) {
    handle.update_if(move |state, tx| state.apply_input(tx, input));
}

/// A blocking task's result, with a task that died reported as `what`.
///
/// # Errors
/// Fails with the task's own error, or with `what` when the task panicked.
pub fn blocking_result<T>(
    joined: Result<anyhow::Result<T>, JoinError>,
    what: &'static str,
) -> anyhow::Result<T> {
    joined.context(what)?
}

/// Awaits `close`, the task that closes the archive in `folder`, for at most `bound`; returns
/// whether it ran to its end. A close still running at the bound is logged once and no longer
/// awaited, and so is one that died.
pub async fn closed_within<T>(
    close: impl Future<Output = Result<T, JoinError>>,
    bound: Duration,
    folder: &DataPaths,
) -> bool {
    match tokio::time::timeout(bound, close).await {
        Ok(Ok(_)) => true,
        Ok(Err(error)) => {
            error!(
                folder = %folder.base().display(),
                error = %error,
                "closing the archive stopped unexpectedly; quitting anyway"
            );
            false
        }
        Err(_) => {
            warn!(
                folder = %folder.base().display(),
                "the archive did not close in time; quitting anyway"
            );
            false
        }
    }
}

/// Runs each second with the number of ticks so far, before the tick is posted; `Break` ends
/// the ticker with no further tick.
pub type TickHook<A> = Box<dyn FnMut(&AppHandle<A>, u64) -> ControlFlow<()> + Send>;

/// Runs `hook` and posts [`ShellApp::tick_input`] once a second, until `hook` breaks. A tick
/// that changes nothing does not redraw.
pub fn spawn_ticker<A: ShellApp>(rt: &Handle, handle: AppHandle<A>, mut hook: TickHook<A>) {
    rt.spawn(async move {
        let mut ticker = tokio::time::interval(Duration::from_secs(1));
        ticker.set_missed_tick_behavior(MissedTickBehavior::Delay);
        let mut ticks: u64 = 0;
        loop {
            ticker.tick().await;
            ticks += 1;
            if hook(&handle, ticks).is_break() {
                return;
            }
            apply_from_runtime(&handle, A::tick_input(Utc::now()));
        }
    });
}

/// How often arrived rows move onto the list.
const LIST_FLUSH_EVERY: Duration = Duration::from_millis(250);
/// The flush cadence starts this far after the tick's, so a flush rarely shares a frame with
/// the tick's digit roll.
const LIST_FLUSH_OFFSET: Duration = Duration::from_millis(125);

/// Posts [`ReadApp::list_flush_input`] four times a second; a flush with nothing arrived
/// redraws nothing.
pub fn spawn_list_flush<A: ReadApp>(rt: &Handle, handle: AppHandle<A>) {
    rt.spawn(async move {
        let first = tokio::time::Instant::now() + LIST_FLUSH_OFFSET;
        let mut cadence = tokio::time::interval_at(first, LIST_FLUSH_EVERY);
        cadence.set_missed_tick_behavior(MissedTickBehavior::Delay);
        loop {
            cadence.tick().await;
            apply_from_runtime(&handle, A::list_flush_input());
        }
    });
}

/// Runs `request` after the typing pause (follow-ups don't wait), on a blocking thread, and
/// posts the result as the input `answer` makes of it. A scan whose search moved on posts
/// nothing.
pub fn spawn_rebuild<A: ShellApp, R: ListRecord>(
    rt: &Handle,
    handle: AppHandle<A>,
    request: RebuildRequest<R>,
    answer: fn(Rebuilt) -> A::Input,
) {
    rt.spawn(async move {
        if !request.follow_up {
            tokio::time::sleep(REBUILD_DEBOUNCE).await;
        }
        if !request.is_current() {
            return;
        }
        let (generation, matcher, upto, follow_up) = (
            request.current,
            request.matcher.clone(),
            request.upto,
            request.follow_up,
        );
        let started = Instant::now();
        let scanned = request.rows.len();
        let joined = tokio::task::spawn_blocking(move || request.scan()).await;
        let Some(result) = scan_result(joined) else {
            return;
        };
        let rebuilt = Rebuilt {
            generation,
            matcher,
            result,
            upto,
            follow_up,
            scanned,
            elapsed_ms: started.elapsed().as_millis(),
        };
        apply_from_runtime(&handle, answer(rebuilt));
    });
}

/// Writes `request`'s message from the archive of its data folder and posts the result as the
/// input `answer` makes of the request's section and the inspector's input.
pub fn spawn_export_one<A, T, R, Sec>(
    rt: &Handle,
    handle: AppHandle<A>,
    slot: Arc<StoreSlot<T>>,
    request: ExportOneRequest<R, Sec>,
    answer: fn(Sec, InspectorInput<R::Key>) -> A::Input,
) where
    A: ShellApp,
    T: ArchiveAccess<R>,
    R: ListRecord,
    Sec: Copy + Send + 'static,
{
    rt.spawn(async move {
        let ExportOneRequest {
            section,
            owner,
            key,
            key_str,
            options,
            destination,
            paths,
        } = request;
        let picks = ExportPicks {
            format: options.format,
            metadata: options.include_metadata,
        };
        let result = export_one(&slot, &paths, key.clone(), options, destination)
            .await
            .map_err(|error| format!("{error:#}"));
        let done = InspectorInput::ExportDone {
            owner,
            key,
            key_str,
            picks,
            result,
            now: Utc::now(),
        };
        apply_from_runtime(&handle, answer(section, done));
    });
}

/// Writes the record under `key` in the archive of `paths` to `destination`.
///
/// # Errors
/// Fails when the slot refuses `paths`, and with what [`ArchiveAccess::export_one`] reports.
pub async fn export_one<T: ArchiveAccess<R>, R: ListRecord>(
    slot: &StoreSlot<T>,
    paths: &DataPaths,
    key: R::Key,
    options: ExportOptions,
    destination: PathBuf,
) -> anyhow::Result<()> {
    let store = slot.acquire(paths).await?;
    let joined =
        tokio::task::spawn_blocking(move || store.export_one(&key, &options, &destination)).await;
    export_result(joined)
}

/// A blocking export's outcome, with a task that died reported as a failure.
///
/// # Errors
/// Fails with the export's own error, or with a text of its own when the task panicked.
fn export_result(joined: Result<anyhow::Result<()>, JoinError>) -> anyhow::Result<()> {
    blocking_result(joined, "Exporting the message stopped unexpectedly")
}

/// Reads `request`'s page from the archive of its data folder and posts it.
pub fn spawn_search_archive<A, T, R>(
    rt: &Handle,
    handle: AppHandle<A>,
    slot: Arc<StoreSlot<T>>,
    request: PageRequest<R>,
) where
    A: ArchiveApp<R>,
    T: ArchiveAccess<R>,
    R: ListRecord,
{
    rt.spawn(async move {
        let started = Instant::now();
        let generation = request.generation;
        let result = search_page(&slot, request)
            .await
            .map_err(|error| format!("{error:#}"));
        apply_from_runtime(
            &handle,
            A::page_loaded(generation, started.elapsed().as_millis(), result),
        );
    });
}

/// Reads `request`'s page from the archive of its data folder.
///
/// # Errors
/// Fails when the slot refuses the request's folder, and with what [`ArchiveAccess::search`]
/// reports.
pub async fn search_page<T: ArchiveAccess<R>, R: ListRecord>(
    slot: &StoreSlot<T>,
    request: PageRequest<R>,
) -> anyhow::Result<SearchPage<R>> {
    let PageRequest {
        generation: _,
        query,
        also,
        paths,
    } = request;
    let store = slot.acquire(&paths).await?;
    let joined =
        tokio::task::spawn_blocking(move || store.search(&query, condition(also.as_ref()))).await;
    blocking_result(joined, "Searching the archive stopped unexpectedly")
}

/// `also` as the archive takes it; every record passes when there is none.
fn condition<R: 'static>(also: Option<&RecordPredicate<R>>) -> &dyn Fn(&R) -> bool {
    match also {
        Some(also) => &**also,
        None => &|_| true,
    }
}

/// Exports every match of `request`'s query, posting throttled progress and then the end.
pub fn spawn_bulk_export<A, T, R>(
    rt: &Handle,
    handle: AppHandle<A>,
    slot: Arc<StoreSlot<T>>,
    request: BulkRequest<R>,
) where
    A: ArchiveApp<R>,
    T: ArchiveAccess<R>,
    R: ListRecord,
{
    rt.spawn(async move {
        let started = Instant::now();
        let export = request.export;
        let progress = handle.clone();
        let post = move |counts| apply_from_runtime(&progress, A::bulk_progress(export, counts));
        let result = bulk_export(&slot, request, post)
            .await
            .map_err(|error| format!("{error:#}"));
        apply_from_runtime(
            &handle,
            A::bulk_done(export, started.elapsed().as_millis(), result),
        );
    });
}

/// Exports every match of `request`'s query from the archive of its data folder, handing
/// `post` the counts at most once per [`PROGRESS_EVERY`](crate::archive::PROGRESS_EVERY).
///
/// # Errors
/// Fails when the slot refuses the request's folder, and with what [`ArchiveAccess::export`]
/// reports.
pub async fn bulk_export<T: ArchiveAccess<R>, R: ListRecord>(
    slot: &StoreSlot<T>,
    request: BulkRequest<R>,
    post: impl Fn(ExportOutcome) + Send + 'static,
) -> anyhow::Result<ExportOutcome> {
    let BulkRequest {
        export,
        query,
        also,
        options,
        cancel,
        paths,
    } = request;
    let store = slot.acquire(&paths).await?;
    let joined = tokio::task::spawn_blocking(move || {
        let _span = info_span!("bulk_export", export).entered();
        let mut last = None;
        let mut report = |outcome: &ExportOutcome| {
            let now = Instant::now();
            if progress_due(last, now) {
                last = Some(now);
                trace!(export, exported = outcome.exported, "bulk export progress");
                post(outcome.clone());
            }
        };
        store.export(
            &query,
            condition(also.as_ref()),
            &options,
            &mut report,
            &cancel,
        )
    })
    .await;
    blocking_result(joined, "The export stopped unexpectedly")
}

/// Resolves once `start` fires. A start signal that never comes (its owner panicked) still lets
/// the session run, so the engine never waits forever while holding the archive.
pub async fn gate(start: oneshot::Receiver<()>) {
    if start.await.is_err() {
        debug!("a session started without its start signal");
    }
}

/// Queues `ready`, the input that says how preparing session `attempt` ended, and then lets the
/// session start, so the UI holds the session before its first delivery or its end can arrive
/// (Rune applies updates in call order).
pub fn report_ready<A: ShellApp>(
    handle: &AppHandle<A>,
    attempt: u64,
    ready: A::Input,
    start: oneshot::Sender<()>,
) {
    apply_from_runtime(handle, ready);
    if start.send(()).is_err() {
        debug!(attempt, "no session waited for its start signal");
    }
}

#[cfg(test)]
mod tests;
