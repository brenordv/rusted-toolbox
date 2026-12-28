# seal-gui

The desktop companion to [seal](../tool-seal/readme.md): key-based file
encryption over the age format, in a window instead of a terminal.

Three tabs, switched from the header row or with `mod+1`, `mod+2`, and `mod+3`:

- **Text**: type or paste text, check recipients (or paste one key), and Seal
  produces ASCII armor ready for chat or email; Unseal takes armored text back
  with your identity file. The output sits in a selectable box with "Copy
  output". Unsealing something that is not text points you at the Files tab
  instead of showing garbage. `mod+enter` seals or unseals from any field.
- **Files**: drop files on the list from your file manager, or add them one at
  a time with "Add files…". Only regular files join: a dropped folder, pipe, or
  device is left out and the status line says why. One mode per run, Seal or
  Unseal; Unseal accepts only `.age` files and marks any other row before the
  run can start. Outputs land next to each input (`report.pdf` becomes
  `report.pdf.age`) or in a folder you choose. A row whose output exists is
  skipped unless "Overwrite existing files" is checked, and the row says so
  before you start. A run never replaces one of its own files, even with that box
  checked. When an earlier row of the run already wrote the output of a row, the
  row fails and its error names the output. With the box checked, a row also fails
  when its output is another file in the list. Every row shows
  its own result; one failed file never stops the rest, and the status line
  counts the batch and ends with a summary.
- **Keys**: generate a key pair (the identity file is written where you choose
  in the save dialog; only the public key comes back, with "Copy" and "Add to
  recipient book"). Picking a file that already exists asks once more, in the
  window, before replacing it. The recipient book holds named `age1pq1...` keys
  the other two tabs offer as checkboxes; "Delete" asks once more ("Confirm
  delete") before an entry goes, and labels must be unique. The About group
  shows where the log file is.

Each tab has one status line at the bottom: what runs, what another tab runs,
or what your last action found. It stays until your next input on that tab.
Everything cryptographic runs through the same `seal-crypto` engine as the
CLI, on one background thread, so the window stays live during large files.

seal-gui accepts only post-quantum keys. Files sealed here open with any age
tool that supports these keys, for example `age` 1.3.0 or later. seal-gui also
opens files that such a tool sealed to your post-quantum key. It refuses the
X25519 keys (`age1...` and `AGE-SECRET-KEY-1...`) that seal-gui 2.0.1 and
earlier made. To open a file sealed to such a key, use seal-gui 2.0.1 or the
`age` CLI.

## Demo

![seal-gui sealing a short note to a pasted public key, then showing the armored output](.demo/gui/text-encrypt.gif)

![seal-gui adding report.txt on the Files tab, sealing it to a pasted key, and the row done](.demo/gui/files-encrypt.gif)

Recorded with `seal-gui-demo`, a dev-only binary behind the `demo` feature that runs the real
window and worker over a settings file in a temporary folder; the pasted key is a public key
made for the demo. `bash .demos/record.sh gui tool-seal-gui` re-records them (see
`.demos/README.md`).

## Security notes

- **There is no paste box for secret keys.** Unsealing takes the identity as
  a file you pick, never as text in a field: a secret in a text field ends up
  in clipboards, undo buffers, and screenshots.
- **The generated secret never reaches the window.** The worker writes the
  identity file (owner-only permissions on Unix) and only the public key comes
  back. It never writes over an existing identity file unless you confirm in
  the window, whatever the system's save dialog asked.
- **The config is trusted input.** Whoever can write `config.json` decides
  which key "Alice" means, so it lives in your user profile (see below), not
  the launch directory. An attacker who can already write to your profile is
  the compromised-machine case the threat model excludes.
- **Names from outside are shown cleaned.** File names and labels show control
  and right-to-left override characters as spaces, on screen and to screen
  readers.
- **Passphrase-encrypted age files are refused**, as in the CLI: seal is
  key-based only.
- What sealing does and does not protect (no signatures, names and sizes
  visible, plaintext stays on disk) is spelled out in the
  [seal readme](../tool-seal/readme.md); it applies here unchanged.

## Config

Convenience state is remembered in `config.json` in seal-gui's folder,
`~/.rusted-toolbox/seal-gui/`. It holds the recipient book (labels and public
keys), the last identity file, the last output folder, and the overwrite
choice. No field can hold a secret. With no home folder nothing is saved.

Versions before 2.0.0 kept the file in the per-user config folder:
`%APPDATA%\seal\` on Windows, `$XDG_CONFIG_HOME/seal/` (or `~/.config/seal/`)
elsewhere. On start seal-gui moves a `config.json` from there when it carries
seal's marker, and logs a warning naming both paths. A file there with another
tool's marker is left alone; one that cannot be read is left alone with a
warning. When the file cannot be moved, the old one stays in use and every
start warns; when another program holds the old file open so it cannot be
removed (Windows), the new one is used and every start warns until the old one
is deleted; with files in both places, the new one is used and every start
warns.

The file is saved whenever one of those changes, through a temp file and a
rename, so a crash never truncates the book. If a save fails (a read-only
profile, a full disk), a caption on every tab says so until a later save
works, and closing the window tries once more.

The file carries a `"tool": "seal"` marker. A `config.json` at that path whose
marker is missing, names another tool, or does not parse is left alone and
never overwritten: a caption says so, and changes in this session are not
saved until the file is moved or fixed.

## Logging

File logging is on by default, because a window has no visible terminal. The
log holds when each job starts and ends, file paths, and failure text; never
the text being sealed or unsealed, a key, or what was copied. The default
level is `info`. The Keys tab's About group shows the folder:
`.rusted-toolbox/seal-gui/logs/` in your home folder.

The shared logging flags still apply:

- `--log-level <level>`: `trace` to `error`, or `disabled` to silence
  everything, the file included.
- `--log-to-console`: also log to stdout (useful when started from a shell).
- `--rotate-log-file-by-day`: date-stamped log files instead of one file.

## Jobs

One background thread runs one job at a time; a button that would start a
second one is disabled while one runs, and the status line says which (a Files
batch is one job, however many files it holds). If the thread ever stops, a
caption on every tab says so and the window needs a restart; nothing hangs.

When you close the window during a job, the window goes at once. The program
stays until the job ends.

- The close does not cancel the job, and nothing in the window cancels a
  running job.
- Wait for the log line `job finished` or `job failed` before you use the files
  or seal them again. The default log level shows both lines. The level `warn`
  hides `job finished`.
- The line `the worker thread stopped without being asked to` means that the
  job did not finish.
- Before you delete the originals, make sure that the `job finished` line shows
  `failed=0` and `skipped=0`. A skipped file has an older output.
- During the wait, seal-gui can write this line to stderr every three seconds:
  `rune: still quitting ... ms after the quit started: ...`. The line is normal.
- These causes can still cut a running job:
  - Quit on macOS
  - a sign-out
  - Ctrl+C in the terminal
  - a close of the console or terminal window
  - a GPU thread that is stuck for 10 seconds
- On Windows, a start from Explorer opens a console window too. It stays open
  during the wait. Do not close it before the job ends.
- A cut Unseal can leave a file `.tmp*` with readable content in the output
  folder. Delete that file.

## Linux

File dialogs go through the XDG desktop portal (most desktops ship one; on a
minimal system install `xdg-desktop-portal` and a backend for your desktop).
The Files list takes dropped files on X11 and on Wayland.

## Exit codes

| Code | Meaning                                    |
|------|--------------------------------------------|
| 0    | window closed normally                     |
| 1    | the window or the app could not be created |
| 2    | usage error (unknown flag)                 |

## Manual checklist (per release)

- Launch on each OS available, in light and dark appearance: the tabs switch
  by pointer and by `mod+1` to `mod+3`, and focus rings show on buttons and
  fields.
- Seal a text snippet, then unseal it; paste the armor into `rage` or `age`
  once as an interop check.
- Drop files from the file manager onto the Files list: the list lights up
  during the drag, rows land on the drop. Drop a folder: it is left out and
  the status line says why. Seal a mixed batch and read the summary.
- Unseal into a chosen folder.
- Generate a key pair to a new file, then onto the same file: the window asks
  before replacing it. Add the key to the book; copy and delete a recipient.
- Restart: the book, the identity file, the output folder, and the overwrite
  choice are as you left them.
- Make the config folder read-only and change something: the caption shows.
  Make it writable and change something else: the caption goes.
- Put another tool's `config.json` (any JSON without `"tool": "seal"`) in
  place: the caption shows and the file survives untouched.
- The log file exists after a run, in the folder the About group names.
