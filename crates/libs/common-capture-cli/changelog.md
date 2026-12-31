# Changelog

## 1.0.1
- Internal: `outcome::RunOutcome` is now a re-export of `common_cli::stream_run::RunOutcome`. The path
  and the variants do not change.
- A dry run that Ctrl+C stops reports the interruption also when the output pipe is already closed.

## 1.0.0
- Initial release. The lib holds the command-line code that capture tools share. The code came
  from `tool-eh`.
- `tool`: `ToolWords`, the words that the shared help and messages take from a tool.
- `args`: the shared flag groups (`BaseDataFolderArg`, `ProfileFlag`, `TextFilterArgs`,
  `TimeFilterArgs`, `DiskArgs`, `ExportFlags`) and `worded`, which gives the flags the help text
  of a tool.
- `home`: `load_home` selects the current folder or a profile and reads its `config.json`.
- `settings`: `export_job`, `merge_disk_storage`, `check_folder`, and the filter builders.
- `render`: `Renderer`, `ExportProgressLine`, the header lines, and the `config.json` notice.
- `export`: `ExportJob`, the `ExportStore` trait, and `run`.
- `profiles`: the `profile list` command.
- `body`: `load_body`, `BodyFlags`, `ArgText`, and the template helpers.
- `dry_run`: `DryRunJob`, `run`, and `print_renders`. A render error names the render with the
  `unit` word of the tool and its index.
- `waits`: `open_or_interrupt`, `wait_noting_stop`, and `rate`.
- `outcome`: `RunOutcome`, `ConfigSource`, `rendered_error`, and `env_secret`.
- `Renderer` and `ExportProgressLine` write no colors and no cursor codes to a file or a pipe. The
  last status or progress line appears there one time, as plain text. `Renderer::terminal` asks
  stdout and stderr separately. `Renderer::with_err_terminal` sets the answer for the notices.
