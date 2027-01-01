# diffcp

Copies files and folders from this machine to a remote machine over SSH, like `scp`.

## What it does

`diffcp` logs in to an SSH server and copies files to it with SFTP. It uses the keys, the SSH agent, and the
`known_hosts` file that `ssh` uses. It does not need the `ssh` program. The server needs only an SSH server
with SFTP.

- A file that exists on the server is overwritten in place. It keeps its permissions and its owner.
- A new file gets the permissions of the local file, without the ones that the server does not allow. The
  tool does not copy the setuid, setgid, and sticky bits.
- A Windows machine has no such permissions. From there, the server chooses the permissions of a new file.
- The tool never deletes or renames a file on the server.
- The tool sends no password and no file to a server whose key you did not accept.

## Usage

```bash
diffcp [OPTIONS] <SOURCE>... <DESTINATION>
```

- `SOURCE`: a local file or folder. You can give more than one. A folder needs `--recursive`.
- `DESTINATION`: `[user@]host:[path]`. Without `user@`, the tool uses the name of the local user.

The tool does not expand patterns such as `*.txt`. Most Unix shells do that before the tool starts.

### Options

| Option                     | What it does                                                                     |
|----------------------------|----------------------------------------------------------------------------------|
| `-r, --recursive`          | Copies folders with everything in them.                                          |
| `-p, --preserve-timestamp` | Sets the modification time of each copied file to the local one.                 |
| `-P, --port <PORT>`        | SSH port of the server. The default is 22.                                       |
| `--identity <FILE>`        | Private key file to log in with. The tool then tries no other key.               |
| `--verbose`                | Prints one line for each new folder and each copied file, with the reason.       |

Shared runtime options:

- `--app-header`: prints the tool name, the version, and the settings of the run.
- `--log-level <LEVEL>`: `trace`, `debug`, `info`, `warn`, `error`, or `disabled`. The default is `warn`.
- `--log-to-console`: writes the log to stdout. The default is stderr.
- `--log-to-file`: also writes the log to a file.
- `--rotate-log-file-by-day`: adds the start date to the log file name.

### Where a folder goes

The end of the source decides whether the folder keeps its name. The table shows the result for the
destination `ana@host:/srv`.

| Source                 | The content of the folder on the server |
|------------------------|-----------------------------------------|
| `docs`                 | `/srv/docs/...`                         |
| `docs/`                | `/srv/...`                              |
| `.\docs\` (on Windows) | `/srv/...`                              |
| `.`, `..`, `/`, `C:\`  | `/srv/...`                              |

A second run puts everything in the same place.

### Where a file goes

The table shows the result for the only source `a.txt` and the user `ana`.

| Destination           | The file on the server                                                      |
|-----------------------|-----------------------------------------------------------------------------|
| `ana@host:`           | `a.txt` in the home folder of `ana`                                         |
| `ana@host:~`          | `a.txt` in the home folder of `ana`                                         |
| `ana@host:docs/`      | `docs/a.txt` in the home folder of `ana`                                    |
| `ana@host:/srv/`      | `/srv/a.txt`                                                                |
| `ana@host:/srv`       | `/srv/a.txt` when `/srv` is a folder. If not, the file gets the path `/srv` |
| `ana@host:/srv/b.txt` | `/srv/b.txt`                                                                |
| `ana@[::1]:/srv/`     | `/srv/a.txt`. Put an IPv6 address in brackets                               |

With more than one source, the destination is always a folder.

### Folders on the server

- When the destination folder does not exist, the tool creates it. It does not create the folder above it. If
  that one is missing too, the tool stops before it copies a file. This finds a typing error in the path.
- The tool creates all folders below the destination that it needs, and the empty ones too.
- Folders of different sources with the same path on the server become one folder.
- If two files, or a file and a folder, have the same path on the server, the tool stops before it connects.

### What the tool copies

- The tool follows symbolic links and copies what they point to. This includes links that lead out of the
  folder that you copy. The tool does not warn about them.
- A link that points to nothing and a link that leads into a loop are errors.
- The tool skips sockets, pipes, and devices in a folder, with a warning. It counts them as skipped.
- A file or folder with a name that is not valid UTF-8 is an error.
- When the server runs Windows, a file or folder with one of the names below is an error. The tool copies
  nothing from such a folder. Other servers get these names as they are.
  - A name with `\`, which Windows uses between the names of folders.
  - A name with `:`, which Windows uses before the name of a hidden part of a file.
  - A name with a dot or a space at its end. Windows removes them, so `a.txt.` would overwrite `a.txt`.
  - The name `NUL`, also with an ending such as `nul.txt`. Windows stores nothing under this name.
- The tool knows a Windows server by the name that the server gives to its software. That name contains
  `Windows`.
- A read-only file arrives as a read-only file. A later run cannot overwrite it, except for the user `root`.

### The time of a file

Without `--preserve-timestamp`, a copied file has the time of the copy. With the option, the file has the
modification time of the local file, in whole seconds. The tool sets the access time to the same value. SFTP
has only times from 1970 to 2106. For another time, the tool prints a warning and does not set it.

## Examples

Copy a file to a folder on the server:

```bash
diffcp report.pdf ana@example.com:/srv/reports/
```

```text
Copied 1 file (1.27 MB), skipped 0, failed 0.
```

Copy a folder and one more file, and print a line for each action:

```bash
diffcp -r docs notes.txt ana@example.com:/srv/new --verbose
```

```text
create folder /srv/new
create folder /srv/new/docs
copy docs/guide.md (new)
copy notes.txt (new)
Copied 2 files (4.20 KB), skipped 0, failed 0.
```

Use another port and one specific key, and keep the time of the file:

```bash
diffcp app.toml ana@example.com:/etc/app/ -p -P 2222 --identity ~/.ssh/work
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

One failed file does not stop the others. The error names the file and the reason, and the last line has the
number of failed files. When the server cannot list or create a folder, everything in that folder fails with
one error. When a file has the name of a folder that the tool needs, or the reverse, the tool removes nothing
and reports an error.

The tool writes each file in place. If a copy stops in the middle, the server has only a part of that file.
The error then says that the file is incomplete on the server. Run the same command again. A local file that
gets shorter during the copy gives the same error.

Press Ctrl+C to stop a run. After the login, the tool then names the file that is incomplete on the server,
and it prints how many files it did not reach. Before the login, the tool ends without a message, and nothing
changed on the server.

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

- `0`: the tool copied every file. Skipped sockets, pipes, and devices do not change this code.
- `1`: the run stopped with an error, or at least one file or folder failed.
- `2`: the command line is wrong.
- `130`: you pressed Ctrl+C after the login. Before the login, the system decides the code.
