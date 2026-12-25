//! The parts of a send or publish form every capture tool shares: the body and its editor cap, how
//! many to send, how fast, and the Template switch. Each tool adds its own fields around them.

mod template;

pub(crate) use template::shown_sample;
pub use template::{TemplateState, take_sequence};

use common_capture::pacing::{MAX_SEND_COUNT, MAX_SEND_INTERVAL_MS, Pacing, checked_count};
use common_mock_data::template::Template;
use common_utils::string_utils::format_thousands;
use rune::TextEdit;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Duration;

/// The largest body the editor sends, in bytes.
pub const BODY_CAP: usize = 1024 * 1024;
/// The count a new composer starts with.
const DEFAULT_COUNT: &str = "1";
/// The interval a new composer starts with, in milliseconds.
const DEFAULT_INTERVAL_MS: &str = "1000";

/// The words a form uses for the unit it sends, and its sentence for a body over [`BODY_CAP`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ComposeWords {
    /// One unit, such as "event".
    pub one: &'static str,
    /// Several units, such as "events".
    pub many: &'static str,
    /// The body's issue when it is over the cap: that it does not fit, and what to use instead.
    pub body_over_cap: &'static str,
}

/// How fast the units go.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum PacingChoice {
    #[default]
    Batched,
    Paced,
}

impl PacingChoice {
    pub const ALL: [PacingChoice; 2] = [Self::Batched, Self::Paced];

    pub fn label(self) -> &'static str {
        match self {
            Self::Batched => "Batched",
            Self::Paced => "Paced",
        }
    }

    pub fn from_label(label: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|choice| choice.label() == label)
    }
}

/// A part of the composer that can hold an issue, in the order focus visits them.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BodyField {
    Count,
    Interval,
    Body,
}

/// What is wrong with each part, for the parts the current choices show.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct BodyIssues {
    pub count: Option<String>,
    pub interval: Option<String>,
    /// A body over the editor's cap, or, under Template, a body that does not compile (an
    /// over-cap body is never compiled, so the two never meet).
    pub body: Option<String>,
}

impl BodyIssues {
    fn in_order(&self) -> [(BodyField, &Option<String>); 3] {
        let BodyIssues {
            count,
            interval,
            body,
        } = self;
        [
            (BodyField::Count, count),
            (BodyField::Interval, interval),
            (BodyField::Body, body),
        ]
    }

    /// How many parts have an issue.
    fn len(&self) -> usize {
        self.in_order()
            .iter()
            .filter(|(_, issue)| issue.is_some())
            .count()
    }

    fn is_empty(&self) -> bool {
        self.len() == 0
    }

    /// The first part with an issue, in focus order.
    pub fn first(&self) -> Option<BodyField> {
        self.in_order()
            .into_iter()
            .find_map(|(field, issue)| issue.as_ref().map(|_| field))
    }
}

/// What a valid composer describes: how many, how fast, and the compiled template when the
/// switch is on.
#[derive(Debug)]
pub struct ComposedBody {
    pub count: u64,
    pub pacing: Pacing,
    pub template: Option<Arc<Template>>,
}

/// The body, the count, and the pacing of one run, with the Template switch. `Debug` prints no
/// field text.
pub struct BodyComposer {
    words: &'static ComposeWords,
    pub body: TextEdit,
    pub count: TextEdit,
    pub pacing: PacingChoice,
    pub interval: TextEdit,
    /// Whether the pacing picker's list shows.
    pub pacing_open: bool,
    /// The Template switch and what the body compiled to; written by
    /// [`BodyComposer::refresh_template`], [`BodyComposer::set_template`], and
    /// [`BodyComposer::regenerate`] only.
    template: TemplateState,
    /// Whether the placeholder list shows.
    pub placeholders_open: bool,
    /// The number the next unit that shows `{{sequence}}` gets; it counts from 0 for the
    /// composer's whole life.
    sequence: Arc<AtomicU64>,
}

impl std::fmt::Debug for BodyComposer {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("BodyComposer")
            .field("body_len", &self.body.text.len())
            .field("pacing", &self.pacing)
            .field("template", &self.template)
            .finish_non_exhaustive()
    }
}

/// A whole number typed as ASCII digits, spaces around it allowed; `None` for anything else,
/// including a sign and a value past `u64`.
fn digits(text: &str) -> Option<u64> {
    let text = text.trim();
    if text.is_empty() || !text.bytes().all(|byte| byte.is_ascii_digit()) {
        return None;
    }
    text.parse().ok()
}

/// What a count field holding anything but a sendable count says.
pub fn count_issue() -> String {
    format!(
        "Enter a number from 1 to {}",
        format_thousands(MAX_SEND_COUNT)
    )
}

/// What an interval field holding anything but a usable interval says.
pub fn interval_issue() -> String {
    format!(
        "Enter an interval from 1 to {} ms (one hour)",
        format_thousands(MAX_SEND_INTERVAL_MS)
    )
}

impl BodyComposer {
    /// An empty body to send once, as fast as it goes, with the Template switch off.
    pub fn new(words: &'static ComposeWords) -> Self {
        Self {
            words,
            body: TextEdit::new(""),
            count: TextEdit::new(DEFAULT_COUNT),
            pacing: PacingChoice::Batched,
            interval: TextEdit::new(DEFAULT_INTERVAL_MS),
            pacing_open: false,
            template: TemplateState::Off,
            placeholders_open: false,
            sequence: Arc::new(AtomicU64::new(0)),
        }
    }

    /// The Template switch and what the body compiled to.
    pub fn template(&self) -> &TemplateState {
        &self.template
    }

    /// The `{{sequence}}` counter: its value is the number the next unit that shows it gets.
    pub fn sequence(&self) -> &Arc<AtomicU64> {
        &self.sequence
    }

    fn next_sequence(&self) -> u64 {
        self.sequence.load(Ordering::Relaxed)
    }

    /// Recompiles the body after it changed, keeping the switch where it is.
    pub fn refresh_template(&mut self) {
        self.template =
            TemplateState::for_body(self.template.is_on(), &self.body.text, self.next_sequence());
    }

    /// Turns the Template switch on or off; turning it off closes the placeholder list.
    pub fn set_template(&mut self, on: bool) {
        self.template = TemplateState::for_body(on, &self.body.text, self.next_sequence());
        if !on {
            self.placeholders_open = false;
        }
    }

    /// Renders a new sample of a compiled template; true when there was one.
    pub fn regenerate(&mut self) -> bool {
        self.template.regenerate(self.next_sequence())
    }

    /// Renders a new sample of a compiled template that uses `{{sequence}}`, so it shows the
    /// number the next unit gets; true when there was one.
    pub fn resample_sequence(&mut self) -> bool {
        match self.template.template() {
            Some(template) if template.uses_sequence() => self.regenerate(),
            Some(_) | None => false,
        }
    }

    /// The count, when the field holds one a run accepts.
    pub fn count(&self) -> Option<u64> {
        digits(&self.count.text).and_then(|count| checked_count(count).ok())
    }

    /// The pacing, unless Paced is picked with an interval a run refuses.
    pub fn pacing(&self) -> Option<Pacing> {
        match self.pacing {
            PacingChoice::Batched => Some(Pacing::batched()),
            PacingChoice::Paced => digits(&self.interval.text)
                .and_then(|ms| Pacing::interval(Duration::from_millis(ms)).ok()),
        }
    }

    /// What the composer describes, or what is wrong with it, without copying the body.
    ///
    /// # Errors
    /// Returns the issues of every part that is wrong.
    pub fn validate(&self) -> Result<ComposedBody, BodyIssues> {
        let (count, pacing) = (self.count(), self.pacing());
        let issues = BodyIssues {
            count: count.is_none().then(count_issue),
            interval: pacing.is_none().then(interval_issue),
            body: (self.body.text.len() > BODY_CAP)
                .then(|| self.words.body_over_cap.to_owned())
                .or_else(|| self.template.issue().map(str::to_owned)),
        };
        match (count, pacing) {
            (Some(count), Some(pacing)) if issues.is_empty() => Ok(ComposedBody {
                count,
                pacing,
                template: self.template.template().cloned(),
            }),
            (Some(_) | None, Some(_) | None) => Err(issues),
        }
    }

    /// What is wrong with the composer, or no issues.
    pub fn issues(&self) -> BodyIssues {
        self.validate().err().unwrap_or_default()
    }
}

/// "1 event" or "1,000 events", in the form's own words.
pub fn units(count: u64, words: &ComposeWords) -> String {
    match count {
        1 => format!("1 {}", words.one),
        count => format!("{} {}", format_thousands(count), words.many),
    }
}

/// ", one every 1,000 ms" for a paced interval.
pub fn pacing_words(interval: Duration) -> String {
    // `Pacing::interval` caps an interval at an hour, so its milliseconds always fit.
    let ms = u64::try_from(interval.as_millis()).unwrap_or(MAX_SEND_INTERVAL_MS);
    format!(", one every {} ms", format_thousands(ms))
}

#[cfg(test)]
mod tests;
