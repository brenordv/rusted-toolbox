# Changelog

## 1.0.0
- Initial release: `CaptureRecord`, `ListRecord`, `CaptureCommand`, and `StoreOutcome`; capture
  filters (time, keywords, regex) and their parsers, generic over `CaptureRecord`; the stats
  tracker keyed by source, with an optional cap on distinct sources and a 256-byte cut on
  source keys; `flag_set`; `Pacing`, `checked_count`, and the send limits. Lifted from
  `eh-core`.
