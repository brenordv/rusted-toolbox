# common-capture

UI-free building blocks for tools that capture, filter, count, and publish messages. Nothing
here prints, renders, connects to a broker, or touches the file system. The eh tool uses this
lib: `eh`, `eh-gui`, `eh-core`, and `eh-persistence`.

| Module | Holds |
|---|---|
| `record` | `CaptureRecord`, `ListRecord`, and `StoreOutcome` |
| `command` | `CaptureCommand` |
| `filters` | `CaptureFilters`, `TimeFilter`, `TextFilter`, and the time parsers |
| `stats` | `StatsTracker`, `StatsSnapshot`, and `SourceStats` |
| `cancel` | `flag_set` and `CANCEL_POLL` |
| `pacing` | `Pacing`, `checked_count`, and the send limits |

## Records

A tool implements `CaptureRecord` for its message type. The filters read a record only through
this trait.

| Method | Returns |
|---|---|
| `key_parts` | the archive key: a source and a number unique within that source |
| `filter_time` | the time that the time filters compare |
| `captured_at` | the local time of the capture |
| `body` | the text that the text filters match |

`ListRecord` adds what a message list needs:

- `key` returns the identity of the record in the archive.
- `row_key` returns the key as text, for a list row and for logs.
- `search_fields` returns the text that a quick search matches besides the body.

`ListRecord` is not object-safe, because `search_fields` returns `impl Iterator`.

`StoreOutcome` is the answer of a sink for one stored record. Its `newly_stored` field is
`false` when the sink already held the record.

## Commands

`CaptureCommand` builds the two commands that each running capture takes: `stop()` and
`update_filters(filters)`. A tool implements the trait for its own command type.

## Filters

`CaptureFilters` holds an optional time filter and an optional text filter. When both are set,
a record must pass both. `matches`, `matches_time`, and `matches_text` take any
`CaptureRecord`.

A time filter compares the time that `filter_time` returns. A record without that time fails
each time filter.

| Filter | Matches the record time `t` |
|---|---|
| `OlderThan(x)` | `t < x` |
| `OlderOrEqual(x)` | `t <= x` |
| `NewerThan(x)` | `t > x` |
| `NewerOrEqual(x)` | `t >= x` |
| `Between { start, end }` | `start <= t <= end` |
| `During(x)` | the second, minute, or hour that `x` names |

`During` takes its window from the finest part of the timestamp that is not zero:

| `During` value | Window |
|---|---|
| `2026-07-02T12:34:56.000Z` | that second |
| `2026-07-02T12:34:00.000Z` | that minute |
| `2026-07-02T12:00:00.000Z` | that hour |

`During` cannot name the minute 12:00 or the second 12:34:00. Use `Between` for those.

A text filter matches the text that `body` returns. `Contains` matches when the body contains
one of its strings, and it ignores case. `TextFilter::keywords` builds a `Contains` filter: it
trims each item and removes the empty items. `TextFilter::regex` compiles a regex that ignores
case. The text `(?-i)` in the pattern makes the regex case-sensitive again. The regex crate
matches in linear time, so a pattern from a user is safe to run on each record.

`CaptureFilters`, `TimeFilter`, and `TextFilter` have serde forms that tools save in their
configuration files. A change to a field name or a variant name changes those files.

`parse_time` reads an RFC3339 timestamp, or a date as midnight UTC. `parse_time_with_granularity`
reads the full timestamp that `During` needs. `parse_window` reads `START..END` into a
`TimeWindow`, and refuses a start that is after the end.

## Statistics

`StatsTracker` counts the events of a run, and `snapshot()` returns a `StatsSnapshot`: the
counters, the rates, and the counts for each source. A source is where a record came from,
for example a partition or a topic.

- `StatsTracker::new` keeps each source that it sees.
- `StatsTracker::with_source_cap` keeps a maximum of `cap` sources. An event from a later
  source adds to `received` and to `untracked_source_events` only. The tracker never drops a
  source that it keeps.
- A source key has a maximum of `MAX_SOURCE_KEY_BYTES` (256) bytes. The tracker cuts a longer
  source on a character boundary and adds `...`. Sources that share their first 256 bytes
  count as one source.

Each `snapshot()` call copies the map of sources and starts a new window for `current_rate`.

## Cancel wait

`flag_set(&flag)` resolves when the flag is set. It reads the flag every `CANCEL_POLL`
(100 ms). Use it as one branch of a `select!`.

## Pacing

- `Pacing::batched()` sends as fast as the batches go.
- `Pacing::interval(d)` sends one event at a time. Each send starts `d` after the start of
  the previous send. `d` is from 1 ms to `MAX_SEND_INTERVAL` (one hour).
- `describe()` returns `batched` or `every <n> ms`.
- `checked_count(count)` returns the count when it is from 1 to `MAX_SEND_COUNT` (1,000,000),
  and an error for any other count.
