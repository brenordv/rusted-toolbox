# Changelog

## 1.0.0
- First release: a Rune window over the engine and the archive of `mqtt`. The connection sheet
  holds the broker, TLS, the sign-in, the topic filters, the QoS, and the data folder. The window
  stores every message in the archive.
- The pill in the toolbar shows the state of the connection, the topic filters that the broker
  granted, and the session log. The session log names each granted and each refused topic filter.
- Read section: a live list of the newest 5,000 messages, with a quick search over the topic and the
  body. The statistics above the list count the messages, and list the busiest topics.
- The inspector shows one message with its metadata and its body. It indents a body that is valid
  JSON. It copies the message, and exports it to a `txt`, `csv`, or `json` file.
- The read rules select the messages that the list and the message files get. The archive stores
  every message.
- Export section: searches the archive by receive time, text, and topic filter, with a session or
  without one. It writes every match to `txt`, `csv`, or `json` files, with live counts and Cancel.
  Return in a field of the search form starts the search.
- Publish section: publishes one message to a topic, from 1 to 1,000,000 times. It has QoS, Retain,
  an interval between the messages, and templates with a sample. The status line says if the section
  is ready to publish. It also counts the messages that mqtt-gui sent and the messages that the
  broker confirmed. A problem with the user name or the password shows under the broker.
- A publish uses the password that you connected with, also when a save of an older password still
  runs. While a profile loads, the section is not ready to publish, and the status line says so.
- The switch in the toolbar, or Ctrl+1 to Ctrl+3 (Cmd on macOS), selects the section. A section
  that you leave keeps its fields, its results, and its position.
- Profiles: open, save, and create the profiles that `mqtt --profile` uses. The window never reads
  a `config.json` file from the launch folder.
- Save profile and Save as profile keep the stored passwords of the other profiles that use the same
  data folder. "Saved" shows only while the sheet holds what was saved.
- Two brokers never share a stored password. mqtt-gui also finds a password that an earlier
  build stored for a host with a `:` or a `%`.
- A button that starts work or opens a dialog keeps the keyboard focus until the work or the dialog
  ends. Apply rules keeps it after its press, so a second Space does not clear the rules. In the
  sheet, Replace moves the focus to the password field.
- When you close the window, mqtt-gui stops the running work and quits when the work ends. After 30
  seconds, the window opens again with Force quit. A save or an export of one message that fails
  after the close opens the window again with the error.
- The window shows a short form of a long error, and View details shows the full text. A notification
  tells you when work in another section fails. Alt+T moves the focus to the notifications, also
  while the connection sheet is open.
- The notifications stay clear of the buttons at the bottom of the open sheet. In a small window, the
  Preview column hides when the list is too narrow for it.
- A tile shows a count of a million or more in a short form, such as `395.1M`. The tooltip of the tile
  has the whole number.
- The window writes its log to `~/.rusted-toolbox/mqtt-gui/logs` at `info` by default.
- Dev-only demo mode (`--features demo`, binary `mqtt-gui-demo`): the window with a made-up broker
  and a temporary folder. Release builds leave it out.
