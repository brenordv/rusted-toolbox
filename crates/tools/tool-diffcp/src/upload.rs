//! Copies the bytes of one file to the server.

use crate::connection::server_text;
use crate::models::{LocalFile, RemoteFile};
use anyhow::{Error, anyhow};
use common_utils::string_utils::{escape_for_terminal_display, non_blank};
use russh_sftp::client::SftpSession;
use russh_sftp::client::error::Error as SftpError;
use russh_sftp::protocol::{FileAttributes, OpenFlags};
use std::fmt::Display;
use std::io;
use tokio::fs::File;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tracing::warn;

/// How much is read from the local file at once.
const PIECE_SIZE: usize = 256 * 1024;

/// Why a file was not copied, and what that leaves behind.
#[derive(Debug)]
pub enum CopyFailure {
    /// The server has what it had before, and the connection works.
    Untouched(Error),
    /// The server has a part of the file, and the connection works.
    Incomplete(Error),
    /// The connection is gone, and the server has what it had before.
    NotStarted(Error),
    /// The connection is gone, and the server can have a part of the file.
    CutOff {
        /// Names the file that is incomplete.
        incomplete: Error,
        /// What the SFTP client says about the connection.
        lost: Error,
    },
}

/// Writes `local` to the path `remote` on the server and returns the number of bytes that the server
/// confirmed. A file that exists there is overwritten in place and keeps its mode. `existing` is what
/// the server told about it.
///
/// # Errors
/// See [`CopyFailure`]. The error of [`CopyFailure::Untouched`] and [`CopyFailure::Incomplete`] names
/// the operation, both paths, and the answer of the server.
pub async fn upload(
    sftp: &SftpSession,
    local: &LocalFile,
    remote: &str,
    existing: Option<&RemoteFile>,
) -> Result<u64, CopyFailure> {
    let paths = format!(
        "{} to {} on the server",
        local.shown_path(),
        escape_for_terminal_display(remote)
    );

    // The request to open the file on the server also empties it, so a local file that cannot be
    // opened has to fail before that.
    let mut source = File::open(&local.path)
        .await
        .map_err(|error| CopyFailure::Untouched(failed_to("open the local file", &paths, error)))?;

    let attributes = FileAttributes {
        permissions: local.mode,
        ..FileAttributes::empty()
    };
    let flags = OpenFlags::WRITE | OpenFlags::CREATE | OpenFlags::TRUNCATE;
    let mut target = sftp
        .open_with_flags_and_attributes(remote, flags, attributes)
        .await
        .map_err(|error| match error {
            SftpError::Status(_) => {
                CopyFailure::Untouched(refused_open(&paths, &server_text(&error), existing))
            }
            lost => cut_off(&paths, lost.into()),
        })?;

    let mut piece = vec![0; PIECE_SIZE];
    let mut sent = 0;
    loop {
        let count = source.read(&mut piece).await.map_err(|error| {
            CopyFailure::Incomplete(left_incomplete("read the local file", &paths, error))
        })?;
        if count == 0 {
            break;
        }
        target
            .write_all(&piece[..count])
            .await
            .map_err(|error| write_failure("write", &paths, error))?;
        sent += count as u64;
    }
    // The server confirms the writes in the background. Only this call returns the errors of the
    // last ones.
    target
        .close()
        .await
        .map_err(|error| write_failure("close", &paths, error))?;

    // This also finds a destination that is the source itself: the request to open it emptied both.
    if sent < local.size {
        let reason = format!(
            "it got shorter during the copy, from {} to {sent} bytes",
            local.size
        );
        let error = left_incomplete("read the whole local file", &paths, reason);
        return Err(CopyFailure::Incomplete(error));
    }
    if sent > local.size {
        warn!(
            "the size of {} changed from {} to {sent} bytes during the copy",
            local.shown_path(),
            local.size
        );
    }
    Ok(sent)
}

/// Tells a refusal of the server from a lost connection. The SFTP client returns both as an
/// [`io::Error`], and only a lost connection has the client's own error inside.
fn write_failure(operation: &str, paths: &str, error: io::Error) -> CopyFailure {
    let inner = error
        .get_ref()
        .and_then(|inner| inner.downcast_ref::<SftpError>());
    match inner {
        None | Some(SftpError::Status(_)) => {
            let text = non_blank(&error.to_string())
                .map(|text| escape_for_terminal_display(&text))
                .unwrap_or_else(|| "the server gave no reason".to_owned());
            CopyFailure::Incomplete(left_incomplete(operation, paths, text))
        }
        Some(_) => cut_off(paths, error.into()),
    }
}

fn cut_off(paths: &str, lost: Error) -> CopyFailure {
    CopyFailure::CutOff {
        incomplete: anyhow!("cannot copy {paths}: the file is incomplete on the server"),
        lost,
    }
}

/// The error of an open request that the server refused. A file of another owner gets the same answer
/// as a read-only one, so the error speaks of a read-only file only when the known mode says so.
fn refused_open(paths: &str, server_text: &str, existing: Option<&RemoteFile>) -> Error {
    let error = failed_to("open the file on the server", paths, server_text);
    match existing.and_then(|file| file.mode) {
        Some(mode) if mode & 0o200 == 0 => anyhow!("{error}. The file on the server is read-only"),
        _ => error,
    }
}

fn failed_to(operation: &str, paths: &str, reason: impl Display) -> Error {
    anyhow!("cannot copy {paths}: failed to {operation}: {reason}")
}

fn left_incomplete(operation: &str, paths: &str, reason: impl Display) -> Error {
    let error = failed_to(operation, paths, reason);
    anyhow!("{error}. The file is incomplete on the server")
}

#[cfg(test)]
mod tests;
