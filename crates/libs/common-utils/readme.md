# common-utils

Small, dependency-light helpers shared across the toolbox. Kept free of heavy
dependencies by design; only `anyhow` and `chrono` are used.

Modules:

- `datetime_utc_utils`: filename-safe datetime formatting and elapsed-time helpers.
- `file_system`: home and application folder paths, dated filenames, directory creation. Every
  tool's folder is in the toolbox home, `~/.rusted-toolbox/<package>` (`toolbox_home`,
  `get_app_folder`).
- `string_utils`: filename sanitization, terminal-display escaping, one-line display of outside text and the 140-character failure preview, a capitalized first letter, a cut at a byte limit that splits no character, duration formatting, byte-size formatting, and counts with their noun.
- `constants`: shared size and formatting constants.
