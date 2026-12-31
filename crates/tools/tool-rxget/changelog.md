# 1.2.1
- Ctrl+C on a pipe into `rxget` exits with 130. Before, `rxget` took the end of the pipe for a
  normal end and exited with 0.
- Ctrl+C also works with `--log-to-console`. Before, it had no effect.
- After Ctrl+C stops the scan, the exit code is 130 also when the output is already closed. Before,
  it was 0. When the reader of the output stops while `rxget` still writes, the exit code is 0.
- Internal: `rxget` takes its run outcome from `common-cli`, and its tests start it through a shared
  helper.

# 1.2.0
- With `--log-to-file`, log files go to `~/.rusted-toolbox/rxget/logs` (they went to
  `~/.rxget/logs`). The old folder is not moved, since another program may use that name;
  delete it if it holds only rxget's logs.

# 1.1.0
- Stdin input via the `-` target convention: the exact argument `-` reads standard input at
  its position in the target order, mixing freely with files and patterns. It labels as
  `standard input` in `-H` prefixes and diagnostics, `unique-per-file` treats the stream as
  one file, repeated `-` arguments dedup to one read, and the 8 MiB line cap applies. Targets
  are now an enum internally, so stdin can never collide with a real file named `-` (still
  reachable as `./-`).
- Test suites use the shared `common_cli::test_writers` doubles instead of a private
  failing-writer copy; behavior pinned by the tests is unchanged.

# 1.0.1
- Target dedup keys on parsed path components instead of the raw path string, so a file named
  both literally and via a glob counts once on Windows too (the glob expansion spells the
  separator as `/` while the literal uses `\`, which the old string compare treated as two
  files). Dedup stays lexical: symlinked or `..`-relative spellings still count separately.

# 1.0.0
- Initial release.
- Extracts regex-matched values from text files, one per line: group 1 when the pattern has
  capture groups, the whole match otherwise, every non-overlapping match per line.
- Three modes: `all`, `unique-per-file`, `unique-per-run` (first occurrence wins).
- Self-contained wildcard expansion (`*`, `?`, `[ab]`, `{a,b}`, `**`) on every platform;
  case-insensitive on Windows, case-sensitive elsewhere.
- `-H/--with-filename` prefixes each value with its source file.
- Bytes-level matching (invalid UTF-8 passes through), one sequential pass per file, 8 MiB
  line cap with per-file containment.
- Exit codes: 0 completed (even with no matches), 1 any target or file failure, 130
  interrupted.
