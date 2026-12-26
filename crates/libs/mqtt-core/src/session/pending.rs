//! Control events that wait for room in the events channel, folded so the queue stays small.

use super::SessionEvent;
use crate::connection::{Qos, TopicFilter};
use std::collections::VecDeque;
use std::time::Duration;

/// A control event: what a session reports about its connection, as opposed to a message.
pub(super) enum Control {
    Connected {
        reconnect: bool,
        attempts: u32,
    },
    Subscribed {
        granted: Vec<(TopicFilter, Qos)>,
        refused: Vec<TopicFilter>,
    },
    ConnectionLost {
        error: String,
        retry_in: Duration,
        ever_connected: bool,
    },
    Unstable {
        drops: u32,
        typed_client_id: bool,
    },
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Kind {
    Connected,
    Subscribed,
    ConnectionLost,
    Unstable,
}

impl Control {
    fn kind(&self) -> Kind {
        match self {
            Self::Connected { .. } => Kind::Connected,
            Self::Subscribed { .. } => Kind::Subscribed,
            Self::ConnectionLost { .. } => Kind::ConnectionLost,
            Self::Unstable { .. } => Kind::Unstable,
        }
    }

    pub(super) fn into_event(self) -> SessionEvent {
        match self {
            Self::Connected {
                reconnect,
                attempts,
            } => SessionEvent::Connected {
                reconnect,
                attempts,
            },
            Self::Subscribed { granted, refused } => SessionEvent::Subscribed { granted, refused },
            Self::ConnectionLost {
                error,
                retry_in,
                ever_connected,
            } => SessionEvent::ConnectionLost {
                error,
                retry_in,
                ever_connected,
            },
            Self::Unstable {
                drops,
                typed_client_id,
            } => SessionEvent::Unstable {
                drops,
                typed_client_id,
            },
        }
    }
}

/// The waiting control events: at most one of each kind, in the order of each kind's latest
/// event. A consumer that applies the events it was sent and then this queue, in order, ends in
/// the state it would reach from every event unfolded.
#[derive(Default)]
pub(super) struct PendingControl(VecDeque<Control>);

impl PendingControl {
    pub(super) fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    #[cfg(test)]
    pub(super) fn len(&self) -> usize {
        self.0.len()
    }

    pub(super) fn clear(&mut self) {
        self.0.clear();
    }

    pub(super) fn pop_front(&mut self) -> Option<Control> {
        self.0.pop_front()
    }

    /// Puts back an event that [`pop_front`](Self::pop_front) gave and that found no room.
    pub(super) fn push_front(&mut self, control: Control) {
        self.0.push_front(control);
    }

    fn take(&mut self, kind: Kind) -> Option<Control> {
        let index = self.0.iter().position(|waiting| waiting.kind() == kind)?;
        self.0.remove(index)
    }

    /// Adds `control` at the tail, merged with the waiting entry of its kind when there is one.
    /// A `Connected` keeps the waiting one's `reconnect` and adds the attempts; every other kind
    /// replaces its waiting entry. A `Connected` also removes a waiting `Subscribed`, which
    /// answered an earlier connection's SUBSCRIBE.
    pub(super) fn fold(&mut self, control: Control) {
        let waiting = self.take(control.kind());
        let merged = match (control, waiting) {
            (
                Control::Connected { attempts, .. },
                Some(Control::Connected {
                    reconnect,
                    attempts: waiting_attempts,
                }),
            ) => Control::Connected {
                reconnect,
                attempts: waiting_attempts.saturating_add(attempts),
            },
            (control, _) => control,
        };
        if merged.kind() == Kind::Connected {
            self.take(Kind::Subscribed);
        }
        self.0.push_back(merged);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// What a consumer knows after applying a run of control events.
    #[derive(Debug, Default, PartialEq)]
    struct Model {
        link_up: bool,
        subscription_answered: bool,
        retry_error: Option<String>,
        saw_first_connect: bool,
    }

    impl Model {
        fn apply(&mut self, control: &Control) {
            match control {
                Control::Connected { reconnect, .. } => {
                    self.link_up = true;
                    self.subscription_answered = false;
                    self.saw_first_connect |= !reconnect;
                }
                Control::Subscribed { .. } => self.subscription_answered = true,
                Control::ConnectionLost { error, .. } => {
                    self.link_up = false;
                    self.subscription_answered = false;
                    self.retry_error = Some(error.clone());
                }
                Control::Unstable { .. } => {}
            }
        }
    }

    fn connected(reconnect: bool, attempts: u32) -> Control {
        Control::Connected {
            reconnect,
            attempts,
        }
    }

    fn subscribed() -> Control {
        Control::Subscribed {
            granted: vec![(TopicFilter::parse("a/#").unwrap(), Qos::AtMostOnce)],
            refused: Vec::new(),
        }
    }

    fn lost(error: &str) -> Control {
        Control::ConnectionLost {
            error: error.to_owned(),
            retry_in: Duration::from_millis(500),
            ever_connected: true,
        }
    }

    fn copy(control: &Control) -> Control {
        match control {
            Control::Connected {
                reconnect,
                attempts,
            } => connected(*reconnect, *attempts),
            Control::Subscribed { granted, refused } => Control::Subscribed {
                granted: granted.clone(),
                refused: refused.clone(),
            },
            Control::ConnectionLost {
                error,
                retry_in,
                ever_connected,
            } => Control::ConnectionLost {
                error: error.clone(),
                retry_in: *retry_in,
                ever_connected: *ever_connected,
            },
            Control::Unstable {
                drops,
                typed_client_id,
            } => Control::Unstable {
                drops: *drops,
                typed_client_id: *typed_client_id,
            },
        }
    }

    fn name(control: &Control) -> &'static str {
        match control {
            Control::Connected { .. } => "Connected",
            Control::Subscribed { .. } => "Subscribed",
            Control::ConnectionLost { .. } => "ConnectionLost",
            Control::Unstable { .. } => "Unstable",
        }
    }

    /// Folds `events` and checks that the queue leaves a consumer where the unfolded events do.
    fn fold_all(events: &[Control]) -> PendingControl {
        let mut pending = PendingControl::default();
        let mut unfolded = Model::default();
        for event in events {
            unfolded.apply(event);
            pending.fold(copy(event));
            assert!(pending.len() <= 4);
        }
        let mut folded = Model::default();
        for waiting in &pending.0 {
            folded.apply(waiting);
        }
        assert_eq!(folded, unfolded, "{:?}", order(&pending));
        let names = order(&pending);
        assert!(
            !names
                .windows(3)
                .any(|run| run == ["Connected", "ConnectionLost", "Subscribed"]),
            "{names:?}"
        );
        pending
    }

    fn order(pending: &PendingControl) -> Vec<&'static str> {
        pending.0.iter().map(name).collect()
    }

    /// The first connect, then `cycles` rounds of lost, reconnected, and subscribed.
    fn cycles(cycles: u32) -> Vec<Control> {
        let mut events = vec![connected(false, 0), subscribed()];
        for cycle in 1..=cycles {
            events.extend([
                lost(&format!("error {cycle}")),
                connected(true, 1),
                subscribed(),
            ]);
        }
        events
    }

    #[test]
    fn ten_cycles_fold_to_lost_connected_subscribed() {
        let pending = fold_all(&cycles(10));

        assert_eq!(
            order(&pending),
            ["ConnectionLost", "Connected", "Subscribed"]
        );
        assert!(matches!(
            &pending.0[0],
            Control::ConnectionLost { error, .. } if error == "error 10"
        ));
        assert!(matches!(
            pending.0[1],
            Control::Connected {
                reconnect: false,
                attempts: 10
            }
        ));
    }

    #[test]
    fn a_loss_after_the_cycles_moves_to_the_tail() {
        let mut events = cycles(10);
        events.push(lost("the last one"));

        let pending = fold_all(&events);

        assert_eq!(
            order(&pending),
            ["Connected", "Subscribed", "ConnectionLost"]
        );
        assert!(matches!(
            &pending.0[2],
            Control::ConnectionLost { error, .. } if error == "the last one"
        ));
    }

    #[test]
    fn a_connack_with_no_suback_yet_removes_the_waiting_subscribed() {
        let mut events = cycles(10);
        events.extend([lost("the last one"), connected(true, 1)]);

        let pending = fold_all(&events);

        assert_eq!(order(&pending), ["ConnectionLost", "Connected"]);
        assert!(matches!(
            pending.0[1],
            Control::Connected {
                reconnect: false,
                attempts: 11
            }
        ));
    }

    #[test]
    fn a_merged_connected_that_holds_no_first_connect_stays_a_reconnect() {
        let pending = fold_all(&[lost("a"), connected(true, 2), lost("b"), connected(true, 3)]);

        assert!(matches!(
            pending.0[1],
            Control::Connected {
                reconnect: true,
                attempts: 5
            }
        ));
    }

    #[test]
    fn a_later_subscribed_and_a_later_unstable_replace_the_waiting_ones() {
        let refused = Control::Subscribed {
            granted: Vec::new(),
            refused: vec![TopicFilter::parse("b/#").unwrap()],
        };
        let unstable = |drops| Control::Unstable {
            drops,
            typed_client_id: true,
        };

        let pending = fold_all(&[
            connected(false, 0),
            subscribed(),
            unstable(3),
            refused,
            unstable(4),
        ]);

        assert_eq!(order(&pending), ["Connected", "Subscribed", "Unstable"]);
        assert!(matches!(
            &pending.0[1],
            Control::Subscribed { granted, refused } if granted.is_empty() && refused.len() == 1
        ));
        assert!(matches!(pending.0[2], Control::Unstable { drops: 4, .. }));
    }

    #[test]
    fn ten_thousand_events_never_leave_more_than_four_entries() {
        let mut events = Vec::new();
        for round in 0..2_500 {
            events.extend([
                connected(round > 0, 1),
                subscribed(),
                lost("again"),
                Control::Unstable {
                    drops: 3,
                    typed_client_id: false,
                },
            ]);
        }

        let pending = fold_all(&events);

        assert_eq!(pending.len(), 4);
    }

    #[test]
    fn the_head_can_be_taken_and_put_back() {
        let mut pending = fold_all(&[connected(false, 0), subscribed()]);

        let head = pending.pop_front().unwrap();
        assert_eq!(name(&head), "Connected");
        pending.push_front(head);

        assert_eq!(order(&pending), ["Connected", "Subscribed"]);
        pending.clear();
        assert!(pending.is_empty());
    }

    #[test]
    fn each_control_becomes_its_event() {
        assert!(matches!(
            connected(true, 4).into_event(),
            SessionEvent::Connected {
                reconnect: true,
                attempts: 4
            }
        ));
        assert!(matches!(
            subscribed().into_event(),
            SessionEvent::Subscribed { granted, refused } if granted.len() == 1 && refused.is_empty()
        ));
        assert!(matches!(
            lost("x").into_event(),
            SessionEvent::ConnectionLost { error, ever_connected: true, .. } if error == "x"
        ));
        assert!(matches!(
            Control::Unstable {
                drops: 3,
                typed_client_id: true
            }
            .into_event(),
            SessionEvent::Unstable {
                drops: 3,
                typed_client_id: true
            }
        ));
    }
}
