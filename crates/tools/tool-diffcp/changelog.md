# Changelog

## 1.0.0
- Initial release.
- Copies one file to a remote machine over SSH, with SFTP. The tool does not need the `ssh` program.
- Checks the key of the server against the `known_hosts` file. It asks about a server that is not known, and
  it stops when the key is a different one.
- Logs in with the keys of the SSH agent, the default key files, a key file that you name with
  `--identity`, a password, or the answers to the questions of the server.
