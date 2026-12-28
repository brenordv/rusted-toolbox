//! The composer: the event body, its metadata, how many to send, where they go, and how fast,
//! checked through core's own constructors.

use common_capture::pacing::Pacing;
use common_gui_capture::compose::{
    BodyComposer, BodyIssues, ComposeWords, count_issue, pacing_words, units,
};
use common_mock_data::template::Template;
use common_utils::string_utils::{display_line, non_blank};
use eh_core::producer::{OutgoingEvent, Routing, SendPlan, insert_property, parse_property};
use rune::TextEdit;
use std::collections::BTreeMap;
use std::sync::Arc;

/// The Send section's words for what it sends.
pub const COMPOSE_WORDS: ComposeWords = ComposeWords {
    one: "event",
    many: "events",
    body_over_cap: "Bodies over 1 MB don't fit this editor; use eh send --body-file",
};
/// The most properties text the composer parses, in bytes; it is parsed on every view build.
pub const PROPERTIES_CAP: usize = 4 * 1024;
const PROPERTIES_ISSUE: &str = "Properties are over 4 KB; remove some";
const TARGET_ISSUE: &str = "Set up the connection first";
const KEY_ISSUE: &str = "Enter a partition key, or pick Automatic";

/// Where the events go inside the event hub.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum RoutingChoice {
    #[default]
    Automatic,
    PartitionKey,
}

impl RoutingChoice {
    pub const ALL: [RoutingChoice; 2] = [Self::Automatic, Self::PartitionKey];

    pub fn label(self) -> &'static str {
        match self {
            Self::Automatic => "Automatic",
            Self::PartitionKey => "Partition key",
        }
    }

    pub fn from_label(label: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|choice| choice.label() == label)
    }
}

/// A part of the Send section that can hold an issue, in the order focus visits them.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SendField {
    Target,
    PartitionKey,
    Count,
    Interval,
    Properties,
    Body,
}

/// What is wrong with each part, for the parts the current choices show.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct SendIssues {
    pub target: Option<String>,
    pub partition_key: Option<String>,
    pub count: Option<String>,
    pub interval: Option<String>,
    /// Properties text over its cap, or the first line that does not parse or repeats a key,
    /// as typed (escape and cut it for display).
    pub properties: Option<String>,
    /// A body over the editor's cap, or, under Template, a body that does not compile (an
    /// over-cap body is never compiled, so the two never meet).
    pub body: Option<String>,
}

impl SendIssues {
    fn in_order(&self) -> [(SendField, &Option<String>); 6] {
        let SendIssues {
            target,
            partition_key,
            count,
            interval,
            properties,
            body,
        } = self;
        [
            (SendField::Target, target),
            (SendField::PartitionKey, partition_key),
            (SendField::Count, count),
            (SendField::Interval, interval),
            (SendField::Properties, properties),
            (SendField::Body, body),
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
    pub fn first(&self) -> Option<SendField> {
        self.in_order()
            .into_iter()
            .find_map(|(field, issue)| issue.as_ref().map(|_| field))
    }
}

/// The fields of one send: body, content type, metadata, count, routing, and pacing. `Debug`
/// prints no field text.
pub struct Composer {
    /// The body, the count, the pacing, and the Template switch.
    pub common: BodyComposer,
    pub content_type: TextEdit,
    pub correlation_id: TextEdit,
    /// One `key=value` per line; blank lines are skipped.
    pub properties: TextEdit,
    pub routing: RoutingChoice,
    pub partition_key: TextEdit,
    /// Whether the routing picker's list shows.
    pub routing_open: bool,
}

impl std::fmt::Debug for Composer {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let correlation_id = match non_blank(&self.correlation_id.text) {
            Some(_) => "set",
            None => "unset",
        };
        let property_lines = self
            .properties
            .text
            .lines()
            .filter(|line| !line.trim().is_empty())
            .count();
        f.debug_struct("Composer")
            .field("body_len", &self.common.body.text.len())
            .field("correlation_id", &correlation_id)
            .field("property_lines", &property_lines)
            .field("routing", &self.routing)
            .field("pacing", &self.common.pacing)
            .field("template", self.common.template())
            .finish_non_exhaustive()
    }
}

impl Default for Composer {
    fn default() -> Self {
        Self {
            common: BodyComposer::new(&COMPOSE_WORDS),
            content_type: TextEdit::new(""),
            correlation_id: TextEdit::new(""),
            properties: TextEdit::new(""),
            routing: RoutingChoice::Automatic,
            partition_key: TextEdit::new(""),
            routing_open: false,
        }
    }
}

/// What a valid composer sends: the plan, the event (the body as typed, which is the template's
/// source when the switch is on), and the compiled template when there is one.
#[derive(Debug)]
pub struct Composed {
    pub plan: SendPlan,
    pub event: OutgoingEvent,
    pub template: Option<Arc<Template>>,
}

/// What a valid composer's checks produced: the plan and the parsed properties. `Debug` shows
/// the plan and the property count, never a key or value.
pub struct Validated {
    pub plan: SendPlan,
    pub properties: BTreeMap<String, String>,
}

impl std::fmt::Debug for Validated {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Validated")
            .field("plan", &self.plan)
            .field("property_count", &self.properties.len())
            .finish()
    }
}

/// The properties `text` holds, one `key=value` per line with blank lines skipped, or the issue:
/// the cap, or "Line N: ..." for the first line that does not parse or repeats a key (lines
/// counted as typed, blank ones included).
fn parse_properties(text: &str) -> Result<BTreeMap<String, String>, String> {
    if text.len() > PROPERTIES_CAP {
        return Err(PROPERTIES_ISSUE.to_owned());
    }
    let mut properties = BTreeMap::new();
    for (index, line) in text.lines().enumerate() {
        if line.trim().is_empty() {
            continue;
        }
        let issue = |error: anyhow::Error| format!("Line {}: {error:#}", index + 1);
        let (key, value) = parse_property(line).map_err(issue)?;
        insert_property(&mut properties, key, value).map_err(issue)?;
    }
    Ok(properties)
}

impl Composer {
    fn routing(&self) -> Option<Routing> {
        match self.routing {
            RoutingChoice::Automatic => Some(Routing::automatic()),
            RoutingChoice::PartitionKey => {
                Routing::partition_key(self.partition_key.text.clone()).ok()
            }
        }
    }

    /// The plan and the event the composer describes, or what is wrong with it; `target_ready`
    /// says whether the connection form names a usable event hub.
    ///
    /// # Errors
    /// Returns the issues of every part that is wrong.
    pub fn compose(&self, target_ready: bool) -> Result<Composed, Box<SendIssues>> {
        let Validated { plan, properties } = self.validate(target_ready)?;
        Ok(Composed {
            plan,
            event: self.event(properties),
            template: self.common.template().template().cloned(),
        })
    }

    /// The plan and properties the composer describes, or what is wrong with it, without
    /// copying the body. Validity is decided by core's constructors and parser; `target_ready`
    /// says whether the connection form names a usable event hub.
    ///
    /// # Errors
    /// Returns the issues of every part that is wrong.
    pub fn validate(&self, target_ready: bool) -> Result<Validated, Box<SendIssues>> {
        let (composed, common_issues) = match self.common.validate() {
            Ok(composed) => (Some(composed), BodyIssues::default()),
            Err(issues) => (None, issues),
        };
        let BodyIssues {
            count,
            interval,
            body,
        } = common_issues;
        let routing = self.routing();
        let properties = parse_properties(&self.properties.text);
        let plan = match (composed, &routing) {
            (Some(composed), Some(routing)) => Some(SendPlan::new(
                composed.count,
                routing.clone(),
                composed.pacing,
            )),
            (Some(_) | None, Some(_) | None) => None,
        };
        let refused = plan.as_ref().is_some_and(Result::is_err);
        let issues = SendIssues {
            target: (!target_ready).then(|| TARGET_ISSUE.to_owned()),
            partition_key: routing.is_none().then(|| KEY_ISSUE.to_owned()),
            count: count.or_else(|| refused.then(count_issue)),
            interval,
            properties: properties.as_ref().err().cloned(),
            body,
        };
        match (plan, properties) {
            (Some(Ok(plan)), Ok(properties)) if issues.is_empty() => {
                Ok(Validated { plan, properties })
            }
            (Some(Ok(_)) | Some(Err(_)) | None, Ok(_) | Err(_)) => Err(Box::new(issues)),
        }
    }

    /// What is wrong with the composer, or no issues.
    pub fn issues(&self, target_ready: bool) -> SendIssues {
        self.validate(target_ready)
            .map_or_else(|issues| *issues, |_| SendIssues::default())
    }

    fn event(&self, properties: BTreeMap<String, String>) -> OutgoingEvent {
        OutgoingEvent {
            body: self.common.body.text.as_bytes().to_vec(),
            content_type: non_blank(&self.content_type.text),
            correlation_id: non_blank(&self.correlation_id.text),
            properties,
        }
    }

    /// The idle line: how many events go to `hub`, how they are routed and paced, naming only
    /// what is valid.
    pub fn summary(&self, hub: Option<&str>) -> String {
        let mut line = self
            .common
            .count()
            .map_or_else(|| "Send".to_owned(), |count| units(count, &COMPOSE_WORDS));
        if let Some(hub) = hub {
            line.push_str(&format!(" to {}", display_line(hub.chars())));
        }
        if let Some(key) = self.routing().as_ref().and_then(Routing::key) {
            line.push_str(&format!(", partition key {}", display_line(key.chars())));
        }
        if let Some(interval) = self.common.pacing().and_then(Pacing::get) {
            line.push_str(&pacing_words(interval));
        }
        line
    }
}
