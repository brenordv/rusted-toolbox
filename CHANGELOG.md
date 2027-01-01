# Workspace Changelog

## v16
- Two tests of `diffcp` 1.0.1 hash 50,000 paths in one command. When one of them stops at its time limit,
  its message now says how far the test server got. The message gives the bytes of the list that the
  test server read and the files that it hashed. It also gives the paths whose lines the test server
  wrote to its output. The behavior of the tool does not change.
- Nine crates get a version for entries that their changelogs listed without a version. Earlier builds
  already have these entries, and each line below names the first workspace version that has them.
- `seal-crypto` 2.0.1: the errors for a key that does not parse name the kind of key to use. Key files
  in UTF-16 or with a byte order mark load. The entries are in the builds since v13.
- `alert` 1.1.1 exits with code 1 when Rune cannot create the window. It also has a demo mode for
  development only. Each entry is in the builds since v11 or v13.
- `eh` 2.0.1 has fixes for `--save-config`, for output to a file or a pipe, and for Ctrl+C in
  `eh send --dry-run`. Each entry is in the builds since v13 or v14.
- `mock` 2.3.1 has fixes: `--min` and `--max` accept a negative number after a space, and a closed
  output pipe gives exit code 0. The entries are in the builds since v13.
- `mqtt` 3.0.1: Ctrl+C stops `mqtt publish --dry-run` also with `--log-to-console`. The exit code is 130
  also when the output pipe is already closed. The entries are in the builds since v14.
- `speak` 2.0.1 has a demo mode for development only, and fixes for the window and for the message
  about a missing speech server. Each entry is in the builds since v11, v13, or v14.
- `eh-gui` 2.1.0: the forms scroll in a short window, and the inspector shows a JSON body with line
  breaks and indentation. Many log lines carry `common_gui_capture::...` targets. Each entry is in the
  builds since v11 or v13.
- `https` 2.10.0: with `--host 0.0.0.0` or `--host ::`, the startup banner lists the addresses of the
  machine. The server logs one line for each request at the default log level. The entries are in the
  builds since v13.
- `seal-gui` 3.1.0 takes dropped files on Linux with Wayland, and the form fills the window. When you
  close the window during a job, `seal-gui` finishes the job. The entries are in the builds since v13.

## v15
- New tool `diffcp` 1.0.0: it copies files and folders from this machine to a remote machine over SSH.
  It does not need the `ssh` program. It can copy only what changed, check the copies on the server,
  upload up to 8 files at the same time, and show a progress bar.
- New direct dependencies: `russh` 0.67.1 and `russh-sftp` 4.0.0 for SSH and SFTP, `rpassword` 8.0.0 for
  the password question, and `sha2` 0.11.3 for the hashes. On Windows, `diffcp` also names `aws-lc-rs`
  1.20.0, so that a build of `diffcp` alone does not need the NASM assembler.
- `common-utils` 3.2.0 has `string_utils::count_phrase`, the text of a count with its noun. It comes from
  `dep-check-core`, which is 2.0.0 because this public function is gone there. `dep-check` 1.1.1,
  `dep-check-gui` 1.0.1, and `diffcp` use it, and no output changes.
- `common-file-utils` 2.5.0 has the text for a file or folder that cannot be read. It comes from `lookup`,
  and `diffcp` uses it too. The output of `lookup` 3.3.1 does not change.
- `common-cli` 1.11.0 has the test helpers `LogCapture`, `free_port`, `CLOSED_PORT`, and `send_ctrl_c` in
  place of the copies in other crates. The tests of `common-gui-capture` 1.0.1, `mqtt-core`, `eh`, `eh-gui`,
  `https`, and `mqtt` use them.

## v14
- New tool `wc` 1.0.0, a port of GNU wc: it counts the lines, words, characters, and bytes of files.
  The Linux and macOS scripts leave it out, as they do for `cat`, `head`, `tail`, and `touch`.
- New direct dependency: `unicode-width` 0.2.3, for the display width that `wc -L` prints.
- `seal` 2.0.1: Ctrl+C on a pipe into `seal encrypt -o FILE` exits with 130 and removes the file
  with part of the data. Before, `seal` kept that file and exited with 0.
- `rxget` 1.2.1 exits with 130 when Ctrl+C ends its input. Ctrl+C also stops `rxget` and the dry
  runs of `eh` and `mqtt` when `--log-to-console` is set.
- `head` 1.3.2 and `tail` 1.4.2 exit with 130 when Ctrl+C ends their input. Before, the exit code
  was 0. Ctrl+C also stops them when `--log-to-console` and `--log-level debug` are set.
- After Ctrl+C, `head`, `tail`, `rxget`, `get-lines` 2.1.1, `seal`, and the dry runs of `eh` and `mqtt`
  exit with 130 also when the output pipe is already closed. Before, the exit code was 0.
- Ctrl+C ends `pingx` 2.1.1 and `netquality` 3.1.1 with exit code 130. Before, the exit code was 0.
  A script that starts one of them must accept 130.
- A closed output pipe does not stop `csvn` 2.1.1: it completes the file and exits with 0. Before, the
  file had only part of the rows. `pingx` exits with 0 on a closed output pipe and not with a panic.
- The run loop that `head` 1.3.2 and `tail` 1.4.2 share moved from `head-tail-core` 1.1.1 to the new
  module `stream_run` of `common-cli` 1.10.0. The error lines of that loop now use the log target
  `common_cli::stream_run`.
- `cat` 2.1.1 uses the same run loop. `get-lines` 2.1.1, `csv-split` 3.1.2, `seal`, `rxget`, and
  `common-capture-cli` 1.0.1 use the run outcome of `common-cli` in place of their own copies. `eh`
  takes its exit codes from `common-cli`. `csvn` and `csv-split` show their progress through the new
  module `status_output` of `common-cli`. The tests of six tools, `remove-zw` 2.3.1 among them, start
  their tool through one shared helper. The tests of `csvn`, `dep-check`, and `speak` use the shared
  `FailingReader` in place of their own failing readers.

## v13
- `https` 2.9.0 now supports in-browser media playback for media files.
- `https` lists the addresses of the machine at startup when `--host` is `0.0.0.0` or `::`
  (new dependency: `if-addrs` 0.16.0).
- `dep-check` 1.1.0 and `dep-check-core` 1.1.0 check the packages of a project's lock and
  project files: `--file <PATH>` for one file, `--all` for every file under the current folder,
  and `--follow-links` to follow links in that scan (new dependencies: `toml` 1.2.3 and
  `roxmltree` 0.21.2).
- New general lib `common-capture` 1.0.0 holds the capture filters, the live statistics, the
  cancel wait, and send pacing that `eh-core` had. `eh-core` is 2.0.0 and builds on it.
- New tool-owned lib `mqtt-core` 1.0.0 holds the MQTT broker target, the message model, the
  subscriber session, and the publisher. `mqtt` takes its reconnect backoff from it.
- New general lib `common-capture-store` 1.0.0 holds the data folder, the record archive with
  its search and export, the disk-write modes, and the secrets store that `eh-persistence` had. `eh-persistence`
  is 3.0.0 and builds on it.
- `common-capture-store` also holds the `config.json` reading and saving and the workspace of
  profiles that `eh-persistence` had. A tool gives its marker, its schema version, and its
  workspace names.
- `mqtt-core` also holds the message archive of mqtt, the layout of an exported message, the
  search by topic filter, the `config.json` of a profile, and the workspace of profiles. It
  builds on `common-capture-store`.
- New general lib `common-capture-cli` 1.0.0 holds the command-line code that `eh` had and
  other capture tools need: the shared flag groups, the config home, the terminal renderer, the
  export command, the profile list, body loading, the template dry run, and the waits around a
  stop. `eh` builds on it, and its behavior does not change.
- `mqtt` 3.0.0 replaces its command line: `read` stores every message in a local archive,
  `export` writes the archive to txt, csv, or json files, `publish` replaces `post` and `send`,
  and `profile list` lists the saved profiles. It adds TLS, `MQTT_PASSWORD`, saved profiles,
  text filters, message files, templates, and dry runs. The 2.x flags `-o` and `-a` and the
  commands `reads`, `post`, and `send` are removed. The changelog of `mqtt` lists every breaking
  change.
- `common-capture-cli`: a render error of a template dry run names the render with the unit word
  of the tool (`event 0` for `eh`, `message 0` for `mqtt`). The text of `eh` does not change.
- New general lib `common-gui-capture` 1.0.0 holds the GUI shell that `eh-gui` had and other
  capture tools need: the bridge from the engine to the window, the archive slot, the quit rule,
  the session log, the profile picker, and the shared groups of the connect sheet. It also holds
  the message list with its quick search, the inspector, the live statistics, the archive search
  with its bulk export, and the shared parts of a send form. `eh-gui` builds on it.
- `common-gui-rune` 1.5.0 holds the design parts of a workspace window that `eh-gui` had: the
  tokens, the parts, the pane rule, the toasts, the error details sheet, and the Lucide icons.
  Its `DESIGN.md` has a section with the rules of a workspace window. The changelog of `eh-gui`
  lists the visible changes of its window and the new targets of its log lines.
- New tool `mqtt-gui` 1.0.0: a desktop window for MQTT brokers, built on Rune. It connects with the
  engine of `mqtt`, stores every message in the same archive, and opens, saves, and creates the
  same profiles. A live list shows the messages, with a quick search, an inspector, statistics, and
  read rules. It also searches the archive, exports the matches to txt, csv, or json files, and
  publishes messages. Its readme has a recorded demo, which `.demos/record.sh gui` records.
- The six windowed tools, `common-gui-rune`, and `common-gui-capture` build on a newer version of
  Rune: rev `e21fa62461c44817237c911f565ca0e07113b33e` of the fork `brenordv/rune` (branch
  `fe9b5cf-fixes`, tag `fe9b5cf-fixes-1`). It is the official rev `fe9b5cfd` plus one commit, which
  makes `TextEdit::is_pristine` false after an edit of plain text. The other fixes of the old fork
  are in the official version now.
- Rune is the only git source of the workspace, and the root `Cargo.toml` patches no crates.
  `Cargo.lock` holds 878 packages, where it held 1,017.
- The workspace turns off the default features of `rune` and lists the ones that the tools use. A
  comment in the root `Cargo.toml` gives the reason for each part that stays off.
- `deny.toml` allows the font license OFL-1.1 for the crate `rune-text-fonts` only. It no longer
  allows `anomalyco/rune` as a git source. Its comment lists the three checks of a Rune update.
- The new Rune keeps a cache of compiled graphics code outside `~/.rusted-toolbox`. The file
  `privacy-and-observability.md` names the folders. The cache holds no data of the user.
- `alert`, `speak`, `seal-gui`, and `dep-check-gui` log the reason and exit with code 1 when Rune
  cannot create their window. They exited with code 0 and logged nothing.
- `eh-gui` exits with code 1 when Rune cannot create its window. It exited with code 0.
- `seal-gui` finishes a running job after you close its window. The close used to stop the job.
- The form of `seal-gui` fills the window at its opening size. It used to leave a wide margin on each
  side.
- `seal-gui` takes files that you drop on its list on Linux with Wayland.
- The Files tab of `seal-gui` shows the title "Output" once. It used to show it twice.
- The readmes of `seal`, `seal-gui`, and `seal-crypto` describe the post-quantum keys of `seal` 2.0.0,
  and so does the help of `seal`. They still described the X25519 keys of the earlier versions.
- `seal` and `seal-gui` say why they refuse an older X25519 key. The error used to call it invalid and
  asked for an `age1...` value, which an older key already is.
- In `eh-gui`, Tab in the connection sheet no longer goes to the notifications. Alt+T does.
- `common-file-utils` 2.4.1: on Windows, a save no longer fails when another program has the old
  file open for a moment. The tool tries for half a second to replace the file. This applies to
  each tool that saves through `common-file-utils`.
- `common-mock-data` 4.0.1: the `sequence` line of the template help names no service. The help
  of `eh send` and of `mqtt publish` shows the new line.
- The demos of `mqtt`, `seal`, `mqtt-gui`, and `seal-gui` show the current versions of these tools.
  The `demo` feature of `common-gui-rune` also turns on `rune/keys-overlay`, because
  `.demos/record.sh gui` needs it.
- `https` prints one line for each request: the client, the method, the path, the status, the size, and
  the time to the answer. `--log-level error` hides these lines.
- `https` stays up when a client stops a zip download, and it logs the stop. A zip whose build fails
  no longer opens as a complete archive. The entries of a zip keep the times of their files.
- `https` on Windows answers a network path, a drive path, or a file stream in a URL with 404. Such a
  path could make the machine contact another computer. An `index.html` that links to a file outside
  the served folder is not served.
- `https` prints an error and exits with code 1 when its port is in use. It redirects `/folder` to
  `/folder/` when the folder has an index file, so the relative links of the page work. The links of a
  listing stay on the server when the path starts with more than one slash.
- `dep-check` reads every version that a `.csproj` or `.props` file can set for a package, also
  versions of `Update` items, versions under a condition, and `PackageVersion` items in the project
  file. It could report such a project as clean. A version in an MSBuild property, or for a wildcard
  or a list of packages, counts as not checked (exit code 3).
- `mqtt read` stores the messages that wait in one step, so it keeps up with a faster topic. Its summary
  says how many times the connection dropped.
- `mqtt publish` closes its connection before it exits. On Windows, messages with QoS 0 could get lost.
- `eh`, `eh-gui`, `mqtt`, and `mqtt-gui`: saving a profile keeps the stored secrets of the other
  profiles in the same data folder. Two `mqtt` profiles there with the same broker and user name share
  one password. Two `eh` profiles there that use a connection string, or the same client id, share one
  secret. Passwords for IPv6 brokers no longer share a name, and stored passwords still work.
- `eh` and `mqtt`: the peak rate uses periods of 500 ms or more, or the average rate when that is
  higher. Output to a file or a pipe has no color codes. A failed write leaves a condensed txt, csv, or
  json file as it was.
- `eh-gui`: a read goes on when you remove its end time or move it into the future during the run. Each
  section keeps its scroll position, Escape closes an open popover, and the toolbar says why Connect
  is disabled.
- `eh-gui` and `mqtt-gui`: Return in a field of the archive search starts the search. When a save or the
  export of one message fails after you close the window, the window opens again with the error.
- `eh-gui` and `mqtt-gui`: the notifications no longer cover the buttons at the bottom of the connection
  sheet. The Preview column hides when the list is too narrow for it. A tile shows a count of a million
  or more in a short form, such as `395.1M`, with the whole number in its tooltip.
- `mqtt-gui`: a publish uses the password that you connected with, also when a save of an older one ends
  later.
- `seal-gui`: two files of one run no longer replace each other in the output folder. The second file
  fails, and the row names the output. With Overwrite off, a file whose output existed before the run
  is skipped, also when that output is in the list.
- `seal watch` exits with code 1 when its folder disappears. `seal` refuses `--app-header` and
  `--log-to-console` when the data goes to stdout. `seal` and `seal-gui` read key files in UTF-16 and
  key files that start with a byte order mark.
- `speak`: the first-run text and the agent skill name a command that works. Copy the skill again.
- `mock` takes negative values for `--min` and `--max`, and a birthday matches the age.
- `mock` and `dep-check` no longer panic when the reader of their output closes the pipe.
- All tools: `--log-to-console` writes color codes only to a terminal, and it respects `NO_COLOR`.
- The root readme starts with a table of the tools: the idea, a link to the demo, the interface, and whether
  the tool reads STDIN, fits in a pipeline, and is ready for an AI agent. The license section is gone from
  the readme. `LICENSE.md` does not change.
- The root readme no longer says that you can compare fingerprints in `whisper`. The tool does not show the
  fingerprint of the other person, so use it on a network that you trust.
- New page `privacy-and-observability.md`: where the tools connect, where they keep their data, and how to
  use OpenTelemetry. The section "Where tools keep their data" of the root readme moved to it.
- New script `convenience-build-windows.ps1`: it builds the tools on Windows and puts them on the PATH of
  the user.
- New website in `docs/`, for GitHub Pages: a landing page, a page with all the tools, and a page that goes
  from a problem to the tools that solve it. It uses no other host, no cookies, and no analytics.
- Dependency bumps: `rusqlite` 0.43.0 to 0.44.0, `walkdir` 2.5.1 to 3.1.1, `tokio` 1.54.1 to
  1.55.0, `zip` 9.9.0 to 9.10.1, `rustls` 0.23.47 to 0.23.49, `uuid` 1.29.3 to 1.30.0,
  `unicode-segmentation` 1.13.3 to 1.14.0, and patch releases of 12 more crates. A full
  `cargo update` moves the locked transitive crates too. `serde_json` stays at 1.0.154 with an
  exact pin, because `hurl` 8.1.0 does not compile against a newer release.
  `deny.toml` ignores the three `serde_json` advisories until the pin lifts.
- `deny.toml` no longer ignores RUSTSEC-2026-0387 (`crypto-bigint`) and RUSTSEC-2026-0620
  (`curve25519-dalek`). `Cargo.lock` holds only fixed versions of both crates.
- Toolchain pin moved from Rust 1.99 to 1.100.1. `azure_messaging_eventhubs` moves from 0.16.0
  to 0.17.1, which needs Rust 1.100.

## v12
- `seal-crypto` 2.0.0 moves to `age` 0.13.0's hybrid post-quantum keys (`age::pq`):
  identities are `AGE-SECRET-KEY-PQ-1...` and public keys `age1pq1...`. `seal` and `seal-gui`
  refuse the X25519 keys their earlier versions made, so files sealed to those keys need the
  previous release (or the `age` CLI) to decrypt.
- `netquality` 3.1.0 takes `reqwest` from the workspace: `cfspeedtest` 2.3.1 builds on
  `reqwest` 0.13, so the crate's own 0.12 pin is gone.
- Dependency bumps: `age` 0.12.1 to 0.13.0 (`seal-crypto`), `windows` 0.62.2 to 0.101.0
  (`common-gui-rune`), `cfspeedtest` 2.2.2 to 2.3.1 (`netquality`), `zip` 9.8.2 to 9.9.0,
  `rustls` 0.23.46 to 0.23.47, and `rstest` 0.29.0 to 0.29.1.

## v11
- Every tool has a recorded demo. Each of the 28 terminal tools' readmes has a Demo section with
  a GIF, and so do the four desktop tools (`alert`, `dep-check-gui`, `eh-gui`, `seal-gui`);
  speak's readme shows its window too. The root README's Demos section links all of them, and
  the three hand-made mp4s it embedded are gone.
- `.demos/record.sh` records the demos, each from a throwaway copy of the tool's `.demo` folder
  with an empty home and an allowlisted environment: VHS tapes for the terminal tools, a
  Playwright clip that walks `https`'s listing and downloads a zip (Playwright 1.65.1 pinned in
  `.demos/browser`), and `record.sh gui`, which runs a windowed tool's demo binary headless
  through Rune on Windows (Git Bash) and turns its video into a GIF. `.demos/README.md` has the
  rules. The manual Demos workflow (`demos.yml`) records the tapes and clips on ubuntu-latest
  and uploads the GIFs as an artifact; it never commits.
- `speak`, `alert`, `seal-gui`, and `dep-check-gui` get dev-only demo binaries behind a `demo`
  feature, left out of release builds, each running the real window: `speak-demo` calls no
  server and plays nothing, `alert-demo` shows a fixed message with no sound, `seal-gui-demo`
  runs the real worker over a settings file in a temporary folder, and `dep-check-gui-demo`
  makes no request and answers each check with a canned report for made-up packages.
  `common-gui-rune` gains `window::run_demo` behind its own `demo` feature for them. CI
  lints every demo feature and runs speak's demo tests.
- `default-run` keeps `cargo run -p <tool>` on the tool itself in `speak`, `alert`, `seal-gui`,
  `dep-check-gui`, and `eh-gui`; eh-gui's had failed since its `eh-gui-demo` binary was added.
- `csv-split` 3.1.1's progress line counts the parts it wrote: when the rows divided evenly
  into parts it showed one more than there were (`Files:4` for three), and `Files:1` for empty
  input.
- `imgx` 2.2.1's progress bars stop at 100% (a job ended between 125% and 150%) and fit an
  80-column terminal: a 20-cell bar, and a status message cut to the width that is left.
- `head` 1.3.1 and `tail` 1.4.1 stop on Ctrl+C without printing a warning, as GNU head and
  tail do; exit code 130 and the `--log-level debug` line stay. `common-signal-monitor` 1.1.0
  gains `setup_quiet_shutdown` for them; the other tools keep the warning.
- `whurl` 3.3.0 finds `requests/` in the current folder too, as its readme said. When the
  current folder's and the binary's collections both hold the requested file, it asks which to
  run, or stops outside a terminal; `WHURL_REQUEST_HOME` still picks one outright. Its readme
  drops the Windows build step that pointed Cargo at hurl's GitHub tag, since the workspace
  takes hurl 8.1.0 from crates.io.
- `deny.toml` ignores RUSTSEC-2026-0620 (curve25519-dalek 4.1.3's AVX-512 backend). The crate
  arrives through `age` 0.12.1's `x25519-dalek` 2, and no `age` release reaches the fixed 5.1
  line. The backend compiles only on a nightly rustc, and `rust-toolchain.toml` pins stable.

## v10
- Library crates follow one naming rule, written up in `crates/libs/README.md`: `common-*` for
  libs any tool may use, and `<tool>-*` for libs that hold one tool's own logic. Eight libs are
  renamed and keep their versions: `cli-signal-monitor` is now `common-signal-monitor`,
  `logging-otel` is `common-logging-otel`, `mock-data-utils` is `common-mock-data`,
  `shared-azure` is `common-azure`, `shared-crypto` is `seal-crypto`, `shared-eventhub-core` is
  `eh-core`, `shared-eventhub-persistence` is `eh-persistence`, and `shared-head-tail` is
  `head-tail-core`. Log targets follow the crate names, so a `RUST_LOG` filter written for
  `shared_eventhub_core` needs `eh_core` now.
- New library `dep-check-core` 1.0.0, the engine of `dep-check` and `dep-check-gui`: it asks
  OSV.dev, deps.dev, and the GitHub Advisory Database (unauthenticated, under its 60-an-hour
  limit) about one ecosystem's packages (Cargo, NuGet, PyPI, npm, RubyGems), checks a package
  given without a version at its latest one, merges the advisories and supply-chain facts into
  one report, and saves rate-limit blocks in `~/.rusted-toolbox/dep-check/rate-limits.json`.
- New tool `dep-check` 1.0.0: checks one ecosystem's packages (arguments or stdin) against
  OSV.dev, deps.dev, and the GitHub Advisory Database and prints the report as text or JSON;
  exit 0 nothing found, 1 vulnerable, 2 usage error, 3 some packages unknown or not checked, 4
  no service answered.
- New tool `dep-check-gui` 1.0.0: the same check in a Rune window (pick the ecosystem, paste
  the packages, press Check, read one row per package), sharing the CLI's rate-limit file.
- `common-gui-rune` 1.4.0 gains `parts::list_box` (with `ListRows`, `ListHeight`, and
  `list_height`) and `parts::badge` with `BadgeTone`, moved from seal-gui with their tests;
  `seal-gui` 2.0.1 uses them, with nothing changed on screen.
- `dep-check-core` can check offline against OSV.dev's per-ecosystem dumps: it downloads one on
  request into an SQLite store under `~/.rusted-toolbox/dep-check/offline/`, with progress, and
  uses it for the packages OSV.dev did not answer or instead of every service, with a clean
  result only while the data was confirmed current in the last 7 days (48 hours offline only).
  The workspace table gains `semver` and `pep440_rs` for its version ordering. The CLI and the
  window keep checking online until their own phases add the controls.

## v9
- `eh-gui`'s connection sheet has a muted hint under each sign-in field saying what goes in it,
  with an example value where one helps, and a line under Sign-in method and Azure credential
  saying what the picked option does. Text only: no field, check, or saved value changed.
- `eh`'s connection flags (`read` and `send`) show an example value in their help, and the
  menu's namespace and event hub prompts give one too. Text only.
- GUI revamp, shared layer: `common-gui-rune` 1.2.0 gains `Theme`, the parts `action_row`,
  `choice_switch`, `reveal`, and `section_header`, the keys `area_chord` and `type_newline`,
  `motion::CONTROL_PAIR`, `window::run_watched` and `report_failure`, and more headless test
  helpers; its focus rings and badge labels are in the contrast test. `common-cli` 1.9.0 gains
  `gui_boot::boot_gui`, the logging boot every window uses, which also logs a panic. `speak`
  1.2.1 and `alert` 1.0.2 use them in place of their own copies (speak's `mod+1`/`mod+2` now
  ignore a held key); `eh-gui` 1.0.4 re-exports the two parts and the token that moved.
- `eh-gui` 1.0.5 takes its theme, section switch, Send action row, section chords, newline key,
  control spring pair, and logging boot from the shared layer; its section chords now ignore a
  held key, and the Send action row is 52 pt tall, the shared row's minimum. `common-gui-rune`
  1.2.1 keeps a growing status centred in `action_row`.
- `seal-gui` 2.0.0 runs on Rune: a tabbed window with the Text tab built (Direction, input,
  recipients or identity file, output, Seal or Unseal), status lines instead of toasts, one
  background thread that always answers, and info-level file logging that never holds the
  text or a key. `shared-crypto` 1.1.0 gains `keys::create_identity_file`, which creates an
  identity file only if none is there.
- `seal-gui` Files tab on Rune: a file list that takes dropped files and grows with the window,
  per-row badges and messages, a counted status line with a summary, and Output next to each
  input or in a chosen folder; only regular files join the list.
  `common-gui-rune` 1.3.0 gains `drop_fill`, a drop-target fill that keeps captions at 4.5:1.
- `seal-gui` Keys tab on Rune: the recipient book with an add form and a confirm before a
  delete, key generation with an in-window confirm before an identity file is replaced, and the
  log folder. The settings file is saved on each change, with a caption on every tab while it
  cannot be.
- egui leaves the workspace: with seal-gui on Rune, nothing uses `egui`, `eframe`, `rfd` (Rune
  brings its own file dialogs), or the `common-gui` library, so the four are removed, along
  with the `epaint_default_fonts` license exception in `deny.toml`. Every windowed tool
  (eh-gui, seal-gui, speak, alert) now builds on Rune.
- `seal-gui` Files list builds only the rows in view: with 2,000 files, a frame after a file
  event takes under 1 ms (it took 80 ms) and a frame while scrolling about 1.5 ms. Each row
  shows its path on one line, cut in the middle when it does not fit, with the whole path in a
  tooltip. Adding files checks for duplicates against a set, not row by row.
- Tools keep their data under `~/.rusted-toolbox/<tool>`. `common-utils` 3.0.0's
  `get_app_folder` returns `~/.rusted-toolbox/<name>` (it returned `~/.<name>`), so every
  tool's log files go to `~/.rusted-toolbox/<tool>/logs`; old log folders are left where they
  are. Every tool gets a minor bump for it (seal-gui stays at 2.0.0). `speak` 2.0.0 keeps its
  settings in `~/.rusted-toolbox/speak` and moves them there from
  `~/.rusted-toolbox/tool-speak` on its first start. `common-file-utils` 2.4.0 gains
  `adoption::adopt`, which moves a tool's data from its old default place once (a hard link or
  a rename, never a copy, never over existing data, never a symbolic link) and reports what it
  did. Workspace dependency added: `same-file` 1.0.6, already in the tree through `walkdir`.
  The root readme has a "Where tools keep their data" section.
- The rest of the tools' data moves under `~/.rusted-toolbox`, each moved from its old default
  place on start with a warning. `seal-gui` 2.0.0 keeps its settings in
  `~/.rusted-toolbox/seal-gui` (they were in the OS config folder, `%APPDATA%\seal` or
  `~/.config/seal`) and moves only a file carrying seal's marker. `eh` 2.0.0 and `eh-gui` 2.0.0
  share the profile workspace `~/.rusted-toolbox/eh/profiles` (it was `~/.eh/profiles`);
  `shared-eventhub-persistence` 2.0.0's `Workspace::locate` moves it and returns what it did,
  and `EH_WORKSPACE` still wins. `netquality` 3.0.0's default database is
  `~/.rusted-toolbox/netquality/netquality.db` (it was beside the executable); nothing moves
  while a journal file sits beside either database, and running netquality instances should be
  stopped before the first start. `common-file-utils` 2.4.0 gains `adopt_in_use` for that guard.

## v8
- New library: `common-gui-rune` 1.0.0, the tool-neutral part of eh-gui's Rune design system
  (kits and surface ladder, tokens, motion roles, parts, the system appearance, a window watch
  for small apps, and headless test helpers behind its `test-harness` feature), moved out of
  `eh-gui` (now 1.0.1, no behavior change) so other Rune tools share one copy.
  `common-utils` 2.3.0 gains `string_utils::display_line` and `error_preview`, also moved from
  eh-gui.
- New tool: `speak` 1.0.0 (`crates/tools/tool-speak`) sends text, from its argument or a piped
  stdin, to a text-to-speech server and plays the audio it answers with. The server address is
  asked on the first run in a terminal and kept in `~/.rusted-toolbox/tool-speak/config.json`;
  no flag sets it. An agent skill ships beside it (`crates/tools/tool-speak/skill/SKILL.md`).
- New library: `common-audio` 1.0.0 decodes a sound (WAV, MP3, FLAC, Ogg Vorbis) and plays it
  on the default output device. Workspace dependency added: `rodio` 0.23.0 (features
  `playback`, `wav`, `mp3`, `flac`, `vorbis`). On Linux the build now needs the ALSA
  development files (`libasound2-dev`): CI and the release workflow install them, and
  `convenience-build-ubuntu.sh` leaves the tools that play sound out, with a warning, when it
  cannot.
- `common-serialization-utils` 1.2.0 gains `save_object_to_json_file` (pretty JSON, written
  atomically).
- New tool: `alert` 1.0.0 (`crates/tools/tool-alert`) shows a window above other windows with
  a message, an optional title, and an optional sound, and returns when the user closes it.
  `alert --gui` opens a tester for it. An agent skill ships beside it
  (`crates/tools/tool-alert/skill/SKILL.md`). It plays sound through `common-audio`, so
  `convenience-build-ubuntu.sh` leaves it out with `speak` when the ALSA files are missing.
  `common-utils` 2.4.0 gains `string_utils::display_lines`, moved from `eh-gui` (now 1.0.2, no
  behavior change), which cleans the alert's message.
- `speak` 1.1.0 adds `-g`/`--gui`: a window with a Compose area (the text, a button per vocal
  reaction that types its tag at the caret, Generate, Play) and a Settings area that saves the
  server address, method, model, voice, and reaction list. A first run with `--gui` opens on
  Settings. `common-gui-rune` 1.1.0 gains `parts::line_field` (a labelled single-line field
  whose key handler runs before the field's), `appearance::set_appearance`,
  `window::gpu_hint`, and `keys::{is_chord, is_newline}`; `alert` 1.0.1 and `eh-gui` 1.0.3 use
  them in place of their own copies. The one visible change: Shift+Return types a line break
  in the alert tester's Body.
- `speak` 1.2.0: the window's Settings area has a Server field and an Endpoint field where it
  had one URL field. Save joins them into the settings file's one `url`, so the file and the
  command line are unchanged.

## v7
- Rebuilt the Azure Event Hubs tooling on the official `azure_messaging_eventhubs` SDK and a redb
  archive:
  - New tool: `eh` 1.0.0 (`crates/tools/tool-eh`), one CLI with `eh read` (capture into the local
    archive), `eh export` (txt, csv, or json), and `eh send` (one body sent `-n` times, batched
    or one every `--interval-ms`; `--template` placeholders that get fresh mock values in every
    event; `--dry-run` prints the rendered events instead of sending; `--property` and
    `--correlation-id` on every event). Profiles are saved connections in a workspace
    (`.eh/profiles` in the home folder, or the folder in `EH_WORKSPACE`): `--profile NAME` uses
    one and `eh profile list` shows them. `eh` with no arguments in a terminal opens a menu.
  - New tool: `eh-gui` 1.0.0 (`crates/tools/tool-eh-gui`), a desktop app on Rune with a Read
    section (live capture, statistics, quick filter, inspector), an Export section (archive
    search by time window and text or regex, results loaded as you scroll, export of one message
    or of every match with live counts and cancel), and a Send section (body editor, templates,
    pacing, correlation id and properties). The connect sheet has a Profile picker over the
    workspace `eh` uses, and Save as profile saves the form as a new one.
  - New libraries: `shared-azure` (credentials and Key Vault secrets), `shared-eventhub-core`
    (message model, capture filters, the capture engine, statistics), and
    `shared-eventhub-persistence` (redb archive, checkpoints, export log, exporters, config.json
    and the secrets file).
  - Removed: `tool-eventhub-read` (`eh-read`), `tool-eventhub-export` (`eh-export`), and the
    `shared-eventhub` library. Data captured by `eh-read` 1.1.0 (sled) is not migrated; the last
    released 1.1.0 binaries still read it.
- Workspace dependencies added: `azure_core` 1.2.0-beta.2, `azure_identity` 1.1.0-beta.2,
  `azure_messaging_eventhubs` 0.16.0, `azure_security_keyvault_secrets` 1.1.0-beta.2,
  `azure_core_amqp` 1.2.0-beta.3 (test fixtures only), `redb` 5.0.0, `async-trait` 0.1.92
  (`shared-azure`), `inquire` 0.9.5 (`eh`'s menu, crossterm backend only), `rustls` 0.23.46
  (`shared-eventhub-core` sets the process crypto provider), `windows` 0.62.2 (eh-gui
  reads the Windows appearance through `UISettings`), and `rune` and `rune-kit` as git
  dependencies pinned to a fork (`brenordv/rune`, rev `6cf05a0ee0f445c25a33ceeede066b78bd73ef6a`):
  anomalyco/rune's rev `c4eda05889c984fff91ccd906e3c00cdfc4cae24` plus fixes for Windows dead
  keys, blank lines in a field's accessible text, and `TextEdit::is_pristine` after an edit of a
  plain field. Removed: `azeventhubs`, `sled`, and `rand06-compat`.
- Major dependency bumps: `rsa` 0.9.10 to 0.10.0 (`whisper`), `jsonwebtoken` 11.1.0 to 12.0.0
  (`jwt`), `rusqlite` 0.41.1 to 0.43.0 (`netquality`), `rfd` 0.17.2 to 0.18.0 (`seal-gui`),
  `notify` 8.2.2 to 9.0.0 with `notify-debouncer-full` 0.7.0 to 0.8.0 (`seal`'s watch mode), and
  `rstest` 0.28.0 to 0.29.0 (tests).
- `url` 2.5.8 to 2.5.9 for RUSTSEC-2026-0592 (a stack overflow in `Url::origin()` on nested
  `blob:` URLs); `form_urlencoded` moves to 1.2.3 with it.
- Rune's `[patch.crates-io]` block (forks of `winit`, `wgpu-hal`, `parley_engine`, and
  `accesskit_windows` at anomalyco/rune's rev `c4eda05`) is copied into the root `Cargo.toml`
  and applies to the whole workspace, `seal-gui`'s eframe stack included. `wgpu-hal` stays at
  Rune's 30.0.1.

## v6
- Updated dependencies.

## v5
- Normalized CLI configuration for the tools, so they will show help when arguments are required, but were not provided.
- Write via temp file routine was promoted from an `imgx` routine to a shared logic in common-file-utils.
- Updated `imgx` tool to use this new shared routine.

## v4
- Updated Rust from edition 2021 to 2024.

## v3
- Went through every active crate (the 21 tools plus the 9 non-eventhub libs) fixing bugs, adding
  tests, and bringing each readme and changelog in line with what the code actually does. Every
  touched crate got a version bump; the notable ones are `common-file-utils` 1.0.0 -> 2.0.1 and
  `common-cli` -> 1.4.1.
- Notable fixes:
  - `tool-qrcode`: Wi-Fi payloads backslash-escape reserved characters, and the password is
    masked in the header and redacted from debug logs.
  - `tool-http-server`: fixed an XSS hole in the directory listing; entry names are HTML-escaped
    and hrefs percent-encoded.
  - `tool-whisper`: incoming frames are capped at 64 KiB, and send/receive errors show up as
    `[system]` chat lines instead of killing a thread silently.
  - `tool-netquality`: OpenTelemetry export is wired through `logging-otel`; the endpoint value
    is never logged.
  - `tool-jwt`: an `exp` outside the representable timestamp range is reported as invalid instead
    of silently treated as expired just now.
- `whurl` 3.0.0: `run` and `dry-run` flatten the shared `common-cli` flags. Breaking: the runtime
  header is now opt-in via `--app-header`.
- `whurl` 3.1.0: per-entry elapsed-time display with repeat-hit deltas and a `--test` elapsed
  column; `# @include:[env=NAME]` per-include environment overrides; inline variable feeds
  (`# @include path -> { k=v, ref={{name}} }`); an in-run cache so a duplicated `$shell(...)`
  expression executes once per run; the readme documents `$shell` as the secret-fetch path.
  Stress/load support (issue 40) stays a recorded spec, deferred.
- `common-cli` 1.4.0 added the `CommonToolArgsNoVerbose` boot variant (whurl's migration path);
  1.4.1 hardened `--log-to-file` on Unix (logs dir 0o700, file 0o600, pre-existing files tightened
  on open).
- `touch` 2.1.0: `-d` accepts the POSIX `YYYY-MM-DDThh:mm:SS[.frac][Z]` forms and honors offsets,
  the `-t` century pivot follows POSIX (69), and argument errors print instead of exiting silently.
- New tools: `head` and `tail` (both 1.1.0), GNU ports built on the new `shared-head-tail` lib.
  They speak GNU's count grammar (lowercase `k`/`m`, `B`/`iB` modifiers on every scale letter),
  saturate oversized counts instead of erroring, follow files by polling with rotation detection,
  and exit 0/1/130. Like `cat` and `touch`, they stay out of the Unix bundles and convenience
  installs so they never shadow the system binaries.
- New tool: `rxget` 1.0.0 pulls regex-matched values out of text files, with a bytes-level line
  engine, self-contained glob expansion, per-file or per-run uniqueness, and `-H` filename
  prefixes.
- `remove-zw` 2.1.0: `--check` reports findings without rewriting and exits diff-style (0 clean,
  1 findings, 2 error); `--keep-bom` preserves a leading UTF-8 BOM.
- `common-cli` 1.5.0: new `broken_pipe` module so tools exit cleanly when stdout closes early;
  `head`, `tail`, and `rxget` use it. 1.7.0 made the shared `--app-header` block broken-pipe
  safe for the whole fleet and added the `test_writers` module, which replaced the private
  failing-writer test doubles eleven crates carried.
- `csv-split` 3.0.x: the file splitter formerly named `split` (the old name shadowed coreutils
  `split`). A failed part flush exits 1 instead of passing for a success, and every stdout
  print in the tool is broken-pipe safe.
- `https` 2.2.0 through 2.4.2: file responses stream in 64 KiB chunks with HTTP Range support
  (206/416), directories download as streamed zip archives (`?download=zip`, bounded memory,
  at most 4 concurrent builds), HEAD answers with GET's headers, files carry
  `Last-Modified`/`ETag` validators with `If-Range` and conditional-GET 304 handling, a
  symlink alias can no longer expose hidden entries without `--serve-hidden`, and the startup
  prints are broken-pipe safe.
- `https` 2.5.0: the directory listing got its 📁/📄 glyphs back and links zip downloads
  directly: a "download this directory" link on every listing page and a `zip` link on every
  subdirectory row. `?download=zip` stays the scripting form.
- `https` 2.6.0: listings download selections: a checkbox per entry plus a "Download selected as
  .zip" button, backed by repeatable `pick` query parameters
  (`?download=zip&pick=src&pick=readme.md` works from curl too). Picks are direct children only,
  validated all-or-nothing before the response starts, capped at 512, with symlinks not
  selectable and hidden entries still behind `--serve-hidden`.
- `https` 2.7.0: the listing header carries a select-all checkbox that ticks or clears every
  entry at once. It is driven by the page's one static script (nothing is interpolated into
  it), never submits a form field of its own, and stays hidden when JavaScript is off.
- `rxget` 1.1.0: a `-` target reads standard input, mixing with files and patterns.
- `tail` 1.3.0: GNU's obsolete first-argument forms (`tail -5`, `tail +20lf`) are accepted,
  matching `head` 1.2.0's obsolete-form support.
- `netquality` 2.1.4: the Telegram bot token renders as `<redacted>` in every Debug output,
  the docs steer token delivery to the config file, and a failed Telegram send is recorded on
  the `netquality.notification` span.
- `gitignore` 2.1.2 prunes ignored directories during the scan walk; `imgx` 2.1.3 encodes to a
  temp file and renames over the destination so a failed encode cannot truncate an existing
  image.
- Reworked the release workflow: each platform publishes one zip per tool
  (`rusted-toolbox_<platform>_<tool>-<version>.zip`) plus an `all` bundle, the Unix bundles skip
  the ported tools, builds run `--locked`, a single publish job uploads everything, and every
  action is pinned to a commit SHA. The release now runs the test suite before packaging, and
  `rust-toolchain.toml` pins Rust 1.98 instead of floating on stable.
- Doc-currency audit across every active crate: 11 readmes corrected against the actual flags and
  output (a `-L` short flag pingx never had, whisper's log-level examples, timestamp's header
  block, and others).
- `cargo test --workspace` now runs 1444 tests.
- Added an `improvements.md` to every active crate: a running list of planned and deferred
  improvements.
- `gitignore` 2.1.0: new `--ai` flag and AI-agent footprint detection (`.claude`, `.cursor`,
  `.windsurf`, and friends) queue the upstream `Global/Agents.gitignore` artifacts template, so
  local agent state stays out of git; Cursor detection moved off the third-party `oslook`
  template. This absorbs what was left of the retired `tool-aiignore`.
- Updated the root `README.md` (trimmed the tool list to the 23 tools that still exist, removed
  dead demo links) and `CONTRIBUTING.md` (current `crates/libs` layout, real exit-code
  convention), and added this changelog entry.
- The macOS/Ubuntu convenience installers now skip all four ported Unix tools (`cat`, `head`,
  `tail`, `touch`); they only skipped `cat` and `touch`, so a convenience install shadowed the
  system `head` and `tail`. Pruned eleven `[workspace.dependencies]` entries no crate uses
  (`async-trait`, `bytes`, `dialoguer`, `futures`, `log`, `notify`, `proc-macro2`, `quote`,
  `shell-words`, `syn`, `tokio-stream`).
- The macOS convenience installer caught up with the Ubuntu one: fast-forward-only pull (a
  diverged clone now fails loudly instead of merging), clone detection via `.git`, explicit
  git/curl checks with install hints, and per-shell rc-file handling for the PATH update. Also
  dropped a leftover placeholder from its usage comment.
- Left the EventHub crates (`tool-eventhub-read`, `tool-eventhub-export`, `shared-eventhub`)
  untouched; they are on hold.

## v2
- Splitting the code in `shared` crate into smaller, specialized crates, and also removing the crate `shared`, since it is no longer needed.
- Removed the following tools: `ai-tool-chatbot`, `ai-tool-how`, `tool-aiignore`, and `tool-distro-cc`. 
- Removed the `ai-macros`, and `ai-shared` lib crates.

## v1

First release after the major refactor. This version reorganizes the whole
workspace, modernizes the dependency tree, and adds CI/CD.

### Repository structure
- Split the flat `crates/<name>` layout into `crates/libs/*` for the library
  crates (`ai-macros`, `ai-shared`, `shared`, `shared-eventhub`) and
  `crates/tools/*` for the 27 binary tools.
- Rewrote the root workspace manifest and every per-crate `Cargo.toml` to point
  at the new paths.
- Updated `build.sh`, `build.bat`, and the macOS/Ubuntu convenience build
  scripts for the new layout.
- Revised `README.md` and `CONTRIBUTING.md` to match the new structure.

### CI/CD
- Added GitHub Actions workflows for CI (`ci.yml`) and release (`release.yml`).
- Pinned the toolchain with `rust-toolchain.toml`.

### Dependencies
- Bumped the workspace dependency set to current versions, including the major
  upgrades `fake` 4 -> 5, `hurl`/`hurl_core` 7 -> 8, `jsonwebtoken` 9 -> 11,
  `rand` 0.9 -> 0.10, `ratatui` 0.29 -> 0.30, `reqwest` 0.12 -> 0.13, `syn`
  2 -> 3, `rusqlite` 0.38 -> 0.40, `string-interner` 0.19 -> 0.20, and
  `surge-ping` 0.8 -> 0.9, plus many minor and patch bumps across the tree.
- Made `reqwest` 0.13 the workspace default. `tool-netquality` pins `reqwest`
  0.12 to stay compatible with `cfspeedtest`.

### Code updated for the new dependency APIs
- `tool-jwt`: decode via `jsonwebtoken`'s `dangerous::insecure_decode`, dropping
  the manual validation and algorithm-list setup.
- `tool-mock` and `tool-whurl`: moved from `rand::Rng` to `rand::RngExt` for the
  `rand` 0.10 API.
- `tool-whurl`: switched `follow_location` to the `hurl` 8
  `FollowLocation`/`CredentialForwarding` API.