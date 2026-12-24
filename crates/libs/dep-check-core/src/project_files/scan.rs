//! The scan of a folder for lock and project files.

use super::{FileKind, Reached, check_open};
use std::collections::HashMap;
use std::fs::{self, File};
use std::io;
use std::path::{Path, PathBuf};
use walkdir::{DirEntry, WalkDir};

/// The most entries a scan that follows links walks. Links to sibling folders can multiply
/// the entries of a tree without ever forming a loop, so the walk needs an end of its own.
pub const MAX_WALKED_ENTRIES: usize = 1_000_000;

/// The folders a scan never enters, besides every folder whose name starts with a dot.
const PRUNED_FOLDERS: [&str; 4] = ["node_modules", "target", "bin", "obj"];

/// Why an entry of a scanned tree could not be read.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Unreadable {
    /// The operating system refused it.
    Io(io::ErrorKind),
    /// A link that is not followed: a link to a folder, or a link with a project file's name.
    Link,
    /// A project file's name on something that is not a regular file: a FIFO, a folder.
    NotRegular,
    /// The walk refused the entry for a reason that is no I/O error: a link loop.
    Walk,
}

/// What a scan found. Every path is relative to the scanned folder.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Scan {
    /// The files to read, sorted by path.
    pub files: Vec<PathBuf>,
    /// Python files that are not read, each with the file that is read in its folder.
    pub passed_over: Vec<(PathBuf, PathBuf)>,
    /// Entries that could not be read, each of which may hide a project file.
    pub unreadable: Vec<(PathBuf, Unreadable)>,
    /// Links to files that have no project file's name. Always 0 when links are followed.
    pub links_skipped: usize,
    /// Folders the scan did not enter because of their name.
    pub folders_pruned: usize,
}

/// Walks `root` for lock and project files, matched by exact name.
///
/// Folders named `node_modules`, `target`, `bin`, or `obj`, and folders whose name starts with
/// a dot, are not entered. Without `follow_links` no link is followed: a link to a folder and
/// a link with a project file's name are unreadable entries, since either can hide a project.
/// With `follow_links` the walk enters linked folders, a link loop or a link with no target is
/// an unreadable entry, and a file link is taken when its target has a name the scan takes
/// for the same kind of file. Each found file is opened once to prove that it can be read.
///
/// Python has one file per folder: `uv.lock`, else `requirements.txt`, else `pyproject.toml`.
///
/// # Errors
/// The refusal line when a walk that follows links yields more than `entry_cap` entries.
pub fn scan(root: &Path, follow_links: bool, entry_cap: usize) -> Result<Scan, String> {
    let mut found = Scan::default();
    let mut candidates: Vec<(PathBuf, FileKind)> = Vec::new();
    let mut walked = 0usize;
    let mut walk = WalkDir::new(root)
        .follow_links(follow_links)
        .sort_by_file_name()
        .into_iter();
    while let Some(step) = walk.next() {
        walked += 1;
        if follow_links && walked > entry_cap {
            return Err(format!(
                "--follow-links walked more than {entry_cap} entries; check a smaller folder, or leave the flag out"
            ));
        }
        let entry = match step {
            Ok(entry) => entry,
            Err(error) => {
                let path = error.path().unwrap_or(root);
                let why = match error.io_error() {
                    Some(io_error) => Unreadable::Io(io_error.kind()),
                    None => Unreadable::Walk,
                };
                found.unreadable.push((relative(root, path), why));
                continue;
            }
        };
        if entry.depth() == 0 {
            continue;
        }
        let name = entry.file_name().to_string_lossy();
        let shown = relative(root, entry.path());
        let unfollowed_link = !follow_links && entry.path_is_symlink();
        let is_folder = if unfollowed_link {
            fs::metadata(entry.path()).is_ok_and(|target| target.is_dir())
        } else {
            entry.file_type().is_dir()
        };
        if is_folder && is_pruned(&name) {
            found.folders_pruned += 1;
            if !unfollowed_link {
                walk.skip_current_dir();
            }
            continue;
        }
        let kind = FileKind::in_scan(&name);
        match (is_folder, unfollowed_link, kind) {
            (true, true, _) => found.unreadable.push((shown, Unreadable::Link)),
            (true, false, Some(_)) => found.unreadable.push((shown, Unreadable::NotRegular)),
            (true, false, None) => {}
            (false, true, Some(_)) => found.unreadable.push((shown, Unreadable::Link)),
            (false, true, None) => found.links_skipped += 1,
            (false, false, None) => {}
            (false, false, Some(kind)) => match readable(&entry, kind, follow_links) {
                Ok(()) => candidates.push((shown, kind)),
                Err(why) => found.unreadable.push((shown, why)),
            },
        }
    }
    choose_python_files(&mut found, candidates);
    found.files.sort();
    found.passed_over.sort();
    found.unreadable.sort_by(|a, b| a.0.cmp(&b.0));
    Ok(found)
}

fn is_pruned(name: &str) -> bool {
    name.starts_with('.') || PRUNED_FOLDERS.contains(&name)
}

fn relative(root: &Path, path: &Path) -> PathBuf {
    match path.strip_prefix(root) {
        Ok(inside) if !inside.as_os_str().is_empty() => inside.to_path_buf(),
        Ok(_) | Err(_) => path.to_path_buf(),
    }
}

/// Whether a found file passes the opening rule and opens for reading.
fn readable(entry: &DirEntry, kind: FileKind, follow_links: bool) -> Result<(), Unreadable> {
    check_open(entry.path(), kind, Reached::Found { follow_links })?;
    File::open(entry.path())
        .map(drop)
        .map_err(|error| Unreadable::Io(error.kind()))
}

/// Moves the candidates into `found`: every file that is not Python, and for each folder its
/// one Python file. The Python files left out are listed as passed over.
fn choose_python_files(found: &mut Scan, candidates: Vec<(PathBuf, FileKind)>) {
    let mut chosen: HashMap<PathBuf, (PathBuf, u8)> = HashMap::new();
    for (path, kind) in &candidates {
        let Some(rank) = python_rank(*kind) else {
            continue;
        };
        let folder = path.parent().map(Path::to_path_buf).unwrap_or_default();
        let best = chosen.entry(folder).or_insert_with(|| (path.clone(), rank));
        if rank < best.1 {
            *best = (path.clone(), rank);
        }
    }
    for (path, kind) in candidates {
        let folder = path.parent().map(Path::to_path_buf).unwrap_or_default();
        match (python_rank(kind), chosen.get(&folder)) {
            (Some(_), Some((read, _))) if *read != path => {
                found.passed_over.push((path, read.clone()));
            }
            (Some(_), Some(_) | None) | (None, _) => found.files.push(path),
        }
    }
}

/// A Python file's place in its folder's order of preference, lowest first. `None` for a file
/// of another ecosystem.
fn python_rank(kind: FileKind) -> Option<u8> {
    match kind {
        FileKind::UvLock => Some(0),
        FileKind::Requirements => Some(1),
        FileKind::Pyproject => Some(2),
        FileKind::CargoLock | FileKind::NpmLock | FileKind::Csproj | FileKind::Props => None,
    }
}

#[cfg(test)]
mod tests;
