//! The Read section while a session captures: the stats strip, the list toolbar with the quick
//! search, the message list, and the inspector.

pub mod rules;
mod strip;

pub use strip::PARTITIONS_SCROLL_KEY;

use super::message_list::READ_LIST;
use super::sections;
use crate::app::dispatch;
use crate::read::ReadInput;
use crate::state::{AppState, Input, ListSection};
use common_gui_capture::list::LiveList;
use common_gui_capture::search::SearchState;
use common_gui_capture::views::list::message_list;
use common_gui_capture::views::search::{LiveListSlot, evicted_caption, search_bar};
use common_gui_rune::{icons, parts};
use eh_core::models::CapturedMessage;
use rune::{Cx, El, col};
use rune_kit::Kit;

/// The Read section's live list.
struct ReadList;

impl LiveListSlot<AppState, CapturedMessage> for ReadList {
    fn list(s: &AppState) -> &LiveList<CapturedMessage> {
        &s.read.list
    }

    fn list_mut(s: &mut AppState) -> &mut LiveList<CapturedMessage> {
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
    partitions: usize,
    layer: &mut Vec<El>,
) -> El {
    let list = &s.read.list;
    let mut area = col()
        .key("read-live")
        .w_full()
        .h_full()
        .min_h(0.0)
        .child(strip::strip(s, k, layer))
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
        return area.child(parts::empty_state(
            k,
            "waiting",
            &icons::ANTENNA,
            "Waiting for messages",
            &format!(
                "Reading {}. New messages appear here as they arrive.",
                sections::partitions(partitions)
            ),
            None,
        ));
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
