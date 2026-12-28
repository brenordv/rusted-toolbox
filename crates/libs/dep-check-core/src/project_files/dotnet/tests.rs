use super::*;
use crate::project_files::testing::{names, quoting, silent, write};
use crate::project_files::{FileRead, read_file};
use rstest::rstest;

const CSPROJ: &str = "App.csproj";

fn project(items: &str) -> String {
    format!(
        "<Project Sdk=\"Microsoft.NET.Sdk\">\n  <ItemGroup>\n{items}\n  </ItemGroup>\n</Project>\n"
    )
}

fn central(items: &str) -> String {
    format!("<Project>\n  <ItemGroup>\n{items}\n  </ItemGroup>\n</Project>\n")
}

fn read_alone(items: &str) -> Entries {
    let dir = tempfile::tempdir().unwrap();
    let path = write(dir.path(), CSPROJ, &project(items));

    let (entries, versions_from) =
        read_csproj(&path, &project(items), &quoting(CSPROJ), Reached::Named).unwrap();

    assert_eq!(versions_from, None);
    entries
}

#[test]
fn a_version_comes_from_the_attribute_the_child_element_or_the_override() {
    let entries = read_alone(
        r#"<PackageReference Include="Serilog" Version="4.2.0" />
<PackageReference Include="Dapper"><Version>2.1.35</Version></PackageReference>
<PackageReference Include="Polly" Version="7.0.0" VersionOverride="8.5.0" />"#,
    );

    assert_eq!(
        names(&entries),
        ["Serilog@4.2.0", "Dapper@2.1.35", "Polly@8.5.0"]
    );
}

#[rstest]
#[case::exact_in_brackets("[4.2.0]", "Serilog@4.2.0")]
#[case::range("[4.0.0,5.0.0)", "Serilog")]
#[case::open_range("(,5.0.0]", "Serilog")]
#[case::floating("4.*", "Serilog")]
#[case::floating_latest("*", "Serilog")]
fn a_version_text_pins_only_a_single_version(#[case] version: &str, #[case] taken: &str) {
    let entries = read_alone(&format!(
        "<PackageReference Include=\"Serilog\" Version=\"{version}\" />"
    ));

    assert_eq!(names(&entries), [taken]);
}

#[test]
fn a_version_written_as_a_property_is_not_checked() {
    let entries =
        read_alone("<PackageReference Include=\"Serilog\" Version=\"$(SerilogVersion)\" />");

    assert!(entries.packages.is_empty());
    assert_eq!((entries.skipped, entries.not_checked), (0, 1));
}

#[test]
fn an_update_item_is_skipped() {
    let entries = read_alone(
        r#"<PackageReference Include="Serilog" Version="4.2.0" />
<PackageReference Update="Serilog" PrivateAssets="all" />"#,
    );

    assert_eq!(names(&entries), ["Serilog@4.2.0"]);
    assert_eq!((entries.skipped, entries.not_checked), (1, 0));
}

#[test]
fn an_update_item_with_a_version_is_taken_beside_the_include() {
    let entries = read_alone(
        r#"<PackageReference Include="Serilog" Version="4.2.0" />
<PackageReference Update="Serilog" Version="4.2.1" />
<PackageReference Update="Dapper"><Version>2.1.35</Version></PackageReference>"#,
    );

    assert_eq!(
        names(&entries),
        ["Serilog@4.2.0", "Serilog@4.2.1", "Dapper@2.1.35"]
    );
    assert_eq!((entries.skipped, entries.not_checked), (0, 0));
}

#[test]
fn an_update_item_whose_version_is_a_property_is_not_checked() {
    let entries = read_alone(
        r#"<PackageReference Include="Serilog" Version="4.2.0" />
<PackageReference Update="Serilog" Version="$(SerilogVersion)" />"#,
    );

    assert_eq!(names(&entries), ["Serilog@4.2.0"]);
    assert_eq!((entries.skipped, entries.not_checked), (0, 1));
}

#[rstest]
#[case::every_item("*")]
#[case::prefix("Microsoft.*")]
#[case::one_character("Serilo?")]
#[case::list("Serilog;Dapper")]
#[case::item_reference("@(PackageVersion)")]
#[case::property("$(Logger)")]
#[case::spaces(" Serilog ")]
fn an_update_item_that_names_no_single_package_is_not_checked(#[case] name: &str) {
    let text = central(&format!(
        r#"<PackageVersion Include="Serilog" Version="4.2.0" />
<PackageVersion Update="{name}" Version="4.2.1" />
<PackageVersion Update="{name}" PrivateAssets="all" />"#
    ));

    let entries = read_props(&text, &quoting(CENTRAL_VERSIONS_FILE)).unwrap();

    assert_eq!(names(&entries), ["Serilog@4.2.0"]);
    assert_eq!((entries.skipped, entries.not_checked), (1, 1));
}

#[rstest]
#[case::two_frameworks(
    r#"<PackageReference Include="Serilog">
<Version Condition="'$(TargetFramework)' == 'net8.0'">4.2.0</Version>
<Version Condition="'$(TargetFramework)' == 'net6.0'">3.1.1</Version>
</PackageReference>"#,
    &["Serilog@4.2.0", "Serilog@3.1.1"]
)]
#[case::override_for_one_framework(
    r#"<PackageReference Include="Serilog" Version="4.2.0">
<VersionOverride Condition="'$(TargetFramework)' == 'net6.0'">3.1.1</VersionOverride>
</PackageReference>"#,
    &["Serilog@3.1.1", "Serilog@4.2.0"]
)]
#[case::attribute_and_child_element(
    r#"<PackageReference Include="Serilog" Version="4.2.0"><Version>3.1.1</Version></PackageReference>"#,
    &["Serilog@4.2.0", "Serilog@3.1.1"]
)]
#[case::blank_override(
    r#"<PackageReference Include="Serilog" VersionOverride="" Version="4.2.0" />"#,
    &["Serilog@4.2.0"]
)]
#[case::names_in_another_case(
    r#"<packagereference Include="Serilog" version="4.2.0" />"#,
    &["Serilog@4.2.0"]
)]
#[case::comment_before_the_version(
    r#"<PackageReference Include="Serilog"><Version><!-- pinned --> 4.2.0</Version></PackageReference>"#,
    &["Serilog@4.2.0"]
)]
fn every_version_an_item_can_have_is_taken(#[case] item: &str, #[case] taken: &[&str]) {
    let entries = read_alone(item);

    assert_eq!(names(&entries), taken);
}

#[test]
fn the_2003_namespace_is_read_like_no_namespace() {
    let text = r#"<?xml version="1.0" encoding="utf-8"?>
<Project ToolsVersion="15.0" xmlns="http://schemas.microsoft.com/developer/msbuild/2003">
  <ItemGroup>
    <PackageReference Include="Serilog"><Version>4.2.0</Version></PackageReference>
  </ItemGroup>
</Project>"#;
    let dir = tempfile::tempdir().unwrap();
    let path = write(dir.path(), CSPROJ, text);

    let (entries, _) = read_csproj(&path, text, &quoting(CSPROJ), Reached::Named).unwrap();

    assert_eq!(names(&entries), ["Serilog@4.2.0"]);
}

#[test]
fn with_no_central_file_a_reference_without_a_version_has_none() {
    let entries = read_alone("<PackageReference Include=\"Serilog\" />");

    assert_eq!(names(&entries), ["Serilog"]);
}

#[test]
fn the_nearest_central_file_gives_the_versions_and_hides_a_farther_one() {
    let dir = tempfile::tempdir().unwrap();
    write(
        dir.path(),
        CENTRAL_VERSIONS_FILE,
        &central("<PackageVersion Include=\"Serilog\" Version=\"1.0.0\" />"),
    );
    write(
        dir.path(),
        "src/Directory.Packages.props",
        &central(
            r#"<PackageVersion Include="serilog" Version="4.2.0" />
<PackageVersion Include="Dapper"><Version>[2.1.35]</Version></PackageVersion>
<PackageVersion Include="Polly" Version="$(PollyVersion)" />"#,
        ),
    );
    let path = write(
        dir.path(),
        "src/App/App.csproj",
        &project(
            r#"<PackageReference Include="Serilog" />
<PackageReference Include="Dapper" />
<PackageReference Include="Polly" />
<PackageReference Include="Unlisted" />
<PackageReference Include="Pinned" Version="9.9.9" />"#,
        ),
    );

    let read = read_file(&path, "src/App/App.csproj", Reached::Named).unwrap();

    let taken: Vec<&str> = read.packages.iter().map(|p| p.input.as_str()).collect();
    assert_eq!(
        taken,
        ["Serilog@4.2.0", "Dapper@2.1.35", "Unlisted", "Pinned@9.9.9"]
    );
    assert_eq!((read.unpinned, read.not_checked), (1, 1));
    assert_eq!(
        read.versions_from,
        Some(shown_path(&Path::new("..").join(CENTRAL_VERSIONS_FILE)))
    );
}

/// The project `items` read beside a central versions file holding `versions`.
fn read_with_central(versions: &str, items: &str) -> FileRead {
    let dir = tempfile::tempdir().unwrap();
    write(dir.path(), CENTRAL_VERSIONS_FILE, &central(versions));
    let path = write(dir.path(), CSPROJ, &project(items));

    read_file(&path, CSPROJ, Reached::Named).unwrap()
}

fn inputs(read: &FileRead) -> Vec<&str> {
    read.packages.iter().map(|p| p.input.as_str()).collect()
}

#[rstest]
#[case::conditional_includes(
    r#"<PackageVersion Include="Serilog" Version="4.2.0" Condition="'$(TargetFramework)' == 'net8.0'" />
<PackageVersion Include="serilog" Version="3.1.1" Condition="'$(TargetFramework)' == 'net6.0'" />"#,
    &["Serilog@4.2.0", "Serilog@3.1.1"]
)]
#[case::update_beside_the_include(
    r#"<PackageVersion Include="Serilog" Version="4.2.0" />
<PackageVersion Update="Serilog" Version="3.1.1" />"#,
    &["Serilog@4.2.0", "Serilog@3.1.1"]
)]
#[case::update_of_an_imported_version(
    r#"<PackageVersion Update="Serilog" Version="3.1.1" />"#,
    &["Serilog@3.1.1"]
)]
fn every_central_version_of_a_reference_is_taken(#[case] versions: &str, #[case] taken: &[&str]) {
    let read = read_with_central(versions, r#"<PackageReference Include="Serilog" />"#);

    assert_eq!(inputs(&read), taken);
    assert_eq!((read.unpinned, read.skipped, read.not_checked), (0, 0, 0));
}

#[test]
fn a_reference_given_twice_takes_its_central_versions_once() {
    let read = read_with_central(
        r#"<PackageVersion Include="Serilog" Version="4.2.0" />
<PackageVersion Include="Serilog" Version="$(SerilogVersion)" />"#,
        r#"<PackageReference Include="Serilog" />
<PackageReference Include="serilog" />"#,
    );

    assert_eq!(inputs(&read), ["Serilog@4.2.0"]);
    assert_eq!((read.unpinned, read.not_checked), (0, 1));
}

#[rstest]
#[case::wildcard_update(r#"<PackageVersion Update="Seri*" Version="3.1.1" />"#)]
#[case::list(r#"<PackageVersion Include="Dapper;Polly" Version="3.1.1" />"#)]
fn a_central_version_for_no_single_package_leaves_the_project_with_one_not_checked(
    #[case] item: &str,
) {
    let versions = format!("<PackageVersion Include=\"Serilog\" Version=\"4.2.0\" />\n{item}");

    let read = read_with_central(&versions, r#"<PackageReference Include="Serilog" />"#);

    assert_eq!(inputs(&read), ["Serilog@4.2.0"]);
    assert_eq!((read.unpinned, read.not_checked), (0, 1));
}

const SERILOG_REFERENCE: &str = r#"<PackageReference Include="Serilog" />"#;
const CENTRAL_SERILOG: &str = r#"<PackageVersion Include="Serilog" Version="4.2.0" />"#;

#[rstest]
#[case::update(r#"<PackageVersion Update="Serilog" Version="3.1.1" />"#)]
#[case::include_in_another_case(r#"<PackageVersion Include="serilog" Version="3.1.1" />"#)]
#[case::child_element(
    r#"<PackageVersion Update="Serilog"><Version>[3.1.1]</Version></PackageVersion>"#
)]
#[case::condition(
    r#"<PackageVersion Update="Serilog" Version="3.1.1" Condition="'$(TargetFramework)' == 'net6.0'" />"#
)]
fn a_version_item_of_the_project_is_taken_beside_the_central_version(#[case] item: &str) {
    let read = read_with_central(CENTRAL_SERILOG, &format!("{SERILOG_REFERENCE}\n{item}"));

    assert_eq!(inputs(&read), ["Serilog@4.2.0", "Serilog@3.1.1"]);
    assert_eq!((read.unpinned, read.skipped, read.not_checked), (0, 0, 0));
    assert_eq!(read.versions_from.as_deref(), Some(CENTRAL_VERSIONS_FILE));
}

#[test]
fn a_version_item_of_the_project_gives_the_version_without_a_central_file() {
    let entries = read_alone(&format!(
        "{SERILOG_REFERENCE}\n<PackageVersion Include=\"Serilog\" Version=\"3.1.1\" />"
    ));

    assert_eq!(names(&entries), ["Serilog@3.1.1"]);
}

#[rstest]
#[case::wildcard_update(r#"<PackageVersion Update="Seri*" Version="3.1.1" />"#)]
#[case::wildcard_include(r#"<PackageVersion Include="Seri*" Version="3.1.1" />"#)]
#[case::list_update(r#"<PackageVersion Update="Serilog;Dapper" Version="3.1.1" />"#)]
#[case::list_include(r#"<PackageVersion Include="Dapper;Polly" Version="3.1.1" />"#)]
#[case::property(r#"<PackageVersion Update="Serilog" Version="$(SerilogVersion)" />"#)]
fn a_version_item_of_the_project_that_cannot_be_read_is_one_not_checked(#[case] item: &str) {
    let read = read_with_central(CENTRAL_SERILOG, &format!("{SERILOG_REFERENCE}\n{item}"));

    assert_eq!(inputs(&read), ["Serilog@4.2.0"]);
    assert_eq!((read.unpinned, read.not_checked), (0, 1));
}

#[test]
fn a_version_item_for_a_package_that_the_project_does_not_reference_is_taken() {
    let entries = read_alone(
        r#"<PackageReference Include="Polly" Version="8.5.0" />
<PackageReference Update="Serilog" PrivateAssets="all" />
<PackageVersion Update="Serilog" Version="3.1.1" />
<PackageVersion Include="Dapper" Version="$(DapperVersion)" />"#,
    );

    assert_eq!(names(&entries), ["Polly@8.5.0", "Serilog@3.1.1"]);
    assert_eq!((entries.skipped, entries.not_checked), (1, 1));
}

#[rstest]
#[case::unreferenced(
    r#"<PackageVersion Include="Serilog"><Version Condition="'$(OS)' == 'Unix'">$(A)</Version></PackageVersion>"#,
    1
)]
#[case::unreferenced_twice(
    r#"<PackageVersion Include="Serilog"><Version Condition="'$(OS)' == 'Unix'">$(A)</Version></PackageVersion>
<PackageVersion Update="Serilog" Version="$(B)" />"#,
    2
)]
#[case::unreferenced_with_the_version_in_an_update(
    r#"<PackageVersion Include="Serilog" />
<PackageVersion Update="Serilog" Version="$(A)" />"#,
    1
)]
#[case::referenced(
    r#"<PackageReference Include="Serilog" />
<PackageVersion Include="Serilog"><Version Condition="'$(OS)' == 'Unix'">$(A)</Version></PackageVersion>"#,
    1
)]
#[case::reference_with_the_version(
    r#"<PackageReference Include="Serilog"><Version Condition="'$(OS)' == 'Unix'">$(A)</Version></PackageReference>"#,
    1
)]
fn each_property_version_of_a_project_is_not_checked_once(
    #[case] items: &str,
    #[case] not_checked: usize,
) {
    let entries = read_alone(items);

    assert!(entries.packages.is_empty(), "{:?}", names(&entries));
    assert_eq!((entries.skipped, entries.not_checked), (0, not_checked));
}

#[test]
fn a_conditional_property_version_of_a_props_file_is_not_checked_once() {
    let text = central(
        r#"<PackageVersion Include="Serilog"><Version Condition="'$(OS)' == 'Unix'">$(A)</Version></PackageVersion>"#,
    );

    let entries = read_props(&text, &quoting(CENTRAL_VERSIONS_FILE)).unwrap();

    assert!(entries.packages.is_empty(), "{:?}", names(&entries));
    assert_eq!((entries.skipped, entries.not_checked), (0, 1));
}

#[test]
fn an_unreferenced_version_item_takes_its_version_from_an_update_item() {
    let entries = read_alone(
        r#"<PackageVersion Include="Serilog" />
<PackageVersion Update="serilog" Version="3.1.1" />"#,
    );

    assert_eq!(entries.packages.len(), 1, "{:?}", names(&entries));
    assert!(names(&entries)[0].eq_ignore_ascii_case("Serilog@3.1.1"));
}

#[test]
fn a_version_override_beats_the_version_item_of_the_project() {
    let entries = read_alone(
        r#"<PackageReference Include="Serilog" VersionOverride="4.2.0" />
<PackageVersion Include="serilog" Version="3.1.1" />"#,
    );

    assert_eq!(names(&entries), ["Serilog@4.2.0"]);
    assert_eq!((entries.skipped, entries.not_checked), (0, 0));
}

#[test]
fn a_version_item_of_one_project_leaves_the_next_project_alone() {
    let dir = tempfile::tempdir().unwrap();
    write(dir.path(), CENTRAL_VERSIONS_FILE, &central(CENTRAL_SERILOG));
    let own_version = r#"<PackageVersion Update="Serilog" Version="3.1.1" />"#;
    let first = write(
        dir.path(),
        "a/App.csproj",
        &project(&format!("{SERILOG_REFERENCE}\n{own_version}")),
    );
    let second = write(dir.path(), "b/App.csproj", &project(SERILOG_REFERENCE));

    let first = read_file(&first, "a/App.csproj", Reached::Named).unwrap();
    let second = read_file(&second, "b/App.csproj", Reached::Named).unwrap();

    assert_eq!(inputs(&first), ["Serilog@4.2.0", "Serilog@3.1.1"]);
    assert_eq!(inputs(&second), ["Serilog@4.2.0"]);
}

#[test]
fn a_version_override_child_element_beats_the_central_version() {
    let read = read_with_central(
        r#"<PackageVersion Include="Serilog" Version="4.2.0" />"#,
        r#"<PackageReference Include="Serilog"><VersionOverride>3.1.1</VersionOverride></PackageReference>"#,
    );

    assert_eq!(inputs(&read), ["Serilog@3.1.1"]);
    assert_eq!(read.versions_from, None);
}

#[rstest]
#[case::conditional_override(
    r#"<PackageReference Include="Serilog">
<VersionOverride Condition="'$(TargetFramework)' == 'net6.0'">3.1.1</VersionOverride>
</PackageReference>"#,
    &["Serilog@3.1.1", "Serilog@4.2.0"]
)]
#[case::blank_override(
    r#"<PackageReference Include="Serilog" VersionOverride="" />"#,
    &["Serilog@4.2.0"]
)]
fn a_reference_that_can_go_without_its_own_version_also_takes_the_central_one(
    #[case] item: &str,
    #[case] taken: &[&str],
) {
    let read = read_with_central(
        r#"<PackageVersion Include="Serilog" Version="4.2.0" />"#,
        item,
    );

    assert_eq!(inputs(&read), taken);
    assert_eq!(read.unpinned, 0);
}

#[test]
fn a_bad_name_after_a_reference_with_two_versions_is_refused_by_its_own_position() {
    let text = project(
        r#"<PackageReference Include="Serilog"><Version Condition="false">3.1.1</Version><Version>4.2.0</Version></PackageReference>
<PackageReference Include="Bad Name" Version="1.0.0" />"#,
    );

    let error = read_csproj(Path::new(CSPROJ), &text, &silent(CSPROJ), Reached::Named).unwrap_err();

    assert_eq!(error, "App.csproj: entry 2: the entry is not valid");
}

#[test]
fn a_bad_name_in_a_props_file_is_refused_by_its_position_among_all_items() {
    let text = central(
        r#"<PackageReference Include="Serilog"><Version Condition="false">3.1.1</Version><Version>4.2.0</Version></PackageReference>
<PackageVersion Include="Bad Name" Version="1.0.0" />"#,
    );

    let error = read_props(&text, &silent("x.props")).unwrap_err();

    assert_eq!(error, "x.props: entry 2: the entry is not valid");
}

#[test]
fn a_path_with_parent_parts_walks_the_project_s_own_ancestors() {
    let dir = tempfile::tempdir().unwrap();
    write(
        dir.path(),
        CENTRAL_VERSIONS_FILE,
        &central("<PackageVersion Include=\"Serilog\" Version=\"4.2.0\" />"),
    );
    write(
        dir.path(),
        "a/Directory.Packages.props",
        &central("<PackageVersion Include=\"Serilog\" Version=\"1.0.0\" />"),
    );
    write(
        dir.path(),
        "b/App.csproj",
        &project("<PackageReference Include=\"Serilog\" />"),
    );
    let path = dir.path().join("a").join("..").join("b").join(CSPROJ);

    let read = read_file(&path, "../b/App.csproj", Reached::Named).unwrap();

    assert_eq!(read.packages[0].input, "Serilog@4.2.0");
}

#[test]
fn a_central_file_in_the_project_s_folder_is_shown_by_its_name() {
    let dir = tempfile::tempdir().unwrap();
    write(
        dir.path(),
        CENTRAL_VERSIONS_FILE,
        &central("<PackageVersion Include=\"Serilog\" Version=\"4.2.0\" />"),
    );
    let path = write(
        dir.path(),
        CSPROJ,
        &project("<PackageReference Include=\"Serilog\" />"),
    );

    let read = read_file(&path, CSPROJ, Reached::Named).unwrap();

    assert_eq!(read.versions_from.as_deref(), Some(CENTRAL_VERSIONS_FILE));
}

#[test]
fn a_malformed_central_file_refuses_the_project() {
    let dir = tempfile::tempdir().unwrap();
    write(dir.path(), CENTRAL_VERSIONS_FILE, "<Project><ItemGroup>");
    let path = write(
        dir.path(),
        CSPROJ,
        &project("<PackageReference Include=\"Serilog\" />"),
    );

    let error = read_file(&path, CSPROJ, Reached::Named).unwrap_err();

    assert!(
        error.starts_with("App.csproj: Directory.Packages.props: line 1: "),
        "{error}"
    );
}

#[test]
fn a_malformed_central_file_in_a_followed_tree_is_refused_without_a_quote() {
    let dir = tempfile::tempdir().unwrap();
    write(
        dir.path(),
        CENTRAL_VERSIONS_FILE,
        "<Project><MARKER></Project>",
    );
    let path = write(
        dir.path(),
        CSPROJ,
        &project("<PackageReference Include=\"Serilog\" />"),
    );

    let error = read_file(&path, CSPROJ, Reached::Found { follow_links: true }).unwrap_err();

    assert_eq!(
        error,
        "App.csproj: Directory.Packages.props: not a valid .props file (line 1)"
    );
}

#[test]
fn a_central_file_that_is_a_folder_refuses_the_project() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::create_dir(dir.path().join(CENTRAL_VERSIONS_FILE)).unwrap();
    let path = write(
        dir.path(),
        CSPROJ,
        &project("<PackageReference Include=\"Serilog\" />"),
    );

    let error = read_file(&path, CSPROJ, Reached::Named).unwrap_err();

    assert_eq!(
        error,
        "App.csproj: Directory.Packages.props: could not be read (not a regular file)"
    );
}

#[cfg(unix)]
#[test]
fn a_central_file_that_is_a_link_refuses_the_project() {
    let dir = tempfile::tempdir().unwrap();
    let target = write(
        dir.path(),
        "elsewhere/Directory.Packages.props",
        &central("<PackageVersion Include=\"Serilog\" Version=\"4.2.0\" />"),
    );
    let path = write(
        dir.path(),
        "app/App.csproj",
        &project("<PackageReference Include=\"Serilog\" />"),
    );
    std::os::unix::fs::symlink(&target, dir.path().join("app").join(CENTRAL_VERSIONS_FILE))
        .unwrap();

    let error = read_file(&path, CSPROJ, Reached::Named).unwrap_err();

    assert_eq!(
        error,
        "App.csproj: Directory.Packages.props: could not be read (a link)"
    );
}

#[test]
fn a_project_with_no_path_cannot_look_for_its_central_file() {
    let text = project("<PackageReference Include=\"Serilog\" />");

    let error = read_csproj(Path::new(""), &text, &quoting(CSPROJ), Reached::Named).unwrap_err();

    assert!(
        error.starts_with("App.csproj: could not be read ("),
        "{error}"
    );
}

#[test]
fn malformed_xml_is_refused_with_its_line() {
    let error =
        read_props("<Project>\n  <ItemGroup>\n</Project>", &quoting("x.props")).unwrap_err();

    assert!(error.starts_with("x.props: line 3: "), "{error}");
}

#[test]
fn a_document_type_declaration_is_refused() {
    let text = "<?xml version=\"1.0\"?>\n<!DOCTYPE Project [<!ENTITY e SYSTEM \"file:///x\">]>\n<Project>&e;</Project>";

    let error = read_props(text, &quoting("x.props")).unwrap_err();

    assert!(error.starts_with("x.props: line 1: "), "{error}");
    assert!(error.contains("DTD"), "{error}");
}

#[test]
fn a_bad_name_is_refused_naming_the_item() {
    let text = central("<PackageVersion Include=\"Bad;Name\" Version=\"1.0.0\" />");

    let error = read_props(&text, &quoting("x.props")).unwrap_err();

    assert_eq!(
        error,
        "x.props: \"Bad;Name\": the name holds ';', which is not allowed"
    );
}

#[test]
fn a_file_past_the_node_limit_is_refused() {
    let items = "<PackageVersion Include=\"A\" Version=\"1.0.0\" />".repeat(100_001);

    let error = read_props(&central(&items), &quoting("x.props")).unwrap_err();

    assert!(error.starts_with("x.props: line 1: "), "{error}");
    assert!(error.contains("nodes limit"), "{error}");
}

#[test]
fn a_props_file_gives_its_references_versions_and_global_references() {
    let text = central(
        r#"<PackageReference Include="StyleCop.Analyzers" Version="1.1.118" />
<PackageVersion Include="Serilog" Version="4.2.0" />
<PackageVersion Include="Dapper" />
<GlobalPackageReference Include="Nerdbank.GitVersioning" Version="3.7.115" />
<PackageVersion Update="Serilog" Version="4.2.1" />"#,
    );

    let entries = read_props(&text, &quoting("Directory.Packages.props")).unwrap();

    assert_eq!(
        names(&entries),
        [
            "StyleCop.Analyzers@1.1.118",
            "Serilog@4.2.0",
            "Dapper",
            "Serilog@4.2.1",
            "Nerdbank.GitVersioning@3.7.115"
        ]
    );
    assert_eq!((entries.skipped, entries.not_checked), (0, 0));
}
