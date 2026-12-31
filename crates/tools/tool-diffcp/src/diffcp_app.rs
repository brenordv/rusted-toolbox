//! One run of diffcp: look at the source, connect, look at the destination, copy.

use crate::connection::login::KeyFile;
use crate::connection::{Connection, Environment};
use crate::destination::{full_path, join, must_be_a_folder};
use crate::local_scan::read_source;
use crate::models::{CopyConfig, CopyReason, LocalFile, RemoteEntry, RemoteFile};
use crate::remote_listing::{home_folder, look_up};
use crate::report::Report;
use crate::upload::{CopyFailure, upload};
use anyhow::{Error, Result, anyhow};
use common_cli::stream_run::RunResult;
use common_utils::string_utils::escape_for_terminal_display;
use russh_sftp::client::SftpSession;
use std::io::Write;
use std::time::Instant;
use tracing::{debug, error};

/// Copies the source of `config` to its destination. Prints the lines about the copy to `out`, and logs
/// every error, the one that ends the run included.
pub async fn run<W: Write>(config: &CopyConfig, environment: &Environment, out: W) -> RunResult {
    let mut report = Report::new(out, config.verbose);
    match copy(config, environment, &mut report).await {
        Ok(()) => {
            report.finish();
            RunResult::completed(report.all_ok())
        }
        Err(failure) => {
            error!("{failure:#}");
            report.stopped_early();
            RunResult::completed(false)
        }
    }
}

/// Does the work of [`run`]. An error of the file itself goes to `report`.
///
/// # Errors
/// With the error that ends the run.
async fn copy<W: Write>(
    config: &CopyConfig,
    environment: &Environment,
    report: &mut Report<W>,
) -> Result<()> {
    let source = read_source(&config.source)?;
    let identity = config.identity.as_deref().map(KeyFile::read).transpose()?;

    let mut connection =
        Connection::open(&config.destination, config.port, identity, environment).await?;
    let sftp = connection.open_sftp().await?;

    match copy_file(&sftp, &source, &config.destination.path, report).await {
        Ok(bytes) => report.copied(bytes),
        Err(Failure::Destination(error)) => return Err(error),
        Err(Failure::Copy(CopyFailure::Untouched(error) | CopyFailure::Incomplete(error))) => {
            report.failed(&error);
        }
        Err(Failure::Copy(CopyFailure::NotStarted(error))) => {
            return Err(connection.lost(error).await);
        }
        Err(Failure::Copy(CopyFailure::CutOff { incomplete, lost })) => {
            report.failed(&incomplete);
            return Err(connection.lost(lost).await);
        }
    }
    Ok(())
}

/// Why [`copy_file`] failed.
enum Failure {
    /// Nothing can be copied to this destination.
    Destination(Error),
    Copy(CopyFailure),
}

impl From<CopyFailure> for Failure {
    fn from(failure: CopyFailure) -> Self {
        Self::Copy(failure)
    }
}

/// The path on the server that `source` gets with `destination`, the path as it is on the command line.
/// Also returns the file that the server has there.
async fn find_target(
    sftp: &SftpSession,
    source: &LocalFile,
    destination: &str,
) -> Result<(String, Option<RemoteFile>), Failure> {
    let home = home_folder(sftp).await.map_err(|failure| match failure {
        // Without the home folder, the path of no file is known.
        CopyFailure::Untouched(error) => Failure::Destination(error),
        other => Failure::Copy(other),
    })?;
    let mut path = full_path(&home, destination);
    debug!(path = %escape_for_terminal_display(&path), "destination");

    let mut entry = look_up(sftp, &path).await?;
    let shown = escape_for_terminal_display(&path);
    match entry {
        RemoteEntry::Folder => {
            path = join(&path, &source.name);
            entry = look_up(sftp, &path).await?;
        }
        RemoteEntry::Missing if must_be_a_folder(destination) => {
            return Err(Failure::Destination(anyhow!(
                "the folder {shown} does not exist on the server"
            )));
        }
        RemoteEntry::File(_) if must_be_a_folder(destination) => {
            return Err(Failure::Destination(anyhow!(
                "{shown} on the server is a file, and the destination must be a folder"
            )));
        }
        RemoteEntry::Missing | RemoteEntry::File(_) => {}
    }

    match entry {
        RemoteEntry::Missing => Ok((path, None)),
        RemoteEntry::File(file) => Ok((path, Some(file))),
        RemoteEntry::Folder => Err(Failure::Copy(CopyFailure::Untouched(anyhow!(
            "cannot copy {} to {} on the server: there is a folder with that name",
            source.shown_path(),
            escape_for_terminal_display(&path)
        )))),
    }
}

/// Copies `source` to `destination`, the path as it is on the command line, and returns the number of
/// bytes.
async fn copy_file<W: Write>(
    sftp: &SftpSession,
    source: &LocalFile,
    destination: &str,
    report: &mut Report<W>,
) -> Result<u64, Failure> {
    let (path, existing) = find_target(sftp, source, destination).await?;
    let reason = match existing {
        None => CopyReason::New,
        Some(_) => CopyReason::Overwrites,
    };
    debug!(
        file = %source.shown_path(),
        path = escape_for_terminal_display(&path),
        decision = "copy",
        %reason,
        local_size = source.size,
        local_time = source.modified,
        server_size = existing.as_ref().and_then(|file| file.size),
        server_time = existing.as_ref().and_then(|file| file.modified),
        "file decided"
    );
    report.decided(1);
    report.copying(source, reason);

    let started = Instant::now();
    debug!(
        step = "upload",
        files = 1,
        bytes = source.size,
        "step started"
    );
    let bytes = upload(sftp, source, &path, existing.as_ref()).await?;
    debug!(
        step = "upload",
        bytes,
        elapsed_ms = started.elapsed().as_millis() as u64,
        "step ended"
    );
    Ok(bytes)
}

#[cfg(test)]
mod tests;
