use common_cli::test_process::run_with_stdin;
use std::io::{BufRead, BufReader, Write};
use std::process::{Command, Stdio};
use std::sync::mpsc;
use std::thread;
use std::time::Duration;
use tempfile::tempdir;

const EXE: &str = env!("CARGO_BIN_EXE_cat");

#[test]
fn no_argument_copies_stdin() {
    let output = run_with_stdin(&mut Command::new(EXE), b"one\ntwo").expect("failed to run cat");

    assert_eq!(output.status.code(), Some(0));
    assert_eq!(output.stdout, b"one\ntwo");
}

#[test]
fn a_dash_reads_stdin_in_its_place_between_two_files() {
    let dir = tempdir().unwrap();
    std::fs::write(dir.path().join("a"), b"first\n").unwrap();
    std::fs::write(dir.path().join("b"), b"last\n").unwrap();

    let output = run_with_stdin(
        Command::new(EXE)
            .args(["a", "-", "b"])
            .current_dir(dir.path()),
        b"middle\n",
    )
    .expect("failed to run cat");

    assert_eq!(output.status.code(), Some(0));
    assert_eq!(output.stdout, b"first\nmiddle\nlast\n");
}

#[test]
fn a_missing_file_gives_exit_code_1_and_the_next_file_still_prints() {
    let dir = tempdir().unwrap();
    std::fs::write(dir.path().join("real"), b"real\n").unwrap();

    let output = Command::new(EXE)
        .args(["missing", "real"])
        .current_dir(dir.path())
        .env_remove("RUST_LOG")
        .output()
        .expect("failed to run cat");

    let stderr = String::from_utf8_lossy(&output.stderr);
    assert_eq!(output.status.code(), Some(1));
    assert_eq!(output.stdout, b"real\n");
    assert!(
        stderr.contains("cannot open 'missing' for reading"),
        "stderr: {stderr}"
    );
}

#[test]
fn a_line_on_stdin_prints_before_the_input_ends() {
    let mut child = Command::new(EXE)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .expect("failed to spawn cat");
    let mut stdin = child.stdin.take().expect("stdin was piped");
    let stdout = child.stdout.take().expect("stdout was piped");
    let (sender, receiver) = mpsc::channel();
    let reader = thread::spawn(move || {
        let mut line = String::new();
        BufReader::new(stdout).read_line(&mut line).unwrap();
        sender.send(line).unwrap();
    });

    stdin.write_all(b"now\n").unwrap();
    let line = receiver.recv_timeout(Duration::from_secs(20));

    // The input ends before the assertion, so a failure leaves no waiting process behind.
    drop(stdin);
    reader.join().unwrap();
    let status = child.wait().unwrap();
    assert_eq!(line.as_deref(), Ok("now\n"));
    assert_eq!(status.code(), Some(0));
}
