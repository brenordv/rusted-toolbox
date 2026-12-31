//! The pump: the one task that drives a link's event half.
//!
//! A connect attempt is one future from DNS to CONNACK, and dropping it abandons the attempt. So
//! nothing races `LinkEvents::next` against a timer: the pump awaits every call to completion
//! and hands the results over a channel, whose `recv` is safe to race.

use super::{LinkError, LinkEvent, LinkEvents};
use crate::session::STABLE_AFTER;
use crate::session::backoff::{INITIAL_RECONNECT_DELAY, next_delay};
use std::time::Duration;
use tokio::sync::mpsc;
use tokio::task::JoinHandle;
use tokio::time::Instant;
use tracing::warn;

/// Items the pump channel holds. Each can carry a payload up to the incoming packet limit, so
/// the channel's worst case is four times that limit.
pub(crate) const PUMP_CAPACITY: usize = 4;

/// What a run reports when its pump ended without a final error.
pub(crate) const PUMP_STOPPED: &str = "the broker connection task stopped unexpectedly";

/// What the pump reports.
#[derive(Debug)]
pub(crate) enum PumpItem {
    Event(LinkEvent),
    /// A failure the pump retries: it waits `retry_in` before it connects again.
    /// `ever_connected` says whether any CONNACK came before it, and `short_lived` counts the
    /// connections in a row that got a CONNACK and then ended before [`STABLE_AFTER`].
    Lost {
        error: String,
        retry_in: Duration,
        ever_connected: bool,
        short_lived: u32,
    },
    /// A failure the pump does not retry; the pump has ended.
    Fatal(LinkError),
}

/// Whether the pump connects again after a failure.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Reconnect {
    Yes,
    No,
}

/// Whether the pump gives up on `error`.
fn is_fatal(error: &LinkError, reconnect: Reconnect, ever_connected: bool) -> bool {
    match reconnect {
        Reconnect::No => true,
        Reconnect::Yes => match error {
            LinkError::Transient(_) => false,
            LinkError::Tls(_) => !ever_connected,
            LinkError::Refused(_)
            | LinkError::PacketTooLarge { .. }
            | LinkError::OutgoingTooLarge { .. }
            | LinkError::Closed => true,
        },
    }
}

/// Drives `events` until its receiver is dropped or a final error. After an error it retries,
/// it waits the backoff delay and calls `next` again. The delay doubles from 500 ms to 30 s and
/// starts over once a connection has stayed up [`STABLE_AFTER`].
pub(crate) async fn pump<E: LinkEvents>(
    mut events: E,
    tx: mpsc::Sender<PumpItem>,
    reconnect: Reconnect,
) {
    let mut delay = INITIAL_RECONNECT_DELAY;
    let mut ever_connected = false;
    let mut connected_at: Option<Instant> = None;
    let mut short_lived: u32 = 0;
    loop {
        match events.next().await {
            Ok(event) => {
                if let LinkEvent::ConnAck { .. } = event {
                    ever_connected = true;
                    connected_at = Some(Instant::now());
                }
                if tx.send(PumpItem::Event(event)).await.is_err() {
                    return;
                }
            }
            Err(error) => {
                if is_fatal(&error, reconnect, ever_connected) {
                    let _ = tx.send(PumpItem::Fatal(error)).await;
                    return;
                }
                match connected_at.take() {
                    Some(since) if since.elapsed() >= STABLE_AFTER => {
                        delay = INITIAL_RECONNECT_DELAY;
                        short_lived = 0;
                    }
                    Some(_) => short_lived = short_lived.saturating_add(1),
                    None => {}
                }
                let retry_in = delay;
                delay = next_delay(delay);
                let lost = PumpItem::Lost {
                    error: error.to_string(),
                    retry_in,
                    ever_connected,
                    short_lived,
                };
                if tx.send(lost).await.is_err() {
                    return;
                }
                tokio::time::sleep(retry_in).await;
            }
        }
    }
}

/// A spawned pump. Dropping it asks the task to end and does not wait, so the connection closes
/// a moment later; [`shut_down`](Self::shut_down) waits. It holds no task once either method has
/// awaited it.
pub(crate) struct PumpTask(Option<JoinHandle<()>>);

impl PumpTask {
    pub(crate) fn spawn<E: LinkEvents>(
        events: E,
        reconnect: Reconnect,
    ) -> (Self, mpsc::Receiver<PumpItem>) {
        let (tx, rx) = mpsc::channel(PUMP_CAPACITY);
        (Self(Some(tokio::spawn(pump(events, tx, reconnect)))), rx)
    }

    /// Why the pump's channel closed with no final error: [`PUMP_STOPPED`], plus the panic
    /// message when the task panicked. Call it once the receiver has returned `None`, which
    /// means the task has returned or is unwinding.
    pub(crate) async fn stopped_unexpectedly(&mut self) -> String {
        let Some(task) = self.0.take() else {
            return PUMP_STOPPED.to_owned();
        };
        let Err(error) = task.await else {
            return PUMP_STOPPED.to_owned();
        };
        if !error.is_panic() {
            return PUMP_STOPPED.to_owned();
        }
        let payload = error.into_panic();
        let message = payload
            .downcast_ref::<&str>()
            .map(|text| (*text).to_owned())
            .or_else(|| payload.downcast_ref::<String>().cloned());
        match message {
            Some(message) => format!("{PUMP_STOPPED}: {message}"),
            None => PUMP_STOPPED.to_owned(),
        }
    }

    /// Ends the pump and returns once its task has dropped the connection. A process that exits
    /// before the drop leaves its socket open, and Windows then resets the connection: the
    /// broker can lose what was written last.
    pub(crate) async fn shut_down(mut self) {
        let Some(task) = self.0.take() else {
            return;
        };
        task.abort();
        if let Err(error) = task.await
            && error.is_panic()
        {
            // Best-effort: the run has its result, and the panicked task has dropped the
            // connection too.
            warn!(error = %error, "The broker connection task panicked while it was closed");
        }
    }
}

impl Drop for PumpTask {
    fn drop(&mut self) {
        if let Some(task) = &self.0 {
            task.abort();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::link::BrokerLink;
    use crate::link::scripted::{ScriptedLink, Step};
    use common_cli::test_log::LogCapture;
    use rstest::rstest;

    const CONNACK: LinkEvent = LinkEvent::ConnAck {
        session_present: false,
    };

    fn transient(text: &str) -> Step {
        Step::Error(LinkError::Transient(text.to_owned()))
    }

    fn spawn(steps: Vec<Step>, reconnect: Reconnect) -> (PumpTask, mpsc::Receiver<PumpItem>) {
        let (_requests, events) = ScriptedLink::new(steps).split();
        PumpTask::spawn(events, reconnect)
    }

    /// The next item, which must be a `Lost`, as (error, retry, ever connected, short lived).
    async fn lost(rx: &mut mpsc::Receiver<PumpItem>) -> (String, Duration, bool, u32) {
        match rx.recv().await {
            Some(PumpItem::Lost {
                error,
                retry_in,
                ever_connected,
                short_lived,
            }) => (error, retry_in, ever_connected, short_lived),
            other => panic!("expected a lost connection, got {other:?}"),
        }
    }

    async fn event(rx: &mut mpsc::Receiver<PumpItem>) -> LinkEvent {
        match rx.recv().await {
            Some(PumpItem::Event(event)) => event,
            other => panic!("expected an event, got {other:?}"),
        }
    }

    #[tokio::test(start_paused = true)]
    async fn failed_connects_wait_500_ms_doubling_and_are_not_short_lived() {
        let steps = (0..8).map(|_| transient("refused")).chain([Step::Pending]);
        let (_pump, mut rx) = spawn(steps.collect(), Reconnect::Yes);
        let started = Instant::now();

        let mut delays = Vec::new();
        let mut gaps = Vec::new();
        for _ in 0..8 {
            let (error, retry_in, ever_connected, short_lived) = lost(&mut rx).await;
            assert_eq!(error, "refused");
            assert!(!ever_connected);
            assert_eq!(short_lived, 0);
            delays.push(retry_in.as_millis());
            gaps.push(started.elapsed().as_millis());
        }

        assert_eq!(delays, [500, 1000, 2000, 4000, 8000, 16000, 30000, 30000]);
        assert_eq!(gaps, [0, 500, 1500, 3500, 7500, 15500, 31500, 61500]);
    }

    #[tokio::test(start_paused = true)]
    async fn a_connection_that_ends_early_counts_as_short_lived_and_keeps_the_delay_growing() {
        let mut steps = Vec::new();
        for _ in 0..3 {
            steps.extend([
                Step::Event(CONNACK),
                Step::Wait(Duration::from_secs(1)),
                transient("closed"),
            ]);
        }
        steps.push(Step::Pending);
        let (_pump, mut rx) = spawn(steps, Reconnect::Yes);

        let mut seen = Vec::new();
        for _ in 0..3 {
            assert_eq!(event(&mut rx).await, CONNACK);
            let (_, retry_in, ever_connected, short_lived) = lost(&mut rx).await;
            assert!(ever_connected);
            seen.push((retry_in.as_millis(), short_lived));
        }

        assert_eq!(seen, [(500, 1), (1000, 2), (2000, 3)]);
    }

    #[tokio::test(start_paused = true)]
    async fn a_connection_up_for_30_s_resets_the_delay_and_the_short_lived_count() {
        let steps = vec![
            transient("refused"),
            transient("refused"),
            Step::Event(CONNACK),
            Step::Wait(Duration::from_secs(1)),
            transient("closed"),
            Step::Event(CONNACK),
            Step::Wait(STABLE_AFTER),
            transient("closed"),
            Step::Pending,
        ];
        let (_pump, mut rx) = spawn(steps, Reconnect::Yes);

        assert_eq!(lost(&mut rx).await.1, Duration::from_millis(500));
        assert_eq!(lost(&mut rx).await.1, Duration::from_secs(1));
        assert_eq!(event(&mut rx).await, CONNACK);
        let (_, early_retry, _, early_count) = lost(&mut rx).await;
        assert_eq!(event(&mut rx).await, CONNACK);
        let (_, stable_retry, ever_connected, stable_count) = lost(&mut rx).await;

        assert_eq!((early_retry, early_count), (Duration::from_secs(2), 1));
        assert_eq!(
            (stable_retry, stable_count),
            (Duration::from_millis(500), 0)
        );
        assert!(ever_connected);
    }

    #[tokio::test(start_paused = true)]
    async fn a_tls_error_is_final_before_any_connack_and_retried_after_one() {
        let tls = || Step::Error(LinkError::Tls("TLS failed: untrusted".to_owned()));
        let (_first, mut before) = spawn(vec![tls()], Reconnect::Yes);
        let (_second, mut after) = spawn(
            vec![Step::Event(CONNACK), tls(), Step::Pending],
            Reconnect::Yes,
        );

        let fatal = before.recv().await;
        assert!(
            matches!(&fatal, Some(PumpItem::Fatal(LinkError::Tls(text))) if text == "TLS failed: untrusted"),
            "{fatal:?}"
        );
        assert!(before.recv().await.is_none());
        assert_eq!(event(&mut after).await, CONNACK);
        let (error, _, ever_connected, short_lived) = lost(&mut after).await;
        assert_eq!(error, "TLS failed: untrusted");
        assert!(ever_connected);
        assert_eq!(short_lived, 1);
    }

    #[rstest]
    #[case::refused(LinkError::Refused("refused".to_owned()))]
    #[case::packet_too_large(LinkError::PacketTooLarge { bytes: 9 })]
    #[case::outgoing_too_large(LinkError::OutgoingTooLarge { bytes: 9, max: 8 })]
    #[case::closed(LinkError::Closed)]
    #[tokio::test(start_paused = true)]
    async fn an_error_that_will_not_fix_itself_ends_the_pump(#[case] error: LinkError) {
        let (mut pump, mut rx) = spawn(
            vec![Step::Event(CONNACK), Step::Error(error.clone())],
            Reconnect::Yes,
        );

        assert_eq!(event(&mut rx).await, CONNACK);
        let fatal = rx.recv().await;
        assert!(
            matches!(&fatal, Some(PumpItem::Fatal(got)) if *got == error),
            "{fatal:?}"
        );
        assert!(rx.recv().await.is_none());
        assert_eq!(pump.stopped_unexpectedly().await, PUMP_STOPPED);
    }

    #[tokio::test(start_paused = true)]
    async fn without_reconnect_every_error_is_final() {
        let (_pump, mut rx) = spawn(vec![transient("blip")], Reconnect::No);

        let fatal = rx.recv().await;

        assert!(
            matches!(&fatal, Some(PumpItem::Fatal(LinkError::Transient(text))) if text == "blip"),
            "{fatal:?}"
        );
    }

    #[tokio::test(start_paused = true)]
    async fn a_pump_that_panics_reports_its_panic_text() {
        let (mut pump, mut rx) = spawn(vec![Step::Event(LinkEvent::Other)], Reconnect::Yes);

        assert_eq!(event(&mut rx).await, LinkEvent::Other);
        assert!(rx.recv().await.is_none());
        let text = pump.stopped_unexpectedly().await;

        assert_eq!(
            text,
            "the broker connection task stopped unexpectedly: the scripted link ran out of steps"
        );
    }

    /// Each script is one step long, so a pump that went on after its send failed would ask for
    /// a missing step and panic.
    #[rstest]
    #[case::after_an_event(Step::Event(LinkEvent::Other))]
    #[case::after_a_lost_connection(transient("down"))]
    #[case::after_a_final_error(Step::Error(LinkError::Closed))]
    #[tokio::test(start_paused = true)]
    async fn a_dropped_receiver_ends_the_pump(#[case] step: Step) {
        let (_requests, events) = ScriptedLink::new([step]).split();
        let (tx, rx) = mpsc::channel(PUMP_CAPACITY);
        drop(rx);
        let started = Instant::now();

        pump(events, tx, Reconnect::Yes).await;

        assert_eq!(started.elapsed(), Duration::ZERO);
    }

    #[tokio::test(start_paused = true)]
    async fn shut_down_returns_after_the_connection_is_dropped() {
        let (requests, events) = ScriptedLink::new([Step::Pending]).split();
        let (pump, _rx) = PumpTask::spawn(events, Reconnect::Yes);

        pump.shut_down().await;

        assert!(requests.events_dropped());
    }

    #[tokio::test(start_paused = true)]
    async fn shut_down_after_the_end_was_awaited_returns() {
        let (mut pump, mut rx) = spawn(vec![Step::Error(LinkError::Closed)], Reconnect::Yes);
        while rx.recv().await.is_some() {}
        pump.stopped_unexpectedly().await;

        pump.shut_down().await;
    }

    #[tokio::test(start_paused = true)]
    async fn shut_down_logs_a_pump_that_panicked() {
        let logs = LogCapture::start();
        let (pump, mut rx) = spawn(Vec::new(), Reconnect::Yes);
        while rx.recv().await.is_some() {}

        pump.shut_down().await;

        let panicked = logs.at("WARN", "The broker connection task panicked");
        assert_eq!(panicked.len(), 1, "{panicked:?}");
        assert!(
            panicked[0].contains("the scripted link ran out of steps"),
            "{panicked:?}"
        );
    }

    #[tokio::test(start_paused = true)]
    async fn dropping_the_task_aborts_the_pump() {
        let (requests, events) = ScriptedLink::new(vec![Step::Connect {
            takes: Duration::from_secs(5),
        }])
        .split();
        let (pump, _rx) = PumpTask::spawn(events, Reconnect::Yes);
        tokio::time::sleep(Duration::from_secs(1)).await;

        drop(pump);
        tokio::time::sleep(Duration::from_secs(1)).await;

        assert_eq!(requests.connect_attempts(), 1);
        assert_eq!(requests.abandoned_connects(), 1);
    }
}
