# mqtt-gui

`mqtt-gui` is a desktop window for MQTT 3.1.1 brokers. It connects to a broker, subscribes to
topic filters, and stores every message in the same local archive that the
[mqtt](../tool-mqtt/readme.md) command uses.

This version does not list the messages in the window. To see them, close mqtt-gui and run
`mqtt export` on the same data folder.

```bash
mqtt-gui                      # opens the window
mqtt-gui --log-level debug    # writes more detail to the log file
```

The only flags are the shared logging flags: `--log-level`, `--log-to-console`, `--log-to-file`,
`--rotate-log-file-by-day`, and `--app-header`. You set everything else in the window.

## Connecting

1. Press **Connect** in the toolbar.
2. Fill in the connection sheet.
3. Press **Connect** in the sheet.

The sheet has these groups:

| Group | Holds |
|---|---|
| Profile | The saved profile that the sheet edits. Refer to [Profiles](#profiles). |
| Broker | The host, the port, and TLS with an optional CA certificate file. |
| Sign-in | The user name and the password. |
| Read | The topic filters, one for each line, and the QoS for all of them. |
| Storage | The data folder, and the mode of the message files: Off, Immediate, or At end. |

- An empty port means 1883, or 8883 with TLS.
- The CA certificate adds to the trusted certificates of the system.
- The default topic filter is `#`, which is every topic. On a shared broker, type a narrower
  filter.
- mqtt-gui checks the fields when you press Connect. It uses the rules of the `mqtt` command, and
  shows each problem under its field. The focus moves to the first field with a problem.
- mqtt-gui removes a typed password from the sheet when the session starts, or when a profile
  saves it. To connect or save again without a stored password, type the password again. If the
  broker needs the user name only, press **No password** under the field. If it needs no sign-in,
  clear the user name.
- Without TLS, the password crosses the network as plain text. The sheet shows a warning when the
  host is not the local machine.
- mqtt-gui generates a new client id for each connection.

The pill in the toolbar shows the state of the connection. Press it to see the broker, the profile,
the data folder, the log file, the version, and the session log. The session log lists each
connect, each loss, and each failure since the last Connect. An error that repeats shows one time.
The number in the pill counts the losses and the failures since you last opened it.

| Pill | Meaning |
|---|---|
| Not connected | No session runs. |
| Preparing | mqtt-gui opens the archive and reads the settings. |
| Connecting | mqtt-gui waits for the broker. |
| Retrying | The broker did not accept a connection yet. mqtt-gui tries again. |
| Connected · subscribing | The broker did not answer the topic filters yet. |
| Connected · 2 topic filters | The broker granted this number of topic filters. |
| Reconnecting | The connection dropped. mqtt-gui tries again. |
| Finishing session | The session writes its last message files. |
| Failed | The session ended with an error. The window shows the error. |

A broker that is not reachable is not a failure. mqtt-gui tries again until you press
**Disconnect**. A broker that refuses the user name or the password ends the session.

The window shows 140 characters of a long error. **View details** opens the full text, and
**Copy error** copies it.

## Profiles

A profile is a saved set of settings with a name. mqtt-gui and `mqtt` use the same profiles, in
`~/.rusted-toolbox/mqtt/profiles`. Set `MQTT_WORKSPACE` to an absolute folder path to use another
folder.

mqtt-gui starts with **No profile** and the default settings. It never reads a `config.json` file
from the folder that you start it in.

- The **Profile** list shows No profile and each profile that loads. When you pick a profile, its
  settings replace the settings in the sheet. With no saved profile, the sheet shows no list.
- A caption counts the profiles that cannot load. `mqtt profile list` shows the reason for each
  one.
- **Save as profile…** saves the settings in the sheet as a new profile, and then opens it.
- **Save profile** at the bottom of the sheet saves the settings to the open profile. It shows only
  when a profile is open.

The stored password goes to a file in the data folder of the profile. That file is not encrypted.
`config.json` never holds the password. The stored password belongs to one host, port, user name,
and data folder. When you change one of them, type the password again. To remove the stored
password, press **Replace**, leave the field empty, and press **Save profile**. **No password**
followed by **Save profile** also removes it.

## Data folder

Without a profile, the data folder is `.mqtt-data` in the folder that you start mqtt-gui in. The
data folder of a profile is inside its profile folder. **Change** in the sheet selects another
folder.

mqtt-gui keeps the archive open from the first connect until it quits or uses another data folder.
While the archive is open, `mqtt read` and `mqtt export` cannot use that data folder.

The data folder cannot change while a session runs or a save runs. The sheet shows the reason.

## Closing the window

mqtt-gui stops the session when you close the window, and quits when the message files are
written. When that takes more than 30 seconds, the window opens again with **Force quit**. The
stored messages stay in the archive after a forced quit.

## Keys

| Key | Does |
|---|---|
| Return in the sheet | Presses Connect. In Topic filters, it adds a line. |
| Escape | Closes the sheet or the error details, and folds the notifications. |
| Alt+T | Spreads the notifications and moves the focus to the first one. |

Alt+T does nothing while the sheet or the error details are open.

## Log

The window writes its log to `~/.rusted-toolbox/mqtt-gui/logs`, at the level `info`.
`--log-level` changes the level, and `--log-level disabled` stops the log. The log lines of
mqtt-gui never hold a password or a message body.

## Demo mode (development)

`mqtt-gui-demo` runs the real window with a made-up broker and a temporary folder. It opens no
network connection. The binary needs the `demo` feature, and release builds leave it out.

```bash
cargo run -p mqtt-gui --features demo --bin mqtt-gui-demo
MQTT_GUI_DEMO=flaky cargo run -p mqtt-gui --features demo --bin mqtt-gui-demo
```

`MQTT_GUI_DEMO` selects the scenario:

| Scenario | Shows |
|---|---|
| `live` (default) | A broker that accepts the connection and sends about 8 messages each second. |
| `flaky` | The same broker, which drops the connection one time after 6 seconds. |
| `error-details` | A connect that failed with an error of 2,000 characters, with its details open. |
| `profiles` | The sheet over two profiles that load and one that cannot. |

Debug builds accept the agent flags of Rune, such as `--snap`, `--script`, and `--size`.

## Tests

The view tests run the real view without a window, a GPU, or a broker.

```bash
cargo test -p mqtt-gui --features demo,test-harness
```

## Visual checks (per release)

Do each check with the light and with the dark appearance of the system.

Connected window:

1. Start the `live` scenario.
2. Press Connect, and press Connect in the sheet.
3. Make sure that the pill shows "Connected · 1 topic filter".
4. Press Disconnect.
5. Make sure that the pill shows "Not connected".

Reconnect:

1. Start the `flaky` scenario.
2. Connect, and wait for 6 seconds.
3. Make sure that the pill shows "Reconnecting", and then "Connected · 1 topic filter".
4. Press the pill.
5. Make sure that the session log shows the loss and the reconnect.

Long error:

1. Start the `error-details` scenario.
2. Make sure that the details show the full error, and that no control covers it.
3. Press Done.
4. Make sure that the window shows a short form of the error with View details.

Profiles:

1. Start the `profiles` scenario.
2. Open the Profile list.
3. Make sure that it shows No profile, `factory-floor`, and `home-lab`.
4. Pick `home-lab`.
5. Make sure that the password shows "Saved in local store".
6. Make sure that a caption says that one profile cannot load.

## Security notes

- The stored password is not encrypted. Protect the profile folder as you protect a password file.
- Without TLS, the password and every message cross the network as plain text.
- Topics, messages, and error texts can come from other machines. mqtt-gui escapes control
  characters before it shows an error or a name.
