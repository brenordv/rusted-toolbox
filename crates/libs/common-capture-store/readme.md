# common-capture-store

What a capture tool keeps on disk: the data folder, the archive of captured records with its
search and export, the disk-write modes, and the secrets store. The archive is a
[redb](https://github.com/cberner/redb) 5.0.0 database. The eh tool uses this lib: `eh`,
`eh-gui`, and `eh-persistence`.

| Module | Holds |
|---|---|
| `names` | `ToolNames`, `KeyNames`, and `display_source` |
| `paths` | `DataPaths` and `plain_relative` |
| `database` | `open_database` |
| `archive` | `Archive`, `ArchiveSpec`, `ArchiveTxn`, `Applied`, `ArchiveView`, and `MetaRead` |
| `search` | `SearchQuery`, `SearchCursor`, `SearchPage`, and `RecordPredicate` |
| `export` | the export types, `ExportLayout`, `write_record_file`, and `DiskWriter` |
| `secret_store` | `SecretsStore` |
| `test_support` | archives that fail on demand, and `raw` table access (feature `test-support`) |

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
- `remove` deletes a value, but it does not scrub the freed bytes from the file.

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

A condensed json file is always a complete array. The lib does not append to a csv file that
has a different header. The export counts a file that fails, and continues. A cancelled
export leaves each written file complete.

The export log is for the archive, not for one destination. When the export skips records
that the log holds, an export to csv and then to json exports nothing the second time. The
export writes an individual file again if you deleted it. A crash between the files of a page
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
