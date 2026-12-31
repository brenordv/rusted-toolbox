//! One run of diffcp: look at the sources, connect, look at the server, create folders, copy files.

use crate::connection::login::KeyFile;
use crate::connection::{Connection, Environment, Failure};
use crate::destination::{full_path, must_be_a_folder, split_last};
use crate::local_scan::{LocalTree, scan};
use crate::models::{CompareMode, CopyConfig, RemoteEntry};
use crate::remote_hash::RemoteHasher;
use crate::remote_listing::{Existing, find_existing, home_folder, impossible_on_windows, look_up};
use crate::report::Report;
use crate::tree_copy::TreeCopy;
use crate::workers::Workers;
use anyhow::{Error, Result, anyhow};
use common_capture::cancel::flag_set;
use common_cli::stream_run::{Interrupted, RunResult};
use common_utils::string_utils::escape_for_terminal_display;
use russh_sftp::client::SftpSession;
use std::io::Write;
use std::sync::Arc;
use std::sync::atomic::AtomicBool;
use std::time::Instant;
use tracing::{debug, error, warn};

/// How a run ended that no error stopped.
enum End {
    Complete,
    Interrupted,
}

/// Copies the sources of `config` to its destination. Prints the lines about the copy to `out`, and
/// logs every error, the one that ends the run included.
///
/// Calls `watch_for_ctrl_c` after the login. The run stops when the flag that it returns is set.
pub async fn run<W: Write>(
    config: &CopyConfig,
    environment: &Environment,
    out: W,
    watch_for_ctrl_c: impl FnOnce() -> Arc<AtomicBool>,
) -> RunResult {
    let mut report = Report::new(out, config.verbose, config.dry_run);
    run_with_report(config, environment, &mut report, watch_for_ctrl_c).await
}

/// Like [`run`], with a `report` that has no counts yet.
async fn run_with_report<W: Write>(
    config: &CopyConfig,
    environment: &Environment,
    report: &mut Report<W>,
    watch_for_ctrl_c: impl FnOnce() -> Arc<AtomicBool>,
) -> RunResult {
    if config.verify && !config.dry_run {
        report.count_checks();
    }
    let mut workers = Workers::default();
    let result = copy(config, environment, report, &mut workers, watch_for_ctrl_c).await;
    report.progress().end();
    match result {
        Ok(End::Complete) => {
            report.finish();
            RunResult::completed(report.all_ok())
        }
        Ok(End::Interrupted) => {
            warn!("Stopping");
            workers.stop(report).await;
            report.close_incomplete_files();
            report.stopped_early();
            RunResult::interrupted()
        }
        Err(error) => {
            workers.stop(report).await;
            report.close_incomplete_files();
            error!("{error:#}");
            report.stopped_early();
            RunResult::completed(false)
        }
    }
}

/// Does the work of [`run`]. An error of a file or folder goes to `report`. When the run ends before its
/// last file, the `workers` can still be at work.
///
/// # Errors
/// With the error that ends the run.
async fn copy<W: Write>(
    config: &CopyConfig,
    environment: &Environment,
    report: &mut Report<W>,
    workers: &mut Workers,
    watch_for_ctrl_c: impl FnOnce() -> Arc<AtomicBool>,
) -> Result<End> {
    let tree = scan_sources(config, report)?;
    let identity = config.identity.as_deref().map(KeyFile::read).transpose()?;

    let mut connection =
        Connection::open(&config.destination, config.port, identity, environment).await?;
    let ctrl_c = watch_for_ctrl_c();
    if config.progress {
        report.progress().show();
    }
    let work = async {
        report.progress().step("Starting SFTP");
        let sftp = Arc::new(connection.open_sftp().await?);
        let copied = copy_tree(&sftp, &connection, config, tree, report, workers, &ctrl_c);
        match copied.await {
            Ok(()) => Ok(End::Complete),
            // The hashing of local files can notice Ctrl+C first.
            Err(Failure::Step(error)) if error.is::<Interrupted>() => Ok(End::Interrupted),
            Err(Failure::Step(error)) => Err(error),
            Err(Failure::Connection(error)) => Err(connection.lost(error).await),
        }
    };
    tokio::select! {
        biased;
        end = work => end,
        () = flag_set(&ctrl_c) => Ok(End::Interrupted),
    }
}

/// Finds out what the sources hold. What cannot be copied goes to `report`.
fn scan_sources<W: Write>(config: &CopyConfig, report: &mut Report<W>) -> Result<LocalTree> {
    let started = Instant::now();
    debug!(
        step = "scan",
        sources = config.sources.len(),
        "step started"
    );
    let tree = scan(&config.sources, config.recursive)?;
    debug!(
        step = "scan",
        files = tree.files.len(),
        bytes = tree.bytes(),
        elapsed_ms = started.elapsed().as_millis() as u64,
        "step ended"
    );

    report.skipped(tree.skipped);
    for failure in &tree.failures {
        report.failed(0, failure);
    }
    Ok(tree)
}

/// Copies `tree` to the destination of `config`. `sftp` is the first SFTP session of `connection`.
///
/// # Errors
/// [`Failure::Step`] when nothing can be copied to this destination, when the server cannot hash files
/// and the run needs it, and with the [`Interrupted`] marker after `ctrl_c` is set.
async fn copy_tree<W: Write>(
    sftp: &Arc<SftpSession>,
    connection: &Connection,
    config: &CopyConfig,
    mut tree: LocalTree,
    report: &mut Report<W>,
    workers: &mut Workers,
    ctrl_c: &Arc<AtomicBool>,
) -> Result<(), Failure> {
    let hasher = if config.verify || config.compare == CompareMode::Hashes {
        report.progress().step("Checking the hash command");
        Some(RemoteHasher::find(connection).await?)
    } else {
        None
    };
    report.progress().step("Looking at the server");
    let home = home_folder(sftp).await?;
    let mut destination = full_path(&home, &config.destination.path);
    debug!(path = %escape_for_terminal_display(&destination), "destination");

    let known = if connection.is_windows_server() {
        impossible_on_windows(&tree)
    } else {
        Existing::new()
    };
    let needs_folder = !tree.is_one_file || must_be_a_folder(&config.destination.path);
    let existing = match find_target(sftp, &destination, needs_folder).await? {
        Target::Folder => list_server(sftp, &destination, &tree, known).await?,
        Target::NewFolder => known,
        Target::Unknown(error) => Existing::from([(String::new(), Err(error))]),
        // The file does not keep its own name, so that name does not matter.
        Target::OnlyFile(entry) => {
            let (folder, name) = split_last(&destination);
            let (folder, name) = (folder.to_owned(), name.to_owned());
            tree.files[0].place.clone_from(&name);
            destination = folder;
            let entry = match entry {
                RemoteEntry::Missing if config.dry_run => new_file_in(sftp, &destination).await?,
                entry => Ok(entry),
            };
            Existing::from([(String::new(), Ok(RemoteEntry::Folder)), (name, entry)])
        }
    };

    let mut copy = TreeCopy::new(connection, sftp, destination, config, report, workers);
    if let Some(hasher) = hasher {
        copy = copy.with_hasher(hasher, Arc::clone(ctrl_c));
    }
    copy.run(tree, existing).await
}

/// What the destination is for a run.
enum Target {
    /// A folder that exists.
    Folder,
    /// A folder that does not exist, in one that does.
    NewFolder,
    /// The new name of the only file, with what the server has there.
    OnlyFile(RemoteEntry),
    /// The server does not tell.
    Unknown(Error),
}

/// Looks at `destination`, a full path.
///
/// # Errors
/// [`Failure::Step`] when `destination` cannot be the folder that the run needs.
async fn find_target(
    sftp: &SftpSession,
    destination: &str,
    needs_folder: bool,
) -> Result<Target, Failure> {
    let entry = match look_up(sftp, destination).await {
        Err(Failure::Step(error)) => return Ok(Target::Unknown(error)),
        entry => entry?,
    };
    let shown = escape_for_terminal_display(destination);
    match entry {
        RemoteEntry::Folder => return Ok(Target::Folder),
        file if !needs_folder => return Ok(Target::OnlyFile(file)),
        RemoteEntry::File(_) => {
            return Err(Failure::Step(anyhow!(
                "{shown} on the server is a file, and the destination must be a folder"
            )));
        }
        RemoteEntry::Missing => {}
    }

    let (parent, _) = split_last(destination);
    match look_up(sftp, parent).await {
        Ok(RemoteEntry::Folder) => Ok(Target::NewFolder),
        Ok(_) => Err(Failure::Step(anyhow!(
            "the folder {shown} cannot be created on the server: there is no folder {}, and the \
             tool creates only the last folder of the destination",
            escape_for_terminal_display(parent)
        ))),
        Err(Failure::Step(error)) => Ok(Target::Unknown(error)),
        Err(lost) => Err(lost),
    }
}

/// What a dry run finds at the path of a new file in `folder`. The error is the reason why the server
/// would refuse to create the file. Without a dry run, the request that opens the file tells it.
async fn new_file_in(sftp: &SftpSession, folder: &str) -> Result<Result<RemoteEntry>, Failure> {
    match look_up(sftp, folder).await {
        Ok(RemoteEntry::Folder) => Ok(Ok(RemoteEntry::Missing)),
        Ok(_) => Ok(Err(anyhow!(
            "there is no folder {}",
            escape_for_terminal_display(folder)
        ))),
        Err(Failure::Step(error)) => Ok(Err(error)),
        Err(lost) => Err(lost),
    }
}

/// Looks for the files and folders of `tree` in `destination`, a folder on the server. It asks nothing
/// about what is in `known`.
async fn list_server(
    sftp: &SftpSession,
    destination: &str,
    tree: &LocalTree,
    known: Existing,
) -> Result<Existing, Failure> {
    let started = Instant::now();
    debug!(
        step = "list",
        files = tree.files.len(),
        bytes = tree.bytes(),
        "step started"
    );
    let existing = find_existing(sftp, destination, tree, known).await?;
    debug!(
        step = "list",
        elapsed_ms = started.elapsed().as_millis() as u64,
        "step ended"
    );
    Ok(existing)
}

#[cfg(test)]
mod tests;
