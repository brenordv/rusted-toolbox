# head-tail-core

Shared engine machinery behind the `head` and `tail` tool crates:

- `count_parser`: the GNU count grammar for `-n`/`-c` values, with sign
  prefixes (`-NUM`, `+NUM`) and multiplier suffixes: `b`, then the scale
  letters `kKmMGTPEZYRQ` with optional `B` (powers of 1000) or `iB` (powers
  of 1024) modifiers. A value too large for 64 bits saturates at `u64::MAX`.
- `io_shared`: the byte-oriented plumbing both engines run on: the backward
  scan that finds where the last NUM items start, chunked copy helpers, the
  per-input run driver with header policy, and the file name header state.
  Re-exports `common-cli`'s broken-pipe helpers so a closed output pipe ends a
  run quietly. It also re-exports these names of `common_cli::stream_run`:
  `Input`, `Interrupted`, `check_shutdown`, `exit_from_result`, `finish_run`,
  `next_chunk`, `probe_seekable`, `resolve_inputs`, and `split_items`.
- `models`: the count and header policy types shared by both tools. Re-exports
  `RunOutcome` and `RunResult` of `common_cli::stream_run`.

The tool-specific pieces (argument surfaces, the head and tail engines,
follow mode) live in `crates/tools/tool-head` and `crates/tools/tool-tail`.
