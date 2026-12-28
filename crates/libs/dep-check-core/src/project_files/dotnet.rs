//! .NET: `.csproj` project files and MSBuild `.props` files.

use super::scan::Unreadable;
use super::{
    Ctx, Entries, Entry, FileKind, MAX_FILE_BYTES, Reached, check_open, closed_line, read_bounded,
    shown_path,
};
use crate::ecosystem::Ecosystem;
use crate::package::{check_version, spec_from_parts};
use roxmltree::{Document, Node, ParsingOptions};
use std::collections::{HashMap, HashSet};
use std::fs;
use std::io::ErrorKind;
use std::mem;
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

/// The elements named `name` in any case, as MSBuild reads item names, whatever their
/// namespace: a project file's `xmlns` is optional.
fn elements<'a, 'input>(
    document: &'a Document<'input>,
    name: &'static str,
) -> impl Iterator<Item = Node<'a, 'input>> {
    document
        .descendants()
        .filter(move |node| is_named(node, name))
}

fn is_named(node: &Node<'_, '_>, name: &str) -> bool {
    node.is_element() && node.tag_name().name().eq_ignore_ascii_case(name)
}

/// The name an item gives: its `Include`, else its `Update`.
fn item_name<'a>(item: &Node<'a, '_>) -> Option<&'a str> {
    item.attribute("Include")
        .or_else(|| item.attribute("Update"))
}

/// The versions an item gives itself.
#[derive(Default)]
struct OwnVersions<'a> {
    /// Every version text the item can have.
    texts: Vec<&'a str>,
    /// Whether the item has one of them whatever its conditions give. When it is not set, a
    /// version from elsewhere can apply too.
    certain: bool,
}

/// An item's own versions: each `VersionOverride`, as an attribute or a child element, else
/// each `Version`. Conditions are not evaluated, so a `VersionOverride` child element with a
/// `Condition` leaves the `Version` texts in force. A blank text sets no version.
fn own_versions<'a>(item: Node<'a, '_>) -> OwnVersions<'a> {
    let mut own = OwnVersions::default();
    for name in ["VersionOverride", "Version"] {
        let attributes = item
            .attributes()
            .filter(|attribute| attribute.name().eq_ignore_ascii_case(name))
            .filter(|attribute| !attribute.value().trim().is_empty())
            .map(|attribute| (attribute.value(), true));
        let children = item
            .children()
            .filter(|child| is_named(child, name))
            .filter_map(|child| {
                // A comment splits the element's text into several nodes.
                let mut texts = child
                    .children()
                    .filter(Node::is_text)
                    .filter_map(|node| node.text());
                let text = texts.find(|text| !text.trim().is_empty())?;
                Some((text, child.attribute("Condition").is_none()))
            });
        for (text, certain) in attributes.chain(children) {
            own.texts.push(text);
            own.certain |= certain;
        }
        if own.certain {
            break;
        }
    }
    own
}

/// Whether an item's name is one package name. An MSBuild wildcard, a `;` list, and an item or
/// property reference are not: which packages they reach is not known here.
fn names_one_package(name: &str) -> bool {
    spec_from_parts(Ecosystem::Nuget, name, None).is_ok()
}

/// The entries of `items`, in their order: each item with `Include`, and each `Update` item
/// that sets a version. An item with neither is skipped. Every version an item can have is
/// taken. A version holding an MSBuild property is not checked, and neither is an `Update` that
/// does not name one package.
///
/// `central` gives versions, by lowercased name, to an `Include` that can go without its own.
/// The first such item of a name takes them out of the map, so a name repeated through both
/// files costs each version once.
fn collect<'a, 'input: 'a>(
    items: impl Iterator<Item = Node<'a, 'input>>,
    mut central: HashMap<String, Vec<String>>,
    ctx: &Ctx<'_>,
) -> Result<Entries, String> {
    let mut entries = Entries::default();
    for (position, item) in items.enumerate() {
        let own = own_versions(item);
        let (name, shared) = match (item.attribute("Include"), item.attribute("Update")) {
            (Some(name), _) if own.certain => (name, None),
            (Some(name), _) => {
                let shared = central.get_mut(&name.to_ascii_lowercase());
                (name, shared.map(mem::take))
            }
            (None, Some(name)) if !own.texts.is_empty() => {
                if !names_one_package(name) {
                    entries.not_checked += 1;
                    continue;
                }
                (name, None)
            }
            (None, _) => {
                entries.skipped += 1;
                continue;
            }
        };
        let mut versions: Vec<Option<&str>> = own.texts.into_iter().map(Some).collect();
        match &shared {
            Some(shared) => versions.extend(shared.iter().map(|version| Some(version.as_str()))),
            None if versions.is_empty() => versions.push(None),
            None => {}
        }
        for version in versions {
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
                    index: position + 1,
                    text: name,
                };
                ctx.entry_refusal(&entry, &reason)
            })?;
        }
    }
    Ok(entries)
}

/// Reads an MSBuild `.props` file: its `PackageReference`, `PackageVersion`, and
/// `GlobalPackageReference` items.
///
/// # Errors
/// The refusal line: the file is not XML that may be read, or an item's name breaks the
/// package rules.
pub(crate) fn read_props(text: &str, ctx: &Ctx<'_>) -> Result<Entries, String> {
    let document = parse(text, ctx)?;
    let items = [PACKAGE_REFERENCE, PACKAGE_VERSION, GLOBAL_PACKAGE_REFERENCE]
        .into_iter()
        .flat_map(|kind| elements(&document, kind));
    collect(items, HashMap::new(), ctx)
}

/// Reads the `.csproj` at `path`: its `PackageReference` and `PackageVersion` items. A
/// reference that can go without a version of its own takes every `PackageVersion` of the same
/// name, from the project file and from the nearest `Directory.Packages.props` up the folder
/// tree, the one file MSBuild evaluates for the project. A `PackageVersion` in either file that
/// does not name one package adds an entry that is not checked. Returns the entries and, when
/// the central versions file was used, its path as shown, relative to the project's folder.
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
    let mut central = CentralVersions::default();
    let needs_central_file = elements(&document, PACKAGE_REFERENCE)
        .any(|item| item.attribute("Include").is_some() && !own_versions(item).certain);
    let shown = if needs_central_file {
        read_central_file(path, ctx, how, &mut central)?
    } else {
        None
    };

    // A `PackageVersion` whose package the file does not reference can still apply: to a
    // reference in an imported file, or to a package that another package brings in.
    let referenced: HashSet<String> = elements(&document, PACKAGE_REFERENCE)
        .filter_map(|item| item.attribute("Include"))
        .map(str::to_ascii_lowercase)
        .collect();
    let (unreferenced, shared): (Vec<_>, Vec<_>) =
        elements(&document, PACKAGE_VERSION).partition(|item| {
            item_name(item).is_some_and(|name| {
                names_one_package(name) && !referenced.contains(&name.to_ascii_lowercase())
            })
        });
    central.add(shared);
    for item in &unreferenced {
        // The item gives its versions to `collect` itself. The name alone, with no versions,
        // tells `collect` that an item of that name without a version is not an open one.
        if let Some(name) = item_name(item).filter(|_| !own_versions(*item).texts.is_empty()) {
            central
                .versions
                .entry(name.to_ascii_lowercase())
                .or_default();
        }
    }
    let items = elements(&document, PACKAGE_REFERENCE).chain(unreferenced);
    let mut entries = collect(items, central.versions, ctx)?;
    entries.not_checked += central.not_checked;
    Ok((entries, shown))
}

/// The package versions that `PackageVersion` items give a project's references.
#[derive(Default)]
struct CentralVersions {
    /// Every version text that an item gives, by lowercased package name. An empty list marks a
    /// name whose versions come from elsewhere.
    versions: HashMap<String, Vec<String>>,
    /// The items that set a version and do not name one package.
    not_checked: usize,
}

impl CentralVersions {
    /// Adds `items`, each a `PackageVersion`. An item that sets no version adds nothing.
    fn add<'a, 'input: 'a>(&mut self, items: impl IntoIterator<Item = Node<'a, 'input>>) {
        for item in items {
            let texts = own_versions(item).texts;
            let Some(name) = item_name(&item).filter(|_| !texts.is_empty()) else {
                continue;
            };
            if names_one_package(name) {
                self.versions
                    .entry(name.to_ascii_lowercase())
                    .or_default()
                    .extend(texts.into_iter().map(str::to_owned));
            } else {
                self.not_checked += 1;
            }
        }
    }
}

/// Adds the versions of the central versions file for the project at `project` to `central`.
/// Returns the file's path as shown, relative to the project's folder, or `None` when no folder
/// up the tree holds the file.
fn read_central_file(
    project: &Path,
    ctx: &Ctx<'_>,
    how: Reached,
    central: &mut CentralVersions,
) -> Result<Option<String>, String> {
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
    central.add(elements(&parse(&text, &props)?, PACKAGE_VERSION));
    Ok(Some(shown))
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
