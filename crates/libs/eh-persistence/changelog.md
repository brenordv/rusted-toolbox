# Changelog

## 3.0.0
- Breaking: `paths`, `search`, `ExportFormat`, `ExportOptions`, `ExportOutcome`,
  `DiskWriteMode`, and `DiskWriteConfig` moved to `common-capture-store`.
  `DataPaths::archive_db`, `secrets_db`, and `ensure_base` take the tool's names (`EH_TOOL`), and
  eh's paths are unchanged. `SearchPage` is generic. `DEFAULT_DATA_FOLDER` is at the crate root,
  with `EH_TOOL` and `EH_KEYS`.
- Breaking: `SecretsStore` moved to `common_capture_store::secret_store`, and
  `SecretsStore::open` takes the tool's names. The `secrets` module is now `secret_names`, with
  `CONNECTION_STRING_SECRET` and `client_secret_name`. The secrets file and its format are
  unchanged.
- Breaking: `workspace`, `CONFIG_FILE_NAME`, `ConfigLoad`, `StoredSecret`, `DiskWriteSettings`,
  and `ExportSettings` moved to `common-capture-store`. `ConfigLoad`, `ProfileEntry`, and
  `ProfileState` are generic over the config. `Workspace::locate` takes `EH_WORKSPACE`,
  the spec that replaces the `WORKSPACE_ENV` constant.
  `ToolConfig` implements `ToolConfigFile`. `config.json` and profile folders are unchanged.
- The workspace's debug line on skipped folders and the adoption report now come from
  `common_capture_store::workspace`. The text is the same, but a `RUST_LOG` filter on
  `eh_persistence` no longer selects them.
- `MessageStore` is built on `Archive<CapturedMessage>`. Its methods and the archive format are
  unchanged.
- `MessageStore::search_where` and `MessageStore::export_where` take one more condition on the
  messages. `search` and `export` are the same calls with no condition.
- Log lines from the archive writer, opening and closing the archive, exports, disk writes, and
  creating the data folder now come from `common_capture_store::archive::writer`,
  `common_capture_store::archive`, `common_capture_store::export`,
  `common_capture_store::export::disk`, and `common_capture_store::paths`. The messages and
  fields are the same, but a `RUST_LOG` filter on `eh_persistence` no longer selects them. The
  bind log lines come from `eh_persistence::store::eh_writes`.
- An error from a read or a write of the archive's meta table has one more cause in its chain:
  the library names the meta key (`Failed to write 'namespace' to the archive's meta table`)
  below the eh message. The first line of the error is the same.
- An archive read that stops because its task panicked reports
  `Reading the archive stopped unexpectedly`.
- `save_config` removes only a secret that the replaced `config.json` used in the same data folder.
  It deleted every other secret in the data folder, also the secrets of other configs.
- When `config.json` cannot be written, `save_config` puts the secrets file back as it was.

## 2.0.0
- Breaking: `Workspace::locate` returns the workspace with a `ProfilesAdoption`, and the
  default workspace is `<home>/.rusted-toolbox/eh/profiles` (it was `<home>/.eh/profiles`).
  Profiles only in the old folder are moved there in one rename (`common-file-utils`'s
  `adoption::adopt`); when they cannot be, the old folder stays the workspace. The adoption is
  `None` under `EH_WORKSPACE`, which still wins and is never moved. `ProfilesAdoption::report`
  logs the outcome at `warn`. A home folder that is not an absolute path is refused like a
  missing one.
- `Workspace::locate_with(variable, home)` is `locate` with the variable's value and the home
  folder given.

## 1.0.0
- Initial release: redb message archive per data folder (bound to one event
  hub) implementing `MessageSink` with a group-commit writer thread, archive
  search by time window and text, txt/csv/json exporters with an export log,
  the disk-write modes (`WritingSink`), and `config.json` with a separate
  secrets store.
- `ExportFormat::extension` is public, for naming a single-message export.
- A data folder that already holds files is used only when its `.gitignore`
  is eh's own `*`; config load errors redact the name in "unknown field" and
  "unknown variant" messages; `ExportOutcome::cancelled` says whether an
  export stopped early on its cancel flag; `resolve_target_with` and
  `needs_stored_secret` resolve a target from given secrets and read the
  secrets file only for the ones missing; `ToolConfig::engine_config` maps a
  config's capture settings and a resolved target to the engine's run
  settings.
- The archive binding records the event hub's creation time and refuses a hub
  of the same name created at another time, naming both times, or one created
  more than a minute after the archive's earliest event (a deleted and
  recreated hub). Archives bound earlier record the time on their next bind;
  older builds ignore it and bind by name.
- `ToolConfig::missing_client_secret` names the client whose secret a resolved target lacks,
  `ToolConfig::disk_write_config` builds a capture run's disk-write settings for a data folder,
  and `DataPaths::export_dir` places the export folder in the data folder (an absolute one as
  given).
- `workspace`: the folder of saved connection profiles (`Workspace::locate` reads `EH_WORKSPACE`
  or uses `<home>/.eh/profiles`), `ProfileName` (a name safe as a folder on every platform),
  finding a profile ignoring case, listing profiles without a log line per profile, and
  `ConfigHome`, whose `data_paths` places a relative data folder inside a profile folder.
- `ConfigHome::uses_recalled_folder` says whether a home uses a folder its `config.json` names:
  any folder under a profile, only a plain relative one under the current folder.
- `MessageStore::write_failure` returns why a handle's writes fail (the failed batch's cause or
  the writer thread's), set before the failed batch is answered, and
  `MessageStore::is_last_handle` says whether a close on the handle would release the archive.
  The dev-only `test-support` feature makes `store::test_support` public (`failing_store`,
  `store_with_dead_writer`) for other crates' tests.
- Exports with metadata carry the event's content type, correlation id, and application
  properties: after the capture time in the txt details block (line breaks, the other line
  separators, and backslashes written as escapes), and the columns `content_type`,
  `correlation_id`, and `properties` (a JSON object) before `message_content` in csv and json. The csv header changed with it, so a condensed csv
  that has the earlier five-column header is refused on append by the header check; a condensed
  json file takes the new rows. `WritingSink`'s message files use the same details block and
  gain the three entries. Exports without metadata are unchanged.
- Dependency: `redb` 5.0.0.
