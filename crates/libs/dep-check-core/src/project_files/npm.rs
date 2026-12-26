//! `package-lock.json` at lockfileVersion 2 or 3: every entry of its `packages` object.

use super::{Ctx, Entries, Entry, is_http};
use crate::ecosystem::Ecosystem;
use serde::Deserialize;
use std::collections::BTreeMap;

/// The folder every installed package sits under, in a key of `packages`.
const NODE_MODULES: &str = "node_modules/";

#[derive(Deserialize)]
struct Lock {
    #[serde(rename = "lockfileVersion")]
    lockfile_version: Option<u64>,
    packages: Option<BTreeMap<String, Package>>,
}

#[derive(Deserialize)]
struct Package {
    name: Option<String>,
    version: Option<String>,
    resolved: Option<String>,
    #[serde(default)]
    link: bool,
}

/// Reads a `package-lock.json`. Keys of `packages` are paths from the project root. The root
/// key, a key outside `node_modules/` (a workspace folder), and a `link` entry are skipped.
/// An entry whose `resolved` is not an `http://` or `https://` address (git, `file:`) is not
/// checked. Every other entry is taken at its exact version, from any registry, under its
/// `name` when it has one (npm writes it for aliases) and else under the last part of its key.
///
/// # Errors
/// The refusal line: the file is not JSON of this shape, its `lockfileVersion` is not 2 or 3,
/// it has no `packages`, a `link` entry also holds a version or a registry address, or a
/// taken entry has no version or breaks the package rules.
pub(crate) fn read(text: &str, ctx: &Ctx<'_>) -> Result<Entries, String> {
    let lock: Lock = serde_json::from_str(text)
        .map_err(|error| ctx.parse_refusal(Some(error.line()), &error.to_string()))?;
    match lock.lockfile_version {
        Some(2 | 3) => {}
        Some(1) => {
            return Err(ctx.refusal("lockfileVersion 1 is not read; npm 7 or later rewrites it"));
        }
        Some(version) => {
            return Err(ctx.unknown_version_refusal("lockfileVersion", version));
        }
        None => return Err(ctx.refusal("lockfileVersion is missing")),
    }
    let Some(packages) = lock.packages else {
        return Err(ctx.refusal("the lock file has no packages object"));
    };
    let mut entries = Entries::default();
    for (position, (key, package)) in packages.iter().enumerate() {
        let name = match &package.name {
            Some(name) => name.as_str(),
            None => installed_name(key),
        };
        let entry = Entry::Named {
            index: position + 1,
            text: name,
        };
        read_entry(&mut entries, key, name, package)
            .map_err(|reason| ctx.entry_refusal(&entry, &reason))?;
    }
    Ok(entries)
}

fn read_entry(
    entries: &mut Entries,
    key: &str,
    name: &str,
    package: &Package,
) -> Result<(), String> {
    let from_registry = package.resolved.as_deref().map(is_http);
    if package.link {
        // npm's format: when `link` is present, no other field is specified.
        if package.version.is_some() || from_registry == Some(true) {
            return Err("link is set beside a version or a registry address".to_owned());
        }
        entries.skipped += 1;
        return Ok(());
    }
    if !key.contains(NODE_MODULES) {
        entries.skipped += 1;
        return Ok(());
    }
    if from_registry == Some(false) {
        entries.not_checked += 1;
        return Ok(());
    }
    let Some(version) = package.version.as_deref() else {
        return Err("the entry has no version".to_owned());
    };
    entries.take(Ecosystem::Npm, name, Some(version))
}

/// The package name a key installs: the text after its last `node_modules/`.
fn installed_name(key: &str) -> &str {
    match key.rfind(NODE_MODULES) {
        Some(at) => &key[at + NODE_MODULES.len()..],
        None => key,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::project_files::testing::{names, quoting, silent};
    use rstest::rstest;
    use serde_json::json;

    fn lock(version: u64, packages: serde_json::Value) -> String {
        json!({"name": "app", "lockfileVersion": version, "packages": packages}).to_string()
    }

    fn registry(version: &str) -> serde_json::Value {
        json!({"version": version, "resolved": "https://registry.npmjs.org/x/-/x-1.0.0.tgz"})
    }

    #[rstest]
    #[case::version_3(3)]
    #[case::version_2(2)]
    fn lockfile_versions_2_and_3_are_read(#[case] version: u64) {
        let text = lock(
            version,
            json!({"": {"name": "app", "version": "1.0.0"}, "node_modules/left-pad": registry("1.3.0")}),
        );

        let entries = read(&text, &quoting("package-lock.json")).unwrap();

        assert_eq!(names(&entries), ["left-pad@1.3.0"]);
        assert_eq!((entries.skipped, entries.not_checked), (1, 0));
    }

    #[rstest]
    #[case::version_1(
        json!({"lockfileVersion": 1, "dependencies": {}}),
        "package-lock.json: lockfileVersion 1 is not read; npm 7 or later rewrites it"
    )]
    #[case::unknown_version(
        json!({"lockfileVersion": 4, "packages": {}}),
        "package-lock.json: lockfileVersion 4 is not known"
    )]
    #[case::no_version(
        json!({"packages": {}}),
        "package-lock.json: lockfileVersion is missing"
    )]
    #[case::no_packages(
        json!({"lockfileVersion": 3}),
        "package-lock.json: the lock file has no packages object"
    )]
    fn a_lock_file_of_another_shape_is_refused(
        #[case] file: serde_json::Value,
        #[case] line: &str,
    ) {
        let error = read(&file.to_string(), &quoting("package-lock.json")).unwrap_err();

        assert_eq!(error, line);
    }

    #[test]
    fn an_unknown_lockfile_version_is_not_shown_when_the_file_may_not_be_quoted() {
        let file = json!({"lockfileVersion": 48151, "packages": {}});

        let error = read(&file.to_string(), &silent("package-lock.json")).unwrap_err();

        assert_eq!(error, "package-lock.json: lockfileVersion is not known");
    }

    #[test]
    fn malformed_json_is_refused_with_its_line() {
        let error = read(
            "{\n  \"lockfileVersion\": 3,\n  \"packages\": [\n",
            &quoting("package-lock.json"),
        )
        .unwrap_err();

        assert!(error.starts_with("package-lock.json: line 3: "), "{error}");
    }

    #[test]
    fn workspace_folders_and_links_are_skipped_and_a_nested_install_is_taken() {
        let text = lock(
            3,
            json!({
                "": {"name": "app"},
                "packages/a": {"name": "a", "version": "1.0.0"},
                "node_modules/a": {"resolved": "packages/a", "link": true},
                "packages/a/node_modules/x": registry("2.0.0")
            }),
        );

        let entries = read(&text, &quoting("package-lock.json")).unwrap();

        assert_eq!(names(&entries), ["x@2.0.0"]);
        assert_eq!((entries.skipped, entries.not_checked), (3, 0));
    }

    #[test]
    fn git_and_file_addresses_are_not_checked() {
        let text = lock(
            3,
            json!({
                "node_modules/from-git": {"version": "1.0.0", "resolved": "git+ssh://git@github.com/example/x.git#abc"},
                "node_modules/from-file": {"version": "1.0.0", "resolved": "file:../x.tgz"}
            }),
        );

        let entries = read(&text, &quoting("package-lock.json")).unwrap();

        assert!(entries.packages.is_empty());
        assert_eq!((entries.skipped, entries.not_checked), (0, 2));
    }

    #[test]
    fn an_entry_with_no_address_and_one_from_a_private_registry_are_taken() {
        let text = lock(
            3,
            json!({
                "node_modules/bare": {"version": "1.0.0"},
                "node_modules/private": {"version": "2.0.0", "resolved": "https://npm.example.com/private/-/private-2.0.0.tgz"},
                "node_modules/plain": {"version": "3.0.0", "resolved": "http://npm.example.com/plain-3.0.0.tgz"}
            }),
        );

        let entries = read(&text, &quoting("package-lock.json")).unwrap();

        assert_eq!(
            names(&entries),
            ["bare@1.0.0", "plain@3.0.0", "private@2.0.0"]
        );
    }

    #[test]
    fn an_alias_is_taken_under_its_real_name_and_a_scoped_name_keeps_its_scope() {
        let text = lock(
            3,
            json!({
                "node_modules/my-alias": {"name": "left-pad", "version": "1.3.0"},
                "node_modules/@types/node": registry("20.1.0")
            }),
        );

        let entries = read(&text, &quoting("package-lock.json")).unwrap();

        assert_eq!(names(&entries), ["@types/node@20.1.0", "left-pad@1.3.0"]);
    }

    #[test]
    fn a_taken_entry_with_no_version_is_refused() {
        let text = lock(3, json!({"node_modules/left-pad": {}}));

        let error = read(&text, &quoting("package-lock.json")).unwrap_err();

        assert_eq!(
            error,
            "package-lock.json: \"left-pad\": the entry has no version"
        );
    }

    #[test]
    fn a_bad_name_in_a_key_is_refused_with_its_control_characters_as_spaces() {
        let text = lock(
            3,
            json!({"node_modules/bad\u{1b}na\u{202e}me": registry("1.0.0")}),
        );

        let error = read(&text, &quoting("package-lock.json")).unwrap_err();

        assert_eq!(
            error,
            "package-lock.json: \"bad na me\": the name holds U+001B, which is not allowed"
        );
    }

    #[rstest]
    #[case::with_a_version(json!({"link": true, "version": "1.0.0"}))]
    #[case::with_a_registry_address(
        json!({"link": true, "resolved": "https://registry.npmjs.org/x/-/x-1.0.0.tgz"})
    )]
    fn a_link_with_registry_fields_is_refused(#[case] entry: serde_json::Value) {
        let text = lock(3, json!({"node_modules/x": entry}));

        let error = read(&text, &quoting("package-lock.json")).unwrap_err();

        assert_eq!(
            error,
            "package-lock.json: \"x\": link is set beside a version or a registry address"
        );
    }

    #[test]
    fn an_array_nested_100_000_levels_under_an_unknown_field_still_reads() {
        let depth = 100_000;
        let text = format!(
            "{{\"lockfileVersion\": 3, \"unknown\": {}{}, \"packages\": {{\"node_modules/left-pad\": {{\"version\": \"1.3.0\"}}}}}}",
            "[".repeat(depth),
            "]".repeat(depth)
        );

        let entries = read(&text, &quoting("package-lock.json")).unwrap();

        assert_eq!(names(&entries), ["left-pad@1.3.0"]);
    }
}
