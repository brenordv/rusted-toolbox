# common-capture-cli

The command-line code that capture tools share: the flag groups, the config home, the terminal
output, and three commands. The `eh` tool and the `mqtt` tool use this lib. The lib knows no
broker and no message type.

| Module | Holds |
|---|---|
| `tool` | `ToolWords` |
| `args` | the shared flag groups and `worded` |
| `home` | `load_home`, `LoadedHome`, and `Saving` |
| `settings` | `export_job`, `merge_disk_storage`, `check_folder`, and the filter builders |
| `render` | `Renderer`, `ExportProgressLine`, the header lines, and the `config.json` notice |
| `export` | `ExportJob`, `ExportStore`, and `run` |
| `profiles` | `ProfileArgs`, `run`, and `list_text` |
| `body` | `load_body`, `BodyFlags`, `ArgText`, and the template helpers |
| `dry_run` | `DryRunJob`, `run`, and `print_renders` |
| `waits` | `open_or_interrupt`, `wait_noting_stop`, and `rate` |
| `outcome` | `RunOutcome`, `ConfigSource`, `rendered_error`, and `env_secret` |

## The words of a tool

Each tool declares one `ToolWords` constant. The shared help and messages take every word that
names the tool or its data from that constant.

| Field | Example for `eh` | Used in |
|---|---|---|
| `name` | `eh` | "not an eh config" and "`eh profile list`" |
| `read_command` | `eh read` | the error for a data folder without an archive |
| `save_flags` | `<target flags>` | the line for a workspace without profiles |
| `unit` | `event` | the dry-run summaries, the dry-run render error, and the template notice |
| `time_verb` | `enqueued` | the help of the six time flags |
| `units` | `events` | the help of the six time flags |
| `data_folder` | `.eh-data` | the default in the help of `-b` |
| `profile_help` | the full sentence | the help of `--profile` |

## Flag groups

A tool flattens the groups that it offers into its own argument structs.

| Group | Flags |
|---|---|
| `BaseDataFolderArg` | `-b`, `--base-data-folder` |
| `ProfileFlag` | `--profile` |
| `TextFilterArgs` | `--dump-filter`, `--filter-regex` |
| `TimeFilterArgs` | `--older-than`, `--older-or-equal`, `--newer-than`, `--newer-or-equal`, `--during`, `--between` |
| `DiskArgs` | `--disk-mode`, `-r`, `--received-msg-path`, `--dump-content-only` |
| `ExportFlags` | `-f`, `--export-format`, `--export-folder`, `--condense-output`, `--include-metadata`, `--use-local-time`, `-i`, `--ignore-export-log` |

`--profile` conflicts with `-b`. `--dump-filter` conflicts with `--filter-regex`. A run takes
one time flag at most.

The groups carry neutral help text. Pass the built command through `worded` to get the help
text of the tool:

```rust
fn command() -> clap::Command {
    worded(CliArgs::command(), &WORDS)
}
```

`worded` changes the help of the six time flags, `-b`, and `--profile`. It finds a flag by its
id, on the command and on each subcommand at any depth. It keeps the order of the flags.

Parse with the command that `worded` returns. `CliArgs::parse()` builds its own command and
shows the neutral help text.

## The config home

`load_home` returns the config home of a run, the recalled config, and a `ConfigSource`.

- Without a profile, the home is the current folder. `load_home` reads its `config.json` only
  when `read_config` is `true`.
- With a profile, the home is the profile folder in the workspace. `load_home` always reads its
  `config.json`.

The tool passes its own loader, so each tool keeps its own validation of the file. A profile
that does not exist is an error unless the run saves it (`Saving::Yes`).

## Settings

- `export_job` builds an `ExportJob` from the flags and the recalled storage settings. A flag
  wins over a recalled setting. The filters come from the flags only.
- `merge_disk_storage` applies `-b` and the `DiskArgs` flags to the recalled storage settings.
- `check_folder` refuses a recalled folder outside the current folder. It reads only the text
  of the setting.
- `time_filter` and `text_filter` build the filters from the flags.

## Terminal output

`Renderer` writes the status line, message lines, and blocks to stdout. It writes notices to
stderr. `Renderer::terminal` asks each of the two streams if it is a terminal:

- On a terminal, the renderer uses colors, and it redraws the status line.
- In a file or a pipe, the text is plain. The last status line appears one time, when the line
  ends.

`Renderer::new` uses the two given writers as terminals. Call `with_err_terminal(false)` if the
writer of the notices is not a terminal.

| Method | Does |
|---|---|
| `status` | redraws the status line |
| `line` | writes one line in place of an open status line |
| `notice` | writes one line to stderr, above the status line |
| `block` | ends the status line, then writes a block |
| `finish_line` | ends an open status line |

`line` returns its error. A closed reader gives the `BrokenPipe` marker of `common-cli`. The
other methods are best-effort: the first failure becomes one warning in the log, and the run
continues. A caller that continues after a failed `line` passes the error to
`note_write_failure`.

The caller escapes the text that it passes. `display` and `item` escape a value for the
terminal.

`ExportProgressLine` draws one progress line and redraws it at most each 250 ms. A file or a pipe
gets only the last text, one time, when the line ends.

`export_header` returns the `--app-header` lines of an export, from the command to the text
filter. A tool adds its own lines after them.

## Commands

- `export::run` exports the archived messages that match the filters of the job. The tool
  passes a function that opens its store, and the store implements `ExportStore`. Ctrl-C stops
  the export between two messages.
- `profiles::run` prints the saved profiles. The tool passes the function that describes a
  profile that loads.
- `dry_run::run` prints the renders of a template and sends nothing. The tool passes the
  largest size of one render, in bytes.

Each command returns a `RunOutcome`. `Completed` maps to exit code 0 and `Interrupted` to exit
code 130 in the tool.

## The body of a send

`load_body` reads the body from the inline flag, from a file, or from stdin (`-`). It refuses a
file or a stdin body that is larger than the given cap. `BodyFlags` holds the names of the two
flags of the tool, for the messages.

`Debug` of an `ArgText` shows only the length of the text.

`compile_template`, `template_notices`, `template_line`, and `template_help` serve the
`--template` flag.

## Waits

- `open_or_interrupt` awaits a connection attempt and drops it when Ctrl-C comes first.
- `wait_noting_stop` awaits work after a stop request. It prints the given notice one time when
  the work is slow to stop.
- `rate` returns the count for each second.

## Environment secrets

`env_secret` reads a secret from an environment variable. A variable that is unset, empty, or
only whitespace counts as absent. The error for a value that is not Unicode names the variable
and never the value.

## Tests in another crate

The `test-support` feature adds `Renderer::into_parts`, `Renderer::write_failed`, and
`ExportProgressLine::into_inner`. Enable it only in `[dev-dependencies]`.
