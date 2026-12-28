//! The calls that a walk has open and their answers: the one that the services give, and the one
//! that comes when nothing waits for it.

use super::Sequence;
use super::invariants::print;
use crate::archive::ArchiveInput;
use crate::publish::PublishInput;
use crate::read::{InspectorInput, ReadInput, RebuildRequest};
use crate::state::{AppState, Input, ListSection};
use crate::test_harness::builders::{
    FACTORY_FLOOR, HOME_BROKER, archived, at, broker_lost, broker_up, delivery, done,
    factory_config, home_config, listing, message, page_loaded, profile, publish_progress,
    publish_summary, rebuilt, stopped,
};
use crate::test_harness::scenes::long_error;
use common_capture_store::config_file::ConfigLoad;
use common_capture_store::export::ExportOutcome;
use common_capture_store::workspace::ConfigHome;
use common_gui_capture::bridge::test_support::detached_session;
use common_gui_capture::inspector::ExportPicks;
use mqtt_core::config::MqttConfig;
use mqtt_core::publisher::{PublishEnd, PublishProgress};
use mqtt_core::session::SessionEnd;
use std::mem::discriminant;

/// The end of a message export draws the window again whoever it belongs to.
const EXPORT_ANSWERS: &str = "an export of another owner answers";
const SEARCH_ANSWERS: &str = "an old search answers";
const GIVEN_UP_ANSWERS: &str = "a given up attempt answers beside a new one";

/// A call the app made that the services have not finished answering.
pub(super) enum Open {
    Prepare(u64),
    Session(u64),
    Save,
    Rebuild(RebuildRequest),
    ExportOne {
        section: ListSection,
        owner: u64,
        key: (String, i64),
    },
    Page(u64),
    Bulk(u64),
    Publish(u64),
    List(u64),
    Load {
        request: u64,
        home: ConfigHome,
    },
    Create {
        request: u64,
        name: String,
    },
}

/// A call whose answer came: another answer to it is an old one.
#[derive(Clone, Copy, Debug)]
pub(super) enum Old {
    Prepare(u64),
    Session(u64),
    Bulk(u64),
    Publish(u64),
    List(u64),
    Load(u64),
    Create(u64),
}

impl Sequence {
    /// Answers one of the open calls, and now and then answers the latest ended call once more. A
    /// session mostly outlives the other calls while the window is open. Before the answer, half
    /// the time, an ended call answers that the app could take for one it waits for.
    pub(super) fn answer(&mut self) -> Option<String> {
        if self.open.is_empty() {
            return None;
        }
        let index = self.below(self.open.len());
        let lasting = matches!(self.open[index], Open::Session(_));
        if lasting && !self.h.state().window_is_closed() && self.below(6) != 0 {
            return None;
        }
        if self.below(2) == 0 {
            self.mistakable_answer();
        }
        let open = self.open.remove(index);
        let action = self.answer_call(open);
        match self.old.last().copied() {
            Some(latest) if self.below(3) == 0 => {
                let (what, inputs) = self.second_answer(latest);
                let late = self.post_late(what, inputs);
                Some(format!("{action}, then {late}"))
            }
            Some(_) | None => Some(action),
        }
    }

    /// Answers once more an ended call that the app could take for one it waits for.
    fn mistakable_answer(&mut self) {
        let mistakable: Vec<Old> = self
            .old
            .iter()
            .copied()
            .filter(|old| self.waits_again(*old))
            .collect();
        if !mistakable.is_empty() {
            let old = mistakable[self.below(mistakable.len())];
            let (what, inputs) = self.second_answer(old);
            let action = self.post_late(what, inputs);
            self.trace.push(action);
        }
    }

    /// Posts what the real task would post for `open`, and puts back what is still to come.
    fn answer_call(&mut self, open: Open) -> String {
        let fails = self.below(4) == 0;
        match open {
            Open::Prepare(attempt) => {
                self.answered(Old::Prepare(attempt));
                let result = if fails {
                    Err(long_error())
                } else {
                    Ok(detached_session(attempt, self.h.tokio.handle()).0)
                };
                let ready = Input::SessionReady { attempt, result };
                if self.h.state().abandoned_attempts().contains(&attempt) {
                    return self.answer_a_given_up_attempt(ready);
                }
                self.post(ready);
                if self.session() == Some(attempt) {
                    self.open.push(Open::Session(attempt));
                }
                format!("prepare {attempt} fails={fails}")
            }
            Open::Session(session) => {
                self.answered(Old::Session(session));
                let end = if fails {
                    SessionEnd::Failed(long_error())
                } else {
                    SessionEnd::Stopped
                };
                self.post(done(session, end, 1));
                format!("session {session} ends, fails={fails}")
            }
            Open::Save => {
                let result = if fails {
                    Err("disk full".to_owned())
                } else {
                    Ok(())
                };
                self.post(Input::ConfigSaved(result));
                format!("save fails={fails}")
            }
            Open::Rebuild(request) => {
                let matches = Input::Read(ReadInput::SearchRebuilt(rebuilt(&request)));
                if !request.is_current() {
                    return self.post_late("an old quick search answers", vec![matches]);
                }
                self.post(matches);
                "quick search".to_owned()
            }
            Open::ExportOne {
                section,
                owner,
                key,
            } => {
                let sequence = key.1;
                self.post(self.export_done(section, owner, key));
                format!("message export {sequence}")
            }
            Open::Page(search) => {
                let next = (self.below(2) == 0).then(|| self.cursor.clone());
                let items = (1..=60).map(|n| archived("home/hall", n)).collect();
                let page = page_loaded(search, items, next);
                if self.searches.last() != Some(&search) {
                    return self.post_late(SEARCH_ANSWERS, vec![page]);
                }
                self.post(page);
                format!("a page of search {search}")
            }
            Open::Bulk(export) => {
                if self.below(3) == 0 {
                    self.post(bulk_progress(export));
                    self.open.push(Open::Bulk(export));
                    return format!("bulk export {export} goes on");
                }
                self.answered(Old::Bulk(export));
                self.post(bulk_done(export));
                format!("bulk export {export} ends")
            }
            Open::Publish(run) => {
                if self.below(3) != 0 {
                    self.post(publish_progressed(run, publish_progress(1, 0)));
                    self.open.push(Open::Publish(run));
                    return format!("publish {run} goes on");
                }
                self.answered(Old::Publish(run));
                self.unfinished_publishes.retain(|open| *open != run);
                let end = if fails {
                    PublishEnd::Failed(long_error())
                } else {
                    PublishEnd::Completed
                };
                self.post(publish_done(run, end));
                format!("publish {run} ends, fails={fails}")
            }
            Open::List(request) => {
                self.answered(Old::List(request));
                let result = Ok(listing());
                self.post(Input::ProfilesListed { request, result });
                format!("list {request}")
            }
            Open::Load { request, home } => {
                self.answered(Old::Load(request));
                let result = if fails {
                    Err(long_error())
                } else {
                    Ok(loaded(&home))
                };
                let input = Input::ProfileLoaded { request, result };
                let replaced = self.open.iter().any(|open| match open {
                    Open::Load { request: later, .. } => *later > request,
                    _ => false,
                });
                if replaced {
                    return self.post_late("a replaced profile load answers", vec![input]);
                }
                self.post(input);
                format!("load {request} fails={fails}")
            }
            Open::Create { request, name } => {
                self.answered(Old::Create(request));
                let result = if fails {
                    Err("disk full".to_owned())
                } else {
                    Ok(profile(&name))
                };
                self.post(Input::ProfileCreated { request, result });
                format!("create {request} fails={fails}")
            }
        }
    }

    /// Posts `ready`, the answer to an attempt that Disconnect gave up, and checks that the
    /// connection stays as it is.
    fn answer_a_given_up_attempt(&mut self, ready: Input) -> String {
        let connection = |s: &AppState| format!("{:?}", s.connection);
        let before = connection(self.h.state());
        self.post(ready);
        let after = connection(self.h.state());
        assert_eq!(before, after, "{}: a given up attempt answers", self.at());
        if self.h.state().connection.target().is_some() {
            self.reached.insert(GIVEN_UP_ANSWERS);
        }
        "a given up attempt answers".to_owned()
    }

    fn export_done(&self, section: ListSection, owner: u64, key: (String, i64)) -> Input {
        Input::inspector(
            section,
            InspectorInput::ExportDone {
                owner,
                key,
                key_str: String::new(),
                picks: ExportPicks::default(),
                result: Ok(()),
                now: self.h.now(),
            },
        )
    }

    /// Posts an answer that nothing waits for, and checks that the state stays as it is.
    pub(super) fn old_answer(&mut self) -> Option<String> {
        let (what, inputs) = match self.below(4) {
            0 => {
                let search = *self.searches.iter().rev().nth(1)?;
                (SEARCH_ANSWERS, vec![page_loaded(search, Vec::new(), None)])
            }
            1 | 2 if self.exports_a_message() => self.answer_to_an_export_of_another_owner()?,
            _ if self.old.is_empty() => return None,
            _ => {
                let index = self.below(self.old.len());
                self.second_answer(self.old[index])
            }
        };
        Some(self.post_late(what, inputs))
    }

    fn post_late(&mut self, what: &'static str, inputs: Vec<Input>) -> String {
        for input in inputs {
            let shown = format!("{input:?}");
            let before = print(self.h.state());
            let changed = self.apply(input);
            let after = print(self.h.state());
            assert_eq!(before, after, "{}: {what}: {shown}", self.at());
            assert!(
                !changed || what == EXPORT_ANSWERS,
                "{}: {what} and the window draws again: {shown}",
                self.at()
            );
        }
        self.settle();
        self.reached.insert(what);
        what.to_owned()
    }

    /// Notes an answered call, the latest of its kind.
    fn answered(&mut self, call: Old) {
        self.old
            .retain(|old| discriminant(old) != discriminant(&call));
        self.old.push(call);
    }

    fn exports_a_message(&self) -> bool {
        self.open
            .iter()
            .any(|open| matches!(open, Open::ExportOne { .. }))
    }

    /// The end of the running message export under the session or the data folder after its own.
    fn answer_to_an_export_of_another_owner(&self) -> Option<(&'static str, Vec<Input>)> {
        let input = self.open.iter().find_map(|open| match open {
            Open::ExportOne {
                section,
                owner,
                key,
            } => Some(self.export_done(*section, owner + 1, key.clone())),
            Open::Rebuild(_)
            | Open::Prepare(_)
            | Open::Session(_)
            | Open::Save
            | Open::Page(_)
            | Open::Bulk(_)
            | Open::Publish(_)
            | Open::List(_)
            | Open::Load { .. }
            | Open::Create { .. } => None,
        })?;
        Some((EXPORT_ANSWERS, vec![input]))
    }

    /// Whether another call that `ended` could be taken for waits for its answer.
    fn waits_again(&self, ended: Old) -> bool {
        let connection = &self.h.state().connection;
        let open = |of: fn(&Open) -> bool| self.open.iter().any(of);
        match ended {
            Old::Prepare(_) => connection.target().is_some() && connection.session().is_none(),
            Old::Session(_) => connection.target().is_some(),
            Old::Bulk(_) => open(|open| matches!(open, Open::Bulk(_))),
            Old::Publish(_) => open(|open| matches!(open, Open::Publish(_))),
            Old::List(_) => open(|open| matches!(open, Open::List(_))),
            Old::Load(_) => open(|open| matches!(open, Open::Load { .. })),
            Old::Create(_) => open(|open| matches!(open, Open::Create { .. })),
        }
    }

    /// Other answers to `call`, which has its answer.
    fn second_answer(&self, call: Old) -> (&'static str, Vec<Input>) {
        match call {
            Old::Prepare(attempt) => {
                let ready = detached_session(attempt, self.h.tokio.handle()).0;
                let failed = Err("the archive is in use".to_owned());
                let inputs = [Ok(ready), failed]
                    .map(|result| Input::SessionReady { attempt, result })
                    .into();
                ("an old connect attempt answers", inputs)
            }
            Old::Session(session) => {
                let events = vec![broker_lost("late"), broker_up(true, 1), message("late", 1)];
                let inputs = vec![delivery(session, events), stopped(session)];
                if self.waits_again(call) {
                    ("an old session answers for a new one", inputs)
                } else {
                    ("an old session answers", inputs)
                }
            }
            Old::Bulk(export) => {
                let inputs = vec![bulk_progress(export), bulk_done(export)];
                ("an old bulk export answers", inputs)
            }
            Old::Publish(run) => {
                let progress = publish_progressed(run, publish_progress(9, 9));
                let ended = publish_done(run, PublishEnd::Completed);
                ("an old publish answers", vec![progress, ended])
            }
            Old::List(request) => {
                let result = Ok(Vec::new());
                let input = Input::ProfilesListed { request, result };
                ("an old profile listing answers", vec![input])
            }
            Old::Load(request) => {
                let result = Ok(ConfigLoad::Loaded(Box::new(factory_config())));
                let input = Input::ProfileLoaded { request, result };
                ("an old profile load answers", vec![input])
            }
            Old::Create(request) => {
                let result = Ok(profile(FACTORY_FLOOR));
                let input = Input::ProfileCreated { request, result };
                ("an old profile creation answers", vec![input])
            }
        }
    }
}

fn loaded(home: &ConfigHome) -> ConfigLoad<MqttConfig> {
    match home.profile_name() {
        Some(HOME_BROKER) => ConfigLoad::Loaded(Box::new(home_config())),
        Some(FACTORY_FLOOR) => ConfigLoad::Loaded(Box::new(factory_config())),
        Some(_) | None => ConfigLoad::Missing,
    }
}

fn exported(exported: u64) -> ExportOutcome {
    ExportOutcome {
        exported,
        ..ExportOutcome::default()
    }
}

fn bulk_progress(export: u64) -> Input {
    let counts = exported(2);
    Input::Archive(ArchiveInput::BulkProgress { export, counts })
}

fn bulk_done(export: u64) -> Input {
    Input::Archive(ArchiveInput::BulkDone {
        export,
        elapsed_ms: 1,
        result: Ok(exported(3)),
    })
}

fn publish_progressed(run: u64, progress: PublishProgress) -> Input {
    let at = at();
    Input::Publish(PublishInput::Progress { run, progress, at })
}

fn publish_done(run: u64, end: PublishEnd) -> Input {
    let summary = publish_summary(1, 1, end);
    Input::Publish(PublishInput::Finished { run, summary })
}
