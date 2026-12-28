//! A broker link that plays a script, for tests and demos with no broker.

use super::{BrokerLink, LinkError, LinkEvent, LinkEvents, LinkRequests, Queued};
use crate::connection::{Qos, Topic, TopicFilter};
use std::collections::VecDeque;
use std::fmt;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::Duration;

/// One thing the event half does when it is asked for the next event.
#[derive(Clone, Debug)]
pub enum Step {
    /// Returns the event.
    Event(LinkEvent),
    /// Returns the error.
    Error(LinkError),
    /// Waits, then goes on to the step after it.
    Wait(Duration),
    /// A connect attempt that takes this long and ends in a CONNACK. A call dropped while it
    /// waits is recorded as an abandoned connect, and the next call starts the attempt again.
    Connect { takes: Duration },
    /// Never returns.
    Pending,
}

/// The kind of a request, for [`ScriptedRequests::answer_full`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Request {
    Subscribe,
    Publish,
    Disconnect,
}

/// One recorded publication. `Debug` shows lengths only.
#[derive(Clone, PartialEq, Eq)]
pub struct Published {
    pub topic: String,
    pub qos: Qos,
    pub retain: bool,
    pub payload: Vec<u8>,
}

impl fmt::Debug for Published {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Published")
            .field("qos", &self.qos)
            .field("retain", &self.retain)
            .field("topic_bytes", &self.topic.len())
            .field("payload_bytes", &self.payload.len())
            .finish()
    }
}

#[derive(Default)]
struct Record {
    subscribes: Vec<Vec<(String, Qos)>>,
    publishes: Vec<Published>,
    disconnects: usize,
    calls: [usize; 3],
    full: [usize; 3],
    failure: Option<LinkError>,
    connect_attempts: usize,
    abandoned_connects: usize,
    events_dropped: bool,
}

fn slot(request: Request) -> usize {
    match request {
        Request::Subscribe => 0,
        Request::Publish => 1,
        Request::Disconnect => 2,
    }
}

/// A link whose event half plays `steps` in order. Asking for an event past the last step
/// panics, so a script that is too short fails its test loudly.
pub struct ScriptedLink {
    requests: ScriptedRequests,
    events: ScriptedEvents,
}

impl ScriptedLink {
    pub fn new(steps: impl IntoIterator<Item = Step>) -> Self {
        let requests = ScriptedRequests {
            record: Arc::new(Mutex::new(Record::default())),
        };
        let events = ScriptedEvents {
            steps: steps.into_iter().collect(),
            requests: requests.clone(),
        };
        Self { requests, events }
    }

    /// The request half, to set its answers and read its record while the link is in use.
    pub fn handle(&self) -> ScriptedRequests {
        self.requests.clone()
    }
}

impl BrokerLink for ScriptedLink {
    type Requests = ScriptedRequests;
    type Events = ScriptedEvents;

    fn split(self) -> (Self::Requests, Self::Events) {
        (self.requests, self.events)
    }
}

/// The request half: records every request it takes.
#[derive(Clone)]
pub struct ScriptedRequests {
    record: Arc<Mutex<Record>>,
}

impl ScriptedRequests {
    fn record(&self) -> MutexGuard<'_, Record> {
        self.record.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Counts the call and decides its answer; `None` means the request is taken.
    fn answer(&self, request: Request) -> Option<Result<Queued, LinkError>> {
        let mut record = self.record();
        let slot = slot(request);
        record.calls[slot] += 1;
        if let Some(error) = &record.failure {
            return Some(Err(error.clone()));
        }
        if record.full[slot] > 0 {
            record.full[slot] -= 1;
            return Some(Ok(Queued::Full));
        }
        None
    }

    /// Makes the next `times` requests of this kind answer [`Queued::Full`] and go unrecorded.
    pub fn answer_full(&self, request: Request, times: usize) {
        self.record().full[slot(request)] = times;
    }

    /// Makes every later request fail with `error`.
    pub fn fail_with(&self, error: LinkError) {
        self.record().failure = Some(error);
    }

    /// The filters of every SUBSCRIBE taken, in order.
    pub fn subscribes(&self) -> Vec<Vec<(String, Qos)>> {
        self.record().subscribes.clone()
    }

    /// Every publication taken, in order.
    pub fn publishes(&self) -> Vec<Published> {
        self.record().publishes.clone()
    }

    /// How many publications were taken.
    pub fn publish_count(&self) -> usize {
        self.record().publishes.len()
    }

    /// How many DISCONNECTs were taken.
    pub fn disconnects(&self) -> usize {
        self.record().disconnects
    }

    /// How many requests of this kind were made, whatever their answer.
    pub fn calls(&self, request: Request) -> usize {
        self.record().calls[slot(request)]
    }

    /// How many [`Step::Connect`] attempts started.
    pub fn connect_attempts(&self) -> usize {
        self.record().connect_attempts
    }

    /// How many [`Step::Connect`] attempts were dropped before their CONNACK.
    pub fn abandoned_connects(&self) -> usize {
        self.record().abandoned_connects
    }

    /// Whether the event half was dropped, which closes a real connection.
    pub fn events_dropped(&self) -> bool {
        self.record().events_dropped
    }
}

impl LinkRequests for ScriptedRequests {
    fn subscribe(&self, filters: &[(TopicFilter, Qos)]) -> Result<Queued, LinkError> {
        if let Some(answer) = self.answer(Request::Subscribe) {
            return answer;
        }
        let filters = filters
            .iter()
            .map(|(filter, qos)| (filter.as_str().to_owned(), *qos))
            .collect();
        self.record().subscribes.push(filters);
        Ok(Queued::Yes)
    }

    fn publish(
        &self,
        topic: &Topic,
        qos: Qos,
        retain: bool,
        payload: Vec<u8>,
    ) -> Result<Queued, LinkError> {
        if let Some(answer) = self.answer(Request::Publish) {
            return answer;
        }
        self.record().publishes.push(Published {
            topic: topic.as_str().to_owned(),
            qos,
            retain,
            payload,
        });
        Ok(Queued::Yes)
    }

    fn disconnect(&self) -> Result<Queued, LinkError> {
        if let Some(answer) = self.answer(Request::Disconnect) {
            return answer;
        }
        self.record().disconnects += 1;
        Ok(Queued::Yes)
    }
}

/// The event half: plays the script.
pub struct ScriptedEvents {
    steps: VecDeque<Step>,
    requests: ScriptedRequests,
}

impl Drop for ScriptedEvents {
    fn drop(&mut self) {
        self.requests.record().events_dropped = true;
    }
}

/// Records a connect attempt that is dropped before it finishes.
struct ConnectAttempt<'a> {
    requests: &'a ScriptedRequests,
    finished: bool,
}

impl Drop for ConnectAttempt<'_> {
    fn drop(&mut self) {
        if !self.finished {
            self.requests.record().abandoned_connects += 1;
        }
    }
}

impl LinkEvents for ScriptedEvents {
    async fn next(&mut self) -> Result<LinkEvent, LinkError> {
        loop {
            match self.steps.pop_front() {
                None => panic!("the scripted link ran out of steps"),
                Some(Step::Event(event)) => return Ok(event),
                Some(Step::Error(error)) => return Err(error),
                Some(Step::Pending) => {
                    self.steps.push_front(Step::Pending);
                    std::future::pending::<()>().await;
                }
                Some(Step::Wait(time)) => {
                    self.steps.push_front(Step::Wait(time));
                    tokio::time::sleep(time).await;
                    self.steps.pop_front();
                }
                Some(Step::Connect { takes }) => {
                    self.steps.push_front(Step::Connect { takes });
                    self.requests.record().connect_attempts += 1;
                    let mut attempt = ConnectAttempt {
                        requests: &self.requests,
                        finished: false,
                    };
                    tokio::time::sleep(takes).await;
                    attempt.finished = true;
                    self.steps.pop_front();
                    return Ok(LinkEvent::ConnAck {
                        session_present: false,
                    });
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn filters() -> Vec<(TopicFilter, Qos)> {
        vec![(TopicFilter::parse("a/#").unwrap(), Qos::AtLeastOnce)]
    }

    #[tokio::test(start_paused = true)]
    async fn steps_play_in_order_and_a_wait_takes_its_time() {
        let (_requests, mut events) = ScriptedLink::new([
            Step::Event(LinkEvent::Other),
            Step::Wait(Duration::from_secs(3)),
            Step::Error(LinkError::Closed),
        ])
        .split();
        let started = tokio::time::Instant::now();

        assert_eq!(events.next().await, Ok(LinkEvent::Other));
        assert_eq!(events.next().await, Err(LinkError::Closed));
        assert_eq!(started.elapsed(), Duration::from_secs(3));
    }

    #[tokio::test(start_paused = true)]
    async fn an_abandoned_connect_is_recorded_and_starts_again() {
        let takes = Duration::from_secs(2);
        let (requests, mut events) = ScriptedLink::new([Step::Connect { takes }]).split();

        let abandoned = tokio::time::timeout(Duration::from_secs(1), events.next()).await;
        let connack = events.next().await;

        assert!(abandoned.is_err());
        assert_eq!(
            connack,
            Ok(LinkEvent::ConnAck {
                session_present: false
            })
        );
        assert_eq!(requests.connect_attempts(), 2);
        assert_eq!(requests.abandoned_connects(), 1);
    }

    #[test]
    fn the_drop_of_the_event_half_is_recorded() {
        let (requests, events) = ScriptedLink::new([]).split();

        let before = requests.events_dropped();
        drop(events);

        assert!(!before);
        assert!(requests.events_dropped());
    }

    #[tokio::test(start_paused = true)]
    async fn a_pending_step_never_returns() {
        let (_requests, mut events) = ScriptedLink::new([Step::Pending]).split();

        let waited = tokio::time::timeout(Duration::from_secs(3600), events.next()).await;

        assert!(waited.is_err());
    }

    #[tokio::test]
    #[should_panic(expected = "the scripted link ran out of steps")]
    async fn a_missing_step_panics() {
        let (_requests, mut events) = ScriptedLink::new([]).split();

        let _ = events.next().await;
    }

    #[test]
    fn requests_are_recorded_in_order() {
        let link = ScriptedLink::new([]);
        let requests = link.handle();
        let topic = Topic::parse("a/b").unwrap();

        assert_eq!(requests.subscribe(&filters()), Ok(Queued::Yes));
        assert_eq!(
            requests.publish(&topic, Qos::ExactlyOnce, true, b"body".to_vec()),
            Ok(Queued::Yes)
        );
        assert_eq!(requests.disconnect(), Ok(Queued::Yes));

        assert_eq!(
            requests.subscribes(),
            [vec![("a/#".to_owned(), Qos::AtLeastOnce)]]
        );
        let published = requests.publishes();
        assert_eq!(
            published,
            [Published {
                topic: "a/b".to_owned(),
                qos: Qos::ExactlyOnce,
                retain: true,
                payload: b"body".to_vec(),
            }]
        );
        assert_eq!(requests.publish_count(), 1);
        assert_eq!(requests.disconnects(), 1);
        let shown = format!("{published:?}");
        assert!(!shown.contains("a/b"), "{shown}");
        assert!(shown.contains("payload_bytes: 4"), "{shown}");
    }

    #[test]
    fn a_full_answer_is_counted_but_not_recorded() {
        let requests = ScriptedLink::new([]).handle();
        requests.answer_full(Request::Subscribe, 1);
        requests.answer_full(Request::Publish, 1);
        requests.answer_full(Request::Disconnect, 2);
        let topic = Topic::parse("a/b").unwrap();

        assert_eq!(requests.subscribe(&filters()), Ok(Queued::Full));
        assert_eq!(requests.subscribe(&filters()), Ok(Queued::Yes));
        assert_eq!(
            requests.publish(&topic, Qos::AtMostOnce, false, Vec::new()),
            Ok(Queued::Full)
        );
        assert_eq!(requests.disconnect(), Ok(Queued::Full));
        assert_eq!(requests.disconnect(), Ok(Queued::Full));
        assert_eq!(requests.disconnect(), Ok(Queued::Yes));

        assert_eq!(requests.subscribes().len(), 1);
        assert_eq!(requests.calls(Request::Subscribe), 2);
        assert_eq!(requests.publish_count(), 0);
        assert_eq!(requests.calls(Request::Publish), 1);
        assert_eq!(requests.disconnects(), 1);
        assert_eq!(requests.calls(Request::Disconnect), 3);
    }

    #[test]
    fn a_failing_link_refuses_every_request() {
        let requests = ScriptedLink::new([]).handle();
        requests.fail_with(LinkError::Closed);
        let topic = Topic::parse("a/b").unwrap();

        assert_eq!(requests.subscribe(&filters()), Err(LinkError::Closed));
        assert_eq!(
            requests.publish(&topic, Qos::AtMostOnce, false, Vec::new()),
            Err(LinkError::Closed)
        );
        assert_eq!(requests.disconnect(), Err(LinkError::Closed));
        assert_eq!(requests.disconnects(), 0);
    }
}
