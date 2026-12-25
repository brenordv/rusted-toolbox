//! The session log the connection pill's popover shows: a bounded queue of lines and how many of
//! them were logged since the popover last opened. What a line reports is the app's own kind.

use chrono::{DateTime, Utc};
use std::collections::VecDeque;

/// The session log keeps this many lines.
pub const SESSION_LOG_CAP: usize = 200;

/// One line of the session log.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LogLine<K> {
    /// Unique in the app's run: lines get increasing ids as they are logged.
    pub id: u64,
    pub at: DateTime<Utc>,
    pub kind: K,
    /// What the line is about, when it names one.
    pub source: Option<String>,
    pub text: String,
}

/// The last [`SESSION_LOG_CAP`] lines, oldest first.
#[derive(Clone, Debug)]
pub struct SessionLog<K> {
    lines: VecDeque<LogLine<K>>,
    /// The id the next line gets; never reset, so a line's id names only it.
    next_id: u64,
    unseen: usize,
}

impl<K> Default for SessionLog<K> {
    fn default() -> Self {
        Self {
            lines: VecDeque::new(),
            next_id: 0,
            unseen: 0,
        }
    }
}

impl<K> SessionLog<K> {
    /// Logs a line with the next id, dropping the oldest at the cap; counted as unseen unless
    /// it is `seen`: the popover is open, or the line reports nothing the user must look at.
    pub fn log(
        &mut self,
        at: DateTime<Utc>,
        kind: K,
        source: Option<String>,
        text: String,
        seen: bool,
    ) {
        if self.lines.len() == SESSION_LOG_CAP {
            self.lines.pop_front();
        }
        self.lines.push_back(LogLine {
            id: self.next_id,
            at,
            kind,
            source,
            text,
        });
        self.next_id += 1;
        if !seen {
            self.unseen = self.unseen.saturating_add(1);
        }
    }

    /// The popover opened: every line has been seen.
    pub fn seen(&mut self) {
        self.unseen = 0;
    }

    /// The lines not `seen` when they were logged, since the popover last opened.
    pub fn unseen(&self) -> usize {
        self.unseen
    }

    /// The lines, oldest first.
    pub fn lines(&self) -> impl DoubleEndedIterator<Item = &LogLine<K>> + ExactSizeIterator {
        self.lines.iter()
    }

    /// Drops every line for a new session; the ids go on from where they were.
    pub fn clear(&mut self) {
        self.lines.clear();
        self.unseen = 0;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    struct Note;

    fn log_line(log: &mut SessionLog<Note>, text: &str, popover_open: bool) {
        log.log(
            Utc::now(),
            Note,
            Some("source".to_owned()),
            text.to_owned(),
            popover_open,
        );
    }

    fn texts(log: &SessionLog<Note>) -> Vec<&str> {
        log.lines().map(|line| line.text.as_str()).collect()
    }

    #[test]
    fn a_line_past_the_cap_drops_the_oldest_and_ids_keep_increasing() {
        let mut log = SessionLog::default();
        for index in 0..=SESSION_LOG_CAP {
            log_line(&mut log, &index.to_string(), false);
        }

        let ids: Vec<u64> = log.lines().map(|line| line.id).collect();

        assert_eq!(SESSION_LOG_CAP, 200);
        assert_eq!(ids, (1..=200).collect::<Vec<u64>>());
        assert_eq!(texts(&log)[0], "1");
        assert_eq!(texts(&log)[199], "200");
    }

    #[test]
    fn a_line_keeps_what_it_was_logged_with() {
        let mut log = SessionLog::default();
        let at = Utc::now();

        log.log(at, Note, None, "ended".to_owned(), false);

        assert_eq!(
            log.lines().next(),
            Some(&LogLine {
                id: 0,
                at,
                kind: Note,
                source: None,
                text: "ended".to_owned(),
            })
        );
    }

    #[test]
    fn unseen_counts_only_lines_logged_with_the_popover_closed() {
        let mut log = SessionLog::default();

        log_line(&mut log, "closed", false);
        log_line(&mut log, "open", true);
        log_line(&mut log, "closed again", false);

        assert_eq!(log.unseen(), 2);
        log.seen();
        assert_eq!(log.unseen(), 0);
        assert_eq!(log.lines().len(), 3);
    }

    #[test]
    fn unseen_counts_past_the_cap() {
        let mut log = SessionLog::default();
        for _ in 0..SESSION_LOG_CAP + 5 {
            log_line(&mut log, "line", false);
        }

        assert_eq!(log.lines().len(), SESSION_LOG_CAP);
        assert_eq!(log.unseen(), SESSION_LOG_CAP + 5);
    }

    #[test]
    fn clearing_drops_the_lines_and_the_ids_go_on() {
        let mut log = SessionLog::default();
        log_line(&mut log, "one", false);
        log_line(&mut log, "two", false);

        log.clear();
        let cleared = (log.lines().len(), log.unseen());
        log_line(&mut log, "three", false);

        assert_eq!(cleared, (0, 0));
        assert_eq!(log.lines().next().map(|line| line.id), Some(2));
    }
}
