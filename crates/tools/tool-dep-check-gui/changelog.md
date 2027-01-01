# Changelog

## Unreleased
- Dev-only demo mode (`--features demo`, binary `dep-check-gui-demo`): the window with services
  that make no request and answer every check with a canned report for made-up packages, and
  Rune's agent flags in debug builds. Release builds leave it out. `cargo run -p dep-check-gui`
  still starts dep-check-gui (`default-run`).
- When Rune cannot create the window, dep-check-gui logs the reason and exits with code 1. It
  exited with code 0 and logged nothing.
- Check keeps the keyboard focus while a check runs. The focus used to leave the button.
- The text of each count comes from the shared `common_utils::string_utils::count_phrase`. The window shows
  the same text.

## 1.0.0
- First release: a Rune window over dep-check's engine. Pick an ecosystem, type the packages one
  per line, press Check (or `mod+enter`), and read one row per package with its badge, findings,
  and supply-chain facts, under a line that says what each service did.
- Shares `~/.rusted-toolbox/dep-check/rate-limits.json` with the CLI.
- Logs to `~/.rusted-toolbox/dep-check-gui/logs` at info by default.
