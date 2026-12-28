# mqtt-gui

`mqtt-gui` is a desktop window for MQTT 3.1.1 brokers. It connects to a broker, subscribes to
topic filters, and lists the messages as they arrive. It stores every message in the same local
archive that the [mqtt](../tool-mqtt/readme.md) command uses.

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
connect, each loss, and each failure since the last Connect. It also lists each topic filter that
the broker granted or refused. An error that repeats shows one time. The number in the pill counts
the problems since you last opened it.

| Pill | Meaning |
|---|---|
| Not connected | No session runs. |
| Preparing | mqtt-gui opens the archive and reads the settings. |
| Connecting | mqtt-gui waits for the broker. |
| Retrying | The broker did not accept a connection yet. mqtt-gui tries again. |
| Connected · subscribing | The broker did not answer the topic filters yet. |
| Connected · 2 topic filters | The broker granted this number of topic filters. |
| Reconnecting | The connection dropped. mqtt-gui tries again. |
| Not receiving updates | The session sent no statistics for 3 seconds. |
| Finishing session | The session writes its last message files. |
| Failed | The session ended with an error. The window shows the error. |

A broker that is not reachable is not a failure. mqtt-gui tries again until you press
**Disconnect**. A broker that refuses the user name or the password ends the session.

The window shows 140 characters of a long error. **View details** opens the full text, and
**Copy error** copies it.

## Reading

While a session is connected, the Read section shows the statistics, the quick search, and the
message list. When the session ends, the list empties. The messages stay in the archive.

### Statistics

The statistics change one time each second. The counts start at zero with each Connect.

| Tile | Shows |
|---|---|
| Received | The messages that arrived. Press it to see the count for each topic. |
| Rate, Peak rate | The messages for each second, now and at the highest. |
| Stored | The messages that the archive holds from this session. |
| Filtered out | The messages that the read rules hide. The archive still stores them. |
| Last message | The time since the last message. It has the warning color after 30 seconds. |
| Elapsed | The time since the session started. |
| Topics | The number of topics that sent a message. Topics with the same first 256 bytes count as one. A `+` means that there are more topics. |
| UI dropped | The rows that the list missed under a high load. The archive holds the messages. |

The Received list names the 20 topics with the most messages. **Other topics** counts the rest.

### Message list

- The list shows the newest 5,000 messages, or fewer when the messages are very large. The archive
  holds the older ones.
- The columns are Received, Topic, QoS, Retained, Size, and Preview. A pin marks a retained
  message. The size is the size of the payload as the broker sent it.
- The times are UTC. The inspector also shows the local time.
- At the bottom, the list follows the new messages. When you scroll up, the list stays in place,
  and the **new** button takes you back to the newest message.
- A long topic loses its middle. Hold the pointer over the topic to see more of it.

**Filter rows** hides the rows that do not contain the text. It searches the topic and the full
body, and ignores upper and lower case. Press `.*` to use a regular expression. The filter changes
only the list.

### Inspector

Press a message to open the inspector. It shows the topic, the metadata, and the first 256 KB of
the body.

- **Copy body** copies the full body. **Copy as JSON** copies the full record.
- **Export…** writes that one message to a `txt`, `csv`, or `json` file that you select. The
  suggested file name has the receive time and the sequence number, and never the topic.
- For a payload that is not valid UTF-8, the inspector shows replacement characters. The original
  bytes are in **Copy as JSON** and in a `json` export with metadata, as base64.

A spreadsheet program can run a cell that starts with `=`, `+`, `-`, or `@` as a formula. In a
`csv` file, the message body and the topic column can hold such text. Another machine can choose
both.

The clipboard gets copied text without encryption. On Windows, the clipboard history can keep it.

### Read rules

The read rules in the sidebar select the messages that the list shows and that the message files
hold. The archive stores every message. The rules never change the topic filters.

1. Select **Contains** or **Regex**.
2. Type the keywords, with commas between them, or the pattern.
3. Press **Apply rules**.

The rules apply to the messages that arrive after that. The rows in the list stay. When no session
runs, the rules apply to the next Connect. **Clear** removes the rules. **Save profile** and **Save
as profile…** also save the applied rules.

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

The data folder cannot change while a session, a save, or an export of a message runs. The sheet
shows the reason.

## Closing the window

mqtt-gui stops the session when you close the window, and quits when the message files are
written. When that takes more than 30 seconds, the window opens again with **Force quit**. The
stored messages stay in the archive after a forced quit.

## Keys

| Key | Does |
|---|---|
| Return in the sheet | Presses Connect. In Topic filters, it adds a line. |
| Escape | Closes the sheet, the error details, or the open popover, and folds the notifications. In Filter rows, it clears the text. In the message list, it clears the selection. |
| Ctrl+F (Cmd+F on macOS) | Moves the focus to Filter rows. |
| Down in Filter rows | Moves the focus to the message list. |
| Up, Down, Home, End in the message list | Move the selection. |
| Ctrl+C (Cmd+C on macOS) in the message list | Copies the body of the selected message. |
| Alt+T | Spreads the notifications and moves the focus to the first one. |

Ctrl+F and Alt+T do nothing while the sheet or the error details are open.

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
| `burst` | A broker that sends 10,000 messages, at most 2,000 each second, and then nothing. The window can show them at a lower rate. |
| `seeded-read` | A connected window with a full list. The inspector shows a message with a topic of 300 characters. The list also holds a retained message and one that is not valid UTF-8. |
| `seeded-topics` | A connected window with one message from each of 600 topics. The broker refused one topic filter. |

No session runs behind the two `seeded` scenarios. After 3 seconds, the pill shows "Not receiving
updates".

Debug builds accept the agent flags of Rune, such as `--snap`, `--script`, and `--size`.

## Tests

The view tests run the real view without a window, a GPU, or a broker.

```bash
cargo test -p mqtt-gui --features demo,test-harness
```

The tests with the name `burst` that measure the time of each frame need a release build:

```bash
cargo test -p mqtt-gui --release --lib --features demo,test-harness -- --ignored --nocapture --test-threads 1 burst
```

## Visual checks (per release)

Do each check with the light and with the dark appearance of the system.

Connected window:

1. Start the `live` scenario.
2. Press Connect, and press Connect in the sheet.
3. Make sure that the pill shows "Connected · 1 topic filter".
4. Make sure that new rows arrive and that the list follows them.
5. Type `(` in Filter rows, and press `.*`.
6. Make sure that an error shows below the field, and that the rows stay.
7. Press Disconnect.
8. Make sure that the pill shows "Not connected".

List and inspector:

1. Start the `seeded-read` scenario.
2. Make sure that the title of the inspector shows both ends of the topic and the sequence number.
3. Make sure that each column of the list is readable at the smallest window size.
4. Select the message with the topic `home/garage/door`.
5. Make sure that the inspector shows a warning and says where the original bytes are.

Topics:

1. Start the `seeded-topics` scenario.
2. Make sure that a caption says that the broker refused 1 topic filter.
3. Press Received.
4. Make sure that the popover names 20 topics and then "Other topics".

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
