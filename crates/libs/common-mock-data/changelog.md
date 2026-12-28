# Changelog

## 4.0.1
- The `sequence` line of `OPTIONS_HELP` names no service. It ends with "(not a number the service
  assigns)". It named the event hub, and tools for other services show the line.
- The same line no longer says that the count starts "at app start".
- `person.birthday` with an `age` gives a person who has that age today. It could give a person
  who is one year younger, or a future date for the age 0.
- `commerce.product-description` uses the correct verb form ("designed to increase revenue").

## 4.0.0
- BREAKING: `DataType` gains `Guid` (`random.guid`), so an exhaustive `match` needs its arm.
  `random.guid` is a random GUID (UUID v4, lowercase with hyphens); `DataType::ALL` holds 33
  types.
- New `template` module: `Template::compile` turns text with `{{type option=value}}`
  placeholders (`\{{` for a literal `{{`) into a template, checking every placeholder's type and
  options up front; errors start with the placeholder's line and column and quote at most 40
  characters. `render(max_bytes, now, sequence)` produces one instance with fresh values,
  failing past the cap with an error that names the placeholder by position and type, never the
  template's text. At most 100,000 placeholders per template. `placeholder_groups()` and
  `OPTIONS_HELP` describe the syntax for help screens.
- `{{now}}` and `{{utc-now}}` render `render`'s `now` as RFC 3339 to the millisecond: local time
  with its UTC offset (`2026-11-15T14:03:07.123-03:00`), or UTC ending in `Z`. They take no
  options, and every one in a render shows the same instant. `placeholder_groups()` lists them as
  the `clock` group.
- `{{sequence}}` renders `render`'s `sequence` in decimal; it takes no options but `escape`, and
  every one in a render shows the same number. `Template::uses_sequence()` says whether a
  template holds one, and `placeholder_groups()` lists it as the `counter` group.
- `escape=json` on any placeholder, the clock ones included, escapes its value for the inside
  of a JSON string (RFC 8259: `"`, `\`, and U+0000 to U+001F). The value takes any ASCII case
  (`json`, `Json`, `JSON`); the `escape` key is lowercase like every option. Any other escape is
  a compile error ("unknown escape 'xml' for person.last-name; use json"). The cap counts the
  escaped value. `OPTIONS_HELP` lists it.
- Fixed: `length` for `internet.password` and `commerce.product-description` is capped at 1 MiB
  (`MAX_LENGTH`), and a larger value returns an error. Before, a large value could abort the
  process on the allocation or exhaust memory. `mock internet.password -n 2000000` now exits 1.
- `DataType::ALL`, `DataType::command()` (the dotted name), and `PartialEq`/`Eq` on `DataType`;
  `from_command` looks names up in `ALL`.
- `locale_is_inert`, moved here from tool-mock.

## 3.0.0
- BREAKING: `MockOptions` gained a `locale: Locale` field, so literal construction needs the
  new field (use `Locale::default()` for the old behavior; every existing generator output is
  unchanged under the default `en`).
- New `Locale` enum covering the 14 locales fake 5.1.0 ships (`en`, `ar-sa`, `cy-gb`, `de-de`,
  `fa-ir`, `fr-fr`, `it-it`, `ja-jp`, `nl-nl`, `pt-br`, `pt-pt`, `tr-tr`, `zh-cn`, `zh-tw`),
  with `from_code` (case-insensitive, `-`/`_` interchangeable), `code`, `all_codes`, and
  `Display`.
- The fake-backed generators honor the locale: the `person.*` types except birthday,
  `internet.username`, `commerce.company`, `commerce.job-title`, and `commerce.industry`.
  `person.email` localizes the name parts; its domain list stays fixed, so non-Latin locales
  produce non-ASCII local parts. fake falls back to its English data for categories a locale
  does not localize, so every locale is valid for every type.
- New `DataType::is_locale_aware` reports whether a type honors the locale; tool-mock uses it
  to warn instead of silently ignoring `--locale` on English-only types.
- Tests: locale code round-trips, unknown-code error, the locale-aware set, per-locale
  generation, and a zh-cn non-ASCII tripwire pinning that dispatch switches data sets.

## 2.0.0
- The `generators` module is no longer public. Its functions assume options
  pre-validated by `generate_mock_data` and could panic on out-of-range input
  when called directly; sealing the module makes `generate_mock_data` (plus
  `models`) the whole public API, so unvalidated options can no longer reach a
  generator. The only known consumer, tool-mock, already used only that entry
  point and needs no change.

## 1.1.2
- Validation now bounds the year-offset options and float precision, closing panic paths that
  were reachable through `generate_mock_data`: `person.birthday` with an `age` past chrono's
  representable years panicked on the fallback date, and `random.date`/`random.datetime`/
  `random.timestamp` with a large `range` panicked inside chrono's date arithmetic. `age` and
  `range` now reject values above 100,000 (`MAX_YEAR_OFFSET`), `precision` above 100
  (`MAX_PRECISION`), each with a clear error.
- `generate_birthday`'s fallback date is built without `expect`; an unrepresentable birth year
  reports an error instead of panicking (defense in depth behind the new validation).

## 1.1.1
- `commerce.product-description` no longer returns an empty string when
  `length` is smaller than one sentence: the first sentence is now cut at the
  last whole word inside the limit (mid-word for limits shorter than the first
  word), so any nonzero `length` yields a non-empty description. Zero still
  yields an empty string, now documented on `MockOptions::length`.
- Removed the dead post-loop truncation branch that the old sentence loop could
  never reach.
- Created the readme: generator catalog, option-to-generator table, and the
  password-is-mock-data positioning.
- Documented that the generator functions assume options pre-validated by
  `generate_mock_data`.
- Grouped the per-generator non-empty tests with rstest (personal, commerce)
  and dropped a password test subsumed by another; added boundary tests for the
  description length contract.

## 1.1.0
- Invalid options now return an error instead of panicking on an empty random
  range: `min > max` for `random.integer` and `random.float`, and a `range` of
  zero for the date, datetime, and timestamp types.
- Fixed password generation to index the charset by character rather than by
  byte, binding the RNG once and collecting the charset once.
- `random.time` now honors `--past` and `--future` (previously the flags did
  nothing), sampling seconds of the day at or before, or at or after, the current
  time.
- Documented every `MockOptions` field and which data types honor it, and added a
  crate doc.
- Grew the test suite from 25 to 47: validation guards, a dispatch table over all
  32 types, a `from_command` round-trip, and the previously untested generators.

## 1.0.0
- Initial release: mock data generators for tool-mock.
