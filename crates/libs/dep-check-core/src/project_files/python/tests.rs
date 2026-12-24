use super::*;
use crate::project_files::testing::{names, quoting, silent};
use rstest::rstest;

const PYPI: &str = "https://pypi.org/simple";

fn uv_package(name: &str, version: Option<&str>, source: &str) -> String {
    let version = version.map_or(String::new(), |version| {
        format!("version = \"{version}\"\n")
    });
    format!("[[package]]\nname = \"{name}\"\n{version}source = {source}\n\n")
}

fn uv_lock(packages: &[String]) -> String {
    format!(
        "version = 1\nrequires-python = \">=3.12\"\n\n{}",
        packages.concat()
    )
}

#[test]
fn uv_registries_at_an_http_address_are_taken_at_their_exact_versions() {
    let text = uv_lock(&[
        uv_package(
            "requests",
            Some("2.32.3"),
            &format!("{{ registry = \"{PYPI}\" }}"),
        ),
        uv_package(
            "internal-lib",
            Some("1.0.0"),
            "{ registry = \"https://pypi.example.com/simple\" }",
        ),
    ]);

    let entries = read_uv_lock(&text, &quoting("uv.lock")).unwrap();

    assert_eq!(names(&entries), ["requests@2.32.3", "internal-lib@1.0.0"]);
    assert_eq!((entries.skipped, entries.not_checked), (0, 0));
}

#[rstest]
#[case::editable("{ editable = \".\" }")]
#[case::virtual_root("{ virtual = \".\" }")]
#[case::directory("{ directory = \"packages/a\" }")]
fn uv_packages_that_are_the_project_s_own_code_are_skipped(#[case] source: &str) {
    let text = uv_lock(&[uv_package("app", Some("0.1.0"), source)]);

    let entries = read_uv_lock(&text, &quoting("uv.lock")).unwrap();

    assert!(entries.packages.is_empty());
    assert_eq!((entries.skipped, entries.not_checked), (1, 0));
}

#[rstest]
#[case::path_registry("{ registry = \"../wheels\" }")]
#[case::git("{ git = \"https://github.com/example/x?rev=abc#abc\" }")]
#[case::url("{ url = \"https://example.com/x-1.0.0.tar.gz\" }")]
#[case::path("{ path = \"vendor/x-1.0.0.whl\" }")]
#[case::unknown_table("{ mystery = \"somewhere\" }")]
fn uv_packages_from_elsewhere_are_not_checked(#[case] source: &str) {
    let text = uv_lock(&[uv_package("x", Some("1.0.0"), source)]);

    let entries = read_uv_lock(&text, &quoting("uv.lock")).unwrap();

    assert!(entries.packages.is_empty());
    assert_eq!((entries.skipped, entries.not_checked), (0, 1));
}

#[test]
fn a_uv_package_with_no_source_is_not_checked() {
    let text = "version = 1\n\n[[package]]\nname = \"x\"\nversion = \"1.0.0\"\n";

    let entries = read_uv_lock(text, &quoting("uv.lock")).unwrap();

    assert_eq!((entries.skipped, entries.not_checked), (0, 1));
}

#[rstest]
#[case::version_2("version = 2\n", "uv.lock: uv.lock version 2 is not known")]
#[case::no_version("revision = 3\n", "uv.lock: uv.lock version is missing")]
fn a_uv_lock_of_another_version_is_refused(#[case] text: &str, #[case] line: &str) {
    let error = read_uv_lock(text, &quoting("uv.lock")).unwrap_err();

    assert_eq!(error, line);
}

#[test]
fn a_taken_uv_package_with_no_version_is_refused() {
    let text = uv_lock(&[uv_package(
        "requests",
        None,
        &format!("{{ registry = \"{PYPI}\" }}"),
    )]);

    let error = read_uv_lock(&text, &quoting("uv.lock")).unwrap_err();

    assert_eq!(error, "uv.lock: \"requests\": the package has no version");
}

#[test]
fn a_uv_source_with_a_registry_and_git_is_refused() {
    let text = uv_lock(&[uv_package(
        "requests",
        Some("2.32.3"),
        &format!("{{ registry = \"{PYPI}\", git = \"https://github.com/example/x\" }}"),
    )]);

    let error = read_uv_lock(&text, &quoting("uv.lock")).unwrap_err();

    assert_eq!(
        error,
        "uv.lock: \"requests\": the source holds more than one kind"
    );
}

#[test]
fn malformed_uv_toml_is_refused_with_its_line() {
    let error = read_uv_lock("version = 1\n[[package]\n", &quoting("uv.lock")).unwrap_err();

    assert!(error.starts_with("uv.lock: line 2: "), "{error}");
}

#[test]
fn a_bad_uv_name_is_refused_naming_the_entry() {
    let text = uv_lock(&[uv_package(
        "bad/name",
        Some("1.0.0"),
        &format!("{{ registry = \"{PYPI}\" }}"),
    )]);

    let error = read_uv_lock(&text, &quoting("uv.lock")).unwrap_err();

    assert_eq!(
        error,
        "uv.lock: \"bad/name\": the name holds '/', which is not allowed"
    );
}

fn package(name: &str, version: Option<&str>) -> Requirement {
    Requirement::Package {
        name: name.to_owned(),
        version: version.map(str::to_owned),
    }
}

#[rstest]
#[case::equal("requests==2.32.3", Some("2.32.3"))]
#[case::equal_with_spaces("requests == 2.32.3", Some("2.32.3"))]
#[case::exact_equal("requests===2.32.3", Some("2.32.3"))]
#[case::equal_star("requests==2.*", None)]
#[case::minimum("requests>=2.0", None)]
#[case::two_clauses("requests>=2.0,<3", None)]
#[case::two_equal_clauses("requests==2.0,==2.0", None)]
#[case::variable("requests==${REQUESTS_VERSION}", None)]
#[case::unparseable("requests>=banana!", None)]
#[case::compatible("requests~=2.32", None)]
#[case::bare("requests", None)]
#[case::extras("requests[socks,security]==2.32.3", Some("2.32.3"))]
#[case::extras_spaced("requests [socks] >= 2.0", None)]
#[case::parentheses("requests (==2.32.3)", Some("2.32.3"))]
#[case::parentheses_range("requests (>=2.0, <3)", None)]
#[case::marker_with_a_url(
    "requests==2.32.3 ; extra == \"https://example.com/a\"",
    Some("2.32.3")
)]
#[case::hash_option("requests==2.32.3 --hash=sha256:abc123", Some("2.32.3"))]
fn a_requirement_is_taken_with_the_version_it_pins(
    #[case] text: &str,
    #[case] version: Option<&str>,
) {
    let requirement = parse_requirement(text).unwrap();

    assert_eq!(requirement, package("requests", version));
}

#[rstest]
#[case::relative_path("./vendor/x-1.0.0.whl")]
#[case::parent_path("../x")]
#[case::home_path("~/src/x")]
#[case::archive("vendor/x-1.0.0.tar.gz")]
#[case::windows_path("vendor\\x-1.0.0.whl")]
#[case::url("https://example.com/x-1.0.0.tar.gz")]
#[case::git_url("git+https://github.com/example/x.git@main")]
#[case::direct_reference("x @ https://example.com/x-1.0.0.tar.gz")]
#[case::direct_reference_tight("x@https://example.com/x-1.0.0.tar.gz")]
#[case::direct_reference_with_extras("x[extra] @ file:///srv/x")]
fn a_path_a_url_and_a_direct_reference_are_not_checked(#[case] text: &str) {
    assert_eq!(parse_requirement(text), Ok(Requirement::NotChecked));
}

#[rstest]
#[case::two_words("bad name")]
#[case::no_name("==1.0")]
#[case::open_extras("requests[socks")]
#[case::open_parenthesis("requests (>=2.0")]
#[case::only_a_marker("; python_version < \"3.9\"")]
fn text_that_is_not_a_requirement_is_refused(#[case] text: &str) {
    assert_eq!(parse_requirement(text), Err(NOT_A_REQUIREMENT.to_owned()));
}

#[rstest]
#[case::requirements_file("-r other.txt", Requirement::NotChecked)]
#[case::requirements_file_tight("-rother.txt", Requirement::NotChecked)]
#[case::requirements_file_long("--requirement=other.txt", Requirement::NotChecked)]
#[case::editable_here("-e .", Requirement::Skipped)]
#[case::editable_folder("--editable ./packages/a", Requirement::Skipped)]
#[case::editable_absolute("-e /srv/app", Requirement::Skipped)]
#[case::editable_home("-e ~/src/app", Requirement::Skipped)]
#[case::editable_drive("-e C:\\src\\app", Requirement::Skipped)]
#[case::editable_git(
    "-e git+https://github.com/example/x.git#egg=x",
    Requirement::NotChecked
)]
#[case::hash("--hash=sha256:abc123", Requirement::Ignored)]
#[case::index_url("--index-url https://pypi.example.com/simple", Requirement::Ignored)]
#[case::constraints("-c constraints.txt", Requirement::Ignored)]
#[case::comment("# a comment", Requirement::Ignored)]
#[case::blank("   ", Requirement::Ignored)]
fn an_option_line_names_no_package(#[case] line: &str, #[case] expected: Requirement) {
    assert_eq!(parse_line(line), Ok(expected));
}

#[test]
fn a_requirements_file_reads_comments_continuations_and_options() {
    let text = "\
# pinned for the release
--index-url https://pypi.example.com/simple
requests==2.32.3  # the HTTP client
urllib3>=2.0 \\
    --hash=sha256:abc123 \\
    --hash=sha256:def456
-r dev.txt
-e .
-e git+https://github.com/example/x.git#egg=x
./vendor/local-1.0.0.whl
flask[async]==3.1.0 ; python_version >= \"3.9\"
";

    let entries = read_requirements(text, &quoting("requirements.txt")).unwrap();

    assert_eq!(
        names(&entries),
        ["requests@2.32.3", "urllib3", "flask@3.1.0"]
    );
    assert_eq!((entries.skipped, entries.not_checked), (1, 3));
}

#[test]
fn a_comment_line_ending_in_a_backslash_does_not_swallow_the_next_line() {
    let text = "# see the notes \\\nrequests==2.32.3\n";

    let entries = read_requirements(text, &quoting("requirements.txt")).unwrap();

    assert_eq!(names(&entries), ["requests@2.32.3"]);
}

#[test]
fn a_bad_requirement_name_is_refused_with_its_line_number() {
    let text = "requests==2.32.3\n\n_private==1.0\n";

    let error = read_requirements(text, &quoting("requirements.txt")).unwrap_err();

    assert_eq!(
        error,
        "requirements.txt: line 3: the name must start with a letter or a digit"
    );
}

#[test]
fn a_line_that_is_not_a_requirement_is_refused_at_the_line_it_starts_on() {
    let text = "requests==2.32.3\nbad \\\n  name\n";

    let error = read_requirements(text, &quoting("requirements.txt")).unwrap_err();

    assert_eq!(
        error,
        format!("requirements.txt: line 2: {NOT_A_REQUIREMENT}")
    );
}

#[test]
fn pyproject_reads_its_three_tables() {
    let text = r#"
[project]
name = "My.App"
dependencies = ["requests==2.32.3", "click>=8"]

[project.optional-dependencies]
docs = ["sphinx==8.1.3"]
all = ["my-app[docs]"]

[dependency-groups]
test = ["pytest==8.3.4", { include-group = "lint" }]
lint = ["ruff"]
"#;

    let entries = read_pyproject(text, &quoting("pyproject.toml")).unwrap();

    assert_eq!(
        names(&entries),
        [
            "requests@2.32.3",
            "click",
            "sphinx@8.1.3",
            "ruff",
            "pytest@8.3.4"
        ]
    );
    assert_eq!((entries.skipped, entries.not_checked), (2, 0));
}

#[test]
fn a_pyproject_direct_reference_is_not_checked() {
    let text = "[project]\ndependencies = [\"x @ git+https://github.com/example/x\"]\n";

    let entries = read_pyproject(text, &quoting("pyproject.toml")).unwrap();

    assert_eq!((entries.packages.len(), entries.not_checked), (0, 1));
}

#[test]
fn a_pyproject_with_none_of_the_tables_gives_no_packages() {
    let text = "[build-system]\nrequires = [\"hatchling\"]\n\n[tool.ruff]\nline-length = 100\n";

    let entries = read_pyproject(text, &quoting("pyproject.toml")).unwrap();

    assert!(entries.packages.is_empty());
    assert_eq!((entries.skipped, entries.not_checked), (0, 0));
}

#[test]
fn malformed_pyproject_toml_is_refused_with_its_line() {
    let error = read_pyproject("[project]\nname = \n", &quoting("pyproject.toml")).unwrap_err();

    assert!(error.starts_with("pyproject.toml: line 2: "), "{error}");
}

#[test]
fn a_bad_pyproject_name_is_refused_quoting_the_requirement() {
    let text = "[project]\ndependencies = [\"requests==2.32.3\", \"_private>=1\"]\n";

    let error = read_pyproject(text, &quoting("pyproject.toml")).unwrap_err();

    assert_eq!(
        error,
        "pyproject.toml: \"_private>=1\": the name must start with a letter or a digit"
    );
}

#[test]
fn a_pyproject_refusal_that_may_not_quote_names_the_entry_by_its_position() {
    let text = "[project]\ndependencies = [\"requests==2.32.3\", \"MARKER words\"]\n";

    let error = read_pyproject(text, &silent("pyproject.toml")).unwrap_err();

    assert_eq!(error, "pyproject.toml: entry 2: the entry is not valid");
}

#[test]
fn an_unknown_uv_lock_version_is_not_shown_when_the_file_may_not_be_quoted() {
    let error = read_uv_lock("version = 48151\n", &silent("uv.lock")).unwrap_err();

    assert_eq!(error, "uv.lock: uv.lock version is not known");
}

#[test]
fn a_refused_requirements_line_shows_no_character_of_it_when_the_file_may_not_be_quoted() {
    let quoted = read_requirements("ok==1.0\nbad%name==1.0\n", &quoting("requirements.txt"));
    let silent = read_requirements("ok==1.0\nbad%name==1.0\n", &silent("requirements.txt"));

    assert!(
        quoted
            .unwrap_err()
            .starts_with("requirements.txt: line 2: ")
    );
    assert_eq!(
        silent.unwrap_err(),
        "requirements.txt: line 2: the entry is not valid"
    );
}
