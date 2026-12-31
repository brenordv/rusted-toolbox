//! Uploads several files at the same time.

use crate::connection::Failure;
use crate::local_hash::Hash;
use crate::models::{CopyConfig, FileCopy};
use crate::progress::Progress;
use crate::remote_listing::any_case;
use crate::report::Report;
use crate::upload::{set_time, upload};
use anyhow::{Context, Error};
use russh_sftp::client::SftpSession;
use sha2::{Digest, Sha256};
use std::collections::HashMap;
use std::io::Write;
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use tokio::sync::mpsc::{UnboundedReceiver, UnboundedSender, unbounded_channel};
use tokio::task::JoinSet;

/// A file that arrived and whose hash is not checked yet.
pub struct SentFile {
    pub copy: Arc<FileCopy>,
    pub bytes: u64,
    /// The hash of the bytes that were sent.
    pub hash: Hash,
}

/// What happened to a file. Only one task can use the report, so the workers send it these.
enum Event {
    Copying(Arc<FileCopy>),
    /// The next request can change the file on the server.
    Opening(Arc<FileCopy>),
    Copied {
        copy: Arc<FileCopy>,
        bytes: u64,
    },
    CopyFailed {
        copy: Arc<FileCopy>,
        error: Error,
    },
    /// The file was copied, and the server refused its time.
    TimeFailed {
        bytes: u64,
        error: Error,
    },
}

/// The tasks that upload files. They keep working when nobody waits for them, until
/// [`stop`](Self::stop).
pub struct Workers {
    tasks: JoinSet<Result<Vec<SentFile>, Failure>>,
    events: UnboundedReceiver<Event>,
}

impl Default for Workers {
    fn default() -> Self {
        let (_, events) = unbounded_channel();
        Self {
            tasks: JoinSet::new(),
            events,
        }
    }
}

impl Workers {
    /// Uploads `copies` with one worker for each of the `sessions`. The result of each file goes to
    /// `report`. Returns the files to check, when the run checks the copies.
    ///
    /// # Errors
    /// [`Failure::Connection`], and [`Failure::Step`] when a worker panics. The other workers can still
    /// be at work then.
    pub async fn run<W: Write>(
        &mut self,
        sessions: Vec<Arc<SftpSession>>,
        copies: Vec<FileCopy>,
        config: &CopyConfig,
        report: &mut Report<W>,
    ) -> Result<Vec<SentFile>, Failure> {
        let files = copies.len() as u64;
        let work = Arc::new(Work {
            groups: group_by_place(copies),
            next: AtomicUsize::new(0),
            verify: config.verify,
            preserve_timestamp: config.preserve_timestamp,
            progress: report.progress().clone(),
        });
        let (sender, events) = unbounded_channel();
        self.events = events;
        for sftp in sessions {
            let worker = Worker {
                sftp,
                work: Arc::clone(&work),
                events: sender.clone(),
            };
            self.tasks.spawn(worker.run());
        }
        // Without this one, the events end together with the last worker.
        drop(sender);
        self.finish(files, report).await
    }

    /// Waits for the workers, which have `files` to upload.
    async fn finish<W: Write>(
        &mut self,
        files: u64,
        report: &mut Report<W>,
    ) -> Result<Vec<SentFile>, Failure> {
        let mut done = 0;
        let mut sent = Vec::new();
        loop {
            tokio::select! {
                Some(event) = self.events.recv() => {
                    if matches!(event, Event::Copied { .. } | Event::CopyFailed { .. }) {
                        done += 1;
                        report.progress().files_done(done, files);
                    }
                    tell(report, event);
                }
                Some(ended) = self.tasks.join_next() => {
                    let result = ended.context("a worker failed").map_err(Failure::Step)?;
                    sent.extend(result?);
                }
                else => return Ok(sent),
            }
        }
    }

    /// Stops the workers, and tells `report` everything that they did.
    pub async fn stop<W: Write>(&mut self, report: &mut Report<W>) {
        self.tasks.shutdown().await;
        while let Some(event) = self.events.recv().await {
            tell(report, event);
        }
    }
}

fn tell<W: Write>(report: &mut Report<W>, event: Event) {
    match event {
        Event::Copying(copy) => report.copying(&copy),
        Event::Opening(copy) => report.opening(&copy),
        Event::Copied { copy, bytes } => report.copied(&copy, bytes),
        Event::CopyFailed { copy, error } => report.copy_failed(&copy, &error),
        Event::TimeFailed { bytes, error } => report.failed_after_the_copy(1, bytes, &error),
    }
}

/// Puts the `copies` whose places differ only in letter case into one group. Some servers have only one
/// file for such places, and two workers would write to it at the same time. A group has the position of
/// its first file.
fn group_by_place(copies: Vec<FileCopy>) -> Vec<Vec<Arc<FileCopy>>> {
    let mut groups = Vec::new();
    let mut positions = HashMap::new();
    for copy in copies {
        let place = any_case(&copy.local.place);
        let position = *positions.entry(place).or_insert_with(|| {
            groups.push(Vec::new());
            groups.len() - 1
        });
        groups[position].push(Arc::new(copy));
    }
    groups
}

/// What the workers share.
struct Work {
    /// The files to upload. Only one worker uploads the files of a group, one after the other.
    groups: Vec<Vec<Arc<FileCopy>>>,
    /// The index of the first group that no worker has.
    next: AtomicUsize,
    verify: bool,
    preserve_timestamp: bool,
    progress: Progress,
}

/// One task. It uploads one file after the other through its own session.
struct Worker {
    sftp: Arc<SftpSession>,
    work: Arc<Work>,
    events: UnboundedSender<Event>,
}

impl Worker {
    /// Uploads files until no file is left.
    async fn run(self) -> Result<Vec<SentFile>, Failure> {
        let mut sent = Vec::new();
        while let Some(group) = self.next_group() {
            for copy in group {
                sent.extend(self.copy_file(copy).await?);
            }
        }
        Ok(sent)
    }

    fn next_group(&self) -> Option<&[Arc<FileCopy>]> {
        let index = self.work.next.fetch_add(1, Ordering::Relaxed);
        self.work.groups.get(index).map(Vec::as_slice)
    }

    /// Copies one file. Returns it when it arrived and the run checks the copies.
    async fn copy_file(&self, copy: &Arc<FileCopy>) -> Result<Option<SentFile>, Failure> {
        self.send(Event::Copying(Arc::clone(copy)));
        let mut hasher = self.work.verify.then(Sha256::new);
        let mut progress = self.work.progress.file(copy.local.size);
        let opening = || self.send(Event::Opening(Arc::clone(copy)));
        let result = upload(&self.sftp, copy, hasher.as_mut(), &mut progress, opening).await;
        progress.end();
        let bytes = match result {
            Ok(bytes) => bytes,
            Err(Failure::Step(error)) => {
                let copy = Arc::clone(copy);
                self.send(Event::CopyFailed { copy, error });
                return Ok(None);
            }
            Err(lost) => return Err(lost),
        };
        // No wait for the server may come between the end of the upload and this line. A run that
        // stops there would call a complete file incomplete.
        self.send(Event::Copied {
            copy: Arc::clone(copy),
            bytes,
        });

        if self.work.preserve_timestamp {
            match set_time(&self.sftp, copy, &self.work.progress).await {
                Ok(()) => {}
                Err(Failure::Step(error)) => {
                    self.send(Event::TimeFailed { bytes, error });
                    return Ok(None);
                }
                Err(lost) => return Err(lost),
            }
        }
        Ok(hasher.map(|hasher| SentFile {
            copy: Arc::clone(copy),
            bytes,
            hash: hasher.finalize().into(),
        }))
    }

    fn send(&self, event: Event) {
        // This fails only when the run is gone, and then nobody needs the event.
        let _ = self.events.send(event);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::models::CopyReason;
    use crate::test_support::{file_copy, step_error};

    #[test]
    fn places_that_differ_only_in_letter_case_are_one_group() {
        let places = [
            "b.txt",
            "Docs/a.txt",
            "a.txt",
            "docs/A.txt",
            "B.TXT",
            "docs/b.txt",
        ];
        let copies = places.map(|place| file_copy(place, CopyReason::New));

        let groups: Vec<Vec<String>> = group_by_place(copies.into())
            .iter()
            .map(|group| group.iter().map(|copy| copy.local.place.clone()).collect())
            .collect();

        assert_eq!(
            groups,
            [
                vec!["b.txt", "B.TXT"],
                vec!["Docs/a.txt", "docs/A.txt"],
                vec!["a.txt"],
                vec!["docs/b.txt"],
            ]
        );
    }

    #[tokio::test]
    async fn a_worker_that_panics_ends_the_run_with_an_error() {
        let mut workers = Workers::default();
        workers.tasks.spawn(async { panic!("a bug in the worker") });
        let mut report = Report::new(std::io::sink(), false, false);

        let result = workers.finish(0, &mut report).await;

        let error = step_error(result.map(|sent| sent.len()));
        assert!(error.contains("a worker failed: "), "{error}");
        assert!(error.contains("a bug in the worker"), "{error}");
    }

    #[tokio::test]
    async fn a_stop_ends_every_worker_and_reports_what_it_did() {
        let mut workers = Workers::default();
        let (sender, events) = unbounded_channel();
        workers.events = events;
        for (name, is_copied) in [("a.txt", true), ("b.txt", false)] {
            let copy = Arc::new(file_copy(name, CopyReason::New));
            sender.send(Event::Opening(Arc::clone(&copy))).unwrap();
            if is_copied {
                sender.send(Event::Copied { copy, bytes: 5 }).unwrap();
            }
        }
        workers.tasks.spawn(async move {
            // The events of a worker that runs do not end.
            let _sender = sender;
            std::future::pending().await
        });
        let mut stdout = Vec::new();
        let mut report = Report::new(&mut stdout, false, false);
        report.decided(3);

        workers.stop(&mut report).await;
        report.close_incomplete_files();
        report.stopped_early();

        assert_eq!(
            String::from_utf8(stdout).unwrap(),
            "Stopped early. Copied 1 file (5 bytes), skipped 0, failed 1, not reached 1.\n"
        );
    }
}
