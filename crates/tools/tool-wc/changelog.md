# Changelog

## 1.0.0
- Initial release: a port of GNU wc. It prints the newline, word, and byte counts of each file, and
  a line with the totals when there is more than one file.
- Options: `-c`, `-m`, `-l`, `-L`, `-w`, `--files0-from`, `--total`, and `--debug`, with the long
  forms of GNU.
- The readme lists the differences from GNU wc.
- Exit codes: 0 when every input was counted, 1 when an input failed, 2 for a usage error, and 130
  after Ctrl+C.
