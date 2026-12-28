# Changelog

## 1.0.0
- Initial release: the broker target and its input checks, with TLS from the system roots or a
  CA file; the message model; the link seam over `rumqttc`, with a scripted link for tests; the
  subscriber session, with reconnect backoff, a lossless and a lossy view, and live statistics;
  the publisher, with pacing, templates, and confirmation for each QoS. The reconnect backoff
  comes from `mqtt`.
- A session and a publish run close the connection to the broker before they return.
- `SessionSummary::drops` counts the connections that a session lost.
- The message archive: the file `mqtt-archive.redb` in a data folder, and a sink that gives each
  message its sequence number in the write that stores it. Messages that arrive together go into
  one write.
- The layout of an exported message, with the exact bytes of a binary payload as base64.
- A search of the archive by topic filter.
- The `config.json` of a profile. The password goes to the file `mqtt-secrets.redb` under the
  broker and the user name. The log line of a connection says if the password came from a flag,
  from the environment, from a window (`typed`), or from the file.
- The name of a stored password encodes a `%` and a `:` in the host, so two brokers never have the
  same encoded name. `find_password` also finds a password under the name without the encoding.
- `save_config` removes only the password that the replaced config used. The other passwords in the
  data folder stay. Profiles with the same data folder, broker, and user name share one password,
  and a save of one can change or remove it for all.
- `TargetConfig::effective_port` gives the port that a connection uses: the port of the config, or
  the default port for the TLS setting.
- The workspace of profiles, with the variable `MQTT_WORKSPACE`.
