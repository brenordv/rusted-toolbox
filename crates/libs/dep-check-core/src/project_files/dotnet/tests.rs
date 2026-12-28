use super::*;
use crate::project_files::read_file;
use crate::project_files::testing::{names, quoting, write};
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
            "Nerdbank.GitVersioning@3.7.115"
        ]
    );
    assert_eq!((entries.skipped, entries.not_checked), (1, 0));
}
