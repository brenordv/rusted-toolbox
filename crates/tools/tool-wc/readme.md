# wc
## What It Is
A port of the GNU coreutils `wc` command to Rust, useful on Windows where it does not exist
as a native command. Prints the newline, word, and byte counts of each FILE, and a line with the
totals when there is more than one FILE.

## Demo

![wc counting one file, two files with the total, accented text, and the lines of a pipe](.demo/wc.gif)

## Examples
### Count one file
```bash
$ wc a.txt
```
Output, with the lines, the words, and the bytes:
```
 2  3 14 a.txt
```

### Count the lines of a pipe
```bash
cat app.log | wc -l
```

### Several files
```bash
$ wc a.txt b.txt
```
Output:
```
 2  3 14 a.txt
 1  1  5 b.txt
 3  4 19 total
```

### Files from a list
```bash
find . -name '*.rs' -print0 | wc -l --files0-from=-
```

### Only the total, for a script
```bash
$ wc -l --total=only a.txt b.txt
```
Output:
```
3
```

## Command-line options
### Tool flags
| Flag                      | Description                                                                                                                |
|---------------------------|----------------------------------------------------------------------------------------------------------------------------|
| `-c`, `--bytes`           | Print the byte counts                                                                                                      |
| `-m`, `--chars`           | Print the character counts                                                                                                 |
| `-l`, `--lines`           | Print the newline counts                                                                                                   |
| `-L`, `--max-line-length` | Print the maximum display width                                                                                            |
| `-w`, `--words`           | Print the word counts                                                                                                      |
| `--files0-from <F>`       | Read the input file names, separated by NUL, from file F; with `-`, read the names from standard input                     |
| `--total <WHEN>`          | When to print a line with total counts: `auto` (the default, with more than one input), `always`, `only`, or `never`       |
| `--debug`                 | Accepted for GNU compatibility; has no effect in this port                                                                 |

Without a count flag, wc prints lines, words, and bytes. The order in the output is always lines,
words, characters, bytes, maximum display width. The order of the flags does not change it. With
`--total=only`, wc prints the totals without a name and no other line.

### Shared flags
These flags are common to every tool in this workspace and have no short form:

| Flag                       | Description                                                                                                                                                                                                                                   |
|----------------------------|-----------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------|
| `--app-header`             | Print the header with tool name, version, and runtime options before the output                                                                                                                                                               |
| `--log-level <LEVEL>`      | Set the log level: `trace`, `debug`, `info`, `warn`, `warning`, `error`, or `disabled` (case-insensitive). Defaults to `warn`. `disabled` silences everything and overrides `RUST_LOG`; every other level yields to `RUST_LOG` when it is set |
| `--log-to-console`         | Send log output to stdout instead of the default stderr                                                                                                                                                                                       |
| `--log-to-file`            | Also write log output to a file                                                                                                                                                                                                               |
| `--rotate-log-file-by-day` | Add the start date to the log file name, for one file per day                                                                                                                                                                                 |
| `--verbose`                | Accepted, but wc does not use it                                                                                                                                                                                                              |

## Exit codes
| Code | Meaning                                                                     |
|------|-----------------------------------------------------------------------------|
| 0    | Every input was counted (also: the output pipe closed early)                |
| 1    | At least one input failed, or the name list cannot be read                  |
| 130  | Interrupted with Ctrl+C; interruption wins over an earlier per-file failure |

## Notes and caveats
- With no FILE, or when FILE is `-`, wc reads standard input. Run in a terminal with no path,
  it waits for typed input; end it with Ctrl+D (Ctrl+Z then Enter on Windows). This is the pipe
  idiom, not a hang.
- Ctrl+C stops wc with exit code 130 and no message, as in GNU wc; `--log-level debug`
  logs the interrupt. On Linux and macOS, while wc waits on typed input, the stop takes
  effect at the next Enter or Ctrl+D.
- After a read error, wc still prints the counts so far and adds them to the total. The message on
  stderr and exit code 1 show the failure.
- File names pass through unmodified. A hostile name can carry terminal control sequences, and a
  name that contains a newline can forge an output line.
- wc opens every name in a list. On Windows, a name such as `\\server\share\file` contacts that
  server. Use only lists that you trust.
- Bytes that are not valid UTF-8 are part of a word. They add no characters and no width, and wc
  prints no warning. A UTF-16 file, which Windows PowerShell 5.1 writes with `>`, gives wrong word
  and character counts for this reason.
- `--log-to-console` sends log output to stdout, the same channel as the counts, so log lines
  interleave with the output unpredictably.
- `--log-level disabled` silences all diagnostics, so a failed file prints no message and the exit
  code is the only sign of failure.
- On non-Windows systems the build scripts do not copy this binary into `dist/`, since coreutils
  already provides `wc`.

## Differences from GNU wc
1. The input is always read as UTF-8. The locale and `POSIXLY_CORRECT` have no effect.
2. A usage error exits with 2, as in every tool here. GNU exits with 1.
3. A closed output pipe ends the run with exit 0, also after an earlier file failed. Ctrl+C exits
   with 130, also when the pipe is closed.
4. `wc < file` with two or more counts pads to 7 columns, as for a pipe.
5. A name list from a pipe is read to its end before the first file is counted, and its columns are
   aligned. GNU handles the names one by one and prints single spaces.
6. `--total` takes the full words only. GNU also accepts a unique start, such as `--total=al`.
7. On Windows a folder is an "Access is denied" error with no output line. GNU prints a line of
   zeros too.
8. `-L` gives a different width for a few characters, such as the soft hyphen.
9. `--debug` has no effect.
10. A file name is printed as it is, also when it contains a newline. GNU quotes that name.
11. A name in a list that is not UTF-8 is an error for that name.
12. An operand that is not UTF-8 is a usage error, and nothing is counted. `head` and `tail` do the
    same.
13. A total above 2^64 - 1 stops at that number. GNU also reports the overflow and exits with 1.
