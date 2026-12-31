use common_cli::test_process::{CLOSED_PORT, run_with_stdin};
use std::fs;
use std::path::Path;
use std::process::{Command, Output};
use tempfile::tempdir;

#[cfg(all(unix, feature = "demo"))]
#[path = "cli_tests/with_a_server.rs"]
mod with_a_server;

const EXE: &str = env!("CARGO_BIN_EXE_diffcp");

/// Runs diffcp with `home` as the home folder and without an SSH agent, so a run never uses the keys of
/// the user who runs the tests. The pipes mean that there is no terminal.
fn diffcp_command(home: &Path, args: &[&str]) -> Command {
    let mut command = Command::new(EXE);
    command
        .args(args)
        .env_remove("RUST_LOG")
        .env_remove("SSH_AUTH_SOCK")
        .env("HOME", home)
        .env("USERPROFILE", home);
    command
}

fn diffcp(home: &Path, args: &[&str]) -> Output {
    run_with_stdin(&mut diffcp_command(home, args), b"").expect("failed to run diffcp")
}

fn text(bytes: &[u8]) -> String {
    String::from_utf8_lossy(bytes).into_owned()
}

#[test]
fn no_arguments_print_the_help_and_exit_with_2() {
    let home = tempdir().unwrap();

    let output = diffcp(home.path(), &[]);

    assert_eq!(output.status.code(), Some(2), "{output:?}");
    let help = text(&output.stderr);
    for part in [
        "Usage: diffcp [OPTIONS] <SOURCE>... <DESTINATION>",
        "-r, --recursive",
        "-s, --sync",
        "-c, --checksum",
        "-t, --test",
        "-p, --preserve-timestamp",
        "-i, --ignore-existing",
        "-d, --dry-run",
        "-w, --workers <N>",
        "--progress",
        "--port <PORT>",
        "--identity <FILE>",
    ] {
        assert!(help.contains(part), "{part} in {help}");
    }
}

#[test]
fn a_port_that_nothing_listens_on_exits_with_1() {
    let home = tempdir().unwrap();
    let source = home.path().join("a.txt");
    fs::write(&source, "hello").unwrap();
    let source = source.to_str().unwrap();

    let output = diffcp(
        home.path(),
        &["-P", CLOSED_PORT, source, "ana@127.0.0.1:/x"],
    );

    assert_eq!(output.status.code(), Some(1), "{output:?}");
    assert_eq!(text(&output.stdout), "Stopped early. No file was copied.\n");
    let errors = text(&output.stderr);
    assert!(
        errors.contains(&format!("cannot connect to 127.0.0.1 port {CLOSED_PORT}")),
        "{errors}"
    );
}

#[test]
fn a_folder_without_the_flag_exits_with_1() {
    let home = tempdir().unwrap();
    let source = home.path().join("docs");
    fs::create_dir(&source).unwrap();

    let output = diffcp(home.path(), &[source.to_str().unwrap(), "ana@127.0.0.1:/x"]);

    assert_eq!(output.status.code(), Some(1), "{output:?}");
    assert_eq!(text(&output.stdout), "Stopped early. No file was copied.\n");
    let errors = text(&output.stderr);
    assert!(errors.contains("Use --recursive to copy it"), "{errors}");
}

#[test]
fn the_header_has_every_source_and_option() {
    let home = tempdir().unwrap();
    let args = [
        "--app-header",
        "missing.txt",
        "docs/",
        "-r",
        "-p",
        "-w",
        "4",
        "--progress",
        "ana@127.0.0.1:/x",
    ];

    let output = diffcp(home.path(), &args);

    let header = text(&output.stdout);
    let has_line = |name: &str, value: &str| {
        header
            .lines()
            .any(|line| line.contains(name) && line.trim_end().ends_with(value))
    };
    for (name, value) in [
        ("Source", "missing.txt"),
        ("Source", "docs/"),
        ("Recursive", "true"),
        ("Preserve timestamp", "true"),
        ("Workers", "4"),
        ("Progress bar", "true"),
    ] {
        assert!(has_line(name, value), "{name} {value} in {header}");
    }
}

#[test]
fn the_header_says_which_files_are_copied() {
    let home = tempdir().unwrap();

    for (flags, files, check, dry_run) in [
        (&[][..], "all", false, false),
        (
            &["-s"],
            "missing on the server, or with another size or time",
            false,
            false,
        ),
        (
            &["-s", "-c", "-t"],
            "missing on the server, or with another size or content",
            true,
            false,
        ),
        (&["-i", "-s", "-d"], "missing on the server", false, true),
    ] {
        let args = [&["--app-header", "missing.txt", "ana@127.0.0.1:/x"], flags].concat();

        let output = diffcp(home.path(), &args);

        let header = text(&output.stdout);
        for line in [
            format!("  - Files to copy: {files}"),
            format!("  - Check the copies: {check}"),
            format!("  - Dry run: {dry_run}"),
        ] {
            assert!(
                header.lines().any(|shown| shown == line),
                "{line} in {header}"
            );
        }
    }
}

#[test]
fn a_local_destination_exits_with_2() {
    let home = tempdir().unwrap();

    let output = diffcp(home.path(), &["a.txt", "some/folder"]);

    assert_eq!(output.status.code(), Some(2), "{output:?}");
    assert!(output.stdout.is_empty(), "{output:?}");
    let errors = text(&output.stderr);
    assert!(errors.contains("must be `user@host:/path`"), "{errors}");
}

#[test]
fn a_destination_without_a_user_uses_the_name_of_the_system() {
    let home = tempdir().unwrap();
    let args = [
        "--app-header",
        "-P",
        CLOSED_PORT,
        "missing.txt",
        "127.0.0.1:/x",
    ];
    let mut command = diffcp_command(home.path(), &args);
    command.env("USER", "ana").env("USERNAME", "ana");

    let output = run_with_stdin(&mut command, b"").unwrap();

    let header = text(&output.stdout);
    assert!(header.contains("ana@127.0.0.1"), "{header}");

    command.env_remove("USER").env_remove("USERNAME");
    let output = run_with_stdin(&mut command, b"").unwrap();

    assert_eq!(output.status.code(), Some(2), "{output:?}");
    let errors = text(&output.stderr);
    assert!(errors.contains("the user name is missing"), "{errors}");
}
