//! Starts a program for tests and collects its output.

use std::io::{Result, Write};
use std::process::{Command, Output, Stdio};

/// Runs `command`, writes `input` to its stdin, closes it, and collects the output. Use it for
/// short input: the output is read only after all input is written, so a program that fills its
/// output pipe before that blocks the test.
///
/// # Errors
/// Fails when the program does not start, or when the write to its stdin fails.
pub fn run_with_stdin(command: &mut Command, input: &[u8]) -> Result<Output> {
    let mut child = command
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()?;
    if let Some(mut stdin) = child.stdin.take() {
        stdin.write_all(input)?;
    }
    child.wait_with_output()
}
