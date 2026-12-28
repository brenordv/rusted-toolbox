//! What holds after each step of a walk, and what the walk must have seen for that to mean
//! something.

use super::Sequence;
use super::answers::Open;
use crate::publish::run::PublishRun;
use crate::state::{AppState, Input, ListSection, Section};
use crate::test_harness::Harness;
use crate::test_harness::builders::at;
use crate::test_harness::services::ServiceCall;
use common_gui_capture::archive::BulkExport;
use common_gui_capture::list::ROW_CAP;
use common_gui_rune::notices::MAX_TOASTS;
use std::sync::atomic::Ordering;

pub(super) const DETAILS_FROM_THE_PILL: &str = "the pill popover opens the details";
pub(super) const CLOSED_OVER_DETAILS: &str = "the window closes over the details";

/// What a walk has to see at least once, so that no invariant holds for want of its subject.
pub(super) const SPOKEN_OF: [&str; 30] = [
    "a session runs",
    "a save runs",
    "a message export of Read runs",
    "a message export of Export runs",
    "a bulk export runs",
    "a publish runs",
    "a bulk export runs with the window closed",
    "a publish runs with the window closed",
    "the app quits",
    "Force quit ends the app",
    "the list is full",
    "a message is selected in Read",
    "a message is selected in Export",
    "the toasts are at their cap",
    "the details sheet is open",
    DETAILS_FROM_THE_PILL,
    CLOSED_OVER_DETAILS,
    "an old connect attempt answers",
    "an old session answers",
    "an old session answers for a new one",
    "an old bulk export answers",
    "an old publish answers",
    "an old search answers",
    "an old quick search answers",
    "a given up attempt answers beside a new one",
    "an old profile listing answers",
    "an old profile load answers",
    "a replaced profile load answers",
    "an old profile creation answers",
    "an export of another owner answers",
];

/// Whether anything runs that reads or writes the data folder.
fn job_runs(s: &AppState) -> bool {
    s.connection.session().is_some()
        || s.save_status.is_saving()
        || s.read.export_running()
        || s.archive.inspector.export.is_running()
        || s.archive.bulk.is_running()
        || s.publish.run.is_running()
}

/// Everything of the state that an answer could change.
pub(super) fn print(s: &AppState) -> String {
    format!(
        "{s:?} {:?} {:?} {:?} {:?} {:?} {:?} {:?} {:?} {:?} {:?} {:?} {:?} {:?} {} {} {} {} {}",
        s.publish.run,
        s.archive.bulk,
        s.archive.results,
        s.archive.inspector.export,
        s.archive.inspector.feedback,
        s.read.inspector.export,
        s.read.inspector.feedback,
        s.save_status,
        s.home(),
        s.abandoned_attempts(),
        s.running_jobs(),
        s.waited(),
        s.read.live,
        s.read.list.len(),
        s.read.list.rows().displayed().len(),
        s.read.list.rows().incoming_len(),
        s.notices().toasts().entries().len(),
        s.session_log.lines().len(),
    )
}

/// Whether an element keyed `key` is mounted and stays. Unlike `has_key`, one that animates out
/// does not count.
fn is_mounted(h: &Harness, key: &str) -> bool {
    h.rt.elements()
        .iter()
        .any(|element| element.key.as_deref() == Some(key) && !element.exiting)
}

/// The run of the publish that goes on.
fn running_publish(s: &AppState) -> Option<u64> {
    match &s.publish.run {
        PublishRun::Preparing { run, .. } | PublishRun::Publishing { run, .. } => Some(*run),
        PublishRun::Idle | PublishRun::Done { .. } => None,
    }
}

/// Whether the publish that goes on was told to stop; `None` when none does.
fn publish_cancel(s: &AppState) -> Option<bool> {
    match &s.publish.run {
        PublishRun::Preparing { cancel, .. } | PublishRun::Publishing { cancel, .. } => {
            Some(cancel.load(Ordering::Acquire))
        }
        PublishRun::Idle | PublishRun::Done { .. } => None,
    }
}

/// Whether the bulk export that goes on was told to stop; `None` when none does.
fn bulk_cancel(s: &AppState) -> Option<bool> {
    match &s.archive.bulk {
        BulkExport::Running { cancel, .. } => Some(cancel.load(Ordering::Acquire)),
        BulkExport::Idle | BulkExport::Done { .. } => None,
    }
}

/// The section on screen, when one of its messages is selected.
fn selected(s: &AppState) -> Option<ListSection> {
    let (section, selected) = match s.section {
        Section::Read => (ListSection::Read, s.read.inspector.selected.is_some()),
        Section::Export => (ListSection::Export, s.archive.inspector.selected.is_some()),
        Section::Publish => return None,
    };
    selected.then_some(section)
}

impl Sequence {
    /// Takes the calls that the step recorded into the open ones and returns how many of them
    /// were a `Quit`. A job starts on the folder the window shows, and that folder moves only
    /// while nothing uses it.
    pub(super) fn collect(&mut self, locked: bool) -> usize {
        let mut quits = 0;
        for call in self.h.take_calls() {
            let paths = match call {
                ServiceCall::PrepareSession { attempt, request } => {
                    self.open.push(Open::Prepare(attempt));
                    Some(request.paths)
                }
                ServiceCall::SaveConfig(request) => {
                    self.open.push(Open::Save);
                    Some(request.paths)
                }
                ServiceCall::ExportOne(request) => {
                    self.open.push(Open::ExportOne {
                        section: request.section,
                        owner: request.owner,
                        key: request.key,
                    });
                    Some(request.paths)
                }
                ServiceCall::SearchArchive(request) => {
                    if self.searches.last() != Some(&request.generation) {
                        self.searches.push(request.generation);
                    }
                    self.open.push(Open::Page(request.generation));
                    Some(request.paths)
                }
                ServiceCall::BulkExport(request) => {
                    self.open.push(Open::Bulk(request.export));
                    Some(request.paths)
                }
                ServiceCall::Publish(request) => {
                    self.unfinished_publishes.push(request.run);
                    self.open.push(Open::Publish(request.run));
                    Some(request.target.paths)
                }
                ServiceCall::SwitchDataFolder(paths) => {
                    assert!(!locked, "{}: the folder switches while locked", self.at());
                    Some(paths)
                }
                ServiceCall::RebuildSearch(request) => {
                    self.open.push(Open::Rebuild(request));
                    None
                }
                ServiceCall::ListProfiles { request, .. } => {
                    self.open.push(Open::List(request));
                    None
                }
                ServiceCall::LoadProfile { request, home } => {
                    self.open.push(Open::Load { request, home });
                    None
                }
                ServiceCall::CreateProfile(request) => {
                    self.open.push(Open::Create {
                        request: request.request,
                        name: request.name.as_str().to_owned(),
                    });
                    None
                }
                ServiceCall::Quit => {
                    quits += 1;
                    None
                }
                ServiceCall::StopSession(_)
                | ServiceCall::UpdateFilters { .. }
                | ServiceCall::ReopenWindow => None,
            };
            if let Some(paths) = paths {
                let folder = self.h.state().data_paths();
                assert_eq!(paths, folder, "{}: a job on another folder", self.at());
            }
        }
        quits
    }

    /// Checks a step's `quits` and that no later input quits again, then opens a fresh window.
    /// `finishing` says that the window had opened again for jobs that still ran, which is when
    /// Force quit may leave them.
    pub(super) fn quit(&mut self, quits: usize, finishing: bool) {
        assert_eq!(quits, 1, "{}: more than one Quit", self.at());
        let s = self.h.state();
        if s.window_is_closed() {
            assert!(!job_runs(s), "{}: Quit while a job runs", self.at());
            self.reached.insert("the app quits");
        } else {
            assert!(finishing, "{}: Quit with the window open", self.at());
            self.reached.insert("Force quit ends the app");
        }
        let now = self.h.now();
        self.post(Input::WindowClosed(now));
        self.post(Input::ForceQuit);
        self.post(Input::Tick(at()));
        let again = format!("{:?}", self.h.take_calls());
        assert!(!again.contains("Quit"), "{}: a second Quit", self.at());
        self.open_window();
    }

    pub(super) fn check(&self) {
        let s = self.h.state();
        let at = self.at();
        let attempts = s.connection.is_active() || !s.abandoned_attempts().is_empty();
        assert!(
            !(job_runs(s) || attempts) || s.data_folder_lock().is_some(),
            "{at}: a job or a connect attempt runs on a data folder that is free to change"
        );
        if s.window_is_closed() {
            assert!(
                publish_cancel(s) != Some(false) && bulk_cancel(s) != Some(false),
                "{at}: a publish or a bulk export runs on with the window closed"
            );
        }
        let running: Vec<u64> = running_publish(s).into_iter().collect();
        assert_eq!(
            self.unfinished_publishes, running,
            "{at}: the publishes that go on are not the one the state holds"
        );
        assert!(
            s.read.list.rows().displayed().len() <= ROW_CAP,
            "{at}: the list passed its cap"
        );
        assert!(
            selected(s).is_none() || is_mounted(&self.h, "inspector"),
            "{at}: a selection without its inspector"
        );
        assert!(
            s.notices().toasts().entries().len() <= MAX_TOASTS,
            "{at}: the toasts passed their cap"
        );
        if s.notices().details().is_some() {
            assert!(
                !s.pill_open && !s.window_is_closed(),
                "{at}: the details beside the pill popover or with the window closed"
            );
            assert!(
                is_mounted(&self.h, "details-dialog"),
                "{at}: the details are open and not on screen"
            );
        }
    }

    /// Notes which states of [`SPOKEN_OF`] the step ended in.
    pub(super) fn note(&mut self) {
        let s = self.h.state();
        let closed = s.window_is_closed();
        let bulk = s.archive.bulk.is_running();
        let publish = s.publish.run.is_running();
        let archive_export = s.archive.inspector.export.is_running();
        let rows = s.read.list.rows().displayed().len();
        let toasts = s.notices().toasts().entries().len();
        let states = [
            ("a session runs", s.connection.session().is_some()),
            ("a save runs", s.save_status.is_saving()),
            ("a message export of Read runs", s.read.export_running()),
            ("a message export of Export runs", archive_export),
            ("a bulk export runs", bulk),
            ("a publish runs", publish),
            ("a bulk export runs with the window closed", closed && bulk),
            ("a publish runs with the window closed", closed && publish),
            ("the list is full", rows == ROW_CAP),
            (
                "a message is selected in Read",
                selected(s) == Some(ListSection::Read),
            ),
            (
                "a message is selected in Export",
                selected(s) == Some(ListSection::Export),
            ),
            ("the toasts are at their cap", toasts == MAX_TOASTS),
            ("the details sheet is open", s.notices().details().is_some()),
        ];
        self.reached
            .extend(states.iter().filter(|(_, is)| *is).map(|(what, _)| *what));
    }
}
