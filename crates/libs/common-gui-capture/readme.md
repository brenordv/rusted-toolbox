# common-gui-capture

The GUI shell that capture tools share. A capture tool reads a message stream, keeps the messages
in a local archive, and shows them in a workspace window. `eh-gui` and `mqtt-gui` use this lib. The
lib knows no broker and no message type.

The window parts that any tool can use (tokens, parts, toasts, and the error details sheet) are in
`common-gui-rune`. The rules of a workspace window are in section 14 of its
[DESIGN.md](../common-gui-rune/DESIGN.md).

| Module | Holds |
|---|---|
| `bridge` | `spawn_session`, `EngineSession`, `UiDelivery`, `EngineDone`, and the `UiPort` trait |
| `store_slot` | `StoreSlot`, the one archive handle of an app, and the `SlotStore` and `ArchiveAccess` traits |
| `runtime` | the `ShellApp`, `ReadApp`, and `ArchiveApp` traits, the ticker, and the helpers that post answers to the window |
| `quit` | `QuitWatch`, the `QuitJob` trait, and `still_finishing_text` |
| `session_log` | `SessionLog` and `LogLine` |
| `profiles` | `Profiles`, the model of the profile picker, and `HomeChange` |
| `new_profile` | `NewProfileRow`, the model of the Save as profile row |
| `list` | `LiveList`, the live rows of a session, with `RowBuffer`, `RowSource`, `Selected`, and `TailState` |
| `search` | the quick search of a list: `Matcher`, `SearchState`, and `RebuildRequest` |
| `live` | `LiveStats`, the live statistics, with the quiet state and the stale feed |
| `inspector` | `InspectorState`, the selected message, its copy feedback, and its export |
| `rules` | `RulesForm`, the draft of a time rule and a text rule |
| `archive` | `ArchiveState`, the archive search: its form, its `Results`, its inspector, and its `BulkExport` with the `BulkOptions` |
| `compose` | `BodyComposer`, the body, the count, the pacing, and the template of a send form, with `BodyIssues` and `ComposeWords` |
| `views::connect` | `secret_field` and `storage_group` of the connect sheet |
| `views::profiles` | `profile_group` and `PickerWords` |
| `views::pill` | `session_log_section` and `log_file_row` of the connection popover |
| `views::list` | `message_list`, its columns, and the pill for new messages |
| `views::search` | `search_bar` and `evicted_caption`, above a live list. The bar is one line, or takes more lines in a narrow pane with `LiveListSlot::WRAPS` |
| `views::inspector` | `inspector_pane` and `TitleParts` |
| `views::rules` | `rules_fields`, the fields of a rules form |
| `views::export` | `export_content`, `export_sidebar`, and `bulk_bar`, the views of an archive search |
| `views::compose` | `pacing_fields`, `template_switch`, and `template_sample` of a send form, and `keyed_field` for its other text fields |

## What a tool supplies

A tool supplies its types through traits, and its sentences through words structs.

| Item | The tool supplies |
|---|---|
| `CaptureCommand` (in `common-capture`) | the stop command and the filter command of its engine |
| `UiPort` | the function that hands a delivery to the window |
| `SlotStore` | how to open and close its archive, and why its writer stopped |
| `ShellApp` | its input type, and the function that applies an input |
| `QuitJob` | its jobs, with the words for what each job does and what a forced quit costs |
| `SecretLabel` | its kinds of secret, with the note for a secret that a switch drops |
| `ProfilesHost`, `PickerWords` | its state, and the words of the Profile group |
| `StorageSlot`, `StorageWords` | its data folder and message files, and the note about its archive |
| `SecretFieldWords` | the key, the label, and the hint of a secret field |
| `ListRecord` (in `common-capture`) | the key, the row key, and the search fields of its message type |
| `ArchiveAccess` | how to read a page of a search, how to export every match, and how to write one archived message to a file |
| `ReadApp` | the input that moves new rows onto the list |
| `ArchiveApp` | the inputs that carry a page of a search, the counts of a bulk export, and the end of a bulk export |
| `ListHost`, `ListSpec` | its lists and their inputs, and the columns, the keys, and the row labels of each list |
| `LiveListSlot` | its live list, and the inputs of the quick search |
| `InspectorHost`, `InspectorSpec` | its inspectors, the scroll key of each one, and the title, the time line, the badge, the metadata card, and the export file name of a message |
| `RulesSlot`, `RulesSpec` | one rules form in its state, and whether the form has a time rule |
| `ArchiveHost`, `ArchiveWords` | its archive search, its data folder, and two sentences about what a search finds |
| `ComposerSlot`, `ComposeWords` | one composer in its state, the word for the unit that it sends, and the sentence for a body that is too large |
| `PacingKeys`, `TemplateKeys`, `FieldKeys` | the element keys of the send form, and the shortcuts that work in its text fields |

`ProfilesHost`, `ArchiveHost`, and `session_log_section` need a state that implements `NoticeHost`
from `common-gui-rune`.

## The bridge

`spawn_session` runs an engine on the tokio runtime and forwards its output to the window.

- One delivery carries 512 events at most (`BATCH_MAX`), and the newest statistics when they
  changed.
- The window sends an ack after it applies a delivery. The bridge sends the next delivery only
  after that ack.
- The bridge keeps no event after it hands over the delivery.
- When an ack takes more than two seconds, the bridge logs one warning. It logs one line when the
  window accepts deliveries again.
- `EngineDone` is always the last message of a session. It holds the result of the engine and the
  result of the pass that writes the message files.
- When the task that forwards the output panics, `EngineDone` reports a failed session.

## The archive slot

An archive refuses a second open of its file in one process. `StoreSlot` therefore holds the only
handle, and each user takes a clone of it.

- `acquire` opens the archive on its first use. It refuses a request for a data folder that is not
  the current one.
- `acquire_for_session` also opens an archive again after its writer failed. It does this only when
  no other clone exists.
- `set_folder` only records the new data folder. The next `release_stale` or `acquire` closes the
  handle of the old one.
- `close_for_quit` closes the slot permanently. A later request fails with the name of the app.

## The quit rule

The app calls `QuitWatch` from its transitions and gives it the jobs that run now.

| State | Meaning |
|---|---|
| Open | the window is open |
| ClosedWaiting | the window is closed, and the app waits for its jobs |
| Reopened | a job ran for more than 30 seconds after the close, so the window came back |
| Quitting | the app ends |

`quit_due` returns `true` once, when the window is closed and no job runs. `force_quit` succeeds
once, and only in the Reopened state. Cancel the running jobs only when it succeeds.

## Profiles

A home is the folder that holds the `config.json` of the form: the launch folder or a profile.

1. Call `picked` when the user picks a home. `PickOutcome::Load` gives a request id and the home
   to read.
2. Read the `config.json` of that home. Do not compare paths to find the home.
3. Call `loaded` with the answer. A stale answer gives `LoadOutcome::Stale`.
4. Pass the `HomeChange` of `LoadOutcome::Apply` to `apply_home` after the form has the new
   settings.

Only `loaded` makes a `HomeChange`, and only when nothing holds the data folder. Other code cannot
build or clone it.

`PickerWords::launch_saves` says if the launch folder keeps a `config.json`. When it is `false`
and the launch folder is the home, the group shows no path. It shows "Not saved. Save as profile…
keeps these settings." there.

`NewProfileRow::press` checks the name, then the form, then the recalled names. The app saves the
profile when the answer is `PressOutcome::Start`.

## The connect sheet

`secret_field` shows a typed secret with Show and Hide, its issue, its hint, and one extra row. For
a stored secret it shows "Saved in local store" and Replace, and never the secret. To move focus to
the typed field, use the key that `typed_input_key` gives.

`storage_group` shows the data folder with its Change button, and the mode of the message files. It
also shows their folder, unless the mode is Off. The Change button is disabled while something
holds the data folder, and the reason shows under it.

## The session log

`SessionLog` counts the lines that the user did not see, for the count in the pill. The app passes
`seen` with each line. Pass `true` while the popover is open, and for a line that needs no attention.

## The live list

`LiveList` keeps the messages of one session. It is generic over the message type (`ListRecord`).

- `push` holds a new message back. `flush` moves the messages onto the list. `spawn_list_flush`
  sends the flush input of the app four times a second.
- The list keeps 5,000 rows and 256 MiB of body text at most. The oldest rows leave first.
- The app calls `restart` when a session starts, and `end` when it ends. `restart` also makes sure
  that no search result of an earlier session lands. Neither function changes the inspector. Call
  `InspectorState::reset` together with each of them, because the selected message is gone.
- `search_edited` gives a `RebuildRequest`. Pass it to `spawn_rebuild`, and pass the answer to
  `rebuilt`. The scan runs on a blocking thread.
- `selection` and `step` give a `Selected`. Pass it to the `select` function of the inspector. The
  selected message stays in the inspector after its row leaves the list.
- `tick` updates the number in the pill for new messages. Call it once a second.

A list that does not use `LiveList` implements `RowSource`, for example for the results of an
archive search.

## Columns

A `ListSpec` is a `static` of the app. It names the columns, the keys, and the row label, and it
says whether the list follows its last row.

- `ColumnWidth::Fixed` gives a width in points. `ColumnWidth::Grow` gives a share of the free
  width, and a minimum. `ColumnWidth::GrowOrHide` is the same, but the column hides when the list
  has no room for the least width of every column. `preview_column` uses it.
- `time_column`, `size_column`, and `preview_column` make the columns that each tool has.
- `Cut::Middle` keeps both ends of a value in view, and the value is then the tooltip. The tooltip
  shows 500 characters at most (`TOOLTIP_MAX_CHARS`). `views::whole_text_tooltip` makes the same
  tooltip for a text that is not in a list.
- A list that leaves the window comes back at its top. To keep its position, return a `ScrollMemory`
  from `ListHost::list_scroll`, and call `restore` with `ListSpec::scroll_key` when the list comes
  back.

## The inspector

`inspector_pane` shows the selected message. `TitleParts` splits its title: `lead` is cut in the
middle when the pane is too narrow, and `tail` is never cut.

The pane shows the first 256 KB of the body. It indents a body that is valid JSON, and it shows
control and bidirectional characters as spaces. The copy buttons and the export use the body itself.

Give each inspector its own `InspectorSpec::scroll_key`. An inspector that leaves the window comes
back at its top. To keep its position, call `restore` on `InspectorState::scroll` with that key.

An export runs in two steps. `ExportPressed` starts the first step, and the pane opens the save
dialog. The press also fixes the format and the metadata choice of the export (`ExportPicks`). The
answer of the dialog gives an `ExportOneRequest`, and `spawn_export_one` writes the file. An answer
that arrives after the session ended writes nothing, and a toast says so.

## The archive search

`ArchiveState` holds the search form, the results, the selected message, and the bulk export. Pass
each `ArchiveInput` to `apply`, and run the effects that it returns:

| Effect | Run it with |
|---|---|
| `ArchiveEffect::Search` | `spawn_search_archive` |
| `ArchiveEffect::ExportOne` | `spawn_export_one` |
| `ArchiveEffect::BulkExport` | `spawn_bulk_export` |

- A tool can add a condition of its own to a search, for example a topic filter. It passes the
  condition in `ArchiveContext::also`. Only a press of Search reads it.
- The search keeps its rules and its condition together. The later pages and the bulk export of the
  search use both. A change to the form has no effect until the next press of Search.
- A page has 250 messages (`ARCHIVE_PAGE`). The next page loads when the last visible row is within
  100 rows (`LOAD_AHEAD`) of the end. The rows have the same caps as the live list.
- An answer to an older search changes nothing.
- Call `folder_changed` when the data folder changes. It removes the results.

`export_sidebar` shows the form over the Search and Clear buttons, in a `form_pane` of
`common-gui-rune`. A tool can add one field to the form (`extra`). Set `extra_ok` to `false` while
that field has an issue. Refuse `SearchPressed` in the same state. To keep the position of the form
while the section is out of the window, return a `ScrollMemory` from `ArchiveHost::search_scroll`.
The key of the form is `FORM_SCROLL_KEY`.

While a bulk export runs and after it ends, the bar has one live region. A screen reader reads a
fixed phrase for each phase, and never the counts.

## The composer

`BodyComposer` holds the parts that each send form has. The tool adds its own fields around them.

- `validate` gives a `ComposedBody`, or the `BodyIssues` of each wrong part. The count and the
  interval have the limits of `common-capture`. The body has a limit of 1 MiB (`BODY_CAP`).
- Call `refresh_template` after each change to the body. The composer then compiles the body again
  and renders a new sample.
- `take_sequence` gives the number that a message shows for `{{sequence}}`. The counter starts at 0
  and lives as long as the composer.
- Each text field gives a key to the `on_key` function of the tool first. A shortcut of the tool
  therefore works while the user types.

## Log lines

The log lines of this lib have targets that start with `common_gui_capture`. A `RUST_LOG` filter on
the name of a tool does not match them.

## Features

| Feature | Adds |
|---|---|
| `test-harness` | `bridge::test_support`, `StoreSlot::seat`, `test_log`, and the same feature of `common-gui-rune`, for the tests of a tool |
| `demo` | `EngineSession::idle`, a session without an engine, for a demo binary |

Enable `test-harness` in `[dev-dependencies]` or behind a dev-only feature of the tool. Release
builds leave out both features.
