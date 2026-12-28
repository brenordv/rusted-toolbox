//! The window in each state it can rest in, at a given size: what the sweeps walk and the
//! journeys start from.

use super::builders::{
    self, HOME_BROKER, answered, archived, at, broker_lost, broker_up, compose, home_config,
    listing, message, profile_home, publish, publish_at, publish_ended, publish_progress, received,
    state, stats_of, with_profiles,
};
use super::services::ServiceCall;
use super::{Harness, shared};
use crate::archive::ArchiveInput;
use crate::read::ReadInput;
use crate::state::{AppState, Input, Section};
use crate::views::publish::sidebar::{COUNT_KEY, TARGET_KEY};
use crate::views::publish::{PUBLISH_KEY, TEMPLATE_KEYS};
use crate::views::{CONNECT_KEY, PASSWORD_KEY, PILL_KEY, TLS_KEY, USERNAME_KEY};
use chrono::TimeDelta;
use common_capture::filters::CaptureFilters;
use common_capture::stats::{StatsSnapshot, StatsTracker};
use common_capture_store::config_file::ConfigLoad;
use common_capture_store::export::{DiskWriteConfig, DiskWriteMode, ExportOutcome};
use common_capture_store::paths::DataPaths;
use common_capture_store::search::{SearchCursor, SearchQuery};
use common_capture_store::workspace::ProfileEntry;
use common_gui_capture::quit::STILL_FINISHING_AFTER;
use common_gui_capture::views::profiles::{NEW_PROFILE_KEY, NEW_PROFILE_SAVE_KEY};
use common_gui_rune::notices::{ToastInput, ToastKind};
use common_gui_rune::tokens::SIDEBAR_MAX;
use mqtt_core::config::MqttConfig;
use mqtt_core::link::IncomingPublish;
use mqtt_core::models::ReceivedMessage;
use mqtt_core::publisher::PublishEnd;
use mqtt_core::session::{MessageSink, SessionCommand, SessionEnd, SessionEvent};
use mqtt_core::storage::archive::{ArchiveSink, open_archive};
use std::num::NonZeroUsize;
use tokio::sync::mpsc;

/// The profile picker's button.
pub const PICKER: &str = "profile-picker-trigger";

/// A failure text far past what the window shows in place.
pub fn long_error() -> String {
    "the broker sent an answer nobody expected; ".repeat(50)
}

pub fn not_connected(size: (f32, f32)) -> Harness {
    Harness::new(state(), size)
}

pub fn preparing(size: (f32, f32)) -> Harness {
    let mut h = not_connected(size);
    h.deliver(Input::ConnectPressed);
    h
}

/// A window whose session waits for the broker's first answer, with its id and commands.
pub fn session(size: (f32, f32)) -> (Harness, u64, mpsc::Receiver<SessionCommand>) {
    let mut h = not_connected(size);
    let (id, commands) = h.start_session();
    (h, id, commands)
}

pub fn connecting(size: (f32, f32)) -> Harness {
    session(size).0
}

pub fn retrying(size: (f32, f32)) -> Harness {
    let (mut h, id, _) = session(size);
    h.session_events(id, vec![broker_lost("connection refused")]);
    h
}

pub fn retrying_long(size: (f32, f32)) -> Harness {
    let (mut h, id, _) = session(size);
    h.session_events(id, vec![broker_lost(&long_error())]);
    h
}

/// A connected window whose broker refused one of two topic filters.
pub fn connected(size: (f32, f32)) -> Harness {
    let (mut h, id, _) = session(size);
    h.session_events(id, vec![broker_up(false, 0), answered(1, 1)]);
    h
}

/// The longest topic MQTT allows, in bytes.
pub const LONGEST_TOPIC: usize = 65_535;

/// A topic of [`LONGEST_TOPIC`] bytes.
pub fn longest_topic() -> String {
    "site/hall/line/"
        .chars()
        .cycle()
        .take(LONGEST_TOPIC)
        .collect()
}

/// A connected window with `events` on the screen, its topic filter granted.
pub fn reading(size: (f32, f32), events: Vec<SessionEvent>) -> (Harness, u64) {
    let (mut h, id, _) = session(size);
    h.session_events(id, vec![broker_up(false, 0), answered(1, 0)]);
    h.rows_land(id, events);
    h.take_calls();
    (h, id)
}

/// The topic the statistics count [`longest_topic`] under.
pub fn longest_counted_topic() -> String {
    let tracker = StatsTracker::new(at());
    tracker.record_received(&longest_topic(), at(), None);
    let counted = tracker.snapshot().per_source.into_keys().next();
    counted.unwrap_or_else(|| panic!("the tracker counted no topic"))
}

/// The live list at its tallest: a broker that refused a topic filter, numbers of many digits, a
/// window that fell behind, and 40 rows, the last one with the longest topic, a payload that is
/// not valid UTF-8, and a sequence of 19 digits.
pub fn live_list(size: (f32, f32)) -> Harness {
    let (mut h, id, _) = session(size);
    let stats = StatsSnapshot {
        ui_dropped: 12_345,
        filtered_out: 123_456_789,
        ..stats_of(
            (0..600)
                .map(|n| (format!("site/line/{n:03}"), 123_456 + n))
                .chain([(longest_counted_topic(), 987_654_321)]),
        )
    };
    let rows = (1..40).map(|n| message("site/hall/line", n));
    let last = received(
        IncomingPublish {
            retain: true,
            ..publish(&longest_topic(), b"\xffopen")
        },
        i64::MAX,
    );
    h.session_events(id, vec![broker_up(false, 0), answered(1, 1)]);
    h.deliver(builders::delivery_with(
        id,
        rows.chain([last]).collect(),
        Some(stats),
    ));
    h.deliver(Input::Read(ReadInput::ListFlush));
    h.deliver(Input::Tick(at()));
    h.take_calls();
    h
}

/// [`live_list`] with its last row in the inspector.
pub fn inspecting(size: (f32, f32)) -> Harness {
    let mut h = live_list(size);
    h.press(&format!("s{}", i64::MAX));
    h
}

/// [`live_list`] with the popover of the Received tile open.
pub fn topics_open(size: (f32, f32)) -> Harness {
    let mut h = live_list(size);
    h.press("stat-received");
    h
}

pub fn finishing(size: (f32, f32)) -> Harness {
    let mut h = connected(size);
    h.deliver(Input::DisconnectPressed);
    h
}

/// A cursor of a real archive; what it points to does not matter to the pages built here.
pub fn cursor() -> SearchCursor {
    let root = tempfile::tempdir().unwrap();
    let archive = open_archive(&DataPaths::new(root.path().join("data"))).unwrap();
    let no_files = DiskWriteConfig {
        mode: DiskWriteMode::Off,
        inbound_dir: root.path().join("inbound"),
        content_only: false,
    };
    let sink = ArchiveSink::new(archive.clone(), no_files, CaptureFilters::default());
    let store = async {
        for n in 0..2 {
            let received = ReceivedMessage::from_publish(publish("home/door", b"open"), at());
            assert_eq!(sink.store(received).await.unwrap().sequence, n + 1);
        }
    };
    tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap()
        .block_on(store);
    let query = SearchQuery {
        limit: NonZeroUsize::new(1),
        ..SearchQuery::default()
    };
    archive.search(&query, &|_| true).unwrap().next.unwrap()
}

/// The topic of the rows of [`searched`].
pub const SEARCHED_TOPIC: &str = "home/kitchen/temperature";

/// The Export section after a search whose first 300 matches loaded and more follow.
pub fn searched(size: (f32, f32)) -> Harness {
    let mut h = not_connected(size);
    h.section_chord(Section::Export);
    h.press("archive-search-button");
    let items = (1..=300).map(|n| archived(SEARCHED_TOPIC, n)).collect();
    h.answer_archive(items, Some(cursor()));
    h
}

/// The Export section before its first search.
pub fn export_section(size: (f32, f32)) -> Harness {
    let mut h = not_connected(size);
    h.section_chord(Section::Export);
    h
}

/// The Export section while its first search runs.
pub fn searching(size: (f32, f32)) -> Harness {
    let mut h = export_section(size);
    h.press("archive-search-button");
    h
}

/// [`searched`] with its first match in the inspector.
pub fn searched_inspecting(size: (f32, f32)) -> Harness {
    let mut h = searched(size);
    h.press("s1");
    h
}

/// [`searched`] while an export of every match runs.
pub fn bulk_running(size: (f32, f32)) -> Harness {
    let mut h = searched(size);
    h.press("bulk-export");
    h
}

/// [`searched`] after its export ended with `result`.
pub fn bulk_ended(size: (f32, f32), result: Result<ExportOutcome, String>) -> Harness {
    let mut h = bulk_running(size);
    h.deliver(Input::Archive(ArchiveInput::BulkDone {
        export: 1,
        elapsed_ms: 1,
        result,
    }));
    h
}

pub fn bulk_done(size: (f32, f32)) -> Harness {
    let outcome = ExportOutcome {
        exported: 300,
        ..ExportOutcome::default()
    };
    bulk_ended(size, Ok(outcome))
}

/// The Export section with an archive that could not be searched, for a long reason.
pub fn archive_unreadable(size: (f32, f32)) -> Harness {
    let mut h = searching(size);
    h.deliver(Input::Archive(ArchiveInput::PageLoaded {
        generation: 1,
        elapsed_ms: 1,
        result: Err(long_error()),
    }));
    h
}

/// Turns the wheel over the element keyed `key` until its content is at its end.
pub fn wheel_to_the_end(h: &mut Harness, key: &str) {
    let [x, y, width, height] = shared::rect(&h.rt, key);
    for _ in 0..40 {
        h.rt.wheel(x + width / 2.0, y + height / 2.0, -2_000.0);
        h.rt.frame(shared::FRAME);
    }
    shared::settle(&mut h.rt);
}

/// The Publish section with "21.4" composed for `home/office`.
pub fn composed(size: (f32, f32)) -> Harness {
    let mut s = state();
    compose(&mut s, "home/office", "21.4");
    let mut h = Harness::new(s, size);
    h.section_chord(Section::Publish);
    h
}

/// Picks the pacing labeled `label` in the Publish sidebar.
pub fn pick_pacing(h: &mut Harness, label: &str) {
    h.press("publish-pacing-trigger");
    h.press_named("publish-pacing-content", label);
}

/// [`composed`] after a press on Publish that a count of zero refused.
pub fn publish_refused(size: (f32, f32)) -> Harness {
    let mut h = composed(size);
    h.type_into(COUNT_KEY, "0");
    h.press(PUBLISH_KEY);
    h
}

/// [`composed`] while its first run has the message with the broker, not yet confirmed.
pub fn publishing(size: (f32, f32)) -> Harness {
    let mut h = composed(size);
    h.press(PUBLISH_KEY);
    h.deliver(publish_at(1, publish_progress(1, 0)));
    h
}

pub fn published(size: (f32, f32)) -> Harness {
    let mut h = publishing(size);
    h.deliver(publish_ended(1, 1, PublishEnd::Completed));
    h
}

pub fn publish_failed_long(size: (f32, f32)) -> Harness {
    let mut h = publishing(size);
    h.deliver(publish_ended(1, 0, PublishEnd::Failed(long_error())));
    h
}

/// The Publish section with a template and its sample.
pub fn template(size: (f32, f32)) -> Harness {
    let mut s = state();
    compose(
        &mut s,
        "home/office",
        "{\"id\": {{random.integer min=1 max=9}}}",
    );
    s.publish.composer.common.set_template(true);
    let mut h = Harness::new(s, size);
    h.section_chord(Section::Publish);
    h
}

pub fn placeholders_open(size: (f32, f32)) -> Harness {
    let mut h = template(size);
    h.press(TEMPLATE_KEYS.placeholders);
    h
}

/// The sheet that sets the broker a publish goes to.
pub fn publish_sheet(size: (f32, f32)) -> Harness {
    let mut h = Harness::new(with_profiles(state()), size);
    h.section_chord(Section::Publish);
    h.press(TARGET_KEY);
    answer_listing(&mut h, Ok(listing()));
    h
}

/// [`publish_sheet`] with [`HOME_BROKER`] open and `topics` as its topic filters.
pub fn home_publish_sheet(size: (f32, f32), topics: &str) -> Harness {
    let mut h = publish_sheet(size);
    let request = pick(&mut h, HOME_BROKER);
    h.deliver(Input::ProfileLoaded {
        request,
        result: Ok(ConfigLoad::Loaded(Box::new(home_config()))),
    });
    h.rt.state.form.topics.replace_text(topics);
    h.take_calls();
    h
}

/// The window after a connect whose prepare failed with `error`.
pub fn failed_with(size: (f32, f32), error: &str) -> Harness {
    let mut h = preparing(size);
    h.take_calls();
    let attempt = match &h.state().connection {
        crate::state::ConnectionState::Connecting { attempt, .. } => *attempt,
        other => panic!("not preparing: {other:?}"),
    };
    h.deliver(Input::SessionReady {
        attempt,
        result: Err(error.to_owned()),
    });
    h
}

pub fn failed(size: (f32, f32)) -> Harness {
    failed_with(size, "the archive is in use by another mqtt")
}

pub fn failed_long(size: (f32, f32)) -> Harness {
    failed_with(size, &long_error())
}

/// The window after a session that connected and then failed for good.
pub fn session_stopped(size: (f32, f32)) -> Harness {
    let (mut h, id, _) = session(size);
    h.session_events(id, vec![broker_up(false, 0)]);
    h.deliver(builders::done(
        id,
        SessionEnd::Failed("the archive is full".to_owned()),
        1,
    ));
    h
}

/// The window reopened because a closed session's message files take too long.
pub fn still_finishing(size: (f32, f32)) -> Harness {
    let mut h = connected(size);
    let closed = h.now();
    h.deliver(Input::WindowClosed(closed));
    h.deliver(Input::Tick(
        closed + STILL_FINISHING_AFTER + TimeDelta::seconds(1),
    ));
    h
}

pub fn popover(size: (f32, f32)) -> Harness {
    let mut h = failed_long(size);
    h.press(PILL_KEY);
    h
}

pub fn details(size: (f32, f32)) -> Harness {
    let mut h = failed_long(size);
    h.press("failure-details");
    h
}

/// Three danger toasts whose texts are cut in place.
pub fn toasts(size: (f32, f32)) -> Harness {
    let mut h = not_connected(size);
    for n in 0..3 {
        shared::deliver(&mut h.rt, move |s, tx| {
            s.toast(ToastKind::Danger, format!("{n}: {}", long_error()));
            tx.animated();
            true
        });
    }
    h
}

/// [`toasts`] fanned out.
pub fn toasts_fanned(size: (f32, f32)) -> Harness {
    let mut h = toasts(size);
    h.deliver(Input::Toast(ToastInput::Hotkey));
    h
}

/// The sheet opened from the empty state of `s`, its workspace listed as `listed`.
pub fn sheet_over(
    s: AppState,
    size: (f32, f32),
    listed: Result<Vec<ProfileEntry<MqttConfig>>, String>,
) -> Harness {
    let mut h = Harness::new(s, size);
    h.press("empty-connect");
    answer_listing(&mut h, listed);
    h
}

/// Answers the listing the sheet asked for.
pub fn answer_listing(h: &mut Harness, result: Result<Vec<ProfileEntry<MqttConfig>>, String>) {
    let request = h.take_calls().into_iter().find_map(|call| match call {
        ServiceCall::ListProfiles { request, .. } => Some(request),
        _ => None,
    });
    let Some(request) = request else {
        panic!("the sheet asked for no listing");
    };
    h.deliver(Input::ProfilesListed { request, result });
}

/// The sheet of a first launch: a workspace with no profiles.
pub fn first_sheet(size: (f32, f32)) -> Harness {
    sheet_over(with_profiles(state()), size, Ok(Vec::new()))
}

/// The sheet over the listed test workspace, with no profile open.
pub fn profiles_sheet(size: (f32, f32)) -> Harness {
    sheet_over(with_profiles(state()), size, Ok(listing()))
}

pub fn picker_open(size: (f32, f32)) -> Harness {
    let mut h = profiles_sheet(size);
    h.press(PICKER);
    h
}

/// The options of the open picker's list.
pub fn picker_options(h: &Harness) -> Vec<String> {
    let list = shared::element(&h.rt, "profile-picker-content").path;
    h.rt.elements()
        .into_iter()
        .filter(|element| element.role == "option" && element.path.starts_with(&list))
        .filter_map(|element| element.label)
        .collect()
}

/// Picks the profile labeled `label` in the open sheet and returns its load's request.
pub fn pick(h: &mut Harness, label: &str) -> u64 {
    h.press(PICKER);
    h.press_named("profile-picker-content", label);
    match h.take_calls().as_slice() {
        [ServiceCall::LoadProfile { request, .. }] => *request,
        other => panic!("expected one LoadProfile, got {other:?}"),
    }
}

/// The sheet with [`HOME_BROKER`] open: a stored password and a plain connection.
pub fn home_sheet(size: (f32, f32)) -> Harness {
    let mut h = profiles_sheet(size);
    let request = pick(&mut h, HOME_BROKER);
    h.deliver(Input::ProfileLoaded {
        request,
        result: Ok(ConfigLoad::Loaded(Box::new(home_config()))),
    });
    h.take_calls();
    h
}

/// The sheet of an open profile whose stored password belongs to another user name, after a
/// Connect that asked for the password again.
pub fn password_asked_sheet(size: (f32, f32)) -> Harness {
    let mut h = home_sheet(size);
    h.type_into(USERNAME_KEY, "writer");
    h.press(CONNECT_KEY);
    h
}

/// The sheet after a pick whose load failed with a long reason.
pub fn load_failed(size: (f32, f32)) -> Harness {
    let mut h = profiles_sheet(size);
    let request = pick(&mut h, HOME_BROKER);
    h.deliver(Input::ProfileLoaded {
        request,
        result: Err(format!(
            "'{}' is an mqtt config, but it is not valid: {}",
            profile_home(HOME_BROKER).dir().display(),
            long_error()
        )),
    });
    h
}

/// The sheet while a connect cancelled during its prepare holds the data folder.
pub fn locked_sheet(size: (f32, f32)) -> Harness {
    let mut h = Harness::new(with_profiles(state()), size);
    h.deliver(Input::ConnectPressed);
    h.deliver(Input::DisconnectPressed);
    h.take_calls();
    h.press("empty-connect");
    answer_listing(&mut h, Ok(listing()));
    h
}

/// The sheet with every field wrong and every group at its tallest.
pub fn issues_sheet(size: (f32, f32)) -> Harness {
    let mut s = with_profiles(state());
    s.form.host.replace_text("mqtt://broker.example");
    s.form.port.replace_text("70000");
    s.form.topics.replace_text("home/#/kitchen");
    s.form.ca_file = Some("a/long/path/to/the/certificates/of/this/site/ca.crt".to_owned());
    s.form.data_folder = String::new();
    s.form.disk_write = DiskWriteMode::AtEnd;
    s.form.received_msg_path.replace_text("");
    let mut h = sheet_over(s, size, Ok(listing()));
    h.press(TLS_KEY);
    h.type_into(PASSWORD_KEY, "marker-7");
    h.deliver(Input::ConnectPressed);
    h
}

/// The sheet with a password that would cross the network in the clear.
pub fn plain_password_sheet(size: (f32, f32)) -> Harness {
    let mut s = with_profiles(state());
    s.form.host.replace_text("broker.example");
    let mut h = sheet_over(s, size, Ok(listing()));
    h.type_into(USERNAME_KEY, "reader");
    h.type_into(PASSWORD_KEY, "marker-7");
    h
}

/// The sheet of the open profile after a save that failed with a long reason. The failure's
/// toast is closed: at the smallest window it lies over the footer's buttons.
pub fn save_failed(size: (f32, f32)) -> Harness {
    let mut h = home_sheet(size);
    h.deliver(Input::SavePressed);
    h.deliver(Input::ConfigSaved(Err(long_error())));
    h.press("toast-1-close");
    h.take_calls();
    h
}

/// The sheet of the open profile with a data folder about 300 characters deep.
pub fn deep_folder_sheet(size: (f32, f32)) -> Harness {
    let mut h = home_sheet(size);
    h.rt.state.form.data_folder = ["a-data-folder-nested-under-another-one"; 7].join("/");
    h.rt.invalidate();
    shared::settle(&mut h.rt);
    h
}

/// A connected window with the sidebar dragged to its widest.
pub fn widest_sidebar(size: (f32, f32)) -> Harness {
    let mut h = connected(size);
    h.rt.state.sidebar.set_width(SIDEBAR_MAX);
    h.rt.invalidate();
    shared::settle(&mut h.rt);
    h
}

pub fn saving(size: (f32, f32)) -> Harness {
    let mut h = home_sheet(size);
    h.deliver(Input::SavePressed);
    h.take_calls();
    h
}

/// The open Save as profile row after a press with a name against the rules.
pub fn new_profile_row(size: (f32, f32)) -> Harness {
    let mut h = home_sheet(size);
    h.press(NEW_PROFILE_KEY);
    h.type_into(
        common_gui_capture::views::profiles::NEW_PROFILE_NAME_KEY,
        "second floor",
    );
    h.press(NEW_PROFILE_SAVE_KEY);
    h
}
