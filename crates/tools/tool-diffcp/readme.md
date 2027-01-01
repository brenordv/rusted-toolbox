# diffcp

Copies files and folders from this machine to a remote machine over SSH, like `scp`.

## What it does

`diffcp` logs in to an SSH server and copies files to it with SFTP. It uses the keys, the SSH agent, and the
`known_hosts` file that `ssh` uses. It does not need the `ssh` program. The server needs only an SSH server
with SFTP. For `--checksum` and `--test`, the server also needs a program that calculates hashes.

- A file that exists on the server is overwritten in place. It keeps its permissions and its owner.
- With `--sync` or `--ignore-existing`, the tool skips files that the server has already.
- A new file gets the permissions of the local file, without the ones that the server does not allow. The
  tool does not copy the setuid, setgid, and sticky bits.
- A Windows machine has no such permissions. From there, the server chooses the permissions of a new file.
- The tool never deletes or renames a file on the server.
- The tool sends no password and no file to a server whose key you did not accept.

## Demo

![diffcp copying a folder to a new server, showing what a second run would copy, checking the copied file, and uploading four files with a progress bar](.demo/diffcp.gif)

The server in the recording is `diffcp-demo-server`, a dev-only program behind the `demo` feature. It listens on
127.0.0.1 only. It is slow on purpose, so that you can see the bar. The script of the recording is
`.demo/diffcp.tape`.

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
| `-s, --sync`               | Copies only files that are missing on the server, or differ in size or time.     |
| `-c, --checksum`           | With `--sync`, compares the content of the files and not their times.            |
| `-t, --test`               | Checks the content of each copied file on the server after the copy.             |
| `-p, --preserve-timestamp` | Sets the modification time of each copied file to the local one.                 |
| `-i, --ignore-existing`    | Copies only files that are missing on the server.                                |
| `-d, --dry-run`            | Prints what a run would do, and changes nothing on the server.                   |
| `-w, --workers <N>`        | Uploads up to this many files at the same time, from 1 to 8. The default is 1.   |
| `--progress`               | Shows a progress bar in the terminal.                                            |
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
- When the server runs Windows, a file or folder that keeps one of the names below is an error. The tool
  copies nothing from such a folder. It copies a single file that gets a new name in the destination. Other
  servers get these names as they are.
  - A name with `\`, which Windows uses between the names of folders.
  - A name with `:`, which Windows uses before the name of a hidden part of a file.
  - A name with a dot or a space at its end. Windows removes them, so `a.txt.` would overwrite `a.txt`.
  - The name `NUL`, also with an ending such as `nul.txt`. Windows stores nothing under this name.
- The tool knows a Windows server by the name that the server gives to its software. That name contains
  `Windows`.
- A read-only file arrives as a read-only file. A later run cannot overwrite it, except for the user `root`.
- On a server that ignores letter case, two files with names such as `a.txt` and `A.txt` become one file. With
  `--ignore-existing`, the server refuses the second one, and it counts as failed.
- Two paths can also lead to one file through a link on the server, or through two Unicode forms of one name.
  Use `--workers 1` for such files. If two workers write to one file at the same time, the server gets a mix of
  both files. Only `--test` reports that.

### Files that the server has already

| Options               | What the tool copies                                                         |
|-----------------------|------------------------------------------------------------------------------|
| None of these options | Every file.                                                                  |
| `--sync`              | Files that are missing on the server, or have another size or time there.    |
| `--sync --checksum`   | Files that are missing on the server, or have another size or content there. |
| `--ignore-existing`   | Files that are missing on the server.                                        |

The tool counts the other files as skipped. `--ignore-existing` wins over `--sync` and `--checksum`.

- Use `--sync` together with `--preserve-timestamp` or `--checksum`. Without them, a copied file gets the time
  of the copy, so the next `--sync` copies it again.
- `--sync` compares the modification times in whole seconds. It also overwrites a file that is newer on the
  server.
- `--sync` alone does not compare the content. It skips a changed file when the size and the time are the same.
- `--checksum` works only together with `--sync`. It does not look at the times, and it does not correct them. A
  skipped file keeps its time on the server.
- `--ignore-existing` skips a file that an earlier run left incomplete. `--sync` copies such a file again.
- With `--ignore-existing`, the tool never overwrites a file, also when that file appears on the server during
  the run. The local file then counts as failed.
- Some letters, such as `é`, have two forms in Unicode that look the same. Some servers, such as a Mac, take
  both forms as one name, and the tool does not. When such a server lists a file in the other form, `--sync`
  copies it again, and `--ignore-existing` reports an error.

### The content of a file

`--checksum` and `--test` compare the SHA-256 hash of a file on this machine with the hash of the file on the
server. A program on the server calculates the second hash, so the tool does not download the file.

- `--checksum` runs before the copy. When a file has the same size on both sides, this machine and the server
  each read the full file. A file with another size needs no hash, because the tool copies it. The tool skips
  an empty file when the file on the server is also empty.
- `--test` runs after the last copy. The tool compares what it sent with what the server has now. The last line
  of the output then has the number of good copies. The tool does not check the files that it skipped.

You can use one of the two options, or both.

The server needs the program `xargs`, and also `sha256sum`, `shasum`, or `sha256`. The tool tries these commands
in this order, and uses the first one that works:

```bash
xargs -0 sha256sum
xargs -0 shasum -a 256
xargs -0 sha256 -r
```

These commands are for servers that run Linux, macOS, FreeBSD, or OpenBSD. The tool was not tested with a FreeBSD
or OpenBSD server. The `sha256` of NetBSD has no option `-r`, so a NetBSD server needs `sha256sum` or `shasum`.

The tool runs no other command on the server. It writes the paths of the files to the input of the command, so
the shell of the server does not see them.

- The server must allow the account to run commands. The start files of its shell must print nothing.
- A server that runs Windows does not work with these options. The tool then stops with an error and copies
  nothing.
- A Windows server with other SSH software may not have `Windows` in its name. The tool then tries the commands.
  When none of them works, the tool stops and copies nothing.
- The tool tries the commands on `/dev/null` before it changes anything. When no command works, the tool stops
  and copies nothing. This is also so when no file needs a hash.
- The tool waits 300 seconds at most until a command starts. After that, the hash command has no time limit,
  because large files need a long time.

The server gives no hash for a file that the account cannot read. The tool then prints one warning with the
number of these files, and the option decides what happens:

| Option       | A file without a hash from the server |
|--------------|---------------------------------------|
| `--checksum` | The tool copies the file.             |
| `--test`     | The file counts as failed.            |

With `--preserve-timestamp`, a file counts as failed when the server refuses its time. `--test` does not check
such a file.

### The dry run

With `--dry-run`, the tool logs in, looks at the server, and prints what a run would do. It creates no folder,
copies no file, and sets no time on the server. It prints one line for each action, also without `--verbose`.

With `--checksum`, the dry run compares the content of the files like a real run. With `--test`, it only looks for
a hash command that works.

An error that the tool finds before the first change is also an error of the dry run. The dry run cannot see a
local file that the tool is not able to open, or a server that refuses a write.

### The time of a file

Without `--preserve-timestamp`, a copied file has the time of the copy. With the option, the file has the
modification time of the local file, in whole seconds. The tool sets the access time to the same value. SFTP
has only times from 1970 to 2106. For another time, the tool prints a warning and does not set it. Each run
with `--sync` and without `--checksum` copies such a file again.

### Several files at the same time

The server must answer several requests for each file. With one worker, the next file waits for these answers.
With more workers, other files continue during that time. This helps when you copy many small files.

- All workers use the same connection, so you log in only once.
- The server starts one SFTP session for each worker. With `--test`, the hash command needs one more session.
  When the server refuses a session, the tool stops before it changes anything. Use a lower number then.
- On a very slow connection, use fewer workers. The workers share the connection, so each answer of the server
  takes longer. The tool ends when the server does not answer a request in 300 seconds.
- When there are fewer files to copy than workers, the tool uses one worker for each file.

### The progress bar

`--progress` shows one line on stderr. During the upload, the line has a bar, the size of the part that is done,
the speed, and the time that is left. It also has the number of files that are done. Before and after the
upload, the line has the name of the current step.

- The line appears after the login, and it goes away at the end of the run.
- The tool shows the line only in a terminal. When stderr goes to a file or to another program, there is no line.
- A file that fails also fills its part of the bar.
- Log messages can appear in the same line as the bar. With the default log level, this can happen when the
  connection ends. With a level such as `debug`, it happens often.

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

Look at what a run would do to bring a folder on the server up to date:

```bash
diffcp -r -s -p -d docs ana@example.com:/srv/
```

```text
would copy docs/guide.md (size differs)
would copy docs/new.md (new)
Would copy 2 files (4.20 KB), skipped 400, failed 0.
```

Then do it:

```bash
diffcp -r -s -p docs ana@example.com:/srv/
```

```text
Copied 2 files (4.20 KB), skipped 400, failed 0.
```

Compare the content of the files and not their times, and check the copied files:

```bash
diffcp -r -s -c -t docs ana@example.com:/srv/
```

```text
Copied 2 files (4.20 KB), skipped 400, failed 0. Verified 2.
```

Copy four files at the same time, and show the progress:

```bash
diffcp -r -w 4 --progress photos ana@example.com:/srv/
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
The error then says that the file is incomplete on the server. A local file that gets shorter during the copy
gives the same error. When the run stops early, each worker can leave one incomplete file.

Run the same command again to copy an incomplete file. With `--ignore-existing`, first delete that file on
the server, because the option skips it. Do not leave the option out instead: the run then overwrites the files
that the option protected.

A file that fails the check of `--test` stays on the server. The error says that the hash is different, or that
the server gave no hash. To compare it again and copy it when it differs, run the command with
`--sync --checksum`. If you used `--ignore-existing`, delete that file on the server, and run the same command
again. Do not use `--sync --checksum` instead: the run then overwrites the files that the option protected.

Press Ctrl+C to stop a run. After the login, the tool then names each file that is incomplete on the server,
and it prints how many files it did not reach. With `--test`, it also prints how many copied files it did not
check. Before the login, the tool ends without a message, and nothing changed on the server.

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

- `0`: no file or folder failed. Skipped files, sockets, pipes, and devices do not change this code.
- `1`: the run stopped with an error, or at least one file or folder failed. This is also so in a dry run. A
  file that fails the check of `--test` counts as failed.
- `2`: the command line is wrong.
- `130`: you pressed Ctrl+C after the login. Before the login, the system decides the code.
