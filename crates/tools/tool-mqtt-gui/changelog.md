# Changelog

## 1.0.0
- First release: a Rune window over the engine and the archive of `mqtt`. The connection sheet
  holds the broker, TLS, the sign-in, the topic filters, the QoS, and the data folder. The window
  stores every message in the archive.
- The pill in the toolbar shows the state of the connection, the topic filters that the broker
  granted, and the session log. The session log names each granted and each refused topic filter.
- Read section: a live list of the newest 5,000 messages, with a quick search over the topic and the
  body. The statistics above the list count the messages, and list the busiest topics.
- The inspector shows one message with its metadata and its body. It copies the message, and exports
  it to a `txt`, `csv`, or `json` file.
- The read rules select the messages that the list and the message files get. The archive stores
  every message.
- Profiles: open, save, and create the profiles that `mqtt --profile` uses. The window never reads
  a `config.json` file from the launch folder.
- The window writes its log to `~/.rusted-toolbox/mqtt-gui/logs` at `info` by default.
- Dev-only demo mode (`--features demo`, binary `mqtt-gui-demo`): the window with a made-up broker
  and a temporary folder. Release builds leave it out.
