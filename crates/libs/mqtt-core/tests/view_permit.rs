//! A view event can be built outside the crate, with a permit that holds nothing.

use chrono::Utc;
use mqtt_core::connection::Qos;
use mqtt_core::models::{MqttMessage, PayloadKind};
use mqtt_core::session::{SessionEvent, SkipReason, ViewPermit};

#[test]
fn an_empty_permit_builds_a_message_event_and_holds_nothing() {
    let message = MqttMessage {
        sequence: 7,
        topic: "a/b".to_owned(),
        qos: Qos::AtMostOnce,
        retain: false,
        duplicate: false,
        received_at: Utc::now(),
        body: "hello".to_owned(),
        payload_kind: PayloadKind::Utf8,
        payload_bytes: 5,
        raw_payload: None,
    };

    let shown = SessionEvent::Message {
        message: Box::new(message),
        permit: ViewPermit::none(),
    };
    let skipped = SessionEvent::Skipped {
        topic: "a/b".to_owned(),
        reason: SkipReason::Filtered,
        permit: ViewPermit::none(),
    };

    let SessionEvent::Message { message, permit } = &shown else {
        panic!("expected a message, got {shown:?}");
    };
    assert_eq!(message.sequence, 7);
    assert_eq!(permit.held_bytes(), 0);
    assert!(matches!(
        &skipped,
        SessionEvent::Skipped { permit, .. } if permit.held_bytes() == 0
    ));
    drop(shown);
    drop(skipped);
}
