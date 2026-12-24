//! Lock and project files as package lists: one reader per file kind, the rule for which
//! paths are opened, the scan of a folder, and the grouping of what was read by ecosystem.
//!
//! Every entry of a file ends in one of four places. It is taken (it becomes a package),
//! skipped (the project's own code), not checked (third-party code no service can be asked
//! about), or it refuses the whole file. Nothing here writes a log line.

pub mod cargo;
pub mod dotnet;
pub mod group;
pub mod npm;
pub mod python;
pub mod scan;

use crate::ecosystem::Ecosystem;
use crate::package::{PackageSpec, quote_input, spec_from_parts};
use common_utils::string_utils::{display_line, error_preview};
use scan::Unreadable;
use serde::de::DeserializeOwned;
use std::collections::HashSet;
use std::fs::{self, File};
use std::io::Read;
use std::path::Path;

pub use group::{MAX_PROJECT_PACKAGES, group};
pub use scan::{MAX_WALKED_ENTRIES, Scan, scan};

/// The most bytes of one file that are read.
pub const MAX_FILE_BYTES: u64 = 64 * 1024 * 1024;

/// The file names a path can have to be read, as a refusal lists them.
pub const READ_NAMES: &str = "Cargo.lock, package-lock.json, uv.lock, pyproject.toml, *.txt (pip requirements), *.csproj, *.props";

const BYTES_PER_MIB: u64 = 1024 * 1024;

/// A kind of lock or project file.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum FileKind {
    CargoLock,
    NpmLock,
    UvLock,
    Requirements,
    Pyproject,
    Csproj,
    Props,
}

impl FileKind {
    /// The kind a path's file name gives it when the path is named outright: the exact names
    /// `Cargo.lock`, `package-lock.json`, `uv.lock`, and `pyproject.toml`, and any `*.txt`,
    /// `*.csproj`, or `*.props`. `None` for every other name.
    pub fn of(path: &Path) -> Option<FileKind> {
        let name = path.file_name()?.to_str()?;
        match name {
            "Cargo.lock" => Some(FileKind::CargoLock),
            "package-lock.json" => Some(FileKind::NpmLock),
            "uv.lock" => Some(FileKind::UvLock),
            "pyproject.toml" => Some(FileKind::Pyproject),
            _ if name.ends_with(".txt") => Some(FileKind::Requirements),
            _ if name.ends_with(".csproj") => Some(FileKind::Csproj),
            _ if name.ends_with(".props") => Some(FileKind::Props),
            _ => None,
        }
    }

    /// The kind a file name has in a folder scan, which takes fewer names than [`FileKind::of`]:
    /// of the `*.txt` files only `requirements.txt`, and of the `*.props` files only
    /// `Directory.Packages.props` and `Directory.Build.props`.
    pub fn in_scan(name: &str) -> Option<FileKind> {
        match name {
            "Cargo.lock" => Some(FileKind::CargoLock),
            "package-lock.json" => Some(FileKind::NpmLock),
            "uv.lock" => Some(FileKind::UvLock),
            "requirements.txt" => Some(FileKind::Requirements),
            "pyproject.toml" => Some(FileKind::Pyproject),
            "Directory.Packages.props" | "Directory.Build.props" => Some(FileKind::Props),
            _ if name.ends_with(".csproj") => Some(FileKind::Csproj),
            _ => None,
        }
    }

    /// The ecosystem the file's packages belong to.
    pub fn ecosystem(self) -> Ecosystem {
        match self {
            FileKind::CargoLock => Ecosystem::Cargo,
            FileKind::NpmLock => Ecosystem::Npm,
            FileKind::UvLock | FileKind::Requirements | FileKind::Pyproject => Ecosystem::Pypi,
            FileKind::Csproj | FileKind::Props => Ecosystem::Nuget,
        }
    }

    /// The kind as a sentence names it: "Cargo.lock", "pip requirements", ".csproj".
    pub fn name(self) -> &'static str {
        match self {
            FileKind::CargoLock => "Cargo.lock",
            FileKind::NpmLock => "package-lock.json",
            FileKind::UvLock => "uv.lock",
            FileKind::Requirements => "pip requirements",
            FileKind::Pyproject => "pyproject.toml",
            FileKind::Csproj => ".csproj",
            FileKind::Props => ".props",
        }
    }
}

/// How a file came to be read, which sets the rule for opening it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Reached {
    /// A folder scan found it, or a project file in the scan pointed at it. It must be a
    /// regular file. Without `follow_links` it must not be a link. With `follow_links` a link
    /// is taken when its target has a name the scan takes for the same kind, and a refusal
    /// quotes nothing from the file.
    Found { follow_links: bool },
    /// The user named it. A link is followed; the target must be a regular file.
    Named,
}

/// What one file gave.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FileRead {
    /// The file's path as every output shows it.
    pub shown: String,
    pub kind: FileKind,
    /// The taken entries, each package once.
    pub packages: Vec<PackageSpec>,
    /// How many of `packages` have no pinned version.
    pub unpinned: usize,
    /// Entries that are the project's own code.
    pub skipped: usize,
    /// Third-party entries no service can be asked about.
    pub not_checked: usize,
    /// For a `.csproj`, the central versions file its versions came from, as shown.
    pub versions_from: Option<String>,
}

/// `path` as every output shows it: its lossy text on one line, with control and
/// bidirectional characters as spaces.
pub fn shown_path(path: &Path) -> String {
    display_line(path.to_string_lossy().chars())
}

/// Reads the lock or project file at `path`, which outputs show as `shown`.
///
/// # Errors
/// The refusal line, safe to show as it is: the name is not one that is read, the path may
/// not be opened under `how`, the file is too large or not UTF-8, it does not parse, or an
/// entry breaks a rule.
pub fn read_file(path: &Path, shown: &str, how: Reached) -> Result<FileRead, String> {
    let Some(kind) = FileKind::of(path) else {
        return Err(format!(
            "{shown}: not a lock or project file dep-check reads; it reads {READ_NAMES}"
        ));
    };
    check_open(path, kind, how).map_err(|closed| closed_line(shown, &closed))?;
    let text = read_bounded(path, MAX_FILE_BYTES).map_err(|reason| format!("{shown}: {reason}"))?;
    let ctx = Ctx {
        shown,
        kind,
        quote: quotes(how),
    };
    let (entries, versions_from) = match kind {
        FileKind::CargoLock => (cargo::read(&text, &ctx)?, None),
        FileKind::NpmLock => (npm::read(&text, &ctx)?, None),
        FileKind::UvLock => (python::read_uv_lock(&text, &ctx)?, None),
        FileKind::Requirements => (python::read_requirements(&text, &ctx)?, None),
        FileKind::Pyproject => (python::read_pyproject(&text, &ctx)?, None),
        FileKind::Csproj => dotnet::read_csproj(path, &text, &ctx, how)?,
        FileKind::Props => (dotnet::read_props(&text, &ctx)?, None),
    };
    let unpinned = entries
        .packages
        .iter()
        .filter(|package| package.version.is_none())
        .count();
    Ok(FileRead {
        shown: shown.to_owned(),
        kind,
        packages: entries.packages,
        unpinned,
        skipped: entries.skipped,
        not_checked: entries.not_checked,
        versions_from,
    })
}

/// Whether a refusal of a file reached this way may quote the file.
fn quotes(how: Reached) -> bool {
    match how {
        Reached::Found { follow_links } => !follow_links,
        Reached::Named => true,
    }
}

/// Checks `path` against the opening rule of `how` without opening it, so a FIFO is never
/// waited on.
///
/// # Errors
/// Why the path is not opened.
pub(crate) fn check_open(path: &Path, kind: FileKind, how: Reached) -> Result<(), Unreadable> {
    let follows = match how {
        Reached::Named => true,
        Reached::Found { follow_links } => {
            let own = fs::symlink_metadata(path).map_err(|error| Unreadable::Io(error.kind()))?;
            if own.file_type().is_symlink() {
                if !follow_links {
                    return Err(Unreadable::Link);
                }
                let target =
                    fs::canonicalize(path).map_err(|error| Unreadable::Io(error.kind()))?;
                let target_kind = target
                    .file_name()
                    .and_then(|name| name.to_str())
                    .and_then(FileKind::in_scan);
                if target_kind != Some(kind) {
                    return Err(Unreadable::Link);
                }
            }
            follow_links
        }
    };
    let metadata = if follows {
        fs::metadata(path)
    } else {
        fs::symlink_metadata(path)
    }
    .map_err(|error| Unreadable::Io(error.kind()))?;
    if metadata.is_file() {
        Ok(())
    } else {
        Err(Unreadable::NotRegular)
    }
}

/// The refusal line for a named path that may not be opened.
pub(crate) fn closed_line(shown: &str, closed: &Unreadable) -> String {
    let why = match closed {
        Unreadable::Io(kind) => kind.to_string(),
        Unreadable::Link => "a link".to_owned(),
        Unreadable::NotRegular => "not a regular file".to_owned(),
        Unreadable::Walk => "a link loop".to_owned(),
    };
    format!("{shown}: could not be read ({why})")
}

/// The text of the file at `path`, without a leading byte order mark.
///
/// # Errors
/// What to say after the file's name: it could not be read, it holds more than `limit` bytes,
/// or it is not UTF-8.
pub(crate) fn read_bounded(path: &Path, limit: u64) -> Result<String, String> {
    let mut bytes = Vec::new();
    File::open(path)
        .and_then(|file| file.take(limit.saturating_add(1)).read_to_end(&mut bytes))
        .map_err(|error| format!("could not be read ({})", error.kind()))?;
    if bytes.len() as u64 > limit {
        return Err(format!("holds more than {}", size_phrase(limit)));
    }
    let Ok(text) = String::from_utf8(bytes) else {
        return Err("is not UTF-8 text".to_owned());
    };
    Ok(match text.strip_prefix('\u{feff}') {
        Some(without_mark) => without_mark.to_owned(),
        None => text,
    })
}

fn size_phrase(bytes: u64) -> String {
    if bytes >= BYTES_PER_MIB && bytes.is_multiple_of(BYTES_PER_MIB) {
        format!("{} MiB", bytes / BYTES_PER_MIB)
    } else {
        format!("{bytes} bytes")
    }
}

/// What an entry refusal says when the file may not be quoted.
pub(crate) const ENTRY_NOT_VALID: &str = "the entry is not valid";

/// What a reader knows about the file it reads when it words a refusal.
pub(crate) struct Ctx<'a> {
    pub shown: &'a str,
    pub kind: FileKind,
    /// Whether a refusal may quote the file.
    pub quote: bool,
}

/// The entry of a file a refusal points at.
pub(crate) enum Entry<'a> {
    /// A 1-based line of a text format.
    Line(usize),
    /// The `index`th entry (from 1) of a structured format, and the text that names it.
    Named { index: usize, text: &'a str },
}

impl Ctx<'_> {
    /// The refusal for a rule the whole file breaks: "Cargo.lock: reason".
    pub fn refusal(&self, reason: &str) -> String {
        format!("{}: {reason}", self.shown)
    }

    /// The refusal for a file its parser gave up on. `message` is the parser's own text,
    /// which can quote the file: it is shown on one line, cut at 140 characters, and left out
    /// when the file may not be quoted.
    pub fn parse_refusal(&self, line: Option<usize>, message: &str) -> String {
        match (self.quote, line) {
            (true, Some(line)) => format!(
                "{}: line {line}: {}",
                self.shown,
                error_preview(message).shown
            ),
            (true, None) => format!("{}: {}", self.shown, error_preview(message).shown),
            (false, Some(line)) => format!(
                "{}: not a valid {} file (line {line})",
                self.shown,
                self.kind.name()
            ),
            (false, None) => format!("{}: not a valid {} file", self.shown, self.kind.name()),
        }
    }

    /// The refusal for one entry: "Cargo.lock: \"bad name\": reason". The entry is named by
    /// its line or by its own text in quotes. When the file may not be quoted, the entry is
    /// named by its line or its position, and `reason`, which can hold a character of the
    /// file, gives way to [`ENTRY_NOT_VALID`].
    pub fn entry_refusal(&self, entry: &Entry<'_>, reason: &str) -> String {
        let (label, reason) = match entry {
            Entry::Line(line) if self.quote => (format!("line {line}"), reason),
            Entry::Line(line) => (format!("line {line}"), ENTRY_NOT_VALID),
            Entry::Named { text, .. } if self.quote => (quote_input(text), reason),
            Entry::Named { index, .. } => (format!("entry {index}"), ENTRY_NOT_VALID),
        };
        format!("{}: {label}: {reason}", self.shown)
    }

    /// The refusal for a format version the reader does not know: "uv.lock: uv.lock version 2
    /// is not known". The number comes from the file, so it is left out when the file may not
    /// be quoted.
    pub fn unknown_version_refusal(&self, field: &str, version: impl std::fmt::Display) -> String {
        if self.quote {
            self.refusal(&format!("{field} {version} is not known"))
        } else {
            self.refusal(&format!("{field} is not known"))
        }
    }
}

/// Whether `address` is an `http://` or `https://` URL.
pub(crate) fn is_http(address: &str) -> bool {
    address.starts_with("https://") || address.starts_with("http://")
}

/// Parses `text` as TOML into `T`.
///
/// # Errors
/// The refusal line, with the line the parser stopped at when it names one.
pub(crate) fn parse_toml<T: DeserializeOwned>(text: &str, ctx: &Ctx<'_>) -> Result<T, String> {
    toml::from_str(text).map_err(|error| {
        let line = error.span().map(|span| line_of(text, span.start));
        ctx.parse_refusal(line, error.message())
    })
}

/// The 1-based line that byte `offset` of `text` is on.
fn line_of(text: &str, offset: usize) -> usize {
    let before = &text.as_bytes()[..offset.min(text.len())];
    before.iter().filter(|byte| **byte == b'\n').count() + 1
}

/// What a reader collects from one file.
#[derive(Debug, Default)]
pub(crate) struct Entries {
    pub packages: Vec<PackageSpec>,
    seen: HashSet<(String, Option<String>)>,
    pub skipped: usize,
    pub not_checked: usize,
}

impl Entries {
    /// Takes an entry as a package. A package the file already gave, by the ecosystem's name
    /// rule and its version, is kept once.
    ///
    /// # Errors
    /// What is wrong with the name or the version.
    pub fn take(
        &mut self,
        ecosystem: Ecosystem,
        name: &str,
        version: Option<&str>,
    ) -> Result<(), String> {
        let spec = spec_from_parts(ecosystem, name, version)?;
        let key = (ecosystem.normalize_name(&spec.name), spec.version.clone());
        if self.seen.insert(key) {
            self.packages.push(spec);
        }
        Ok(())
    }
}

#[cfg(test)]
pub(crate) mod testing;
#[cfg(test)]
mod tests;
