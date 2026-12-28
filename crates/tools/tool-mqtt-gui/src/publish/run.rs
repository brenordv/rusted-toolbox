//! One publish's run: preparing, publishing, and how it ended, with the words that say so.

use super::compose::COMPOSE_WORDS;
use crate::design::TOAST_TOPIC_CUT;
use crate::topic_text::cut_topic;
use chrono::{DateTime, Utc};
use common_gui_capture::archive::CancelReason;
use common_gui_capture::compose::units;
use common_gui_rune::notices::ToastKind;
use common_utils::string_utils::{display_line, format_thousands};
use mqtt_core::config::TargetConfig;
use mqtt_core::connection::Qos;
use mqtt_core::publisher::{PublishEnd, PublishProgress, PublishSummary};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use tracing::info;

/// What a run was asked for, frozen at its press. `Debug` shows no topic and no broker.
#[derive(Clone)]
pub struct Asked {
    pub count: u64,
    pub topic: String,
    pub qos: Qos,
    pub broker: TargetConfig,
}

impl std::fmt::Debug for Asked {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Asked")
            .field("count", &self.count)
            .field("qos", &self.qos)
            .finish_non_exhaustive()
    }
}

/// How many messages the broker got, and how many it confirmed.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Counts {
    pub sent: u64,
    pub confirmed: u64,
}

impl Counts {
    /// `latest`, except that neither count goes down.
    fn grown_to(self, latest: &PublishProgress) -> Self {
        Self {
            sent: self.sent.max(latest.sent),
            confirmed: self.confirmed.max(latest.confirmed),
        }
    }
}

/// Where the publish run is. No state is final: the next Publish leaves `Done`.
#[derive(Debug, Default)]
pub enum PublishRun {
    #[default]
    Idle,
    /// Run `run` resolves its broker and connects; nothing has reached the broker yet.
    Preparing {
        run: u64,
        cancel: Arc<AtomicBool>,
        cancel_requested: bool,
        asked: Asked,
    },
    /// Messages go out. `counts` is what the worker last posted and `shown` what is on screen;
    /// `elapsed_secs` is whole seconds since `started`, as of the last tick. `stalled` is the
    /// latest progress's: something waits for the broker, and nothing moved for a while.
    Publishing {
        run: u64,
        cancel: Arc<AtomicBool>,
        cancel_requested: bool,
        asked: Asked,
        counts: Counts,
        shown: Counts,
        started: DateTime<Utc>,
        elapsed_secs: i64,
        stalled: bool,
    },
    /// Run `run` ended with `summary`.
    Done {
        run: u64,
        asked: Asked,
        summary: PublishSummary,
    },
}

impl PublishRun {
    /// Whether a run is preparing or publishing.
    pub fn is_running(&self) -> bool {
        match self {
            Self::Preparing { .. } | Self::Publishing { .. } => true,
            Self::Idle | Self::Done { .. } => false,
        }
    }

    /// Whether the running run was asked to stop.
    pub fn cancel_requested(&self) -> bool {
        match self {
            Self::Preparing {
                cancel_requested, ..
            }
            | Self::Publishing {
                cancel_requested, ..
            } => *cancel_requested,
            Self::Idle | Self::Done { .. } => false,
        }
    }

    /// Asks the running run to stop; true when this changed anything. The only writer of the
    /// cancel flag and of `cancel_requested`.
    pub fn request_cancel(&mut self, reason: CancelReason) -> bool {
        match self {
            Self::Preparing {
                run,
                cancel,
                cancel_requested: requested @ false,
                ..
            }
            | Self::Publishing {
                run,
                cancel,
                cancel_requested: requested @ false,
                ..
            } => {
                cancel.store(true, Ordering::Release);
                *requested = true;
                info!(
                    run = *run,
                    reason = reason.as_str(),
                    "publish cancel requested"
                );
                true
            }
            Self::Preparing { .. } | Self::Publishing { .. } | Self::Idle | Self::Done { .. } => {
                false
            }
        }
    }

    /// Moves the shown counts and the elapsed time to `now`; true when either changed.
    pub fn tick(&mut self, now: DateTime<Utc>) -> bool {
        match self {
            Self::Publishing {
                counts,
                shown,
                started,
                elapsed_secs,
                ..
            } => {
                let elapsed = (now - *started).num_seconds().max(*elapsed_secs);
                let changed = *shown != *counts || elapsed != *elapsed_secs;
                *shown = *counts;
                *elapsed_secs = elapsed;
                changed
            }
            Self::Idle | Self::Preparing { .. } | Self::Done { .. } => false,
        }
    }

    /// Takes a progress report of run `run`, seen at `at`. `None` when no such run goes on, else
    /// whether something shown changed: the first report, or a stall that began or ended.
    pub fn progressed(
        &mut self,
        run: u64,
        latest: &PublishProgress,
        at: DateTime<Utc>,
    ) -> Option<bool> {
        match self {
            Self::Publishing {
                run: current,
                counts,
                shown,
                stalled,
                ..
            } if *current == run => {
                *counts = counts.grown_to(latest);
                let changed = *stalled != latest.stalled;
                if changed {
                    *stalled = latest.stalled;
                    *shown = *counts;
                }
                Some(changed)
            }
            Self::Preparing {
                run: current,
                cancel,
                cancel_requested,
                asked,
            } if *current == run => {
                let counts = Counts::default().grown_to(latest);
                *self = Self::Publishing {
                    run,
                    cancel: Arc::clone(cancel),
                    cancel_requested: *cancel_requested,
                    asked: asked.clone(),
                    counts,
                    shown: counts,
                    started: at,
                    elapsed_secs: 0,
                    stalled: latest.stalled,
                };
                Some(true)
            }
            Self::Publishing { .. } | Self::Preparing { .. } | Self::Idle | Self::Done { .. } => {
                None
            }
        }
    }

    /// Ends run `run` with `summary` and says what the app does about it; `None` when no such
    /// run goes on.
    pub fn finish(&mut self, run: u64, summary: PublishSummary) -> Option<Ended> {
        let asked = match self {
            Self::Preparing {
                run: current,
                asked,
                ..
            }
            | Self::Publishing {
                run: current,
                asked,
                ..
            } if *current == run => asked.clone(),
            Self::Preparing { .. } | Self::Publishing { .. } | Self::Idle | Self::Done { .. } => {
                return None;
            }
        };
        let kind = match &summary.end {
            PublishEnd::Completed => Some(ToastKind::Info),
            PublishEnd::Failed(_) => Some(ToastKind::Danger),
            PublishEnd::Cancelled => None,
        };
        let ended = Ended {
            failed: failed(&summary.end),
            toast: kind.map(|kind| (kind, outcome_line(&asked, &summary, TOAST_TOPIC_CUT))),
        };
        *self = Self::Done {
            run,
            asked,
            summary,
        };
        Some(ended)
    }
}

/// What the app does when a run ends.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Ended {
    pub failed: bool,
    /// What a section that does not show the run toasts; `None` for a run the user cancelled.
    pub toast: Option<(ToastKind, String)>,
}

/// Whether a run that ended with `end` failed.
pub fn failed(end: &PublishEnd) -> bool {
    match end {
        PublishEnd::Failed(_) => true,
        PublishEnd::Completed | PublishEnd::Cancelled => false,
    }
}

/// How a run for `asked` ended, its topic cut to `topic_cut` characters.
pub fn outcome_line(asked: &Asked, summary: &PublishSummary, topic_cut: usize) -> String {
    match &summary.end {
        PublishEnd::Completed => format!(
            "Published {} to {}",
            units(summary.sent, &COMPOSE_WORDS),
            cut_topic(&asked.topic, topic_cut)
        ),
        PublishEnd::Cancelled => format!(
            "Canceled after {} of {}",
            format_thousands(summary.sent),
            format_thousands(asked.count)
        ),
        PublishEnd::Failed(error) => {
            format!("The publish failed: {}", display_line(error.chars()))
        }
    }
}
