use super::project::NO_FILES;
use super::*;
use std::path::Path;

const CRATES_IO: &str = "registry+https://github.com/rust-lang/crates.io-index";

fn cargo_lock(packages: &[(&str, &str, &str)]) -> String {
    packages
        .iter()
        .map(|(name, version, source)| {
            format!(
                "[[package]]\nname = \"{name}\"\nversion = \"{version}\"\nsource = \"{source}\"\n\n"
            )
        })
        .collect()
}

fn npm_lock(name: &str, version: &str) -> String {
    json!({
        "lockfileVersion": 3,
        "packages": {format!("node_modules/{name}"): {"version": version}}
    })
    .to_string()
}

fn write(root: &Path, name: &str, text: &str) {
    let path = root.join(name);
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(path, text).unwrap();
}

fn file_args(format: Format, path: &str) -> DepCheckArgs {
    DepCheckArgs {
        input: Input::File(PathBuf::from(path)),
        format,
    }
}

fn all_args(format: Format) -> DepCheckArgs {
    DepCheckArgs {
        input: Input::All {
            follow_links: false,
        },
        format,
    }
}

/// Runs over the files under `root`, with OSV.dev and deps.dev at the given bases.
async fn run_in(
    root: &Path,
    args: DepCheckArgs,
    osv: url::Url,
    deps_dev: url::Url,
) -> (Result<RunEnd>, String) {
    let state = tempfile::tempdir().unwrap();
    let mut stdout = Vec::new();
    let end = run(
        args,
        Deps {
            root: root.to_owned(),
            ..deps(UnreadStdin, &mut stdout, checker(osv, deps_dev, &state))
        },
    )
    .await;
    (end, String::from_utf8(stdout).unwrap())
}

#[tokio::test]
async fn a_clean_file_ends_clean_under_its_file_line_and_stdin_is_not_read() {
    let root = tempfile::tempdir().unwrap();
    write(
        root.path(),
        "Cargo.lock",
        &cargo_lock(&[("serde", "1.0.215", CRATES_IO)]),
    );
    let server = osv_answering(json!([{}]));

    let (end, text) = run_in(
        root.path(),
        file_args(Format::Text, "Cargo.lock"),
        server.base(),
        closed_port(),
    )
    .await;

    assert_eq!(end.unwrap(), RunEnd::Reported(ExitCode::Clean));
    assert!(
        text.starts_with("Cargo.lock: 1 package\ndep-check 1.0.0  Cargo  1 package: 1 clean\n"),
        "{text}"
    );
    let queries = server.received_at(QUERYBATCH)[0].json()["queries"].clone();
    assert_eq!(queries[0]["package"]["name"], "serde");
    assert_eq!(queries[0]["version"], "1.0.215");
}

#[tokio::test]
async fn json_wraps_the_reports_with_the_files_and_the_outcome() {
    let root = tempfile::tempdir().unwrap();
    write(
        root.path(),
        "Cargo.lock",
        &format!(
            "{}[[package]]\nname = \"app\"\nversion = \"0.1.0\"\n",
            cargo_lock(&[
                ("serde", "1.0.215", CRATES_IO),
                (
                    "forked",
                    "0.1.0",
                    "git+https://github.com/example/forked#abc"
                ),
            ])
        ),
    );
    let server = osv_answering(json!([{}]));

    let (end, text) = run_in(
        root.path(),
        file_args(Format::Json, "Cargo.lock"),
        server.base(),
        closed_port(),
    )
    .await;

    assert_eq!(end.unwrap(), RunEnd::Reported(ExitCode::Incomplete));
    assert!(text.ends_with("}\n"));
    let document: serde_json::Value = serde_json::from_str(&text).unwrap();
    assert_eq!(document["kind"], "project_files");
    assert_eq!(document["tool"], crate::cli_utils::TOOL);
    assert_eq!(document["outcome"], "incomplete");
    assert_eq!(
        document["files"],
        json!([{
            "path": "Cargo.lock",
            "ecosystem": "cargo",
            "packages": 1,
            "unpinned": 0,
            "skipped": 1,
            "not_checked": 1,
            "versions_from": null
        }])
    );
    assert_eq!(document["passed_over"], json!([]));
    assert_eq!(document["unreadable"], json!([]));
    assert_eq!(document["reports"].as_array().unwrap().len(), 1);
    assert_eq!(document["reports"][0]["ecosystem"], "cargo");
    assert_eq!(document["reports"][0]["outcome"], "clean");
    assert_eq!(document["reports"][0]["packages"][0]["name"], "serde");
}

#[tokio::test]
async fn two_ecosystems_give_two_reports_and_one_finding_ends_vulnerable() {
    let root = tempfile::tempdir().unwrap();
    write(
        root.path(),
        "Cargo.lock",
        &cargo_lock(&[("serde", "1.0.215", CRATES_IO)]),
    );
    write(
        root.path(),
        "web/package-lock.json",
        &npm_lock("left-pad", "1.3.0"),
    );
    let server = MockServer::start();
    server.route(
        "POST",
        QUERYBATCH,
        Reply::json(200, &json!({"results": [{}]})),
    );
    server.route(
        "POST",
        QUERYBATCH,
        Reply::json(200, &json!({"results": [{"vulns": [{"id": "GHSA-1"}]}]})),
    );
    server.route(
        "GET",
        "/v1/vulns/GHSA-1",
        Reply::json(200, &json!({"id": "GHSA-1"})),
    );

    let (end, text) = run_in(
        root.path(),
        all_args(Format::Json),
        server.base(),
        closed_port(),
    )
    .await;

    assert_eq!(end.unwrap(), RunEnd::Reported(ExitCode::Vulnerable));
    let document: serde_json::Value = serde_json::from_str(&text).unwrap();
    assert_eq!(document["outcome"], "vulnerable");
    let ecosystems: Vec<&str> = document["reports"]
        .as_array()
        .unwrap()
        .iter()
        .map(|report| report["ecosystem"].as_str().unwrap())
        .collect();
    assert_eq!(ecosystems, ["cargo", "npm"]);
    assert_eq!(document["reports"][0]["outcome"], "clean");
    assert_eq!(document["reports"][1]["outcome"], "vulnerable");
    assert_eq!(document["files"].as_array().unwrap().len(), 2);
}

#[tokio::test]
async fn the_text_lists_each_ecosystem_s_files_above_its_report() {
    let root = tempfile::tempdir().unwrap();
    write(
        root.path(),
        "Cargo.lock",
        &cargo_lock(&[("serde", "1.0.215", CRATES_IO)]),
    );
    write(root.path(), "api/pyproject.toml", "[tool.ruff]\n");
    write(
        root.path(),
        "web/package-lock.json",
        &npm_lock("left-pad", "1.3.0"),
    );
    let server = osv_answering(json!([{}]));

    let (end, text) = run_in(
        root.path(),
        all_args(Format::Text),
        server.base(),
        closed_port(),
    )
    .await;

    assert_eq!(end.unwrap(), RunEnd::Reported(ExitCode::Clean));
    let blocks: Vec<&str> = text.split("\n\n").collect();
    assert!(
        blocks[0].starts_with("Cargo.lock: 1 package\ndep-check 1.0.0  Cargo  1 package: 1 clean"),
        "{text}"
    );
    let python = blocks
        .iter()
        .position(|block| block.ends_with("pyproject.toml: 0 packages"))
        .unwrap();
    let npm = blocks
        .iter()
        .position(|block| block.contains("package-lock.json: 1 package\ndep-check 1.0.0  npm"))
        .unwrap();
    assert!(python < npm, "{text}");
}

#[tokio::test]
async fn every_package_unanswered_fails_the_run_and_writes_nothing() {
    let root = tempfile::tempdir().unwrap();
    write(
        root.path(),
        "Cargo.lock",
        &cargo_lock(&[("serde", "1.0.215", CRATES_IO)]),
    );
    write(
        root.path(),
        "package-lock.json",
        &npm_lock("left-pad", "1.3.0"),
    );

    let (end, text) = run_in(
        root.path(),
        all_args(Format::Text),
        closed_port(),
        closed_port(),
    )
    .await;

    let error = format!("{:#}", end.unwrap_err());
    assert!(
        error.starts_with("no source answered: OSV.dev could not be reached"),
        "{error}"
    );
    assert_eq!(error.matches("OSV.dev could not be reached").count(), 2);
    assert!(text.is_empty());
}

#[tokio::test]
async fn a_refused_file_ends_refused_and_nothing_is_sent() {
    let root = tempfile::tempdir().unwrap();
    write(
        root.path(),
        "Cargo.lock",
        &cargo_lock(&[("serde", "1.0.215", CRATES_IO)]),
    );
    write(
        root.path(),
        "web/package-lock.json",
        "{\"lockfileVersion\": 1}",
    );
    let server = osv_answering(json!([{}]));

    let (end, text) = run_in(
        root.path(),
        all_args(Format::Text),
        server.base(),
        server.base(),
    )
    .await;

    let RunEnd::Refused(line) = end.unwrap() else {
        panic!("not refused");
    };
    assert!(
        line.ends_with(
            "package-lock.json: lockfileVersion 1 is not read; npm 7 or later rewrites it"
        ),
        "{line}"
    );
    assert!(server.received().is_empty());
    assert!(text.is_empty());
}

#[tokio::test]
async fn a_file_with_an_unknown_name_ends_refused_and_nothing_is_sent() {
    let root = tempfile::tempdir().unwrap();
    write(root.path(), "yarn.lock", "");
    let server = osv_answering(json!([{}]));

    let (end, _) = run_in(
        root.path(),
        file_args(Format::Text, "yarn.lock"),
        server.base(),
        server.base(),
    )
    .await;

    let RunEnd::Refused(line) = end.unwrap() else {
        panic!("not refused");
    };
    assert!(
        line.starts_with("yarn.lock: not a lock or project file dep-check reads"),
        "{line}"
    );
    assert!(server.received().is_empty());
}

#[tokio::test]
async fn a_not_checked_entry_beside_clean_packages_ends_incomplete() {
    let root = tempfile::tempdir().unwrap();
    write(
        root.path(),
        "Cargo.lock",
        &cargo_lock(&[
            ("serde", "1.0.215", CRATES_IO),
            (
                "forked",
                "0.1.0",
                "git+https://github.com/example/forked#abc",
            ),
        ]),
    );
    let server = osv_answering(json!([{}]));

    let (end, text) = run_in(
        root.path(),
        file_args(Format::Text, "Cargo.lock"),
        server.base(),
        closed_port(),
    )
    .await;

    assert_eq!(end.unwrap(), RunEnd::Reported(ExitCode::Incomplete));
    assert!(
        text.starts_with("Cargo.lock: 1 package, 1 not checked\n"),
        "{text}"
    );
}

#[tokio::test]
async fn an_unreadable_entry_beside_clean_packages_ends_incomplete_and_is_named() {
    let root = tempfile::tempdir().unwrap();
    write(
        root.path(),
        "Cargo.lock",
        &cargo_lock(&[("serde", "1.0.215", CRATES_IO)]),
    );
    std::fs::create_dir_all(root.path().join("vendor").join("package-lock.json")).unwrap();
    let server = osv_answering(json!([{}]));

    let (end, text) = run_in(
        root.path(),
        all_args(Format::Text),
        server.base(),
        closed_port(),
    )
    .await;

    assert_eq!(end.unwrap(), RunEnd::Reported(ExitCode::Incomplete));
    let first = text.lines().next().unwrap();
    assert!(first.starts_with("vendor"), "{text}");
    assert!(
        first.ends_with("package-lock.json: could not be read (not a regular file)"),
        "{text}"
    );
}

#[tokio::test]
async fn a_passed_over_python_file_is_named_and_listed_in_the_json() {
    let root = tempfile::tempdir().unwrap();
    write(root.path(), "requirements.txt", "requests==2.32.3\n");
    write(
        root.path(),
        "pyproject.toml",
        "[project]\ndependencies = [\"flask\"]\n",
    );
    let server = osv_answering(json!([{}]));

    let (text_end, text) = run_in(
        root.path(),
        all_args(Format::Text),
        server.base(),
        closed_port(),
    )
    .await;
    let (_, json_text) = run_in(
        root.path(),
        all_args(Format::Json),
        server.base(),
        closed_port(),
    )
    .await;

    assert_eq!(text_end.unwrap(), RunEnd::Reported(ExitCode::Clean));
    assert!(
        text.starts_with(
            "pyproject.toml: not read, requirements.txt is read in this folder\n\nrequirements.txt: 1 package\n"
        ),
        "{text}"
    );
    let document: serde_json::Value = serde_json::from_str(&json_text).unwrap();
    assert_eq!(
        document["passed_over"],
        json!([{"path": "pyproject.toml", "read": "requirements.txt"}])
    );
}

#[tokio::test]
async fn a_folder_with_no_lock_or_project_file_ends_refused() {
    let root = tempfile::tempdir().unwrap();
    write(root.path(), "src/main.rs", "fn main() {}\n");
    let server = MockServer::start();

    let (end, _) = run_in(
        root.path(),
        all_args(Format::Text),
        server.base(),
        server.base(),
    )
    .await;

    assert_eq!(end.unwrap(), RunEnd::Refused(NO_FILES.to_owned()));
    assert!(server.received().is_empty());
}

#[tokio::test]
async fn files_that_give_no_package_end_refused_with_their_counts() {
    let root = tempfile::tempdir().unwrap();
    write(
        root.path(),
        "Cargo.lock",
        &cargo_lock(&[(
            "forked",
            "0.1.0",
            "git+https://github.com/example/forked#abc",
        )]),
    );
    let server = MockServer::start();

    let (end, _) = run_in(
        root.path(),
        all_args(Format::Text),
        server.base(),
        server.base(),
    )
    .await;

    assert_eq!(
        end.unwrap(),
        RunEnd::Refused(
            "no packages to check: the files hold 0 skipped and 1 not checked".to_owned()
        )
    );
    assert!(server.received().is_empty());
}

#[tokio::test]
async fn a_csproj_line_names_its_central_versions_file() {
    let root = tempfile::tempdir().unwrap();
    write(
        root.path(),
        "Directory.Packages.props",
        "<Project><ItemGroup><PackageVersion Include=\"Serilog\" Version=\"4.2.0\" /></ItemGroup></Project>",
    );
    write(
        root.path(),
        "App.csproj",
        "<Project><ItemGroup><PackageReference Include=\"Serilog\" /><PackageReference Include=\"Dapper\" Version=\"[2.0,3.0)\" /></ItemGroup></Project>",
    );
    let server = MockServer::start();
    server.route(
        "GET",
        "/v3/systems/nuget/packages/Dapper",
        Reply::json(
            200,
            &json!({"versions": [{"versionKey": {"version": "2.1.35"}, "isDefault": true}]}),
        ),
    );
    server.route(
        "GET",
        "/v3/systems/nuget/packages/Dapper/versions/2.1.35",
        Reply::json(200, &json!({})),
    );
    server.route(
        "GET",
        "/v3/systems/nuget/packages/Serilog/versions/4.2.0",
        Reply::json(200, &json!({})),
    );
    server.route(
        "POST",
        QUERYBATCH,
        Reply::json(200, &json!({"results": [{}, {}]})),
    );

    let (end, text) = run_in(
        root.path(),
        file_args(Format::Text, "App.csproj"),
        server.base(),
        server.base(),
    )
    .await;

    assert_eq!(end.unwrap(), RunEnd::Reported(ExitCode::Clean));
    assert!(
        text.starts_with(
            "App.csproj: 2 packages (1 without a pinned version), versions from Directory.Packages.props\n"
        ),
        "{text}"
    );
}

const APP_WITH_SERILOG: &str =
    "<Project><ItemGroup><PackageReference Include=\"Serilog\" /></ItemGroup></Project>";

fn central_versions(items: &str) -> String {
    format!("<Project><ItemGroup>{items}</ItemGroup></Project>")
}

#[tokio::test]
async fn a_finding_in_the_second_central_version_of_a_csproj_ends_vulnerable() {
    let root = tempfile::tempdir().unwrap();
    write(root.path(), "App.csproj", APP_WITH_SERILOG);
    write(
        root.path(),
        "Directory.Packages.props",
        &central_versions(
            "<PackageVersion Include=\"Serilog\" Version=\"4.2.0\" Condition=\"'$(TargetFramework)' == 'net8.0'\" />\
             <PackageVersion Include=\"Serilog\" Version=\"3.1.1\" Condition=\"'$(TargetFramework)' == 'net6.0'\" />",
        ),
    );
    let server = osv_answering(json!([{}, {"vulns": [{"id": "GHSA-1"}]}]));
    server.route(
        "GET",
        "/v1/vulns/GHSA-1",
        Reply::json(200, &json!({"id": "GHSA-1"})),
    );

    let (end, _) = run_in(
        root.path(),
        file_args(Format::Text, "App.csproj"),
        server.base(),
        closed_port(),
    )
    .await;

    assert_eq!(end.unwrap(), RunEnd::Reported(ExitCode::Vulnerable));
    let queries = server.received_at(QUERYBATCH)[0].json()["queries"].clone();
    assert_eq!(queries[0]["version"], "4.2.0");
    assert_eq!(queries[1]["version"], "3.1.1");
}

#[tokio::test]
async fn a_finding_in_a_version_item_of_the_project_ends_vulnerable() {
    let root = tempfile::tempdir().unwrap();
    write(
        root.path(),
        "App.csproj",
        "<Project><ItemGroup><PackageReference Include=\"Serilog\" /><PackageVersion Update=\"Serilog\" Version=\"3.1.1\" /></ItemGroup></Project>",
    );
    write(
        root.path(),
        "Directory.Packages.props",
        &central_versions("<PackageVersion Include=\"Serilog\" Version=\"4.2.0\" />"),
    );
    let server = osv_answering(json!([{}, {"vulns": [{"id": "GHSA-1"}]}]));
    server.route(
        "GET",
        "/v1/vulns/GHSA-1",
        Reply::json(200, &json!({"id": "GHSA-1"})),
    );

    let (end, _) = run_in(
        root.path(),
        file_args(Format::Text, "App.csproj"),
        server.base(),
        closed_port(),
    )
    .await;

    assert_eq!(end.unwrap(), RunEnd::Reported(ExitCode::Vulnerable));
    let queries = server.received_at(QUERYBATCH)[0].json()["queries"].clone();
    assert_eq!(queries[0]["version"], "4.2.0");
    assert_eq!(queries[1]["version"], "3.1.1");
}

#[tokio::test]
async fn a_wildcard_update_of_central_versions_ends_incomplete() {
    let root = tempfile::tempdir().unwrap();
    write(root.path(), "App.csproj", APP_WITH_SERILOG);
    write(
        root.path(),
        "Directory.Packages.props",
        &central_versions(
            "<PackageVersion Include=\"Serilog\" Version=\"4.2.0\" /><PackageVersion Update=\"Seri*\" Version=\"3.1.1\" />",
        ),
    );
    let server = osv_answering(json!([{}]));

    let (end, text) = run_in(
        root.path(),
        file_args(Format::Text, "App.csproj"),
        server.base(),
        closed_port(),
    )
    .await;

    assert_eq!(end.unwrap(), RunEnd::Reported(ExitCode::Incomplete));
    assert!(
        text.starts_with(
            "App.csproj: 1 package, 1 not checked, versions from Directory.Packages.props\n"
        ),
        "{text}"
    );
}

fn following_links(format: Format) -> DepCheckArgs {
    DepCheckArgs {
        input: Input::All { follow_links: true },
        format,
    }
}

#[tokio::test]
async fn with_links_followed_a_refused_file_shows_no_text_of_it() {
    let root = tempfile::tempdir().unwrap();
    write(root.path(), "Cargo.lock", "MARKER = [\n");
    let server = MockServer::start();

    let (end, text) = run_in(
        root.path(),
        following_links(Format::Text),
        server.base(),
        server.base(),
    )
    .await;

    assert_eq!(
        end.unwrap(),
        RunEnd::Refused("Cargo.lock: not a valid Cargo.lock file (line 1)".to_owned())
    );
    assert!(text.is_empty());
    assert!(server.received().is_empty());
}

#[tokio::test]
async fn an_unreadable_entry_is_named_when_the_scan_finds_no_file() {
    let root = tempfile::tempdir().unwrap();
    std::fs::create_dir_all(root.path().join("vendor").join("uv.lock")).unwrap();
    let server = MockServer::start();

    let (end, _) = run_in(
        root.path(),
        all_args(Format::Text),
        server.base(),
        server.base(),
    )
    .await;

    let RunEnd::Refused(line) = end.unwrap() else {
        panic!("not refused");
    };
    assert!(line.starts_with(&format!("{NO_FILES}; vendor")), "{line}");
    assert!(
        line.ends_with("uv.lock: could not be read (not a regular file)"),
        "{line}"
    );
    assert!(server.received().is_empty());
}

#[cfg(unix)]
#[tokio::test]
async fn a_linked_folder_s_lock_file_is_read_only_with_links_followed() {
    let outside = tempfile::tempdir().unwrap();
    write(
        outside.path(),
        "Cargo.lock",
        &cargo_lock(&[("serde", "1.0.215", CRATES_IO)]),
    );
    let root = tempfile::tempdir().unwrap();
    std::os::unix::fs::symlink(outside.path(), root.path().join("linked")).unwrap();
    let server = osv_answering(json!([{}]));

    let (without, _) = run_in(
        root.path(),
        all_args(Format::Text),
        server.base(),
        closed_port(),
    )
    .await;
    let sent_without = server.received().len();
    let (with, text) = run_in(
        root.path(),
        following_links(Format::Text),
        server.base(),
        closed_port(),
    )
    .await;

    assert_eq!(
        without.unwrap(),
        RunEnd::Refused(format!(
            "{NO_FILES}; linked: link not followed (--follow-links reads it, for a tree you trust)"
        ))
    );
    assert_eq!(sent_without, 0);
    assert_eq!(with.unwrap(), RunEnd::Reported(ExitCode::Clean));
    assert!(text.starts_with("linked/Cargo.lock: 1 package\n"), "{text}");
}
