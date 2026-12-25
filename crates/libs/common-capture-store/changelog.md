# Changelog

## 1.0.0
- Initial release: the data folder with its `.gitignore` guard and per-tool file names;
  `open_database`; `Archive<R: CaptureRecord>` with the group-commit writer thread and
  `Archive::write` for a tool's own writes; search with a caller predicate; txt/csv/json export
  through `ExportLayout`, the export log, `export_one`; `DiskWriter`; `SecretsStore` in
  `secret_store`, opened with the tool's names. Lifted from `eh-persistence`.
- `config_file`: `ToolConfigFile`, `StorageSettings`, `read_config`,
  `prepare_save`/`PreparedSave::write`, `ConfigLoad`, `StoredSecret`, `DiskWriteSettings` (with
  `config`), `ExportSettings`. `workspace`: `WorkspaceSpec`, `Workspace`, `ProfileName`,
  `Profile`, `ProfileEntry`, `ProfileState`, `ProfilesAdoption`, `ConfigHome`.
  `SecretsStore::retain`. Lifted from `eh-persistence`.
- `secret_store::open_secrets` opens the secrets file for one function at a time in a process, so
  two threads do not collide on its lock. Moved from `eh-gui`.
