use super::scenes::{
    PICKER, connected, connecting, deep_folder_sheet, details, failed, failed_long, finishing,
    first_sheet, home_sheet, inspecting, issues_sheet, live_list, load_failed, locked_sheet,
    new_profile_row, not_connected, password_asked_sheet, picker_open, plain_password_sheet,
    popover, preparing, profiles_sheet, retrying, retrying_long, save_failed, saving,
    session_stopped, still_finishing, toasts, topics_open, widest_sidebar,
};
use super::section_rows::SECTIONS;
use super::worst_cases::WORST;
use super::{Harness, lists, shared};
use crate::state::{AppState, SaveStatus};
use crate::views::{
    CHOOSE_CA_KEY, CONNECT_KEY, DISCONNECT_KEY, DONE_KEY as PUBLISH_SHEET_DONE_KEY,
    NO_PASSWORD_KEY, PILL_KEY, READ_METADATA_KEY, SAVE_PROFILE_KEY, SAVE_STATUS_KEY, TLS_KEY,
};
use common_gui_capture::views::profiles::{
    NEW_PROFILE_CANCEL_KEY, NEW_PROFILE_KEY, NEW_PROFILE_SAVE_KEY,
};
use common_gui_rune::notices::{COPY_KEY, DONE_KEY};
use common_gui_rune::tokens::{
    CONTENT_MIN, CONTROL_HEIGHT, INSPECTOR_MIN, LIST_ROW_HEIGHT, SIDEBAR_MIN, SPACE_SM,
    TOOLBAR_HEIGHT, WORKSPACE_MIN, WORKSPACE_SIZE,
};
use rune::accesskit::Action;
use rune::{ElementInfo, Runtime};

const INTERACTIVE: [&str; 11] = [
    "button",
    "default-button",
    "switch",
    "radio-button",
    "check-box",
    "splitter",
    "text-input",
    "multiline-text-input",
    "password-input",
    "search-input",
    "combo-box",
];

/// One state of the window: what a pointer can reach on its top layer, what shows disabled, and
/// what an overlay covers.
pub(super) struct Row {
    pub(super) name: &'static str,
    pub(super) build: fn((f32, f32)) -> Harness,
    pub(super) reachable: &'static [&'static str],
    pub(super) disabled: &'static [&'static str],
    pub(super) covered: &'static [&'static str],
}

const BEHIND: &[&str] = &["empty-connect", "connect"];

/// The newest row of the live list, whose sequence is the largest there is.
const LAST_ROW: &str = "s9223372036854775807";

const ROWS: &[Row] = &[
    Row {
        name: "not connected",
        build: not_connected,
        reachable: &["empty-connect", "connect", PILL_KEY],
        disabled: &[],
        covered: &[],
    },
    Row {
        name: "preparing",
        build: preparing,
        reachable: &[DISCONNECT_KEY, PILL_KEY],
        disabled: &[],
        covered: &[],
    },
    Row {
        name: "connecting",
        build: connecting,
        reachable: &[DISCONNECT_KEY, PILL_KEY],
        disabled: &[],
        covered: &[],
    },
    Row {
        name: "retrying",
        build: retrying,
        reachable: &[DISCONNECT_KEY, PILL_KEY],
        disabled: &[],
        covered: &[],
    },
    Row {
        name: "retrying with a long error",
        build: retrying_long,
        reachable: &["failure-details", DISCONNECT_KEY],
        disabled: &[],
        covered: &[],
    },
    Row {
        name: "connected",
        build: connected,
        reachable: &[DISCONNECT_KEY, PILL_KEY],
        disabled: &[],
        covered: &[],
    },
    Row {
        name: "live list",
        build: live_list,
        reachable: &["stat-received", LAST_ROW, DISCONNECT_KEY, PILL_KEY],
        disabled: &["apply-rules", "clear-rules"],
        covered: &[],
    },
    Row {
        name: "live list with the inspector",
        build: inspecting,
        reachable: &[
            "inspector-close",
            "copy-body",
            "copy-json",
            READ_METADATA_KEY,
            "export-message",
            LAST_ROW,
        ],
        disabled: &[],
        covered: &[],
    },
    Row {
        name: "topics popover",
        build: topics_open,
        reachable: &[],
        disabled: &[],
        covered: &[DISCONNECT_KEY, LAST_ROW],
    },
    Row {
        name: "finishing",
        build: finishing,
        reachable: &[PILL_KEY],
        disabled: &["finishing"],
        covered: &[],
    },
    Row {
        name: "failed",
        build: failed,
        reachable: &["empty-connect", "connect", PILL_KEY],
        disabled: &[],
        covered: &[],
    },
    Row {
        name: "failed with a long error",
        build: failed_long,
        reachable: &["failure-details", "empty-connect", "connect"],
        disabled: &[],
        covered: &[],
    },
    Row {
        name: "session stopped",
        build: session_stopped,
        reachable: &["empty-connect", "connect"],
        disabled: &[],
        covered: &[],
    },
    Row {
        name: "still finishing",
        build: still_finishing,
        reachable: &["force-quit", PILL_KEY],
        disabled: &["finishing"],
        covered: &[],
    },
    Row {
        name: "connection popover",
        build: popover,
        reachable: &["pill-error-details"],
        disabled: &[],
        covered: &["empty-connect"],
    },
    Row {
        name: "error details",
        build: details,
        reachable: &[COPY_KEY, DONE_KEY],
        disabled: &[],
        covered: BEHIND,
    },
    Row {
        name: "three toasts",
        build: toasts,
        reachable: &["toast-3-details", "toast-3-close", "connect", PILL_KEY],
        disabled: &[],
        covered: &[],
    },
    Row {
        name: "first sheet",
        build: first_sheet,
        reachable: &[
            NEW_PROFILE_KEY,
            TLS_KEY,
            "change-folder",
            CONNECT_KEY,
            "cancel",
        ],
        disabled: &[],
        covered: BEHIND,
    },
    Row {
        name: "sheet with profiles",
        build: profiles_sheet,
        reachable: &[PICKER, NEW_PROFILE_KEY, CONNECT_KEY, "cancel"],
        disabled: &[],
        covered: BEHIND,
    },
    Row {
        name: "profile picker open",
        build: picker_open,
        reachable: &[
            "profile-picker-content/option0",
            "profile-picker-content/option1",
            "profile-picker-content/option2",
        ],
        disabled: &[],
        covered: &[CONNECT_KEY],
    },
    Row {
        name: "sheet of an open profile",
        build: home_sheet,
        reachable: &[PICKER, SAVE_PROFILE_KEY, CONNECT_KEY, "cancel"],
        disabled: &[],
        covered: BEHIND,
    },
    Row {
        name: "sheet while a cancelled connect holds the data folder",
        build: locked_sheet,
        reachable: &[CONNECT_KEY, "cancel"],
        disabled: &[PICKER, NEW_PROFILE_KEY, "change-folder"],
        covered: BEHIND,
    },
    Row {
        name: "a profile that could not load",
        build: load_failed,
        reachable: &["profile-note-details", CONNECT_KEY, "cancel"],
        disabled: &[],
        covered: BEHIND,
    },
    Row {
        name: "sheet with every issue",
        build: issues_sheet,
        reachable: &[CHOOSE_CA_KEY, "clear-ca", "change-folder", CONNECT_KEY],
        disabled: &[],
        covered: BEHIND,
    },
    Row {
        name: "sheet with a password in the clear",
        build: plain_password_sheet,
        reachable: &[TLS_KEY, CONNECT_KEY, "cancel"],
        disabled: &[],
        covered: BEHIND,
    },
    Row {
        name: "sheet that asks for the password again",
        build: password_asked_sheet,
        reachable: &[NO_PASSWORD_KEY, SAVE_PROFILE_KEY, CONNECT_KEY, "cancel"],
        disabled: &[],
        covered: BEHIND,
    },
    Row {
        name: "a save that runs",
        build: saving,
        reachable: &[CONNECT_KEY, "cancel"],
        disabled: &[SAVE_PROFILE_KEY, PICKER, NEW_PROFILE_KEY],
        covered: BEHIND,
    },
    Row {
        name: "a save that failed",
        build: save_failed,
        reachable: &[SAVE_PROFILE_KEY, CONNECT_KEY, "cancel"],
        disabled: &[],
        covered: BEHIND,
    },
    Row {
        name: "sheet with a deep data folder",
        build: deep_folder_sheet,
        reachable: &["change-folder", CONNECT_KEY],
        disabled: &[],
        covered: BEHIND,
    },
    Row {
        name: "sidebar at its widest",
        build: widest_sidebar,
        reachable: &[DISCONNECT_KEY, PILL_KEY],
        disabled: &[],
        covered: &[],
    },
    Row {
        name: "Save as profile with a name issue",
        build: new_profile_row,
        reachable: &[NEW_PROFILE_CANCEL_KEY, NEW_PROFILE_SAVE_KEY, CONNECT_KEY],
        disabled: &[],
        covered: BEHIND,
    },
];

/// The element `spec` names: a key, or `<path part>/<key>` for a key that repeats.
fn element(rt: &Runtime<AppState>, spec: &str) -> Option<ElementInfo> {
    let (within, key) = match spec.rsplit_once('/') {
        Some((within, key)) => (Some(format!("{within}/")), key),
        None => (None, spec),
    };
    rt.elements().into_iter().find(|element| {
        !element.exiting
            && element.key.as_deref() == Some(key)
            && within
                .as_deref()
                .is_none_or(|within| element.path.contains(within))
    })
}

fn last_key(spec: &str) -> &str {
    spec.rsplit_once('/').map_or(spec, |(_, key)| key)
}

/// Whether a press on the middle of `spec` lands on it.
fn takes_a_press(spec: &str, rt: &Runtime<AppState>) -> bool {
    let Some(target) = element(rt, spec) else {
        return false;
    };
    let [x, y, w, h] = target.rect;
    rt.element_at(x + w / 2.0, y + h / 2.0)
        .is_some_and(|picked| {
            picked
                .path()
                .strip_prefix(target.path.as_str())
                .is_some_and(|rest| rest.is_empty() || rest.starts_with('/'))
        })
}

fn inside([x, y, w, h]: [f32; 4], [left, top, width, height]: [f32; 4]) -> bool {
    x >= left - 0.5 && y >= top - 0.5 && x + w <= left + width + 0.5 && y + h <= top + height + 0.5
}

fn accessibility_problems(row: &Row, h: &Harness) -> Vec<String> {
    let tree = h.a11y();
    let mut problems = Vec::new();
    for node in shared::a11y_nodes(&tree) {
        let role = node["role"].as_str().unwrap_or_default();
        let named = node["name"]
            .as_str()
            .is_some_and(|name| !name.trim().is_empty());
        if (INTERACTIVE.contains(&role) || lists(node, "actions", "focus")) && !named {
            problems.push(format!("unnamed {role} keyed {:?}", node["key"]));
        }
    }
    for (specs, pressable) in [(row.reachable, true), (row.disabled, false)] {
        for spec in specs {
            match shared::a11y_node(&tree, last_key(spec)) {
                Some(node)
                    if lists(node, "actions", "click") == pressable
                        && lists(node, "states", "disabled") != pressable => {}
                Some(node) => problems.push(format!("{spec}, pressable {pressable}: {node}")),
                None => problems.push(format!("{spec} is not in the tree")),
            }
        }
    }
    let modal = h.state().sheet.is_some() || h.state().notices().details().is_some();
    for hidden in ["content", PILL_KEY] {
        if modal && shared::a11y_node(&tree, hidden).is_some() {
            problems.push(format!("{hidden} is in the tree behind the modal"));
        }
    }
    problems
}

fn layout_problems(row: &Row, h: &mut Harness, size: (f32, f32)) -> Vec<String> {
    let window = [0.0, 0.0, size.0, size.1];
    let mut problems = Vec::new();
    let shown = row.reachable.iter().map(|spec| (spec, true));
    for (spec, pressable) in shown.chain(row.disabled.iter().map(|spec| (spec, false))) {
        h.rt.accessibility_action(last_key(spec), Action::ScrollIntoView, None);
        shared::settle(&mut h.rt);
        match element(&h.rt, spec) {
            Some(target) if !inside(target.rect, window) => {
                problems.push(format!(
                    "{spec} is not inside the window: {:?}",
                    target.rect
                ));
            }
            Some(_) if pressable && !takes_a_press(spec, &h.rt) => {
                problems.push(format!("something covers {spec}"));
            }
            Some(_) => {}
            None => problems.push(format!("{spec} is not mounted")),
        }
    }
    for spec in row.covered {
        if element(&h.rt, spec).is_none() {
            problems.push(format!("{spec} is not mounted under the overlay"));
        } else if takes_a_press(spec, &h.rt) {
            problems.push(format!("{spec} is reachable under the overlay"));
        }
    }
    if let Some(content) = element(&h.rt, "content") {
        let [x, _, w, _] = content.rect;
        if x < SIDEBAR_MIN - 0.5 || w < CONTENT_MIN - 0.5 {
            problems.push(format!("the content starts at {x} and is {w} wide"));
        }
    }
    if let Some(stack) = element(&h.rt, "toast-stack")
        && stack.rect[1] < TOOLBAR_HEIGHT + SPACE_SM - 0.5
    {
        problems.push(format!("the toasts reach y {}", stack.rect[1]));
    }
    for (key, least_width, least_height) in LEAST {
        if let Some(part) = element(&h.rt, key) {
            let [_, _, w, h] = part.rect;
            if !inside(part.rect, window) || w < least_width - 0.5 || h < least_height - 0.5 {
                problems.push(format!("{key} is at {:?}", part.rect));
            }
        }
    }
    problems.extend(footer_problems(&h.rt));
    problems
}

/// The parts that stay whole inside the window in each state that shows them, with the least
/// width and height of each.
const LEAST: [(&str, f32, f32); 4] = [
    ("read-list", CONTENT_MIN, LIST_ROW_HEIGHT),
    ("archive-list", CONTENT_MIN, LIST_ROW_HEIGHT),
    ("publish-action-row", CONTENT_MIN, CONTROL_HEIGHT),
    ("inspector-scroll", INSPECTOR_MIN, LIST_ROW_HEIGHT),
];

/// The sheet's footer from left to right.
const FOOTER: [&str; 5] = [
    "cancel",
    SAVE_STATUS_KEY,
    SAVE_PROFILE_KEY,
    CONNECT_KEY,
    PUBLISH_SHEET_DONE_KEY,
];

/// What is wrong with the open sheet's footer: a part outside the sheet's panel, one that
/// reaches into the part after it, or a save status that is due and has no width.
fn footer_problems(rt: &Runtime<AppState>) -> Vec<String> {
    let Some(panel) = element(rt, "connect-dialog") else {
        return Vec::new();
    };
    let shown: Vec<(&str, [f32; 4])> = FOOTER
        .iter()
        .filter_map(|key| element(rt, key).map(|part| (*key, part.rect)))
        .collect();
    let mut problems = Vec::new();
    let status_due = match &rt.state.save_status {
        SaveStatus::Idle => false,
        SaveStatus::Saving(_) | SaveStatus::Saved | SaveStatus::Failed(_) => true,
    };
    if status_due && element(rt, SAVE_STATUS_KEY).is_none_or(|status| status.rect[2] <= 0.5) {
        problems.push("the save status does not show".to_owned());
    }
    for (key, rect) in &shown {
        if !inside(*rect, panel.rect) {
            problems.push(format!("{key} is not inside the sheet"));
        }
    }
    for pair in shown.windows(2) {
        let (key, [x, _, w, _]) = pair[0];
        let (next, [next_x, ..]) = pair[1];
        if x + w > next_x + 0.5 {
            problems.push(format!("{key} reaches into {next}"));
        }
    }
    problems
}

/// The table runs in this many shards, so the test runner spreads it over its threads; the
/// `#[values]` lists below name each shard once.
const SHARDS: usize = 4;

/// The states of the window at rest.
pub(super) fn rows() -> impl Iterator<Item = &'static Row> {
    ROWS.iter().chain(SECTIONS)
}

pub(super) fn shard(part: usize) -> impl Iterator<Item = &'static Row> {
    rows().chain(WORST).skip(part).step_by(SHARDS)
}

#[rstest::rstest]
fn every_state_names_its_controls_and_marks_what_it_disables(#[values(0, 1, 2, 3)] part: usize) {
    let mut problems = Vec::new();
    for row in shard(part) {
        let h = (row.build)(WORKSPACE_SIZE);
        for problem in accessibility_problems(row, &h) {
            problems.push(format!("{}: {problem}", row.name));
        }
    }

    assert!(problems.is_empty(), "{problems:#?}");
}

#[rstest::rstest]
#[case::smallest(WORKSPACE_MIN)]
#[case::default_size(WORKSPACE_SIZE)]
fn every_state_keeps_its_actions_on_screen_and_uncovered(
    #[case] size: (f32, f32),
    #[values(0, 1, 2, 3)] part: usize,
) {
    let mut problems = Vec::new();
    for row in shard(part) {
        let mut h = (row.build)(size);
        for problem in layout_problems(row, &mut h, size) {
            problems.push(format!("{}: {problem}", row.name));
        }
    }

    assert!(problems.is_empty(), "{problems:#?}");
}

#[test]
fn the_window_itself_does_not_scroll_at_its_smallest() {
    for row in rows() {
        let h = (row.build)(WORKSPACE_MIN);

        let shell = shared::rect(&h.rt, "shell");

        assert_eq!(
            [shell[2], shell[3]],
            [WORKSPACE_MIN.0, WORKSPACE_MIN.1],
            "{}",
            row.name
        );
    }
}

#[test]
fn the_pill_is_a_button_that_announces_nothing_by_itself() {
    let h = connected(WORKSPACE_SIZE);

    let tree = h.a11y();
    let pill = shared::a11y_node(&tree, PILL_KEY).unwrap();

    assert_eq!(pill["role"], "button");
    assert_eq!(pill["name"], "Connection: Connected · 1 topic filter");
    assert!(!lists(pill, "states", "live-polite"), "{pill}");
}

#[test]
fn the_sheets_controls_carry_their_visible_names() {
    let h = first_sheet(WORKSPACE_SIZE);
    let tree = h.a11y();

    let counts = [
        "Host",
        "Port",
        "Use TLS",
        "User name (optional)",
        "Password",
        "Topic filters",
        "QoS",
    ]
    .map(|name| {
        let named = shared::a11y_nodes(&tree)
            .into_iter()
            .filter(|node| node["name"] == name)
            .count();
        (name, named)
    });

    assert!(counts.iter().all(|(_, named)| *named == 1), "{counts:?}");
}

#[test]
fn connect_is_the_sheets_default_button() {
    let h = first_sheet(WORKSPACE_SIZE);

    let tree = h.a11y();

    assert_eq!(
        shared::a11y_node(&tree, CONNECT_KEY).map(|node| node["role"].clone()),
        Some("default-button".into())
    );
}
