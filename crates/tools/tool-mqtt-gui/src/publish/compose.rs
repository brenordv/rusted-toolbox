//! The composer: the topic, the body, how many to publish, and how fast, checked through the
//! engine's own constructors.

use common_gui_capture::compose::{BodyComposer, BodyIssues, ComposeWords, ComposedBody, units};
use common_mock_data::template::Template;
use mqtt_core::connection::{Qos, Topic};
use mqtt_core::publisher::{PublishBody, PublishPlan};
use rune::TextEdit;

/// The Publish section's words for what it publishes.
pub const COMPOSE_WORDS: ComposeWords = ComposeWords {
    one: "message",
    many: "messages",
    body_over_cap: "Bodies over 1 MB don't fit this editor; use mqtt publish --message-file",
};
const EMPTY_BODY_ISSUE: &str = "An empty message only clears a retained message; turn on Retain";

/// The QoS levels, in the order the section shows them.
pub const QOS_CHOICES: [Qos; 3] = [Qos::AtMostOnce, Qos::AtLeastOnce, Qos::ExactlyOnce];

/// A part of the Publish section that can hold an issue, in the order focus visits them.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PublishField {
    Broker,
    Topic,
    Count,
    Interval,
    Body,
}

/// What is wrong with each part, for the parts the current choices show.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct PublishIssues {
    pub broker: Option<String>,
    pub topic: Option<String>,
    pub count: Option<String>,
    pub interval: Option<String>,
    pub body: Option<String>,
}

impl PublishIssues {
    fn in_order(&self) -> [(PublishField, &Option<String>); 5] {
        let PublishIssues {
            broker,
            topic,
            count,
            interval,
            body,
        } = self;
        [
            (PublishField::Broker, broker),
            (PublishField::Topic, topic),
            (PublishField::Count, count),
            (PublishField::Interval, interval),
            (PublishField::Body, body),
        ]
    }

    /// How many parts have an issue.
    pub fn len(&self) -> usize {
        self.in_order()
            .iter()
            .filter(|(_, issue)| issue.is_some())
            .count()
    }

    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    /// The first part with an issue, in focus order.
    pub fn first(&self) -> Option<PublishField> {
        self.in_order()
            .into_iter()
            .find_map(|(field, issue)| issue.as_ref().map(|_| field))
    }

    /// Only the body is wrong, with what `error` says.
    fn of_body(error: &anyhow::Error) -> Box<Self> {
        Box::new(Self {
            body: Some(format!("{error:#}")),
            ..Self::default()
        })
    }
}

/// What a valid composer publishes, and how many messages that is.
#[derive(Debug)]
pub struct Composed {
    pub plan: PublishPlan,
    pub count: u64,
}

/// The fields of one publish. `Debug` prints no field text.
pub struct Composer {
    /// The body, the count, the pacing, and the Template switch.
    pub common: BodyComposer,
    pub topic: TextEdit,
    pub qos: Qos,
    pub retain: bool,
}

impl std::fmt::Debug for Composer {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Composer")
            .field("common", &self.common)
            .field("topic_len", &self.topic.text.len())
            .field("qos", &self.qos)
            .field("retain", &self.retain)
            .finish()
    }
}

impl Default for Composer {
    fn default() -> Self {
        Self {
            common: BodyComposer::new(&COMPOSE_WORDS),
            topic: TextEdit::new(""),
            qos: Qos::AtLeastOnce,
            retain: false,
        }
    }
}

impl Composer {
    /// `broker`, and what the composer publishes to it. The error of `broker` is the broker's
    /// issue.
    ///
    /// # Errors
    /// Returns the issues of every part that is wrong.
    pub fn compose<B>(
        &self,
        broker: Result<B, String>,
    ) -> Result<(B, Composed), Box<PublishIssues>> {
        let (broker, topic, common) = self.validate(broker)?;
        let ComposedBody {
            count,
            pacing,
            template,
        } = common;
        let text = &self.common.body.text;
        // A plan owns its template, and the composer keeps the one its sample comes from.
        let body = match template {
            Some(_) => Template::compile(text)
                .map(PublishBody::Template)
                .map_err(|error| PublishIssues::of_body(&error))?,
            None => PublishBody::Fixed(text.as_bytes().to_vec()),
        };
        let plan = PublishPlan::new(topic, body, count, pacing, self.qos, self.retain)
            .map_err(|error| PublishIssues::of_body(&error))?;
        Ok((broker, Composed { plan, count }))
    }

    /// `broker` with the checked topic and body settings, or what is wrong, without copying the
    /// body.
    fn validate<B>(
        &self,
        broker: Result<B, String>,
    ) -> Result<(B, Topic, ComposedBody), Box<PublishIssues>> {
        let (broker, broker_issue) = match broker {
            Ok(broker) => (Some(broker), None),
            Err(issue) => (None, Some(issue)),
        };
        let (common, common_issues) = match self.common.validate() {
            Ok(common) => (Some(common), BodyIssues::default()),
            Err(issues) => (None, issues),
        };
        let BodyIssues {
            count,
            interval,
            body,
        } = common_issues;
        let topic = Topic::parse(&self.topic.text);
        let clears_nothing = self.common.body.text.is_empty() && !self.retain;
        let issues = PublishIssues {
            broker: broker_issue,
            topic: topic.as_ref().err().map(|error| format!("{error:#}")),
            count,
            interval,
            body: body.or_else(|| clears_nothing.then(|| EMPTY_BODY_ISSUE.to_owned())),
        };
        match (broker, topic, common) {
            (Some(broker), Ok(topic), Some(common)) if issues.is_empty() => {
                Ok((broker, topic, common))
            }
            (Some(_) | None, Ok(_) | Err(_), Some(_) | None) => Err(Box::new(issues)),
        }
    }

    /// What is wrong with the composer, or no issues; `broker` is what is wrong with the broker.
    pub fn issues(&self, broker: Option<&str>) -> PublishIssues {
        self.validate(broker.map_or(Ok(()), |issue| Err(issue.to_owned())))
            .err()
            .map(|issues| *issues)
            .unwrap_or_default()
    }

    /// The idle line: how many messages go to `topic` and how, naming only what is valid.
    /// `topic` is the shown form of the topic field.
    pub fn summary(&self, topic: &str) -> String {
        let to = |words: &str| {
            if Topic::parse(&self.topic.text).is_ok() {
                format!(" {words} {topic}")
            } else {
                String::new()
            }
        };
        if self.common.body.text.is_empty() && self.retain {
            return format!("Clear the retained message{}", to("on"));
        }
        let messages = self.common.count().map_or_else(
            || "Messages".to_owned(),
            |count| units(count, &COMPOSE_WORDS),
        );
        let retained = if self.retain { " · retained" } else { "" };
        format!(
            "{messages}{} · QoS {}{retained}",
            to("to"),
            self.qos.level()
        )
    }
}

#[cfg(test)]
mod tests;
