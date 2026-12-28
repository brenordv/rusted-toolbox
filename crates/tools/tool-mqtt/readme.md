# mqtt

## What it does

`mqtt` is a command-line client for MQTT 3.1.1 brokers. It has four commands:

| Command | What it does |
|---|---|
| `mqtt read` | Subscribes to topic filters, stores every message in a local archive, and prints the messages. |
| `mqtt export` | Writes the archived messages to txt, csv, or json files. |
| `mqtt publish` | Publishes one message, or a template, a given number of times. |
| `mqtt profile list` | Lists the saved connection profiles. |

A bare `mqtt` prints the help and exits with code 2. `mqtt COMMAND --help` shows every flag of a
command.

The shared flags (`--app-header`, `--verbose`, `--log-level`, `--log-to-console`,
`--log-to-file`, `--rotate-log-file-by-day`) go before the command:
`mqtt --app-header read ...`. `--app-header` prints the tool name, the version, and the settings
of the run. The header never shows the password or the message.

## Demo

![mqtt reading the messages of a topic filter, publishing one message, and exporting the archive to json](.demo/mqtt.gif)

The script of the recording is `.demo/mqtt.tape`. It needs a local mosquitto broker.

## Connecting

`read` and `publish` take the connection flags.

| Flag | Default | Meaning |
|---|---|---|
| `-H, --host HOST` | `localhost` | The host name or IP address of the broker. Do not add a scheme or a port. |
| `-p, --port PORT` | 1883, or 8883 with TLS | The port of the broker. |
| `--tls` | off | Connect with TLS. mqtt checks the certificate of the broker against the trusted roots of the system. |
| `--ca-file PATH` | | Also trust the CA certificate in this PEM file. This flag turns TLS on. |
| `-u, --username NAME` | anonymous | The user name. |
| `--password SECRET` | | The password. It needs a user name. |
| `--client-id ID` | generated | The client id for this run. mqtt never saves it. |

```bash
# A local broker, no sign-in
mqtt read

# TLS, a user name, and the password from the environment
MQTT_PASSWORD='...' mqtt read -H broker.example --tls -u ana -t 'home/+/temp'

# A broker with a certificate from a private CA
mqtt read -H broker.internal --ca-file ./internal-ca.pem
```

The password comes from `--password`, or from the `MQTT_PASSWORD` environment variable. The flag
wins when both are set. The process list and the shell history show a password typed on the
command line. Use `MQTT_PASSWORD`, or save the password one time in a profile.

A password without a user name is an error, and the error names where the password came from. A
user name without a password is permitted.

Without TLS, the password crosses the network as plain text. mqtt prints a notice when it sends
a password without TLS to a host that is not the local machine.

Without `--client-id`, mqtt generates a new client id for each run: `mqtt` and 16 hexadecimal
characters. A broker closes the older of two connections that use one client id. Type a client
id only when the broker requires a specific one.

The keep-alive interval is 30 seconds. No flag changes it.

## Reading

```bash
mqtt read                                        # every topic on localhost:1883
mqtt read -t 'home/+/temp' -t 'garden/#'         # two topic filters
mqtt read -t 'home/#' --payload-only | jq .      # payloads only, into jq
mqtt read -t 'home/#' --dump-filter error,timeout
```

### Topic filters and QoS

`-t/--topic FILTER` names a topic filter. Repeat the flag for more filters. `+` matches one topic
level. `#` matches every level below, and is valid only as the last level. The default filter is
`#`, which is every topic. On a shared broker, name a topic filter.

`-q/--qos` is the QoS that mqtt asks for on every subscription: 0, 1, or 2. The default is 0. The
broker can grant a lower QoS. The `Subscribed` notice shows the QoS that the broker granted.

### What a run prints

Each message that passes the text filter prints one line on stdout:

```
home/office/temp<TAB>21.5        default
21.5                             --payload-only
```

mqtt escapes control characters in the topic and in the payload. A tab inside a topic or a
payload prints as `\t`, so the one raw tab on a line always separates the topic from the payload.
A line break inside a payload prints as `\n`, so each message is one line. A payload that is not
valid UTF-8 prints with U+FFFD in place of each invalid sequence.

Notices and the summary go to stderr, so stdout holds only the message lines. Do not use
`--log-to-console` with a pipe, because it sends the log lines to stdout.

A slow reader of the pipe slows the read. mqtt drops no line before the read stops.

The notices on stderr tell you:

- the broker that mqtt connects to
- each topic filter that the broker granted, with its QoS, and each topic filter that the broker
  refused
- a connection that failed or dropped, with the reason
- a reconnect, with the number of attempts
- a broker that closes the connection soon after it opens, again and again

A reason that repeats prints one time.

When the read ends, the summary prints on stderr:

```
Read ended: stopped
Received: 120 | Stored: 120 | Filtered out: 20 | Shown: 100
Average rate: 2.00 msg/s | Peak rate: 7.00 msg/s | Elapsed: 00:01:00.000
Topics: 3 distinct (top 5: home/office/temp 60, home/kitchen/temp 40, garden/pump 20)
```

The summary adds a line for payloads that were not valid UTF-8, a line for the message files
written at the end, and a line for the number of times that the connection dropped. The topic
statistics track 1,000 topics.

"Peak rate" is the highest rate in a period of at least 500 ms, or the average rate when that is
higher.

### Filters

Every message goes to the archive. The text filter selects the messages that print and that go
to message files.

- `--dump-filter KEYWORDS`: a comma-separated list. A message matches when its body contains one
  of the keywords. Case is ignored.
- `--filter-regex PATTERN`: a regular expression for the body. Case is ignored unless the pattern
  starts with `(?-i)`.

`read` has no time filters. MQTT 3.1.1 gives a message no broker time, so the time of a message
is the time mqtt received it. `export` has the time filters.

### Message files (`--disk-mode`)

`--disk-mode immediate` writes each matching message to a file when it arrives.
`--disk-mode at-end` writes the files when the read ends. The default is `off`.

The files go to `-r/--received-msg-path` (default `inbound`, inside the data folder), in one
folder for each day. `--dump-content-only` writes only the message body.

In `at-end` mode, a second Ctrl-C while mqtt writes the files stops the writes. The exit code is
then 130. The messages stay in the archive, and `mqtt export` can write them.

### How a read ends

Ctrl-C ends the read, and so does a reader that closes stdout (`| head -1`). The exit code is 0
for both, because a stop is the normal end of a subscription.

The read fails with exit code 1 when:

- the broker refuses the connection (a wrong user name or password, for example)
- TLS fails before the first connection
- a message over the packet limit arrives
- the archive fails
- stdout fails for a reason other than a closed reader

### Reconnects

When the connection fails or drops, mqtt connects again. The first wait is 500 ms. Each wait
after a failure is two times the last one, up to 30 seconds. After a reconnect, mqtt subscribes
to the topic filters again.

The broker does not keep messages for mqtt while the connection is down. Messages published in
that time are possibly not in the archive. A broker can also close a connection when messages
arrive faster than mqtt stores them. The summary shows the number of times that the connection
dropped.

A broker that is not reachable is not a failure: `mqtt read` tries again until you press Ctrl-C.

### The packet limit

mqtt accepts a payload of up to 16 MiB. A larger message ends the read with an error that names
the limit.

A retained message over the limit arrives on every connection. To find it, subscribe to narrower
topic filters. Then clear it:

```bash
mqtt publish --retain --message '' --topic TOPIC
```

## Where mqtt keeps its data

`-b/--base-data-folder` (default `.mqtt-data`, in the folder you run mqtt in) is the data folder.
It holds:

- `mqtt-archive.redb`: the messages and the export log
- `mqtt-secrets.redb`: the password that a profile saved. This file is not encrypted.
- the message files (`inbound`) and the exported files (`exports`)

mqtt puts a `.gitignore` file that holds `*` in a new data folder. It refuses a folder that
already holds files and does not have that `.gitignore` file.

`read` keeps the archive open while it runs. An `export` of the same data folder at that time
fails and says that the archive is in use.

A `publish` without a profile creates no data folder.

The profiles are in `~/.rusted-toolbox/mqtt/profiles`. Set `MQTT_WORKSPACE` to an absolute folder
path to use another folder. Each profile has its own data folder inside its profile folder.

With `--log-to-file`, the log files go to `~/.rusted-toolbox/mqtt/logs`.

## Profiles

A profile is a saved set of settings with a name. mqtt reads settings only from a profile. It
never reads a `config.json` file from the folder you run it in.

```bash
# Save a profile. The password comes from MQTT_PASSWORD.
MQTT_PASSWORD='...' mqtt read --profile home --save-config -H broker.example --tls -u ana -t 'home/#'

# Use the profile from any folder
mqtt read --profile home
mqtt publish --profile home -t home/office/heater -m on
mqtt export --profile home

# List the profiles
mqtt profile list
```

`--save-config` needs `--profile NAME`. It saves the settings of the run to the profile, creates
the profile if necessary, and then continues with the run. mqtt checks the connection values and
reads the CA file before it saves, so a run that fails there saves nothing. The profile holds the host, the port,
the TLS setting, the user name, the topic filters, the QoS of `read`, the text filter, and the
storage settings.

The password goes to the secrets file in the data folder of the profile. `config.json` never
holds the password. The client id is never saved.

A flag overrides the value of the profile for that run. `--profile` and `-b` do not go together,
because a profile has its own data folder.

The stored password belongs to the broker and the user name of the profile. A run that names
another host, port, or user name does not use the stored password. Profiles with the same data
folder, broker, and user name share one password, and a save of one can change or remove it for
all.

A relative `--ca-file` path that you type with `--profile` is resolved against the current
folder.

`mqtt profile list` prints each profile with its broker, its TLS setting, and its sign-in method.

## Exporting

```bash
mqtt export
mqtt export -f csv --include-metadata false --export-folder out
mqtt export -t 'home/+/temp' --between 2026-07-02T00:00:00Z..2026-07-02T23:59:59Z
```

`mqtt export` reads the archive of the data folder (`-b`, or the data folder of `--profile`). It
fails when the data folder has no archive.

| Flag | Default | Meaning |
|---|---|---|
| `-f, --export-format FORMAT` | `txt` | `txt`, `csv`, or `json`. |
| `--export-folder PATH` | `exports` | The folder for the files. A relative path is inside the data folder. |
| `--condense-output` | off | One file for each month, not one file for each message. |
| `--include-metadata BOOL` | `true` | Write the details (txt) or the metadata columns (csv, json) with the body. |
| `--use-local-time` | off | Use local time, not UTC, for the date folders and the file names. |
| `-i, --ignore-export-log` | off | Export messages again when the export log says that they were exported. |
| `--dump-filter`, `--filter-regex` | | The text filters of `read`. |
| `--older-than`, `--older-or-equal`, `--newer-than`, `--newer-or-equal`, `--during`, `--between` | | Time filters. |
| `-t, --topic FILTER` | every topic | Only the messages whose topic matches this topic filter. |

The time filters use the time that mqtt received the message. A time is RFC 3339
(`2026-07-02T12:34:56Z`) or a date (`2026-07-02`, midnight UTC).

The files are one file for each message under `<YYYY-MM>/<DD>/`, or one file for each month with
`--condense-output`.

- txt: the details (sequence, topic, receive time, QoS, retain flag, duplicate flag, payload
  length) and the body. With `--include-metadata false`, the body only.
- csv: the columns
  `sequence,topic,received_at,qos,retain,duplicate,payload_bytes,raw_payload,message_content`, or
  `message_content` alone without metadata.
- json: the same fields as an object.

`raw_payload` holds the payload as base64 when the payload was not valid UTF-8.

mqtt writes the topic and the message as they are. In a csv file, a cell that starts with `=`,
`+`, `-`, or `@` can run as a formula when a spreadsheet opens the file. This applies to the
topic column and to the message column.

The export log is global for the archive. Without `-i`, a later export skips an exported message
when its file exists in the export folder. With `--condense-output`, a later export skips every
message that was exported before, in any format or folder.

Ctrl-C stops the export between messages. Each file that mqtt wrote is complete, and the exit
code is 130.

## Publishing

```bash
mqtt publish -t home/office/temp -m 21.5
mqtt publish -H broker.example --tls -t home/office/temp --message-file reading.json
echo '{"c": 21.5}' | mqtt publish -t home/office/temp --message-file -
mqtt publish -t demo/ping -m ping -n 60 --interval-ms 1000
```

| Flag | Default | Meaning |
|---|---|---|
| `-t, --topic TOPIC` | required | The topic name. Wildcards are not permitted. |
| `-m, --message TEXT` | | The message, sent as UTF-8. |
| `--message-file PATH` | | Read the message from a file and send it byte for byte. `-` reads stdin. |
| `-n, --count N` | 1 | The number of times to publish the message, from 1 to 1,000,000. |
| `--interval-ms MS` | | The minimum time from the start of one publication to the start of the next, from 1 to 3,600,000 milliseconds. |
| `-q, --qos QOS` | 1 | The QoS of every publication: 0, 1, or 2. |
| `--retain` | off | Ask the broker to keep the message as the retained message of the topic. |
| `--template` | off | Use the message as a template. |
| `--dry-run` | off | Print the rendered messages and publish nothing. |

Give `--message` or `--message-file`, not both. The largest message is 16 MiB.

### What a run prints

A notice on stderr names the topic, the broker, the QoS, and the retain setting. A progress line
on stdout shows the count while the run continues. The summary prints on stdout at the end:

```
Publish ended: completed
Published: 60 of 60 | Confirmed: 60 | Elapsed: 00:00:59.012 | Rate: 1.02 msg/s
```

"Published" counts the messages that mqtt wrote to the connection. "Confirmed" counts the
acknowledgments of the broker: PUBACK at QoS 1, and PUBCOMP at QoS 2. QoS 0 has no
acknowledgment, so a message counts as confirmed when mqtt wrote it. The summary then says
`(QoS 0: written, not acknowledged)`.

Without `--interval-ms`, mqtt publishes as fast as the broker confirms. With `--interval-ms`, the
interval is from the start of one publication to the start of the next. The interval is a minimum,
because the timer of the operating system can wake mqtt later. On Windows, an interval of 1 ms and
an interval of 10 ms both give approximately 64 messages each second.

### How a publish ends

`publish` does not connect again. A connection that the broker refuses, or a connection that
drops, ends the run with exit code 1.

When the broker confirms nothing for 30 seconds while a message waits for its acknowledgment,
mqtt prints a notice. After 2 minutes without a confirmation, the run fails. The messages that
were not confirmed possibly arrived.

Ctrl-C stops the run with the counts at that time. The exit code is 130 when Ctrl-C came before
every message was confirmed.

### Retained messages

With `--retain`, the broker keeps the message and sends it to each new subscriber of the topic.

An empty message with `--retain` clears the retained message of the topic. mqtt refuses an empty
message without `--retain`.

```bash
mqtt publish -t home/office/temp -m 21.5 --retain
mqtt publish -t home/office/temp -m '' --retain      # clears the retained message
```

### Templates (`--template`) and dry runs (`--dry-run`)

With `--template`, the message is a template. Each `{{type option=value}}` placeholder gets a new
mock value in each message. `{{now}}` and `{{utc-now}}` give the time that mqtt builds the
message. `{{sequence}}` gives the number of the message in the run, from 0. `\{{` writes a
literal `{{`. `mqtt publish --help` lists the placeholders and their options.

```bash
mqtt publish -t demo/orders --template -n 5 \
  -m '{"id": {{sequence}}, "customer": "{{person.full-name escape=json}}"}'
```

`--dry-run` prints the rendered messages on stdout, with an empty line between them. It needs
`--template`. It connects to nothing, reads no profile, and still checks the topic. It does not
go with `--profile`, `--save-config`, `--interval-ms`, or `--retain`.

```bash
mqtt publish -t demo/x --template --dry-run -n 3 -m '{"id": {{sequence}}}'
```

A dry run whose reader closes stdout (`| head -3`) ends with exit code 0.

## Exit codes

| Code | Meaning |
|---|---|
| 0 | `read` stopped with Ctrl-C or a closed stdout. `export` wrote everything. `publish` got every confirmation. `profile list` and a dry run completed. |
| 1 | A failure: a value that is not valid, a profile that does not exist, a connection that `publish` could not make or keep, a `read` that failed, message files that mqtt could not write, an archive that is in use. |
| 2 | A usage error from the flags, or a bare `mqtt`. |
| 130 | Ctrl-C stopped an `export`, a `publish` before every confirmation, a dry run, or the message files that `read` writes at the end. |

## Logging

Log lines go to stderr. The default level is `warn`. `--log-level` sets the level: `trace`,
`debug`, `info`, `warn`, `error`, or `disabled`. `--log-to-file` also writes the log to a file.
Use `--log-level info` with `--log-to-file` to record in the log file why a read failed.

The log lines of mqtt never hold a password or a message body.

To see the debug lines of mqtt without the debug lines of the MQTT client library, use:

```bash
RUST_LOG=info,mqtt_core=debug mqtt read ...
```

At `debug`, the client library (rumqttc) can log the topic of each outgoing publication and the
topic filters of each SUBSCRIBE. At the default level, rumqttc logs one `error` line that starts
with "Invalid incoming packet" when a broker sends a packet that a client must never receive.
That line shows a broker problem.

## Live checks (manual, against a local mosquitto)

The test suite needs no broker. Four tests that need one are ignored by default. To run them:

1. Start a broker that accepts anonymous clients on `localhost:1883`.
2. Run `cargo test -p mqtt -- --ignored`.

`MQTT_TEST_BROKER=HOST:PORT` names another broker. Without a broker, a test fails after its
time limit.

Do these checks by hand before a release:

Output line:

1. Run `mqtt read -t 'demo/#'`.
2. In a second terminal, run `mqtt publish -t demo/a -m hello`.
3. Make sure that the read shows the topic, a tab, and the message.

Closed stdout:

1. Run `mqtt read -t 'demo/#' | head -1`.
2. In a second terminal, run `mqtt publish -t demo/a -m hello`.
3. Run the `mqtt publish` command again. mqtt finds the closed stdout when it prints this message.
4. Make sure that the read ends with exit code 0.

QoS:

1. Run `mqtt publish -t demo/a -m hello -n 3 -q 0`.
2. Make sure that the summary shows 3 confirmed messages.
3. Do steps 1 and 2 again with `-q 1`.
4. Do steps 1 and 2 again with `-q 2`.

Retained message:

1. Run `mqtt publish -t demo/kept -m kept --retain`.
2. Run `mqtt read -t 'demo/#'`.
3. Make sure that the read shows the message.
4. Stop the read with Ctrl-C.
5. Run `mqtt publish -t demo/kept -m '' --retain`.
6. Run `mqtt read -t 'demo/#'` again.
7. Make sure that the read shows no message.

Reconnect:

1. Run `mqtt read -t 'demo/#'`.
2. Stop the broker.
3. Make sure that a notice shows the lost connection.
4. Start the broker.
5. Make sure that a notice shows the reconnect.
6. In a second terminal, run `mqtt publish -t demo/a -m hello`.
7. Make sure that the read shows the message.

Stored password, with a broker that requires a user name and a password:

1. Set `MQTT_PASSWORD` to the password.
2. Run `mqtt read --profile NAME --save-config -u USER`.
3. Stop the read with Ctrl-C.
4. Remove `MQTT_PASSWORD` from the environment.
5. Run `mqtt read --profile NAME`.
6. Make sure that the `Subscribed` notice shows.

TLS, with a broker whose certificate a private CA signed:

1. Run `mqtt read -H HOST --ca-file CA.pem`.
2. Make sure that the `Subscribed` notice shows.

## Security notes

- The stored password is not encrypted. The secrets file is in the data folder of the profile.
  Protect that folder as you protect a password file.
- Without `--tls`, the password and every message cross the network as plain text.
- The stored password belongs to the broker and the user name of its profile. mqtt does not send
  it to another host, port, or user name.
- `MQTT_PASSWORD` belongs to no broker. mqtt sends it to the broker that the run or its profile
  names. Set it only for the run that needs it.
- A password on the command line is visible in the process list and in the shell history.
- Topics and payloads come from other clients. mqtt escapes control characters before it prints
  them to the terminal.
- A csv export can hold cells that a spreadsheet runs as formulas. Refer to
  [Exporting](#exporting).
