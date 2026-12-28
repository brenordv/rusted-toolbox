//! The connection state machine: connecting, disconnecting, what a session reports, and how it
//! ends.
//!
//! Nothing here logs an answer (a prepared session, a delivery, a session's end): the engine logs
//! a session's life once for every front end, and the thread that hit a failure logs it. Lines
//! for what the user pressed stay here.

use super::{
    AppState, Effect, LogKind, Motion, Outcome, SaveStatus, SaveTo, Section, SheetPurpose,
};
use crate::services::ConnectRequest;
use chrono::{DateTime, Utc};
use common_capture_store::export::ExportOutcome;
use common_gui_capture::bridge;
use common_gui_capture::session_log::SESSION_LOG_CAP;
use common_utils::string_utils::{SecretString, display_line};
use mqtt_core::config::{MqttConfig, SensitiveValues, TargetConfig, TlsConfig};
use mqtt_core::connection::{Qos, TopicFilter};
use mqtt_core::session::{SessionCommand, SessionEnd, SessionEvent, SessionSummary};
use std::sync::Arc;
use std::time::Duration;
use tracing::{debug, info};

/// The UI's handle on a running session.
pub type EngineSession = bridge::EngineSession<SessionCommand>;
/// A batch of session events for the UI.
pub type UiDelivery = bridge::UiDelivery<SessionEvent>;
/// The end of a session.
pub type EngineDone = bridge::EngineDone<SessionSummary>;
/// Where a session's output goes.
pub type SessionPort = dyn bridge::UiPort<SessionEvent, SessionSummary>;

/// What the broker has answered for the topic filters of the current connection.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Subscription {
    /// Asked for; the broker has not answered.
    Pending { requested: usize },
    /// At least one filter is granted: a session whose every filter is refused ends.
    Answered { granted: usize, refused: usize },
}

/// The broker's whole answer to a connection's topic filters: the granted ones, each with the QoS
/// it granted, and the refused ones.
#[derive(PartialEq, Eq)]
pub(super) struct FilterAnswer {
    granted: Vec<(TopicFilter, Qos)>,
    refused: Vec<TopicFilter>,
}

impl FilterAnswer {
    /// How many session log lines tell it: one for each filter.
    fn line_count(&self) -> usize {
        self.granted.len() + self.refused.len()
    }
}

/// The answer the session log tells, and the line that shows whether the log still tells it.
pub(super) struct LoggedAnswer {
    answer: FilterAnswer,
    /// The id of the answer's first line. For an answer of more than half the log it is the
    /// last line's: told again at every lost first line, it would push everything else out.
    mark: u64,
}

/// The log line of a connection that keeps ending right after it opened. The app makes its own
/// client id, so the usual cause, two clients with one id, does not apply; the line names what
/// the user can look at.
const UNSTABLE: &str = "The broker keeps closing the connection right after it opens. It may be \
     refusing a topic filter; check the Subscribed lines.";

/// What a session was asked for. `Debug` does not show the password.
#[derive(Clone, Debug)]
pub struct SessionTarget {
    config: Arc<MqttConfig>,
    /// The password the session signs in with, kept only when a save that ran at Connect stores
    /// another one for the same broker and user name: a publish that read the stored one would
    /// not use the session's.
    kept_password: Option<SecretString>,
}

/// Where the connection is. No state is final: the app can always connect again. `target` is what
/// the session was asked for, so nothing that describes the session's broker reads the form,
/// which the user may have changed since.
#[derive(Debug, Default)]
pub enum ConnectionState {
    #[default]
    Disconnected,
    /// `session` is `None` while the archive, the password, and the sink are prepared, then the
    /// session connecting. `retry_error` is the latest error of a connect the session retries.
    Connecting {
        attempt: u64,
        session: Option<EngineSession>,
        retry_error: Option<String>,
        target: SessionTarget,
    },
    /// The broker accepted the session. `reconnecting` holds the error of the latest loss while
    /// the session retries, and `None` while the connection stands.
    Connected {
        session: EngineSession,
        subscription: Subscription,
        reconnecting: Option<String>,
        target: SessionTarget,
    },
    /// A stop was sent; the session ends once its at-end pass finishes.
    Stopping {
        session: EngineSession,
        target: SessionTarget,
    },
    Failed(Failure),
}

impl ConnectionState {
    /// The running session, in every state that holds one.
    pub fn session(&self) -> Option<&EngineSession> {
        match self {
            Self::Connecting { session, .. } => session.as_ref(),
            Self::Connected { session, .. } | Self::Stopping { session, .. } => Some(session),
            Self::Disconnected | Self::Failed(_) => None,
        }
    }

    fn session_target(&self) -> Option<&SessionTarget> {
        match self {
            Self::Connecting { target, .. }
            | Self::Connected { target, .. }
            | Self::Stopping { target, .. } => Some(target),
            Self::Disconnected | Self::Failed(_) => None,
        }
    }

    /// The config of the session that prepares, runs, or finishes.
    pub fn target(&self) -> Option<&Arc<MqttConfig>> {
        self.session_target().map(|target| &target.config)
    }

    /// The password the session signed in with, while the stored one is another.
    pub(super) fn kept_password(&self) -> Option<&SecretString> {
        self.session_target()?.kept_password.as_ref()
    }

    /// Whether a session is preparing, running, or finishing.
    pub fn is_active(&self) -> bool {
        self.target().is_some()
    }
}

/// When a session failed, which decides what the window tells the user.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FailureStage {
    /// Before the broker accepted it: the archive, the password, a file, or the connection.
    Starting,
    /// A session that ran, or was asked to stop. Received messages are in the archive.
    Run,
}

/// Why the connection is in `Failed`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Failure {
    pub stage: FailureStage,
    pub text: String,
}

/// `host:port` of `target` as one safe line, with the port a connection uses.
pub fn broker_address(target: &TargetConfig) -> String {
    let host = display_line(target.host.trim().chars());
    format!("{host}:{}", target.effective_port())
}

/// [`broker_address`], with " · TLS" when the connection uses it.
pub fn broker_line(target: &TargetConfig) -> String {
    let address = broker_address(target);
    match &target.tls {
        TlsConfig::Off => address,
        TlsConfig::SystemRoots | TlsConfig::CaFile { .. } => format!("{address} · TLS"),
    }
}

/// How the window words a connect that failed, wherever it shows.
fn could_not_connect(target: &TargetConfig, error: &str) -> String {
    format!("Could not connect to {}: {error}", broker_address(target))
}

/// `retry_in` in whole seconds, rounded up, so a wait is never said to be none.
fn retry_secs(retry_in: Duration) -> u128 {
    retry_in.as_millis().div_ceil(1000)
}

/// Every failure of a finished session joined with "; ", or `None` when it ended cleanly. A
/// session the broker never accepted says which broker it could not connect to.
fn session_failure(done: &EngineDone, target: &TargetConfig) -> Option<String> {
    let engine = match &done.engine {
        Err(text) => Some(text.clone()),
        Ok(summary) => match &summary.end {
            SessionEnd::Stopped => None,
            SessionEnd::Failed(error) if summary.connections == 0 => {
                Some(could_not_connect(target, error))
            }
            SessionEnd::Failed(error) => Some(error.clone()),
        },
    };
    let failures: Vec<String> = engine
        .into_iter()
        .chain(finish_failure(&done.finish))
        .collect();
    (!failures.is_empty()).then(|| failures.join("; "))
}

/// What the at-end pass could not write, if anything.
fn finish_failure(finish: &Result<ExportOutcome, String>) -> Option<String> {
    match finish {
        Ok(outcome) => match outcome.failed {
            0 => None,
            1 => Some("1 message file could not be written; the message is in the archive".into()),
            failed => Some(format!(
                "{failed} message files could not be written; the messages are in the archive"
            )),
        },
        Err(text) => Some(format!("Failed to write the message files: {text}")),
    }
}

impl AppState {
    pub(super) fn connect_pressed(&mut self, out: &mut Outcome) {
        match &self.connection {
            ConnectionState::Disconnected | ConnectionState::Failed(_) => {}
            ConnectionState::Connecting { .. }
            | ConnectionState::Connected { .. }
            | ConnectionState::Stopping { .. } => {
                debug!("Connect ignored: a session is already starting or running");
                out.changed = false;
                return;
            }
        }
        match self.sheet {
            None | Some(SheetPurpose::Connect) => {}
            Some(SheetPurpose::PublishTarget) => {
                debug!("Connect ignored: the sheet is open to choose where to publish");
                out.changed = false;
                return;
            }
        }
        if self.publish.run.is_running() {
            debug!("Connect ignored: a publish is running");
            out.changed = false;
            return;
        }
        if self.profiles.loading() {
            debug!("Connect ignored: a profile is loading");
            out.changed = false;
            return;
        }
        if !self.form.issues().is_empty() {
            debug!("Connect ignored: the form has issues");
            self.show_issues = true;
            return;
        }

        let attempt = self.next_attempt;
        self.next_attempt += 1;
        let (config, given) = self.config_with_rules();
        let kept_password = self.password_beside_a_save(&config.target, &given);
        let config = Arc::new(config);
        info!(attempt, "connecting");
        self.session_log.clear();
        self.logged_answer = None;
        self.read.start_session(attempt);
        self.connection = ConnectionState::Connecting {
            attempt,
            session: None,
            retry_error: None,
            target: SessionTarget {
                config: Arc::clone(&config),
                kept_password,
            },
        };
        self.close_sheet();
        out.effects.push(Effect::PrepareSession {
            attempt,
            request: ConnectRequest {
                config,
                given,
                paths: self.data_paths(),
            },
        });
    }

    /// The typed password of a connect to `target` while a running save stores another one for the
    /// same broker and user name.
    fn password_beside_a_save(
        &self,
        target: &TargetConfig,
        given: &SensitiveValues,
    ) -> Option<SecretString> {
        let (password, _) = given.password.as_ref()?;
        match &self.save_status {
            SaveStatus::Saving(SaveTo::Home(save)) => {
                save.replaces(target, password).then(|| password.clone())
            }
            SaveStatus::Saving(SaveTo::NewProfile { .. })
            | SaveStatus::Idle
            | SaveStatus::Saved
            | SaveStatus::Failed(_) => None,
        }
    }

    pub(super) fn disconnect_pressed(&mut self, out: &mut Outcome) {
        match std::mem::take(&mut self.connection) {
            ConnectionState::Connecting {
                attempt,
                session: None,
                ..
            } => {
                info!(attempt, "connect cancelled while preparing");
                self.abandon(attempt);
            }
            ConnectionState::Connecting {
                session: Some(session),
                target,
                ..
            }
            | ConnectionState::Connected {
                session, target, ..
            } => {
                info!(session = session.id(), "stopping the session");
                self.connection = ConnectionState::Stopping { session, target };
                out.effects.push(Effect::StopSession);
            }
            other @ (ConnectionState::Disconnected
            | ConnectionState::Failed(_)
            | ConnectionState::Stopping { .. }) => {
                debug!("Disconnect ignored: no session is starting or running");
                self.connection = other;
                out.changed = false;
            }
        }
    }

    /// Stops what the closed window left running; a session already stopping gets no second
    /// stop.
    pub(super) fn stop_for_close(&mut self, out: &mut Outcome) {
        match std::mem::take(&mut self.connection) {
            ConnectionState::Connecting {
                attempt,
                session: None,
                ..
            } => {
                info!(
                    attempt,
                    "window closed while preparing; the attempt is abandoned"
                );
                self.abandon(attempt);
            }
            ConnectionState::Connecting {
                session: Some(session),
                target,
                ..
            }
            | ConnectionState::Connected {
                session, target, ..
            } => {
                info!(
                    session = session.id(),
                    "window closed; finishing the session before exit"
                );
                self.connection = ConnectionState::Stopping { session, target };
                out.effects.push(Effect::StopSession);
            }
            other @ (ConnectionState::Disconnected
            | ConnectionState::Failed(_)
            | ConnectionState::Stopping { .. }) => self.connection = other,
        }
    }

    /// Records `attempt`, abandoned while preparing: its prepare may still open the archive.
    fn abandon(&mut self, attempt: u64) {
        self.abandoned_attempts.push(attempt);
    }

    /// Forgets abandoned `attempt` once its prepare answered; true when it was recorded.
    fn abandoned_answered(&mut self, attempt: u64) -> bool {
        let before = self.abandoned_attempts.len();
        self.abandoned_attempts
            .retain(|abandoned| *abandoned != attempt);
        self.abandoned_attempts.len() != before
    }

    pub(super) fn session_ready(
        &mut self,
        attempt: u64,
        result: Result<EngineSession, String>,
        out: &mut Outcome,
    ) {
        let current = match &self.connection {
            ConnectionState::Connecting {
                attempt: current,
                session: None,
                target,
                ..
            } if *current == attempt => Some(target.clone()),
            ConnectionState::Connecting { .. }
            | ConnectionState::Disconnected
            | ConnectionState::Connected { .. }
            | ConnectionState::Stopping { .. }
            | ConnectionState::Failed(_) => None,
        };
        match (current, result) {
            (Some(target), Ok(session)) => {
                self.form.clear_password();
                self.connection = ConnectionState::Connecting {
                    attempt,
                    session: Some(session),
                    retry_error: None,
                    target,
                };
            }
            (Some(_), Err(text)) => self.fail(FailureStage::Starting, text, out),
            (None, Ok(session)) => {
                out.effects.push(Effect::StopOrphan(session));
                out.changed = self.abandoned_answered(attempt);
            }
            (None, Err(_)) => out.changed = self.abandoned_answered(attempt),
        }
    }

    pub(super) fn delivery(&mut self, delivery: UiDelivery, out: &mut Outcome) {
        out.changed = false;
        if self.connection.session().map(EngineSession::id) != Some(delivery.session) {
            debug!(
                session = delivery.session,
                "ignored a delivery from another session"
            );
            return;
        }
        self.clock = delivery.at;
        self.read.live.delivered(delivery.at, delivery.stats);
        for event in delivery.events {
            match event {
                SessionEvent::Connected { attempts, .. } => self.broker_connected(attempts, out),
                SessionEvent::Subscribed { granted, refused } => {
                    self.subscribed(FilterAnswer { granted, refused }, out);
                }
                // The event's permit is dropped with it, which gives its share of the view's byte
                // budget back while the message goes on to the list.
                SessionEvent::Message { message, permit: _ } => self.read.message(*message),
                SessionEvent::ConnectionLost {
                    error, retry_in, ..
                } => self.connection_lost(error, retry_in, out),
                SessionEvent::Unstable { .. } => {
                    self.log_line(LogKind::Connection, UNSTABLE.to_owned(), out);
                }
                // The strip's "Filtered out" counts it.
                SessionEvent::Skipped { .. } => {}
            }
        }
    }

    /// The broker accepted the session, first or again. Any `Connected` ends an outage: the
    /// session's queue keeps only the latest loss, so one can arrive with no loss seen before it.
    fn broker_connected(&mut self, attempts: u32, out: &mut Outcome) {
        match std::mem::take(&mut self.connection) {
            ConnectionState::Connecting {
                session: Some(session),
                target,
                ..
            } => {
                let line = format!("Connected to {}", broker_address(&target.config.target));
                self.log_progress(line, out);
                self.connection = connected(session, target);
                out.motion = Motion::Animated;
            }
            ConnectionState::Connected {
                session, target, ..
            } => {
                let line = match attempts {
                    1 => "Reconnected after 1 attempt".to_owned(),
                    attempts => format!("Reconnected after {attempts} attempts"),
                };
                self.log_progress(line, out);
                self.connection = connected(session, target);
            }
            ConnectionState::Stopping { session, target } => {
                let line = format!("Connected to {}", broker_address(&target.config.target));
                self.log_progress(line, out);
                self.connection = ConnectionState::Stopping { session, target };
            }
            other @ (ConnectionState::Disconnected
            | ConnectionState::Connecting { session: None, .. }
            | ConnectionState::Failed(_)) => self.connection = other,
        }
    }

    /// The broker answered the topic filters. The session asks again on every connection, so the
    /// log gets lines only for an answer that differs from the last one it tells, or whose lines
    /// newer ones pushed out. An answer told again reports nothing new, so the pill counts none
    /// of its lines.
    fn subscribed(&mut self, answer: FilterAnswer, out: &mut Outcome) {
        match &mut self.connection {
            ConnectionState::Connected { subscription, .. } => {
                *subscription = Subscription::Answered {
                    granted: answer.granted.len(),
                    refused: answer.refused.len(),
                };
                out.changed = true;
            }
            ConnectionState::Disconnected
            | ConnectionState::Connecting { .. }
            | ConnectionState::Stopping { .. }
            | ConnectionState::Failed(_) => return,
        }
        let told = self
            .logged_answer
            .as_ref()
            .filter(|logged| logged.answer == answer);
        let oldest = self.session_log.lines().next().map(|line| line.id);
        if told.is_some_and(|logged| oldest.is_none_or(|oldest| oldest <= logged.mark)) {
            return;
        }
        let told_before = told.is_some();
        for (filter, qos) in &answer.granted {
            let filter = display_line(filter.as_str().chars());
            self.log_progress(format!("Subscribed to {filter} (QoS {})", qos.level()), out);
        }
        for filter in &answer.refused {
            let filter = display_line(filter.as_str().chars());
            let line = format!("The broker refused {filter}");
            if told_before {
                self.log_seen(LogKind::Error, line, out);
            } else {
                self.log_line(LogKind::Error, line, out);
            }
        }
        let last = self
            .session_log
            .lines()
            .next_back()
            .map_or(0, |line| line.id);
        let count = answer.line_count();
        let mark = if count <= SESSION_LOG_CAP / 2 {
            (last + 1).saturating_sub(count as u64)
        } else {
            last
        };
        self.logged_answer = Some(LoggedAnswer { answer, mark });
    }

    /// A connect failed or the connection dropped, and the session tries again. The log gets one
    /// line per distinct error, so a broker that stays down does not fill it.
    fn connection_lost(&mut self, error: String, retry_in: Duration, out: &mut Outcome) {
        let secs = retry_secs(retry_in);
        let line = match &mut self.connection {
            ConnectionState::Connecting {
                session: Some(_),
                retry_error,
                target,
                ..
            } => {
                let text = could_not_connect(&target.config.target, &error);
                let repeated = retry_error.as_ref() == Some(&error);
                *retry_error = Some(error);
                (!repeated).then(|| (LogKind::Error, format!("{text}; retrying in {secs}s")))
            }
            ConnectionState::Connected { reconnecting, .. } => {
                let repeated = reconnecting.as_ref() == Some(&error);
                let text = format!("Connection lost: {error}; retrying in {secs}s");
                *reconnecting = Some(error);
                (!repeated).then_some((LogKind::Connection, text))
            }
            ConnectionState::Stopping { .. } => Some((
                LogKind::Connection,
                format!("Connection lost: {error}; retrying in {secs}s"),
            )),
            ConnectionState::Disconnected
            | ConnectionState::Connecting { session: None, .. }
            | ConnectionState::Failed(_) => None,
        };
        if let Some((kind, line)) = line {
            self.log_line(kind, line, out);
        }
    }

    pub(super) fn session_done(&mut self, done: EngineDone, out: &mut Outcome) {
        let current = self.connection.session().map(EngineSession::id) == Some(done.session);
        let target = self.connection.target().filter(|_| current).cloned();
        let Some(target) = target else {
            debug!(session = done.session, "ignored the end of another session");
            out.changed = false;
            return;
        };
        self.read.end_session();
        let stage = match &self.connection {
            ConnectionState::Connecting { .. } => FailureStage::Starting,
            ConnectionState::Connected { .. }
            | ConnectionState::Stopping { .. }
            | ConnectionState::Disconnected
            | ConnectionState::Failed(_) => FailureStage::Run,
        };
        match session_failure(&done, &target.target) {
            None => {
                self.log_progress("Stopped".to_owned(), out);
                self.connection = ConnectionState::Disconnected;
            }
            Some(text) => self.fail(stage, text, out),
        }
    }

    /// The session failed: the Read area shows why, a toast does while the Read area is not in
    /// view or cannot, and a closed window reopens to show it.
    fn fail(&mut self, stage: FailureStage, text: String, out: &mut Outcome) {
        self.log_line(LogKind::Error, text.clone(), out);
        self.failure_toast(Section::Read, text.clone());
        self.connection = ConnectionState::Failed(Failure { stage, text });
        self.reopen_for_failure("session", out);
    }

    /// Logs a loss or a failure, which the pill counts until its popover shows it.
    fn log_line(&mut self, kind: LogKind, text: String, out: &mut Outcome) {
        self.session_log
            .log(self.clock, kind, None, text, self.pill_open);
        out.changed = true;
    }

    /// Logs a step that went as it should. The pill's count is a warning, so it leaves it out.
    fn log_progress(&mut self, text: String, out: &mut Outcome) {
        self.log_seen(LogKind::Connection, text, out);
    }

    /// Logs a line the pill does not count.
    fn log_seen(&mut self, kind: LogKind, text: String, out: &mut Outcome) {
        self.session_log.log(self.clock, kind, None, text, true);
        out.changed = true;
    }

    /// The connect attempts abandoned while preparing that have not answered yet.
    pub fn abandoned_attempts(&self) -> &[u64] {
        &self.abandoned_attempts
    }

    /// The time the session log gives a line whose cause carries none: the latest time an input
    /// brought.
    pub fn log_clock(&self) -> DateTime<Utc> {
        self.clock
    }
}

/// `session`, just accepted by the broker, which has not answered its topic filters yet.
fn connected(session: EngineSession, target: SessionTarget) -> ConnectionState {
    ConnectionState::Connected {
        session,
        subscription: Subscription::Pending {
            requested: target.config.read.topics.len(),
        },
        reconnecting: None,
        target,
    }
}

#[cfg(test)]
mod tests;
