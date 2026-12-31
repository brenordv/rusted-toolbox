# Changelog

## Unreleased
- `--save-config` keeps the other secrets in the data folder. It removes only a secret that the
  replaced `config.json` used. If `config.json` cannot be written, the stored secrets stay as they
  were.
- Output to a file or a pipe has no colors and no cursor codes. The progress line appears there one
  time, with the last counts. Notices are plain when stderr is not a terminal.
- A failed write to a condensed file (`--condense-output`) leaves the file as it was. It could leave
  a part of a message in a txt or csv file, and a json file that no later export could append to.
- A `config.json` from a newer version gives the error about its schema version, also when it has
  unknown fields.
- The error for an invalid `config.json` hides all of a quoted value that contains an escaped quote.
- The help of `eh export` no longer names `--save-config`, which `export` does not have.
- The error for one failed partition says "partition 3 failed", or "Partition 3 failed before the
  stop" for a run that you stopped.
- `person.birthday` and `commerce.product-description` in a template give correct values, as in
  mock.
- Ctrl+C stops `eh send --dry-run` also with `--log-to-console`.
- Ctrl+C gives `eh send --dry-run` the exit code 130 also when the output pipe is already closed.
- Internal: `eh` takes its exit codes from `common-cli`, and one test starts `eh` through a shared
  helper.

## 2.0.0
- The profile workspace is `~/.rusted-toolbox/eh/profiles` (it was `~/.eh/profiles`), shared
  with eh-gui as before. The first command that uses the workspace (`--profile`,
  `eh profile list`, the menu) moves the whole old `profiles` folder there in one rename and
  logs a warning naming both folders. When it cannot (the old folder is on another drive or is a
  symbolic link), the old folder stays the workspace and every such run warns until it is moved
  by hand; with profiles in both folders the new one is used and every such run warns.
  `EH_WORKSPACE` still wins, and while it is set nothing is moved. Upgrade eh and eh-gui
  together: an older eh-gui keeps reading `~/.eh/profiles`.
- With `--log-to-file`, log files go to `~/.rusted-toolbox/eh/logs` (they went to
  `~/.eh/logs`). The old `logs` folder is not moved; delete it once you no longer need its
  logs.
- With no home folder, locating the workspace fails as before, now also for a home folder that
  is not an absolute path.
- Internal: the command-line code that eh shares with other capture tools moved to
  `common-capture-cli`. The behavior of eh does not change. Log lines from the moved code now
  use the `common_capture_cli::render` and `common_capture_cli::export` targets. A `RUST_LOG`
  filter on `eh` no longer matches them. The warning for a preview line that eh cannot write now
  shows the full error chain (`failed to write output: <io error>`), not the io error alone.
- The help of `eh send` describes `{{sequence}}` as "not a number the service assigns".
- A build of eh alone now wraps its help text at the width of the terminal, as a build of the
  whole workspace already did.

## 1.0.0
- Initial release, replacing `eh-read` and `eh-export` 1.1.0 with one binary: `eh read`
  captures events into a redb archive per data folder, `eh export` writes archived events to
  txt, csv, or json.
- Built on the official Azure SDK (`azure_messaging_eventhubs` 0.16.0): connection string,
  Entra ID (developer tools, managed identity, client secret), and Key Vault auth.
- Time-window and regex filters on both subcommands; `--disk-mode off|immediate|at-end`. The
  timestamp parsing is `shared-eventhub-core`'s, so `--during` with a date alone suggests the
  whole-day window as "from ...T00:00:00Z to ...T23:59:59.999Z".
- `config.json` recall with secrets kept in the data folder's `secrets.redb`;
  `EH_CONNECTION_STRING` and `EH_CLIENT_SECRET` environment variables.
- Exit codes 0 / 1 / 130; a partition that failed during a stopped run exits 1.
- `eh send` publishes one body (`--body`, `--body-file`, or stdin) `-n` times, batched or one
  every `--interval-ms`, with `--partition-key` and `--content-type`. A target recalled from
  `config.json` must be named again (`--namespace` and `-e`) or confirmed with `--yes`. `-g/--consumer-group` is a `read` flag only.
- `eh send --template` treats the body as a template: `{{type option=value}}` placeholders get
  fresh mock values (mock-data-utils) in every event; compile errors name the line and column
  and stop the run before anything is opened. `--dry-run` prints the rendered events instead of
  sending, with no event hub and no `config.json` read. The header gains a Template line and
  `send --help` lists the placeholders. `{{now}}` and `{{utc-now}}` put the time each event is
  built into it (RFC 3339 to the millisecond, local with its offset or UTC with `Z`).
  `escape=json` on a placeholder escapes its value for a JSON string (`"`, `\`, U+0000 to
  U+001F), so a pt-br `D"ávila` stays valid JSON; `send --help` lists it. `{{sequence}}` puts
  in the event's number in the run, from 0 (not the event hub's sequence number), and
  `{{random.guid}}` a random GUID per placeholder.
- The export progress line (and the at-end message file line of `eh read`) is cleared when the
  summary follows, so the final counts print once; a failed export keeps its last counts.
- `--dump-filter` follows eh-gui's keyword rule: each keyword is trimmed and empty items are
  dropped, so a trailing or doubled comma (`--dump-filter error,`) no longer matches every
  message, and a list with no keyword left (`--dump-filter ,`) is refused before anything is
  opened. A keyword filter saved in `config.json` loads through the same rule, and one with no
  keyword left is a `config.json` load error. `--content-type` is trimmed, and a blank value
  sends no content type instead of an empty one.
- `eh send --property KEY=VALUE` (repeatable) adds a string application property to every
  event and `--correlation-id ID` sets its correlation id (trimmed; blank sets none). A malformed
  or repeated property fails before anything is opened, naming the flag's position and never a
  value; neither flag is saved to `config.json` or allowed with `--dry-run`. `--app-header` shows
  the correlation id and up to five property keys.
- Profiles: saved connections in a workspace (`.eh/profiles` in the home folder, or the absolute
  folder in `EH_WORKSPACE`), one folder each with its `config.json` and data folder.
  `--profile NAME` on `read`, `send`, and `export` uses one instead of the current folder's
  `config.json`; with `--save-config` it creates or updates the profile, and a connection string
  given on that run records its namespace and event hub. `eh profile list` shows each profile's
  target and auth. `send` trusts a profile that names its namespace and event hub without
  `--namespace`/`-e`/`--yes`. `--profile` can't be combined with `-b`, `--no-config`, or
  `--dry-run`. Runs without `--profile` are unchanged. `profiles-guide.md` walks through the
  common tasks with examples, in `eh` and eh-gui.
- `eh` with no arguments in a terminal opens a menu: a profile, then read, send, or export with
  that action's main options. It prints the equivalent command and asks before running; Esc
  cancels (exit 0) and Ctrl-C exits 130. In a pipe or a script, a bare `eh` prints the help and
  exits 2.
- `eh send` with the connection string in `EH_CONNECTION_STRING` and an event hub recalled from
  `config.json` is refused unless `-e` names the event hub, the string carries an `EntityPath`,
  or `--yes` confirms: a namespace-level string no longer sends to a hub the folder chose.
- A `config.json` in the current folder may name only plain relative folders for the data
  folder, the export folder, and the received message path. A run that would use an absolute,
  climbing (`..`), or network folder from it is refused before anything is touched, naming the
  flag that sets the folder for one run (`-b`, `--export-folder`, `--received-msg-path`), and
  `--save-config` refuses to save such a folder there. To keep an absolute data folder, pass
  `-b` on each run or keep the setup in a profile, whose `config.json` may name one.
- `eh read -i` moves the checkpoint forward only when it read everything after it. A run whose
  filter starts past the checkpoint stores its events, leaves the checkpoint where it was, and
  logs one warning per partition; the next run without `-i` reads the events in between.
- `eh export` with metadata writes each event's content type, correlation id, and application
  properties: in the txt details, and as `content_type`, `correlation_id`, and
  `properties` (a JSON object) before `message_content` in csv and json. The csv header is now
  `entity_path,partition_id,event_id,timestamp,content_type,correlation_id,properties,message_content`,
  so a condensed csv with the earlier five-column header is refused on append (export to
  another folder or move the file). The message files `eh read` writes with `--disk-mode` are
  the same txt details block, so they gain the three entries too. Exports without metadata are
  unchanged.
- The connection flags' help (`read` and `send`) shows an example value: a connection string
  with `EntityPath=orders` (after the process-list warning), `-e` orders, `--keyvault-url`
  `https://my-vault.vault.azure.net`, `--keyvault-secret` eh-orders, `-g` eh-local.
  `--tenant-id` and `--client-id` name the portal's Directory (tenant) ID and Application
  (client) ID. The menu's two name prompts read "Namespace (e.g.
  my-ns.servicebus.windows.net):" and "Event hub (e.g. orders):". Text only.
- Breaking, from 1.1.0 (the readme has the full table):
  - `eh-read` -> `eh read`, `eh-export` -> `eh export`; shared flags go before the
    subcommand.
  - `-c/--config` -> `config.json` + `--save-config`.
  - `-p -1` -> omit `-p`; `-p` repeats.
  - `-f/--read-to-file` -> `--disk-mode immediate`.
  - default data folder `.eh-read-data` -> `.eh-data`; sled data is not migrated.
  - `-d`, `-x`, `--export-base-data-folder` removed.
  - export `-i/--ignore-checkpoint` -> `-i/--ignore-export-log`.
  - export `-e/--export-folder` -> `--export-folder`.
  - `--include-metadata` takes `true|false`.
