use common_cli::test_process::run_with_stdin;
use std::fs::File;
use std::process::{Command, Output};
use tempfile::{TempDir, tempdir};

const EXE: &str = env!("CARGO_BIN_EXE_wc");

fn run_wc(args: &[&str], input: &[u8]) -> Output {
    run_with_stdin(Command::new(EXE).args(args), input).unwrap()
}

/// Writes `content` to a file in a new folder; returns the folder and the path of the file.
fn sample(name: &str, content: &str) -> (TempDir, String) {
    let dir = tempdir().unwrap();
    let path = dir.path().join(name);
    std::fs::write(&path, content).unwrap();
    let path = path.display().to_string();
    (dir, path)
}

fn text(bytes: &[u8]) -> &str {
    std::str::from_utf8(bytes).unwrap()
}

#[test]
fn a_pipe_and_a_redirected_file_print_the_same() {
    let expected = "      1       1       2\n";

    let piped = run_wc(&[], b"2\n");
    assert_eq!(text(&piped.stdout), expected);
    assert_eq!(piped.status.code(), Some(0));

    let (_dir, path) = sample("2b", "2\n");
    let redirected = Command::new(EXE)
        .stdin(File::open(path).unwrap())
        .output()
        .unwrap();
    assert_eq!(text(&redirected.stdout), expected);
    assert_eq!(redirected.status.code(), Some(0));
}

#[test]
fn one_count_of_a_pipe_has_no_padding() {
    assert_eq!(text(&run_wc(&["-l"], b"2\n").stdout), "1\n");
}

#[test]
fn a_dash_operand_reads_stdin_and_prints_the_dash() {
    let output = run_wc(&["-"], b"2\n");

    assert_eq!(text(&output.stdout), "      1       1       2 -\n");
}

#[test]
fn a_missing_file_fails_the_run_and_the_next_file_is_counted() {
    let (_dir, real) = sample("2b", "2\n");
    let missing = format!("{real}-missing");

    let output = run_wc(&["-l", "--total=never", &missing, &real], b"");

    assert_eq!(output.status.code(), Some(1));
    assert_eq!(text(&output.stdout), format!("1 {real}\n"));
    let stderr = text(&output.stderr);
    assert!(stderr.contains(&missing), "{stderr}");
}

#[test]
fn a_name_list_from_a_pipe_counts_every_name() {
    let (_dir_b, two_bytes) = sample("2b", "2\n");
    let (_dir_w, two_words) = sample("2w", "2 words\n");
    let list = format!("{two_bytes}\0{two_words}\0");

    let output = run_wc(&["--files0-from=-"], list.as_bytes());

    let expected = format!(" 1  1  2 {two_bytes}\n 1  2  8 {two_words}\n 2  3 10 total\n");
    assert_eq!(text(&output.stdout), expected);
    assert_eq!(output.status.code(), Some(0));
}

#[test]
fn each_record_that_names_no_file_is_reported() {
    let output = run_wc(&["--files0-from=-", "--total=never"], b"\0-\0\xff\0");

    assert_eq!(output.status.code(), Some(1));
    assert!(output.stdout.is_empty());
    let stderr = text(&output.stderr);
    for message in [
        "-:1: invalid zero-length file name",
        "no file name of '-' allowed",
        "-:3: file name is not valid UTF-8",
    ] {
        assert!(stderr.contains(message), "{message}: {stderr}");
    }
}

#[test]
fn usage_errors_exit_with_2_and_help_with_0() {
    assert_eq!(
        run_wc(&["--files0-from=x", "y"], b"").status.code(),
        Some(2)
    );
    assert_eq!(run_wc(&["--total=ONLY"], b"").status.code(), Some(2));
    assert_eq!(run_wc(&["--help"], b"").status.code(), Some(0));
}
