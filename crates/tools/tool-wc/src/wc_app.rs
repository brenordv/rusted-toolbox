use crate::counting::{CountMode, count_file, count_stream};
use crate::models::{Counts, InputSource, TotalMode, WcConfig};
use anyhow::{Context, Result, anyhow};
use common_cli::broken_pipe::{flush_out, write_out};
use common_cli::stream_run::{
    Input, RunResult, check_shutdown, finish_run, open_input, run_each, split_items,
};
use common_utils::constants::SIZE_128KB;
use std::io::{self, Read, Write};
use std::sync::atomic::AtomicBool;

/// The column width that leaves room for the counts of an input of unknown size.
const UNKNOWN_SIZE_WIDTH: usize = 7;

/// One input of the run, in the order of the output.
enum Entry {
    /// Standard input because there is no operand; its line has no name.
    Stdin,
    /// An operand or a name of the list, printed as it is typed.
    Named(String),
    /// A record of the name list that names no file, with the message to report.
    Rejected(String),
}

impl Entry {
    /// The input to count.
    ///
    /// # Errors
    /// A rejected record fails with its message.
    fn input(&self) -> Result<Input<'_>> {
        match self {
            Entry::Stdin => Ok(Input::Stdin),
            Entry::Named(name) => Ok(Input::from_name(name)),
            Entry::Rejected(message) => Err(anyhow!("{message}")),
        }
    }

    /// The name at the end of the output line.
    fn label(&self) -> Option<&str> {
        match self {
            Entry::Named(name) => Some(name),
            Entry::Stdin | Entry::Rejected(_) => None,
        }
    }
}

/// Counts every input and writes the output lines and the totals to `out`, one flush per line.
///
/// # Errors
/// Fails when the name list cannot be read or the totals cannot be written. The failure of one
/// input is logged, and the result's `all_ok` is then false.
pub fn run<W: Write>(config: &WcConfig, shutdown: &AtomicBool, out: &mut W) -> Result<RunResult> {
    finish_run(run_inner(config, shutdown, out), shutdown, out).context("wc")
}

fn run_inner<W: Write>(config: &WcConfig, shutdown: &AtomicBool, out: &mut W) -> Result<bool> {
    let mut buf = vec![0u8; SIZE_128KB];
    let entries = match &config.source {
        InputSource::Operands(files) if files.is_empty() => vec![Entry::Stdin],
        InputSource::Operands(files) => files.iter().cloned().map(Entry::Named).collect(),
        InputSource::NameList(list) => read_name_list(list, shutdown, &mut buf)?,
    };
    let width = number_width(config, &entries, shutdown)?;
    let mode = CountMode::for_selection(&config.selection);
    let mut totals = Counts::default();

    let all_ok = run_each(&entries, "wc", shutdown, |entry| {
        let input = entry.input()?;
        let (counts, failure) = match &input {
            Input::Stdin => count_stream(&mut io::stdin().lock(), mode, shutdown, &mut buf),
            Input::File(name) => count_file(&mut open_input(name)?, mode, shutdown, &mut buf),
        }
        .with_context(|| input.read_error_context())?;

        totals.add(&counts);
        if config.total != TotalMode::Only {
            write_line(config, &counts, width, entry.label(), out)?;
        }
        match failure {
            Some(error) => Err(error).with_context(|| input.read_error_context()),
            None => Ok(()),
        }
    })?;

    if config.total.prints_total(entries.len()) {
        let label = (config.total != TotalMode::Only).then_some("total");
        write_line(config, &totals, width, label, out)?;
    }
    Ok(all_ok)
}

/// Reads the NUL-separated names of `list` to the end. A record that names no file becomes a
/// rejected entry, so that it is reported in its place and the other names are still counted.
fn read_name_list(list: &str, shutdown: &AtomicBool, buf: &mut [u8]) -> Result<Vec<Entry>> {
    let source = Input::from_name(list);
    let from_stdin = matches!(source, Input::Stdin);
    let mut reader: Box<dyn Read> = match source {
        Input::Stdin => Box::new(io::stdin().lock()),
        Input::File(name) => Box::new(open_input(name)?),
    };

    let mut entries = Vec::new();
    split_items(&mut reader, 0, shutdown, buf, |mut record| {
        if record.last() == Some(&0) {
            record.pop();
        }
        let n = entries.len() + 1;
        entries.push(match String::from_utf8(record) {
            Ok(name) if name.is_empty() => {
                Entry::Rejected(format!("{list}:{n}: invalid zero-length file name"))
            }
            Ok(name) if from_stdin && name == "-" => Entry::Rejected(
                "when reading file names from standard input, no file name of '-' allowed"
                    .to_string(),
            ),
            Ok(name) => Entry::Named(name),
            Err(_) => Entry::Rejected(format!("{list}:{n}: file name is not valid UTF-8")),
        });
        Ok(())
    })
    .with_context(|| source.read_error_context())?;
    Ok(entries)
}

/// The width of each number. It is 1 for `--total=only`, and for one count of one input.
/// Otherwise it is the number of digits of the sum of the file sizes, and at least
/// [`UNKNOWN_SIZE_WIDTH`] when an input is stdin or is not a regular file.
///
/// # Errors
/// Fails only with the marker of Ctrl+C, because a long list of files takes time to look up.
fn number_width(config: &WcConfig, entries: &[Entry], shutdown: &AtomicBool) -> Result<usize> {
    if config.total == TotalMode::Only || (entries.len() == 1 && config.selection.len() == 1) {
        return Ok(1);
    }

    let mut minimum = 1;
    let mut size_sum = 0u64;
    for entry in entries {
        check_shutdown(shutdown)?;
        // A rejected record and a file without metadata add nothing here. The count of each
        // entry reports both.
        let Ok(input) = entry.input() else { continue };
        match input {
            Input::Stdin => minimum = UNKNOWN_SIZE_WIDTH,
            Input::File(name) => match std::fs::metadata(name) {
                Ok(metadata) if metadata.is_file() => {
                    size_sum = size_sum.saturating_add(metadata.len());
                }
                Ok(_) => minimum = UNKNOWN_SIZE_WIDTH,
                Err(_) => {}
            },
        }
    }
    Ok(minimum.max(size_sum.to_string().len()))
}

/// Writes one output line and flushes it, so that each result shows as soon as it is ready.
fn write_line<W: Write>(
    config: &WcConfig,
    counts: &Counts,
    width: usize,
    label: Option<&str>,
    out: &mut W,
) -> Result<()> {
    let mut line = config
        .selection
        .values(counts)
        .iter()
        .map(|value| format!("{value:>width$}"))
        .collect::<Vec<_>>()
        .join(" ");
    if let Some(label) = label {
        line.push(' ');
        line.push_str(label);
    }
    line.push('\n');
    write_out(out, line.as_bytes())?;
    flush_out(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::cli_utils::{CliArgs, build_wc_config};
    use clap::Parser;
    use common_cli::stream_run::Interrupted;
    use common_cli::test_writers::{ClosedByInterrupt, FailAfter};
    use rstest::rstest;
    use std::path::MAIN_SEPARATOR;
    use tempfile::{TempDir, tempdir};

    const BOTH: &str = " 1  1  2 2b\n 1  2  8 2w\n 2  3 10 total\n";

    /// Unix opens a folder and fails to read it; Windows fails to open it.
    const FOLDER: &str = if cfg!(windows) {
        ""
    } else {
        "      0       0       0 dir\n"
    };

    fn config_of(argv: &[String]) -> WcConfig {
        let argv = std::iter::once("wc").chain(argv.iter().map(String::as_str));
        build_wc_config(&CliArgs::try_parse_from(argv).unwrap())
    }

    /// A folder with the sample files, and its path with a separator at the end.
    fn samples() -> (TempDir, String) {
        let dir = tempdir().unwrap();
        std::fs::write(dir.path().join("2b"), "2\n").unwrap();
        std::fs::write(dir.path().join("2w"), "2 words\n").unwrap();
        std::fs::write(dir.path().join("big"), "a".repeat(12345)).unwrap();
        std::fs::create_dir(dir.path().join("dir")).unwrap();
        let root = format!("{}{MAIN_SEPARATOR}", dir.path().display());
        (dir, root)
    }

    /// Runs `argv`, whose operands are names in the folder `root`. The output has the names
    /// without the folder.
    fn run_in(root: &str, argv: &[String]) -> (String, bool) {
        let mut out = Vec::new();
        let result = run(&config_of(argv), &AtomicBool::new(false), &mut out).unwrap();
        let text = String::from_utf8(out).unwrap().replace(root, "");
        (text, result.all_ok)
    }

    #[rstest]
    #[case::two_files(&["2b", "2w"], BOTH, true)]
    #[case::one_file(&["2b"], "1 1 2 2b\n", true)]
    #[case::one_count_of_one_file(&["-l", "2b"], "1 2b\n", true)]
    #[case::one_count_of_two_files(&["-c", "big", "2b"], "12345 big\n    2 2b\n12347 total\n", true)]
    #[case::a_missing_file_among_others(
        &["missing", "big", "2b"],
        "    0     1 12345 big\n    1     1     2 2b\n    1     2 12347 total\n",
        false
    )]
    #[case::one_missing_file(&["missing"], "", false)]
    #[case::two_missing_files(&["missing", "missing"], "0 0 0 total\n", false)]
    #[case::longest_line_is_not_a_sum(&["-L", "2b", "2w"], " 1 2b\n 7 2w\n 7 total\n", true)]
    #[case::total_never(&["--total=never", "2b", "2w"], " 1  1  2 2b\n 1  2  8 2w\n", true)]
    #[case::total_always(&["--total=always", "2b"], "1 1 2 2b\n1 1 2 total\n", true)]
    #[case::total_only(&["--total=only", "2b", "2w"], "2 3 10\n", true)]
    #[case::total_only_of_one_count(&["--total=only", "-L", "2b", "2w"], "7\n", true)]
    #[case::folder(&["dir"], FOLDER, false)]
    fn operands(#[case] argv: &[&str], #[case] expected: &str, #[case] all_ok: bool) {
        let (_dir, root) = samples();
        let argv: Vec<String> = argv
            .iter()
            .map(|arg| match arg.starts_with('-') {
                true => arg.to_string(),
                false => format!("{root}{arg}"),
            })
            .collect();

        assert_eq!(run_in(&root, &argv), (expected.to_string(), all_ok));
    }

    /// Each record is the bytes between two NULs. A record that starts with a letter or a
    /// digit is a name in the folder.
    #[rstest]
    #[case::two_names(&[], b"2b\x002w\x00", BOTH, true)]
    #[case::no_nul_at_the_end(&[], b"2b\x002w", BOTH, true)]
    #[case::one_name(&[], b"2b\x00", "1 1 2 2b\n", true)]
    #[case::empty(&[], b"", "", true)]
    #[case::empty_with_total(&["--total=always"], b"", "0 0 0 total\n", true)]
    #[case::empty_name(&[], b"\x002b\x00", "1 1 2 2b\n1 1 2 total\n", false)]
    #[case::not_utf8(&[], b"\xff\x00", "", false)]
    fn name_list(
        #[case] flags: &[&str],
        #[case] records: &[u8],
        #[case] expected: &str,
        #[case] all_ok: bool,
    ) {
        let (_dir, root) = samples();
        let mut list = Vec::new();
        for record in records.split_inclusive(|&b| b == 0) {
            if record[0].is_ascii_alphanumeric() {
                list.extend_from_slice(root.as_bytes());
            }
            list.extend_from_slice(record);
        }
        std::fs::write(format!("{root}list"), list).unwrap();
        let mut argv: Vec<String> = flags.iter().map(|flag| flag.to_string()).collect();
        argv.push(format!("--files0-from={root}list"));

        assert_eq!(run_in(&root, &argv), (expected.to_string(), all_ok));
    }

    #[test]
    fn missing_name_list_ends_the_run_with_an_error() {
        let config = config_of(&["--files0-from=no-such-list".to_string()]);

        let error = run(&config, &AtomicBool::new(false), &mut Vec::new()).unwrap_err();

        let text = format!("{error:#}");
        assert!(text.starts_with("wc: cannot open '"), "{text}");
        assert!(text.contains("no-such-list"), "{text}");
    }

    #[test]
    fn closed_pipe_ends_the_run_with_success() {
        let (_dir, root) = samples();
        let file = format!("{root}2b");
        for (argv, budget) in [
            (vec![file.clone()], 4),
            (vec!["--total=only".to_string(), file.clone()], 0),
        ] {
            let mut out = FailAfter::broken_pipe(budget);

            let result = run(&config_of(&argv), &AtomicBool::new(false), &mut out).unwrap();

            assert_eq!(result, RunResult::completed(true), "{argv:?}");
        }
    }

    #[test]
    fn ctrl_c_that_closes_the_output_pipe_ends_the_run_as_interrupted() {
        let (_dir, root) = samples();
        let config = config_of(&[format!("{root}2b")]);
        let flag = AtomicBool::new(false);

        let result = run(&config, &flag, &mut ClosedByInterrupt(&flag)).unwrap();

        assert_eq!(result, RunResult::interrupted());
    }

    #[test]
    fn ctrl_c_ends_the_look_up_of_the_file_sizes() {
        let (_dir, root) = samples();
        let config = config_of(&[format!("{root}2b"), format!("{root}2w")]);
        let entries = [Entry::Named(format!("{root}2b"))];

        let error = number_width(&config, &entries, &AtomicBool::new(true)).unwrap_err();

        assert!(error.is::<Interrupted>());
    }

    #[test]
    fn shutdown_flag_ends_the_run_as_interrupted() {
        let (_dir, root) = samples();
        for argv in [format!("{root}2b"), format!("--files0-from={root}2b")] {
            let mut out = Vec::new();

            let result = run(&config_of(&[argv]), &AtomicBool::new(true), &mut out).unwrap();

            assert_eq!(result, RunResult::interrupted());
            assert!(out.is_empty());
        }
    }
}
