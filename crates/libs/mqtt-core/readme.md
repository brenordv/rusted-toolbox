# mqtt-core

UI-free MQTT capture and publishing: the broker target, the message model, the subscriber
session, and the publisher. The lib also holds what the mqtt tool keeps on disk: the message
archive, `config.json`, and the profiles. Nothing here prints or renders. The mqtt tool uses
this lib: `mqtt` and `mqtt-gui`.

| Module | Holds |
|---|---|
| `connection` | `BrokerTarget`, `TargetInput`, `TlsMode`, `Topic`, `TopicFilter`, `Qos`, and the input checks |
| `models` | `ReceivedMessage`, `MqttMessage`, and `PayloadKind` |
| `link` | the seam between the lib and the MQTT client, and a scripted link for tests |
| `session` | `Session`, its commands, its events, and the reconnect backoff |
| `publisher` | `PublishPlan`, `publish`, and the progress and summary types |
| `storage::archive` | the names of the mqtt files, `MQTT_ARCHIVE`, `open_archive`, and `ArchiveSink` |
| `storage::layout` | `MqttLayout`, the layout of an exported message |
| `storage::search` | `topic_matches` and `topic_predicate` |
| `config` | `MqttConfig`, `load_config`, `save_config`, `find_password`, and the name of a stored password |
| `profiles` | `MQTT_WORKSPACE` |

The lib speaks MQTT 3.1.1 through `rumqttc`. TLS uses the TLS library of the operating system.
The archive, the secrets file, the config file, and the profiles come from
`common-capture-store`.

## Defaults

| Setting | Default |
|---|---|
| Host | `localhost` |
| Port | 1883, or 8883 with TLS |
| TLS | off |
| Topic filter of a read | `#` |
| QoS of a read | 0 |
| QoS of a publication | 1 |
| Sign-in | anonymous |
| Client id | `mqtt` and 16 random hexadecimal digits, new for each target and never saved |
| Keep-alive | 30 seconds, fixed |
| Largest payload | 16 MiB (16,777,216 bytes) |
| Largest packet | the largest payload, a 65,535-byte topic, and 9 bytes of header |
| Data folder | `.mqtt-data` |

`MqttConfig::defaults` holds the host, the TLS setting, the topic filter and QoS of a read, and
the data folder. A front end applies the QoS of a publication. `BrokerTarget::resolve` applies
the others.

## Broker target

`BrokerTarget::resolve` takes a `TargetInput` and returns a target, or an error that names the
bad value. Each value reaches the MQTT client through this function, so a bad value cannot
cause a panic.

- `check_host`, `check_port`, `check_username`, and `check_password_pairing` check one value
  each. A front end can call them while the user types.
- `TlsChoice::CaFile` reads a PEM certificate file of 1 MiB or less. The system roots stay
  trusted when a CA file is set.
- `plain_password_notice` returns a warning when a password goes to a host other than this
  machine without TLS.

`Topic::parse` and `TopicFilter::parse` refuse an empty value, a NUL character, and a value
longer than 65,535 bytes. `Topic::parse` also refuses the wildcards `+` and `#`.
`TopicFilter::parse` also refuses a wildcard in a wrong position.

## Session

`Session::build` takes a `SessionConfig` and a `MessageSink`. It returns the `SessionChannels`
and a future that runs the session. The future ends with a `SessionSummary`.

- The session stores each message through the sink before it shows the message. The sink gives
  each message its sequence number.
- Messages that arrive while the sink writes go to the sink in one `MessageSink::store_all`
  call, at most 5 messages in a call. A slow sink can then keep up with a fast broker.
- Send `SessionCommand::Stop` to end the session. Send `SessionCommand::UpdateFilters` to
  change the filters of the view.
- The filters select what the view shows. The session stores each message, also a filtered one.
- The session reconnects after a lost connection. The wait starts at 500 ms, doubles each
  time, and stops at 30 seconds.
- The broker keeps no messages for the session while the connection is down.
  `SessionSummary::drops` counts the lost connections, so a front end can report the possible
  gap.
- A refused sign-in, a TLS failure before the first connection, and a message over the packet
  limit end the session.

`ViewDelivery` selects what the session does when the consumer reads slowly:

| Value | Behavior |
|---|---|
| `Lossless` | The session waits for the consumer. Use it when each message must reach the output. |
| `Lossy` | The session drops view events and counts them in `ui_dropped`. Use it for a window. |

Each message event holds a `ViewPermit`. Drop the event when the view no longer needs it,
because the permit returns its bytes to the view budget.

## Publisher

`PublishPlan::new` checks the count, the size of the body, and the empty-body rule. An empty
body clears a retained message, so the plan refuses it without `retain`.

`publish` connects, sends the publications of the plan, and waits for the confirmation of each
one. It returns a `PublishSummary` and never retries a lost connection.

| QoS | Confirmation |
|---|---|
| 0 | the client wrote the publication to the connection |
| 1 | the broker sent PUBACK |
| 2 | the broker sent PUBCOMP |

A maximum of 100 publications wait for a confirmation at one time. The run reports a stall
after 30 seconds without a confirmation and fails after 2 minutes.

## Archive

`open_archive` opens the file `mqtt-archive.redb` in a data folder. `ArchiveSink` is the
`MessageSink` that stores each message of a session in that archive.

- The sink gives each message the next sequence number of the archive. The first message of a
  new archive gets 1.
- One write stores the messages of one call and the new last sequence. A failed write stores
  nothing. A refused message ends the call, and the messages before it stay stored.
- The archive keeps the last sequence, so a later run continues after it.
- The key of a message is its topic and its sequence.
- The archive records no broker for a message. One data folder can hold messages from two
  brokers, and nothing shows which broker sent a message.
- The sink refuses a message when the last sequence is damaged. The error text says that the
  archive is damaged.
- The sink also writes a file for each stored message when the disk-write mode asks for it. Call
  `ArchiveSink::finish` at the end of a run to write the files of the at-end mode.
- Call `ArchiveSink::close` to release the archive file.

The file names start with `mqtt-`, so mqtt and another capture tool can use one data folder.
Each tool opens only its own files.

### Exported messages

`MqttLayout` is the layout of an exported message. Pass it to the export functions of the
archive. `ArchiveSink` uses it for the disk-write files.

| Field | Content |
|---|---|
| `sequence` | the sequence number |
| `topic` | the topic, as received |
| `received_at` | the receive time in UTC, with nanoseconds |
| `qos` | 0, 1, or 2 |
| `retain` | `true` or `false` |
| `duplicate` | `true` or `false` |
| `payload_bytes` | the length of the payload in bytes |
| `raw_payload` | the payload as base64 when the payload was not valid UTF-8, and no value for other payloads |
| `message_content` | the body as text |

- A csv or json file with metadata holds these fields in this order.
- A text file with metadata holds the same data as labeled lines, then the body.
- A file without metadata holds the body and no other field.
- The body of a payload that was not valid UTF-8 has the character U+FFFD in place of each
  invalid byte. Export with metadata to keep the exact bytes of a binary payload.
- A file name holds the time and the sequence. The topic never becomes a part of a file name.

### Search by topic

`topic_predicate` makes a search condition from a `TopicFilter`. Pass it to the `search` or
`export` function of the archive, together with the text and time filters.

`topic_matches` compares a topic with a topic filter one level at a time:

- `+` matches exactly one level. An empty level is a level.
- `#` matches all the remaining levels, and also no level. Thus `sensors/#` matches `sensors`.
- A topic that starts with `$` does not match a filter that starts with `+` or `#`.

## Config file

`load_config` and `save_config` read and write the `config.json` of a profile. The lib has no
function that reads a `config.json` from a different folder.

```json
{
  "tool": "mqtt",
  "schema_version": 1,
  "target": {
    "host": "broker.example",
    "port": null,
    "tls": "system-roots",
    "auth": { "username": "sensors", "stored": "local-db" }
  },
  "read": {
    "topics": ["#"],
    "qos": 0,
    "filters": { "time": null, "text": null }
  },
  "storage": {
    "base_data_folder": ".mqtt-data",
    "disk_write": { "mode": "off", "received_msg_path": "inbound", "content_only": false },
    "export": {
      "format": "txt",
      "include_metadata": true,
      "condense_output": false,
      "use_local_time": false,
      "export_folder": "exports",
      "skip_already_exported": true
    }
  }
}
```

- `tool` must be `mqtt`. A file with a different value, or without one, belongs to a different
  tool, and `load_config` returns `ConfigLoad::Foreign` for it.
- `target.port` can be `null`. The port is then 1883, or 8883 with TLS.
- `target.tls` is `"off"`, `"system-roots"`, or `{ "ca-file": { "path": "ca.pem" } }`.
  `MqttConfig::target_input` puts a relative path in the profile folder.
- `read.topics` holds one topic filter or more. Each topic filter gets the one `read.qos`.
- The file must have `target`. Each field of `target` has a default. `read` and `storage` also
  have defaults.
- The file has no client id and no keep-alive. An unknown field makes the load fail.
- `load_config` also checks each topic filter and the QoS. The error names the field, for
  example `read.topics[1]`.
- An error from `load_config` does not show a text value or an unknown field name from the
  file. It can show a number or a boolean that has the wrong type or that is out of range.

### Password

The config file never holds the password. `auth.stored` accepts only `"local-db"`, which says
that the secrets file of the data folder holds the password.

- The secrets file is `mqtt-secrets.redb`. It is not encrypted. On Unix, only the owner can read
  the file.
- The name of a stored password is `password:<host>:<port>:<user name>`. The host is in
  ASCII lowercase and the port is the port that a connection uses. A `%` in the host is written
  as `%25`, and a `:` as `%3A`. Two brokers never have the same encoded name.
- The example above stores its password as `password:broker.example:8883:sensors`. The host
  `fe80::1` with the port 1883 and the same user name gives `password:fe80%3A%3A1:1883:sensors`.
- A secrets file can also hold a password under the old name, with the `%` or the `:` of the host
  as it is. `find_password` reads the encoded name first, and then the old name. The old name of
  one broker can be the same as a name of another broker.
- A config with a different host, port, or user name finds no stored password.
  `MqttConfig::target_input` then fails and asks for the password. The old password does not go
  to the new broker.
- A password that the caller gives for a run has priority over the stored password.
- `save_config` stores a given password only when `auth.stored` is set. It writes the password
  before the config file.
- `save_config` then removes the password that the replaced config file used and the new one does
  not use. It removes nothing when the data folder changed. The other passwords in the data folder
  stay.
- Profiles with the same data folder, broker, and user name share one password, and a save of one
  can change or remove it for all.
- `save_config` never removes a password that another broker can read under an old name. The old
  password of an IPv6 broker can thus stay in the secrets file.
- `save_config` refuses a password without a user name, and a set `auth.stored` when no
  password is given or stored. It also refuses an empty CA file path. A refused save writes
  nothing.

## Profiles

`MQTT_WORKSPACE` describes the folder that holds the profiles of mqtt. Pass it to
`Workspace::locate` of `common-capture-store`.

- The default folder is `.rusted-toolbox/mqtt/profiles` in the home folder of the user.
- The variable `MQTT_WORKSPACE` sets a different folder. Its value must be an absolute path.

A profile folder has this content:

```
<workspace>/
  home-broker/
    config.json
    .mqtt-data/
      mqtt-archive.redb
      mqtt-secrets.redb
```

## Security notes

- The `Debug` text of a target, a session configuration, a message, and a publish plan holds no
  password, user name, topic, or body.
- The `Debug` text of an `MqttConfig` holds the user name and the topic filters. It holds no
  password. The `Debug` text of `SensitiveValues` shows only the source of the password.
- The log lines of `load_config`, `save_config`, and `MqttConfig::target_input` hold the path of
  the config file and labels. They hold no user name.
- Another local account that reads the secrets file or replaces the archive is outside the
  threat model.
- A log line holds counts, the host, and labels. A user name or a topic appears only at
  `trace`. A payload and a password never appear.
- Topics and payloads come from any client that publishes on the broker. The lib stores and
  forwards them unchanged. The front end must escape them before it shows them.
- Queued memory has byte limits: the packet limit, 4 queued packets, 5 packets in one write, and
  64 MiB of queued view events.
- The session ignores a SUBACK that it did not ask for.
- A time filter has no use on a live session, because the filter compares the receive time.
  Pass only a text filter.
- Another local account that reads the process memory or the command line is outside the
  threat model.

## Logging

The lib logs through `tracing`. `rumqttc` logs through the `log` crate. At `debug`, `rumqttc`
writes one line for each outgoing publication with its topic, and the filter list of each
SUBSCRIBE. Use this setting to get the debug lines of the lib without those lines:

```
RUST_LOG=info,mqtt_core=debug
```

## Tests

The tests use a scripted link and a paused clock, so they need no broker. The feature
`test-support` makes the scripted link (`link::scripted`) available to other crates.

The live tests need a broker and do not run by default. Run them with this command:

```
MQTT_TEST_BROKER=localhost:1883 cargo test -p mqtt-core -- --ignored --test-threads 1
```

| Variable | Value |
|---|---|
| `MQTT_TEST_BROKER` | `host:port` of a broker without TLS that accepts an anonymous client |
| `MQTT_TEST_BROKER_TLS` | `host:port` of a TLS broker with a certificate from a public CA |
| `MQTT_TEST_BROKER_SELF_SIGNED` | `host:port` of a TLS broker with a self-signed certificate |
| `MQTT_TEST_BROKER_CA` | the path of that self-signed certificate, as a PEM file |

A live test fails when its variable is not set. To run only the tests of one broker, add a
part of the test name before `--`.
