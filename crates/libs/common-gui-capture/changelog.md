# Changelog

## Unreleased
- The log capture of the tests is now `test_log::LogCapture` of `common-cli`. The feature
  `test-harness` does not have it.

## 1.0.0
- Initial release. The lib holds the GUI shell that capture tools share. The code came from
  `tool-eh-gui`.
- `bridge`: runs a capture session and forwards its output to the window in batches. It is generic
  over the command, the event, and the summary of the engine.
- `store_slot`: `StoreSlot`, the one archive handle of an app, over the `SlotStore` trait.
- `runtime`: the `ShellApp` trait, the ticker, and the helpers that post answers to the window.
- `quit`: `QuitWatch`, the quit rule with its 30 second wait and Force quit.
- `session_log`: `SessionLog`, the last 200 lines of a session.
- `profiles` and `new_profile`: the models of the profile picker and of the Save as profile row.
- `views`: the secret field and the Storage group of the connect sheet, the Profile group, and the
  session log and log file rows of the connection popover.
- A picker can say that the launch folder saves nothing (`PickerWords::launch_saves`).
- `list`, `search`, and `live`: `LiveList`, the live rows of a session with their quick search, and
  `LiveStats`. They are generic over the message type (`ListRecord` of `common-capture`).
- `inspector`: `InspectorState`, the selected message with its copy feedback and its export. The
  tool names the exported file (`InspectorSpec::file_stem`). The format and the metadata choice of
  an export are the ones at the press on Export (`ExportPicks`).
- The inspector indents a body that is valid JSON, and shows control and bidirectional characters
  as spaces. The copy buttons and the export use the body itself.
- `rules`: `RulesForm`, the draft of a time rule and a text rule. A tool without a time rule sets
  `RulesSpec::time` to `false`.
- `store_slot`: the `ArchiveAccess` trait, which writes one archived message to a file, reads a page
  of a search, and exports every match.
- `runtime`: the `ReadApp` trait, `spawn_list_flush`, `spawn_rebuild`, and `spawn_export_one`.
- `views::list`: `message_list` with the columns of the tool. A column has a fixed width or a share
  of the free width, and it can show an icon.
- `views::search`, `views::inspector`, and `views::rules`: the quick-search bar, the inspector pane,
  and the fields of a rules form. A tool can let the quick-search bar take more than one line
  (`LiveListSlot::WRAPS`).
- The inspector title is cut in the middle when the pane is too narrow. The whole title is then the
  tooltip. A tool can use the same tooltip for its own text (`views::whole_text_tooltip`).
- `archive`: `ArchiveState`, an archive search with its paged results, its inspector, and the bulk
  export of every match. A tool can add a condition of its own to a search
  (`ArchiveContext::also`). The later pages and the bulk export use the same condition.
- `runtime`: the `ArchiveApp` trait, `spawn_search_archive`, and `spawn_bulk_export`.
- `views::export`: the results, the search sidebar, and the export bar. The search form scrolls when
  it does not fit, and the Search button stays in view. A field that the user types in shows with its
  issue. The footer after the results, with Retry, scrolls clear of the export bar. The bar stays
  inside the content area, and its text wraps. A screen reader reads each phase of an export.
- A tool can keep the position of a list, of the search form, and of an inspector while they are out
  of the window (`ListHost::list_scroll`, `ArchiveHost::search_scroll`, `InspectorState::scroll`).
- `compose`: `BodyComposer`, the body, the count, the pacing, and the template of a send form. The
  tool gives the word for the unit that it sends (`ComposeWords`).
- `views::compose`: the count and pacing fields, the Template switch with its placeholder list, and
  the sample. The text fields give each key to the tool first, so its shortcuts work in them.
- Search, Export…, the Cancel of the export bar, and Save profile keep the focus while their own work
  or dialog goes on.
- The views build on Rune at `e21fa624` of the fork `brenordv/rune`.
- `quit`: a job that fails after the user closed the window opens the window again with its error.
- `runtime`: `closed_within` logs an archive that did not close in time, and a close that stopped
  unexpectedly.
- `views::export`: Return in a field of the search form starts the search. A tool gets the same key
  for its own rules fields (`RulesSlot::submitted`).
- `views::connect`: Replace on a stored secret moves the focus to the field for the new secret.
- `views::ended_sentence`: gives a text the period that it does not have.
- `live`: a very long interval between the statistics does not stop the window with an overflow.
- `views::list`: `ColumnWidth::GrowOrHide` hides a column when the list has no room for the least
  width of every column. `preview_column` takes a least width and uses it.
- The feature `test-harness` gives other crates the log capture of the tests
  (`test_log::LogCapture`).
