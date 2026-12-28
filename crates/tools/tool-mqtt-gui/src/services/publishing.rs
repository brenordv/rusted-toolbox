//! The publish worker: resolve the broker, publish, report the progress, and end every run with
//! exactly one [`PublishInput::Finished`], also when the worker dies or does not stop after a
//! cancel.

use super::{ConnectRequest, target_input};
use crate::publish::{PublishInput, PublishRequest};
use crate::state::{AppState, Input};
use anyhow::anyhow;
use chrono::Utc;
use common_gui_capture::archive::PROGRESS_EVERY;
use common_gui_capture::runtime::apply_from_runtime;
use mqtt_core::connection::BrokerTarget;
use mqtt_core::publisher::{PublishEnd, PublishPlan, PublishProgress, PublishSummary, publish};
use rune::AppHandle;
use std::future::Future;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;
use tokio::runtime::Handle;
use tokio::time::{Instant, MissedTickBehavior};
use tracing::warn;

/// How long a publish may take to stop after a cancel. The publisher itself disconnects well
/// within it.
pub const PUBLISH_STOP_BOUND: Duration = Duration::from_secs(30);
/// The text of a run whose worker died.
pub const STOPPED_UNEXPECTEDLY: &str = "it stopped unexpectedly";
/// The text of a run that did not stop within [`PUBLISH_STOP_BOUND`] after a cancel.
pub const DID_NOT_STOP: &str =
    "it did not stop in time; the last messages may or may not have reached the broker";

/// The newest progress of a run, kept until it is reported.
#[derive(Clone, Debug, Default)]
pub struct LatestProgress(Arc<Mutex<Option<PublishProgress>>>);

impl LatestProgress {
    pub fn set(&self, progress: &PublishProgress) {
        *self.0.lock().unwrap_or_else(PoisonError::into_inner) = Some(progress.clone());
    }

    fn take(&self) -> Option<PublishProgress> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner).take()
    }
}

/// What the work of one run gets.
pub struct PublishWork {
    pub target: ConnectRequest,
    pub plan: PublishPlan,
    pub cancel: Arc<AtomicBool>,
    pub latest: LatestProgress,
}

/// [`spawn_run`], posting every answer to the app.
pub(crate) fn spawn_publish<F>(
    rt: &Handle,
    handle: AppHandle<AppState>,
    request: PublishRequest,
    work: impl FnOnce(PublishWork) -> F,
) where
    F: Future<Output = anyhow::Result<PublishSummary>> + Send + 'static,
{
    let post = move |input: PublishInput| apply_from_runtime(&handle, Input::Publish(input));
    spawn_run(rt, request, post, work);
}

/// Publishes to the broker the work names.
///
/// # Errors
/// Fails when a stored password is missing or cannot be read, and when the broker settings do not
/// resolve.
pub async fn publish_to_broker(work: PublishWork) -> anyhow::Result<PublishSummary> {
    let PublishWork {
        target,
        plan,
        cancel,
        latest,
    } = work;
    let target = BrokerTarget::resolve(target_input(&target).await?).await?;
    Ok(publish(&target, &plan, &cancel, |progress| latest.set(progress)).await)
}

/// Runs `work` for `request` in a task of its own and awaits it in another, so a run whose
/// worker panicked still ends. Posts the newest progress at most every [`PROGRESS_EVERY`].
pub fn spawn_run<F>(
    rt: &Handle,
    request: PublishRequest,
    post: impl Fn(PublishInput) + Clone + Send + 'static,
    work: impl FnOnce(PublishWork) -> F,
) where
    F: Future<Output = anyhow::Result<PublishSummary>> + Send + 'static,
{
    let PublishRequest {
        run,
        target,
        plan,
        cancel,
    } = request;
    let latest = LatestProgress::default();
    let running = work(PublishWork {
        target,
        plan,
        cancel: Arc::clone(&cancel),
        latest: latest.clone(),
    });
    let started = Instant::now();
    let report = post.clone();
    let worker = rt.spawn(async move {
        reported(running, &cancel, move || {
            if let Some(progress) = latest.take() {
                report(PublishInput::Progress {
                    run,
                    progress,
                    at: Utc::now(),
                });
            }
        })
        .await
    });
    rt.spawn(async move {
        let result = match worker.await {
            Ok(Some(result)) => result.inspect_err(|error| {
                let error = format!("{error:#}");
                warn!(run, error = ?error, "the publish could not start");
            }),
            Ok(None) => {
                warn!(run, "the publish did not stop in time after its cancel");
                Err(anyhow!(DID_NOT_STOP))
            }
            Err(error) => {
                // The error's own text repeats the panic message, which can quote a body.
                warn!(
                    run,
                    panicked = error.is_panic(),
                    "the publish worker stopped unexpectedly"
                );
                Err(anyhow!(STOPPED_UNEXPECTEDLY))
            }
        };
        let summary = result.unwrap_or_else(|error| no_summary(started.elapsed(), &error));
        post(PublishInput::Finished { run, summary });
    });
}

/// The summary of a run that ended with `error` and gave none of its own. Its counts are not
/// known; a failure's text names no counts.
fn no_summary(elapsed: Duration, error: &anyhow::Error) -> PublishSummary {
    PublishSummary {
        sent: 0,
        confirmed: 0,
        elapsed,
        end: PublishEnd::Failed(format!("{error:#}")),
    }
}

/// Awaits `running`, calling `report` every [`PROGRESS_EVERY`]. `None` when it still runs
/// [`PUBLISH_STOP_BOUND`] after `cancel` was seen set; it is dropped then.
async fn reported<T>(
    running: impl Future<Output = T>,
    cancel: &AtomicBool,
    report: impl Fn(),
) -> Option<T> {
    let mut running = std::pin::pin!(running);
    let mut tick = tokio::time::interval(PROGRESS_EVERY);
    tick.set_missed_tick_behavior(MissedTickBehavior::Delay);
    let mut stop_by = None;
    loop {
        tokio::select! {
            biased;
            output = &mut running => return Some(output),
            _ = tick.tick() => {
                report();
                if cancel.load(Ordering::Acquire) {
                    let now = Instant::now();
                    if now >= *stop_by.get_or_insert(now + PUBLISH_STOP_BOUND) {
                        return None;
                    }
                }
            }
        }
    }
}

#[cfg(test)]
mod tests;
