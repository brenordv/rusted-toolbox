//! `Cargo.lock`: every `[[package]]` with its name, version, and source.

use super::{Ctx, Entries, Entry, parse_toml};
use crate::ecosystem::Ecosystem;
use serde::Deserialize;

/// The two sources Cargo itself treats as crates.io: the git index and the sparse index.
const CRATES_IO_SOURCES: [&str; 2] = [
    "registry+https://github.com/rust-lang/crates.io-index",
    "sparse+https://index.crates.io/",
];

#[derive(Deserialize)]
struct Lock {
    #[serde(default)]
    package: Vec<Package>,
}

#[derive(Deserialize)]
struct Package {
    name: String,
    version: String,
    source: Option<String>,
}

/// Reads a `Cargo.lock`. A crates.io package is taken at its exact version. A package with no
/// source is skipped: Cargo writes none for path packages, workspace members included. Every
/// other source (git, another registry) is not checked, since a crate there is not the
/// crates.io crate of that name.
///
/// # Errors
/// The refusal line: the file is not the TOML a `Cargo.lock` holds, or a taken package's
/// name or version breaks the package rules.
pub(crate) fn read(text: &str, ctx: &Ctx<'_>) -> Result<Entries, String> {
    let lock: Lock = parse_toml(text, ctx)?;
    let mut entries = Entries::default();
    for (position, package) in lock.package.iter().enumerate() {
        match package.source.as_deref() {
            None => entries.skipped += 1,
            Some(source) if CRATES_IO_SOURCES.contains(&source) => entries
                .take(Ecosystem::Cargo, &package.name, Some(&package.version))
                .map_err(|reason| {
                    let entry = Entry::Named {
                        index: position + 1,
                        text: &package.name,
                    };
                    ctx.entry_refusal(&entry, &reason)
                })?,
            Some(_) => entries.not_checked += 1,
        }
    }
    Ok(entries)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::project_files::testing::{names, quoting, silent};

    const CRATES_IO: &str = "registry+https://github.com/rust-lang/crates.io-index";

    fn package(name: &str, version: &str, source: Option<&str>) -> String {
        let source = source.map_or(String::new(), |source| format!("source = \"{source}\"\n"));
        format!("[[package]]\nname = \"{name}\"\nversion = \"{version}\"\n{source}\n")
    }

    #[test]
    fn both_crates_io_sources_are_taken_at_their_exact_versions() {
        let text = format!(
            "version = 4\n\n{}{}",
            package("serde", "1.0.215", Some(CRATES_IO)),
            package("tokio", "1.38.0", Some("sparse+https://index.crates.io/"))
        );

        let entries = read(&text, &quoting("Cargo.lock")).unwrap();

        assert_eq!(names(&entries), ["serde@1.0.215", "tokio@1.38.0"]);
        assert_eq!((entries.skipped, entries.not_checked), (0, 0));
    }

    #[test]
    fn a_package_with_no_source_is_skipped() {
        let text = package("my-workspace-member", "0.1.0", None);

        let entries = read(&text, &quoting("Cargo.lock")).unwrap();

        assert!(entries.packages.is_empty());
        assert_eq!((entries.skipped, entries.not_checked), (1, 0));
    }

    #[test]
    fn a_git_source_and_another_registry_are_not_checked() {
        let text = format!(
            "{}{}{}",
            package(
                "forked",
                "0.1.0",
                Some("git+https://github.com/example/forked?rev=abc#abc")
            ),
            package(
                "private",
                "2.0.0",
                Some("registry+https://crates.example.com/index")
            ),
            package(
                "mirrored",
                "3.0.0",
                Some("sparse+https://crates.example.com/")
            )
        );

        let entries = read(&text, &quoting("Cargo.lock")).unwrap();

        assert!(entries.packages.is_empty());
        assert_eq!((entries.skipped, entries.not_checked), (0, 3));
    }

    #[test]
    fn the_same_package_twice_is_taken_once() {
        let text = format!(
            "{}{}",
            package("serde", "1.0.215", Some(CRATES_IO)),
            package("serde", "1.0.215", Some(CRATES_IO))
        );

        let entries = read(&text, &quoting("Cargo.lock")).unwrap();

        assert_eq!(names(&entries), ["serde@1.0.215"]);
    }

    #[test]
    fn malformed_toml_is_refused_with_its_line() {
        let error = read("[[package]]\nname = \n", &quoting("Cargo.lock")).unwrap_err();

        assert!(error.starts_with("Cargo.lock: line 2: "), "{error}");
    }

    #[test]
    fn a_bad_name_is_refused_naming_the_entry() {
        let text = package("bad name", "1.0.0", Some(CRATES_IO));

        let error = read(&text, &quoting("Cargo.lock")).unwrap_err();

        assert_eq!(
            error,
            "Cargo.lock: \"bad name\": the name holds a space, which is not allowed"
        );
    }

    #[test]
    fn a_bad_version_is_refused_naming_the_entry() {
        let text = package("serde", "1.0/../x", Some(CRATES_IO));

        let error = read(&text, &quoting("Cargo.lock")).unwrap_err();

        assert_eq!(
            error,
            "Cargo.lock: \"serde\": the version holds '/', which is not allowed"
        );
    }

    #[test]
    fn a_refusal_that_may_not_quote_names_the_entry_by_its_position() {
        let text = format!(
            "{}{}",
            package("serde", "1.0.215", Some(CRATES_IO)),
            package("MARKER name", "1.0.0", Some(CRATES_IO))
        );

        let error = read(&text, &silent("Cargo.lock")).unwrap_err();

        assert_eq!(error, "Cargo.lock: entry 2: the entry is not valid");
    }

    #[test]
    fn toml_nested_81_levels_deep_is_refused() {
        let text = format!("deep = {}{}\n", "[".repeat(81), "]".repeat(81));

        let error = read(&text, &quoting("Cargo.lock")).unwrap_err();

        assert!(error.starts_with("Cargo.lock: line 1: "), "{error}");
    }
}
