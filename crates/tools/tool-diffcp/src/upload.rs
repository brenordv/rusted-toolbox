//! Copies one file to the server.

use crate::connection::Failure;
use crate::models::FileCopy;
use crate::progress::{FileProgress, Progress};
use anyhow::{Error, anyhow};
use common_utils::string_utils::{escape_for_terminal_display, non_blank};
use russh_sftp::client::SftpSession;
use russh_sftp::client::error::Error as SftpError;
use russh_sftp::protocol::{FileAttributes, OpenFlags, StatusCode};
use sha2::{Digest, Sha256};
use std::fmt::Display;
use std::io;
use tokio::fs::File;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tracing::warn;

/// How much is read from the local file at once.
const PIECE_SIZE: usize = 256 * 1024;

/// Writes the content of the local file of `copy` to its path on the server, and returns the number of
/// bytes that the server confirmed. A file that exists there is overwritten in place and keeps its
/// mode. When the file must be new, the server refuses instead and keeps the file that it has.
///
/// Calls `opening` right before the first request that can change the file on the server. Every byte that
/// is sent also goes to `hasher`, so it has the hash of the file on the server when the copy works.
/// `progress` is the one of this file, and it counts the bytes that are sent.
///
/// # Errors
/// The error of [`Failure::Step`] names the operation, both paths, and the answer of the server. It
/// says when the file is incomplete on the server. After [`Failure::Connection`], the file is
/// incomplete when `opening` was called.
pub async fn upload(
    sftp: &SftpSession,
    copy: &FileCopy,
    mut hasher: Option<&mut Sha256>,
    progress: &mut FileProgress,
    opening: impl FnOnce(),
) -> Result<u64, Failure> {
    let local = &copy.local;
    let paths = copy.paths();

    // The request to open the file on the server also empties it, so a local file that cannot be
    // opened has to fail before that.
    let mut source = File::open(&local.path)
        .await
        .map_err(|error| Failure::Step(failed_to("open the local file", &paths, error)))?;

    let attributes = FileAttributes {
        permissions: local.mode,
        ..FileAttributes::empty()
    };
    let old_file = if copy.must_be_new {
        OpenFlags::EXCLUDE
    } else {
        OpenFlags::TRUNCATE
    };
    let flags = OpenFlags::WRITE | OpenFlags::CREATE | old_file;
    opening();
    let mut target = sftp
        .open_with_flags_and_attributes(&*copy.remote, flags, attributes)
        .await
        .map_err(|error| {
            let is_plain_failure = matches!(
                &error,
                SftpError::Status(status) if status.status_code == StatusCode::Failure
            );
            let may_exist = copy.must_be_new && is_plain_failure;
            Failure::of_request(error, |text| refused_open(copy, &text, may_exist))
        })?;

    let mut piece = vec![0; PIECE_SIZE];
    let mut sent = 0;
    loop {
        let count = source.read(&mut piece).await.map_err(|error| {
            Failure::Step(left_incomplete("read the local file", &paths, error))
        })?;
        if count == 0 {
            break;
        }
        target
            .write_all(&piece[..count])
            .await
            .map_err(|error| write_failure("write", &paths, error))?;
        if let Some(hasher) = &mut hasher {
            hasher.update(&piece[..count]);
        }
        sent += count as u64;
        progress.sent(count as u64);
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
        return Err(Failure::Step(error));
    }
    if sent > local.size {
        progress.print(|| {
            warn!(
                "the size of {} changed from {} to {sent} bytes during the copy",
                local.shown_path(),
                local.size
            );
        });
    }
    Ok(sent)
}

/// Gives the file of `copy` on the server the modification time of the local file. A time that SFTP
/// cannot send leaves the file as it is, with a warning.
///
/// # Errors
/// The error of [`Failure::Step`] names both paths and the answer of the server.
pub async fn set_time(
    sftp: &SftpSession,
    copy: &FileCopy,
    progress: &Progress,
) -> Result<(), Failure> {
    let Some(time) = copy
        .local
        .modified
        .and_then(|time| u32::try_from(time).ok())
    else {
        progress.print(|| {
            warn!(
                "the time of {} was not set on the server: SFTP has only times from 1970 to 2106",
                copy.local.shown_path()
            );
        });
        return Ok(());
    };
    // SFTP sets both times or none.
    let attributes = FileAttributes {
        atime: Some(time),
        mtime: Some(time),
        ..FileAttributes::empty()
    };
    sftp.set_metadata(&*copy.remote, attributes)
        .await
        .map_err(|error| {
            Failure::of_request(error, |text| {
                let error = failed_to("set the time", &copy.paths(), text);
                anyhow!("{error}. The content of the file arrived")
            })
        })
}

/// Tells a refusal of the server from a lost connection. The SFTP client returns both as an
/// [`io::Error`], and only a lost connection has the client's own error inside.
fn write_failure(operation: &str, paths: &str, error: io::Error) -> Failure {
    let inner = error
        .get_ref()
        .and_then(|inner| inner.downcast_ref::<SftpError>());
    match inner {
        None | Some(SftpError::Status(_)) => {
            let text = non_blank(&error.to_string())
                .map(|text| escape_for_terminal_display(&text))
                .unwrap_or_else(|| "the server gave no reason".to_owned());
            Failure::Step(left_incomplete(operation, paths, text))
        }
        Some(_) => Failure::Connection(error.into()),
    }
}

/// The error of the request to open the file of `copy` that the server refused. A file of another owner
/// gets the same answer as a read-only one, so the error speaks of a read-only file only when the known
/// mode says so. `may_exist` tells that the file must be new and that the server answered with a plain
/// failure, which is its answer for a file that exists.
fn refused_open(copy: &FileCopy, server_text: &str, may_exist: bool) -> Error {
    let error = failed_to("open the file on the server", &copy.paths(), server_text);
    let mode = copy.existing.as_ref().and_then(|file| file.mode);
    if may_exist {
        anyhow!("{error}. The server may have a file with that name already")
    } else if mode.is_some_and(|mode| mode & 0o200 == 0) {
        anyhow!("{error}. The file on the server is read-only")
    } else {
        error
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
