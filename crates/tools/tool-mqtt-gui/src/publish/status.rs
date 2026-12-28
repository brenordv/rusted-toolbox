//! What the action row says about the section: one phrase for its phase, and the numbers and names
//! beside it. Until a run ends the phrase is a fixed one, so a screen reader hears a phase once
//! and no count or topic as it changes.

use super::run::{Asked, Counts, PublishRun, outcome_line};
use super::{Destination, PublishState};
use crate::design::STATUS_TOPIC_CUT;
use crate::state::broker_address;
use crate::topic_text::cut_topic;
use common_gui_rune::metrics::short_duration;
use common_utils::string_utils::format_thousands;
use mqtt_core::connection::Qos;
use mqtt_core::publisher::PublishEnd;

/// Why nothing can be published to the broker of a session that signed in with a typed password.
pub const PASSWORD_GONE: &str = "The password you typed was cleared when reading started. \
                                 Disconnect and type it again to publish.";
/// What the row adds to the counts while the broker confirms nothing.
pub const NO_CONFIRMATION: &str = "No confirmation from the broker in over 30s; still waiting";
/// The phrase of [`Phase::NotReady`].
const NOT_READY: &str = "Not ready to publish";

/// Where the section is, as the action row tells it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Phase {
    /// The last press found fields with issues.
    Issues,
    /// No publish can start: [`Destination::is_blocked`].
    Blocked,
    /// A press would find fields with issues, or be refused while a profile loads.
    NotReady,
    /// A press would start a run.
    Ready,
    Connecting,
    Publishing,
    /// Something waits for the broker, and nothing moved for a while.
    Waiting,
    Canceling,
    Completed,
    Canceled,
    Failed,
}

/// The action row's words.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Status {
    pub phase: Phase,
    /// The phrase of the phase, or how the run ended.
    pub phrase: String,
    /// What stands beside the phrase and may change while the phase lasts.
    pub detail: Option<String>,
}

impl Status {
    fn new(phase: Phase, phrase: &str, detail: String) -> Self {
        Self {
            phase,
            phrase: phrase.to_owned(),
            detail: Some(detail),
        }
    }
}

/// What `publish` says with `destination` as its broker, while a profile loads when
/// `profile_loading`. A running run comes first, then what a press would run into, then the last
/// run's end.
pub fn status(publish: &PublishState, destination: &Destination, profile_loading: bool) -> Status {
    let ended = match &publish.run {
        PublishRun::Preparing {
            cancel_requested,
            asked,
            ..
        } => {
            let broker = broker_address(&asked.broker);
            return if *cancel_requested {
                canceling(broker)
            } else {
                Status::new(Phase::Connecting, "Connecting", broker)
            };
        }
        PublishRun::Publishing {
            cancel_requested,
            asked,
            shown,
            elapsed_secs,
            stalled,
            ..
        } => {
            let line = counts_line(asked, *shown, *elapsed_secs);
            return match (*cancel_requested, *stalled) {
                (true, true | false) => canceling(line),
                (false, true) => Status::new(Phase::Waiting, "Waiting for the broker", line),
                (false, false) => Status::new(Phase::Publishing, "Publishing", line),
            };
        }
        PublishRun::Done { asked, summary, .. } => Some((asked, summary)),
        PublishRun::Idle => None,
    };
    if destination.is_blocked() {
        return Status::new(
            Phase::Blocked,
            "Can't publish now",
            PASSWORD_GONE.to_owned(),
        );
    }
    let issues = publish.composer.issues(destination.issue()).len();
    if publish.show_issues && issues > 0 {
        let fields = if issues == 1 { "field" } else { "fields" };
        return Status::new(
            Phase::Issues,
            "Some fields need fixing",
            format!("Fix {issues} {fields} to publish"),
        );
    }
    match ended {
        Some((asked, summary)) => Status {
            phase: match &summary.end {
                PublishEnd::Completed => Phase::Completed,
                PublishEnd::Cancelled => Phase::Canceled,
                PublishEnd::Failed(_) => Phase::Failed,
            },
            phrase: outcome_line(asked, summary, STATUS_TOPIC_CUT),
            detail: None,
        },
        None if profile_loading => Status::new(
            Phase::NotReady,
            NOT_READY,
            "A profile is loading".to_owned(),
        ),
        None => {
            let composer = &publish.composer;
            let summary = composer.summary(&cut_topic(&composer.topic.text, STATUS_TOPIC_CUT));
            if issues > 0 {
                Status::new(Phase::NotReady, NOT_READY, summary)
            } else {
                Status::new(Phase::Ready, "Ready to publish", summary)
            }
        }
    }
}

fn canceling(detail: String) -> Status {
    Status::new(Phase::Canceling, "Canceling", detail)
}

/// How far a running run is. At QoS 0 the broker confirms nothing, so no such count shows.
fn counts_line(asked: &Asked, shown: Counts, elapsed_secs: i64) -> String {
    let confirmed = match asked.qos {
        Qos::AtMostOnce => String::new(),
        Qos::AtLeastOnce | Qos::ExactlyOnce => {
            format!(" · {} confirmed", format_thousands(shown.confirmed))
        }
    };
    format!(
        "Published {} of {}{confirmed} · {}",
        format_thousands(shown.sent),
        format_thousands(asked.count),
        short_duration(elapsed_secs)
    )
}

#[cfg(test)]
mod tests;
