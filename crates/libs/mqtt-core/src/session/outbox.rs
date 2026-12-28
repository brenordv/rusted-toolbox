//! The session's side of the events channel: view events within the byte budget, control events
//! through the reserve, and the queue of control events that found no room.

use super::pending::{Control, PendingControl};
use super::{CONTROL_RESERVE, SessionEvent, VIEW_BYTE_BUDGET, ViewDelivery, ViewPermit};
use crate::models::MqttMessage;
use std::future::Future;
use std::sync::Arc;
use tokio::sync::Semaphore;
use tokio::sync::mpsc::{self, OwnedPermit, error::TrySendError};

/// The bytes a `Message` event holds: the topic, the body, and the raw payload.
pub(super) fn view_bytes(message: &MqttMessage) -> usize {
    let raw = message.raw_payload.as_ref().map_or(0, String::len);
    message
        .topic
        .len()
        .saturating_add(message.body.len())
        .saturating_add(raw)
}

/// The permits an event of `bytes` takes: its size, at most the whole budget.
pub(super) fn permit_size(bytes: usize) -> u32 {
    u32::try_from(bytes.min(VIEW_BYTE_BUDGET)).unwrap_or(u32::MAX)
}

/// What became of a view event that was not allowed to wait.
#[derive(Debug, PartialEq, Eq)]
pub(super) enum Shown {
    Sent,
    /// No room: the consumer never sees it.
    Dropped,
    /// The consumer is gone.
    Closed,
}

/// Room for one event in the channel, and the event's share of the byte budget.
pub(super) struct Room {
    pub(super) permit: ViewPermit,
    pub(super) slot: OwnedPermit<SessionEvent>,
}

pub(super) struct Outbox {
    events: mpsc::Sender<SessionEvent>,
    /// False once the consumer dropped its receiver. Nothing is sent or queued after that.
    open: bool,
    view: ViewDelivery,
    budget: Arc<Semaphore>,
    pending: PendingControl,
}

impl Outbox {
    pub(super) fn new(events: mpsc::Sender<SessionEvent>, view: ViewDelivery) -> Self {
        Self {
            events,
            open: true,
            view,
            budget: Arc::new(Semaphore::new(VIEW_BYTE_BUDGET)),
            pending: PendingControl::default(),
        }
    }

    pub(super) fn is_open(&self) -> bool {
        self.open
    }

    pub(super) fn view_delivery(&self) -> ViewDelivery {
        self.view
    }

    /// Stops all sending: the consumer is gone.
    pub(super) fn close(&mut self) {
        self.open = false;
        self.pending.clear();
    }

    /// Sends the waiting control events, from the head, while the channel has room.
    pub(super) fn flush(&mut self) {
        while let Some(control) = self.pending.pop_front() {
            match self.events.try_reserve() {
                Ok(slot) => slot.send(control.into_event()),
                Err(TrySendError::Full(())) => {
                    self.pending.push_front(control);
                    return;
                }
                Err(TrySendError::Closed(())) => {
                    self.open = false;
                    self.pending.clear();
                    return;
                }
            }
        }
    }

    /// Sends a control event without waiting. While earlier ones wait, or when the channel is
    /// full, it is folded into the waiting queue, so it never overtakes them.
    pub(super) fn control(&mut self, control: Control) {
        if !self.open {
            return;
        }
        if !self.pending.is_empty() {
            self.pending.fold(control);
            return;
        }
        match self.events.try_reserve() {
            Ok(slot) => slot.send(control.into_event()),
            Err(TrySendError::Full(())) => self.pending.fold(control),
            Err(TrySendError::Closed(())) => self.open = false,
        }
    }

    /// Sends a view event of `bytes` without waiting. It goes out only when no control event
    /// waits, the byte budget has room, and the channel has a slot: in the lossy view a slot
    /// outside the control reserve.
    pub(super) fn view(
        &mut self,
        bytes: usize,
        build: impl FnOnce(ViewPermit) -> SessionEvent,
    ) -> Shown {
        if !self.open {
            return Shown::Closed;
        }
        if !self.pending.is_empty() {
            return Shown::Dropped;
        }
        let reserve = match self.view {
            ViewDelivery::Lossy => CONTROL_RESERVE,
            ViewDelivery::Lossless => 0,
        };
        if self.events.capacity() <= reserve {
            return Shown::Dropped;
        }
        let Ok(permit) = Arc::clone(&self.budget).try_acquire_many_owned(permit_size(bytes)) else {
            return Shown::Dropped;
        };
        match self.events.try_reserve() {
            Ok(slot) => {
                slot.send(build(ViewPermit(Some(permit))));
                Shown::Sent
            }
            Err(TrySendError::Full(())) => Shown::Dropped,
            Err(TrySendError::Closed(())) => {
                self.open = false;
                self.pending.clear();
                Shown::Closed
            }
        }
    }

    /// Waits for room for one event: its share of the byte budget when it is a view event of
    /// `view_bytes`, then a channel slot. `None` means the consumer is gone. Dropping the future
    /// gives back whatever it had taken.
    pub(super) fn room(
        &self,
        view_bytes: Option<usize>,
    ) -> impl Future<Output = Option<Room>> + Send + 'static {
        let budget = Arc::clone(&self.budget);
        let events = self.events.clone();
        async move {
            let permit = match view_bytes {
                Some(bytes) => Some(budget.acquire_many_owned(permit_size(bytes)).await.ok()?),
                None => None,
            };
            let slot = events.reserve_owned().await.ok()?;
            Some(Room {
                permit: ViewPermit(permit),
                slot,
            })
        }
    }

    #[cfg(test)]
    pub(super) fn waiting(&self) -> usize {
        self.pending.len()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::connection::Qos;
    use crate::models::PayloadKind;
    use crate::session::{EVENT_CHANNEL_CAPACITY, SkipReason};
    use chrono::Utc;
    use std::time::Duration;

    const MIB: usize = 1024 * 1024;

    fn outbox(view: ViewDelivery, capacity: usize) -> (Outbox, mpsc::Receiver<SessionEvent>) {
        let (tx, rx) = mpsc::channel(capacity);
        (Outbox::new(tx, view), rx)
    }

    fn skipped(permit: ViewPermit) -> SessionEvent {
        SessionEvent::Skipped {
            topic: "t".to_owned(),
            reason: SkipReason::Filtered,
            permit,
        }
    }

    fn connected() -> Control {
        Control::Connected {
            reconnect: false,
            attempts: 0,
        }
    }

    fn lost() -> Control {
        Control::ConnectionLost {
            error: "down".to_owned(),
            retry_in: Duration::from_millis(500),
            ever_connected: true,
        }
    }

    #[test]
    fn a_lossy_payload_is_sized_by_its_topic_body_and_raw_payload() {
        let message = MqttMessage {
            sequence: 1,
            topic: "t".repeat(60 * 1024),
            qos: Qos::AtMostOnce,
            retain: false,
            duplicate: false,
            received_at: Utc::now(),
            body: "\u{fffd}".repeat(MIB),
            payload_kind: PayloadKind::LossyUtf8,
            payload_bytes: MIB,
            raw_payload: Some("A".repeat(1_398_104)),
        };

        assert_eq!(view_bytes(&message), 60 * 1024 + 3 * MIB + 1_398_104);
    }

    #[test]
    fn no_size_breaks_the_permit_conversion() {
        assert_eq!(permit_size(0), 0);
        assert_eq!(permit_size(MIB), 1_048_576);
        assert_eq!(permit_size(VIEW_BYTE_BUDGET), 67_108_864);
        assert_eq!(permit_size(VIEW_BYTE_BUDGET + 1), 67_108_864);
        assert_eq!(permit_size(usize::MAX), 67_108_864);
    }

    #[test]
    fn the_lossy_view_stops_at_the_control_reserve_and_controls_still_pass() {
        let (mut outbox, mut rx) = outbox(ViewDelivery::Lossy, EVENT_CHANNEL_CAPACITY);

        let sent = (0..EVENT_CHANNEL_CAPACITY)
            .filter(|_| outbox.view(1, skipped) == Shown::Sent)
            .count();
        outbox.control(lost());
        outbox.control(connected());

        assert_eq!(sent, EVENT_CHANNEL_CAPACITY - CONTROL_RESERVE);
        assert_eq!(outbox.waiting(), 0);
        let mut received = Vec::new();
        while let Ok(event) = rx.try_recv() {
            received.push(event);
        }
        assert_eq!(received.len(), sent + 2);
        assert!(matches!(
            received[sent],
            SessionEvent::ConnectionLost { .. }
        ));
        assert!(matches!(received[sent + 1], SessionEvent::Connected { .. }));
    }

    #[test]
    fn the_lossless_view_without_waiting_uses_every_slot() {
        let (mut outbox, _rx) = outbox(ViewDelivery::Lossless, 4);

        let shown: Vec<Shown> = (0..5).map(|_| outbox.view(1, skipped)).collect();

        assert_eq!(
            shown,
            [
                Shown::Sent,
                Shown::Sent,
                Shown::Sent,
                Shown::Sent,
                Shown::Dropped
            ]
        );
    }

    #[test]
    fn the_byte_budget_refuses_an_event_until_the_consumer_drops_one() {
        let (mut outbox, mut rx) = outbox(ViewDelivery::Lossy, EVENT_CHANNEL_CAPACITY);

        assert_eq!(outbox.view(40 * MIB, skipped), Shown::Sent);
        assert_eq!(outbox.view(40 * MIB, skipped), Shown::Dropped);
        assert_eq!(outbox.view(24 * MIB, skipped), Shown::Sent);
        assert_eq!(outbox.view(1, skipped), Shown::Dropped);
        let delivered = rx.try_recv().unwrap();
        assert_eq!(outbox.view(40 * MIB, skipped), Shown::Dropped);
        drop(delivered);

        assert_eq!(outbox.view(40 * MIB, skipped), Shown::Sent);
    }

    #[test]
    fn an_event_over_the_budget_passes_only_when_nothing_else_is_queued() {
        let (mut outbox, mut rx) = outbox(ViewDelivery::Lossy, EVENT_CHANNEL_CAPACITY);

        assert_eq!(outbox.view(1, skipped), Shown::Sent);
        assert_eq!(outbox.view(VIEW_BYTE_BUDGET + 1, skipped), Shown::Dropped);
        drop(rx.try_recv().unwrap());

        assert_eq!(outbox.view(VIEW_BYTE_BUDGET + 1, skipped), Shown::Sent);
    }

    #[tokio::test(start_paused = true)]
    async fn waiting_for_room_takes_the_budget_then_a_slot() {
        let (mut outbox, mut rx) = outbox(ViewDelivery::Lossless, 1);
        assert_eq!(outbox.view(VIEW_BYTE_BUDGET, skipped), Shown::Sent);

        let waiting = tokio::time::timeout(Duration::from_secs(5), outbox.room(Some(1))).await;
        let held = rx.recv().await.unwrap();
        let still_waiting =
            tokio::time::timeout(Duration::from_secs(5), outbox.room(Some(1))).await;
        drop(held);
        let room = outbox.room(Some(1)).await.unwrap();
        room.slot.send(skipped(room.permit));

        assert!(waiting.is_err());
        assert!(still_waiting.is_err());
        assert!(matches!(
            rx.recv().await,
            Some(SessionEvent::Skipped { .. })
        ));
    }

    #[tokio::test(start_paused = true)]
    async fn room_for_a_control_event_needs_no_budget() {
        let (mut outbox, _rx) = outbox(ViewDelivery::Lossless, 2);
        assert_eq!(outbox.view(VIEW_BYTE_BUDGET, skipped), Shown::Sent);

        let room = outbox.room(None).await;

        assert!(room.is_some());
    }

    #[tokio::test(start_paused = true)]
    async fn a_dropped_receiver_ends_the_wait_for_room() {
        let (outbox, rx) = outbox(ViewDelivery::Lossless, 1);
        drop(rx);

        assert!(outbox.room(Some(1)).await.is_none());
        assert!(outbox.room(None).await.is_none());
    }

    #[test]
    fn a_control_event_that_finds_no_room_waits_and_holds_back_view_events() {
        let (mut outbox, mut rx) = outbox(ViewDelivery::Lossless, 1);
        outbox.control(connected());

        outbox.control(lost());
        outbox.control(connected());
        let view = outbox.view(1, skipped);
        outbox.flush();

        assert_eq!(outbox.waiting(), 2);
        assert_eq!(view, Shown::Dropped);
        assert!(matches!(rx.try_recv(), Ok(SessionEvent::Connected { .. })));
        outbox.flush();
        assert_eq!(outbox.waiting(), 1);
        assert!(matches!(
            rx.try_recv(),
            Ok(SessionEvent::ConnectionLost { .. })
        ));
        outbox.flush();
        assert_eq!(outbox.waiting(), 0);
        assert!(matches!(rx.try_recv(), Ok(SessionEvent::Connected { .. })));
        assert_eq!(outbox.view(1, skipped), Shown::Sent);
    }

    #[test]
    fn a_dropped_receiver_stops_every_kind_of_send() {
        let (mut on_control, rx) = outbox(ViewDelivery::Lossy, 4);
        drop(rx);
        on_control.control(connected());

        let (mut on_view, rx) = outbox(ViewDelivery::Lossless, 4);
        drop(rx);
        let view = on_view.view(1, skipped);

        let (mut on_flush, rx) = outbox(ViewDelivery::Lossy, 1);
        on_flush.control(connected());
        on_flush.control(lost());
        drop(rx);
        on_flush.flush();

        assert!(!on_control.is_open());
        on_control.control(lost());
        assert_eq!(on_control.waiting(), 0);
        assert_eq!(view, Shown::Closed);
        assert_eq!(on_view.view(1, skipped), Shown::Closed);
        assert!(!on_flush.is_open());
        assert_eq!(on_flush.waiting(), 0);
    }

    #[test]
    fn close_drops_the_waiting_events() {
        let (mut outbox, _rx) = outbox(ViewDelivery::Lossy, 1);
        outbox.control(connected());
        outbox.control(lost());

        outbox.close();

        assert_eq!(outbox.waiting(), 0);
        assert!(!outbox.is_open());
        assert_eq!(outbox.view_delivery(), ViewDelivery::Lossy);
    }
}
