//! The headless test harness: the app's real view in Rune's `Runtime`, with recording services,
//! a virtual clock, and the helpers the journeys, sweeps, and view tests share. The steps come
//! from `common_gui_rune::test_harness`; this adds what mqtt-gui's state needs.
//!
//! Test support only (`cfg(test)` or the dev-only `test-harness` feature): helpers panic on a
//! failed expectation, which fails the test that called them.

pub mod builders;
pub mod services;

#[cfg(test)]
mod a11y_tests;
#[cfg(test)]
mod area_tests;
#[cfg(test)]
mod export_tests;
#[cfg(test)]
mod journey_tests;
#[cfg(test)]
mod key_tests;
#[cfg(test)]
mod profile_tests;
#[cfg(test)]
mod publish_layout_tests;
#[cfg(test)]
mod publish_sign_in_tests;
#[cfg(test)]
mod publish_tests;
#[cfg(test)]
mod read_tests;
#[cfg(test)]
mod read_value_tests;
#[cfg(test)]
pub(crate) mod scenes;
#[cfg(test)]
mod section_rows;
#[cfg(test)]
mod sequence_tests;
#[cfg(test)]
mod sheet_tests;
#[cfg(test)]
mod small_window_tests;
#[cfg(test)]
mod sweep_tests;
#[cfg(test)]
mod worst_cases;

use crate::archive::PageRequest;
use crate::publish::PublishRequest;
use crate::read::ReadInput;
use crate::state::{AppState, Input, Section};
use crate::views::{view, window_key};
use chrono::{DateTime, TimeDelta, Utc};
use common_capture_store::search::SearchCursor;
use common_gui_capture::bridge::test_support::detached_session;
use common_gui_capture::runtime::ShellApp;
use common_gui_rune::test_harness as shared;
use mqtt_core::models::MqttMessage;
use mqtt_core::session::{SessionCommand, SessionEvent};
use rune::clipboard::MemoryClipboard;
use rune::rune_a11y::Action;
use rune::{FileDialogKind, Key, KeyEvent, Mods, Runtime};
use serde_json::Value;
use services::{CallLog, ServiceCall};
use std::path::Path;
use tokio::sync::mpsc;

/// Whether `node` lists `word` under `field` (`states` or `actions`).
pub fn lists(node: &Value, field: &str, word: &str) -> bool {
    node[field]
        .as_array()
        .is_some_and(|words| words.iter().any(|w| w.as_str() == Some(word)))
}

/// The app's view in a headless runtime with recording services and a virtual clock. Inputs a
/// background task would post go through [`Harness::deliver`]; nothing waits on the wall clock.
pub struct Harness {
    pub rt: Runtime<AppState>,
    calls: CallLog,
    clock: DateTime<Utc>,
    tokio: tokio::runtime::Runtime,
    clipboard: MemoryClipboard,
}

impl Harness {
    /// `state` at `size`, with fresh recording services, the window's key handler, and an
    /// in-memory clipboard.
    ///
    /// # Panics
    /// When no tokio runtime can be built.
    pub fn new(mut state: AppState, size: (f32, f32)) -> Self {
        let calls = builders::record(&mut state);
        let mut rt = shared::runtime_with_keys(state, view, window_key, size);
        let clipboard = shared::use_memory_clipboard(&mut rt);
        Self {
            rt,
            calls,
            clipboard,
            clock: Utc::now(),
            tokio: tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build()
                .unwrap_or_else(|error| panic!("a test tokio runtime: {error}")),
        }
    }

    /// The virtual clock's current instant.
    pub fn now(&self) -> DateTime<Utc> {
        self.clock
    }

    /// Scrolls the element keyed `key` into view and presses it with the pointer.
    ///
    /// # Panics
    /// When nothing is keyed `key`.
    pub fn press(&mut self, key: &str) {
        self.scroll_to(key);
        shared::press(&mut self.rt, key);
    }

    fn scroll_to(&mut self, key: &str) {
        self.rt
            .accessibility_action(key, Action::ScrollIntoView, None);
        shared::settle(&mut self.rt);
    }

    /// Presses the element labeled `name` inside the element keyed `within`, for a control the
    /// kit builds without a key.
    ///
    /// # Panics
    /// When nothing keyed `within` holds an element labeled `name`.
    pub fn press_named(&mut self, within: &str, name: &str) {
        let inside = format!("{}/", shared::element(&self.rt, within).path);
        let Some(target) = self.rt.elements().into_iter().find(|element| {
            !element.exiting
                && element.label.as_deref() == Some(name)
                && element.path.starts_with(&inside)
        }) else {
            panic!("nothing labeled {name} inside {within}");
        };
        let [x, y, w, h] = target.rect;
        self.rt.pointer_down(x + w / 2.0, y + h / 2.0);
        self.rt.pointer_up(x + w / 2.0, y + h / 2.0);
        shared::settle(&mut self.rt);
    }

    /// The text the app last copied, from the harness's in-memory clipboard.
    pub fn clipboard_text(&self) -> Option<String> {
        shared::clipboard_text(&self.clipboard)
    }

    /// Moves focus to `key` as an assistive client does.
    ///
    /// # Panics
    /// When `key` takes no focus.
    pub fn focus(&mut self, key: &str) {
        assert!(
            self.rt.accessibility_action(key, Action::Focus, None),
            "{key} takes no focus"
        );
        shared::settle(&mut self.rt);
    }

    /// The key of the focused element.
    pub fn focused(&self) -> Option<String> {
        shared::focused_key(&self.rt)
    }

    /// Scrolls the field keyed `key` into view, selects its text, and pastes `text` over it.
    ///
    /// # Panics
    /// When nothing is keyed `key`, or the press leaves focus outside it.
    pub fn type_into(&mut self, key: &str, text: &str) {
        self.scroll_to(key);
        shared::type_into(&mut self.rt, key, text);
    }

    /// Presses `key` with no modifiers.
    pub fn key(&mut self, key: Key) {
        shared::press_key(&mut self.rt, key);
    }

    /// Presses `mod+f`.
    pub fn mod_f(&mut self) {
        shared::command(&mut self.rt, Key::Command('f'));
    }

    /// Presses the chord that shows `section`: `mod+1` to `mod+3`.
    pub fn section_chord(&mut self, section: Section) {
        let digit = match section {
            Section::Read => '1',
            Section::Export => '2',
            Section::Publish => '3',
        };
        shared::command(&mut self.rt, Key::Command(digit));
    }

    /// Presses `mod+enter`.
    pub fn mod_enter(&mut self) {
        shared::command(&mut self.rt, Key::Enter);
    }

    /// Presses `alt+t`.
    pub fn alt_t(&mut self) {
        self.rt.key(KeyEvent {
            key: Key::Text("t".into()),
            mods: Mods {
                alt: true,
                ..Mods::default()
            },
        });
        shared::settle(&mut self.rt);
    }

    /// Answers the open file or folder dialog with `path`, or cancels it with `None`.
    ///
    /// # Panics
    /// When no dialog of `kind` is open.
    pub fn answer_dialog(&mut self, kind: FileDialogKind, path: Option<&Path>) {
        shared::answer_dialog(&mut self.rt, kind, path);
    }

    /// What a background task posts: applied, its motion and effects run, then a settle.
    pub fn deliver(&mut self, input: Input) {
        shared::deliver(&mut self.rt, move |state, tx| state.apply_input(tx, input));
    }

    /// The once-a-second tick at the virtual clock, which then moves on a second.
    pub fn tick(&mut self) {
        let now = self.clock;
        self.clock = now + TimeDelta::seconds(1);
        self.deliver(Input::Tick(now));
    }

    /// Answers the recorded prepare with a detached session. Returns the session's id and the
    /// commands the app sends it.
    ///
    /// # Panics
    /// When no prepare was recorded since the calls were last taken.
    pub fn session_ready(&mut self) -> (u64, mpsc::Receiver<SessionCommand>) {
        let calls = self.take_calls();
        let Some(attempt) = calls.iter().rev().find_map(|call| match call {
            ServiceCall::PrepareSession { attempt, .. } => Some(*attempt),
            _ => None,
        }) else {
            panic!("no session was prepared: {calls:?}");
        };
        let (session, commands) = detached_session(attempt, self.tokio.handle());
        self.deliver(Input::SessionReady {
            attempt,
            result: Ok(session),
        });
        (attempt, commands)
    }

    /// Presses Connect through the state (the form must be complete) and answers the prepare;
    /// see [`Harness::session_ready`].
    pub fn start_session(&mut self) -> (u64, mpsc::Receiver<SessionCommand>) {
        self.deliver(Input::ConnectPressed);
        self.session_ready()
    }

    /// Delivers `events` from `session`.
    pub fn session_events(&mut self, session: u64, events: Vec<SessionEvent>) {
        self.deliver(builders::delivery(session, events));
    }

    /// Delivers `events` from `session` and moves the rows they hold onto the screen.
    pub fn rows_land(&mut self, session: u64, events: Vec<SessionEvent>) {
        self.session_events(session, events);
        self.deliver(Input::Read(ReadInput::ListFlush));
    }

    /// Answers the newest recorded quick search as the services do, and forgets every other call
    /// recorded since they were last taken.
    ///
    /// # Panics
    /// When no search was recorded since the calls were last taken.
    pub fn answer_search(&mut self) {
        let calls = self.take_calls();
        let Some(request) = calls.iter().rev().find_map(|call| match call {
            ServiceCall::RebuildSearch(request) => Some(request),
            _ => None,
        }) else {
            panic!("no search asked for the rows: {calls:?}");
        };
        self.deliver(Input::Read(ReadInput::SearchRebuilt(builders::rebuilt(
            request,
        ))));
    }

    /// Answers the newest recorded archive search with `items` and then `next`, forgets every
    /// other call recorded since they were last taken, and returns the search.
    ///
    /// # Panics
    /// When no archive search was recorded since the calls were last taken.
    pub fn answer_archive(
        &mut self,
        items: Vec<MqttMessage>,
        next: Option<SearchCursor>,
    ) -> PageRequest {
        let calls = self.take_calls();
        let shown = format!("{calls:?}");
        let Some(request) = calls.into_iter().rev().find_map(|call| match call {
            ServiceCall::SearchArchive(request) => Some(request),
            _ => None,
        }) else {
            panic!("nothing searched the archive: {shown}");
        };
        self.deliver(builders::page_loaded(request.generation, items, next));
        request
    }

    /// Returns the recorded publish and forgets every other call recorded since they were last
    /// taken.
    ///
    /// # Panics
    /// When not exactly one publish was recorded since the calls were last taken.
    pub fn publish_asked(&mut self) -> PublishRequest {
        let calls = self.take_calls();
        let shown = format!("{calls:?}");
        let mut asked = calls.into_iter().filter_map(|call| match call {
            ServiceCall::Publish(request) => Some(request),
            _ => None,
        });
        match (asked.next(), asked.next()) {
            (Some(request), None) => request,
            _ => panic!("expected one publish: {shown}"),
        }
    }

    /// Removes and returns every call recorded so far.
    pub fn take_calls(&mut self) -> Vec<ServiceCall> {
        self.calls.take()
    }

    /// The accessibility tree as JSON.
    pub fn a11y(&self) -> Value {
        common_gui_rune::test_harness::a11y_json(&self.rt)
    }

    /// The accessible name of the node keyed `key`.
    pub fn name_of(&self, key: &str) -> Option<String> {
        shared::a11y_node(&self.a11y(), key)
            .and_then(|node| node["name"].as_str().map(str::to_owned))
    }

    /// The accessible description of the node keyed `key`.
    pub fn description_of(&self, key: &str) -> Option<String> {
        shared::a11y_node(&self.a11y(), key)
            .and_then(|node| node["description"].as_str().map(str::to_owned))
    }

    /// Whether an element keyed `key` is mounted.
    pub fn has_key(&self, key: &str) -> bool {
        shared::has_key(&self.rt, key)
    }

    /// Whether an element's text holds `needle`.
    pub fn has_text(&self, needle: &str) -> bool {
        shared::has_text(&self.rt, needle)
    }

    /// The label of the first element keyed `key`.
    pub fn label_of(&self, key: &str) -> Option<String> {
        shared::label_of(&self.rt, key)
    }

    /// The app state the view shows.
    pub fn state(&self) -> &AppState {
        &self.rt.state
    }
}
