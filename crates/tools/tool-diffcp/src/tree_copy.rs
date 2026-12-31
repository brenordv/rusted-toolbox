//! Copies a tree to a folder on the server, after the look at what is there.

use crate::compare::{Decision, compare};
use crate::connection::Failure;
use crate::destination::{folders_above, remote_path};
use crate::local_hash::{Hash, hash_files};
use crate::local_scan::LocalTree;
use crate::models::{
    CompareMode, CopyConfig, CopyReason, FileCopy, LocalFile, LocalFolder, RemoteEntry, RemoteFile,
    from_to, shown_path,
};
use crate::remote_hash::{Answers, RemoteHasher};
use crate::remote_listing::{Existing, create_folder};
use crate::report::{Report, count_files};
use crate::upload::{set_time, upload};
use anyhow::{Error, Result, anyhow};
use common_utils::string_utils::escape_for_terminal_display;
use russh::Channel;
use russh::client::Msg;
use russh_sftp::client::SftpSession;
use sha2::{Digest, Sha256};
use std::collections::{HashMap, HashSet};
use std::io::Write;
use std::sync::Arc;
use std::sync::atomic::AtomicBool;
use std::time::Instant;
use tracing::{debug, field, warn};

/// The copy of one tree.
pub struct TreeCopy<'a, W: Write> {
    sftp: &'a SftpSession,
    /// The full path of the folder on the server that gets the tree.
    destination: String,
    config: &'a CopyConfig,
    report: &'a mut Report<W>,
    /// Hashes files on the server, when the run needs it.
    hasher: Option<RemoteHasher<'a>>,
    /// Ends the hashing of local files.
    ctrl_c: Arc<AtomicBool>,
    /// How many files without a result each folder has, with the files of the folders in it. It is right
    /// until the first copy starts.
    waiting_in: HashMap<String, u64>,
    /// The places of the folders that failed. Nothing below them is copied.
    failed_folders: HashSet<String>,
}

/// A file that arrived and whose hash is not checked yet.
struct SentFile {
    copy: FileCopy,
    bytes: u64,
    /// The hash of the bytes that were sent.
    hash: Hash,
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
            hasher: None,
            ctrl_c: Arc::default(),
            waiting_in: HashMap::new(),
            failed_folders: HashSet::new(),
        }
    }

    /// Adds what a run needs that compares hashes or checks the copies.
    pub fn with_hasher(mut self, hasher: RemoteHasher<'a>, ctrl_c: Arc<AtomicBool>) -> Self {
        self.hasher = Some(hasher);
        self.ctrl_c = ctrl_c;
        self
    }

    /// Copies what the server needs of `tree`. `existing` is what it has at the places of the tree. A
    /// file or folder that fails goes to the report. A dry run ends after the decisions, and nothing
    /// changes on the server.
    ///
    /// # Errors
    /// [`Failure::Step`] when the hash command does not run, and [`Failure::Connection`].
    pub async fn run(mut self, tree: LocalTree, mut existing: Existing) -> Result<(), Failure> {
        self.report.decided(tree.files.len() as u64);
        for file in &tree.files {
            for folder in folders_above(&file.place) {
                *self.waiting_in.entry(folder.to_owned()).or_default() += 1;
            }
        }
        let new_folders = self.decide_folders(tree.folders, &mut existing);
        let (mut copies, same_size) = self.decide_files(tree.files, &mut existing);
        if !same_size.is_empty() {
            copies.append(&mut self.compare_hashes(same_size).await?);
        }

        if self.config.dry_run {
            self.show(&new_folders, &copies);
            return Ok(());
        }
        // The server can refuse one more channel, and then nothing has changed there yet.
        let for_check = if self.config.verify && !copies.is_empty() {
            Some(self.hasher()?.open_channel().await?)
        } else {
            None
        };
        self.create_folders(new_folders).await?;
        let sent = self.copy_files(copies).await?;
        match for_check {
            Some(channel) if !sent.is_empty() => self.verify(channel, sent).await,
            _ => Ok(()),
        }
    }

    fn hasher(&self) -> Result<&RemoteHasher<'a>, Failure> {
        let missing = || Failure::Step(anyhow!("the run has no hash command"));
        self.hasher.as_ref().ok_or_else(missing)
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

    /// Returns the files to copy, and the ones that only [`compare_hashes`](Self::compare_hashes) can
    /// decide. The others have their result in the report.
    fn decide_files(
        &mut self,
        files: Vec<LocalFile>,
        existing: &mut Existing,
    ) -> (Vec<FileCopy>, Vec<FileCopy>) {
        let mut copies = Vec::new();
        let mut same_size = Vec::new();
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
            let (reason, group) = match compare(self.config.compare, &file, existing.as_ref()) {
                Decision::Copy(reason) => {
                    log_decision(&file, &remote, existing.as_ref(), Some(reason));
                    (reason, &mut copies)
                }
                // This is the reason until both hashes are known.
                Decision::CompareHashes => (CopyReason::NoHash, &mut same_size),
                Decision::Skip => {
                    log_decision(&file, &remote, existing.as_ref(), None);
                    self.leave_alone(&file.place);
                    continue;
                }
            };
            group.push(FileCopy {
                local: file,
                remote,
                existing,
                reason,
                must_be_new: self.config.compare == CompareMode::Missing,
            });
        }
        (copies, same_size)
    }

    /// Compares the content of the `files` with the files of the same size on the server, and returns the
    /// ones to copy. The others have their result in the report.
    async fn compare_hashes(&mut self, files: Vec<FileCopy>) -> Result<Vec<FileCopy>, Failure> {
        let started = Instant::now();
        debug!(
            step = "compare hashes",
            files = files.len(),
            bytes = files.iter().map(|file| file.local.size).sum::<u64>(),
            "step started"
        );
        let hasher = self.hasher()?;
        let on_server = async {
            let channel = hasher.open_channel().await?;
            let paths: Vec<&str> = files.iter().map(|file| &*file.remote).collect();
            hasher.hash(channel, &paths).await
        };
        let on_this_machine = async {
            let paths = files.iter().map(|file| file.local.path.clone()).collect();
            hash_files(paths, Arc::clone(&self.ctrl_c))
                .await
                .map_err(Failure::Step)
        };
        let (answers, local_hashes) = tokio::try_join!(on_server, on_this_machine)?;
        debug!(
            step = "compare hashes",
            elapsed_ms = started.elapsed().as_millis() as u64,
            "step ended"
        );
        let Answers { hashes, end } = answers;
        let server_hashes = hashes.unwrap_or_else(|| vec![None; files.len()]);
        warn_without_hash(&server_hashes, &end);

        let mut copies = Vec::new();
        for ((mut file, local), on_server) in files.into_iter().zip(local_hashes).zip(server_hashes)
        {
            let local = match local {
                Ok(hash) => hash,
                Err(error) => {
                    self.report.failed(1, &cannot_copy(&file.paths(), error));
                    self.stop_waiting(&file.local.place, 1);
                    continue;
                }
            };
            let reason = match on_server {
                Some(hash) if hash == local => None,
                Some(_) => Some(CopyReason::ContentDiffers),
                None => Some(CopyReason::NoHash),
            };
            log_decision(&file.local, &file.remote, file.existing.as_ref(), reason);
            match reason {
                Some(reason) => {
                    file.reason = reason;
                    copies.push(file);
                }
                None => self.leave_alone(&file.local.place),
            }
        }
        Ok(copies)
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

    /// Copies the files, and returns the ones to check.
    async fn copy_files(&mut self, mut copies: Vec<FileCopy>) -> Result<Vec<SentFile>, Failure> {
        copies.retain(|copy| !self.is_in_failed_folder(&copy.local.place));
        let started = Instant::now();
        debug!(
            step = "upload",
            files = copies.len(),
            bytes = copies.iter().map(|copy| copy.local.size).sum::<u64>(),
            "step started"
        );
        let mut to_check = Vec::new();
        for copy in copies {
            to_check.extend(self.copy_file(copy).await?);
        }
        debug!(
            step = "upload",
            elapsed_ms = started.elapsed().as_millis() as u64,
            "step ended"
        );
        Ok(to_check)
    }

    /// Copies one file. Returns it when it arrived and the run checks the copies.
    async fn copy_file(&mut self, copy: FileCopy) -> Result<Option<SentFile>, Failure> {
        self.report.copying(&copy);
        let mut hasher = self.config.verify.then(Sha256::new);
        let opening = || self.report.opening(&copy);
        let bytes = match upload(self.sftp, &copy, hasher.as_mut(), opening).await {
            Ok(bytes) => bytes,
            Err(Failure::Step(error)) => {
                self.report.copy_failed(&copy, &error);
                return Ok(None);
            }
            Err(lost) => return Err(lost),
        };
        // No wait for the server may come between the end of the upload and this line. A run that
        // stops there would call a complete file incomplete.
        self.report.copied(&copy, bytes);

        if self.config.preserve_timestamp {
            match set_time(self.sftp, &copy).await {
                Ok(()) => {}
                Err(Failure::Step(error)) => {
                    self.report.failed_after_the_copy(1, bytes, &error);
                    return Ok(None);
                }
                Err(lost) => return Err(lost),
            }
        }
        Ok(hasher.map(|hasher| SentFile {
            copy,
            bytes,
            hash: hasher.finalize().into(),
        }))
    }

    /// Compares the hashes of the `files` on the server with what was sent. `channel` is for the command.
    async fn verify(&mut self, channel: Channel<Msg>, files: Vec<SentFile>) -> Result<(), Failure> {
        let started = Instant::now();
        let bytes = files.iter().map(|file| file.bytes).sum::<u64>();
        debug!(step = "verify", files = files.len(), bytes, "step started");
        let paths: Vec<&str> = files.iter().map(|file| &*file.copy.remote).collect();
        let Answers { hashes, end } = self.hasher()?.hash(channel, &paths).await?;
        debug!(
            step = "verify",
            elapsed_ms = started.elapsed().as_millis() as u64,
            "step ended"
        );

        let Some(hashes) = hashes else {
            let count = files.len() as u64;
            let error = anyhow!(
                "{} arrived but {} not checked: the answer of the server does not match the list of \
                 files {end}",
                count_files(count),
                if count == 1 { "was" } else { "were" }
            );
            self.report.failed_after_the_copy(count, bytes, &error);
            return Ok(());
        };
        warn_without_hash(&hashes, &end);
        for (file, hash) in files.iter().zip(hashes) {
            let problem = match hash {
                Some(hash) if hash == file.hash => {
                    self.report.verified();
                    continue;
                }
                Some(_) => "the hash on the server is different",
                None => "the server gave no hash",
            };
            let paths = file.copy.paths();
            let error = anyhow!("cannot verify the copy of {paths}: {problem}");
            self.report.failed_after_the_copy(1, file.bytes, &error);
        }
        Ok(())
    }

    /// Reports the file at `place` as skipped.
    fn leave_alone(&mut self, place: &str) {
        self.report.left_alone();
        self.stop_waiting(place, 1);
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

/// Warns when the server gave no hash for some files. `end` is how the hash command ended.
fn warn_without_hash(hashes: &[Option<Hash>], end: &str) {
    let count = hashes.iter().filter(|hash| hash.is_none()).count();
    if count > 0 {
        let files = count_files(count as u64);
        warn!("the server gave no hash for {files} {end}");
    }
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
