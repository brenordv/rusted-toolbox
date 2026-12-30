# Changelog

## 2.1.1
- Internal: `cat` uses the run loop of `common-cli`, which `head`, `tail`, and `wc` also use. Two
  texts change. The error for a file that cannot be opened is now `cannot open 'x' for reading`.
  Before, it was `failed to open 'x'`. The error lines for a file and the debug line for a closed
  output pipe now use the `common_cli::stream_run` log target. A `RUST_LOG` filter on `cat` no longer
  matches them.

## 2.1.0
- With `--log-to-file`, log files go to `~/.rusted-toolbox/cat/logs` (they went to
  `~/.cat/logs`). The old folder is not moved, since another program may use that name;
  delete it if it holds only cat's logs.

## 2.0.3
- The test suite uses the shared `common_cli::test_writers::FailAfter` double instead of a
  private byte-budget failing-writer copy; the behavior pinned by the tests is unchanged.

## 2.0.2
- Broken-pipe handling now comes from `common_cli::broken_pipe` (the local `BrokenPipe` marker
  and `write_out`/`flush_out` copies are gone). Behavior is unchanged: `cat big | head` still
  ends quietly with exit 0.

## 2.0.1
- Added tests for `CatConfig::from_args` flag expansion (`-A`, `-e`, `-t`, and `-b` with `-n`), the `needs_line_processing` truth table, parse-to-run coverage for `-b` and `-A`, and combined `-n -s` and `-n -E` runs.
- Readme: corrected the `-L disabled` claim to the actual `--log-level disabled` flag (there is no `-L` short form) and added a command-line options section covering the tool flags, the shared flags, and the accepted no-op `-u`.

## 2.0.0
- Refactored to fit the new tooling
- Rewrote the formatting path as a byte-oriented chunk scanner: it handles non-UTF-8 input, preserves carriage returns, and runs in bounded memory regardless of line length.
- Buffered and locked stdout for the whole run, building each input chunk in a reusable buffer written in one call, so the formatting modes keep throughput close to a plain copy instead of a syscall per character.
- `-b` no longer prints spaces before a blank line; a blank line is now empty, matching `GNU cat`.
- `-E` prints `$` only when a newline is present, so an unterminated final line gets no `$`; `\r\n` renders as `^M$`.
- Line numbering and blank-line squeezing carry across files, so `cat -n a b` and `cat -s a b` number and squeeze continuously.
- A missing or unreadable file is reported, and the run continues with the remaining files, exiting non-zero at the end.
- A closed output pipe (`cat big.txt | head`) ends the run quietly with exit 0 instead of reporting a writing error. This diverges from `GNU cat`, which exits 141 from SIGPIPE; re-raising the signal is not portable to Windows.

## 1.0.1
- Updated dependencies.

## 1.0.0
- Initial release.