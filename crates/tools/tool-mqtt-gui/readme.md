# mqtt-gui

`mqtt-gui` is a desktop window for MQTT 3.1.1 brokers. It connects to a broker, subscribes to
topic filters, and lists the messages as they arrive. It stores every message in the same local
archive that the [mqtt](../tool-mqtt/readme.md) command uses. It also searches and exports that
archive, and publishes messages.

```bash
mqtt-gui                      # opens the window
mqtt-gui --log-level debug    # writes more detail to the log file
```

The only flags are the shared logging flags: `--log-level`, `--log-to-console`, `--log-to-file`,
`--rotate-log-file-by-day`, and `--app-header`. You set everything else in the window.

The window has three sections, and the switch in the toolbar selects one:

| Section | Does |
|---|---|
| [Read](#reading) | Shows the messages of the connected session as they arrive. |
| [Export](#exporting) | Searches the archive, and writes the matches to files. |
| [Publish](#publishing) | Publishes a message to a broker, one or more times. |

A section that you leave keeps its fields, its results, and its position. A session, an export, and
a publish continue while you look at another section.

## Demo

The recording shows the real window in the [demo mode](#demo-mode-development). The broker and its
messages are made up.

![mqtt-gui connects to a made-up broker, filters the message list for "kitchen", opens a message in the inspector, and then shows the Publish section](.demo/gui/live--read.gif)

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
- The user name and the password are optional. Without them, the connection is anonymous.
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

You cannot connect while a publish runs. **Connect** is available again when the publish ends.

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
| UI dropped | The messages that the window missed under a high load, with the ones that the read rules hide. The archive holds them. |

A count of a million or more shows in a short form, such as `395.1M`. Hold the pointer over the tile
to see the whole number.

The Received list names the 20 topics with the most messages. **Other topics** counts the rest.

### Message list

- The list shows the newest 5,000 messages, or fewer when the messages are very large. The archive
  holds the older ones.
- The columns are Received, Topic, QoS, Retained, Size, and Preview. A pin marks a retained
  message. The size is the size of the payload as the broker sent it.
- The Preview column hides when the list is too narrow for it, for example beside the inspector in a
  small window. The inspector shows the body.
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

- A body that is valid JSON shows with line breaks and indentation. When that form is longer than
  256 KB, the body shows as it came.
- Control characters show as spaces, and so do the characters that change the direction of text.
- **Copy body** copies the full body as it came, without these changes. **Copy as JSON** copies the
  full record.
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

## Exporting

The Export section reads the archive of the data folder. It works with a session and without one.

### Search the archive

1. Fill in one or more of the fields in the sidebar.
2. Press **Search**, or press Return in a field.

| Field | Selects |
|---|---|
| Time | The messages that mqtt-gui received in this time, in UTC. |
| Text | The messages whose body has one of the keywords, or matches the pattern. |
| Topic filter | The messages whose topic matches the filter, for example `home/+/temperature`. |

- The time is the time that mqtt-gui or `mqtt` received the message. It is not the time that the
  sender published it.
- A message must match every field that you fill in. With all fields empty, the search finds every
  message.
- The line above the results counts the matches that the list loaded. The list loads 250 matches at a
  time, up to 5,000 matches or 256 MB of bodies.
- The results do not change when a new message arrives. Press **Search** again to see it. The next
  page and **Export all matches** read the archive again, so they can include new messages.
- **Clear** empties the fields. The results stay.
- The inspector shows one match. It has the same buttons as the [inspector](#inspector) of the Read
  section.

### Export the matches

**Export all matches** writes every match of the last search to files. This includes the matches that
the list did not load. The export does not use a field that you changed after the search.

**Options** has these settings:

| Setting | Does |
|---|---|
| Format | Writes `txt`, `csv`, or `json` files. |
| Include metadata | Writes the topic, the receive time, and the other details with the body. |
| One file per month | Writes one file for each month, not one file for each message. |
| Local time | Uses the local time, not UTC, in the names of the folders and the files. |
| Skip already exported | Skips an exported message when its file exists in the destination. With One file per month, it skips every exported message, in any format or folder. |
| Destination | The folder for the files. The default is `exports` in the data folder. |

mqtt-gui does not save these settings in a profile. The bar at the bottom counts the exported, the
skipped, and the failed messages. **Cancel** stops the export between two messages, so each file is
complete. When an export fails, the bar shows the first error.

A spreadsheet program can run a cell that starts with `=`, `+`, `-`, or `@` as a formula. In a
`csv` file, the topic column and the message body can hold such text. The sender of a message
selects both.

## Publishing

The Publish section publishes one message to one topic, one or more times.

1. Make sure that **Destination** shows the correct broker. To change it, press **Edit…** or
   **Set up…**, fill in the sheet, and press **Done**.
2. Type the topic and the message body.
3. Press **Publish**.

mqtt-gui checks the fields when you press Publish, and shows each problem under its field. The focus
moves to the first field with a problem.

A problem with the user name or the password of the broker shows under **Destination** before you
press Publish. For example, mqtt-gui removes a typed password when a session starts. To correct the
problem, press **Edit…**. The sheet opens at the field with the problem. If the broker needs no
password, press **No password** in the sheet.

| Field | Holds |
|---|---|
| Destination | The broker. While a session runs, this is the broker of the session, and you cannot change it. |
| Topic | The topic name. The wildcards `+` and `#` are not permitted. |
| QoS | 0, 1, or 2. The default is 1. |
| Retain | On: the broker keeps the message, and sends it to each new subscriber of the topic. |
| Count | The number of times to publish the message, from 1 to 1,000,000. |
| Pacing | Batched publishes as fast as the broker confirms. Paced publishes one message for each interval. |
| Interval | The time from the start of one message to the start of the next, from 1 to 3,600,000 ms. |
| Message body | The message, at most 1 MB. For a larger message, use `mqtt publish --message-file`. |

- To clear the retained message of a topic, set **Retain** to on, and leave the message body empty.
  Without Retain, mqtt-gui refuses an empty message.
- With **Template** on, each `{{type option=value}}` placeholder gets a new value in each message.
  **Show placeholders** lists the placeholders. The Sample shows one message, and **Regenerate**
  makes a new sample.
- `{{sequence}}` gives the number of the message in the publish, from 0.
- mqtt-gui does not save the fields of the Publish section in a profile.
- A published message does not go to the archive by itself. A session that subscribes to its topic
  stores it.

### Status of a publish

The line next to the **Publish** button shows the status:

| Status | Meaning |
|---|---|
| Not ready to publish | A field is empty or has a problem. The line shows what the button publishes when you correct it. While a profile loads, the line shows "A profile is loading". |
| Ready to publish | What the button publishes, and to which topic. |
| Some fields need fixing | The number of fields with a problem. |
| Connecting | mqtt-gui connects to the broker. Each publish has its own connection and its own client id. |
| Publishing | The number of messages that mqtt-gui sent, the number that the broker confirmed, and the time. |
| Waiting for the broker | The broker confirmed nothing for 30 seconds. After 2 minutes, the publish fails. |
| Canceling | mqtt-gui stops the publish. |
| Published | The publish is complete. |
| Canceled | You stopped the publish. The line shows how many messages mqtt-gui sent. |
| The publish failed | The error. **View details** shows the full text of a long error. |
| Can't publish now | The password of the session is gone. Refer to the next paragraph. |

At QoS 0, the broker does not confirm messages, so the line shows no confirmed number.

mqtt-gui removes a typed password when a session starts. If the broker of the session needs that
password, you cannot publish until you do one of these:

- Save the password to a profile before you connect.
- Disconnect, type the password again, and publish without a session.

**Cancel** stops the publish. mqtt-gui waits up to 30 seconds for the last message. That message
can arrive at the broker or not. The status line shows how the publish ended. When you look at
another section, a notification tells you that a publish completed or failed. A canceled publish
gives no notification.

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

The data folder holds:

- `mqtt-archive.redb`: the messages and the export log
- `mqtt-secrets.redb`: the password that a profile saved. This file is not encrypted.
- the message files (`inbound`) and the exported files (`exports`)

mqtt-gui puts a `.gitignore` file that holds `*` in a new data folder. It refuses a folder that
already holds files and does not have that `.gitignore` file.

mqtt-gui opens the archive at the first connect or search. It keeps the archive open until it quits
or uses another data folder.
While the archive is open, `mqtt read` and `mqtt export` cannot use that data folder.

When the archive cannot store a message, for example because the disk is full, the session ends with
an error. The next Connect opens the archive again. It refuses to do that while a search or an
export uses the archive.

The data folder cannot change while a session, a save, an export, or a publish runs. The sheet
shows the reason. A change of the data folder removes the results of the Export section.

## Closing the window

When you close the window, mqtt-gui stops the session, the bulk export, and the publish. It quits
when the message files are written, the export files are complete, and the publish ended. When that
takes more than 30 seconds, the window opens again with **Force quit**. The stored messages stay in
the archive after a forced quit.

If the session, an export, a save of a profile, or the publish failed, the window opens again and
shows the error. This includes a save, and an export of one message, that was still running when you
closed the window.

## Failures

| Failure of | Shows in |
|---|---|
| A connection or a session | The Read section. While mqtt-gui tries to connect again, it shows "Can't reach the broker yet" with the reason. |
| A search, or the next page of its results | The Export section, with **Retry** for a page. |
| An export of all matches | The bar at the bottom of the Export section. |
| A publish | The status line of the Publish section. |
| A profile that does not open | The sheet. When the sheet is closed, a notification. |
| A save of a profile | The sheet, and a notification. |
| An export of one message | A notification. |

When you look at another section, a notification also tells you that a session, an export, or a
publish failed.

The window shows at most 140 characters of an error, on one line. When the error is longer,
**View details** opens the full text, and **Copy error** copies it. To close the details, press
**Done** or Escape.

## Notifications

The notifications are at the bottom right of the window, with the newest one in front.

- At most three notifications show. A fourth one removes the oldest one.
- A notification with information closes after 6 seconds. A failure stays until you close it.
- Hold the pointer over the notifications to spread them. Escape folds them again.
- Press Alt+T to go to the notifications with the keyboard. On macOS, press Option+T when no field has
  the focus. In a field, Option+T types a character.
- Tab and Shift+Tab then move between the buttons of the notifications. While the sheet is open, Tab
  in the sheet does not go to the notifications.
- The notifications do not cover the buttons at the bottom of an open sheet. They can cover the fields
  and the close button of the sheet. To use a covered part, close the notifications.
- When the same notification occurs again, the window does not add a second one.
- While the details of a notification are open, new notifications wait.

## Keys

| Key | Does |
|---|---|
| Ctrl+1, Ctrl+2, Ctrl+3 (Cmd on macOS) | Show the Read, the Export, or the Publish section. |
| Ctrl+Enter (Cmd+Enter on macOS) in the Publish section | Presses Publish. |
| Return in the sheet | Presses Connect, or Done when the sheet sets the broker of a publish. In Topic filters, it adds a line. |
| Return in the message body | Adds a line. |
| Return in a field of the archive search | Starts the search, in the Export section. |
| Escape | Closes the sheet, the error details, or the open popover, and folds the notifications. In Filter rows, it clears the text. In a message list, it clears the selection. |
| Ctrl+F (Cmd+F on macOS) | Moves the focus to Filter rows, in the Read section. |
| Down in Filter rows | Moves the focus to the message list. |
| Up, Down, Home, End in a message list | Move the selection. |
| Ctrl+C (Cmd+C on macOS) in a message list | Copies the body of the selected message. |
| Alt+T (Option+T on macOS, when no field has the focus) | Spreads the notifications and moves the focus to the front one, also while the sheet is open. |

The shortcuts with Ctrl do nothing while the sheet or the error details are open. Alt+T does nothing
while the error details are open.

## GPU

mqtt-gui draws with the GPU: DirectX 12 on Windows, Vulkan on Linux, and Metal on macOS. On a
machine without a hardware GPU, the CPU draws the window, and some effects are simpler. When mqtt-gui
cannot create a window, it writes the reason to the terminal and quits. The
[mqtt](../tool-mqtt/readme.md) command needs no window.

## Window

- The window opens at 1280 x 800. The smallest size is 960 x 600.
- You can drag the edge of the sidebar and of the inspector. The content between them keeps at least
  376 points. When the window is too narrow, the inspector gets narrower first, and then the sidebar.
- The colors follow the light or dark setting of the system while mqtt-gui runs.
- On Windows and Linux, the window has the title bar of the system. On macOS, the toolbar is the
  title bar.

## Logging and diagnosing

The window writes its log to `~/.rusted-toolbox/mqtt-gui/logs`, at the level `info`. The
popover of the pill shows the exact path. `--log-level` changes the level, and `--log-level disabled`
always stops the log. When the `RUST_LOG` environment variable is set, it replaces each other level
of `--log-level`.

The log lines of mqtt-gui never hold a password, a message body, or a search text. They hold a topic
in one case only: an error about one message of the archive names the topic of that message. A
failed export, a failed search, or a session with a damaged archive can give such an error. At the
level `debug`, the MQTT client library (rumqttc) also writes lines. Those lines can hold the topics
that you publish to and your topic filters. To see the debug lines of the MQTT engine without them,
use:

```bash
RUST_LOG=info,mqtt_core=debug mqtt-gui
```

At the default level, rumqttc writes one `error` line that starts with "Invalid incoming packet"
when a broker sends a packet that a client must never receive. That line shows the packet of the
broker.

To measure the speed of the window, set `RUNE_PERF_WARN=1` and `RUNE_COMMIT_BUDGET_MS=8`. Then start
mqtt-gui from a terminal with `--log-level debug`. Rune prints each update of the window that takes
more than 8 ms.

## Exit codes

| Code | Meaning |
|---|---|
| 0 | mqtt-gui quit normally. |
| 1 | The window could not start. |
| 2 | A flag is not valid. |

## Demo mode (development)

`mqtt-gui-demo` runs the real window with a made-up broker and a temporary folder. It opens no
network connection. The binary needs the `demo` feature, and release builds leave it out.

```bash
cargo run -p mqtt-gui --features demo --bin mqtt-gui-demo
MQTT_GUI_DEMO=flaky cargo run -p mqtt-gui --features demo --bin mqtt-gui-demo
```

`MQTT_GUI_DEMO` selects the scenario:

| Scenario | Shows | Used by |
|---|---|---|
| `live` (default) | A broker that accepts the connection and sends about 8 messages each second. | The [demo](#demo), and the check "Connected window" |
| `flaky` | The same broker, which drops the connection one time after 6 seconds. | The check "Reconnect" |
| `error-details` | A connect that failed with an error of 2,000 characters, with its details open. | The check "Long error" |
| `profiles` | The sheet over two profiles that load and one that cannot. | The check "Profiles" |
| `burst` | A broker that sends 10,000 messages, at most 2,000 each second, and then nothing. The window can show them at a lower rate. | The tests with the name `burst`, and the check "Speed" |
| `seeded-read` | A connected window with a full list. The inspector shows a message with a topic of 300 characters. The list also holds a retained message and one that is not valid UTF-8. | The check "List and inspector" |
| `seeded-topics` | A connected window with one message from each of 600 topics. The broker refused one topic filter. | The check "Topics" |
| `seeded-export` | The Export section over an archive of 6,000 messages from 40 topics, after a search for `home/+/temperature`. | The check "Export" |
| `publish-paced` | The Publish section while it publishes 10 messages, one each second. | The check "Publish" |
| `publish-template` | The Publish section with Template on, a sensor template, and its sample. | The check "Template" |

No session runs behind `seeded-read` and `seeded-topics`. After 3 seconds, the pill shows "Not
receiving updates". In each scenario, a bulk export writes to `data/exports` in the temporary
folder. The made-up broker confirms each message that you publish.

Debug builds accept the agent flags of Rune, such as `--snap`, `--script`, and `--size`.

The [demo](#demo) comes from the script `.demo/gui/live--read.json`. To record it again on Windows,
run `bash .demos/record.sh gui tool-mqtt-gui` in Git Bash. `.demos/README.md` has the rules.

## Tests

The view tests run the real view without a window, a GPU, or a broker.

```bash
cargo test -p mqtt-gui --features demo,test-harness
```

- One suite sends random actions to the window, from fixed seeds. When it fails, it prints
  `seed=<s> step=<i>` and the last ten actions. The same seed gives the same actions again.
- `tests/secret_hygiene.rs` makes sure that a typed or a stored password does not reach the log, a
  notification, a status line, or the accessibility tree.
- `tests/logging.rs` runs sessions, publishes messages, and exports from an archive with no damage. It
  makes sure that no log line at `info` or above holds a topic or a message body.

The tests with the name `burst` that measure the time of each frame need a release build:

```bash
cargo test -p mqtt-gui --release --lib --features demo,test-harness -- --ignored --nocapture --test-threads 1 burst
```

## Visual checks (per release)

Do each check with the light and with the dark appearance of the system.

Connected window:

1. Start the `live` scenario.
2. Press Connect.
3. Press Connect in the sheet.
4. Make sure that the pill shows "Connected · 1 topic filter".
5. Make sure that new rows arrive and that the list follows them.
6. Press `.*`.
7. Type `(` in Filter rows.
8. Make sure that an error shows below the field, and that the rows stay.
9. Press Disconnect.
10. Make sure that the pill shows "Not connected".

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

Export:

1. Start the `seeded-export` scenario.
2. Make sure that the list shows only topics that end with `temperature`.
3. Press a message, and make sure that the inspector shows its topic.
4. Type `home/#/x` in Topic filter.
5. Make sure that an error shows below the field, and that you cannot press Search.
6. Press Options, and select csv.
7. Make sure that a caption gives a warning about formulas.
8. Press Export all matches.
9. Make sure that the bar shows the number of exported messages.

Publish:

1. Start the `publish-paced` scenario.
2. Make sure that the count in the status line increases by 1 each second.
3. Press Cancel.
4. Make sure that the status line shows "Canceled" with the count.
5. Remove the topic, and press Publish.
6. Make sure that an error shows below Topic, and that the field has the focus.

Template:

1. Start the `publish-template` scenario.
2. Press Regenerate, and make sure that the sample changes.
3. Press Edit…, and make sure that the sheet shows Done and not Connect.

Speed:

1. Set `RUNE_PERF_WARN=1` and `RUNE_COMMIT_BUDGET_MS=8`.
2. Start the `burst` scenario as a release build, with `cargo run --release`.
3. Connect, and select a message while the rows arrive.
4. Make sure that Rune prints no update that takes more than 8 ms.

## Manual checklist (per release)

These checks need a broker on the local machine.

Window:

1. Start mqtt-gui on each operating system that you have.
2. Change the system between light and dark while the window is open.
3. Make sure that the colors of the window change too.
4. Press the pill.
5. Make sure that the log file exists at the path that the popover shows.

Session:

1. Connect to the broker with the topic filter `#`.
2. In a terminal, run `mqtt publish -t demo/a -m hello`.
3. Make sure that the list shows the message.
4. Stop the broker, and make sure that the pill shows "Reconnecting".
5. Start the broker, and make sure that the pill shows "Connected · 1 topic filter".
6. Do steps 2 and 3 again.

Broker that does not answer:

1. Type a host that does not exist, and press Connect.
2. Make sure that the Read section shows "Can't reach the broker yet" with the reason.
3. Press Disconnect, and make sure that the pill shows "Not connected".

Sign-in, with a broker that requires a user name and a password:

1. Connect with a wrong password.
2. Make sure that the pill shows "Failed", and that mqtt-gui does not try again.
3. Type the correct password, and save the settings as a profile.
4. Connect, and make sure that the session starts with the stored password.

Publish while a session runs:

1. Connect to the broker with the topic filter `#`.
2. Publish a message 5 times in the Publish section.
3. Make sure that the Read section shows the 5 messages, and that the session continues.

Closing the window:

1. Set the message files to At end, and connect.
2. Close the window after some messages arrive.
3. Make sure that mqtt-gui quits, and that `inbound` in the data folder holds the message files.

Screen reader:

1. Start the screen reader of the system.
2. Start the `publish-paced` scenario.
3. Make sure that the screen reader does not read each new count.

## Security notes

- The stored password is not encrypted. Protect the profile folder as you protect a password file.
- Without TLS, the password and every message cross the network as plain text.
- Topics, messages, and error texts can come from other machines. mqtt-gui escapes control
  characters before it shows an error or a name.

## Credits

- [Rune](https://github.com/anomalyco/rune) (MIT) draws the window. It contains the font Inter
  (SIL Open Font License).
- The icons are from Lucide. The readme of
  [common-gui-rune](../../libs/common-gui-rune/readme.md#credits) has their licenses.
