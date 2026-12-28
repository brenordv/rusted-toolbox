//! Quitting: the jobs a closed window waits for, the reopen when they run past
//! [`STILL_FINISHING_AFTER`], and Force quit.
//!
//! | State | Fields |
//! |---|---|
//! | Open | window open, `waited` none |
//! | ClosedWaiting | window closed, `closed_at` set, `waited` none |
//! | Reopened | window open, `waited` some |
//! | Quitting | `quit_requested` (final) |
//!
//! A close with nothing running quits; with a job running it waits, and quits when the last job
//! ends. A wait past the bound reopens the window with the jobs it waited for in `waited`. From
//! there Force quit quits, the end of every waited job returns to Open, and a second close
//! waits again from zero.
//!
//! The model asks for nothing itself: the app calls it from its transitions, passes the jobs
//! that run now, and carries out what the answers say (reopen the window, quit).

use chrono::{DateTime, TimeDelta, Utc};
use std::fmt::Debug;
use tracing::{debug, info, warn};

/// How long a closed window waits for the jobs still running before it reopens with a
/// "Still finishing" notice.
pub const STILL_FINISHING_AFTER: TimeDelta = TimeDelta::seconds(30);

/// Work a closed window waits for before the app quits.
pub trait QuitJob: Copy + Eq + Debug + 'static {
    /// What the job is doing, as the words after "Still ".
    fn doing(self) -> &'static str;

    /// What ending the app costs while the job runs.
    fn at_risk(self) -> &'static str;
}

/// Whether a closed window waited long enough to reopen.
#[derive(Debug, PartialEq, Eq)]
pub enum QuitReopen<J> {
    NotDue,
    /// The window counts as open again; the app reopens it for these jobs.
    Reopen(Vec<J>),
}

/// The window's side of quitting: whether it is closed and since when, the jobs it reopened
/// for, and whether the quit was asked for.
#[derive(Debug)]
pub struct QuitWatch<J> {
    window_closed: bool,
    closed_at: Option<DateTime<Utc>>,
    /// The jobs the window reopened for after a close waited past [`STILL_FINISHING_AFTER`],
    /// less the ones that ended since; `None` in every other case. Never empty.
    waited: Option<Vec<J>>,
    /// Set once the quit was asked for; the app is ending and nothing asks again.
    quit_requested: bool,
}

impl<J> Default for QuitWatch<J> {
    fn default() -> Self {
        Self {
            window_closed: false,
            closed_at: None,
            waited: None,
            quit_requested: false,
        }
    }
}

impl<J: QuitJob> QuitWatch<J> {
    /// Whether the window is closed (the app keeps running for a session's at-end pass).
    pub fn window_closed(&self) -> bool {
        self.window_closed
    }

    /// The jobs the window reopened for that still run; `None` unless it reopened because a
    /// close waited past [`STILL_FINISHING_AFTER`]. While it is some, the still-finishing notice
    /// shows and Force quit is accepted.
    pub fn waited(&self) -> Option<&[J]> {
        self.waited.as_deref()
    }

    /// The window closed at `at`: the wait for running jobs starts from zero.
    pub fn close(&mut self, at: DateTime<Utc>) {
        self.window_closed = true;
        self.closed_at = Some(at);
        self.waited = None;
    }

    /// The app wants the closed window back for a reason of its own (a failure to show). Returns
    /// whether it opens: once the quit was asked for, none does.
    pub fn reopened(&mut self) -> bool {
        if self.quit_requested {
            debug!("the window stays closed: the app is already quitting");
            return false;
        }
        self.window_closed = false;
        self.closed_at = None;
        true
    }

    /// Reopens a window closed for longer than [`STILL_FINISHING_AFTER`] at `now` while a job in
    /// `running` still runs.
    pub fn reopen_when_overdue(&mut self, now: DateTime<Utc>, running: Vec<J>) -> QuitReopen<J> {
        let overdue = self.window_closed
            && self
                .closed_at
                .is_some_and(|closed| now - closed > STILL_FINISHING_AFTER);
        if !overdue || running.is_empty() || !self.reopened() {
            return QuitReopen::NotDue;
        }
        info!(still_running = ?running, "still finishing; reopening the window");
        self.waited = Some(running.clone());
        QuitReopen::Reopen(running)
    }

    /// Whether the app must quit now without waiting for `running`; accepted only while the
    /// window is reopened for jobs that ran past the bound, and only once.
    pub fn force_quit(&mut self, running: &[J]) -> bool {
        if self.quit_requested {
            debug!("Force quit ignored: the app is already quitting");
            return false;
        }
        if self.waited.is_none() {
            debug!("Force quit ignored: nothing is still finishing");
            return false;
        }
        warn!(
            still_running = ?running,
            "force quit: stopped waiting for running work"
        );
        self.quit_requested = true;
        true
    }

    /// Drops the waited jobs that are not in `running`; with none left, the notice and Force
    /// quit go. Returns whether that changed what shows.
    pub fn settle_waited(&mut self, running: &[J]) -> bool {
        let Some(mut waited) = self.waited.take() else {
            return false;
        };
        let before = waited.len();
        waited.retain(|job| running.contains(job));
        let changed = waited.len() != before;
        if waited.is_empty() {
            debug!("every job the window reopened for ended");
        } else {
            self.waited = Some(waited);
        }
        changed
    }

    /// Whether the still-finishing notice shows in place of a section's own content.
    pub fn still_finishing_shows(&self, running: &[J]) -> bool {
        self.waited
            .as_ref()
            .is_some_and(|waited| waited.iter().any(|job| running.contains(job)))
    }

    /// Whether the app must quit now: the window is closed, nothing runs, and the quit was not
    /// asked for yet. True once; the quit path then runs to the end on its own.
    pub fn quit_due(&mut self, running: &[J]) -> bool {
        if self.quit_requested || !self.window_closed || !running.is_empty() {
            return false;
        }
        info!("window closed and nothing runs; quitting");
        self.quit_requested = true;
        true
    }
}

/// The still-finishing notice for `waited`: what still runs, and what Force quit does to `app`
/// and costs.
pub fn still_finishing_text<J: QuitJob>(app: &str, waited: &[J]) -> String {
    let doing: Vec<&str> = waited.iter().map(|job| job.doing()).collect();
    let mut risks: Vec<&str> = Vec::new();
    for job in waited {
        if !risks.contains(&job.at_risk()) {
            risks.push(job.at_risk());
        }
    }
    format!(
        "Still {}. Force quit ends {app} now and everything it is running; {}.",
        doing.join(" and "),
        risks.join("; ")
    )
}

#[cfg(test)]
mod tests;
