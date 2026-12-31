//! What exists on the server.

use crate::connection::server_text;
use crate::models::{RemoteEntry, RemoteFile};
use crate::upload::CopyFailure;
use anyhow::anyhow;
use common_utils::string_utils::escape_for_terminal_display;
use russh_sftp::client::SftpSession;
use russh_sftp::client::error::Error as SftpError;
use russh_sftp::protocol::StatusCode;

/// The full path of the folder where paths without a `/` at their start begin.
///
/// # Errors
/// [`CopyFailure::Untouched`] when the server refuses to tell, and [`CopyFailure::NotStarted`] when it
/// does not answer.
pub async fn home_folder(sftp: &SftpSession) -> Result<String, CopyFailure> {
    match sftp.canonicalize(".").await {
        Ok(path) => Ok(path),
        Err(error) => Err(no_answer("find the home folder", error)),
    }
}

/// What `path` is on the server. A link counts as what it points to.
///
/// # Errors
/// [`CopyFailure::Untouched`] when the server refuses to tell, and [`CopyFailure::NotStarted`] when it
/// does not answer.
pub async fn look_up(sftp: &SftpSession, path: &str) -> Result<RemoteEntry, CopyFailure> {
    match sftp.metadata(path).await {
        Ok(attributes) if attributes.is_dir() => Ok(RemoteEntry::Folder),
        Ok(attributes) => Ok(RemoteEntry::File(RemoteFile {
            size: attributes.size,
            modified: attributes.mtime,
            mode: attributes.permissions,
        })),
        Err(SftpError::Status(status)) if status.status_code == StatusCode::NoSuchFile => {
            Ok(RemoteEntry::Missing)
        }
        Err(error) => {
            let operation = format!("look at {}", escape_for_terminal_display(path));
            Err(no_answer(&operation, error))
        }
    }
}

fn no_answer(operation: &str, error: SftpError) -> CopyFailure {
    match error {
        SftpError::Status(_) => CopyFailure::Untouched(anyhow!(
            "cannot {operation} on the server: {}",
            server_text(&error)
        )),
        lost => CopyFailure::NotStarted(lost.into()),
    }
}
