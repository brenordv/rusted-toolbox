//! The production link over rumqttc.

use super::{BrokerLink, IncomingPublish, LinkError, LinkEvent, LinkEvents, LinkRequests, Queued};
use crate::connection::{BrokerTarget, Qos, Topic, TopicFilter};
use rumqttc::mqttbytes::Error as PacketError;
use rumqttc::{
    AsyncClient, ClientError, ConnectReturnCode, ConnectionError, Event, EventLoop, Outgoing,
    Packet, StateError, SubscribeFilter, SubscribeReasonCode,
};

/// Requests the request queue holds: rumqttc's own default.
pub(crate) const REQUEST_CAPACITY: usize = 10;

const UNEXPECTED_CONNACK_CODE: &str = "the broker answered the connection with an unexpected code";
const UNEXPECTED_CONNECT_ANSWER: &str =
    "the broker answered the connection with an unexpected packet";

/// rumqttc's client and event loop as a broker link.
pub(crate) struct RumqttLink {
    requests: RumqttRequests,
    events: RumqttEvents,
}

#[derive(Clone)]
pub(crate) struct RumqttRequests(AsyncClient);

pub(crate) struct RumqttEvents(EventLoop);

impl RumqttLink {
    pub(crate) fn new(target: &BrokerTarget) -> Self {
        let (client, event_loop) = AsyncClient::new(target.to_options(), REQUEST_CAPACITY);
        Self {
            requests: RumqttRequests(client),
            events: RumqttEvents(event_loop),
        }
    }
}

impl BrokerLink for RumqttLink {
    type Requests = RumqttRequests;
    type Events = RumqttEvents;

    fn split(self) -> (Self::Requests, Self::Events) {
        (self.requests, self.events)
    }
}

/// rumqttc's `try_` calls report a full queue, a closed queue, and an invalid topic with one
/// error. The topics that get here are already checked, and a closed queue shows up on the event
/// half first, so the error means a full queue.
fn queued(result: Result<(), ClientError>) -> Queued {
    match result {
        Ok(()) => Queued::Yes,
        Err(_) => Queued::Full,
    }
}

impl LinkRequests for RumqttRequests {
    fn subscribe(&self, filters: &[(TopicFilter, Qos)]) -> Result<Queued, LinkError> {
        let filters = filters
            .iter()
            .map(|(filter, qos)| SubscribeFilter::new(filter.as_str().to_owned(), to_rumqtt(*qos)));
        Ok(queued(self.0.try_subscribe_many(filters)))
    }

    fn publish(
        &self,
        topic: &Topic,
        qos: Qos,
        retain: bool,
        payload: Vec<u8>,
    ) -> Result<Queued, LinkError> {
        Ok(queued(self.0.try_publish(
            topic.as_str(),
            to_rumqtt(qos),
            retain,
            payload,
        )))
    }

    fn disconnect(&self) -> Result<Queued, LinkError> {
        Ok(queued(self.0.try_disconnect()))
    }
}

impl LinkEvents for RumqttEvents {
    async fn next(&mut self) -> Result<LinkEvent, LinkError> {
        match self.0.poll().await {
            Ok(event) => Ok(link_event(event)),
            Err(error) => Err(classify(&error)),
        }
    }
}

fn to_rumqtt(qos: Qos) -> rumqttc::QoS {
    match qos {
        Qos::AtMostOnce => rumqttc::QoS::AtMostOnce,
        Qos::AtLeastOnce => rumqttc::QoS::AtLeastOnce,
        Qos::ExactlyOnce => rumqttc::QoS::ExactlyOnce,
    }
}

fn from_rumqtt(qos: rumqttc::QoS) -> Qos {
    match qos {
        rumqttc::QoS::AtMostOnce => Qos::AtMostOnce,
        rumqttc::QoS::AtLeastOnce => Qos::AtLeastOnce,
        rumqttc::QoS::ExactlyOnce => Qos::ExactlyOnce,
    }
}

fn link_event(event: Event) -> LinkEvent {
    match event {
        Event::Incoming(Packet::ConnAck(connack)) => LinkEvent::ConnAck {
            session_present: connack.session_present,
        },
        Event::Incoming(Packet::SubAck(suback)) => LinkEvent::SubAck {
            granted: suback
                .return_codes
                .into_iter()
                .map(|code| match code {
                    SubscribeReasonCode::Success(qos) => Some(from_rumqtt(qos)),
                    SubscribeReasonCode::Failure => None,
                })
                .collect(),
        },
        Event::Incoming(Packet::Publish(publish)) => LinkEvent::Publish(IncomingPublish {
            topic: publish.topic,
            qos: from_rumqtt(publish.qos),
            retain: publish.retain,
            dup: publish.dup,
            payload: publish.payload.to_vec(),
        }),
        Event::Incoming(Packet::PubAck(_)) => LinkEvent::PubAck,
        Event::Incoming(Packet::PubComp(_)) => LinkEvent::PubComp,
        Event::Outgoing(Outgoing::Publish(_)) => LinkEvent::PublishWritten,
        Event::Outgoing(Outgoing::Disconnect) => LinkEvent::DisconnectWritten,
        Event::Incoming(_) | Event::Outgoing(_) => LinkEvent::Other,
    }
}

/// Sorts a rumqttc error by what the caller should do. The one place rumqttc's error types are
/// matched. The text of each error is rumqttc's `Display`, apart from the answers to a CONNECT,
/// whose own text would print the broker's packet.
pub(crate) fn classify(error: &ConnectionError) -> LinkError {
    match error {
        ConnectionError::ConnectionRefused(code) => match code {
            ConnectReturnCode::ServiceUnavailable => LinkError::Transient(error.to_string()),
            ConnectReturnCode::Success => LinkError::Transient(UNEXPECTED_CONNACK_CODE.to_owned()),
            ConnectReturnCode::RefusedProtocolVersion => {
                LinkError::Refused("the broker refused the protocol version".to_owned())
            }
            ConnectReturnCode::BadClientId => {
                LinkError::Refused("the broker refused the client id".to_owned())
            }
            ConnectReturnCode::BadUserNamePassword => {
                LinkError::Refused("the broker refused the user name or password".to_owned())
            }
            ConnectReturnCode::NotAuthorized => {
                LinkError::Refused("the broker says this client is not authorized".to_owned())
            }
        },
        ConnectionError::Tls(tls) => LinkError::Tls(format!("TLS failed: {tls}")),
        ConnectionError::MqttState(StateError::Deserialization(
            PacketError::PayloadSizeLimitExceeded(bytes),
        )) => LinkError::PacketTooLarge { bytes: *bytes },
        ConnectionError::MqttState(StateError::Deserialization(
            PacketError::OutgoingPacketTooLarge { pkt_size, max },
        )) => LinkError::OutgoingTooLarge {
            bytes: *pkt_size,
            max: *max,
        },
        ConnectionError::RequestsDone => LinkError::Closed,
        ConnectionError::NotConnAck(_) => {
            LinkError::Transient(UNEXPECTED_CONNECT_ANSWER.to_owned())
        }
        ConnectionError::MqttState(_)
        | ConnectionError::Io(_)
        | ConnectionError::NetworkTimeout
        | ConnectionError::FlushTimeout => LinkError::Transient(error.to_string()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::connection::TargetInput;
    use rstest::rstest;
    use rumqttc::{ConnAck, PubAck, PubComp, PubRec, Publish, SubAck, TlsError};
    use std::io;

    fn refused(code: ConnectReturnCode) -> ConnectionError {
        ConnectionError::ConnectionRefused(code)
    }

    #[rstest]
    #[case::bad_credentials(
        ConnectReturnCode::BadUserNamePassword,
        "the broker refused the user name or password"
    )]
    #[case::not_authorized(
        ConnectReturnCode::NotAuthorized,
        "the broker says this client is not authorized"
    )]
    #[case::client_id(ConnectReturnCode::BadClientId, "the broker refused the client id")]
    #[case::protocol(
        ConnectReturnCode::RefusedProtocolVersion,
        "the broker refused the protocol version"
    )]
    fn a_refused_connect_is_final_with_words_for_its_code(
        #[case] code: ConnectReturnCode,
        #[case] text: &str,
    ) {
        assert_eq!(
            classify(&refused(code)),
            LinkError::Refused(text.to_owned())
        );
    }

    #[test]
    fn an_unavailable_broker_is_transient() {
        let error = classify(&refused(ConnectReturnCode::ServiceUnavailable));

        assert!(matches!(error, LinkError::Transient(_)), "{error:?}");
    }

    #[test]
    fn a_success_code_in_a_refusal_is_transient_with_a_fixed_text() {
        assert_eq!(
            classify(&refused(ConnectReturnCode::Success)),
            LinkError::Transient(UNEXPECTED_CONNACK_CODE.to_owned())
        );
    }

    #[test]
    fn a_packet_over_the_incoming_limit_keeps_its_size() {
        let error = ConnectionError::MqttState(StateError::Deserialization(
            PacketError::PayloadSizeLimitExceeded(20_000_000),
        ));

        assert_eq!(
            classify(&error),
            LinkError::PacketTooLarge { bytes: 20_000_000 }
        );
    }

    #[test]
    fn a_packet_over_the_outgoing_limit_keeps_its_size_and_the_limit() {
        let error = ConnectionError::MqttState(StateError::Deserialization(
            PacketError::OutgoingPacketTooLarge {
                pkt_size: 30,
                max: 20,
            },
        ));

        assert_eq!(
            classify(&error),
            LinkError::OutgoingTooLarge { bytes: 30, max: 20 }
        );
    }

    #[rstest]
    #[case::io(ConnectionError::Io(io::Error::other("socket gone")), "socket gone")]
    #[case::network_timeout(ConnectionError::NetworkTimeout, "imeout")]
    #[case::flush_timeout(ConnectionError::FlushTimeout, "imeout")]
    #[case::other_state(ConnectionError::MqttState(StateError::AwaitPingResp), "ping")]
    fn network_and_state_errors_are_transient_with_rumqttc_text(
        #[case] error: ConnectionError,
        #[case] part: &str,
    ) {
        match classify(&error) {
            LinkError::Transient(text) => assert!(text.contains(part), "{text}"),
            other => panic!("expected a transient error, got {other:?}"),
        }
    }

    #[test]
    fn a_closed_request_queue_is_closed() {
        assert_eq!(classify(&ConnectionError::RequestsDone), LinkError::Closed);
    }

    #[test]
    fn a_tls_error_is_its_own_kind() {
        let error = ConnectionError::Tls(TlsError::Io(io::Error::other("handshake cut")));

        assert_eq!(
            classify(&error),
            LinkError::Tls("TLS failed: I/O: handshake cut".to_owned())
        );
    }

    #[test]
    fn a_packet_that_is_not_a_connack_gives_a_fixed_text_without_its_content() {
        let packet = Packet::Publish(Publish::new(
            "marker/topic",
            rumqttc::QoS::AtMostOnce,
            "marker-payload",
        ));

        let error = classify(&ConnectionError::NotConnAck(packet));

        assert_eq!(
            error,
            LinkError::Transient(UNEXPECTED_CONNECT_ANSWER.to_owned())
        );
        assert!(!error.to_string().contains("marker"));
    }

    #[test]
    fn incoming_packets_become_link_events() {
        let connack = Event::Incoming(Packet::ConnAck(ConnAck::new(
            ConnectReturnCode::Success,
            true,
        )));
        let suback = Event::Incoming(Packet::SubAck(SubAck::new(
            1,
            vec![
                SubscribeReasonCode::Success(rumqttc::QoS::ExactlyOnce),
                SubscribeReasonCode::Failure,
                SubscribeReasonCode::Success(rumqttc::QoS::AtMostOnce),
            ],
        )));
        let mut publish = Publish::new("a/b", rumqttc::QoS::AtLeastOnce, "body");
        publish.retain = true;
        publish.dup = true;
        publish.pkid = 7;

        assert_eq!(
            link_event(connack),
            LinkEvent::ConnAck {
                session_present: true
            }
        );
        assert_eq!(
            link_event(suback),
            LinkEvent::SubAck {
                granted: vec![Some(Qos::ExactlyOnce), None, Some(Qos::AtMostOnce)]
            }
        );
        assert_eq!(
            link_event(Event::Incoming(Packet::Publish(publish))),
            LinkEvent::Publish(IncomingPublish {
                topic: "a/b".to_owned(),
                qos: Qos::AtLeastOnce,
                retain: true,
                dup: true,
                payload: b"body".to_vec(),
            })
        );
        assert_eq!(
            link_event(Event::Incoming(Packet::PubAck(PubAck::new(1)))),
            LinkEvent::PubAck
        );
        assert_eq!(
            link_event(Event::Incoming(Packet::PubComp(PubComp::new(1)))),
            LinkEvent::PubComp
        );
        assert_eq!(
            link_event(Event::Incoming(Packet::PubRec(PubRec::new(1)))),
            LinkEvent::Other
        );
        assert_eq!(
            link_event(Event::Incoming(Packet::PingResp)),
            LinkEvent::Other
        );
    }

    #[test]
    fn outgoing_notices_become_link_events() {
        assert_eq!(
            link_event(Event::Outgoing(Outgoing::Publish(3))),
            LinkEvent::PublishWritten
        );
        assert_eq!(
            link_event(Event::Outgoing(Outgoing::Disconnect)),
            LinkEvent::DisconnectWritten
        );
        assert_eq!(
            link_event(Event::Outgoing(Outgoing::Subscribe(1))),
            LinkEvent::Other
        );
        assert_eq!(
            link_event(Event::Outgoing(Outgoing::PingReq)),
            LinkEvent::Other
        );
    }

    #[rstest]
    #[case(Qos::AtMostOnce)]
    #[case(Qos::AtLeastOnce)]
    #[case(Qos::ExactlyOnce)]
    fn qos_maps_to_rumqttc_and_back(#[case] qos: Qos) {
        assert_eq!(from_rumqtt(to_rumqtt(qos)), qos);
    }

    #[tokio::test]
    async fn requests_queue_until_the_queue_is_full() {
        let target = BrokerTarget::resolve(TargetInput::default()).await.unwrap();
        let (requests, _events) = RumqttLink::new(&target).split();
        let filters = [(TopicFilter::parse("a/#").unwrap(), Qos::AtMostOnce)];
        let topic = Topic::parse("a/b").unwrap();

        assert_eq!(requests.subscribe(&filters), Ok(Queued::Yes));
        assert_eq!(
            requests.publish(&topic, Qos::AtLeastOnce, false, b"x".to_vec()),
            Ok(Queued::Yes)
        );
        assert_eq!(requests.disconnect(), Ok(Queued::Yes));
        for _ in 3..REQUEST_CAPACITY {
            assert_eq!(requests.disconnect(), Ok(Queued::Yes));
        }
        assert_eq!(requests.subscribe(&filters), Ok(Queued::Full));
        assert_eq!(
            requests.publish(&topic, Qos::AtMostOnce, false, Vec::new()),
            Ok(Queued::Full)
        );
        assert_eq!(requests.disconnect(), Ok(Queued::Full));
    }
}
