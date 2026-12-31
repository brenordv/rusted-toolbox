//! What a tool that reads files and stdin needs around its engine: the input operands, chunk
//! reads that watch for Ctrl+C, a loop that continues after a failed input, and the exit codes
//! 0, 1, and 130.

use crate::broken_pipe::{BrokenPipe, flush_out};
use crate::tool_exit_helpers::{exit_error, exit_success, exit_with_code};
use anyhow::{Context, Result};
use common_utils::constants::EXIT_CODE_INTERRUPTED_BY_USER;
use std::fs::File;
use std::io::{ErrorKind, Read, Seek, Write};
use std::sync::atomic::{AtomicBool, Ordering};
use tracing::{debug, error};

/// One input operand, resolved from the positional arguments.
pub enum Input<'a> {
    Stdin,
    File(&'a str),
}

impl<'a> Input<'a> {
    /// The input that an operand names: `-` is stdin, anything else is a file.
    pub fn from_name(name: &'a str) -> Self {
        if name == "-" {
            Input::Stdin
        } else {
            Input::File(name)
        }
    }
}

impl Input<'_> {
    pub fn display_name(&self) -> &str {
        match self {
            Input::Stdin => "standard input",
            Input::File(name) => name,
        }
    }

    /// The context of a failed read: `error reading standard input` or `error reading '{name}'`.
    pub fn read_error_context(&self) -> String {
        match self {
            Input::Stdin => "error reading standard input".to_string(),
            Input::File(name) => format!("error reading '{name}'"),
        }
    }
}

/// Maps the positional operands to inputs: none means stdin, `-` means stdin.
pub fn resolve_inputs(files: &[String]) -> Vec<Input<'_>> {
    if files.is_empty() {
        return vec![Input::Stdin];
    }
    files.iter().map(|name| Input::from_name(name)).collect()
}

/// Opens a file operand for reading.
///
/// # Errors
/// Fails when the file cannot be opened; the error names the file.
pub fn open_input(name: &str) -> Result<File> {
    File::open(name).with_context(|| format!("cannot open '{name}' for reading"))
}

/// Probes whether an open file is a seekable regular file, returning its
/// length. The probe reads no bytes. Call it only for a file that was opened by
/// name: on Windows a pipe on stdin also reports itself as a regular file.
pub fn probe_seekable(file: &mut File) -> Option<u64> {
    let metadata = file.metadata().ok()?;
    if !metadata.is_file() {
        return None;
    }
    file.stream_position().ok()?;
    Some(metadata.len())
}

/// Runs `process` for each item, checking for Ctrl+C before each one. A failed item is
/// logged with the tool prefix and the loop continues; the result is false when any failed.
///
/// # Errors
/// Propagates only the [`BrokenPipe`] and [`Interrupted`] markers.
pub fn run_each<T, F>(
    items: &[T],
    tool: &str,
    shutdown: &AtomicBool,
    mut process: F,
) -> Result<bool>
where
    F: FnMut(&T) -> Result<()>,
{
    let mut all_ok = true;
    for item in items {
        check_shutdown(shutdown)?;
        if let Err(error) = process(item) {
            if error.is::<BrokenPipe>() || error.is::<Interrupted>() {
                return Err(error);
            }
            error!("{tool}: {:#}", error);
            all_ok = false;
        }
    }
    Ok(all_ok)
}

/// How a run ended.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RunOutcome {
    /// All inputs were processed (some may have failed individually).
    Completed,
    /// A Ctrl+C shutdown was observed; output is partial.
    Interrupted,
}

/// Outcome plus the per-input success flag, mapped to an exit code by
/// [`exit_from_result`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RunResult {
    pub outcome: RunOutcome,
    pub all_ok: bool,
}

impl RunResult {
    pub fn completed(all_ok: bool) -> Self {
        RunResult {
            outcome: RunOutcome::Completed,
            all_ok,
        }
    }

    pub fn interrupted() -> Self {
        RunResult {
            outcome: RunOutcome::Interrupted,
            all_ok: false,
        }
    }
}

/// Shared tail-end of an engine run: flushes, and maps the marker errors
/// (closed pipe, Ctrl+C) to their quiet outcomes. A closed pipe is a success,
/// whatever failed before, unless Ctrl+C was pressed.
///
/// # Errors
/// Returns only non-marker failures (an unwritable destination, say); the
/// markers become [`RunResult`] outcomes instead.
pub fn finish_run<W: Write>(
    result: Result<bool>,
    shutdown: &AtomicBool,
    out: &mut W,
) -> Result<RunResult> {
    let flushed = result.and_then(|all_ok| {
        flush_out(out)?;
        Ok(all_ok)
    });
    match flushed {
        Ok(all_ok) => Ok(RunResult::completed(all_ok)),
        Err(error) if error.is::<BrokenPipe>() => Ok(match closed_pipe_outcome(shutdown) {
            RunOutcome::Completed => RunResult::completed(true),
            RunOutcome::Interrupted => RunResult::interrupted(),
        }),
        Err(error) if error.is::<Interrupted>() => {
            let _ = out.flush();
            Ok(RunResult::interrupted())
        }
        Err(error) => Err(error),
    }
}

/// How a run ends when its output pipe is closed. The reader usually has what it wanted, so the
/// run completed; but Ctrl+C also stops the program that reads the pipe, so a set shutdown flag
/// means the run was interrupted.
pub fn closed_pipe_outcome(shutdown: &AtomicBool) -> RunOutcome {
    debug!("stopping early: output pipe closed by the consumer");
    if shutdown.load(Ordering::Relaxed) {
        RunOutcome::Interrupted
    } else {
        RunOutcome::Completed
    }
}

/// Maps the [`BrokenPipe`] marker to the outcome that [`closed_pipe_outcome`] gives. Every other
/// result passes through.
///
/// # Errors
/// Returns each failure that is not the marker, also after Ctrl+C.
pub fn end_at_closed_pipe(result: Result<RunOutcome>, shutdown: &AtomicBool) -> Result<RunOutcome> {
    match result {
        Err(error) if error.is::<BrokenPipe>() => Ok(closed_pipe_outcome(shutdown)),
        other => other,
    }
}

/// Maps an engine result to the shared exit contract: 130 on interrupt
/// (which wins over per-file failures), 0 when every input processed,
/// 1 otherwise.
pub fn exit_from_result(result: Result<RunResult>) -> ! {
    match result {
        Ok(run) if run.outcome == RunOutcome::Completed && !run.all_ok => exit_error(),
        Ok(run) => exit_from_outcome(run.outcome),
        Err(error) => {
            error!("{:#}", error);
            exit_error();
        }
    }
}

/// Exits with the code of a run that did not fail: 0 when it completed, 130 after Ctrl+C.
pub fn exit_from_outcome(outcome: RunOutcome) -> ! {
    match outcome {
        RunOutcome::Completed => exit_success(),
        RunOutcome::Interrupted => exit_with_code(EXIT_CODE_INTERRUPTED_BY_USER),
    }
}

/// Marks a run stopped by the Ctrl+C shutdown flag.
///
/// [`finish_run`] maps it to [`RunOutcome::Interrupted`], which
/// [`exit_from_result`] turns into exit code 130.
#[derive(Debug)]
pub struct Interrupted;

impl std::fmt::Display for Interrupted {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "interrupted by the user")
    }
}

impl std::error::Error for Interrupted {}

/// Fails with the [`Interrupted`] marker when the shutdown flag is set.
///
/// # Errors
/// Fails exactly when the flag is set.
pub fn check_shutdown(shutdown: &AtomicBool) -> Result<()> {
    if shutdown.load(Ordering::Relaxed) {
        Err(anyhow::Error::new(Interrupted))
    } else {
        Ok(())
    }
}

/// Reads one chunk, retrying reads the OS interrupted with a signal.
///
/// # Errors
/// Propagates any read error other than `ErrorKind::Interrupted`.
pub fn read_chunk<R: Read>(reader: &mut R, buf: &mut [u8]) -> std::io::Result<usize> {
    loop {
        match reader.read(buf) {
            Err(e) if e.kind() == ErrorKind::Interrupted => continue,
            other => return other,
        }
    }
}

/// Reads the next chunk of an input, checking for Ctrl+C before the read and again when the
/// input ends: Ctrl+C also stops the program that feeds a pipe, and the pipe then just ends.
///
/// # Errors
/// Propagates read failures, and the [`Interrupted`] marker when the shutdown flag is set.
pub fn next_chunk<R: Read>(reader: &mut R, shutdown: &AtomicBool, buf: &mut [u8]) -> Result<usize> {
    check_shutdown(shutdown)?;
    let n = read_chunk(reader, buf).context("failed to read input")?;
    if n == 0 {
        check_shutdown(shutdown)?;
    }
    Ok(n)
}

/// Runs `on_item` for every delimiter-terminated item read from `reader`; a
/// trailing fragment without the delimiter counts as a final item. An item
/// keeps its delimiter.
///
/// # Errors
/// Propagates read failures, `on_item` failures, and the [`Interrupted`]
/// marker when the shutdown flag is set mid-read.
pub fn split_items<R: Read, F>(
    reader: &mut R,
    delimiter: u8,
    shutdown: &AtomicBool,
    buf: &mut [u8],
    mut on_item: F,
) -> Result<()>
where
    F: FnMut(Vec<u8>) -> Result<()>,
{
    let mut partial: Vec<u8> = Vec::new();
    loop {
        let n = next_chunk(reader, shutdown, buf)?;
        if n == 0 {
            break;
        }
        let mut rest = &buf[..n];
        while let Some(pos) = rest.iter().position(|&b| b == delimiter) {
            partial.extend_from_slice(&rest[..=pos]);
            on_item(std::mem::take(&mut partial))?;
            rest = &rest[pos + 1..];
        }
        partial.extend_from_slice(rest);
    }

    if !partial.is_empty() {
        on_item(partial)?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_readers::EndsOnInterrupt;
    use crate::test_writers::ClosedPipe;
    use anyhow::anyhow;

    #[test]
    fn dash_names_stdin_and_other_names_are_files() {
        assert!(matches!(Input::from_name("-"), Input::Stdin));
        assert!(matches!(Input::from_name("a.txt"), Input::File("a.txt")));
    }

    #[test]
    fn no_operand_means_stdin() {
        assert!(matches!(resolve_inputs(&[])[..], [Input::Stdin]));
    }

    #[test]
    fn read_error_context_quotes_only_file_names() {
        assert_eq!(
            Input::Stdin.read_error_context(),
            "error reading standard input"
        );
        assert_eq!(
            Input::File("a.txt").read_error_context(),
            "error reading 'a.txt'"
        );
    }

    #[test]
    fn open_input_names_the_missing_file() {
        let dir = tempfile::tempdir().unwrap();
        let name = dir.path().join("missing.txt").display().to_string();

        let error = open_input(&name).unwrap_err();

        assert_eq!(
            error.to_string(),
            format!("cannot open '{name}' for reading")
        );
    }

    #[test]
    fn run_each_continues_after_a_failed_item() {
        let mut visited = Vec::new();

        let all_ok = run_each(&[1, 2, 3], "tool", &AtomicBool::new(false), |item| {
            visited.push(*item);
            if *item == 2 {
                return Err(anyhow!("item 2 failed"));
            }
            Ok(())
        })
        .unwrap();

        assert!(!all_ok);
        assert_eq!(visited, [1, 2, 3]);
    }

    /// Runs three items whose second one fails with `marker`; returns the error and the
    /// number of items visited.
    fn run_to_marker(marker: fn() -> anyhow::Error) -> (anyhow::Error, usize) {
        let mut visited = 0;
        let error = run_each(&[1, 2, 3], "tool", &AtomicBool::new(false), |item| {
            visited += 1;
            if *item == 2 { Err(marker()) } else { Ok(()) }
        })
        .unwrap_err();
        (error, visited)
    }

    #[test]
    fn run_each_stops_at_a_marker() {
        let (error, visited) = run_to_marker(|| anyhow::Error::new(BrokenPipe));
        assert!(error.is::<BrokenPipe>());
        assert_eq!(visited, 2);

        let (error, visited) = run_to_marker(|| anyhow::Error::new(Interrupted));
        assert!(error.is::<Interrupted>());
        assert_eq!(visited, 2);
    }

    #[test]
    fn run_each_checks_the_shutdown_flag_first() {
        let mut visited = 0;

        let error = run_each(&[1], "tool", &AtomicBool::new(true), |_| {
            visited += 1;
            Ok(())
        })
        .unwrap_err();

        assert!(error.is::<Interrupted>());
        assert_eq!(visited, 0);
    }

    #[test]
    fn next_chunk_reports_an_interrupt_that_ends_the_input() {
        let flag = AtomicBool::new(false);

        let error = next_chunk(&mut EndsOnInterrupt(&flag), &flag, &mut [0u8; 8]).unwrap_err();

        assert!(error.is::<Interrupted>());
    }

    #[test]
    fn next_chunk_returns_zero_at_a_normal_end() {
        let n = next_chunk(&mut &b""[..], &AtomicBool::new(false), &mut [0u8; 8]).unwrap();

        assert_eq!(n, 0);
    }

    #[test]
    fn split_items_keeps_the_delimiter_and_the_last_fragment() {
        for size in [1, 64] {
            let mut items = Vec::new();
            split_items(
                &mut &b"a\0b"[..],
                0,
                &AtomicBool::new(false),
                &mut vec![0u8; size],
                |item| {
                    items.push(item);
                    Ok(())
                },
            )
            .unwrap();
            assert_eq!(items, [b"a\0".to_vec(), b"b".to_vec()], "buffer of {size}");
        }
    }

    #[test]
    fn a_pipe_closed_at_the_last_flush_is_a_success() {
        let result = finish_run(Ok(false), &AtomicBool::new(false), &mut ClosedPipe).unwrap();

        assert_eq!(result, RunResult::completed(true));
    }

    #[test]
    fn a_closed_output_pipe_ends_the_run_quietly() {
        for (ctrl_c, expected) in [
            (true, RunOutcome::Interrupted),
            (false, RunOutcome::Completed),
        ] {
            let closed = Err(anyhow::Error::new(BrokenPipe));

            let outcome = end_at_closed_pipe(closed, &AtomicBool::new(ctrl_c)).unwrap();

            assert_eq!(outcome, expected, "Ctrl+C: {ctrl_c}");
        }
    }

    #[test]
    fn another_failure_stays_an_error_after_ctrl_c() {
        let failed = Err(anyhow!("the folder watcher died"));

        let error = end_at_closed_pipe(failed, &AtomicBool::new(true)).unwrap_err();

        assert_eq!(error.to_string(), "the folder watcher died");
    }

    #[test]
    fn ctrl_c_wins_over_a_closed_output_pipe() {
        for run in [Ok(true), Err(anyhow::Error::new(BrokenPipe))] {
            let result = finish_run(run, &AtomicBool::new(true), &mut ClosedPipe).unwrap();

            assert_eq!(result, RunResult::interrupted());
        }
    }

    #[test]
    fn finish_run_maps_markers_to_quiet_outcomes() {
        let mut out = Vec::new();
        let unset = AtomicBool::new(false);
        let ok = finish_run(Ok(true), &unset, &mut out).unwrap();
        assert_eq!(ok, RunResult::completed(true));

        let pipe = finish_run(Err(anyhow::Error::new(BrokenPipe)), &unset, &mut out).unwrap();
        assert_eq!(pipe, RunResult::completed(true));

        let interrupted =
            finish_run(Err(anyhow::Error::new(Interrupted)), &unset, &mut out).unwrap();
        assert_eq!(interrupted, RunResult::interrupted());
    }
}
