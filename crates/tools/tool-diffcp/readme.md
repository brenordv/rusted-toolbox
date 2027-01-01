# diffcp

Copies a file from this machine to a remote machine over SSH, like `scp`.

## What it does

`diffcp` logs in to an SSH server and copies one file to it with SFTP. It uses the keys, the SSH agent,
and the `known_hosts` file that `ssh` uses. It does not need the `ssh` program. The server needs only an
SSH server with SFTP.

- A file that exists on the server is overwritten in place. It keeps its permissions and its owner.
- A new file gets the permissions of the local file, without the ones that the server does not allow. The
  tool does not copy the setuid, setgid, and sticky bits.
- A Windows machine has no such permissions. From there, the server chooses the permissions of a new file.
- The tool never deletes or renames a file on the server.
- The tool sends no password and no file to a server whose key you did not accept.

## Usage

```bash
diffcp <SOURCE> <DESTINATION> [OPTIONS]
```

- `SOURCE`: the local file.
- `DESTINATION`: `[user@]host:[path]`. Without `user@`, the tool uses the name of the local user.

### Options

| Option              | What it does                                                              |
|---------------------|---------------------------------------------------------------------------|
| `-P, --port <PORT>` | SSH port of the server. The default is 22.                                |
| `--identity <FILE>` | Private key file to log in with. The tool then tries no other key.        |
| `--verbose`         | Prints one line for the file, with the reason for the copy.               |

Shared runtime options:

- `--app-header`: prints the tool name, the version, and the settings of the run.
- `--log-level <LEVEL>`: `trace`, `debug`, `info`, `warn`, `error`, or `disabled`. The default is `warn`.
- `--log-to-console`: writes the log to stdout. The default is stderr.
- `--log-to-file`: also writes the log to a file.
- `--rotate-log-file-by-day`: adds the start date to the log file name.

### Where the file goes

The table shows the result for the source `a.txt` and the user `ana`.

| Destination           | The file on the server                                                      |
|-----------------------|-----------------------------------------------------------------------------|
| `ana@host:`           | `a.txt` in the home folder of `ana`                                         |
| `ana@host:~`          | `a.txt` in the home folder of `ana`                                         |
| `ana@host:docs/`      | `docs/a.txt` in the home folder of `ana`                                    |
| `ana@host:/srv/`      | `/srv/a.txt`                                                                |
| `ana@host:/srv`       | `/srv/a.txt` when `/srv` is a folder. If not, the file gets the path `/srv` |
| `ana@host:/srv/b.txt` | `/srv/b.txt`                                                                |
| `ana@[::1]:/srv/`     | `/srv/a.txt`. Put an IPv6 address in brackets                               |

A destination that ends in `/` must be a folder that exists. The tool does not create folders.

## Examples

Copy a file to a folder on the server:

```bash
diffcp report.pdf ana@example.com:/srv/reports/
```

```text
Copied 1 file (1.27 MB), skipped 0, failed 0.
```

Use another port and one specific key, and print a line for the file:

```bash
diffcp app.toml ana@example.com:/etc/app/ -P 2222 --identity ~/.ssh/work --verbose
```

```text
copy app.toml (overwrites)
Copied 1 file (812 bytes), skipped 0, failed 0.
```

## The key of the server

The tool compares the key of the server with the `known_hosts` file in your `.ssh` folder.

| What the file has                    | What the tool does                                                    |
|--------------------------------------|-----------------------------------------------------------------------|
| The key of the server                | It connects.                                                          |
| Another key for the server           | It stops. No option turns this check off.                             |
| The key in a `@revoked` line         | It stops.                                                             |
| Nothing about the server             | It shows the key and asks you. Type `yes` to accept and save the key. |
| Nothing, and there is no terminal    | It stops. Connect once from a terminal.                               |

Limits of this check:

- The tool does not read patterns such as `*.example.com`, and it does not read `@cert-authority` lines. A
  server that only such a line names is not known, so the tool asks you about its key.
- The tool does not read the file `known_hosts2` in your `.ssh` folder, and it does not read the
  `known_hosts` file of the whole system.
- The fields of a host line must have one space between them. The tool stops at a line with a tab.
- The tool also stops when the file names the server and has no key for it.

## The login

The tool tries these methods in this order, and stops at the first one that works:

1. The keys of the SSH agent. On Windows, this is the agent of OpenSSH.
2. The files `id_ed25519`, `id_ecdsa`, and `id_rsa` in your `.ssh` folder.
3. The password, or the questions that the server asks. You have three tries.

With `--identity`, the tool tries only that key, and then the password. The tool asks for the passphrase
of a key when it needs it. Press Enter to skip that key.

Many servers end the connection after a few wrong keys. When your agent has many keys, use `--identity`.

A login without a question works only with a key. In a script, use a key without a passphrase or an SSH
agent. The tool does not read the `config` file of `ssh`, and it does not log in with a certificate.

## When a copy fails

The tool writes the file in place. If the copy stops in the middle, the server has only a part of the
file. The error then says that the file is incomplete on the server. Run the same command again. A local
file that gets shorter during the copy gives the same error.

Do not copy a file onto itself, for example over SSH to the same machine. The tool empties the destination
first, so the content of the file is lost.

Without a terminal, the tool waits 60 seconds at most for the connection and the login. With a terminal,
it waits 30 seconds at most for the connection, and the login has no limit. The limit of 30 seconds covers
all addresses of the server name together.

After the login, the tool ends about two minutes after the connection stops working. When the connection
works and SFTP does not answer a request, the tool ends after 300 seconds.

For a bug report, set `RUST_LOG` to `warn,diffcp=debug` and add the log. That log has the names of your
files and of the server, and never a password.

Do not publish the log of `--log-level debug` or `--log-level trace`. It also shows each line of your
`known_hosts` file, with the names and the public keys of all your servers.

## Exit codes

- `0`: the tool copied the file.
- `1`: the tool did not copy the file, or the server has only a part of it.
- `2`: the command line is wrong.
