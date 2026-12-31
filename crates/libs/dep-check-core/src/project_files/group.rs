//! Grouping what the files gave into one package list per ecosystem.

use super::FileRead;
use crate::ecosystem::Ecosystem;
use crate::package::PackageSpec;
use common_utils::string_utils::count_phrase;
use std::collections::HashSet;

/// The most packages one ecosystem may hold after duplicates are dropped.
pub const MAX_PROJECT_PACKAGES: usize = 5000;

/// The packages of `reads` by ecosystem, in [`Ecosystem::ALL`] order and then file order. A
/// package given twice, by the ecosystem's name rule and its version, is kept once. An
/// ecosystem with no package is left out.
///
/// # Errors
/// The refusal line: an ecosystem holds more than [`MAX_PROJECT_PACKAGES`] packages, or no
/// file gave a package. The second names how many entries were skipped and not checked, so a
/// project of git dependencies does not read as an empty one.
pub fn group(reads: &[FileRead]) -> Result<Vec<(Ecosystem, Vec<PackageSpec>)>, String> {
    let mut groups = Vec::new();
    for ecosystem in Ecosystem::ALL {
        let mut seen = HashSet::new();
        let mut packages: Vec<PackageSpec> = Vec::new();
        let of_ecosystem = reads
            .iter()
            .filter(|read| read.kind.ecosystem() == ecosystem)
            .flat_map(|read| &read.packages);
        for package in of_ecosystem {
            let key = (
                ecosystem.normalize_name(&package.name),
                package.version.clone(),
            );
            if !seen.insert(key) {
                continue;
            }
            if packages.len() == MAX_PROJECT_PACKAGES {
                return Err(format!(
                    "more than {} for {}; check its files one at a time",
                    count_phrase(MAX_PROJECT_PACKAGES as u64, "package", "packages"),
                    ecosystem.label()
                ));
            }
            packages.push(package.clone());
        }
        if !packages.is_empty() {
            groups.push((ecosystem, packages));
        }
    }
    if groups.is_empty() {
        let skipped: usize = reads.iter().map(|read| read.skipped).sum();
        let not_checked: usize = reads.iter().map(|read| read.not_checked).sum();
        return Err(format!(
            "no packages to check: the files hold {skipped} skipped and {not_checked} not checked"
        ));
    }
    Ok(groups)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::package::spec_from_parts;
    use crate::project_files::FileKind;

    fn read(kind: FileKind, packages: &[(&str, Option<&str>)]) -> FileRead {
        FileRead {
            shown: "a file".to_owned(),
            kind,
            packages: packages
                .iter()
                .map(|(name, version)| spec_from_parts(kind.ecosystem(), name, *version).unwrap())
                .collect(),
            unpinned: 0,
            skipped: 0,
            not_checked: 0,
            versions_from: None,
        }
    }

    fn numbered(count: usize) -> FileRead {
        let names: Vec<String> = (0..count).map(|number| format!("crate-{number}")).collect();
        let packages: Vec<(&str, Option<&str>)> = names
            .iter()
            .map(|name| (name.as_str(), Some("1.0.0")))
            .collect();
        read(FileKind::CargoLock, &packages)
    }

    fn inputs(packages: &[PackageSpec]) -> Vec<&str> {
        packages.iter().map(|p| p.input.as_str()).collect()
    }

    #[test]
    fn a_package_in_two_files_is_kept_once_by_the_ecosystem_s_name_rule() {
        let reads = [
            read(
                FileKind::Requirements,
                &[("Flask", Some("3.1.0")), ("requests", None)],
            ),
            read(
                FileKind::Pyproject,
                &[
                    ("flask", Some("3.1.0")),
                    ("flask", Some("3.0.0")),
                    ("Requests", None),
                ],
            ),
        ];

        let groups = group(&reads).unwrap();

        assert_eq!(groups.len(), 1);
        assert_eq!(groups[0].0, Ecosystem::Pypi);
        assert_eq!(
            inputs(&groups[0].1),
            ["Flask@3.1.0", "requests", "flask@3.0.0"]
        );
    }

    #[test]
    fn ecosystems_come_in_display_order_and_one_with_no_package_is_left_out() {
        let reads = [
            read(FileKind::NpmLock, &[("left-pad", Some("1.3.0"))]),
            read(FileKind::Csproj, &[]),
            read(FileKind::UvLock, &[("requests", Some("2.32.3"))]),
            read(FileKind::CargoLock, &[("serde", Some("1.0.215"))]),
        ];

        let groups = group(&reads).unwrap();

        let ecosystems: Vec<Ecosystem> = groups.iter().map(|(ecosystem, _)| *ecosystem).collect();
        assert_eq!(
            ecosystems,
            [Ecosystem::Cargo, Ecosystem::Pypi, Ecosystem::Npm]
        );
    }

    #[test]
    fn files_with_no_package_at_all_are_refused_with_their_counts() {
        let mut only_git = read(FileKind::CargoLock, &[]);
        only_git.skipped = 2;
        only_git.not_checked = 7;

        let error = group(&[only_git]).unwrap_err();

        assert_eq!(
            error,
            "no packages to check: the files hold 2 skipped and 7 not checked"
        );
    }

    #[test]
    fn five_thousand_packages_of_one_ecosystem_are_taken() {
        let groups = group(&[numbered(MAX_PROJECT_PACKAGES)]).unwrap();

        assert_eq!(groups[0].1.len(), MAX_PROJECT_PACKAGES);
    }

    #[test]
    fn one_package_past_five_thousand_is_refused_naming_the_ecosystem() {
        let error = group(&[numbered(MAX_PROJECT_PACKAGES + 1)]).unwrap_err();

        assert_eq!(
            error,
            "more than 5,000 packages for Cargo; check its files one at a time"
        );
    }
}
