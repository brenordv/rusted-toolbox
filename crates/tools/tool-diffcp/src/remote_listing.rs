//! What exists on the server, and the creation of folders there.

use crate::connection::Failure;
use crate::destination::{place_in, remote_path};
use crate::local_scan::LocalTree;
use crate::models::{RemoteEntry, RemoteFile};
use anyhow::{Result, anyhow};
use common_utils::string_utils::escape_for_terminal_display;
use futures_util::stream::{self, StreamExt, TryStreamExt};
use russh_sftp::client::SftpSession;
use russh_sftp::client::error::Error as SftpError;
use russh_sftp::protocol::{FileAttributes, StatusCode};
use std::collections::{HashMap, HashSet};
use std::mem::take;

/// How many folders are listed at the same time.
const AT_ONCE: usize = 16;

/// What the server has at each place, or why it does not tell. The server has nothing at a place that
/// is not here.
pub type Existing = HashMap<String, Result<RemoteEntry>>;

/// The places that a run asks about, by their [`any_case`] form.
type Wanted<'a> = HashMap<String, Vec<&'a str>>;

/// The full path of the folder where paths without a `/` at their start begin.
///
/// # Errors
/// [`Failure::Step`] when the server refuses to tell.
pub async fn home_folder(sftp: &SftpSession) -> Result<String, Failure> {
    let home = sftp.canonicalize(".").await;
    home.map_err(|error| refused("find the home folder", error))
}

/// What `path` is on the server. A link counts as what it points to.
///
/// # Errors
/// [`Failure::Step`] when the server refuses to tell.
pub async fn look_up(sftp: &SftpSession, path: &str) -> Result<RemoteEntry, Failure> {
    match sftp.metadata(path).await {
        Ok(attributes) => Ok(entry_of(&attributes)),
        Err(SftpError::Status(status)) if status.status_code == StatusCode::NoSuchFile => {
            Ok(RemoteEntry::Missing)
        }
        Err(error) => {
            let operation = format!("look at {}", escape_for_terminal_display(path));
            Err(refused(&operation, error))
        }
    }
}

/// Creates the folder `path`. A folder that is there already is fine.
///
/// # Errors
/// [`Failure::Step`] when the server refuses and has no folder there.
pub async fn create_folder(sftp: &SftpSession, path: &str) -> Result<(), Failure> {
    let Err(error) = sftp.create_dir(path).await else {
        return Ok(());
    };
    let operation = format!("create the folder {}", escape_for_terminal_display(path));
    let refusal = match refused(&operation, error) {
        Failure::Step(refusal) => refusal,
        lost => return Err(lost),
    };
    // The answer for a folder that exists is a plain failure.
    match look_up(sftp, path).await {
        Ok(RemoteEntry::Folder) => Ok(()),
        Err(lost @ Failure::Connection(_)) => Err(lost),
        Ok(_) | Err(Failure::Step(_)) => Err(Failure::Step(refusal)),
    }
}

/// The places of `tree` with a name that a Windows server cannot have, each with the reason. What is in
/// such a folder is not here.
pub fn impossible_on_windows(tree: &LocalTree) -> Existing {
    let files = tree.files.iter().map(|file| &file.place);
    let folders = tree.folders.iter().map(|folder| &folder.place);
    files
        .chain(folders)
        .filter_map(|place| {
            let name = place.rsplit_once('/').map_or(&**place, |(_, name)| name);
            let problem = windows_problem(name)?;
            let reason = anyhow!("the name {problem} on a Windows server");
            Some((place.clone(), Err(reason)))
        })
        .collect()
}

/// Why a file with this `name` would get lost on a Windows server, which reports a success all the same.
/// `None` for the other names, also for those that the server refuses itself.
fn windows_problem(name: &str) -> Option<&'static str> {
    let device = name.split_once('.').map_or(name, |(start, _)| start);
    if name.contains('\\') {
        Some(r"contains `\`, which separates folders")
    } else if name.contains(':') {
        Some("contains `:`, which starts the name of a hidden part of a file")
    } else if name.ends_with(['.', ' ']) {
        Some("ends with a dot or a space, which gets lost")
    } else if device.trim_end_matches(' ').eq_ignore_ascii_case("NUL") {
        Some("stands for a device that stores nothing")
    } else {
        None
    }
}

/// Looks for the files and folders of `tree` in the folder `destination`, which must exist. Lists only
/// the folders that both sides have, and keeps only what `tree` has too. The result has everything
/// that is in `known`, and the server gets no request about it.
///
/// # Errors
/// Only [`Failure::Connection`].
pub async fn find_existing(
    sftp: &SftpSession,
    destination: &str,
    tree: &LocalTree,
    known: Existing,
) -> Result<Existing, Failure> {
    let folders: HashSet<&str> = tree.folders.iter().map(|folder| &*folder.place).collect();
    let files = tree.files.iter().map(|file| &*file.place);
    let mut wanted = Wanted::new();
    for place in files.chain(folders.iter().copied()) {
        wanted.entry(any_case(place)).or_default().push(place);
    }

    let mut existing = known;
    existing.insert(String::new(), Ok(RemoteEntry::Folder));
    let named_sources = tree.named_sources.iter();
    let mut to_look_up: HashSet<String> = named_sources
        .filter(|place| !existing.contains_key(*place))
        .cloned()
        .collect();
    let mut to_list = HashSet::new();
    if tree.fills_destination {
        to_list.insert(String::new());
    }
    while !to_look_up.is_empty() || !to_list.is_empty() {
        let mut found = at_once(take(&mut to_look_up), async |place| {
            look_up(sftp, &remote_path(destination, place)).await
        })
        .await?;
        let listed = at_once(take(&mut to_list), async |folder| {
            list_folder(sftp, destination, folder, &wanted).await
        })
        .await?;

        for (folder, content) in listed {
            let entries = match content {
                Ok(entries) => entries,
                Err(error) => {
                    existing.insert(folder, Err(error));
                    continue;
                }
            };
            for (place, entry) in entries {
                match entry {
                    Some(entry) => found.push((place, Ok(entry))),
                    None => {
                        to_look_up.insert(place);
                    }
                }
            }
        }
        for (place, entry) in found {
            // The content of one source can have the name of another source.
            if existing.contains_key(&place) {
                continue;
            }
            if folders.contains(&*place) && matches!(entry, Ok(RemoteEntry::Folder)) {
                to_list.insert(place.clone());
            }
            existing.insert(place, entry);
        }
        to_look_up.retain(|place| !existing.contains_key(place));
    }
    Ok(existing)
}

/// `place` without the difference between small and capital letters.
///
/// Each server has its own rule for which names are the same. This one finds too many of them, so only
/// the server can tell whether two places with the same result are one.
pub fn any_case(place: &str) -> String {
    // Only both steps together bring `ς` and `σ` to one form, and `ß` and `ẞ` too.
    place.to_lowercase().to_uppercase()
}

/// The entries of `folder` that are in `wanted`, or can be there on a server that ignores letter case.
/// An entry is `None` when the listing does not tell what the server has at that place. That is so for a
/// link, which comes without its target, for an entry without a type, and for a name with other letters.
async fn list_folder(
    sftp: &SftpSession,
    destination: &str,
    folder: &str,
    wanted: &Wanted<'_>,
) -> Result<Vec<(String, Option<RemoteEntry>)>, Failure> {
    let path = remote_path(destination, folder);
    let listing = sftp.read_dir(&path).await.map_err(|error| {
        let operation = format!("list the folder {}", escape_for_terminal_display(&path));
        refused(&operation, error)
    })?;
    let mut entries = Vec::new();
    for entry in listing {
        let name = entry.file_name();
        // No server can have such a name. It would stand for an entry of another folder.
        if name.contains('/') {
            continue;
        }
        let place = place_in(folder, &name);
        let attributes = entry.metadata();
        let kind = attributes.file_type();
        let has_type = kind.is_dir() || kind.is_file();
        for &similar in wanted.get(&any_case(&place)).into_iter().flatten() {
            let is_told = has_type && similar == place;
            entries.push((similar.to_owned(), is_told.then(|| entry_of(&attributes))));
        }
    }
    Ok(entries)
}

/// Sends one `request` for each of the `places`, [`AT_ONCE`] of them at the same time. A refusal is
/// the result of its place.
///
/// # Errors
/// Only [`Failure::Connection`].
async fn at_once<T>(
    places: HashSet<String>,
    request: impl AsyncFn(&str) -> Result<T, Failure>,
) -> Result<Vec<(String, Result<T>)>, Failure> {
    let request = &request;
    stream::iter(places)
        .map(|place| async move {
            match request(&place).await {
                Ok(found) => Ok((place, Ok(found))),
                Err(Failure::Step(error)) => Ok((place, Err(error))),
                Err(lost) => Err(lost),
            }
        })
        .buffer_unordered(AT_ONCE)
        .try_collect()
        .await
}

fn entry_of(attributes: &FileAttributes) -> RemoteEntry {
    if attributes.is_dir() {
        return RemoteEntry::Folder;
    }
    RemoteEntry::File(RemoteFile {
        size: attributes.size,
        modified: attributes.mtime,
        mode: attributes.permissions,
    })
}

fn refused(operation: &str, error: SftpError) -> Failure {
    Failure::of_request(error, |text| {
        anyhow!("cannot {operation} on the server: {text}")
    })
}

#[cfg(test)]
mod tests;
