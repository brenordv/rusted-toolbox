# Changelog

## 1.1.1
- The handler sets the flag before it logs the interrupt. Before, a tool that held the stdout lock
  with `--log-to-console` never saw the flag, and Ctrl-C had no effect.

## 1.1.0
- New `setup_quiet_shutdown()`: the same Ctrl-C handler and flag as
  `setup_graceful_shutdown(false)`, with the interrupt logged at debug instead of warn, so the
  default logging prints nothing. Both functions go through one installer. The handler's body
  is a private function the tests drive without a signal: one test checks each level's line and
  that both set the flag (`tracing-subscriber` joins the dev-dependencies for it).

## 1.0.2
- The interrupt message is logged at warn instead of error ("Shutdown signal received,
  stopping"): a Ctrl-C is a requested stop, and warn keeps it visible at the tools' default
  level. The leading newline and `[X]` marker are gone; the newline came after
  the log prefix, so it never moved the message off a progress line.

## 1.0.1
- Wrote the readme, which was an empty file: polling contract, `immediate_exit`
  semantics (exit 0, skipped `Drop` and its telemetry-loss consequence), and the
  once-per-process constraint.

## 1.0.0
- Shutdown messages now go to stderr instead of stdout, keeping stdout a clean
  data channel for piped consumers.
- Handler installation failures carry context and print the full error chain.
- Removed the `cargo new` scaffolding (`add` and its test).
- Added crate and function documentation and the first real test.
- Initial release: Ctrl-C graceful-shutdown helper.