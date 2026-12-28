//! `mqtt publish`: publishes one message, or a template, a given number of times.

use crate::models::PublishJob;
use crate::target_setup::{TargetSetup, prepare_target};
use anyhow::anyhow;
use common_capture_cli::outcome::RunOutcome;
use common_capture_cli::render::{ExportProgressLine, Renderer, display, format_elapsed};
use common_capture_cli::waits::{rate, wait_noting_stop};
use mqtt_core::connection::{BrokerTarget, Qos};
use mqtt_core::publisher::{PublishEnd, PublishProgress, PublishSummary, publish};
use std::io::{self, IsTerminal, Write};
use std::sync::atomic::AtomicBool;
use std::time::Instant;

const STOPPING: &str = "Stopping: closing the connection...";
const STALLED: &str = "No confirmation from the broker for 30 s; still waiting";

/// Publishes the job's message: resolves the broker (saving the profile first when asked),
/// names the destination, publishes with a progress line, and prints the summary. The
/// publisher connects and disconnects by itself, and Ctrl-C ends it in any state.
///
/// # Errors
/// Fails when the broker cannot be resolved or the profile saved, and when the run failed: a
/// refused or lost connection, or no confirmation within the publisher's wait limit.
pub(crate) async fn run(job: PublishJob, shutdown: &AtomicBool) -> anyhow::Result<RunOutcome> {
    let mut renderer = Renderer::terminal(false);
    let target = prepare_target(
        &TargetSetup {
            config: &job.config,
            given: &job.given,
            client_id: job.client_id.as_deref(),
            paths: &job.paths,
            save_config: job.save_config,
            home: &job.home,
        },
        &mut renderer,
    )
    .await?;

    for notice in &job.template_notices {
        renderer.notice(notice);
    }
    renderer.notice(&destination_notice(&job, &target));

    let stderr = io::stderr();
    let stderr_terminal = stderr.is_terminal();
    let mut progress = ProgressView::new(
        ExportProgressLine::stdout(),
        stderr,
        stderr_terminal,
        job.count,
    );
    let summary = {
        let run = publish(&target, &job.plan, shutdown, |report| {
            progress.report(report, Instant::now());
        });
        wait_noting_stop(run, shutdown, &mut renderer, STOPPING).await
    };
    progress.finish();
    renderer.block(&summary_block(&summary, job.count, job.qos));

    publish_outcome(summary.end)
}

/// The stderr line naming where the messages go.
pub(crate) fn destination_notice(job: &PublishJob, target: &BrokerTarget) -> String {
    let retain = if job.retain { "on" } else { "off" };
    format!(
        "Publishing to {} on {} (QoS {}, retain {retain})",
        display(job.topic.as_str()),
        display(target.address()),
        job.qos.level()
    )
}

/// What a publish run shows while it runs: the progress line, and one notice each time the
/// broker stops confirming.
pub(crate) struct ProgressView<W: Write, N: Write> {
    line: ExportProgressLine<W>,
    /// Writes notices only; its stdout half is never used.
    notices: Renderer<io::Sink, N>,
    requested: u64,
    stalled: bool,
}

impl<W: Write, N: Write> ProgressView<W, N> {
    /// A view that draws on `line` and prints its notices to `notices`, in color when
    /// `notices_terminal` says that it is a terminal.
    pub(crate) fn new(
        line: ExportProgressLine<W>,
        notices: N,
        notices_terminal: bool,
        requested: u64,
    ) -> Self {
        Self {
            line,
            notices: Renderer::new(io::sink(), notices, false, 0)
                .with_err_terminal(notices_terminal),
            requested,
            stalled: false,
        }
    }

    /// Redraws the progress line at `now`, and prints the stall notice when `report` is the
    /// first one of a stall.
    pub(crate) fn report(&mut self, report: &PublishProgress, now: Instant) {
        if report.stalled && !self.stalled {
            self.notices.notice(STALLED);
        }
        self.stalled = report.stalled;
        let requested = self.requested;
        self.line
            .draw_with(now, |_| progress_line(report, requested));
    }

    /// Ends the progress line; the summary with the final counts follows it.
    pub(crate) fn finish(&mut self) {
        self.line.finish(true);
    }

    #[cfg(test)]
    pub(crate) fn into_notices(self) -> N {
        self.notices.into_parts().1
    }
}

/// The live progress line. "Published" counts the messages written to the connection.
pub(crate) fn progress_line(report: &PublishProgress, requested: u64) -> String {
    format!(
        "Published: {}/{requested} | Confirmed: {} | Rate: {:.2} msg/s | Runtime: {}",
        report.sent,
        report.confirmed,
        rate(report.sent, report.elapsed),
        format_elapsed(report.elapsed)
    )
}

/// The block printed when a publish ends. At QoS 0 a message counts as confirmed once it is
/// written to the connection, and the block says so.
pub(crate) fn summary_block(summary: &PublishSummary, requested: u64, qos: Qos) -> String {
    let ended = match &summary.end {
        PublishEnd::Completed => "completed".to_owned(),
        PublishEnd::Cancelled => "stopped".to_owned(),
        PublishEnd::Failed(reason) => format!("failed: {}", display(reason)),
    };
    let confirmed_how = match qos {
        Qos::AtMostOnce => " (QoS 0: written, not acknowledged)",
        Qos::AtLeastOnce | Qos::ExactlyOnce => "",
    };
    format!(
        "Publish ended: {ended}\n\
         Published: {} of {requested} | Confirmed: {}{confirmed_how} | Elapsed: {} | Rate: {:.2} \
         msg/s\n",
        summary.sent,
        summary.confirmed,
        format_elapsed(summary.elapsed),
        rate(summary.sent, summary.elapsed),
    )
}

/// Maps how the publish ended to the exit outcome. The error text is left unescaped: the
/// entrypoint escapes what it reports.
///
/// # Errors
/// Fails for a run that failed, with its reason.
pub(crate) fn publish_outcome(end: PublishEnd) -> anyhow::Result<RunOutcome> {
    match end {
        PublishEnd::Completed => Ok(RunOutcome::Completed),
        PublishEnd::Cancelled => Ok(RunOutcome::Interrupted),
        PublishEnd::Failed(reason) => Err(anyhow!("The publish failed: {reason}")),
    }
}

#[cfg(test)]
mod tests;
