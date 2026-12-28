//! .NET: `.csproj` project files and MSBuild `.props` files.

use super::scan::Unreadable;
use super::{
    Ctx, Entries, Entry, FileKind, MAX_FILE_BYTES, Reached, check_open, closed_line, read_bounded,
    shown_path,
};
use crate::ecosystem::Ecosystem;
use crate::package::check_version;
use roxmltree::{Document, Node, ParsingOptions};
use std::collections::HashMap;
use std::fs;
use std::io::ErrorKind;
use std::path::{Component, Path, PathBuf};

/// The most XML nodes one file may hold.
const NODES_LIMIT: u32 = 100_000;
/// The file that holds a project tree's central package versions.
const CENTRAL_VERSIONS_FILE: &str = "Directory.Packages.props";

const PACKAGE_REFERENCE: &str = "PackageReference";
const PACKAGE_VERSION: &str = "PackageVersion";
const GLOBAL_PACKAGE_REFERENCE: &str = "GlobalPackageReference";

/// What a version text asks for.
enum Pin {
    /// One version: a bare `X` (a minimum, which restore resolves to `X` itself) or `[X]`.
    Exact(String),
    /// A range, a floating version, or no version at all.
    Open,
    /// The text holds an MSBuild property, `$(...)`, whose value is not known here.
    Property,
}

fn pin_of(version: Option<&str>) -> Pin {
    let Some(version) = version.map(str::trim) else {
        return Pin::Open;
    };
    if version.contains("$(") {
        return Pin::Property;
    }
    let exact = version
        .strip_prefix('[')
        .and_then(|inside| inside.strip_suffix(']'))
        .map_or(version, str::trim);
    if check_version(exact).is_ok() {
        Pin::Exact(exact.to_owned())
    } else {
        Pin::Open
    }
}

/// Parses `text` as XML. A document type declaration is refused, no external entity is ever
/// fetched, and the document may hold at most [`NODES_LIMIT`] nodes.
fn parse<'input>(text: &'input str, ctx: &Ctx<'_>) -> Result<Document<'input>, String> {
    let options = ParsingOptions {
        allow_dtd: false,
        nodes_limit: NODES_LIMIT,
        ..ParsingOptions::default()
    };
    Document::parse_with_options(text, options)
        .map_err(|error| ctx.parse_refusal(Some(error.pos().row as usize), &error.to_string()))
}

/// The elements named `name`, whatever their namespace: a project file's `xmlns` is optional.
fn elements<'a, 'input>(
    document: &'a Document<'input>,
    name: &'static str,
) -> impl Iterator<Item = Node<'a, 'input>> {
    document
        .descendants()
        .filter(move |node| node.is_element() && node.tag_name().name() == name)
}

/// An item's own version: `VersionOverride`, else the `Version` attribute, else a `<Version>`
/// child element.
fn own_version<'a>(item: Node<'a, '_>) -> Option<&'a str> {
    item.attribute("VersionOverride")
        .or_else(|| item.attribute("Version"))
        .or_else(|| {
            item.children()
                .find(|child| child.is_element() && child.tag_name().name() == "Version")
                .and_then(|child| child.text())
        })
}

/// Adds the items named `element` to `entries`. An item with no `Include` (an `Update` item
/// changes metadata only) is skipped. A version holding an MSBuild property is not checked.
/// `central` gives the version of an item that has none of its own.
fn collect(
    entries: &mut Entries,
    document: &Document<'_>,
    element: &'static str,
    central: Option<&HashMap<String, String>>,
    ctx: &Ctx<'_>,
) -> Result<(), String> {
    for item in elements(document, element) {
        let Some(name) = item.attribute("Include") else {
            entries.skipped += 1;
            continue;
        };
        let version = own_version(item).or_else(|| {
            central
                .and_then(|versions| versions.get(&name.to_ascii_lowercase()))
                .map(String::as_str)
        });
        let taken = match pin_of(version) {
            Pin::Property => {
                entries.not_checked += 1;
                Ok(())
            }
            Pin::Exact(version) => entries.take(Ecosystem::Nuget, name, Some(&version)),
            Pin::Open => entries.take(Ecosystem::Nuget, name, None),
        };
        taken.map_err(|reason| {
            let entry = Entry::Named {
                index: entries.packages.len() + entries.skipped + entries.not_checked + 1,
                text: name,
            };
            ctx.entry_refusal(&entry, &reason)
        })?;
    }
    Ok(())
}

/// Reads an MSBuild `.props` file: its `PackageReference`, `PackageVersion`, and
/// `GlobalPackageReference` items.
///
/// # Errors
/// The refusal line: the file is not XML that may be read, or an item's name breaks the
/// package rules.
pub(crate) fn read_props(text: &str, ctx: &Ctx<'_>) -> Result<Entries, String> {
    let document = parse(text, ctx)?;
    let mut entries = Entries::default();
    for element in [PACKAGE_REFERENCE, PACKAGE_VERSION, GLOBAL_PACKAGE_REFERENCE] {
        collect(&mut entries, &document, element, None, ctx)?;
    }
    Ok(entries)
}

/// Reads the `.csproj` at `path`: every `PackageReference` with `Include`. A reference with no
/// version of its own takes the `PackageVersion` of the same name from the nearest
/// `Directory.Packages.props` up the folder tree, the one file MSBuild evaluates for the
/// project. Returns the entries and, when that file was used, its path as shown, relative to
/// the project's folder.
///
/// # Errors
/// The refusal line: the file is not XML that may be read, an item's name breaks the package
/// rules, or the central versions file may not be opened under `how` or cannot be read.
pub(crate) fn read_csproj(
    path: &Path,
    text: &str,
    ctx: &Ctx<'_>,
    how: Reached,
) -> Result<(Entries, Option<String>), String> {
    let document = parse(text, ctx)?;
    let needs_central = elements(&document, PACKAGE_REFERENCE)
        .any(|item| item.attribute("Include").is_some() && own_version(item).is_none());
    let central = if needs_central {
        read_central_versions(path, ctx, how)?
    } else {
        None
    };
    let mut entries = Entries::default();
    let versions = central.as_ref().map(|central| &central.versions);
    collect(&mut entries, &document, PACKAGE_REFERENCE, versions, ctx)?;
    Ok((entries, central.map(|central| central.shown)))
}

/// A project tree's central package versions.
struct CentralVersions {
    /// Each `PackageVersion`'s version text, by lowercased package name.
    versions: HashMap<String, String>,
    /// The file's path as shown, relative to the project's folder.
    shown: String,
}

/// The central versions for the project at `project`. `None` when no folder up the tree holds
/// the file.
fn read_central_versions(
    project: &Path,
    ctx: &Ctx<'_>,
    how: Reached,
) -> Result<Option<CentralVersions>, String> {
    let folder =
        project_folder(project).map_err(|kind| closed_line(ctx.shown, &Unreadable::Io(kind)))?;
    let Some((file, relative)) = nearest_central_file(&folder) else {
        return Ok(None);
    };
    let shown = shown_path(&relative);
    let label = format!("{}: {shown}", ctx.shown);
    let found = match how {
        Reached::Named => Reached::Found {
            follow_links: false,
        },
        Reached::Found { follow_links } => Reached::Found { follow_links },
    };
    check_open(&file, FileKind::Props, found).map_err(|closed| closed_line(&label, &closed))?;
    let text =
        read_bounded(&file, MAX_FILE_BYTES).map_err(|reason| format!("{label}: {reason}"))?;
    let props = Ctx {
        shown: &label,
        kind: FileKind::Props,
        quote: ctx.quote,
    };
    let document = parse(&text, &props)?;
    let mut versions = HashMap::new();
    for item in elements(&document, PACKAGE_VERSION) {
        if let (Some(name), Some(version)) = (item.attribute("Include"), own_version(item)) {
            versions
                .entry(name.to_ascii_lowercase())
                .or_insert_with(|| version.to_owned());
        }
    }
    Ok(Some(CentralVersions { versions, shown }))
}

/// The folder that holds `project`, as an absolute path with its `.` and `..` parts removed
/// by name, so the folders above it are the project's real ancestors.
fn project_folder(project: &Path) -> Result<PathBuf, ErrorKind> {
    let absolute = std::path::absolute(project).map_err(|error| error.kind())?;
    let mut folder = PathBuf::new();
    for part in absolute.components() {
        match part {
            Component::ParentDir => {
                folder.pop();
            }
            Component::CurDir => {}
            Component::Prefix(_) | Component::RootDir | Component::Normal(_) => {
                folder.push(part.as_os_str());
            }
        }
    }
    folder.pop();
    Ok(folder)
}

/// The nearest central versions file at or above `folder`: its path, and the same path
/// relative to `folder`. A path that exists but cannot be inspected counts as found, so the
/// read that follows reports why.
fn nearest_central_file(folder: &Path) -> Option<(PathBuf, PathBuf)> {
    let mut relative = PathBuf::new();
    for ancestor in folder.ancestors() {
        let candidate = ancestor.join(CENTRAL_VERSIONS_FILE);
        let missing = fs::symlink_metadata(&candidate)
            .is_err_and(|error| error.kind() == ErrorKind::NotFound);
        if !missing {
            return Some((candidate, relative.join(CENTRAL_VERSIONS_FILE)));
        }
        relative.push("..");
    }
    None
}

#[cfg(test)]
mod tests;
