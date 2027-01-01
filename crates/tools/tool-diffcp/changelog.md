# Changelog

## 1.0.1
- Internal: two tests hash 50,000 paths in one command, with a time limit of 60 seconds. When one of them
  stops at that limit, its message now says how far the test server got. The message gives the bytes of
  the list that the test server read and the files that it hashed. It also gives the paths whose lines
  the test server wrote to its output. The behavior of the tool does not change.

## 1.0.0
- Initial release.
- Copies files and folders to a remote machine over SSH, with SFTP. The tool does not need the `ssh` program.
- Copies folders with `--recursive`. The end of the source decides whether a folder keeps its name: `docs` or
  `docs/`.
- Sets the modification time of each copied file to the local one with `--preserve-timestamp`.
- With `--sync`, copies only files that are missing on the server, or that have another size or modification
  time there.
- With `--sync --checksum`, compares SHA-256 hashes of the content and not the times. A program on the server
  calculates the hashes there.
- With `--test`, checks the hash of each copied file on the server after the copy.
- With `--ignore-existing`, copies only files that are missing on the server.
- With `--dry-run`, prints what a run would do, and changes nothing on the server.
- With `--workers`, uploads up to 8 files at the same time. The default is 1.
- With `--progress`, shows a progress bar on stderr. The bar appears only in a terminal.
- One failed file does not stop the others. After an error or Ctrl+C, the tool names each file that is
  incomplete on the server.
- Checks the key of the server against the `known_hosts` file. It asks about a server that is not known, and
  it stops when the key is a different one.
- Logs in with the keys of the SSH agent, the default key files, a key file that you name with
  `--identity`, a password, or the answers to the questions of the server.
- Dev-only demo server (`--features demo`, binary `diffcp-demo-server`) for the recording. Release builds
  leave it out.
