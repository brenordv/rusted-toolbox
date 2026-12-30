# common-signal-monitor

Ctrl-C (SIGINT) handling for the toolbox's CLI tools, in one call:

```rust
use std::sync::atomic::Ordering;
use common_signal_monitor::setup_graceful_shutdown::setup_graceful_shutdown;

let shutdown = setup_graceful_shutdown(false);
while !shutdown.load(Ordering::Relaxed) {
    // do a unit of work, then re-check the flag
}
```

`setup_quiet_shutdown()` returns the same kind of flag and logs the interrupt at debug
level instead of warn, for a tool that should stop on Ctrl-C without a message.

## Contract

- With `immediate_exit` false (every current caller), the returned `AtomicBool`
  starts `false` and flips to `true` on interrupt. The tool polls it and winds
  down its own work; nothing exits on its behalf.
- The handler sets the flag before it logs the interrupt. The line can be missing when a tool
  ends at once, or when it holds the stdout lock and `--log-to-console` is set.
- With `immediate_exit` true, the handler exits the process itself with code 0,
  via `exit_success()`. Two consequences, both intentional while the mode has no
  callers: a script cannot tell an interrupt from a normal success by exit code
  (`common_utils::constants::EXIT_CODE_INTERRUPTED_BY_USER` exists if that ever
  needs to change), and `Drop` implementations do not run, so buffered state
  such as a `common-logging-otel` `OtelGuard`'s telemetry is lost.
- `setup_quiet_shutdown()` installs the same handler as `setup_graceful_shutdown(false)`
  and returns the same kind of flag; only the interrupt's log level differs.
- The handler installs once per process, whichever function installs it. A second call
  fails to register, and the process exits via `exit_error`, reporting the failure through
  the tool's logging.

`setup_graceful_shutdown` logs the interrupt through `tracing` at warn level, so it lands
on stderr under the default logging configuration (stdout under `--log-to-console`), and
nowhere when logging is disabled or no subscriber is installed yet. `setup_quiet_shutdown`
logs it at debug level, so it shows only with `--log-level debug` or `trace`.
