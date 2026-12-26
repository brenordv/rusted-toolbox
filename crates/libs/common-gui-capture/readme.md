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
| `store_slot` | `StoreSlot`, the one archive handle of an app, and the `SlotStore` trait |
| `runtime` | the `ShellApp` trait, the ticker, and the helpers that post answers to the window |
| `quit` | `QuitWatch`, the `QuitJob` trait, and `still_finishing_text` |
| `session_log` | `SessionLog` and `LogLine` |
| `profiles` | `Profiles`, the model of the profile picker, and `HomeChange` |
| `new_profile` | `NewProfileRow`, the model of the Save as profile row |
| `views::connect` | `secret_field` and `storage_group` of the connect sheet |
| `views::profiles` | `profile_group` and `PickerWords` |
| `views::pill` | `session_log_section` and `log_file_row` of the connection popover |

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

`ProfilesHost` and `session_log_section` need a state that implements `NoticeHost` from
`common-gui-rune`.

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
only in the Reopened state.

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

## Log lines

The log lines of this lib have targets that start with `common_gui_capture`. A `RUST_LOG` filter on
the name of a tool does not match them.

## Features

| Feature | Adds |
|---|---|
| `test-harness` | `bridge::test_support`, `StoreSlot::seat`, and the same feature of `common-gui-rune`, for the tests of a tool |
| `demo` | `EngineSession::idle`, a session without an engine, for a demo binary |

Enable `test-harness` in `[dev-dependencies]` or behind a dev-only feature of the tool. Release
builds leave out both features.
