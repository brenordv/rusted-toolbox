//! Copies a tree to a folder on the server, after the look at what is there.

use crate::connection::Failure;
use crate::destination::{folders_above, remote_path};
use crate::local_scan::LocalTree;
use crate::models::{
    CopyReason, FileCopy, LocalFile, LocalFolder, RemoteEntry, from_to, shown_path,
};
use crate::remote_listing::{Existing, create_folder};
use crate::report::{Report, count_files};
use crate::upload::{set_time, upload};
use anyhow::{Error, Result, anyhow};
use common_utils::string_utils::escape_for_terminal_display;
use russh_sftp::client::SftpSession;
use std::collections::{HashMap, HashSet};
use std::io::Write;
use std::time::Instant;
use tracing::debug;

/// The copy of one tree.
pub struct TreeCopy<'a, W: Write> {
    sftp: &'a SftpSession,
    /// The full path of the folder on the server that gets the tree.
    destination: String,
    preserve_timestamp: bool,
    report: &'a mut Report<W>,
    /// How many files without a result each folder has, with the files of the folders in it. It is right
    /// until the first copy starts.
    waiting_in: HashMap<String, u64>,
    /// The places of the folders that failed. Nothing below them is copied.
    failed_folders: HashSet<String>,
}

impl<'a, W: Write> TreeCopy<'a, W> {
    pub fn new(
        sftp: &'a SftpSession,
        destination: String,
        preserve_timestamp: bool,
        report: &'a mut Report<W>,
    ) -> Self {
        Self {
            sftp,
            destination,
            preserve_timestamp,
            report,
            waiting_in: HashMap::new(),
            failed_folders: HashSet::new(),
        }
    }

    /// Copies `tree`. `existing` is what the server has at the places of the tree. A file or folder
    /// that fails goes to the report.
    ///
    /// # Errors
    /// Only [`Failure::Connection`].
    pub async fn run(mut self, tree: LocalTree, mut existing: Existing) -> Result<(), Failure> {
        self.report.decided(tree.files.len() as u64);
        for file in &tree.files {
            for folder in folders_above(&file.place) {
                *self.waiting_in.entry(folder.to_owned()).or_default() += 1;
            }
        }
        let new_folders = self.decide_folders(tree.folders, &mut existing);
        let copies = self.decide_files(tree.files, &mut existing);

        self.create_folders(new_folders).await?;
        self.copy_files(copies).await
    }

    /// Returns the folders that the server does not have.
    fn decide_folders(
        &mut self,
        folders: Vec<LocalFolder>,
        existing: &mut Existing,
    ) -> Vec<LocalFolder> {
        let mut missing = Vec::new();
        for folder in folders {
            if self.is_in_failed_folder(&folder.place) {
                continue;
            }
            match take_entry(existing, &folder.place) {
                Ok(RemoteEntry::Folder) => {}
                Ok(RemoteEntry::Missing) => missing.push(folder),
                Ok(RemoteEntry::File(_)) => {
                    self.fail_folder(folder, anyhow!("there is a file with that name"));
                }
                Err(error) => self.fail_folder(folder, error),
            }
        }
        missing
    }

    /// Returns the files to copy.
    fn decide_files(&mut self, files: Vec<LocalFile>, existing: &mut Existing) -> Vec<FileCopy> {
        let mut copies = Vec::new();
        for file in files {
            if self.is_in_failed_folder(&file.place) {
                continue;
            }
            let remote = remote_path(&self.destination, &file.place);
            let found = take_entry(existing, &file.place).and_then(|entry| match entry {
                RemoteEntry::Missing => Ok(None),
                RemoteEntry::File(found) => Ok(Some(found)),
                RemoteEntry::Folder => Err(anyhow!("there is a folder with that name")),
            });
            match found {
                Ok(existing) => {
                    let copy = FileCopy {
                        local: file,
                        remote,
                        reason: match existing {
                            None => CopyReason::New,
                            Some(_) => CopyReason::Overwrites,
                        },
                        existing,
                    };
                    log_decision(&copy);
                    copies.push(copy);
                }
                Err(error) => {
                    let paths = from_to(&file.shown_path(), &remote);
                    self.report.failed(1, &cannot_copy(&paths, error));
                    self.stop_waiting(&file.place, 1);
                }
            }
        }
        copies
    }

    async fn create_folders(&mut self, folders: Vec<LocalFolder>) -> Result<(), Failure> {
        let started = Instant::now();
        debug!(
            step = "create folders",
            folders = folders.len(),
            "step started"
        );
        for folder in folders {
            if self.is_in_failed_folder(&folder.place) {
                continue;
            }
            let path = remote_path(&self.destination, &folder.place);
            self.report.creating(&path);
            match create_folder(self.sftp, &path).await {
                Ok(()) => {}
                Err(Failure::Step(error)) => self.fail_folder(folder, error),
                Err(lost) => return Err(lost),
            }
        }
        debug!(
            step = "create folders",
            elapsed_ms = started.elapsed().as_millis() as u64,
            "step ended"
        );
        Ok(())
    }

    async fn copy_files(&mut self, mut copies: Vec<FileCopy>) -> Result<(), Failure> {
        copies.retain(|copy| !self.is_in_failed_folder(&copy.local.place));
        let started = Instant::now();
        debug!(
            step = "upload",
            files = copies.len(),
            bytes = copies.iter().map(|copy| copy.local.size).sum::<u64>(),
            "step started"
        );
        for copy in &copies {
            self.copy_file(copy).await?;
        }
        debug!(
            step = "upload",
            elapsed_ms = started.elapsed().as_millis() as u64,
            "step ended"
        );
        Ok(())
    }

    async fn copy_file(&mut self, copy: &FileCopy) -> Result<(), Failure> {
        self.report.copying(copy);
        let bytes = match upload(self.sftp, copy, || self.report.opening(copy)).await {
            Ok(bytes) => bytes,
            Err(Failure::Step(error)) => {
                self.report.copy_failed(copy, &error);
                return Ok(());
            }
            Err(lost) => return Err(lost),
        };
        // No wait for the server may come between the end of the upload and this line. A run that
        // stops there would call a complete file incomplete.
        self.report.copied(copy, bytes);

        if self.preserve_timestamp {
            match set_time(self.sftp, copy).await {
                Ok(()) => {}
                Err(Failure::Step(error)) => self.report.failed_after_the_copy(bytes, &error),
                Err(lost) => return Err(lost),
            }
        }
        Ok(())
    }

    fn is_in_failed_folder(&self, place: &str) -> bool {
        folders_above(place).any(|folder| self.failed_folders.contains(folder))
    }

    /// Takes `files` that have a result now out of the counts of the folders that `place` is in.
    fn stop_waiting(&mut self, place: &str, files: u64) {
        for folder in folders_above(place) {
            if let Some(waiting) = self.waiting_in.get_mut(folder) {
                *waiting -= files;
            }
        }
    }

    /// Reports `folder` as failed, together with every file in it that has no result yet.
    fn fail_folder(&mut self, folder: LocalFolder, error: Error) {
        let files = self.waiting_in.get(&folder.place).copied().unwrap_or(0);
        let from = match &folder.path {
            Some(path) => format!("{} ({})", shown_path(path), count_files(files)),
            None => count_files(files),
        };
        let paths = from_to(&from, &remote_path(&self.destination, &folder.place));
        self.report.failed(files, &cannot_copy(&paths, error));
        self.stop_waiting(&folder.place, files);
        self.failed_folders.insert(folder.place);
    }
}

/// What the server has at `place`.
fn take_entry(existing: &mut Existing, place: &str) -> Result<RemoteEntry> {
    existing.remove(place).unwrap_or(Ok(RemoteEntry::Missing))
}

fn cannot_copy(paths: &str, error: Error) -> Error {
    error.context(format!("cannot copy {paths}"))
}

fn log_decision(copy: &FileCopy) {
    let existing = copy.existing.as_ref();
    debug!(
        file = %copy.local.shown_path(),
        path = escape_for_terminal_display(&copy.remote),
        decision = "copy",
        reason = %copy.reason,
        local_size = copy.local.size,
        local_time = copy.local.modified,
        server_size = existing.and_then(|file| file.size),
        server_time = existing.and_then(|file| file.modified),
        "file decided"
    );
}
