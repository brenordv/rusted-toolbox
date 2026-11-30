# Tool demos

Each tool keeps its demo next to its code, in `crates/tools/<tool-folder>/.demo/`:

```
crates/tools/<tool-folder>/.demo/
  <stem>.tape        one VHS tape per terminal demo; <stem> is the tool's name, or <name>-<topic>
  <stem>.gif         the recording of that tape, linked from the tool's readme
  <sample inputs>    small files the tapes read, a few KB each
```

This folder holds the shared pieces:

- `record.sh` records the tapes. It runs on Linux or in WSL.
- `header.tape` holds the settings every tape uses and the hidden prologue that sets up its
  shell.
- The three `*-demo-0001.mp4` files are older hand-made recordings, linked from the root
  README until the per-tool GIFs replace them.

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
  `cat` or `head` falls through to coreutils without failing. The one other command is `ls -go`
  in touch's tape, since touch prints nothing and no tool of ours shows file times; `-go`
  leaves out the owner and group names.
- Hidden setup (between `Hide` and `Show`) uses shell built-ins such as `export`, `cd`, and
  `printf`, plus `sleep` and `clear`, never `cat`, `head`, `tail`, or `touch`: the prologue
  puts our binaries first on PATH, so those names run our ports, not coreutils. Text typed
  while hidden stays on the screen, so hidden setup ends with `clear`, and splits any text a
  later `Wait` looks for across a `printf` argument.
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

Building the whole workspace also needs the GUI libraries from `ci.yml`.

Build into a Linux-side target folder, so the Linux binaries never mix with the Windows
`target/`, then record the tool folders you name (or every tape, with none named):

```bash
export CARGO_TARGET_DIR="$HOME/rt-target"
cargo build -p b64 -p guid -p ts --locked
bash .demos/record.sh cli tool-b64 tool-guid tool-timestamp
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

## Recording in CI

The GIFs that get committed come from the Demos workflow (`.github/workflows/demos.yml`),
since a runner has no personal paths, a fixed font set, and a clean home. Start it from the
Actions tab or with `gh workflow run demos.yml`, optionally passing tool folders in the
`tools` input; GitHub offers a manual run only once the workflow is on the default branch.
It builds the workspace, records, and uploads a `demos` artifact holding the run's `gifs/`
and `logs/`.

Before committing a GIF, step through it frame by frame and check that nothing in it should
stay private. The workflow never commits.
