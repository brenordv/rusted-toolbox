# mqtt-core

UI-free MQTT capture and publishing: the broker target, the message model, the subscriber
session, and the publisher. Nothing here prints, renders, or writes a file. The mqtt tool uses
this lib: `mqtt` and `mqtt-gui`.

| Module | Holds |
|---|---|
| `connection` | `BrokerTarget`, `TargetInput`, `TlsMode`, `Topic`, `TopicFilter`, `Qos`, and the input checks |
| `models` | `ReceivedMessage`, `MqttMessage`, and `PayloadKind` |
| `link` | the seam between the lib and the MQTT client, and a scripted link for tests |
| `session` | `Session`, its commands, its events, and the reconnect backoff |
| `publisher` | `PublishPlan`, `publish`, and the progress and summary types |

The lib speaks MQTT 3.1.1 through `rumqttc`. TLS uses the TLS library of the operating system.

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

A front end applies the topic filter and QoS defaults. The lib applies the others in
`BrokerTarget::resolve`.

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
- Send `SessionCommand::Stop` to end the session. Send `SessionCommand::UpdateFilters` to
  change the filters of the view.
- The filters select what the view shows. The session stores each message, also a filtered one.
- The session reconnects after a lost connection. The wait starts at 500 ms, doubles each
  time, and stops at 30 seconds.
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

## Security notes

- The `Debug` text of a target, a session configuration, a message, and a publish plan holds no
  password, user name, topic, or body.
- A log line holds counts, the host, and labels. A user name or a topic appears only at
  `trace`. A payload and a password never appear.
- Topics and payloads come from any client that publishes on the broker. The lib stores and
  forwards them unchanged. The front end must escape them before it shows them.
- Queued memory has byte limits: the packet limit, 4 queued packets, and 64 MiB of queued view
  events.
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
