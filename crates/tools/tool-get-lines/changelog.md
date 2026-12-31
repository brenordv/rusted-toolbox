# Changelog

## 2.1.1
- After Ctrl+C, the exit code is 130 also when a write to the closed output pipe stopped the search.
  Before, it was 0.
- Internal: `get-lines` takes its run outcome and its exit codes from `common-cli`.

## 2.1.0
- With `--log-to-file`, log files go to `~/.rusted-toolbox/get-lines/logs` (they went to
  `~/.get-lines/logs`). The old folder is not moved, since another program may use that
  name; delete it if it holds only get-lines's logs.

## 2.0.3
- Test suites use the shared `common_cli::test_writers` doubles instead of a private
  failing-writer copy; behavior pinned by the tests is unchanged.

## 2.0.2
- Console mode now treats a closed stdout pipe (for example `get-lines ... | head`) as a clean
  stop with exit `0`, matching the other streaming tools, instead of reporting "failed writing
  to stdout" and exiting `1`. A Ctrl+C interrupt still exits `130` even when the pipe closes
  during the final flush. File mode is unchanged: write and flush failures there still fail
  the run.
- Non-pipe console failures now use the shared broken-pipe helper's wording: writes report
  "failed to write output" (was "failed writing to stdout") and flushes report "failed to
  flush output" (was "failed flushing stdout").

## 2.0.1
- Runtime info lines in the `--app-header` block are now rendered through the shared
  `common-cli` header formatting. The printed bytes are unchanged.
- Added a matcher test pinning that a single non-ASCII term routes all matching through the
  Unicode engine while the ASCII terms in the same set still match.
- Documented the ASCII fast-path caveat (an input character whose Unicode lowercase folds into
  ASCII does not match when every term is ASCII) in the readme's search-terms note.

## 2.0.0
- Refactored to fit the new tooling.
- Replaced the async worker pipeline with a single-pass sequential engine. Output is now 
  written in input order.
- Console output now prints each matching line once, even when it matches several search terms.
  In file mode a matching line is still written to every matched term's file.
- Removed the `-w/--workers` flag. It never parallelized the search, so the "parallel
  processing" behavior it implied did not exist. Invocations that pass it will now error.
- Removed the dead `-d/--hide-runtime-info` flag (use `--app-header` to show the header).
- Exit codes now carry meaning: `0` on completion, `1` on failure, and `130` when the run is
  interrupted with Ctrl+C. Previously every case exited `0`.
- Invalid (non-UTF-8) bytes no longer silently truncate the scan. Such bytes are replaced with
  the Unicode replacement character and the rest of the file is still searched.
- Write and flush failures (for example, a full disk) are now reported and produce a non-zero
  exit instead of a silently truncated output file.
- A single line larger than 64 MiB with no newline now aborts with a clear error instead of
  buffering the input into memory.
- Duplicate search terms are removed, and per-term output filenames that would collide or hit a
  Windows reserved device name are disambiguated so no term overwrites another's output.
- ASCII search terms use a case-insensitive Aho-Corasick fast path. Terms containing non-ASCII
  characters keep the previous Unicode-aware matching. One accepted edge: with ASCII-only terms,
  a character whose Unicode lowercase folds into ASCII (such as 'İ') no longer matches.

## 1.0.2
- Updated dependencies.

## 1.0.1
- Removed emojis. They don't render properly on every terminal.

## 1.0.0
- Initial release.