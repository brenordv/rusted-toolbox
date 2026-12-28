# common-capture-store

What a capture tool keeps on disk: the data folder, the archive of captured records with its
search and export, the disk-write modes, the secrets store, `config.json`, and the workspace
of profiles. The archive is a
[redb](https://github.com/cberner/redb) 5.0.1 database. The eh tool uses this lib: `eh`,
`eh-gui`, and `eh-persistence`.

| Module | Holds |
|---|---|
| `names` | `ToolNames`, `KeyNames`, and `display_source` |
| `paths` | `DataPaths` and `plain_relative` |
| `database` | `open_database` |
| `archive` | `Archive`, `ArchiveSpec`, `ArchiveTxn`, `Applied`, `ArchiveView`, and `MetaRead` |
| `search` | `SearchQuery`, `SearchCursor`, `SearchPage`, and `RecordPredicate` |
| `export` | the export types, `ExportLayout`, `write_record_file`, and `DiskWriter` |
| `secret_store` | `SecretsStore` and `open_secrets` |
| `config_file` | `ToolConfigFile`, `read_config`, `prepare_save`, `PreparedSave`, `SecretsInUse`, `StoredSecret`, and the storage settings |
| `workspace` | `WorkspaceSpec`, `Workspace`, the profile types, and `ConfigHome` |
| `test_support` | archives and a secrets file that fail on demand, `raw` table access, and `secret_names` (feature `test-support`) |

## Names

A tool gives the lib two sets of names.

- `ToolNames` holds the names of the two binaries and the two file names in a data folder.
  Error messages and the name of the writer thread use the binary names.
- `KeyNames` holds the words for the two parts of a record key. An error message shows a key
  as `partition 3, sequence 42` when the names are `partition` and `sequence`.

`display_source` returns the source part of a key for an error message. It writes line breaks
as escapes, and it cuts the text at 200 characters and adds `...`.

## Data folder

```
<base>/
├── .gitignore         # "*", written when the folder is created or empty
├── <archive file>     # the name in ToolNames
├── <secrets file>     # the name in ToolNames
└── <inbound folder>/<YYYY-MM-DD>/...   # disk-write dumps
```

`DataPaths` is the only code that knows this layout. `archive_db` and `secrets_db` take the
`ToolNames`, so two tools can share one data folder and keep their own files. `inbound_dir`
and `export_dir` put a relative folder in the data folder, and keep an absolute folder as
given.

`ensure_base` creates the folder and its `.gitignore`. The `.gitignore` contains `*`, so
`git add .` never adds the archive or the secrets file. `ensure_base` refuses a folder that
holds files unless its `.gitignore` is that same `*`.

On Unix the folder is 0o700, and the redb files and the dump files are 0o600. `open_database`
tightens an existing file before redb reads it. On Windows the files take the access rules of
the parent folder.

## Secrets store

`SecretsStore` keeps a tool's secret values in the secrets file, a redb database that maps a
name to a value. `SecretsStore::open` takes the `ToolNames`, so each tool has its own file.

- The file is not encrypted. It keeps secret values out of `config.json` and out of git.
- On Unix only the owner can read the file.
- The file is locked while it is open. Open it for one read or one write, then drop it.
- In a program with more than one thread, use `open_secrets`. It gives the store to a function, and
  a second call waits until the first one closes the file. It blocks the thread.
- `remove` deletes a value, but it does not scrub the freed bytes from the file.
- `retain` deletes each value whose name is not in the given set. It changes only the file of
  this tool. Do not use it in a save: more than one `config.json` can use the file.

## config.json

`config.json` recalls the settings of a tool. The config type of a tool implements
`ToolConfigFile`, which gives the marker of the tool and its schema version. The file holds
the marker in `"tool"` and the version in `"schema_version"`.

`read_config` returns a `ConfigLoad`:

| Value | Condition |
|---|---|
| `Missing` | the folder has no `config.json` |
| `Foreign` | the file does not hold the marker of this tool, or it is not JSON |
| `Loaded` | the file holds the marker, the version, and a valid config |

A file with the marker and a different schema version is an error that names the two
versions, also when the file has fields that this version does not know. A file with the
marker that is not a valid config is an error. That error never shows a quoted value or an
unknown name from the file: the lib replaces each one with `<redacted>`. A number or a boolean
of the wrong type stays in the error.

A save has three steps. The tool does its own work between the two calls for the file.

1. Call `prepare_save`. It refuses a config without the marker and the version of the tool.
   It also refuses to replace the `config.json` of a different tool.
2. Do the checks of the tool.
3. Call `PreparedSave::write_with_secret` with the secrets file, the new secret if there is
   one, and a function. The function returns the `SecretsInUse` of a config: its data folder
   and the names of its secrets. A tool without secrets calls `PreparedSave::write`.

`write_with_secret` stores the new secret, and then writes the file through a temporary file
and a rename. More than one `config.json` can keep secrets in one data folder, so a save
removes few secrets:

| Condition | Result |
|---|---|
| The folder had no `config.json` | the save removes nothing |
| The old config has the same data folder | the save removes the secrets that only the old config used |
| The old config has a different data folder | the save removes nothing |
| The old config is not valid, or has a different version | the save removes nothing, and logs a warning |
| The write of the file fails | the earlier value of the new secret goes back, or the new secret is removed |
| The removal of an old secret fails | the save is complete, and the lib logs a warning |

If the earlier value cannot go back, the error says that the new secret can still be in the
secrets file. No error and no warning shows the name or the value of a secret.

`StoredSecret` is the mark in a config for a value that the secrets store holds. Its only
JSON form is `"local-db"`, so a config never holds the secret.

`DiskWriteSettings` and `ExportSettings` are the two storage blocks that each tool has in its
config. `DiskWriteSettings::config` gives the `DiskWriteConfig` for a data folder. A tool
keeps its own storage struct, with its own default data folder, and implements
`StorageSettings` on it.

## Workspace

A `Workspace` is a folder of profiles. Each profile is one subfolder that holds a
`config.json` and its data folder. A tool gives a `WorkspaceSpec`:

| Field | Holds |
|---|---|
| `env_var` | the environment variable that names the workspace |
| `tool_folder` | the folder of the tool in `<home>/.rusted-toolbox` |
| `legacy_home_folder` | an old folder in the home folder to move profiles from, or `None` |
| `data_label` | the words for the profiles in the adoption report |

`Workspace::locate` uses the absolute folder in the variable. Without the variable, the
workspace is `<home>/.rusted-toolbox/<tool_folder>/profiles`. A relative value is an error
that names the variable. `locate_with` takes the value of the variable and the home folder as
arguments.

With a `legacy_home_folder`, `locate` moves profiles that are only in the old folder to the
new folder in one rename. It returns a `ProfilesAdoption`, and `ProfilesAdoption::report`
logs the result. Without a `legacy_home_folder`, `locate` moves nothing and returns `None`.

- `ProfileName::parse` permits 1 to 64 ASCII letters, digits, `-`, `_`, and `.`. A name starts
  with a letter or a digit, does not end with `.`, and is not a Windows device name. An error
  never shows a name that has a character outside this set.
- `Workspace::profile` finds the folder whose name matches without ASCII case. Two matches
  are an error. It creates nothing.
- `Workspace::list::<C>` returns each subfolder that holds a `config.json` of the tool, in
  name order. An entry is `Ready` with the config, or `CannotLoad` with the reason. It skips
  each folder without a `config.json` of the tool.
- `ConfigHome` is the location of the `config.json` of a run: the current folder or a profile.
  `data_paths` puts a relative data folder in a profile folder.
- `ConfigHome::uses_recalled_folder` tells you if a home uses a folder that its `config.json`
  names. A profile uses each folder. The current folder uses only a `plain_relative` folder,
  because its `config.json` can come with a cloned repository.

The lib follows links in the workspace, because only the owner of the workspace writes there.

## The archive

`ArchiveSpec` tells the lib what the archive of a tool is: the `ToolNames`, the `KeyNames`,
the schema version, and a function that creates the tables of the tool.

| Table | Key | Value |
|---|---|---|
| `meta` | name | `schema_version`, and the values that the tool writes |
| `messages` | (source, number) | serde_json of the record |
| `by_time` | (record time in unix ms, source, number) | `()`: the time index |
| `export_log` | (source, number) | last export, unix ms |

These four table names belong to the lib. A record without a time has the index time
`i64::MIN`, so it sorts first.

A stored record is the serde_json form of the record type of the tool. A new `Option` field,
or a field with `#[serde(default)]`, keeps the schema version. A rename, a removal, a type
change, or a new variant of a stored enum needs a new schema version. `Archive::open` refuses
an archive that has a different version.

### Opening and closing

`Archive::open` creates the data folder and the file when they do not exist, and it locks the
file. A second open of the same file fails with a message that names the two binaries.
A handle is a cheap clone. `close().await` on the last handle stops the writer and closes
redb, and it returns the error if one occurs. A drop of the last handle does the same, but it
only logs the error.

`get`, `read`, `search`, `export`, and `export_one` block. On an async runtime, call them from
`spawn_blocking`. `read_detached` runs a read on a blocking thread that holds only the
database.

### Writing

One writer thread does all the capture writes. It takes each request that is in the queue,
applies them in one transaction, and commits one time before it answers. The commit uses the
default `Durability::Immediate` of redb, so each record that the archive reports as stored is
on the disk.

`Archive::write` runs a closure in the next batch. The closure gets an `ArchiveTxn`:

| Method | Does |
|---|---|
| `existing` | reads the record at a key |
| `put` | writes a record and its time-index entry |
| `insert` | stores a record, with or without dedup |
| `meta`, `set_meta` | read and write a value in `meta` |
| `earliest_time` | reads the earliest record time in the time index |
| `transaction` | gives the write transaction, for the tables of the tool |

A read through `ArchiveTxn` sees the writes of the earlier closures in the same batch.

A closure reports a failure in one of two ways:

- `Err` is only for a storage failure from redb. It fails each write of the batch. Each
  subsequent write to the archive then fails with the same cause until the tool opens the
  archive again.
- `Ok(Applied::Refused(..))` is for bad data, for example a `meta` value that does not parse.
  The closure must make this decision before its first write, because the batch still
  commits. Only the caller of this closure gets the error.

A panic in a closure stops the writer thread. Do not open `meta`, `messages`, or `by_time`
through `transaction()`: redb does not open a table two times in one transaction, and the
batch fails.

`write_failure()` returns the cause when the archive takes no more writes, and `None` in other
conditions. Reads continue to work. `is_last_handle()` tells you if a `close` on this handle
releases the file.

## Search

`Archive::search(query, also)` returns pages of records in time order. A record must pass the
`CaptureFilters` of the query and the `also` predicate. The predicate runs before the limit,
so a page holds a maximum of `limit` records that pass both. The time filter makes the index
scan smaller. Each page reads its own snapshot, so a record that changes between two pages
can move across the cursor.

## Export

`Archive::export` writes each match as txt, csv, or json. It writes one file for each record
in `<folder>/<YYYY-MM>/<DD>/`, or one condensed file for each month. The tool gives an
`ExportLayout`, which supplies the parts that have metadata:

| Method | Supplies |
|---|---|
| `details` | the txt form with metadata, and the dump that is not content-only |
| `metadata_header` | the csv header |
| `metadata_row` | the json object, and the source of the csv row |
| `csv_fields` | the csv cells |
| `file_stem` | the text after the timestamp in a file name |

Without metadata, txt is the body, csv is the one column `message_content`, and json is an
object that has only `message_content`. `details_frame` builds the frame of a details block,
and `one_line` writes line breaks as escapes.

A condensed json file is always a complete array. When a write to a condensed txt, csv, or json
file fails, for example on a full disk, the lib puts the earlier end of the file back. When the
first write to a condensed file fails, no file stays. The lib does not append to a csv file that
has a different header. The export counts a file that fails, and continues. A cancelled export
leaves each written file complete.

The export log is for the archive, not for one destination. An export that skips exported
records uses it as follows:

- With one file for each record, the export skips a record that the log holds and whose file
  exists. An export to a different format or folder writes the record again.
- With condensed files, the export skips each record that the log holds. An export to csv and
  then to json exports nothing the second time.

A crash between the files of a page
and the log entry can export a maximum of 512 records two times.

`export_one` writes one record to a file that the caller names. It does not change the export
log.

CSV injection: the text of a cell comes from the sender of the record, for example a client
of a broker. A cell that starts with `=`, `+`, `-`, or `@` can run as a formula in spreadsheet
software. The lib writes each cell as it is.

### Disk-write modes

`DiskWriter` writes a dump for each newly stored record that passes the current filters. The
dump goes to `<inbound>/<YYYY-MM-DD>/<time>--<file stem>.txt`. Call `after_store` after each
store.

- `Immediate`: `after_store` writes the dump. A write failure is the error of `after_store`.
  The record is still in the archive.
- `AtEnd`: `finish()` writes the dumps after the run. The writer keeps one key in memory for
  each record until then. If `finish()` fails, the keys stay for the next call.
- `Off`: the writer writes nothing.

Call `set_filters` when the capture filters change.

## Test support

The `test-support` feature is for tests only. It makes `test_support` public:

- `failing_archive` gives an in-memory archive whose writes fail after a flag is set.
- `archive_with_dead_writer` gives an archive whose writer thread stops on its first batch.
- `failing_secrets` gives an in-memory secrets file whose writes fail after a flag is set, or
  after a commit that holds a given value.
- `raw` gives the table definitions, the database, and `write_in_one_batch`, which applies a
  list of writes in one transaction.

## Diagnostics

Events go through `tracing`, and they never hold a record body or a secret.

| Level | Events |
|---|---|
| `info` | the open of an archive, export runs, the summary of the writer at close |
| `warn` | failed export files (the first 20), slow writes, writer failures |
| `trace` | each committed batch |

A slow write is one that takes more than 2 s. The writer logs a maximum of one such warning
each minute.
