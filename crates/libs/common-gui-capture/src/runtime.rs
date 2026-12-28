//! Helpers that carry background answers from the tokio runtime to the app's state on the UI
//! thread, and what a session's start and the app's quit wait for.

use anyhow::Context;
use chrono::{DateTime, Utc};
use common_capture_store::paths::DataPaths;
use rune::{AppHandle, Tx};
use std::future::Future;
use std::ops::ControlFlow;
use std::time::Duration;
use tokio::runtime::Handle;
use tokio::sync::oneshot;
use tokio::task::JoinError;
use tokio::time::MissedTickBehavior;
use tracing::{debug, warn};

/// An app state background work can post inputs to.
pub trait ShellApp: 'static {
    type Input: Send + 'static;

    /// Applies `input`, moves its commit as it asks, and runs its effects and focus rules;
    /// returns whether anything the view reads changed.
    fn apply_input(&mut self, tx: &mut Tx, input: Self::Input) -> bool;

    /// The input the once-a-second tick posts at `now`.
    fn tick_input(now: DateTime<Utc>) -> Self::Input;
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

/// Awaits `close`, the closing of the archive in `folder`, for at most `bound`; returns whether
/// it finished. A close still running at the bound is logged once and no longer awaited.
pub async fn closed_within(close: impl Future, bound: Duration, folder: &DataPaths) -> bool {
    let finished = tokio::time::timeout(bound, close).await.is_ok();
    if !finished {
        warn!(
            folder = %folder.base().display(),
            "the archive did not close in time; quitting anyway"
        );
    }
    finished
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
