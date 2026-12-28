use super::sweep_tests::shard;
use super::{Harness, lists, shared};
use crate::views::REFUSED_KEY;
use crate::views::publish::PHASE_KEY;
use common_gui_rune::tokens::WORKSPACE_SIZE;

/// The keyed parts of the window that announce their text by themselves. None of them holds a
/// count that goes up, or a text that follows what the user types.
const ANNOUNCED: [&str; 16] = [
    "retrying-status",
    REFUSED_KEY,
    PHASE_KEY,
    "bulk-phase",
    "profile-note",
    "host-issue",
    "port-issue",
    "topics-issue",
    "archive-topic-issue",
    "time-start-issue",
    "time-end-issue",
    "rules-text-issue",
    "new-profile-name-issue",
    "toast-1",
    "toast-2",
    "toast-3",
];

/// The labels of an issue's text, which the kit announces under a field.
const FIELD_ISSUE: &str = "error";

/// What the window announces by itself: the key and the name of each live region.
fn announced(h: &Harness) -> Vec<(String, String)> {
    let tree = h.a11y();
    shared::a11y_nodes(&tree)
        .into_iter()
        .filter(|node| {
            lists(node, "states", "live-polite") || lists(node, "states", "live-assertive")
        })
        .filter_map(|node| {
            let name = node["name"].as_str()?;
            Some((
                node["key"].as_str().unwrap_or_default().to_owned(),
                name.to_owned(),
            ))
        })
        .collect()
}

#[rstest::rstest]
fn no_state_announces_a_count_or_a_text_that_follows_the_typing(#[values(0, 1, 2, 3)] part: usize) {
    let mut others = Vec::new();
    for row in shard(part) {
        let h = (row.build)(WORKSPACE_SIZE);
        for (key, name) in announced(&h) {
            if key != FIELD_ISSUE && !ANNOUNCED.contains(&key.as_str()) {
                others.push(format!("{}: {key:?} announces {name:?}", row.name));
            }
        }
    }

    assert!(others.is_empty(), "{others:#?}");
}
