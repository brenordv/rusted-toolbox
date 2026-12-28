# Changelog

## 1.0.0
- First release: a Rune window over the engine and the archive of `mqtt`. The connection sheet
  holds the broker, TLS, the sign-in, the topic filters, the QoS, and the data folder. The window
  stores every message in the archive, and does not list the messages.
- The pill in the toolbar shows the state of the connection, the topic filters that the broker
  granted, and the session log.
- Profiles: open, save, and create the profiles that `mqtt --profile` uses. The window never reads
  a `config.json` file from the launch folder.
- The window writes its log to `~/.rusted-toolbox/mqtt-gui/logs` at `info` by default.
- Dev-only demo mode (`--features demo`, binary `mqtt-gui-demo`): the window with a made-up broker
  and a temporary folder. Release builds leave it out.
