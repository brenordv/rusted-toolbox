//! What the sources on this machine hold.

use crate::destination::{own_name, place_in};
use crate::models::{LocalFile, LocalFolder, shown_path};
use anyhow::{Context, Error, Result, anyhow, bail};
use common_file_utils::file_system::brief_walkdir_error;
use common_utils::string_utils::escape_for_terminal_display;
use std::collections::hash_map::Entry;
use std::collections::{BTreeSet, HashMap};
use std::ffi::OsStr;
use std::fs::Metadata;
use std::path::{Path, PathBuf};
use std::time::UNIX_EPOCH;
use tracing::warn;
use walkdir::WalkDir;

/// Everything that the sources hold. No two entries have the same place.
#[derive(Debug, Default)]
pub struct LocalTree {
    pub files: Vec<LocalFile>,
    /// The folders that the files need, and the empty ones. The first is the destination folder. Each
    /// of the others comes after the folder that it is in.
    pub folders: Vec<LocalFolder>,
    /// The places of the sources that keep their name.
    pub named_sources: BTreeSet<String>,
    /// Whether the content of a source goes directly to the destination folder.
    pub fills_destination: bool,
    /// Whether the only source is a file.
    pub is_one_file: bool,
    /// Why an entry of a folder cannot be copied, one error for each. Safe to print.
    pub failures: Vec<Error>,
    /// How many sockets, pipes, and devices the folders have.
    pub skipped: u64,
}

impl LocalTree {
    /// The size of all files together.
    pub fn bytes(&self) -> u64 {
        self.files.iter().map(|file| file.size).sum()
    }
}

/// Looks at the `sources` and walks through their folders. A link counts as what it points to. An
/// entry of a folder that cannot be read is in [`LocalTree::failures`].
///
/// # Errors
/// When a source does not exist, is a folder and `recursive` is not set, is neither a file nor a
/// folder, or has a name that is not valid UTF-8. Also when two entries would get the same place. Two
/// folders can have the same place: they become one.
pub fn scan(sources: &[PathBuf], recursive: bool) -> Result<LocalTree> {
    let mut scan = Scan::default();
    let only_source = match sources {
        [only] => Some(only.clone()),
        _ => None,
    };
    scan.tree.folders.push(LocalFolder {
        path: only_source,
        place: String::new(),
    });
    for source in sources {
        scan.add_source(source, recursive)?;
    }
    scan.tree.is_one_file &= sources.len() == 1;
    Ok(scan.tree)
}

#[derive(Default)]
struct Scan {
    tree: LocalTree,
    /// What has each place: its local path, and whether it is a folder.
    taken: HashMap<String, (PathBuf, bool)>,
}

impl Scan {
    fn add_source(&mut self, source: &Path, recursive: bool) -> Result<()> {
        let shown = shown_path(source);
        let metadata =
            std::fs::metadata(source).with_context(|| format!("cannot read the source {shown}"))?;
        let in_utf8 = |name: &OsStr| {
            name.to_str()
                .map(str::to_owned)
                .with_context(|| format!("the name of the source {shown} is not valid UTF-8"))
        };

        if metadata.is_dir() {
            if !recursive {
                bail!("the source {shown} is a folder. Use --recursive to copy it");
            }
            let Some(name) = own_name(source) else {
                self.tree.fills_destination = true;
                return self.walk(source, "");
            };
            let place = in_utf8(name)?;
            self.tree.named_sources.insert(place.clone());
            return self.walk(source, &place);
        }
        if !metadata.is_file() {
            bail!("the source {shown} is not a regular file");
        }
        let place = in_utf8(source.file_name().unwrap_or_default())?;
        self.tree.named_sources.insert(place.clone());
        self.tree.is_one_file = true;
        self.add_file(source, place, &metadata)
    }

    /// Adds the folder `source`, which gets `place`, and everything in it.
    fn walk(&mut self, source: &Path, place: &str) -> Result<()> {
        let mut walk = WalkDir::new(source).follow_links(true).into_iter();
        while let Some(step) = walk.next() {
            let entry = match step {
                Ok(entry) => entry,
                Err(error) => {
                    let path = error.path().unwrap_or(source);
                    self.failed_to_read(path, &brief_walkdir_error(&error));
                    continue;
                }
            };
            let kind = entry.file_type();
            let Some(place) = place_below(place, entry.relative_path()) else {
                self.tree.failures.push(anyhow!(
                    "cannot copy {}: the name is not valid UTF-8",
                    shown_path(entry.path())
                ));
                if kind.is_dir() {
                    walk.skip_current_dir();
                }
                continue;
            };
            if kind.is_dir() {
                self.add_folder(entry.path(), place)?;
            } else if kind.is_file() {
                match std::fs::metadata(entry.path()) {
                    Ok(metadata) => self.add_file(entry.path(), place, &metadata)?,
                    Err(error) => self.failed_to_read(entry.path(), &error.to_string()),
                }
            } else {
                warn!(
                    "skipped {}: it is a socket, a pipe, or a device",
                    shown_path(entry.path())
                );
                self.tree.skipped += 1;
            }
        }
        Ok(())
    }

    fn add_file(&mut self, path: &Path, place: String, metadata: &Metadata) -> Result<()> {
        self.take_place(&place, path, false)?;
        self.tree.files.push(LocalFile {
            path: path.to_owned(),
            place,
            size: metadata.len(),
            modified: seconds_since_1970(metadata),
            mode: permission_bits(metadata),
        });
        Ok(())
    }

    fn add_folder(&mut self, path: &Path, place: String) -> Result<()> {
        // The destination folder is in the tree already.
        if !place.is_empty() && self.take_place(&place, path, true)? {
            self.tree.folders.push(LocalFolder {
                path: Some(path.to_owned()),
                place,
            });
        }
        Ok(())
    }

    /// Reserves `place` for `path`, and returns whether it was free. A second folder shares the place
    /// of the first one.
    fn take_place(&mut self, place: &str, path: &Path, is_folder: bool) -> Result<bool> {
        match self.taken.entry(place.to_owned()) {
            Entry::Vacant(free) => {
                free.insert((path.to_owned(), is_folder));
                Ok(true)
            }
            Entry::Occupied(taken) => match taken.get() {
                (_, true) if is_folder => Ok(false),
                (other, _) => bail!(
                    "{} and {} have the same path in the destination: {}",
                    shown_path(other),
                    shown_path(path),
                    escape_for_terminal_display(place)
                ),
            },
        }
    }

    fn failed_to_read(&mut self, path: &Path, reason: &str) {
        self.tree.failures.push(anyhow!(
            "cannot copy {}: failed to read it: {}",
            shown_path(path),
            escape_for_terminal_display(reason)
        ));
    }
}

/// The place of `relative`, a path below the folder with the place `folder`. `None` when a name in it
/// is not valid UTF-8.
fn place_below(folder: &str, relative: &Path) -> Option<String> {
    relative.iter().try_fold(folder.to_owned(), |place, name| {
        Some(place_in(&place, name.to_str()?))
    })
}

/// The modification time in whole seconds, rounded down, so a time before 1970 is negative.
fn seconds_since_1970(metadata: &Metadata) -> Option<i64> {
    let modified = metadata.modified().ok()?;
    match modified.duration_since(UNIX_EPOCH) {
        Ok(after) => i64::try_from(after.as_secs()).ok(),
        Err(before) => {
            let before = before.duration();
            let part_of_a_second = i64::from(before.subsec_nanos() > 0);
            Some(-i64::try_from(before.as_secs()).ok()? - part_of_a_second)
        }
    }
}

#[cfg(unix)]
fn permission_bits(metadata: &Metadata) -> Option<u32> {
    use std::os::unix::fs::MetadataExt;
    Some(metadata.mode() & 0o777)
}

#[cfg(not(unix))]
fn permission_bits(_metadata: &Metadata) -> Option<u32> {
    None
}

#[cfg(test)]
mod tests;
