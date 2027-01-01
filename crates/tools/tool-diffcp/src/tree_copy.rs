//! Copies a tree to a folder on the server, after the look at what is there.

use crate::compare::compare;
use crate::connection::Failure;
use crate::destination::{folders_above, remote_path};
use crate::local_scan::LocalTree;
use crate::models::{
    CompareMode, CopyConfig, CopyReason, FileCopy, LocalFile, LocalFolder, RemoteEntry, RemoteFile,
    from_to, shown_path,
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
use tracing::{debug, field};

/// The copy of one tree.
pub struct TreeCopy<'a, W: Write> {
    sftp: &'a SftpSession,
    /// The full path of the folder on the server that gets the tree.
    destination: String,
    config: &'a CopyConfig,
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
        config: &'a CopyConfig,
        report: &'a mut Report<W>,
    ) -> Self {
        Self {
            sftp,
            destination,
            config,
            report,
            waiting_in: HashMap::new(),
            failed_folders: HashSet::new(),
        }
    }

    /// Copies what the server needs of `tree`. `existing` is what it has at the places of the tree. A
    /// file or folder that fails goes to the report. A dry run ends after the decisions, and the server
    /// gets no request.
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

        if self.config.dry_run {
            self.show(&new_folders, &copies);
            return Ok(());
        }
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

    /// Returns the files to copy. The others have their result in the report.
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
            let existing = match found {
                Ok(existing) => existing,
                Err(error) => {
                    let paths = from_to(&file.shown_path(), &remote);
                    self.report.failed(1, &cannot_copy(&paths, error));
                    self.stop_waiting(&file.place, 1);
                    continue;
                }
            };
            let reason = compare(self.config.compare, &file, existing.as_ref());
            log_decision(&file, &remote, existing.as_ref(), reason);
            let Some(reason) = reason else {
                self.report.left_alone();
                self.stop_waiting(&file.place, 1);
                continue;
            };
            copies.push(FileCopy {
                local: file,
                remote,
                existing,
                reason,
                must_be_new: self.config.compare == CompareMode::Missing,
            });
        }
        copies
    }

    /// Reports what a run would do with the `folders` that are missing and with the `copies`.
    fn show(&mut self, folders: &[LocalFolder], copies: &[FileCopy]) {
        for folder in folders {
            self.report
                .creating(&remote_path(&self.destination, &folder.place));
        }
        for copy in copies {
            self.report.copying(copy);
            self.report.copied(copy, copy.local.size);
        }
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

        if self.config.preserve_timestamp {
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

/// Logs that `file` is copied to `remote` for `reason`, or that it is not copied.
fn log_decision(
    file: &LocalFile,
    remote: &str,
    existing: Option<&RemoteFile>,
    reason: Option<CopyReason>,
) {
    debug!(
        file = %file.shown_path(),
        path = escape_for_terminal_display(remote),
        decision = if reason.is_some() { "copy" } else { "skip" },
        reason = reason.map(field::display),
        local_size = file.size,
        local_time = file.modified,
        server_size = existing.and_then(|file| file.size),
        server_time = existing.and_then(|file| file.modified),
        "file decided"
    );
}
