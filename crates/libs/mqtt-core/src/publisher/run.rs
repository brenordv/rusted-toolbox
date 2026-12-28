//! The publish run: one task that queues publications inside the in-flight window and counts
//! what the pump reports in every state.

use super::{
    ACK_DEADLINE, ACK_STALL_WARN, IN_FLIGHT, PublishBody, PublishEnd, PublishPlan, PublishProgress,
    PublishSummary,
};
use crate::connection::{BrokerTarget, MAX_PAYLOAD_BYTES, Qos};
use crate::link::{
    BrokerLink, LinkError, LinkEvent, LinkRequests, PumpItem, PumpTask, Queued, Reconnect,
};
use crate::session::STOP_GRACE;
use chrono::Utc;
use common_capture::cancel::flag_set;
use std::sync::atomic::AtomicBool;
use std::time::Duration;
use tokio::sync::mpsc;
use tokio::time::Instant;
use tracing::info;

/// Where the run is. One task owns it.
enum State {
    /// No CONNACK yet.
    Connecting,
    /// Queueing publications while the in-flight window has room. `next_index` is the next
    /// publication to queue.
    Publishing {
        next_index: u64,
    },
    /// Paced: waiting for the next publication's start.
    Pacing {
        until: Instant,
        next_index: u64,
    },
    /// Everything is queued; waiting for the last confirmations.
    Draining,
    /// Everything is confirmed; the DISCONNECT is queued or waits for room.
    Disconnecting {
        deadline: Instant,
    },
    Ended(PublishEnd),
}

/// What woke the run loop.
enum Wake {
    Cancel,
    Item(Option<PumpItem>),
    Timer,
}

#[derive(Clone, Copy)]
enum Timer {
    Pace,
    Stall,
    Disconnect,
}

struct Run<'a, R, P> {
    state: State,
    requests: R,
    plan: &'a PublishPlan,
    /// "host:port" of the broker, when the run knows it.
    address: Option<String>,
    progress: P,
    started: Instant,
    queued: u64,
    sent: u64,
    confirmed: u64,
    /// When something outstanding last moved; `None` while nothing is outstanding.
    stall_since: Option<Instant>,
    stall_warned: bool,
    /// The DISCONNECT found the request queue full.
    disconnect_pending: bool,
}

fn millis(duration: Duration) -> u64 {
    u64::try_from(duration.as_millis()).unwrap_or(u64::MAX)
}

pub(super) async fn run<L: BrokerLink>(
    link: L,
    target: Option<&BrokerTarget>,
    plan: &PublishPlan,
    cancel: &AtomicBool,
    progress: impl FnMut(&PublishProgress) + Send,
) -> PublishSummary {
    let started = Instant::now();
    let qos = plan.qos.level();
    let paced = plan.pacing.get().is_some();
    let template = match &plan.body {
        PublishBody::Fixed(_) => false,
        PublishBody::Template(_) => true,
    };
    match target {
        Some(target) => info!(
            host = target.host(),
            port = target.port(),
            tls = target.tls().label(),
            auth = target.auth_label(),
            qos,
            retain = plan.retain,
            requested = plan.count,
            paced,
            template,
            "Publish run starting"
        ),
        None => info!(
            qos,
            retain = plan.retain,
            requested = plan.count,
            paced,
            template,
            "Publish run starting"
        ),
    }

    let (requests, events) = link.split();
    let (mut pump, mut items) = PumpTask::spawn(events, Reconnect::No);
    let mut run = Run {
        state: State::Connecting,
        requests,
        plan,
        address: target.map(BrokerTarget::address),
        progress,
        started,
        queued: 0,
        sent: 0,
        confirmed: 0,
        stall_since: None,
        stall_warned: false,
        disconnect_pending: false,
    };

    let end = loop {
        run.advance();
        if let State::Ended(end) = &run.state {
            break end.clone();
        }
        let cancellable = run.cancellable();
        let timer = run.next_timer();
        let wake = tokio::select! {
            biased;
            () = flag_set(cancel), if cancellable => Wake::Cancel,
            item = items.recv() => Wake::Item(item),
            () = tokio::time::sleep_until(timer.map_or_else(Instant::now, |(at, _)| at)),
                if timer.is_some() => Wake::Timer,
        };
        match (wake, timer) {
            (Wake::Cancel, _) => run.on_cancel(&mut items).await,
            (Wake::Item(Some(item)), _) => run.on_item(item),
            (Wake::Item(None), _) => {
                let text = pump.stopped_unexpectedly().await;
                run.state = State::Ended(PublishEnd::Failed(text));
            }
            (Wake::Timer, Some((_, timer))) => run.on_timer(timer),
            (Wake::Timer, None) => {}
        }
    };
    pump.shut_down().await;

    let elapsed = started.elapsed();
    let end_name = match &end {
        PublishEnd::Completed => "completed",
        PublishEnd::Cancelled => "cancelled",
        PublishEnd::Failed(_) => "failed",
    };
    info!(
        requested = plan.count,
        sent = run.sent,
        confirmed = run.confirmed,
        qos,
        end = end_name,
        elapsed_ms = millis(elapsed),
        "Publish run ended"
    );
    if let PublishEnd::Failed(error) = &end {
        info!(
            sent = run.sent,
            confirmed = run.confirmed,
            error = %error,
            "Publish run failed"
        );
    }
    PublishSummary {
        sent: run.sent,
        confirmed: run.confirmed,
        elapsed,
        end,
    }
}

impl<R: LinkRequests, P: FnMut(&PublishProgress)> Run<'_, R, P> {
    fn fail(&mut self, text: String) {
        self.state = State::Ended(PublishEnd::Failed(text));
    }

    /// Publications queued and not yet confirmed. At QoS 0 a write is the confirmation.
    fn outstanding(&self) -> u64 {
        self.queued.saturating_sub(self.confirmed)
    }

    fn cancellable(&self) -> bool {
        match &self.state {
            State::Connecting
            | State::Publishing { .. }
            | State::Pacing { .. }
            | State::Draining => true,
            State::Disconnecting { .. } | State::Ended(_) => false,
        }
    }

    /// Whether writes and confirmations still count.
    fn counting(&self) -> bool {
        match &self.state {
            State::Publishing { .. } | State::Pacing { .. } | State::Draining => true,
            State::Connecting | State::Disconnecting { .. } | State::Ended(_) => false,
        }
    }

    /// The timer that fires first: the pace wait or the DISCONNECT deadline of the state, or the
    /// stall timer while something is outstanding.
    fn next_timer(&self) -> Option<(Instant, Timer)> {
        let of_state = match &self.state {
            State::Pacing { until, .. } => Some((*until, Timer::Pace)),
            State::Disconnecting { deadline } => Some((*deadline, Timer::Disconnect)),
            State::Connecting | State::Publishing { .. } | State::Draining | State::Ended(_) => {
                None
            }
        };
        let stall = self.stall_since.filter(|_| self.counting()).map(|since| {
            let wait = if self.stall_warned {
                ACK_DEADLINE
            } else {
                ACK_STALL_WARN
            };
            (since + wait, Timer::Stall)
        });
        match (of_state, stall) {
            (Some(state), Some(stall)) if stall.0 < state.0 => Some(stall),
            (Some(state), _) => Some(state),
            (None, stall) => stall,
        }
    }

    /// Does everything that needs no waiting: queues publications while the window has room,
    /// moves on once all are queued and once all are confirmed, and retries a DISCONNECT that
    /// found no room.
    fn advance(&mut self) {
        loop {
            match &self.state {
                State::Publishing { next_index } => {
                    let index = *next_index;
                    if index >= self.plan.count {
                        self.state = State::Draining;
                        continue;
                    }
                    if self.outstanding() >= IN_FLIGHT as u64 || !self.queue_one(index) {
                        return;
                    }
                }
                State::Draining => {
                    if self.confirmed < self.plan.count {
                        return;
                    }
                    self.disconnect_pending = true;
                    self.state = State::Disconnecting {
                        deadline: Instant::now() + STOP_GRACE,
                    };
                }
                State::Disconnecting { .. } => {
                    if self.disconnect_pending {
                        self.queue_disconnect();
                    }
                    return;
                }
                State::Connecting | State::Pacing { .. } | State::Ended(_) => return,
            }
        }
    }

    /// Queues publication `index`. False when it found no room or the run ended.
    fn queue_one(&mut self, index: u64) -> bool {
        let payload = match &self.plan.body {
            PublishBody::Fixed(bytes) => bytes.clone(),
            PublishBody::Template(template) => {
                match template.render(MAX_PAYLOAD_BYTES, Utc::now(), index) {
                    Ok(text) if text.is_empty() && !self.plan.retain => {
                        self.fail(format!(
                            "Publication {index} rendered an empty message. An empty message \
                             only clears a retained message; add --retain"
                        ));
                        return false;
                    }
                    Ok(text) => text.into_bytes(),
                    Err(error) => {
                        self.fail(format!("Publication {index}: {error:#}"));
                        return false;
                    }
                }
            }
        };
        let queued =
            self.requests
                .publish(&self.plan.topic, self.plan.qos, self.plan.retain, payload);
        match queued {
            Ok(Queued::Yes) => {
                if self.outstanding() == 0 {
                    self.stall_since = Some(Instant::now());
                    self.stall_warned = false;
                }
                self.queued += 1;
                let next_index = index + 1;
                self.state = match self.plan.pacing.get() {
                    Some(interval) if next_index < self.plan.count => State::Pacing {
                        until: Instant::now() + interval,
                        next_index,
                    },
                    Some(_) | None => State::Publishing { next_index },
                };
                true
            }
            Ok(Queued::Full) => false,
            Err(error) => {
                self.on_error(&error);
                false
            }
        }
    }

    fn queue_disconnect(&mut self) {
        match self.requests.disconnect() {
            Ok(Queued::Yes) => self.disconnect_pending = false,
            Ok(Queued::Full) => self.disconnect_pending = true,
            Err(_) => {
                self.disconnect_pending = false;
                self.state = State::Ended(PublishEnd::Completed);
            }
        }
    }

    fn on_item(&mut self, item: PumpItem) {
        match item {
            PumpItem::Event(event) => self.on_event(event),
            PumpItem::Lost { error, .. } => self.on_error(&LinkError::Transient(error)),
            PumpItem::Fatal(error) => self.on_error(&error),
        }
    }

    fn on_event(&mut self, event: LinkEvent) {
        match event {
            LinkEvent::ConnAck { .. } => match &self.state {
                State::Connecting => self.state = State::Publishing { next_index: 0 },
                State::Publishing { .. }
                | State::Pacing { .. }
                | State::Draining
                | State::Disconnecting { .. }
                | State::Ended(_) => {}
            },
            LinkEvent::PublishWritten => {
                if self.counting() {
                    self.sent += 1;
                    if self.plan.qos == Qos::AtMostOnce {
                        self.confirmed += 1;
                    }
                    self.moved();
                }
            }
            LinkEvent::PubAck => {
                if self.counting() && self.plan.qos == Qos::AtLeastOnce {
                    self.confirmed += 1;
                    self.moved();
                }
            }
            LinkEvent::PubComp => {
                if self.counting() && self.plan.qos == Qos::ExactlyOnce {
                    self.confirmed += 1;
                    self.moved();
                }
            }
            LinkEvent::DisconnectWritten => match &self.state {
                State::Disconnecting { .. } => self.state = State::Ended(PublishEnd::Completed),
                State::Connecting
                | State::Publishing { .. }
                | State::Pacing { .. }
                | State::Draining
                | State::Ended(_) => {}
            },
            LinkEvent::SubAck { .. } | LinkEvent::Publish(_) | LinkEvent::Other => {}
        }
    }

    /// A write or a confirmation: restarts the stall timer while something is outstanding,
    /// disarms it otherwise, and reports progress.
    fn moved(&mut self) {
        self.stall_since = (self.outstanding() > 0).then(Instant::now);
        self.stall_warned = false;
        self.report(false);
    }

    fn report(&mut self, stalled: bool) {
        (self.progress)(&PublishProgress {
            queued: self.queued,
            sent: self.sent,
            confirmed: self.confirmed,
            elapsed: self.started.elapsed(),
            stalled,
        });
    }

    fn on_error(&mut self, error: &LinkError) {
        match &self.state {
            State::Connecting => {
                let address = self.address.as_deref().unwrap_or("the broker");
                self.fail(format!("Could not connect to {address}: {error}"));
            }
            State::Publishing { .. } | State::Pacing { .. } | State::Draining => {
                let text = match error {
                    LinkError::OutgoingTooLarge { .. } => error.to_string(),
                    LinkError::Transient(_)
                    | LinkError::Refused(_)
                    | LinkError::Tls(_)
                    | LinkError::PacketTooLarge { .. }
                    | LinkError::Closed => {
                        let unconfirmed = match self.sent.saturating_sub(self.confirmed) {
                            0 => String::new(),
                            count => format!(
                                "; {count} of {} sent publications were not confirmed, so the \
                                 broker may or may not have them",
                                self.sent
                            ),
                        };
                        format!("The connection dropped: {error}{unconfirmed}")
                    }
                };
                self.fail(text);
            }
            State::Disconnecting { .. } => self.state = State::Ended(PublishEnd::Completed),
            State::Ended(_) => {}
        }
    }

    fn on_timer(&mut self, timer: Timer) {
        match timer {
            Timer::Pace => match &self.state {
                State::Pacing { next_index, .. } => {
                    self.state = State::Publishing {
                        next_index: *next_index,
                    };
                }
                State::Connecting
                | State::Publishing { .. }
                | State::Draining
                | State::Disconnecting { .. }
                | State::Ended(_) => {}
            },
            Timer::Disconnect => self.state = State::Ended(PublishEnd::Completed),
            Timer::Stall if self.stall_warned => self.fail(format!(
                "The broker confirmed {} of {} publications and nothing more for 2 minutes; the \
                 rest may or may not have arrived",
                self.confirmed, self.sent
            )),
            Timer::Stall => {
                self.stall_warned = true;
                info!(
                    sent = self.sent,
                    confirmed = self.confirmed,
                    waited_ms = millis(ACK_STALL_WARN),
                    "No confirmation from the broker for 30 s; still waiting"
                );
                self.report(true);
            }
        }
    }

    /// Ends the run `Cancelled` with the counts it has. When a connection exists it queues a
    /// DISCONNECT and gives it up to [`STOP_GRACE`] to be written; what arrives in that time is
    /// not counted.
    async fn on_cancel(&mut self, items: &mut mpsc::Receiver<PumpItem>) {
        let connected = match &self.state {
            State::Connecting => false,
            State::Publishing { .. } | State::Pacing { .. } | State::Draining => true,
            State::Disconnecting { .. } | State::Ended(_) => return,
        };
        self.state = State::Ended(PublishEnd::Cancelled);
        if !connected {
            return;
        }
        let deadline = Instant::now() + STOP_GRACE;
        let mut pending = true;
        loop {
            if pending {
                pending = match self.requests.disconnect() {
                    Ok(Queued::Yes) => false,
                    Ok(Queued::Full) => true,
                    Err(_) => return,
                };
            }
            tokio::select! {
                biased;
                () = tokio::time::sleep_until(deadline) => return,
                item = items.recv() => match item {
                    Some(PumpItem::Event(LinkEvent::DisconnectWritten))
                    | Some(PumpItem::Lost { .. })
                    | Some(PumpItem::Fatal(_))
                    | None => return,
                    Some(PumpItem::Event(_)) => {}
                },
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::connection::Topic;
    use crate::link::scripted::ScriptedLink;
    use common_capture::pacing::Pacing;

    /// A pump that does not reconnect reports every error as final, so a run sees a lost
    /// connection only if that changes; it must still end the run.
    #[tokio::test(start_paused = true)]
    async fn a_lost_connection_ends_the_run_like_any_connection_error() {
        let plan = PublishPlan::new(
            Topic::parse("a/b").unwrap(),
            PublishBody::Fixed(b"x".to_vec()),
            1,
            Pacing::batched(),
            Qos::AtLeastOnce,
            false,
        )
        .unwrap();
        let mut run = Run {
            state: State::Draining,
            requests: ScriptedLink::new([]).handle(),
            plan: &plan,
            address: None,
            progress: |_: &PublishProgress| {},
            started: Instant::now(),
            queued: 1,
            sent: 1,
            confirmed: 0,
            stall_since: None,
            stall_warned: false,
            disconnect_pending: false,
        };

        run.on_item(PumpItem::Lost {
            error: "reset".to_owned(),
            retry_in: Duration::from_millis(500),
            ever_connected: true,
            short_lived: 1,
        });

        assert!(matches!(
            &run.state,
            State::Ended(PublishEnd::Failed(text))
                if text.starts_with("The connection dropped: reset; 1 of 1 sent publications")
        ));
    }
}
