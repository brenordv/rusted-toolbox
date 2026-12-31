# common-cli

Shared command-line machinery for the toolbox:

- `CommonToolArgs`: the common CLI flags every tool flattens in (log level and
  channels, header toggle, verbose mode), plus `app_boot_up` to initialize
  logging and print the runtime header.
- `CommonToolArgsNoVerbose`: the flatten shape for a tool that owns its own
  verbosity flag (a `-v` count, say) and derives its own default log level.
  No `--verbose`, and `--log-level` is optional: `app_boot_up_with_level`
  takes the tool's derived level and an explicit `--log-level` overrides it.
- `AppLogger`: the tracing bootstrap behind both boot paths.
- `gui_boot::boot_gui`: the boot for a tool that opens a window. The file sink is on whatever
  `--log-to-file` says, the tool's level applies unless `--log-level` says otherwise, and a
  panic is logged (thread, location, message) before the hook installed before it runs.
- `tool_exit_helpers`: process exit helpers with consistent exit codes.
- `broken_pipe`: a `BrokenPipe` marker plus `write_out`/`flush_out` wrappers so a
  streaming tool can treat a consumer-closed pipe as a clean end of output
  (exit 0) instead of a write error.
- `stream_run`: the run loop of the tools that read files and stdin. It has the
  input operands, chunk reads that watch for Ctrl+C, a loop that continues after
  a failed input, and the mapping to the exit codes 0, 1, and 130.

The flag definitions live in the clap derives (see any tool's `--help`); the
per-item contracts live in this crate's rustdoc.

## Logging contract

- Diagnostics go to stderr by default, so stdout stays a clean data channel for
  piped consumers. `--log-to-console` opts into stdout with the timestamped
  format.
- Log lines have color only when their stream is a terminal and `NO_COLOR` is
  unset or empty. The log file never has color.
- The configured `--log-level` yields to `RUST_LOG` when that variable is set.
  The exception is `--log-level disabled`, which silences everything and
  overrides `RUST_LOG`.
- Under `CommonToolArgsNoVerbose`, the level a tool derives from its own flags
  is the weakest layer: an explicit `--log-level` beats it, and `RUST_LOG`
  beats both (with the same `disabled` exception).
- A tool can show one log target at its own level while the configured level is
  `warn` (`AppLogger::show_target_at_warn`).
- `--log-to-file` adds an append-mode file layer under the tool's `logs`
  subfolder in the toolbox home (`~/.rusted-toolbox/<tool>/logs`);
  `--rotate-log-file-by-day` puts the date in the filename. On Unix the logs folder is created 0o700 and the file is kept 0o600
  (a pre-existing wide file is tightened on open); on Windows the file inherits
  the user profile's ACL.