//! Running the test program again as a child process, for code that ends the process it runs in or
//! that needs the main thread. The program is a `[[test]]` target without the libtest harness: its
//! `main` asks [`child_case`] which half it is.

use std::process::{Command, Output, Stdio};
use std::thread;
use std::time::{Duration, Instant};

/// The environment variable that names a child's case.
const CASE_VARIABLE: &str = "COMMON_GUI_RUNE_CHILD_CASE";
/// How long a child may run. A child that warms a GPU device can need most of it on a machine
/// without a graphics card.
const CHILD_LIMIT: Duration = Duration::from_secs(120);
/// How often the parent looks whether its child has ended.
const POLL: Duration = Duration::from_millis(50);

/// The case this process runs when it is a child from [`child`], or `None` in the parent.
pub fn child_case() -> Option<String> {
    std::env::var(CASE_VARIABLE).ok()
}

/// This test program, set to run `case` as a child.
///
/// # Panics
/// When the path of the running program cannot be read.
pub fn child(case: &str) -> Command {
    let program = std::env::current_exe().expect("the running test program has a path");
    let mut command = Command::new(program);
    command.env(CASE_VARIABLE, case);
    command
}

/// Runs `command` to its end and returns its exit status and its output.
///
/// The limit is the parent's: a child that hangs while Windows ends it has no thread left to stop
/// itself. The output is read after the child's end, so it must fit into a pipe: a child that
/// prints more waits for a reader until the limit.
///
/// # Panics
/// When the child cannot start, or still runs after [`CHILD_LIMIT`]; it is ended first, and the
/// panic carries what it printed.
pub fn finish(command: &mut Command) -> Output {
    let mut running = command
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .expect("the child starts");
    let started = Instant::now();
    let mut ended = false;
    while !ended && started.elapsed() < CHILD_LIMIT {
        thread::sleep(POLL);
        ended = running
            .try_wait()
            .expect("the child can be polled")
            .is_some();
    }
    if !ended {
        running.kill().expect("the child can be ended");
    }
    let output = running
        .wait_with_output()
        .expect("the child's output can be read");
    assert!(
        ended,
        "the child still ran after {CHILD_LIMIT:?}: {output:?}"
    );
    output
}
