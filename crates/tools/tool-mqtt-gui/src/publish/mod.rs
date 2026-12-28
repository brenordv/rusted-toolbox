//! The Publish section's model: the composer, where a publish goes, and the run of one publish.
//! Plain Rust, no window: inputs change the state and come back with the run to start.

pub mod compose;
pub mod run;
pub mod status;

pub use run::Ended;

use crate::services::ConnectRequest;
use chrono::{DateTime, Utc};
use common_gui_capture::archive::CancelReason;
use compose::{Composed, Composer, PublishField, PublishIssues};
use mqtt_core::config::{MqttConfig, TargetConfig};
use mqtt_core::publisher::{PublishPlan, PublishProgress, PublishSummary};
use run::{Asked, PublishRun};
use std::sync::Arc;
use std::sync::atomic::AtomicBool;
use tracing::{debug, info};

/// What a refused press says when the form names no broker.
pub const NO_BROKER: &str = "Set up the broker first";

/// Where a publish pressed now goes.
#[derive(Clone)]
pub enum Destination {
    /// The connection form names no broker: its host or its port has an issue.
    Missing,
    /// The broker the connection form names, whose user name or password has `issue`.
    SignInIssue { target: TargetConfig, issue: String },
    /// The broker the connection form names.
    Form(TargetConfig),
    /// The broker of the session that prepares, runs, or finishes. `password_gone` is true when
    /// it signed in with a typed password that nothing has stored and that it did not keep.
    Session {
        config: Arc<MqttConfig>,
        password_gone: bool,
    },
}

impl Destination {
    /// The broker, when there is one.
    pub fn broker(&self) -> Option<&TargetConfig> {
        match self {
            Self::Missing => None,
            Self::SignInIssue { target, .. } | Self::Form(target) => Some(target),
            Self::Session { config, .. } => Some(&config.target),
        }
    }

    /// What the form must fix before a publish can go there.
    pub fn issue(&self) -> Option<&str> {
        match self {
            Self::Missing => Some(NO_BROKER),
            Self::SignInIssue { issue, .. } => Some(issue),
            Self::Form(_) | Self::Session { .. } => None,
        }
    }

    /// What is wrong with the user name or the password of the broker the form names.
    pub fn sign_in_issue(&self) -> Option<&str> {
        match self {
            Self::SignInIssue { issue, .. } => Some(issue),
            Self::Missing | Self::Form(_) | Self::Session { .. } => None,
        }
    }

    /// Whether no publish can start, whatever the composer holds.
    pub fn is_blocked(&self) -> bool {
        match self {
            Self::Session { password_gone, .. } => *password_gone,
            Self::Missing | Self::SignInIssue { .. } | Self::Form(_) => false,
        }
    }
}

/// Something that happened in the Publish section. `Debug` shows no error text, which can hold
/// what a template rendered.
pub enum PublishInput {
    /// The Publish button, or its shortcut.
    PublishPressed,
    CancelPressed,
    /// Run `run` stood at `progress` at `at`.
    Progress {
        run: u64,
        progress: PublishProgress,
        at: DateTime<Utc>,
    },
    /// Run `run` ended.
    Finished {
        run: u64,
        summary: PublishSummary,
    },
}

impl std::fmt::Debug for PublishInput {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::PublishPressed => f.write_str("PublishPressed"),
            Self::CancelPressed => f.write_str("CancelPressed"),
            Self::Progress { run, progress, at } => f
                .debug_struct("Progress")
                .field("run", run)
                .field("progress", progress)
                .field("at", at)
                .finish(),
            Self::Finished { run, summary } => f
                .debug_struct("Finished")
                .field("run", run)
                .field("sent", &summary.sent)
                .field("confirmed", &summary.confirmed)
                .field("failed", &run::failed(&summary.end))
                .finish_non_exhaustive(),
        }
    }
}

/// Publish `plan` to the broker `target` describes; results go back tagged `run`. `Debug` shows
/// no topic, body, broker, user name, or password.
pub struct PublishRequest {
    pub run: u64,
    pub target: ConnectRequest,
    pub plan: PublishPlan,
    pub cancel: Arc<AtomicBool>,
}

impl std::fmt::Debug for PublishRequest {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("PublishRequest")
            .field("run", &self.run)
            .field("plan", &self.plan)
            .finish_non_exhaustive()
    }
}

/// What a Publish transition did.
#[derive(Debug, Default)]
pub struct PublishOutcome {
    /// The run to start.
    pub start: Option<PublishRequest>,
    pub changed: bool,
    pub ended: Option<Ended>,
}

impl PublishOutcome {
    fn changed(changed: bool) -> Self {
        Self {
            changed,
            ..Self::default()
        }
    }
}

/// What a Publish press depends on outside the section. `target` is the connection a run opens, or
/// the broker's issue while there is no usable one.
pub struct PressContext {
    pub sheet_open: bool,
    pub window_closed: bool,
    /// A profile that loads replaces the form the press would read.
    pub profile_loading: bool,
    /// [`Destination::is_blocked`].
    pub blocked: bool,
    pub target: Result<ConnectRequest, String>,
}

/// The Publish section's state.
#[derive(Debug, Default)]
pub struct PublishState {
    pub composer: Composer,
    /// Set by a Publish press with issues and cleared when a run starts, so an untouched composer
    /// shows none, and fields edited during a run do not hide how it ended.
    pub show_issues: bool,
    pub run: PublishRun,
    /// The part to focus after a press with issues, until taken.
    pending_focus: Option<PublishField>,
    last_run: u64,
}

impl PublishState {
    /// The composer's issues as they show now, with `broker` as the broker's: none unless the last
    /// press that was not ignored had issues.
    pub fn shown_issues(&self, broker: Option<&str>) -> PublishIssues {
        if self.show_issues {
            self.composer.issues(broker)
        } else {
            PublishIssues::default()
        }
    }

    /// The part focus should move to, once.
    pub fn take_focus(&mut self) -> Option<PublishField> {
        self.pending_focus.take()
    }

    /// The Publish button, or its shortcut; `cx` is what the press depends on outside the
    /// section.
    pub fn press(&mut self, cx: PressContext) -> PublishOutcome {
        let common = &mut self.composer.common;
        let closed_placeholders = std::mem::replace(&mut common.placeholders_open, false);
        let PressContext {
            sheet_open,
            window_closed,
            profile_loading,
            blocked,
            target,
        } = cx;
        let running = self.run.is_running();
        if sheet_open || window_closed || profile_loading || blocked || running {
            debug!(
                sheet_open,
                window_closed,
                profile_loading,
                password_gone = blocked,
                running,
                "Publish ignored"
            );
            return PublishOutcome::changed(closed_placeholders);
        }
        match self.composer.compose(target) {
            Ok((target, composed)) => self.start(composed, target),
            Err(issues) => {
                debug!(
                    issues = issues.len(),
                    "Publish refused: the composer has issues"
                );
                self.show_issues = true;
                self.pending_focus = issues.first();
                PublishOutcome::changed(true)
            }
        }
    }

    /// The Cancel button.
    pub fn cancel_pressed(&mut self) -> PublishOutcome {
        PublishOutcome::changed(self.run.request_cancel(CancelReason::Button))
    }

    /// Run `run` stood at `progress` at `at`.
    pub fn progressed(
        &mut self,
        run: u64,
        progress: &PublishProgress,
        at: DateTime<Utc>,
    ) -> PublishOutcome {
        let changed = self.run.progressed(run, progress, at);
        if changed.is_none() {
            debug!(
                run,
                "a publish progress update nothing waits for was dropped"
            );
        }
        PublishOutcome::changed(changed.unwrap_or(false))
    }

    fn start(&mut self, composed: Composed, target: ConnectRequest) -> PublishOutcome {
        self.last_run += 1;
        let run = self.last_run;
        let Composed { plan, count } = composed;
        let qos = self.composer.qos;
        info!(run, count, qos = qos.level(), "publish starting");
        self.show_issues = false;
        let cancel = Arc::new(AtomicBool::new(false));
        self.run = PublishRun::Preparing {
            run,
            cancel: Arc::clone(&cancel),
            cancel_requested: false,
            asked: Asked {
                count,
                topic: self.composer.topic.text.clone(),
                qos,
                broker: target.config.target.clone(),
            },
        };
        PublishOutcome {
            start: Some(PublishRequest {
                run,
                target,
                plan,
                cancel,
            }),
            ..PublishOutcome::changed(true)
        }
    }

    /// Run `run` ended with `summary`.
    pub fn finished(&mut self, run: u64, summary: PublishSummary) -> PublishOutcome {
        let ended = self.run.finish(run, summary);
        if ended.is_none() {
            debug!(run, "the end of a publish nothing waits for was dropped");
        }
        PublishOutcome {
            changed: ended.is_some(),
            ended,
            start: None,
        }
    }
}

#[cfg(test)]
mod tests;
