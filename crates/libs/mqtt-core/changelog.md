# Changelog

## 1.0.0
- Initial release: the broker target and its input checks, with TLS from the system roots or a
  CA file; the message model; the link seam over `rumqttc`, with a scripted link for tests; the
  subscriber session, with reconnect backoff, a lossless and a lossy view, and live statistics;
  the publisher, with pacing, templates, and confirmation for each QoS. The reconnect backoff
  comes from `mqtt`.
