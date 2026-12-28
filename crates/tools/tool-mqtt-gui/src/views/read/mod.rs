//! The Read section while a session is connected: the statistics strip, the quick search, and the
//! message list.

pub mod rules;
mod strip;

pub use strip::TOPICS_SCROLL_KEY;

use super::message_list::READ_LIST;
use super::sections::topic_filters;
use crate::app::dispatch;
use crate::read::ReadInput;
use crate::state::{AppState, Input, ListSection, Subscription};
use common_gui_capture::list::LiveList;
use common_gui_capture::search::SearchState;
use common_gui_capture::views::list::message_list;
use common_gui_capture::views::search::{LiveListSlot, evicted_caption, search_bar};
use common_gui_rune::icons;
use common_gui_rune::parts::{self, StatusLines, Tone};
use common_gui_rune::tokens::{SPACE_LG, SPACE_SM};
use mqtt_core::models::MqttMessage;
use rune::{Cx, El, col};
use rune_kit::Kit;

/// The caption that says the broker refused topic filters.
pub const REFUSED_KEY: &str = "refused-filters";

/// The Read section's live list.
struct ReadList;

impl LiveListSlot<AppState, MqttMessage> for ReadList {
    const WRAPS: bool = true;

    fn list(s: &AppState) -> &LiveList<MqttMessage> {
        &s.read.list
    }

    fn list_mut(s: &mut AppState) -> &mut LiveList<MqttMessage> {
        &mut s.read.list
    }

    fn edited(s: &mut AppState) {
        dispatch(s, Input::Read(ReadInput::SearchEdited));
    }

    fn cleared(s: &mut AppState) {
        dispatch(s, Input::Read(ReadInput::SearchCleared));
    }
}

pub fn content(
    s: &AppState,
    cx: &Cx<AppState>,
    k: &Kit,
    dark: bool,
    subscription: Subscription,
    layer: &mut Vec<El>,
) -> El {
    let list = &s.read.list;
    let mut area = col()
        .key("read-live")
        .w_full()
        .h_full()
        .min_h(0.0)
        .child(strip::strip(s, k, layer));
    if let Some(caption) = refused_caption(k, subscription) {
        area = area.child(caption);
    }
    area = area
        .child(search_bar::<_, _, ReadList>(s, k, READ_LIST.focus_key))
        .child(parts::hairline(k));
    if let Some(caption) = evicted_caption(k, list) {
        area = area.child(caption);
    }
    let waiting = list.rows().displayed().is_empty()
        && match list.search() {
            SearchState::Off => true,
            SearchState::Active { .. } => false,
        };
    if waiting {
        return area.child(waiting_for_messages(k, subscription));
    }
    area.child(message_list(
        s,
        cx,
        dark,
        ListSection::Read,
        &READ_LIST,
        None,
    ))
}

/// The caption that stays for as long as the broker refuses topic filters; `None` when it
/// granted them all or has not answered.
fn refused_caption(k: &Kit, subscription: Subscription) -> Option<El> {
    let refused = match subscription {
        Subscription::Pending { .. } | Subscription::Answered { refused: 0, .. } => return None,
        Subscription::Answered { refused, .. } => refused,
    };
    Some(
        parts::status_line(
            k,
            REFUSED_KEY,
            Tone::Warning,
            StatusLines::Wrap,
            &format!(
                "The broker refused {}; see the session log.",
                topic_filters(refused)
            ),
        )
        .px(SPACE_LG)
        .pb(SPACE_SM),
    )
}

fn waiting_for_messages(k: &Kit, subscription: Subscription) -> El {
    let body = match subscription {
        Subscription::Pending { requested } => {
            format!("Subscribing to {}.", topic_filters(requested))
        }
        Subscription::Answered { granted, .. } => format!(
            "Subscribed to {}. New messages appear here as they arrive.",
            topic_filters(granted)
        ),
    };
    parts::empty_state(
        k,
        "waiting",
        &icons::ANTENNA,
        "Waiting for messages",
        &body,
        None,
    )
}
