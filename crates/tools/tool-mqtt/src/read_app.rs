//! `mqtt read`: subscribes, stores every message in the data folder's archive, and prints the
//! messages that pass the text filter.

use crate::models::{Exit, ReadJob};
use crate::target_setup::{TargetSetup, prepare_target};
use anyhow::anyhow;
use common_capture::cancel::CANCEL_POLL;
use common_capture::stats::StatsSnapshot;
use common_capture_cli::render::{LineStyle, Renderer, display, format_elapsed};
use common_capture_cli::waits::open_or_interrupt;
use common_capture_store::export::{DiskWriteMode, ExportOutcome};
use common_cli::broken_pipe::BrokenPipe;
use mqtt_core::connection::{BrokerTarget, Qos, TopicFilter};
use mqtt_core::models::{MqttMessage, PayloadKind};
use mqtt_core::session::{
    Session, SessionChannels, SessionCommand, SessionEnd, SessionEvent, SessionSummary,
    ViewDelivery,
};
use mqtt_core::storage::archive::{ArchiveSink, open_archive};
use std::future::Future;
use std::io::Write;
use std::sync::atomic::{AtomicBool, Ordering};
use tokio::sync::mpsc;
use tracing::debug;

/// How many topics the summary names.
const TOP_TOPICS: usize = 5;

/// Runs a read: resolves the broker (saving the profile first when asked), opens the archive,
/// runs the session until Ctrl-C, a closed stdout, or a failure ends it, writes the at-end
/// message files, closes the archive, and prints the summary to stderr.
///
/// # Errors
/// Fails when the broker cannot be resolved or the profile saved, the archive cannot be
/// opened, the session cannot run at all, stdout fails for any reason but a closed reader,
/// message files could not be written, or the archive fails to close. A session that failed
/// is not an error here: the summary shows its reason, and the result is [`Exit::Failed`].
pub(crate) async fn run(job: ReadJob, shutdown: &AtomicBool) -> anyhow::Result<Exit> {
    let paths = &job.paths;
    let mut renderer = Renderer::terminal(job.verbose);
    let target = prepare_target(
        &TargetSetup {
            config: &job.config,
            given: &job.given,
            client_id: job.client_id.as_deref(),
            paths,
            save_config: job.save_config,
            home: &job.home,
        },
        &mut renderer,
    )
    .await?;
    let address = target.address();
    let connecting = connecting_notice(&target);
    let session = job.config.session_config(target, ViewDelivery::Lossless)?;

    let archive = open_archive(paths)?;
    let disk_mode = job.config.storage.disk_write.mode;
    let sink = ArchiveSink::new(
        archive,
        job.config.disk_write_config(paths),
        job.config.read.filters.clone(),
    );

    renderer.notice(&connecting);
    let (channels, session_run) = Session::build(session, sink.clone());
    let mut view = ReadView::new(&address, job.payload_only);
    let ended = read_loop(channels, session_run, shutdown, &mut renderer, &mut view).await;

    let at_end = write_message_files(&sink, disk_mode, shutdown).await;
    let shown = Shown {
        address: &address,
        printed: view.printed,
        disk_mode,
    };
    end_read(ended, at_end, sink, &shown, &mut renderer).await
}

/// Writes the message files of at-end mode (nothing to do in the other modes). `None` when a
/// Ctrl-C interrupted the writes.
///
/// The read has ended when this runs, so in at-end mode it clears `shutdown` first: a Ctrl-C
/// from here on is a new one, and it gives up on the message files.
///
/// # Errors
/// Fails when the writes could not run.
pub(crate) async fn write_message_files(
    sink: &ArchiveSink,
    disk_mode: DiskWriteMode,
    shutdown: &AtomicBool,
) -> anyhow::Result<Option<ExportOutcome>> {
    match disk_mode {
        DiskWriteMode::Off | DiskWriteMode::Immediate => sink.finish(|_| {}).await.map(Some),
        DiskWriteMode::AtEnd => {
            shutdown.store(false, Ordering::Relaxed);
            open_or_interrupt(sink.finish(|_| {}), shutdown).await
        }
    }
}

/// What the end of a read needs for its summary.
pub(crate) struct Shown<'a> {
    /// The broker's `HOST:PORT`.
    pub address: &'a str,
    pub printed: Printed,
    pub disk_mode: DiskWriteMode,
}

/// Ends a read: closes the archive, prints the summary of a session that ran, and maps the
/// whole run to its exit. Interrupted at-end writes (`at_end` is `Ok(None)`) still hold the
/// archive, so it is not closed then: a notice says so, and the process ends with them.
///
/// # Errors
/// Fails as [`read_exit`] does.
pub(crate) async fn end_read<O: Write, E: Write>(
    ended: LoopEnd,
    at_end: anyhow::Result<Option<ExportOutcome>>,
    sink: ArchiveSink,
    shown: &Shown<'_>,
    renderer: &mut Renderer<O, E>,
) -> anyhow::Result<Exit> {
    let closed = match &at_end {
        Ok(None) => {
            renderer.notice(
                "Interrupted while the message files were written; every message is in the \
                 archive, and mqtt export can write them.",
            );
            Ok(())
        }
        Ok(Some(_)) | Err(_) => sink.close().await,
    };

    if let Ok(summary) = &ended.session {
        let written = match (shown.disk_mode, &at_end) {
            (DiskWriteMode::AtEnd, Ok(Some(outcome))) => Some(outcome),
            (DiskWriteMode::AtEnd, Ok(None) | Err(_))
            | (DiskWriteMode::Off | DiskWriteMode::Immediate, _) => None,
        };
        for line in summary_lines(summary, shown.address, &shown.printed, written) {
            renderer.notice(&line);
        }
    }

    read_exit(ended, at_end, closed)
}

/// Why the read is stopping. Set once, by the first cause; later causes change nothing.
#[derive(Debug)]
pub(crate) enum StopCause {
    /// Ctrl-C.
    Interrupted,
    /// The reader of stdout closed it.
    OutputClosed,
    /// Any other stdout write error.
    OutputFailed(anyhow::Error),
}

/// How the read loop ended.
#[derive(Debug)]
pub(crate) struct LoopEnd {
    /// What the session's run future resolved with.
    pub session: anyhow::Result<SessionSummary>,
    pub cause: Option<StopCause>,
}

/// What the read printed on stdout.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct Printed {
    /// Message lines written.
    pub shown: u64,
    /// The ones whose payload was not valid UTF-8.
    pub lossy: u64,
}

/// Drives `run` to its end while it renders the session's events.
///
/// The first of Ctrl-C, a closed stdout, and a failed stdout write becomes the stop cause and
/// sends the session one `Stop`. From then on no message line is printed, and every event is
/// received and dropped until the session closes its channel: a session that waits for room
/// to deliver would otherwise never end.
pub(crate) async fn read_loop<F, O, E>(
    mut channels: SessionChannels,
    run: F,
    shutdown: &AtomicBool,
    renderer: &mut Renderer<O, E>,
    view: &mut ReadView,
) -> LoopEnd
where
    F: Future<Output = anyhow::Result<SessionSummary>>,
    O: Write,
    E: Write,
{
    let mut run = std::pin::pin!(run);
    let mut cause = None;
    let mut session = None;
    let mut events_open = true;
    // A tick rather than `flag_set`: the loop keeps running after the flag flips, and
    // `flag_set` would then resolve on every iteration.
    let mut poll = tokio::time::interval(CANCEL_POLL);

    loop {
        if cause.is_none() && shutdown.load(Ordering::Relaxed) {
            cause = Some(StopCause::Interrupted);
            send_stop(&channels.commands);
        }

        tokio::select! {
            biased;
            result = &mut run, if session.is_none() => session = Some(result),
            event = channels.events.recv(), if events_open => match event {
                None => events_open = false,
                Some(event) if cause.is_none() => {
                    if let Err(error) = view.render(event, renderer) {
                        cause = Some(if error.is::<BrokenPipe>() {
                            StopCause::OutputClosed
                        } else {
                            StopCause::OutputFailed(error)
                        });
                        send_stop(&channels.commands);
                    }
                }
                Some(_) => {}
            },
            _ = poll.tick() => {}
        }

        if !events_open && let Some(session) = session.take() {
            return LoopEnd { session, cause };
        }
    }
}

/// Asks the session to stop. The command channel has room for it: the loop sends one command
/// in a run.
fn send_stop(commands: &mpsc::Sender<SessionCommand>) {
    if let Err(error) = commands.try_send(SessionCommand::Stop) {
        // The session dropped its command receiver because the run is already ending.
        debug!(error = %error, "The stop did not reach the session");
    }
}

/// The stderr line that names the broker before the first connection attempt.
pub(crate) fn connecting_notice(target: &BrokerTarget) -> String {
    let tls = if target.tls().is_on() { "on" } else { "off" };
    let auth = match target.username() {
        Some(username) => format!("user {}", display(username)),
        None => "anonymous".to_owned(),
    };
    format!(
        "Connecting to {} (TLS {tls}, {auth})...",
        display(target.address())
    )
}

/// One message as its stdout line: the topic, a tab, and the payload, or the payload alone.
/// Both parts are escaped, so the tab between them is the only raw tab on the line.
pub(crate) fn output_line(message: &MqttMessage, payload_only: bool) -> String {
    if payload_only {
        display(&message.body)
    } else {
        format!("{}\t{}", display(&message.topic), display(&message.body))
    }
}

/// Renders a read's session events: message lines to stdout, notices to stderr. It remembers
/// what it last showed, so a repeated connection error and an unchanged subscription result
/// print once.
pub(crate) struct ReadView {
    /// `HOST:PORT`, escaped.
    address: String,
    payload_only: bool,
    pub(crate) printed: Printed,
    last_error: Option<String>,
    last_subscribed: Option<Subscribed>,
}

/// A subscription result as it was shown: the granted filters with their QoS, and the refused
/// ones.
type Subscribed = (Vec<(String, u8)>, Vec<String>);

impl ReadView {
    pub(crate) fn new(address: &str, payload_only: bool) -> Self {
        Self {
            address: display(address),
            payload_only,
            printed: Printed::default(),
            last_error: None,
            last_subscribed: None,
        }
    }

    /// Renders one event.
    ///
    /// # Errors
    /// Fails when a message line cannot be written to stdout: with the `BrokenPipe` marker
    /// when its reader closed it, and with the write error otherwise. Notices never fail.
    pub(crate) fn render<O: Write, E: Write>(
        &mut self,
        event: SessionEvent,
        renderer: &mut Renderer<O, E>,
    ) -> anyhow::Result<()> {
        match event {
            SessionEvent::Message { message, .. } => {
                renderer.line(&output_line(&message, self.payload_only), LineStyle::Plain)?;
                self.printed.shown += 1;
                match message.payload_kind {
                    PayloadKind::Utf8 => {}
                    PayloadKind::LossyUtf8 => self.printed.lossy += 1,
                }
            }
            SessionEvent::Skipped { .. } => {}
            SessionEvent::Connected {
                reconnect,
                attempts,
            } => {
                self.last_error = None;
                if reconnect {
                    let attempts = match attempts {
                        1 => "1 attempt".to_owned(),
                        count => format!("{count} attempts"),
                    };
                    renderer.notice(&format!("Reconnected after {attempts}; subscribing again"));
                }
            }
            SessionEvent::Subscribed { granted, refused } => {
                self.subscribed(&granted, &refused, renderer);
            }
            SessionEvent::ConnectionLost {
                error,
                ever_connected,
                ..
            } => self.connection_lost(error, ever_connected, renderer),
            SessionEvent::Unstable {
                drops,
                typed_client_id,
            } => {
                let other_client = if typed_client_id {
                    ", or another client using the same client id"
                } else {
                    ""
                };
                renderer.notice(&format!(
                    "The broker closes the connection soon after it opens ({drops} times); a \
                     refused subscription can cause this{other_client}"
                ));
            }
        }
        Ok(())
    }

    fn subscribed<O: Write, E: Write>(
        &mut self,
        granted: &[(TopicFilter, Qos)],
        refused: &[TopicFilter],
        renderer: &mut Renderer<O, E>,
    ) {
        let shown: Subscribed = (
            granted
                .iter()
                .map(|(filter, qos)| (filter.as_str().to_owned(), qos.level()))
                .collect(),
            refused
                .iter()
                .map(|filter| filter.as_str().to_owned())
                .collect(),
        );
        if self.last_subscribed.as_ref() == Some(&shown) {
            return;
        }
        for (filter, qos) in &shown.0 {
            renderer.notice(&format!("Subscribed: {} (QoS {qos})", display(filter)));
        }
        for filter in &shown.1 {
            renderer.notice(&format!("The broker refused {}", display(filter)));
        }
        self.last_subscribed = Some(shown);
    }

    fn connection_lost<O: Write, E: Write>(
        &mut self,
        error: String,
        ever_connected: bool,
        renderer: &mut Renderer<O, E>,
    ) {
        if self.last_error.as_deref() == Some(error.as_str()) {
            debug!(error = %display(&error), "The connection error repeated");
            return;
        }
        let reason = display(&error);
        if ever_connected {
            renderer.notice(&format!("Connection lost: {reason}; reconnecting"));
        } else {
            renderer.notice(&format!(
                "Could not connect to {}: {reason}; retrying (Ctrl-C to stop)",
                self.address
            ));
        }
        self.last_error = Some(error);
    }
}

/// The lines printed to stderr when a read ends, every value escaped. `address` is the
/// broker's `HOST:PORT`; `at_end` is the outcome of the at-end message files, when the run
/// wrote them.
pub(crate) fn summary_lines(
    summary: &SessionSummary,
    address: &str,
    printed: &Printed,
    at_end: Option<&ExportOutcome>,
) -> Vec<String> {
    let stats = &summary.stats;
    let address = display(address);
    let never_connected = summary.connections == 0;
    let ended = match (&summary.end, never_connected) {
        (SessionEnd::Stopped, false) => "stopped".to_owned(),
        (SessionEnd::Stopped, true) => {
            let last_error = summary
                .last_error
                .as_ref()
                .map(|error| format!(" (last error: {})", display(error)))
                .unwrap_or_default();
            format!("stopped before connecting to {address}{last_error}")
        }
        (SessionEnd::Failed(reason), false) => format!("failed: {}", display(reason)),
        (SessionEnd::Failed(reason), true) => {
            format!(
                "failed: Could not connect to {address}: {}",
                display(reason)
            )
        }
    };
    let mut lines = vec![
        format!("Read ended: {ended}"),
        format!(
            "Received: {} | Stored: {} | Filtered out: {} | Shown: {}",
            stats.received, stats.stored, stats.filtered_out, printed.shown
        ),
        format!(
            "Average rate: {:.2} msg/s | Peak rate: {:.2} msg/s | Elapsed: {}",
            stats.average_rate,
            stats.peak_rate,
            format_elapsed(stats.elapsed)
        ),
        topics_line(stats),
    ];
    if printed.lossy > 0 {
        lines.push(format!(
            "Not valid UTF-8 (shown with U+FFFD): {}",
            printed.lossy
        ));
    }
    if let Some(outcome) = at_end {
        lines.push(format!(
            "Message files written at the end: {}, failed: {}",
            outcome.exported, outcome.failed
        ));
    }
    if summary.drops > 0 {
        let times = match summary.drops {
            1 => "once".to_owned(),
            count => format!("{count} times"),
        };
        lines.push(format!(
            "The connection dropped {times}; messages published while it was down are possibly \
             not in the archive."
        ));
    }
    lines
}

/// The summary's "Topics" line: how many topics sent messages and the busiest of them. The
/// statistics track 1,000 topics; messages from later topics are counted together.
fn topics_line(stats: &StatsSnapshot) -> String {
    let mut topics: Vec<(&str, u64)> = stats
        .per_source
        .iter()
        .map(|(topic, source)| (topic.as_str(), source.received))
        .collect();
    topics.sort_by(|first, second| second.1.cmp(&first.1).then(first.0.cmp(second.0)));
    let top = topics
        .iter()
        .take(TOP_TOPICS)
        .map(|(topic, received)| format!("{} {received}", display(topic)))
        .collect::<Vec<_>>()
        .join(", ");

    match (stats.untracked_source_events, topics.is_empty()) {
        (0, true) => "Topics: 0 distinct".to_owned(),
        (0, false) => format!(
            "Topics: {} distinct (top {TOP_TOPICS}: {top})",
            topics.len()
        ),
        (later, _) => format!(
            "Topics: 1,000+ distinct ({later} messages from later topics; top {TOP_TOPICS}: \
             {top})"
        ),
    }
}

/// Maps how the loop ended, the at-end writes (`None` when Ctrl-C interrupted them), and the
/// archive close to the exit. An error wins over everything; a failed session, which the
/// summary has already shown, wins over an interrupt and over a clean stop.
///
/// # Errors
/// Fails with the stdout error of a failed write, the error of a session that could not run
/// at all, a message file that could not be written, and a failed archive close.
pub(crate) fn read_exit(
    ended: LoopEnd,
    at_end: anyhow::Result<Option<ExportOutcome>>,
    closed: anyhow::Result<()>,
) -> anyhow::Result<Exit> {
    let mut errors = Vec::new();
    let mut exit = Exit::Success;

    match ended.cause {
        Some(StopCause::OutputFailed(error)) => errors.push(error),
        Some(StopCause::Interrupted | StopCause::OutputClosed) | None => {}
    }
    match at_end {
        Ok(Some(outcome)) if outcome.failed > 0 => errors.push(anyhow!(
            "{} message file(s) could not be written; they are in the archive, and mqtt export \
             can write them",
            outcome.failed
        )),
        Ok(Some(_)) => {}
        Ok(None) => exit = Exit::Interrupted,
        Err(error) => errors.push(error.context("Failed to write the at-end message files")),
    }
    match ended.session {
        Ok(summary) => match summary.end {
            SessionEnd::Stopped => {}
            SessionEnd::Failed(_) => exit = Exit::Failed,
        },
        Err(error) => errors.push(error),
    }
    if let Err(error) = closed {
        errors.push(error.context("Failed to close the archive"));
    }

    match errors.len() {
        0 => Ok(exit),
        1 => Err(errors.remove(0)),
        _ => Err(anyhow!(
            "{}",
            errors
                .iter()
                .map(|error| format!("{error:#}"))
                .collect::<Vec<_>>()
                .join("; ")
        )),
    }
}

#[cfg(test)]
mod tests;
