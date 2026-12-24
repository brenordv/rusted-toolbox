//! Python: `uv.lock`, pip requirements files, and `pyproject.toml`.

use super::{Ctx, Entries, Entry, is_http, parse_toml};
use crate::ecosystem::Ecosystem;
use crate::package::check_version;
use pep440_rs::{Operator, VersionSpecifiers};
use serde::Deserialize;
use std::collections::BTreeMap;
use std::str::FromStr;

/// The one `uv.lock` schema version that is read.
const UV_LOCK_VERSION: i64 = 1;

const NOT_A_REQUIREMENT: &str = "does not read as a requirement (name, extras, version specifiers)";

#[derive(Deserialize)]
struct UvLock {
    version: Option<i64>,
    #[serde(default)]
    package: Vec<UvPackage>,
}

#[derive(Deserialize)]
struct UvPackage {
    name: String,
    version: Option<String>,
    source: Option<UvSource>,
}

/// Where uv got a package: a table holding one of these keys.
#[derive(Deserialize)]
struct UvSource {
    registry: Option<String>,
    editable: Option<String>,
    r#virtual: Option<String>,
    directory: Option<String>,
    git: Option<String>,
    url: Option<String>,
    path: Option<String>,
}

/// What a uv source table says about its package.
enum UvOrigin {
    /// A registry at an `http://` or `https://` address.
    Registry,
    /// The project's own code: `editable`, `virtual`, or `directory`.
    Own,
    /// Third-party code from somewhere no service knows.
    Elsewhere,
    /// Two or more of the known keys at once.
    Contradiction,
}

impl UvSource {
    fn origin(&self) -> UvOrigin {
        let own = [&self.editable, &self.r#virtual, &self.directory];
        let elsewhere = [&self.git, &self.url, &self.path];
        let own_keys = own.iter().filter(|key| key.is_some()).count();
        let elsewhere_keys = elsewhere.iter().filter(|key| key.is_some()).count();
        let known_keys = own_keys + elsewhere_keys + usize::from(self.registry.is_some());
        if known_keys > 1 {
            return UvOrigin::Contradiction;
        }
        match &self.registry {
            Some(registry) if is_http(registry) => UvOrigin::Registry,
            Some(_) => UvOrigin::Elsewhere,
            None if own_keys == 1 => UvOrigin::Own,
            None => UvOrigin::Elsewhere,
        }
    }
}

/// Reads a `uv.lock` at schema version 1. A package from a registry at an `http://` or
/// `https://` address is taken at its exact version, whatever the index. An `editable`,
/// `virtual`, or `directory` package is skipped (the root project and workspace members are
/// written that way). A registry that is a local path, `git`, `url`, `path`, and a source with
/// no known key are not checked.
///
/// # Errors
/// The refusal line: the file is not TOML of this shape, its `version` is not 1, a source
/// holds two or more known keys, or a taken package has no version or breaks the package
/// rules.
pub(crate) fn read_uv_lock(text: &str, ctx: &Ctx<'_>) -> Result<Entries, String> {
    let lock: UvLock = parse_toml(text, ctx)?;
    match lock.version {
        Some(UV_LOCK_VERSION) => {}
        Some(version) => {
            return Err(ctx.unknown_version_refusal("uv.lock version", version));
        }
        None => return Err(ctx.refusal("uv.lock version is missing")),
    }
    let mut entries = Entries::default();
    for (position, package) in lock.package.iter().enumerate() {
        let entry = Entry::Named {
            index: position + 1,
            text: &package.name,
        };
        read_uv_package(&mut entries, package)
            .map_err(|reason| ctx.entry_refusal(&entry, &reason))?;
    }
    Ok(entries)
}

fn read_uv_package(entries: &mut Entries, package: &UvPackage) -> Result<(), String> {
    let origin = match &package.source {
        Some(source) => source.origin(),
        None => UvOrigin::Elsewhere,
    };
    match origin {
        UvOrigin::Contradiction => Err("the source holds more than one kind".to_owned()),
        UvOrigin::Own => {
            entries.skipped += 1;
            Ok(())
        }
        UvOrigin::Elsewhere => {
            entries.not_checked += 1;
            Ok(())
        }
        UvOrigin::Registry => {
            let Some(version) = package.version.as_deref() else {
                return Err("the package has no version".to_owned());
            };
            entries.take(Ecosystem::Pypi, &package.name, Some(version))
        }
    }
}

/// What one requirement, or one line of a requirements file, is.
#[derive(Debug, PartialEq, Eq)]
enum Requirement {
    /// A package by name, with the version when the specifiers pin exactly one.
    Package {
        name: String,
        version: Option<String>,
    },
    /// The project's own code: an editable install of a local folder.
    Skipped,
    /// Third-party code no service can be asked about: a path, a URL, a direct reference,
    /// another requirements file.
    NotChecked,
    /// A blank line, a comment, or an option that names no package.
    Ignored,
}

/// Reads a pip requirements file, one requirement per logical line. `-r` lines are not
/// checked (the file they name is not read), `-e` of a local folder is skipped, every other
/// option line is ignored, and a path, a URL, or a `name @ url` reference is not checked.
///
/// # Errors
/// The refusal line with the line's number: the line does not read as a requirement, or its
/// name breaks the package rules.
pub(crate) fn read_requirements(text: &str, ctx: &Ctx<'_>) -> Result<Entries, String> {
    let mut entries = Entries::default();
    for (number, line) in logical_lines(text) {
        parse_line(&line)
            .and_then(|requirement| collect(&mut entries, requirement, None))
            .map_err(|reason| ctx.entry_refusal(&Entry::Line(number), &reason))?;
    }
    Ok(entries)
}

/// Puts one requirement where it belongs. A package naming `own_project` is the project
/// itself (its extras refer to each other this way) and is skipped.
fn collect(
    entries: &mut Entries,
    requirement: Requirement,
    own_project: Option<&str>,
) -> Result<(), String> {
    match requirement {
        Requirement::Package { name, version } => {
            if own_project.is_some_and(|own| Ecosystem::Pypi.same_package(own, &name)) {
                entries.skipped += 1;
                return Ok(());
            }
            entries.take(Ecosystem::Pypi, &name, version.as_deref())
        }
        Requirement::Skipped => {
            entries.skipped += 1;
            Ok(())
        }
        Requirement::NotChecked => {
            entries.not_checked += 1;
            Ok(())
        }
        Requirement::Ignored => Ok(()),
    }
}

/// The file's logical lines with the 1-based number each starts at: a line ending in `\`
/// continues on the next one. A comment line never continues, as in pip.
fn logical_lines(text: &str) -> Vec<(usize, String)> {
    let mut lines = Vec::new();
    let mut pending: Option<(usize, String)> = None;
    for (index, raw) in text.lines().enumerate() {
        let (start, mut joined) = pending.take().unwrap_or((index + 1, String::new()));
        let is_comment = raw.trim_start().starts_with('#');
        match raw.strip_suffix('\\') {
            Some(head) if !is_comment => {
                joined.push_str(head);
                pending = Some((start, joined));
            }
            Some(_) | None => {
                if is_comment {
                    joined.push(' ');
                }
                joined.push_str(raw);
                lines.push((start, joined));
            }
        }
    }
    lines.extend(pending);
    lines
}

/// `line` without its comment: a `#` at the start or after whitespace, to the end.
fn strip_comment(line: &str) -> &str {
    let mut after_whitespace = true;
    for (at, c) in line.char_indices() {
        if c == '#' && after_whitespace {
            return &line[..at];
        }
        after_whitespace = c.is_whitespace();
    }
    line
}

fn parse_line(line: &str) -> Result<Requirement, String> {
    let line = strip_comment(line).trim();
    if line.is_empty() {
        return Ok(Requirement::Ignored);
    }
    if line.starts_with('-') {
        return Ok(parse_option(without_markers(line)));
    }
    parse_requirement(line)
}

/// The text before `;`, where environment markers start. Markers can hold `:` and `/`, so
/// they are set aside before a line is checked for a path or a URL.
fn without_markers(text: &str) -> &str {
    match text.split_once(';') {
        Some((before, _)) => before.trim(),
        None => text.trim(),
    }
}

/// An option line, which starts with `-`.
fn parse_option(line: &str) -> Requirement {
    let split = if line.starts_with("--") {
        line.find(|c: char| c.is_whitespace() || c == '=')
    } else {
        line.char_indices().nth(2).map(|(at, _)| at)
    }
    .unwrap_or(line.len());
    let (option, rest) = line.split_at(split);
    let argument = rest.trim_start_matches(|c: char| c == '=' || c.is_whitespace());
    match option {
        "-r" | "--requirement" => Requirement::NotChecked,
        "-e" | "--editable" if is_local_folder(argument) => Requirement::Skipped,
        "-e" | "--editable" => Requirement::NotChecked,
        _ => Requirement::Ignored,
    }
}

/// Whether an editable install's target is a folder on this machine: it starts with `.`, `/`,
/// `~`, or a drive letter.
fn is_local_folder(target: &str) -> bool {
    let mut chars = target.chars();
    match (chars.next(), chars.next()) {
        (Some('.' | '/' | '~'), _) => true,
        (Some(letter), Some(':')) => letter.is_ascii_alphabetic(),
        _ => false,
    }
}

/// One requirement string: `name[extras] specifiers`, with the specifiers in parentheses or
/// not, and environment markers after `;`.
///
/// # Errors
/// What is wrong with the text, when it is not a path, a URL, or a direct reference and still
/// does not read as a requirement.
fn parse_requirement(text: &str) -> Result<Requirement, String> {
    let text = without_options(without_markers(text));
    let Some(first) = text.split_whitespace().next() else {
        return Err(NOT_A_REQUIREMENT.to_owned());
    };
    if first.contains(['/', '\\', ':']) || first.starts_with(['.', '~']) {
        return Ok(Requirement::NotChecked);
    }
    let name_end = text
        .find(|c: char| !(c.is_ascii_alphanumeric() || matches!(c, '.' | '-' | '_')))
        .unwrap_or(text.len());
    let (name, rest) = text.split_at(name_end);
    if name.is_empty() {
        return Err(NOT_A_REQUIREMENT.to_owned());
    }
    let rest = without_extras(rest.trim_start())?;
    if rest.starts_with('@') {
        return Ok(Requirement::NotChecked);
    }
    let specifiers = without_parentheses(rest)?;
    if !specifiers.is_empty() && !specifiers.starts_with(['<', '>', '=', '!', '~']) {
        return Err(NOT_A_REQUIREMENT.to_owned());
    }
    Ok(Requirement::Package {
        name: name.to_owned(),
        version: pinned_version(specifiers),
    })
}

/// The text before the first ` --option`: pip takes per-requirement options such as `--hash`
/// after the requirement.
fn without_options(text: &str) -> &str {
    let mut after_whitespace = false;
    for (at, c) in text.char_indices() {
        if after_whitespace && text[at..].starts_with("--") {
            return text[..at].trim_end();
        }
        after_whitespace = c.is_whitespace();
    }
    text
}

fn without_extras(rest: &str) -> Result<&str, String> {
    let Some(inside) = rest.strip_prefix('[') else {
        return Ok(rest);
    };
    match inside.split_once(']') {
        Some((_, after)) => Ok(after.trim_start()),
        None => Err(NOT_A_REQUIREMENT.to_owned()),
    }
}

fn without_parentheses(rest: &str) -> Result<&str, String> {
    let Some(inside) = rest.strip_prefix('(') else {
        return Ok(rest.trim());
    };
    match inside.trim_end().strip_suffix(')') {
        Some(specifiers) => Ok(specifiers.trim()),
        None => Err(NOT_A_REQUIREMENT.to_owned()),
    }
}

/// The version `specifiers` pin: there is exactly one clause, it is `==` or `===` (never
/// `==X.*`), and the version as written passes the version rule. Everything else, a text
/// that is not PEP 440 specifiers included, pins nothing.
fn pinned_version(specifiers: &str) -> Option<String> {
    let Ok(parsed) = VersionSpecifiers::from_str(specifiers) else {
        return None;
    };
    let [only] = &*parsed else {
        return None;
    };
    let written = match only.operator() {
        Operator::ExactEqual => specifiers.strip_prefix("===")?,
        Operator::Equal => specifiers.strip_prefix("==")?,
        Operator::EqualStar
        | Operator::NotEqual
        | Operator::NotEqualStar
        | Operator::TildeEqual
        | Operator::LessThan
        | Operator::LessThanEqual
        | Operator::GreaterThan
        | Operator::GreaterThanEqual => return None,
    }
    .trim();
    check_version(written).is_ok().then(|| written.to_owned())
}

#[derive(Deserialize)]
struct Pyproject {
    project: Option<Project>,
    #[serde(rename = "dependency-groups")]
    dependency_groups: Option<BTreeMap<String, Vec<GroupItem>>>,
}

#[derive(Deserialize)]
struct Project {
    name: Option<String>,
    dependencies: Option<Vec<String>>,
    #[serde(rename = "optional-dependencies")]
    optional_dependencies: Option<BTreeMap<String, Vec<String>>>,
}

/// One item of a dependency group: a requirement string, or a table that includes another
/// group.
#[derive(Deserialize)]
#[serde(untagged)]
enum GroupItem {
    Requirement(String),
    Include {
        #[serde(rename = "include-group")]
        _include_group: String,
    },
}

/// Reads a `pyproject.toml`: the requirement strings in `project.dependencies`, in every list
/// of `project.optional-dependencies`, and in every list of `dependency-groups`. An
/// `include-group` table and a requirement that names the project itself are skipped. A file
/// with none of these tables gives no packages.
///
/// # Errors
/// The refusal line: the file is not TOML of this shape, or a requirement does not read or
/// its name breaks the package rules.
pub(crate) fn read_pyproject(text: &str, ctx: &Ctx<'_>) -> Result<Entries, String> {
    let file: Pyproject = parse_toml(text, ctx)?;
    let mut entries = Entries::default();
    let mut requirements: Vec<&str> = Vec::new();
    let own_project = file
        .project
        .as_ref()
        .and_then(|project| project.name.as_deref());
    if let Some(project) = &file.project {
        requirements.extend(project.dependencies.iter().flatten().map(String::as_str));
        let optional = project
            .optional_dependencies
            .iter()
            .flat_map(BTreeMap::values);
        requirements.extend(optional.flatten().map(String::as_str));
    }
    for item in file
        .dependency_groups
        .iter()
        .flat_map(BTreeMap::values)
        .flatten()
    {
        match item {
            GroupItem::Requirement(requirement) => requirements.push(requirement),
            GroupItem::Include { .. } => entries.skipped += 1,
        }
    }
    for (position, text) in requirements.into_iter().enumerate() {
        let entry = Entry::Named {
            index: position + 1,
            text,
        };
        parse_requirement(text)
            .and_then(|requirement| collect(&mut entries, requirement, own_project))
            .map_err(|reason| ctx.entry_refusal(&entry, &reason))?;
    }
    Ok(entries)
}

#[cfg(test)]
mod tests;
