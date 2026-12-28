//! mqtt's side of quitting: the jobs a closed window waits for, and what the transitions of
//! [`common_gui_capture::quit::QuitWatch`] do to the rest of the state.

use super::{AppState, Effect, Outcome, Section};
use chrono::{DateTime, Utc};
use common_gui_capture::quit::{self, QuitJob, QuitReopen};

/// Work a closed window waits for before the app quits.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Job {
    /// A session, until its at-end pass ends.
    Session,
    /// A save into a profile.
    Save,
    /// Export one from the Read inspector.
    ReadMessageExport,
}

impl QuitJob for Job {
    fn doing(self) -> &'static str {
        match self {
            Self::Session => "writing the session's message files",
            Self::Save => "saving the config",
            Self::ReadMessageExport => "exporting a message from Read",
        }
    }

    fn at_risk(self) -> &'static str {
        match self {
            Self::Session => {
                "received messages are safe in the archive, and mqtt export or the Export section \
                 can write the missing message files"
            }
            Self::Save => "the save may be incomplete",
            Self::ReadMessageExport => "the file may be incomplete",
        }
    }
}

/// The still-finishing notice for `waited`: what still runs, and what Force quit does and costs.
pub fn still_finishing_text(waited: &[Job]) -> String {
    quit::still_finishing_text("mqtt-gui", waited)
}

impl AppState {
    /// The jobs running now that a closed window waits for.
    pub fn running_jobs(&self) -> Vec<Job> {
        let session = self.connection.session().map(|_| Job::Session);
        let save = self.save_status.is_saving().then_some(Job::Save);
        let export = self.read.export_running().then_some(Job::ReadMessageExport);
        session.into_iter().chain(save).chain(export).collect()
    }

    /// The jobs the window reopened for that still run; `None` unless it reopened because a
    /// close waited too long for them. While it is some, the Read section shows the
    /// still-finishing notice and Force quit is accepted.
    pub fn waited(&self) -> Option<&[Job]> {
        self.quit.waited()
    }

    /// Reopens a window closed for too long while a job still runs, on the Read section, which
    /// shows the notice and its Force quit.
    pub(super) fn reopen_when_overdue(&mut self, now: DateTime<Utc>, out: &mut Outcome) {
        let running = self.running_jobs();
        match self.quit.reopen_when_overdue(now, running) {
            QuitReopen::NotDue => {}
            QuitReopen::Reopen(_) => {
                out.effects.push(Effect::ReopenWindow);
                self.section = Section::Read;
                out.changed = true;
            }
        }
    }

    /// Quits without waiting for anything that runs; accepted only while the window is reopened
    /// for jobs that ran too long.
    pub(super) fn force_quit(&mut self, out: &mut Outcome) {
        let running = self.running_jobs();
        if !self.quit.force_quit(&running) {
            out.changed = false;
            return;
        }
        out.effects.push(Effect::Quit);
    }

    /// Drops the waited jobs that ended; with none left, the notice and Force quit go.
    pub(super) fn settle_waited(&mut self, out: &mut Outcome) {
        let running = self.running_jobs();
        out.changed |= self.quit.settle_waited(&running);
    }

    /// Whether the Read section shows the still-finishing notice in place of its own content.
    pub(super) fn still_finishing_shows(&self) -> bool {
        self.quit.still_finishing_shows(&self.running_jobs())
    }

    /// Quits once the window is closed and no job runs.
    pub(super) fn quit_rule(&mut self, out: &mut Outcome) {
        let running = self.running_jobs();
        if self.quit.quit_due(&running) {
            out.effects.push(Effect::Quit);
        }
    }
}
