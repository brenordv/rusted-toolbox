//! The Publish sidebar: the broker the messages go to, and what is published and how fast.

use super::{PublishComposer, field_keys};
use crate::app::dispatch;
use crate::form::{QOS_CHOICES, QOS_LABELS};
use crate::publish::Destination;
use crate::publish::compose::{COMPOSE_WORDS, PublishIssues};
use crate::state::{AppState, Input, SheetPurpose, broker_line};
use crate::views::areas::named_control;
use crate::views::connect::show_first_issue;
use common_gui_capture::compose::BodyIssues;
use common_gui_capture::views::compose::{PacingKeys, pacing_fields};
use common_gui_rune::parts::{self, LabelSide, LineFieldSpec};
use common_gui_rune::tokens::{ISSUE_ROOM, SPACE_LG, SPACE_MD, SPACE_SM, SPACE_XS};
use rune::{El, ScrollSpec, Tx, col, row};
use rune_kit::{Button, ButtonVariant, Kit, ScrollBar};

/// The button that opens the broker's form.
pub const TARGET_KEY: &str = "publish-target";
/// The broker, its button, and what keeps it from changing.
pub const DESTINATION_KEY: &str = "publish-destination";
pub const TOPIC_KEY: &str = "publish-topic";
pub const QOS_KEY: &str = "publish-qos";
pub const RETAIN_KEY: &str = "publish-retain";
pub const COUNT_KEY: &str = "publish-count";
pub const PACING_KEY: &str = "publish-pacing";
pub const INTERVAL_KEY: &str = "publish-interval";
/// The sidebar's scroll viewport.
pub const SCROLL_KEY: &str = "publish-sidebar-scroll";
const PACING_KEYS: PacingKeys = PacingKeys {
    count: COUNT_KEY,
    pacing: PACING_KEY,
    paced: "publish-paced",
    interval: INTERVAL_KEY,
};

pub fn sidebar(s: &AppState, k: &Kit, layer: &mut Vec<El>) -> El {
    let to = s.destination();
    let PublishIssues {
        broker,
        topic,
        count,
        interval,
        body,
    } = s.publish.shown_issues(to.issue());
    let form = col()
        .key("publish-form")
        .gap(SPACE_MD)
        .px(SPACE_LG)
        .pb(SPACE_LG)
        .child(parts::section_header(k, "Destination"))
        .child(destination(s, k, &to, broker.as_deref()))
        .child(parts::section_header(k, "Message"))
        .child(topic_field(s, k, topic.as_deref()))
        .child(qos_switch(s, k))
        .child(retain_switch(s, k))
        .children(pacing_fields::<AppState, PublishComposer>(
            s,
            k,
            layer,
            &BodyIssues {
                count,
                interval,
                body,
            },
            &PACING_KEYS,
            &COMPOSE_WORDS,
            field_keys,
        ));
    let viewport = col()
        .key(SCROLL_KEY)
        .w_full()
        .h_full()
        .min_h(0.0)
        .scroll(ScrollSpec {
            stick_bottom: false,
        })
        .scroll_margin(ISSUE_ROOM)
        .child(form);
    s.scroll.publish_form.watch(viewport).scroll_bar(k)
}

/// Opens the broker's form. A form whose sign-in has an issue opens with the field to fix marked
/// and focused.
fn edit_broker(s: &mut AppState, tx: &mut Tx) {
    let marked = s.destination().sign_in_issue().is_some();
    dispatch(s, Input::OpenSheet(SheetPurpose::PublishTarget));
    if marked {
        show_first_issue(s, tx);
    }
}

/// The broker the messages go to, the button that changes it, why it cannot change now, and what
/// is wrong with it. A sign-in issue always shows; any other broker shows `issue`.
fn destination(s: &AppState, k: &Kit, to: &Destination, issue: Option<&str>) -> El {
    let broker = to.broker();
    let issue = to.sign_in_issue().or(issue);
    let shown = broker.map_or_else(|| "No broker yet".to_owned(), broker_line);
    let locked = if s.publish.run.is_running() {
        Some("Wait for the publish to finish to change the broker.")
    } else {
        match to {
            Destination::Session { .. } => {
                Some("Publishing goes to the broker you're reading. Disconnect to change it.")
            }
            Destination::Missing | Destination::SignInIssue { .. } | Destination::Form(_) => None,
        }
    };
    let label = if broker.is_some() {
        "Edit…"
    } else {
        "Set up…"
    };
    let mut edit = Button::new(label)
        .variant(ButtonVariant::Outline)
        .disabled(locked.is_some())
        .on_press_tx(edit_broker)
        .build(k)
        .key(TARGET_KEY);
    if let Some(reason) = locked {
        edit = edit.description(reason);
    }
    let mut block = col().key(DESTINATION_KEY).gap(SPACE_SM).w_full().child(
        row()
            .gap(SPACE_SM)
            .w_full()
            .items_end()
            .child(parts::detail_row(k, "Broker", &shown).grow(1.0).min_w(0.0))
            .child(edit),
    );
    if let Some(reason) = locked {
        block = block.child(parts::caption(k, reason));
    }
    if let Some(issue) = issue {
        block = block.child(parts::issue(k, issue));
    }
    block
}

fn topic_field(s: &AppState, k: &Kit, issue: Option<&str>) -> El {
    parts::line_field(
        k,
        LineFieldSpec {
            key: TOPIC_KEY,
            label: "Topic",
            placeholder: "sensors/office/temperature",
            issue,
        },
        &s.publish.composer.topic,
        |s: &mut AppState| &mut s.publish.composer.topic,
        field_keys,
        |_: &mut AppState, _: &mut Tx| {},
    )
    .key(format!("{TOPIC_KEY}-group"))
}

fn qos_switch(s: &AppState, k: &Kit) -> El {
    let picked = s.publish.composer.qos;
    let level = QOS_CHOICES
        .iter()
        .position(|qos| *qos == picked)
        .unwrap_or_default();
    let switch = parts::choice_switch(
        k,
        QOS_KEY,
        "QoS",
        &QOS_LABELS,
        level,
        true,
        |s: &mut AppState, index: usize, _: &mut Tx| {
            if let Some(qos) = QOS_CHOICES.get(index) {
                s.publish.composer.qos = *qos;
            }
        },
    );
    col()
        .gap(SPACE_XS)
        .w_full()
        .child(parts::field_label(k, "QoS").a11y_hidden())
        .child(named_control(switch, QOS_KEY))
}

fn retain_switch(s: &AppState, k: &Kit) -> El {
    let on = s.publish.composer.retain;
    let switch = parts::labeled_switch(
        k,
        RETAIN_KEY,
        "Retain",
        LabelSide::Trailing,
        on,
        |s: &mut AppState| s.publish.composer.retain = !s.publish.composer.retain,
    );
    let block = col().gap(SPACE_XS).w_full().child(switch);
    if !on {
        return block;
    }
    block.child(parts::reveal(parts::caption(
        k,
        "A retained message replaces the topic's last one; an empty retained message clears it.",
    )))
}
