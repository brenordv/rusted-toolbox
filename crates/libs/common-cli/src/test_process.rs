//! Starts a program for tests, collects its output, stops it, and finds a port for it.

#[cfg(unix)]
use std::io::Error;
use std::io::{Result, Write};
use std::net::TcpListener;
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

/// Sends Ctrl+C to the running program with the process id `id`, as SIGINT. Unix only: on Windows, a
/// child process gets Ctrl+C only through a system call that needs `unsafe`.
///
/// # Errors
/// Fails when the program `kill` does not start, or when it cannot send the signal.
#[cfg(unix)]
pub fn send_ctrl_c(id: u32) -> Result<()> {
    let status = Command::new("kill")
        .args(["-INT", &id.to_string()])
        .status()?;
    if status.success() {
        return Ok(());
    }
    Err(Error::other(format!("kill sent no signal: {status}")))
}

/// A port of 127.0.0.1 that refuses each connection. Nothing listens on it, and the system never gives
/// it to the client side of a connection. A client that gets the port it connects to is connected to
/// itself.
pub const CLOSED_PORT: &str = "1";

/// A port of 127.0.0.1 for a program that listens. Nothing reserves it, so another program can take it
/// before the test uses it. For a port that nothing listens on, use [`CLOSED_PORT`].
///
/// # Errors
/// Fails when the system has no free port.
pub fn free_port() -> Result<u16> {
    Ok(TcpListener::bind("127.0.0.1:0")?.local_addr()?.port())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_program_can_listen_on_a_free_port() {
        let port = free_port().unwrap();

        assert_ne!(port, 0);
        TcpListener::bind(("127.0.0.1", port)).unwrap();
    }

    #[cfg(unix)]
    #[test]
    fn ctrl_c_to_a_program_that_does_not_exist_is_an_error() {
        // No system gives an id this high to a program.
        let id = i32::MAX.unsigned_abs();

        let error = send_ctrl_c(id).unwrap_err();

        assert!(error.to_string().contains("kill sent no signal"), "{error}");
    }
}
