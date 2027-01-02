# Contributing
## Philosophy
Each tool follows a few principles I try to stick to:
- **Do one thing well**: Each tool has a focused purpose
- **Reasonable defaults**: Should work out of the box for common cases
- **Graceful handling**: Proper error messages and cleanup
- **Performance matters**: Use async I/O and parallel processing where it makes sense

## Project structure
The repository is a Cargo workspace. Crates are grouped by role under `crates/`:

1. **Tool crates: `crates/tools/*`**
   - Each CLI tool has its own crate (e.g., `crates/tools/tool-cat`, `crates/tools/tool-jwt`, `crates/tools/tool-csv-split`).
   - Each tool crate contains:
     - `main.rs` (thin entrypoint that orchestrates the tool logic);
     - `cli_utils.rs` (argument parsing/validation and the tool's header printer);
     - `models.rs` (structs and data models);
     - `<tool_name>_app.rs` (the actual tool logic);
     - `readme.md` (manual for the tool);
     - `changelog.md` (per-tool changelog; item 6 below has its rules);
     - `improvements.md` (running list of planned and deferred improvements, where one exists; tools with nothing recorded don't carry an empty file);
     - `Cargo.toml` (tool-specific metadata; dependencies are inherited from the workspace, see below);
     - Additional files as needed to keep things tidy, scoped to the tool.
2. **Library crates: `crates/libs/*`**
   - The name says the kind: a `common-*` lib is general and any tool may use it; a lib named after a tool (`eh-core`, `seal-crypto`) holds that tool's own logic and only that tool uses it. [`crates/libs/README.md`](crates/libs/README.md) has the rules.
   - `crates/libs/common-utils`: general-purpose helpers (datetime, strings, file system, shared constants), kept as dependency-free as possible.
   - `crates/libs/common-utils-ext`: helpers that pull in heavier dependencies and that only some tools need (clipboard, GUID generation, regex sanitizing).
   - `crates/libs/common-cli`: the common CLI arg parser, header formatting, exit helpers, and basic logging used by all tools, and the run loop of the tools that read files and stdin.
   - `crates/libs/common-file-utils`: file-system operations more specialized than the ones in `common-utils`.
   - `crates/libs/common-gui-rune`: the Rune design system shared by the Rune tools (kits, tokens, motion roles, parts, toasts and error details, icons, the system appearance, a window watch, and headless test helpers behind its `test-harness` feature). Its [`DESIGN.md`](crates/libs/common-gui-rune/DESIGN.md) holds the rules every windowed tool follows; a new GUI starts there.
   - `crates/libs/common-serialization-utils`: loads serialized data (JSON) from files into typed objects and saves them back.
   - `crates/libs/common-audio`: decodes a sound (WAV, MP3, FLAC, Ogg Vorbis) and plays it on the default output device. On Linux it needs the ALSA development files (`libasound2-dev`) to build.
   - `crates/libs/common-signal-monitor`: watches for Ctrl+C and runs the tool's graceful-shutdown path.
   - `crates/libs/common-logging-otel`: OpenTelemetry extension for the logging in `common-cli`.
   - `crates/libs/common-mock-data`: the mock-data generators behind `tool-mock`.
   - `crates/libs/common-azure`: Azure credentials, Key Vault secret fetching, and host suffix checks.
   - `crates/libs/common-capture`: the UI-free parts of a capture tool: the record trait, capture filters, live statistics, the cancel wait, and send pacing.
   - `crates/libs/common-capture-store`: what a capture tool keeps on disk: the data folder, the record archive with search and export, the disk-write modes, the secrets store, `config.json`, and the workspace of profiles.
   - `crates/libs/common-capture-cli`: the command-line code that capture tools share: the flag groups, the config home, the terminal renderer, the export command, the profile list, body loading, the template dry run, and the waits around a stop.
   - `crates/libs/common-gui-capture`: the GUI shell that capture tools share: the bridge from the engine to the window, the archive slot, the quit rule, the session log, the profile picker, the connect sheet's shared groups, the message list with its quick search, the inspector, the rules form, the live statistics, the archive search with its bulk export, and the shared parts of a send form.
   - `crates/libs/dep-check-core`: the vulnerability check engine behind `dep-check` and `dep-check-gui`: package input, the OSV.dev, deps.dev, and GitHub Advisory Database sources, the merge, the report, the text renderer, and the saved rate-limit blocks.
   - `crates/libs/eh-core`: the Event Hubs connection, capture engine, message model, and producer behind `eh`.
   - `crates/libs/eh-persistence`: the message archive, search, exporters, and `config.json` handling behind `eh`.
   - `crates/libs/head-tail-core`: the shared engine machinery behind `tool-head` and `tool-tail`.
   - `crates/libs/mqtt-core`: the broker target, message model, subscriber session, publisher, message archive, `config.json`, and profiles behind `mqtt` and `mqtt-gui`.
   - `crates/libs/seal-crypto`: the streaming age encryption engine behind `seal` and `seal-gui`.
   - If more than one tool needs it, it belongs in a `common-*` crate rather than duplicating logic.
3. **Root `README.md` and the website**: a new tool gets a row in the table of the root `README.md`, and an entry in `docs/tools.html`. Keep the two the same: the idea, the interface, STDIN, pipeline, and AI-ready. The name links to `crates/tools/<crate>/readme.md`, and `[Demo]` links to the `#demo` section of that readme. GitHub Pages serves the `docs/` folder as it is, with no build step. [`.demos/README.md`](.demos/README.md#demos-on-the-website) says how to make the videos.
4. **A tool's data**: anything a tool saves for itself goes in its folder in the toolbox home, `~/.rusted-toolbox/<package name>`. Log files get there through `common_utils::file_system::get_app_folder`; saved data takes the folder from `toolbox_home()`, which is `None` with no home folder (data never falls back to the current folder). When a release moves data a tool already saved somewhere else, `common_file_utils::adoption::adopt` moves it from its old default place on start, and the tool logs the outcome with `Adoption::report`. The "Where tools keep their data" section of [`privacy-and-observability.md`](privacy-and-observability.md) lists every tool's data. The same file lists what each tool connects to and sends: update it when a tool gets a new connection or OpenTelemetry export.
5. **Build scripts (`build.sh`, `build.bat`)**: they build the whole workspace in one pass and copy every produced binary into `dist/` (`dist\windows\` on Windows). There is no per-tool list to maintain: a new tool crate is picked up automatically. On non-Windows systems, `cat`, `touch`, `head`, `tail`, and `wc` are built but not copied, since coreutils already provides them.
6. **Changelogs and versions**: the `changelog.md` of a crate has one section for each version of the crate. Do not write an "Unreleased" section in a changelog. Put each entry under the version that publishes it. When the changelog of a crate gets an entry, give the crate a new version in the same change. If the crate already has a version that is new in this workspace version, put the entry under that version. Name the crate with that version in the root `CHANGELOG.md`, in the section of the workspace version.

## Dependencies (centralized)
Dependency versions live in one place: the root `Cargo.toml`.

- **Versions**: declared once under `[workspace.dependencies]`. A crate uses one by referencing it as `dep = { workspace = true }` in its own `[dependencies]`. To add a new external crate, add it to the root table first, then reference it from the tool.
- **Per-crate features** are additive: `clap = { workspace = true, features = ["color"] }` adds `color` on top of the workspace default.
- **Optional deps**: the workspace table cannot mark a dep `optional`, but the member can: `raccoon-otel = { workspace = true, optional = true }`.
- **Shared package metadata** (`edition`, `authors`, `repository`, `license`) lives under `[workspace.package]`; each crate opts in with `edition.workspace = true` and the like. Keep `name`, `version`, and `description` per-crate.
- **Bumping a version** is a one-line edit in the root table. Keep versions current with a periodic `cargo update` / `cargo upgrade`.

## Adding a new tool
1. Create `crates/tools/tool-<name>` with the file layout above. The `crates/tools/*` glob in the root `Cargo.toml` picks it up; no `members` edit is needed.
2. Inherit metadata (`edition.workspace = true`, etc.) and dependencies (`common-cli = { workspace = true }`, ...) from the workspace.
3. Add the tool to the table in `README.md`, to `docs/tools.html`, and to `privacy-and-observability.md`.

## Continuous integration
- `.github/workflows/ci.yml` runs on every push to `master` and every PR: `cargo fmt --all -- --check` and `cargo clippy --workspace --all-targets --locked -- -D warnings` on Linux, plus `cargo test --workspace --locked` on Windows, Linux, and macOS.
- The clippy job of `ci.yml` also checks the code behind crate features, which the workspace runs do not build. Before you open a PR, run its commands for each crate you changed: `cargo clippy -p <crate> --features <features> --all-targets --locked -- -D warnings` and, where the table says so, `cargo test -p <crate> --features <features> --locked`. When your change touches a dependency, also run the `cargo deny` command of the next item.

  | Crates | Features | Runs |
  |---|---|---|
  | `eh-gui`, `mqtt-gui`, `common-gui-rune`, `common-gui-capture` | `demo,test-harness` | clippy and test |
  | `diffcp`, `speak` | `demo` | clippy and test |
  | `alert`, `seal-gui`, `dep-check-gui` | `demo` | clippy |
  | `dep-check-core` | `test-support` | clippy and test |
- `.github/workflows/deps-audit.yml` runs `cargo deny --all-features --locked check advisories sources licenses` (RustSec database, allowed git sources, license allow list; config in `deny.toml`) weekly and whenever a PR, or a push to `master`, touches a manifest, `Cargo.lock`, `deny.toml`, or the workflow itself. A PR run checks the PR's own `deny.toml`, so it is advisory: a change to the license `allow` list or an `exceptions` or `clarify` entry needs the owner's review. A plain `cargo deny check` also runs `bans`, which is not configured and only warns (duplicate crate versions).
- `.github/dependabot.yml` keeps the SHA-pinned actions in the workflows fresh with weekly PRs.
- `.github/workflows/release.yml` runs on `v*` tags: it builds release binaries on each OS and attaches archives to a GitHub Release.
- `.github/workflows/mutants.yml` runs mutation tests of one crate with `cargo-mutants`. It is not a check of a PR: you start it on the Actions page, with the name of the crate and the branch to test. The summary of the run lists each missed mutant, that is, each small change to the code that no test of this crate noticed. A shard fails when it has a missed mutant or a timeout, or when the tests fail without a change. A shard stops after 345 minutes and keeps its results. That limit is too short for a large crate with slow tests, such as `mqtt-gui`. The run uses Linux, so it always reports a mutant in Windows-only or macOS-only code as missed.
- `rust-toolchain.toml` pins the toolchain to a specific version (currently 1.100.1, bumped deliberately alongside a clippy/fmt pass) and ensures `rustfmt` and `clippy` are available.

## Tool structure
1. Tools can print/log information, trace, and warnings, but not errors;
2. If any errors that need to stop the execution happen, return the error to the entrypoint and use `context` (from Anyhow) to add info on what went wrong;
3. If the execution is successful, use `exit_success()`;
4. If the execution fails, use `exit_error()` to exit the app (from the entrypoint file only). When a tool needs specific exit codes, use `exit_with_code()` (all three helpers live in `common-cli`) and document the codes in that tool's readme;
5. The runtime-info header is opt-in: every tool exposes the shared `--app-header` flag, and `common-cli`'s boot path prints the standard header (plus the tool's own config section, when it registers one) only when the flag is passed.

## Coding principles
- Favor small, well-factored modules and explicit types over cleverness.
- Respect existing patterns; follow the repo's conventions over personal preference.
- Functions around 50 LOC when feasible; extract pure helpers for parsing, graph building, and process execution.
- Never use nested ternaries (Rust's `if/else if/else` or match statements keep control flow clear).
- Avoid `unwrap`/`expect` outside test code; propagate with `?` and add `.context(...)` (from `anyhow`) at each level. Workspace libs use `anyhow` just like the tools; a typed `thiserror` enum is warranted only if a crate is published for external consumers or a caller needs to match on failure modes.
- Use the repo's `edition` from `Cargo.toml`; don't change it without approval.
- When defining the CLI options, follow the examples of the other tools.
- `arg_required_else_help = true` belongs only on parsers whose arguments or subcommand are required anyway; it turns an empty argv into help on stderr with exit code 2. Tools where a bare run is the point must not use it: stdin filters read the pipe when given no FILE (`cat`, `head`, `tail`, `wc`, `b64`, `remove-zw`), some tools have a bare default action (`ts` converts "now", `guid` generates one, `gitignore` scans the current dir), and `http-server` serves `.` on its default port. clap keys the check on argv being empty, not on stdin being a terminal, so `producer | tool` counts as "no args" and the pipe breaks.
- With that flag set, `try_parse_from(["tool"])` in a test returns an error (kind `DisplayHelpOnMissingArgumentOrSubcommand`); assert the error kind instead of unwrapping a bare parse, and keep validation tests argv-non-empty (for example, pass one harmless flag).
- Use the default `rustfmt` and `clippy` (there is no custom config); fix all warnings.
- Forbid `unsafe_code` unless an explicit, justified exception is approved.
- Before creating a new tool/utility, check if it is already covered by one of the `crates/libs` crates.
- When planning tests and usages, consider edge cases, but within reason.

## Other
1. YAGNI: Let's try to keep the code simple, adding parallelism and more complex features as the need arises.
2. Be nice.
