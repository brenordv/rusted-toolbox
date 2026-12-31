# Changelog

## 2.0.1
- Ctrl+C on a pipe into `seal encrypt -o FILE` exits with 130 and removes the file with part of the
  data. Before, `seal` kept that file and exited with 0. In rare cases the pipe ends before `seal` sees
  the Ctrl+C, and the file stays. The readme says how to check.
- After Ctrl+C, the exit code is 130 also when the output pipe is already closed. Before, it was 0.
- Internal: `seal` takes its run outcome and its exit codes from `common-cli`, and its tests start it
  through a shared helper.
- An X25519 key from seal 1.1.0 or earlier gets an error that says why it is refused. The error for a
  recipient also shows the expected `age1pq1...` form.
- The help of `encrypt` and `watch` shows `age1pq1...` keys, and so does the error for a missing
  recipient.
- `seal watch` stops with an error and exit code 1 when its watch folder disappears. It used to
  continue, and it never sealed the files of a new folder at the same path.
- `seal` refuses `--app-header` and `--log-to-console` with exit code 2 when stdout holds an identity,
  a sealed file, or an opened file. The header or the log lines used to go into that data.
- Identity files and recipients files can be UTF-16 or start with a byte order mark. Windows
  PowerShell 5.1 writes such a file for `seal keygen > key.txt`.

## 2.0.0
- Built on `seal-crypto` 2.0.0: `keygen` writes a post-quantum identity
  (`AGE-SECRET-KEY-PQ-1...`, public key `age1pq1...`), and `encrypt`, `decrypt`, and `watch`
  take only those keys. An identity file or `age1...` recipient made by seal 1.1.0 or earlier
  is refused, so a file sealed to one has to be decrypted with seal 1.1.0 (or the `age` CLI).

## 1.1.0
- With `--log-to-file`, log files go to `~/.rusted-toolbox/seal/logs` (they went to
  `~/.seal/logs`). The old folder is not moved, since another program may use that name;
  delete it if it holds only seal's logs.

## 1.0.1
- On Windows, `seal watch` could hang while stopping. It is now built with `notify` 8.2.2, which stops the watcher from re-arming reads on closed handles, the cause of a deadlock when Windows reused them.

## 1.0.0
- Initial release: `keygen` (identity file with atomic overwrite guard, public key on
  stdout, or the full identity to stdout with a stderr notice), `encrypt` (repeatable
  `-r` literals and `-R` files, `--armor`, file or stdin input), and `decrypt`
  (repeatable `-i` identity files, poisoned output removed on failure).
- Default naming via the shared rule: encrypt appends `.age` to the whole file name,
  decrypt strips exactly one; `-o` overrides, `-o -` forces stdout.
- One overwrite rule: an existing output path is refused without `--force`; writes go
  through a temp file renamed into place.
- Binary ciphertext aimed at a terminal is refused; armored output and plaintext are
  allowed through.
- Exit codes 0/1/130, usage errors 2; a consumer closing the output pipe ends the run
  with exit 0.
- `watch` subcommand implemented: watches a folder (top level only) and seals every
  file that appears or changes into the safe folder, replacing previous outputs
  atomically. Public-key only, like the rest of the tool.
- Startup arms the watcher first, then one sweep seals every file whose output is
  missing or older than its source, catching changes made while the tool was down.
- Temp-artifact names (`~$` prefix; `.tmp`, `.part`, `.crdownload`, `.swp` suffixes),
  dotfiles, and `.age` files are skipped; a locked source is retried 5 times with
  doubling backoff from 100 ms, then given up until its next change event.
- The watch and safe folders are refused when one resolves inside the other; the
  check compares canonicalized paths and repeats before every recovery sweep.
- Watcher errors that may have lost events re-check confinement and re-sweep; a dead
  watcher or vanished watch folder ends the run with exit 1 after the summary prints.