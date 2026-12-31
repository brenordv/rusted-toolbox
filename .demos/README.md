# Tool demos

Each tool keeps its demo next to its code, in `crates/tools/<tool-folder>/.demo/`:

```
crates/tools/<tool-folder>/.demo/
  <stem>.tape        one VHS tape per terminal demo; <stem> is the tool's name, or <name>-<topic>
  <stem>.gif         the recording of that tape, linked from the tool's readme
  <sample inputs>    small files the tapes read, a few KB each
  browser/<stem>.mjs a Playwright browser clip, for a tool used in the browser (`https` only)
  browser/<stem>.gif its recording
  gui/<stem>.json    a Rune script, for a desktop tool with a demo binary (alert,
                     dep-check-gui, eh-gui, mqtt-gui, seal-gui, speak)
  gui/<stem>.gif     its recording
```

This folder holds the shared pieces:

- `record.sh` records the tapes (`cli`) and the browser clips (`browser`), which run on Linux
  or in WSL, and the desktop tools' Rune scripts (`gui`), which run in Git Bash on Windows.
- `browser/` pins the Playwright version the browser clips use (`package.json` and its
  lockfile).
- `header.tape` holds the settings every tape uses and the hidden prologue that sets up its
  shell.

[VHS](https://github.com/charmbracelet/vhs) types each tape's commands into a real bash
inside a virtual terminal and writes the frames out as a GIF.

## Writing a tape

A tape starts with its output and the shared header, then the commands it shows:

```
Output b64.gif
Source header.tape

Type "b64 motto.txt"
Sleep 300ms
Enter
Wait+Screen /U21hbGwgdG9vbHMsIHNoYXJwIGVkZ2VzLgo=/
Sleep 1.5s
```

`record.sh` copies `header.tape` next to the tape before VHS runs, and VHS inlines it where
`Source` names it. Tapes add no `Set` lines of their own: VHS ignores a setting that comes
after the first command.

The rules:

- After every command, `Wait+Screen` for text that only a successful run prints. VHS never
  sees the exit status of a command it types, so without that wait a tool that fails still
  gets recorded. The text must not appear in the typed command line, which is on screen too,
  and must not match anything an earlier command printed. A tool that errors, panics, or
  isn't found then times the wait out (15 s by default) and the tape fails.
- Keep each tape's output within one screen (about 24 lines at the header's size).
  `Wait+Screen` reads the terminal's lines from the top of its scrollback, so once output
  scrolls, a wait never sees the new lines.
- Show only our tools. A tape may show its results with another of our tools (`cat`, `head`,
  `lookup`), so build those too: `record.sh` checks only the tape's own tool, and a missing
  `cat` or `head` falls through to coreutils without failing. The other commands are `ls -go`
  in touch's tape, since touch prints nothing and no tool of ours shows file times (`-go`
  leaves out the owner and group names), a bare `echo` in seal's, which ends the line after
  `head -c`, an `echo` in diffcp's, which changes a sample between two runs, and tmux in
  whisper's, which runs the two sides of a chat in two panes.
- Hidden setup (between `Hide` and `Show`) uses shell built-ins such as `export`, `cd`, and
  `printf`, plus `sleep`, `clear`, `mkdir`, `chmod`, `timeout`, `tmux`, and our own tools,
  never `cat`, `head`, `tail`, `touch`, or `wc`: the prologue puts our binaries first on PATH, so
  those names run our ports, not coreutils. Text typed while hidden stays on the screen, so
  hidden setup ends with `clear`, and splits any text a later `Wait` looks for across a
  `printf` argument.
- A background process a tape starts runs under `timeout` (whurl's `https` for 45 seconds,
  each of mqtt's posts for 10, diffcp's demo server for 120), so a failed recording doesn't
  leave it running.
- A shell a tape starts itself (a tmux pane) runs `bash --norc --noprofile` with `PS1` set.
  A login shell prints the distribution's banner and sets a prompt holding the user and host
  names. tmux runs on its own socket with no config, its status bar off (it shows the host
  name), and `exit-unattached` on, so a failed recording leaves no tmux server behind.
- A tape that needs a service says so in its header comment. mqtt's needs a broker on
  127.0.0.1:1883; never point a tape at a broker or server on another machine.
- Point searches at a sample subfolder (`lookup text todo -p project`), never at `.`: the
  working folder is a copy of the whole `.demo/`, tapes included, and a tape holds its own
  search text.
- Don't use `Require`. It looks at VHS's own PATH, which doesn't hold our binaries;
  `record.sh` checks that the tool's binary was built instead.
- Name sample inputs so `.gitignore` keeps them: not `config.json`, `*.log`, `*.out`, `*.db`,
  `logs`, `out`, `debug`, `dist`, `target`, `coverage`, `.cache`, `.temp`, or `.env*`. A demo
  that needs one of those names writes the file in hidden setup. Log-like samples use `.txt`.
- No `Cargo.toml` under `.demo/`, even in a sample project: cargo run inside that folder finds
  this repo's workspace above it and stops, because the workspace doesn't list the sample as a
  member.
- Samples a reviewer can't read in a diff (zero-width characters, a BOM) are written in
  hidden setup with `printf` escapes, not committed.
- No symbolic links under `.demo/`; `record.sh` refuses them.
- Anything that looks like a secret is fake and looks fake.
- Review a `.demo/` change like code. A tape is a script: VHS types every line of it into a
  shell.

The prologue gives the recorded shell an empty home of its own, the `> ` prompt, `TZ=UTC`,
and a working folder that is a throwaway copy of the tool's `.demo/`, so files a demo writes
never reach the repository.

## Recording in WSL

Install once, in WSL Ubuntu. VHS comes from Charm's apt repository, per the VHS README;
ttyd, ffmpeg, and the NSS libraries come from Ubuntu's own:

```bash
sudo mkdir -p /etc/apt/keyrings
curl -fsSL https://repo.charm.sh/apt/gpg.key | sudo gpg --dearmor -o /etc/apt/keyrings/charm.gpg
echo "deb [signed-by=/etc/apt/keyrings/charm.gpg] https://repo.charm.sh/apt/ * *" | sudo tee /etc/apt/sources.list.d/charm.list
sudo apt update && sudo apt install vhs ttyd ffmpeg libnss3 libnspr4
sudo systemctl disable --now ttyd
```

VHS drives a Chrome or Chromium it finds on the system, or downloads one on its first run.
The downloaded Chromium needs `libnss3` and `libnspr4`, which a minimal WSL Ubuntu lacks;
without them VHS stops with "could not start browser". Ubuntu's ttyd package also starts a
`ttyd` service that offers a login shell on localhost port 7681. VHS starts its own ttyd for
each recording and doesn't need it, so the last line turns it off.

Building the whole workspace also needs the GUI libraries from `ci.yml`, and whurl needs the
libraries its readme lists for Debian (`libxml2-dev` among them). The mqtt tape needs a broker
and the whisper tape needs tmux:

```bash
sudo apt install mosquitto tmux
```

Ubuntu's mosquitto package starts a broker on 127.0.0.1:1883 as a service, which is the one
the mqtt tape talks to.

Build into a Linux-side target folder, so the Linux binaries never mix with the Windows
`target/`, then record the tool folders you name (or every tape, with none named):

```bash
export CARGO_TARGET_DIR="$HOME/rt-target"
cargo build -p b64 -p guid -p ts --locked
bash .demos/record.sh cli tool-b64 tool-guid tool-timestamp
```

The diffcp tape also needs `diffcp-demo-server`, an SSH server on 127.0.0.1:2222. It is behind the `demo`
feature, so a build of the workspace leaves it out. Build it with this command before you record the tape:

```bash
cargo build -p diffcp --features demo --locked
```

`record.sh` prints one line per tape:

- `ok`, or `ok (oversize)` for a GIF over 2 MB, which still counts as recorded;
- `failed (exit N)` when VHS failed, usually a `Wait` that timed out;
- `failed (no binary)` when the tool wasn't built;
- `failed (no marker)` when the prologue didn't run;
- `failed (no gif)` when VHS exited 0 but wrote no GIF;
- `timed out after Ns` when the tape ran past `DEMO_TIMEOUT` (300 s by default).

A failure line adds the end of that tape's VHS log: for a `Wait` that timed out, the
pattern and the screen as it was. Each passing GIF replaces the one in its `.demo/`; a
failed tape leaves the committed GIF as it was. Runs live under `/tmp/rt-demos` (set
`DEMO_TMP` for another root outside your home). Each run keeps its `gifs/`, its `logs/`,
and the folders of failed tapes until you delete them. In WSL, `/tmp` is a tmpfs that
empties whenever the distro stops, so read a failed run's logs before closing the last
WSL terminal.

## Browser clips

A tool that people use in a browser gets a browser clip next to its tape. Today that is
`https` alone (`crates/tools/tool-http-server/.demo/browser/https.mjs`). The clip is a Node
script that starts the tool's server on 127.0.0.1, drives a headless Chromium through
[Playwright](https://playwright.dev/docs/videos), records the page to a video, and checks the
result; `record.sh browser` then turns the video into a GIF with ffmpeg. A page video holds
the page alone: no address bar, no mouse pointer, and no download bar.

The rules, on top of the tape rules that apply:

- Review a clip like code, and `.demos/browser/` too: Node runs them with your user's rights.
- A served sample folder holds only inert files (text, CSV, PNG). An HTML or SVG file there
  would be code running in the browser, so it gets the same review.
- A clip fails on its own when a step can't find what it looks for, and it checks its end
  result (the `https` clip, that the download arrived as a non-empty `.zip`).

Install once in WSL, from the repository root (the last command installs OS packages, so it
asks for sudo). Playwright supports Node.js 22, 24, and 26; `--ignore-scripts` keeps a package's own
install scripts from running, and `npx --no` uses the pinned package or fails:

```bash
cd .demos/browser
npm ci --ignore-scripts
npx --no playwright install --with-deps --only-shell chromium
```

Then build the tool and record:

```bash
export CARGO_TARGET_DIR="$HOME/rt-target"
cargo build -p https --locked
bash .demos/record.sh browser tool-http-server
```

Besides the tape report's `ok`, `failed (exit N)`, `failed (no binary)`, and `timed out`,
a clip can report `failed (port busy)` (something already answers on its port),
`failed (server start)`, `failed (step)` (a screenshot of where it stopped stays in the kept
folder), `failed (server exit)`, `failed (browser)`, `failed (no video)`,
`failed (gif encode)`, or `failed (no gif)`.

## Desktop tools (Rune)

A desktop tool records through its dev-only demo binary, which runs the real window over a
temporary folder, with made-up services where the app would reach a service or a device:
`eh-gui-demo`, `mqtt-gui-demo`, `speak-demo`, `alert-demo`, `seal-gui-demo`, and
`dep-check-gui-demo`, each built with its crate's `demo` feature. Rune, the GUI framework, replays a script of timed taps and keys on the app's
own renderer with no window on screen, and writes the frames to a video through ffmpeg;
`record.sh gui` then turns the video into a GIF.

A script is JSON in `.demo/gui/`. A tool whose demo has scenarios (eh-gui, mqtt-gui, speak) names
the script `<scenario>--<name>.json`, and the scenario is the state the script starts from:
`live--read.json` runs under `EH_GUI_DEMO=live`, `configured--compose.json` under
`SPEAK_DEMO=configured` (the package name upper-cased, dashes as underscores, then `_DEMO`).
Any other name sets no scenario, and the demo starts in its default one. The readmes of eh-gui and
mqtt-gui list their scenarios under "Demo mode (development)". The scenarios of speak are
`first-run` (the default) and `configured`.

```json
{"events": [
  {"t": 0.8, "type": "tap", "key": "connect"},
  {"t": 2.4, "type": "tap", "key": "sheet-connect"},
  {"t": 12.5, "type": "mark", "name": "end"}
]}
```

The rules:

- Address elements by their key (or a path of keys, such as `archive-search/wrapper/input`),
  never by x,y. A key that no element has when its event comes stops the run with exit 2
  (`script: no element with key ...`), so the report says `failed (exit 2)`. Keys appear in
  the tree Rune writes with `--tree tree.json`.
- End with an `end` mark. The recording stops there.
- Type only short, fixed text, and name only relative paths. `record.sh` reads every script
  first and stops before recording anything when one holds a backslash (which also rules out
  `\n` and `\u` escapes), `..`, or a string that starts with `/` or a drive letter: Rune hands
  a file dialog's answer to the app as written, and the demo writes where it points. Type a
  line break as a `key` event named `Enter`.
- The window records at its own size (eh-gui and mqtt-gui 1280x800, seal-gui 980x720, dep-check-gui
  760x720, speak 720x560, alert 440x220) with Rune's keycaps (the keys typed, bottom left) and a ripple at each tap. The GIF
  is at most 960 pixels wide; a narrower window keeps its size.
- seal-gui's scripts answer its file dialogs with files from `.demo/` (`report.txt`), and the
  real worker writes its output next to them in the run folder. The recipient key they paste
  is a public key made for the demo; its identity was never kept.

Install once on Windows: Rust, and ffmpeg (`winget install Gyan.FFmpeg`), then open a new Git
Bash so it finds ffmpeg. Then record every desktop tool, or the tool folders you name:

```bash
bash .demos/record.sh gui
bash .demos/record.sh gui tool-speak tool-alert
```

`record.sh gui` builds each demo binary itself (`cargo build -p <package> --features demo
--bin <package>-demo --locked`, a debug build, whose `demo` feature turns on Rune's recording
flags), then runs it once per script with an allowlisted environment: PATH, Windows' own `SYSTEMROOT` and
`WINDIR`, the scenario variable when the script names one, and `HOME`, `USERPROFILE`, `TMP`,
`TEMP`, and `TMPDIR` all pointing at an empty home in the run folder. The demo's data folder
lands there, which matters because eh-gui shows that folder's full path on screen, and no demo
reads or moves a settings file of yours. Runs live under `C:/rt-demos` by default; `record.sh`
refuses a `DEMO_TMP` inside your home folder or with a folder named after your user. A
12-second script takes about 13 to 17 seconds to record, plus a few seconds of GIF encoding.

Besides `ok`, `ok (oversize)`, `failed (exit N)`, `failed (no binary)`, and `timed out`, a
GUI script can report `failed (no video)`, `failed (gif encode)`, or `failed (no gif)`.

Before committing, step through every frame. The demo's paths are short temporary ones, but the
inspectors of eh-gui and mqtt-gui print each message's time in UTC and in the machine's local time
zone.

## Demos on the website

The website in `docs/` does not use the GIFs. It plays an MP4 of a recording, with a WebP poster, and both are
in `docs/media/`. The name of the two files is the stem of the GIF, except for these recordings:

| Tool | Stem of the GIF | Name in `docs/media/` |
|---|---|---|
| dep-check-gui | `check` | `dep-check-gui` |
| eh-gui | `live--read` | `eh-gui-read` |
| eh-gui | `seeded-export--export` | `eh-gui-export` |
| mqtt-gui | `live--read` | `mqtt-gui` |
| seal-gui | `files-encrypt` | `seal-gui-files-encrypt` |
| seal-gui | `text-encrypt` | `seal-gui-text-encrypt` |
| speak | `configured--compose` | `speak-gui` |

The website does not use the other recordings of a tool that is in this table. For `https`, it uses only the
clip in a browser, `https-browser`. Make the two files again after you record a GIF again:

```bash
ffmpeg -i crates/tools/tool-b64/.demo/b64.gif -an -c:v libx264 -preset veryslow -crf 24 \
  -tune animation -movflags +faststart \
  -vf "crop=trunc(iw/2)*2:trunc(ih/2)*2,format=yuv420p" docs/media/b64.mp4
ffmpeg -sseof -0.25 -i docs/media/b64.mp4 -frames:v 1 -c:v libwebp -quality 82 \
  -compression_level 6 docs/media/b64.webp
```

The poster is the last frame, because the last frame of a terminal demo shows the result. When the last frame
shows an empty form, take the poster from a different time: use `-ss 6` in place of `-sseof -0.25`.

## Recording in CI

The committed GIFs are recorded in WSL. The Demos workflow (`.github/workflows/demos.yml`)
records the same tapes and clips on a clean runner, so anyone can re-record without setting up
WSL, and its runs show the pipeline still works. Start it from the Actions tab or with
`gh workflow run demos.yml`, optionally passing tool folders in the `tools` input; GitHub
offers a manual run only once the workflow is on the default branch.
It builds the workspace and diffcp's demo server, records the tapes and then the browser clips
(the clips still run when a tape failed), and uploads a `demos` artifact holding the runs' `gifs/` and `logs/`.
The desktop tools' Rune scripts record on Windows only, not in the workflow.

Before committing a GIF, step through it frame by frame and check that nothing in it should
stay private. The workflow never commits.
