//! eh's side of quitting: the jobs a closed window waits for, and what the transitions of
//! [`common_gui_capture::quit::QuitWatch`] do to the rest of the state.

use super::{AppState, Effect, Outcome, Section};
use chrono::{DateTime, Utc};
use common_gui_capture::archive::CancelReason;
use common_gui_capture::quit::{self, QuitJob, QuitReopen};

/// Work a closed window waits for before the app quits.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Job {
    /// A capture session, until its at-end pass ends.
    Session,
    /// A Save config or a Save profile.
    Save,
    /// The Read inspector's export of one message.
    ReadMessageExport,
    /// The Export inspector's export of one message.
    ArchiveMessageExport,
    /// The Export section's export of every match of a search.
    BulkExport,
    /// A send run, from its press until its producer is closed.
    Send,
}

impl QuitJob for Job {
    fn doing(self) -> &'static str {
        match self {
            Self::Session => "writing the session's message files",
            Self::Save => "saving the config",
            Self::ReadMessageExport => "exporting a message from Read",
            Self::ArchiveMessageExport => "exporting a message from Export",
            Self::BulkExport => "writing the export",
            Self::Send => "sending",
        }
    }

    fn at_risk(self) -> &'static str {
        match self {
            Self::Session => {
                "captured messages are safe in the archive, and eh export or the Export section \
                 can write the missing message files"
            }
            Self::Save => "the save may be incomplete",
            Self::ReadMessageExport | Self::ArchiveMessageExport | Self::BulkExport => {
                "the file may be incomplete"
            }
            Self::Send => "the last batch may or may not have been stored",
        }
    }
}

/// The still-finishing notice for `waited`: what still runs, and what Force quit does and costs.
pub fn still_finishing_text(waited: &[Job]) -> String {
    quit::still_finishing_text("eh-gui", waited)
}

impl AppState {
    /// The jobs running now that a closed window waits for.
    pub fn running_jobs(&self) -> Vec<Job> {
        let mut jobs = Vec::new();
        if self.connection.session().is_some() {
            jobs.push(Job::Session);
        }
        if self.save_status.is_saving() {
            jobs.push(Job::Save);
        }
        if self.read.export_running() {
            jobs.push(Job::ReadMessageExport);
        }
        if self.archive.inspector.export.is_running() {
            jobs.push(Job::ArchiveMessageExport);
        }
        if self.archive.bulk.is_running() {
            jobs.push(Job::BulkExport);
        }
        if self.send.is_running() {
            jobs.push(Job::Send);
        }
        jobs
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

    /// Quits without waiting for anything that runs; accepted only while the window is
    /// reopened for jobs that ran too long.
    pub(super) fn force_quit(&mut self, out: &mut Outcome) {
        let running = self.running_jobs();
        if !self.quit.force_quit(&running) {
            out.changed = false;
            return;
        }
        self.send.request_cancel(CancelReason::WindowClosed);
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_notice_for_several_jobs_names_each_job_and_each_cost_once() {
        assert_eq!(
            still_finishing_text(&[Job::ReadMessageExport, Job::BulkExport, Job::Save]),
            "Still exporting a message from Read and writing the export and saving the config. \
             Force quit ends eh-gui now and everything it is running; the file may be \
             incomplete; the save may be incomplete."
        );
    }
}
