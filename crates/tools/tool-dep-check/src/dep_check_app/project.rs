//! A run over lock and project files: read them, check each ecosystem's packages, and write
//! the file lines and the reports.

use super::{Deps, RunEnd, write_report};
use crate::cli_utils::TOOL;
use crate::models::{ExitCode, Format};
use anyhow::{Context, Result, bail};
use common_utils::string_utils::count_phrase;
use dep_check_core::ecosystem::Ecosystem;
use dep_check_core::engine::CheckRequest;
use dep_check_core::offline::OfflineUse;
use dep_check_core::project_files::scan::Unreadable;
use dep_check_core::project_files::{
    FileRead, MAX_WALKED_ENTRIES, Reached, group, read_file, scan, shown_path,
};
use dep_check_core::render::{source_phrase, text_report};
use dep_check_core::report::{Outcome, PackageStatus, Report};
use serde::Serialize;
use std::io::{Read, Write};
use std::path::Path;
use std::time::Instant;
use tracing::{info, warn};

/// The line shown when a scan finds nothing to read.
pub const NO_FILES: &str = "no lock or project files under the current folder";

/// The most unreadable entries a refusal names.
const MAX_REFUSAL_ENTRIES: usize = 5;

/// Which files a run reads.
pub(super) enum Source<'a> {
    /// One file the user named.
    File(&'a Path),
    /// Every lock and project file under the run's root folder.
    All { follow_links: bool },
}

/// What the files gave before any package was checked.
struct Gathered {
    reads: Vec<FileRead>,
    /// Python files that were not read: the file as shown, and the file read in its place.
    passed_over: Vec<(String, String)>,
    /// Entries that could not be read, as shown, each with the line that says why.
    unreadable: Vec<UnreadableEntry>,
}

struct UnreadableEntry {
    shown: String,
    error_kind: String,
    line: String,
}

/// Reads the files of `source`, checks each ecosystem's packages one ecosystem after another,
/// and writes the result to stdout: a line per file and per entry that could not be read,
/// then each ecosystem's report, or one JSON document that wraps them.
///
/// The outcome covers every package of every report. A third-party entry that could not be
/// checked, or an entry that could not be read, makes an otherwise clean outcome incomplete.
///
/// # Errors
/// A failure of the run itself (exit 4): stdout could not be written, or no source answered
/// for any package.
pub(super) async fn run<R: Read, W: Write>(
    source: Source<'_>,
    format: Format,
    deps: &mut Deps<R, W>,
) -> Result<RunEnd> {
    let gathered = match gather(&source, &deps.root) {
        Ok(gathered) => gathered,
        Err(line) => return Ok(RunEnd::Refused(line)),
    };
    let groups = match group(&gathered.reads) {
        Ok(groups) => groups,
        Err(line) => return Ok(RunEnd::Refused(line)),
    };
    let mut reports = Vec::with_capacity(groups.len());
    for (ecosystem, packages) in groups {
        let request = CheckRequest {
            ecosystem,
            packages,
            offline: OfflineUse::Off,
        };
        reports.push(deps.checker.check(request, deps.clock.clone()).await);
    }
    let outcome = overall_outcome(&reports, &gathered);
    if outcome == Outcome::Failed {
        let sources: Vec<String> = reports
            .iter()
            .flat_map(|report| report.sources.iter().map(source_phrase))
            .collect();
        bail!("no source answered: {}", sources.join("; "));
    }
    let bytes = match format {
        Format::Text => text_output(&gathered, &reports).into_bytes(),
        Format::Json => json_output(&gathered, &reports, outcome)?,
    };
    write_report(&mut deps.stdout, &bytes, ExitCode::of(outcome))
}

/// Reads the files of `source` under `root`, logging each read. The `Err` is the line to show
/// when the run cannot go on.
fn gather(source: &Source<'_>, root: &Path) -> Result<Gathered, String> {
    match source {
        Source::File(path) => {
            let read = read_file(&root.join(path), &shown_path(path), Reached::Named)?;
            log_read(&read);
            Ok(Gathered {
                reads: vec![read],
                passed_over: Vec::new(),
                unreadable: Vec::new(),
            })
        }
        Source::All { follow_links } => gather_all(root, *follow_links),
    }
}

fn gather_all(root: &Path, follow_links: bool) -> Result<Gathered, String> {
    let started = Instant::now();
    let found = scan(root, follow_links, MAX_WALKED_ENTRIES)?;
    info!(
        files = found.files.len(),
        passed_over = found.passed_over.len(),
        unreadable = found.unreadable.len(),
        links_skipped = found.links_skipped,
        folders_pruned = found.folders_pruned,
        follow_links,
        elapsed_ms = u64::try_from(started.elapsed().as_millis()).unwrap_or(u64::MAX),
        "project scan finished"
    );
    let unreadable: Vec<UnreadableEntry> = found
        .unreadable
        .iter()
        .map(|(path, why)| unreadable_entry(&shown_path(path), why, follow_links))
        .collect();
    for entry in &unreadable {
        warn!(
            path = entry.shown.as_str(),
            error_kind = entry.error_kind.as_str(),
            "project entry unreadable"
        );
    }
    if found.files.is_empty() {
        return Err(no_files_line(&unreadable));
    }
    let mut reads = Vec::with_capacity(found.files.len());
    for path in &found.files {
        let read = read_file(
            &root.join(path),
            &shown_path(path),
            Reached::Found { follow_links },
        )?;
        log_read(&read);
        reads.push(read);
    }
    let passed_over = found
        .passed_over
        .iter()
        .map(|(passed, read)| (shown_path(passed), shown_path(read)))
        .collect();
    Ok(Gathered {
        reads,
        passed_over,
        unreadable,
    })
}

/// The refusal for a scan that found no file to read: [`NO_FILES`], then the line of each
/// entry that could not be read, up to [`MAX_REFUSAL_ENTRIES`] of them, since one of them can
/// hide the project's files.
fn no_files_line(unreadable: &[UnreadableEntry]) -> String {
    let mut line = NO_FILES.to_owned();
    for entry in unreadable.iter().take(MAX_REFUSAL_ENTRIES) {
        line.push_str("; ");
        line.push_str(&entry.line);
    }
    if unreadable.len() > MAX_REFUSAL_ENTRIES {
        line.push_str(&format!(
            "; and {} more",
            unreadable.len() - MAX_REFUSAL_ENTRIES
        ));
    }
    line
}

fn log_read(read: &FileRead) {
    info!(
        file = read.shown.as_str(),
        kind = read.kind.name(),
        packages = read.packages.len(),
        unpinned = read.unpinned,
        skipped = read.skipped,
        not_checked = read.not_checked,
        versions_from = read.versions_from.as_deref(),
        "project file read"
    );
}

/// An unreadable entry's word for the log and the JSON, and its line for the text.
fn unreadable_entry(shown: &str, why: &Unreadable, follow_links: bool) -> UnreadableEntry {
    let (error_kind, reason) = match why {
        Unreadable::Io(kind) => (kind.to_string(), format!("could not be read ({kind})")),
        Unreadable::Link if follow_links => (
            "link".to_owned(),
            "link not followed (its target is not a file of that kind)".to_owned(),
        ),
        Unreadable::Link => (
            "link".to_owned(),
            "link not followed (--follow-links reads it, for a tree you trust)".to_owned(),
        ),
        Unreadable::NotRegular => (
            "not_regular".to_owned(),
            "could not be read (not a regular file)".to_owned(),
        ),
        Unreadable::Walk => (
            "walk".to_owned(),
            "could not be read (a link loop)".to_owned(),
        ),
    };
    UnreadableEntry {
        shown: shown.to_owned(),
        error_kind,
        line: format!("{shown}: {reason}"),
    }
}

/// The outcome over every package of every report. A clean outcome becomes incomplete when a
/// file held an entry that was not checked or the scan met an entry it could not read.
fn overall_outcome(reports: &[Report], gathered: &Gathered) -> Outcome {
    let statuses: Vec<PackageStatus> = reports
        .iter()
        .flat_map(|report| report.packages.iter().map(|package| package.status))
        .collect();
    let left_out =
        !gathered.unreadable.is_empty() || gathered.reads.iter().any(|read| read.not_checked > 0);
    match Outcome::from_statuses(&statuses) {
        Outcome::Clean if left_out => Outcome::Incomplete,
        outcome
        @ (Outcome::Clean | Outcome::Vulnerable | Outcome::Incomplete | Outcome::Failed) => outcome,
    }
}

/// "Cargo.lock: 312 packages (2 without a pinned version), 3 skipped, 1 not checked, versions
/// from Directory.Packages.props", with each part only when it has something to say.
fn file_line(read: &FileRead) -> String {
    let mut line = format!(
        "{}: {}",
        read.shown,
        count_phrase(read.packages.len() as u64, "package", "packages")
    );
    if read.unpinned > 0 {
        line.push_str(&format!(" ({} without a pinned version)", read.unpinned));
    }
    if read.skipped > 0 {
        line.push_str(&format!(", {} skipped", read.skipped));
    }
    if read.not_checked > 0 {
        line.push_str(&format!(", {} not checked", read.not_checked));
    }
    if let Some(versions_from) = &read.versions_from {
        line.push_str(&format!(", versions from {versions_from}"));
    }
    line
}

/// The text output: the lines for unreadable entries and passed-over Python files first, then
/// per ecosystem the lines of its files and its report, with a blank line between ecosystems.
/// An ecosystem whose files gave no package has its file lines and no report.
fn text_output(gathered: &Gathered, reports: &[Report]) -> String {
    let mut text = String::new();
    for entry in &gathered.unreadable {
        text.push_str(&entry.line);
        text.push('\n');
    }
    for (passed, read) in &gathered.passed_over {
        let read_name = Path::new(read)
            .file_name()
            .map_or_else(|| read.clone(), |name| shown_path(Path::new(name)));
        text.push_str(&format!(
            "{passed}: not read, {read_name} is read in this folder\n"
        ));
    }
    if !text.is_empty() {
        text.push('\n');
    }
    let mut blocks = Vec::new();
    for ecosystem in Ecosystem::ALL {
        let mut block = String::new();
        for read in &gathered.reads {
            if read.kind.ecosystem() == ecosystem {
                block.push_str(&file_line(read));
                block.push('\n');
            }
        }
        if block.is_empty() {
            continue;
        }
        if let Some(report) = reports.iter().find(|report| report.ecosystem == ecosystem) {
            block.push_str(&text_report(report));
        }
        blocks.push(block);
    }
    text.push_str(&blocks.join("\n"));
    text
}

/// The JSON document of a run over files. `kind` tells a reader that it is not one report.
#[derive(Serialize)]
struct Document<'a> {
    kind: &'static str,
    tool: &'static str,
    outcome: Outcome,
    files: Vec<FileEntry<'a>>,
    passed_over: Vec<PassedOver<'a>>,
    unreadable: Vec<UnreadableJson<'a>>,
    reports: &'a [Report],
}

#[derive(Serialize)]
struct FileEntry<'a> {
    path: &'a str,
    ecosystem: Ecosystem,
    packages: usize,
    unpinned: usize,
    skipped: usize,
    not_checked: usize,
    versions_from: Option<&'a str>,
}

#[derive(Serialize)]
struct PassedOver<'a> {
    path: &'a str,
    read: &'a str,
}

#[derive(Serialize)]
struct UnreadableJson<'a> {
    path: &'a str,
    error_kind: &'a str,
}

fn json_output(gathered: &Gathered, reports: &[Report], outcome: Outcome) -> Result<Vec<u8>> {
    let document = Document {
        kind: "project_files",
        tool: TOOL,
        outcome,
        files: gathered
            .reads
            .iter()
            .map(|read| FileEntry {
                path: &read.shown,
                ecosystem: read.kind.ecosystem(),
                packages: read.packages.len(),
                unpinned: read.unpinned,
                skipped: read.skipped,
                not_checked: read.not_checked,
                versions_from: read.versions_from.as_deref(),
            })
            .collect(),
        passed_over: gathered
            .passed_over
            .iter()
            .map(|(path, read)| PassedOver { path, read })
            .collect(),
        unreadable: gathered
            .unreadable
            .iter()
            .map(|entry| UnreadableJson {
                path: &entry.shown,
                error_kind: &entry.error_kind,
            })
            .collect(),
        reports,
    };
    let mut bytes =
        serde_json::to_vec_pretty(&document).context("Failed to write the reports as JSON")?;
    bytes.push(b'\n');
    Ok(bytes)
}

#[cfg(test)]
mod tests {
    use super::*;
    use dep_check_core::project_files::FileKind;
    use rstest::rstest;
    use std::io::ErrorKind;

    fn read(packages: usize, unpinned: usize, skipped: usize, not_checked: usize) -> FileRead {
        FileRead {
            shown: "Cargo.lock".to_owned(),
            kind: FileKind::CargoLock,
            packages: (0..packages)
                .map(|number| {
                    dep_check_core::package::spec_from_parts(
                        Ecosystem::Cargo,
                        &format!("crate-{number}"),
                        Some("1.0.0"),
                    )
                    .unwrap()
                })
                .collect(),
            unpinned,
            skipped,
            not_checked,
            versions_from: None,
        }
    }

    #[rstest]
    #[case::io(
        Unreadable::Io(ErrorKind::PermissionDenied),
        false,
        "permission denied",
        "vendor: could not be read (permission denied)"
    )]
    #[case::link(
        Unreadable::Link,
        false,
        "link",
        "vendor: link not followed (--follow-links reads it, for a tree you trust)"
    )]
    #[case::link_with_links_followed(
        Unreadable::Link,
        true,
        "link",
        "vendor: link not followed (its target is not a file of that kind)"
    )]
    #[case::not_regular(
        Unreadable::NotRegular,
        false,
        "not_regular",
        "vendor: could not be read (not a regular file)"
    )]
    #[case::walk(
        Unreadable::Walk,
        true,
        "walk",
        "vendor: could not be read (a link loop)"
    )]
    fn an_unreadable_entry_has_its_word_and_its_line(
        #[case] why: Unreadable,
        #[case] follow_links: bool,
        #[case] error_kind: &str,
        #[case] line: &str,
    ) {
        let entry = unreadable_entry("vendor", &why, follow_links);

        assert_eq!(
            (entry.error_kind.as_str(), entry.line.as_str()),
            (error_kind, line)
        );
    }

    #[test]
    fn a_scan_with_no_file_names_the_entries_it_could_not_read() {
        let entries: Vec<UnreadableEntry> = (1..=7)
            .map(|number| unreadable_entry(&format!("link-{number}"), &Unreadable::Link, false))
            .collect();

        let none = no_files_line(&[]);
        let one = no_files_line(&entries[..1]);
        let many = no_files_line(&entries);

        assert_eq!(none, NO_FILES);
        assert_eq!(
            one,
            format!(
                "{NO_FILES}; link-1: link not followed (--follow-links reads it, for a tree you trust)"
            )
        );
        assert!(many.contains("; link-5: link not followed"), "{many}");
        assert!(!many.contains("link-6"), "{many}");
        assert!(many.ends_with("; and 2 more"), "{many}");
    }

    #[rstest]
    #[case::only_packages(read(1, 0, 0, 0), "Cargo.lock: 1 package")]
    #[case::every_part(
        read(1200, 2, 3, 1),
        "Cargo.lock: 1,200 packages (2 without a pinned version), 3 skipped, 1 not checked"
    )]
    #[case::central_versions(
        FileRead {
            versions_from: Some("Directory.Packages.props".to_owned()),
            ..read(12, 0, 0, 0)
        },
        "Cargo.lock: 12 packages, versions from Directory.Packages.props"
    )]
    fn a_file_line_shows_each_part_that_has_something_to_say(
        #[case] read: FileRead,
        #[case] line: &str,
    ) {
        assert_eq!(file_line(&read), line);
    }
}
