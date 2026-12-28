//! The lossy and the lossless view, and a consumer that reads late or goes away.

use super::*;
use crate::link::PUMP_CAPACITY;
use std::ops::RangeInclusive;
use tokio::time::Instant;

fn messages(count: usize) -> impl Iterator<Item = Step> {
    (0..count).map(|index| message("a/1", &format!("message {index}")))
}

/// Free slots of the events channel outside the control reserve.
const VIEW_SLOTS: usize = EVENT_CHANNEL_CAPACITY - CONTROL_RESERVE;

/// Messages stored when the lossless view waits for room: the ones that fit beside `Connected`
/// and `Subscribed`, the one that waits, and what came after it in its batch.
const STORED_AT_A_FULL_VIEW: RangeInclusive<usize> =
    EVENT_CHANNEL_CAPACITY - 1..=EVENT_CHANNEL_CAPACITY - 1 + PUMP_CAPACITY;

#[tokio::test(start_paused = true)]
async fn the_lossy_view_drops_past_the_reserve_and_control_events_still_arrive() {
    let mut steps = vec![connack(), suback(1)];
    steps.extend(messages(1000));
    steps.extend([
        transient("reset"),
        connack(),
        suback(1),
        Step::Event(LinkEvent::Other),
        message("a/1", "after the ping"),
        Step::Pending,
    ]);
    let mut session = Setup::new(steps).lossy().start().await;

    sleep_ms(5000).await;
    let stored = session.sink.count();
    let dropped = session.stats.borrow().ui_dropped;
    let events = session.queued();

    let shown = VIEW_SLOTS - 2;
    assert_eq!(events.len(), VIEW_SLOTS + 3);
    assert!(
        events[2..VIEW_SLOTS]
            .iter()
            .all(|event| matches!(event, SessionEvent::Message { .. }))
    );
    assert_eq!(
        names(&events[VIEW_SLOTS..]),
        ["ConnectionLost", "Connected", "Subscribed"]
    );
    assert_eq!(stored, 1001);
    assert_eq!(dropped, u64::try_from(1001 - shown).unwrap());
}

#[tokio::test(start_paused = true)]
async fn the_lossless_view_waits_for_its_consumer_and_delivers_everything_in_order() {
    let mut steps = vec![connack(), suback(1)];
    steps.extend(messages(2000));
    steps.extend([
        transient("reset"),
        connack(),
        suback(1),
        message("a/1", "the last one"),
        Step::Pending,
    ]);
    let mut session = Setup::new(steps).start().await;

    sleep_ms(10_000).await;
    let stored_while_waiting = session.sink.count();
    let events = session.take(2006).await;
    session.stop().await;
    let summary = session.summary().await;

    assert!(
        STORED_AT_A_FULL_VIEW.contains(&stored_while_waiting),
        "{stored_while_waiting}"
    );
    let sequences: Vec<i64> = events[2..2002].iter().map(sequence_of).collect();
    assert_eq!(sequences, (1..=2000).collect::<Vec<i64>>());
    assert_eq!(
        names(&events[2002..]),
        ["ConnectionLost", "Connected", "Subscribed", "Message"]
    );
    assert!(matches!(
        events[2003],
        SessionEvent::Connected {
            reconnect: true,
            attempts: 1
        }
    ));
    assert_eq!(summary.stats.ui_dropped, 0);
    assert_eq!(summary.stats.stored, 2001);
}

#[tokio::test(start_paused = true)]
async fn a_view_permit_covers_the_topic_the_replaced_body_and_the_raw_payload() {
    const MIB: usize = 1024 * 1024;
    let topic = format!("a/{}", "t".repeat(60 * 1024 - 2));
    let publish = IncomingPublish {
        topic: topic.clone(),
        qos: Qos::AtMostOnce,
        retain: false,
        dup: false,
        payload: vec![0xff; MIB],
    };
    let mut session = Setup::new(vec![
        connack(),
        suback(1),
        Step::Event(LinkEvent::Publish(publish)),
        Step::Pending,
    ])
    .lossy()
    .start()
    .await;

    let events = session.take(3).await;

    let SessionEvent::Message { message, permit } = &events[2] else {
        panic!("expected a message, got {:?}", events[2]);
    };
    let raw = message.raw_payload.as_ref().unwrap().len();
    assert_eq!(message.body.len(), 3 * MIB);
    assert_eq!(raw, 1_398_104);
    assert_eq!(permit.held_bytes(), 60 * 1024 + 3 * MIB + raw);
}

/// Fills the events channel of a lossy session whose consumer does not read: the view slots
/// with the first connection and messages, then the control reserve with reconnects. Every
/// connection lasts long enough to count as stable. The steps end in a lost connection.
fn fill_the_channel() -> Vec<Step> {
    let mut steps = vec![connack(), suback(1)];
    steps.extend(messages(VIEW_SLOTS - 2));
    for _ in 0..21 {
        steps.extend([
            Step::Wait(STABLE_AFTER),
            transient("reset"),
            connack(),
            suback(1),
        ]);
    }
    steps.extend([
        Step::Wait(STABLE_AFTER),
        transient("the channel is full now"),
    ]);
    steps
}

async fn drain(session: &mut Running) -> Vec<SessionEvent> {
    let filled = session.queued();
    assert_eq!(filled.len(), EVENT_CHANNEL_CAPACITY);
    sleep_ms(1500).await;
    session.queued()
}

#[tokio::test(start_paused = true)]
async fn ten_cycles_with_a_full_channel_fold_to_lost_connected_subscribed() {
    let mut steps = fill_the_channel();
    for cycle in 1..=10 {
        steps.extend([
            connack(),
            suback(1),
            Step::Wait(STABLE_AFTER),
            transient(&format!("loss {cycle}")),
        ]);
    }
    steps.extend([connack(), suback(1), Step::Pending]);
    let mut session = Setup::new(steps).lossy().start().await;

    sleep_ms(3_600_000).await;
    let folded = drain(&mut session).await;

    assert_eq!(
        names(&folded),
        ["ConnectionLost", "Connected", "Subscribed"]
    );
    assert!(matches!(
        &folded[0],
        SessionEvent::ConnectionLost { error, .. } if error == "loss 10"
    ));
    assert!(matches!(
        folded[1],
        SessionEvent::Connected {
            reconnect: true,
            attempts: 11
        }
    ));
}

#[tokio::test(start_paused = true)]
async fn a_loss_after_the_folded_cycles_arrives_last() {
    let mut steps = fill_the_channel();
    steps.extend([
        connack(),
        suback(1),
        Step::Wait(STABLE_AFTER),
        transient("the last loss"),
        Step::Pending,
    ]);
    let mut session = Setup::new(steps).lossy().start().await;

    sleep_ms(3_600_000).await;
    let folded = drain(&mut session).await;

    assert_eq!(
        names(&folded),
        ["Connected", "Subscribed", "ConnectionLost"]
    );
    assert!(matches!(
        &folded[2],
        SessionEvent::ConnectionLost { error, .. } if error == "the last loss"
    ));
}

#[tokio::test(start_paused = true)]
async fn a_connack_with_no_suback_yet_drops_the_folded_subscribed() {
    let mut steps = fill_the_channel();
    steps.extend([
        connack(),
        suback(1),
        Step::Wait(STABLE_AFTER),
        transient("the last loss"),
        connack(),
        message("a/1", "held back"),
        Step::Pending,
    ]);
    let mut session = Setup::new(steps).lossy().start().await;

    sleep_ms(3_600_000).await;
    let dropped = session.stats.borrow().ui_dropped;
    let folded = drain(&mut session).await;

    assert_eq!(names(&folded), ["ConnectionLost", "Connected"]);
    assert!(matches!(
        folded[1],
        SessionEvent::Connected {
            reconnect: true,
            attempts: 2
        }
    ));
    assert_eq!(dropped, 1);
}

#[tokio::test(start_paused = true)]
async fn a_stop_is_seen_while_the_lossless_view_waits_and_the_rest_is_not_awaited() {
    let mut steps = vec![connack(), suback(1)];
    steps.extend(messages(2000));
    steps.push(Step::Pending);
    let session = Setup::new(steps).start().await;
    let Running {
        commands,
        mut events,
        run,
        ..
    } = session;
    sleep_ms(100).await;

    events.recv().await.unwrap();
    let started = Instant::now();
    commands.send(SessionCommand::Stop).await.unwrap();
    let summary = run.await.unwrap().unwrap();
    let mut delivered = 1;
    while events.recv().await.is_some() {
        delivered += 1;
    }

    assert_eq!(summary.end, SessionEnd::Stopped);
    assert_eq!(started.elapsed(), STOP_GRACE);
    assert_eq!(summary.stats.stored, 2000);
    assert!(summary.stats.ui_dropped > 0);
    assert_eq!(
        u64::try_from(delivered).unwrap() + summary.stats.ui_dropped,
        2002
    );
}

#[tokio::test(start_paused = true)]
async fn a_consumer_that_goes_away_stops_the_events_and_storing_goes_on() {
    let session = Setup::new(vec![
        connack(),
        suback(1),
        message("a/1", "one"),
        wait_ms(1000),
        message("a/1", "two"),
        transient("reset"),
        connack(),
        suback(1),
        message("a/1", "three"),
        Step::Pending,
    ])
    .lossy()
    .start()
    .await;
    let Running {
        commands,
        mut events,
        run,
        sink,
        ..
    } = session;
    for _ in 0..3 {
        events.recv().await.unwrap();
    }

    drop(events);
    sleep_ms(5000).await;
    let stored = sink.count();
    commands.send(SessionCommand::Stop).await.unwrap();
    let summary = run.await.unwrap().unwrap();

    assert_eq!(stored, 3);
    assert_eq!(summary.end, SessionEnd::Stopped);
    assert_eq!(summary.connections, 2);
    assert_eq!(summary.stats.ui_dropped, 0);
}

#[tokio::test(start_paused = true)]
async fn a_consumer_that_goes_away_ends_the_lossless_wait() {
    let mut steps = vec![connack(), suback(1)];
    steps.extend(messages(2000));
    steps.push(Step::Pending);
    let session = Setup::new(steps).start().await;
    let Running {
        commands,
        events,
        run,
        sink,
        ..
    } = session;
    sleep_ms(100).await;
    let stored_while_waiting = sink.count();

    drop(events);
    sleep_ms(100).await;
    let stored = sink.count();
    commands.send(SessionCommand::Stop).await.unwrap();
    let summary = run.await.unwrap().unwrap();

    assert!(
        STORED_AT_A_FULL_VIEW.contains(&stored_while_waiting),
        "{stored_while_waiting}"
    );
    assert_eq!(stored, 2000);
    assert_eq!(summary.end, SessionEnd::Stopped);
}
