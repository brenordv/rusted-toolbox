# Changelog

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
