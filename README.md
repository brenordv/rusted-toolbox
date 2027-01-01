# Rusted Toolbox 🧰
This repo is like a Swiss Army knife, or an Omni-tool (if you like Mass Effect), of command-line tools.
I think you will find at least one tool here that is useful for your use case.

I try to always stay on top of things, and to keep every tool updated, bug free, and vulnerability free.

If you are into AI or automation, many of these tools fit straight into your agents and pipelines.

**[Visit the website](https://brenordv.github.io/rusted-toolbox/)** to see the tools at work, or
**[download them](https://github.com/brenordv/rusted-toolbox/releases/latest)** for Windows, Linux, and macOS.

| Tool | Idea | Interface | Reads STDIN | Pipeline | AI-ready |
|---|---|---|---|---|---|
| [alert](crates/tools/tool-alert/readme.md) | [\[Demo\]](crates/tools/tool-alert/readme.md#demo) Show a message above your other windows, and wait until you close it | CLI + GUI | No | No | Yes |
| [b64](crates/tools/tool-b64/readme.md) | [\[Demo\]](crates/tools/tool-b64/readme.md#demo) Encode and decode Base64 | CLI | Yes | Yes | Yes |
| [cat](crates/tools/tool-cat/readme.md) | [\[Demo\]](crates/tools/tool-cat/readme.md#demo) Print files, and show the characters that you cannot see | CLI | Yes | Yes | Yes |
| [csv-split](crates/tools/tool-csv-split/readme.md) | [\[Demo\]](crates/tools/tool-csv-split/readme.md#demo) Split a large file or CSV into smaller ones | CLI | No | Yes | Yes |
| [csvn](crates/tools/tool-csvn/readme.md) | [\[Demo\]](crates/tools/tool-csvn/readme.md#demo) Fill the blanks and repair the rows of a CSV | CLI | No | Yes | Yes |
| [dep-check](crates/tools/tool-dep-check/readme.md) | [\[Demo\]](crates/tools/tool-dep-check/readme.md#demo) Find known vulnerabilities in your dependencies | CLI | Yes | Yes | Yes |
| [dep-check-gui](crates/tools/tool-dep-check-gui/readme.md) | [\[Demo\]](crates/tools/tool-dep-check-gui/readme.md#demo) The same check as dep-check, in a window | GUI | No | No | No |
| [diffcp](crates/tools/tool-diffcp/readme.md) | [\[Demo\]](crates/tools/tool-diffcp/readme.md#demo) Copy files to a remote machine over SSH, only what changed when you want | CLI | No | Yes | Yes |
| [eh](crates/tools/tool-eh/readme.md) | [\[Demo\]](crates/tools/tool-eh/readme.md#demo) Read, archive, export, and send Azure Event Hubs events | CLI | Yes | Yes | Yes |
| [eh-gui](crates/tools/tool-eh-gui/readme.md) | [\[Demo\]](crates/tools/tool-eh-gui/readme.md#demo) Watch, search, export, and send events in a window | GUI | No | No | No |
| [get-lines](crates/tools/tool-get-lines/readme.md) | [\[Demo\]](crates/tools/tool-get-lines/readme.md#demo) Search for many terms in one pass, with one output file for each term | CLI | No | Yes | Yes |
| [gitignore](crates/tools/tool-gitignore/readme.md) | [\[Demo\]](crates/tools/tool-gitignore/readme.md#demo) Create or update the `.gitignore` of a project | CLI | No | Yes | Yes |
| [guid](crates/tools/tool-guid/readme.md) | [\[Demo\]](crates/tools/tool-guid/readme.md#demo) Generate GUIDs (UUID v4) | CLI | No | Yes | Yes |
| [head](crates/tools/tool-head/readme.md) | [\[Demo\]](crates/tools/tool-head/readme.md#demo) Print the start of a file | CLI | Yes | Yes | Yes |
| [https](crates/tools/tool-http-server/readme.md) | [\[Demo\]](crates/tools/tool-http-server/readme.md#demo) Serve a folder over HTTP | CLI | No | No | Yes |
| [imgx](crates/tools/tool-image/readme.md) | [\[Demo\]](crates/tools/tool-image/readme.md#demo) Resize, convert, and grayscale many images at once | CLI | No | Yes | Yes |
| [jwt](crates/tools/tool-jwt/readme.md) | [\[Demo\]](crates/tools/tool-jwt/readme.md#demo) Read the claims and the expiry of a JWT | CLI | No | Yes | Yes |
| [lookup](crates/tools/tool-lookup/readme.md) | [\[Demo\]](crates/tools/tool-lookup/readme.md#demo) Find text in files, or find files by name | CLI | No | Yes | Yes |
| [mock](crates/tools/tool-mock/readme.md) | [\[Demo\]](crates/tools/tool-mock/readme.md#demo) Generate realistic test data | CLI | No | Yes | Yes |
| [mqtt](crates/tools/tool-mqtt/readme.md) | [\[Demo\]](crates/tools/tool-mqtt/readme.md#demo) Read, archive, export, and publish MQTT messages | CLI | Yes | Yes | Yes |
| [mqtt-gui](crates/tools/tool-mqtt-gui/readme.md) | [\[Demo\]](crates/tools/tool-mqtt-gui/readme.md#demo) Watch, search, export, and publish messages in a window | GUI | No | No | No |
| [netquality](crates/tools/tool-netquality/readme.md) | [\[Demo\]](crates/tools/tool-netquality/readme.md#demo) Monitor your connection, and report when it gets worse | CLI | No | No | Yes |
| [pingx](crates/tools/tool-pingx/readme.md) | [\[Demo\]](crates/tools/tool-pingx/readme.md#demo) Ping with timestamps, statistics, and CSV or JSON output | CLI | No | Yes | Yes |
| [qrcode](crates/tools/tool-qrcode/readme.md) | [\[Demo\]](crates/tools/tool-qrcode/readme.md#demo) Make a QR code in the terminal or in a file | CLI | No | Yes | Yes |
| [remove-zw](crates/tools/tool-remove-zw/readme.md) | [\[Demo\]](crates/tools/tool-remove-zw/readme.md#demo) Remove invisible characters from text | CLI | Yes | Yes | Yes |
| [rxget](crates/tools/tool-rxget/readme.md) | [\[Demo\]](crates/tools/tool-rxget/readme.md#demo) Extract the values that a regex matches | CLI | Yes | Yes | Yes |
| [seal](crates/tools/tool-seal/readme.md) | [\[Demo\]](crates/tools/tool-seal/readme.md#demo) Encrypt files for the people that you name | CLI | Yes | Yes | Yes |
| [seal-gui](crates/tools/tool-seal-gui/readme.md) | [\[Demo\]](crates/tools/tool-seal-gui/readme.md#demo) The same encryption as seal, for text and files, in a window | GUI | No | No | No |
| [speak](crates/tools/tool-speak/readme.md) | [\[Demo\]](crates/tools/tool-speak/readme.md#demo) Say text aloud through your own speech server | CLI + GUI | Yes | Yes | Yes |
| [tail](crates/tools/tool-tail/readme.md) | [\[Demo\]](crates/tools/tool-tail/readme.md#demo) Print the end of a file, or follow it while it grows | CLI | Yes | Yes | Yes |
| [touch](crates/tools/tool-touch/readme.md) | [\[Demo\]](crates/tools/tool-touch/readme.md#demo) Create files, and set their timestamps | CLI | No | Yes | Yes |
| [ts](crates/tools/tool-timestamp/readme.md) | [\[Demo\]](crates/tools/tool-timestamp/readme.md#demo) Convert Unix timestamps to dates, and dates to timestamps | CLI | No | Yes | Yes |
| [wc](crates/tools/tool-wc/readme.md) | [\[Demo\]](crates/tools/tool-wc/readme.md#demo) Count the lines, words, characters, and bytes of files | CLI | Yes | Yes | Yes |
| [whisper](crates/tools/tool-whisper/readme.md) | [\[Demo\]](crates/tools/tool-whisper/readme.md#demo) Chat with one person, encrypted end to end, with no server between you | CLI | No | No | No |
| [whurl](crates/tools/tool-whurl/readme.md) | [\[Demo\]](crates/tools/tool-whurl/readme.md#demo) Run Hurl files that include other Hurl files | CLI | No | Yes | Yes |

What the last three columns mean:

- **Reads STDIN**: you can pipe data into the tool. Three of the tools read a pipe only when you ask for it: use
  `eh send --body-file -`, `mqtt publish --message-file -`, and `-` as the target of `rxget`.
- **Pipeline**: the tool runs without a person, ends by itself, and returns a non-zero exit code when it fails.
- **AI-ready**: an agent can start the tool, does not have to answer prompts, and gets text, a file, or an exit code back.
  `alert` and `speak` also ship with an agent skill.

Some results are not failures, so these tools return 0 for them. Read the output instead:

- `get-lines`, `lookup`, and `rxget`: nothing matched.
- `jwt`: the token has expired. `jwt` does not check the signature.
- `pingx`: all the packets were lost.

## Inspiration for the repo
I had different tools spread across many repositories and written in different stacks. There were tools and helpers in Go,
like my [Azure Event Hubs tools](https://github.com/brenordv/azure-eventhub-tools),
[go Whisper](https://github.com/brenordv/go-whisper), [gitignore](https://github.com/brenordv/gitignore), and the
[go help tools](https://github.com/brenordv/go-help). The
[JWT decoder](https://github.com/brenordv/python-snippets/tree/master/jwt_decoder_cli) was in Python, and csv-split started
as a PowerShell script in a blog post. To set up a new machine, I had to visit all of them.

Then malicious code started to appear in legitimate packages of the Go ecosystem:
1. https://thehackernews.com/2025/02/malicious-go-package-exploits-module.html
2. https://thehackernews.com/2025/03/seven-malicious-go-packages-found.html

I still love Go, and this can happen in any ecosystem. But it made me look at how many places I had to watch, and at how
often I moved between Linux, macOS, and Windows. That was enough for me to centralize everything in a single repo that is
easy to manage.

Now all the tools are in a single stack. They share the same libraries, the same tests, and the same checks, so I can keep
all of them updated and safe more easily.

## Use cases
The table above says what each tool is. This section is about what they are good for: the tricks that are not
obvious from the flag list, and what happens when you point the tools at each other. Unless a tool says
otherwise, stdout carries only data and diagnostics go to stderr, so chaining them works the way you'd hope.
(`eh` has its own readme and is skipped here.)

### Logs, CSVs, and other big files

- **rxget + get-lines**: `rxget` pulls every distinct ID out of a log, and `get-lines` takes a comma-separated
  term list and writes one output file per term. Chain them and a single pass over a huge log becomes one
  trace file per request:
  ```bash
  get-lines -f app.log -o traces -s "$(rxget -p 'request-id=([0-9a-f-]+)' -m unique-per-run app.log | paste -sd, -)"
  ```
- **csvn before a database import**: fill blanks with real defaults so NOT NULL columns stop rejecting the
  load, or use a sentinel (`--value-map "*=__MISSING__"`) that stays easy to count after the import. It also
  repairs ragged rows (short ones padded, long ones truncated), which is often the difference between a clean
  import and an error at line 180,412.
- **csv-split + tail**: in CSV mode every chunk gets the header, so each part is valid on its own: small
  enough for Excel, an email attachment, or an upload form with a size cap. To merge chunks back, keep the
  first file whole and strip the header from the rest with `tail -n +2`.
- **head's negative count**: everyone knows `head -n 20 export.csv` for a schema peek before writing import
  code. The sleeper feature is `head -n -1`, all but the last line, which drops the trailing summary row some
  exports append and parsers choke on.
- **tail -F on Windows**: follow a log through rotation during a deploy, on a platform where tail does not
  exist natively.
- **cat -A as an invisible-character detector**: when YAML looks right but will not parse, `cat -A` renders
  tabs as `^I`, line ends as `$`, and stray CRs as `^M`, so the invisible problem becomes visible. Follow up
  with `remove-zw` if the culprit is a zero-width character.
- **remove-zw as a CI gate**: text copied from web pages and chat tools can carry zero-width characters that
  compilers, linters, and reviewers never see. `remove-zw --check --recursive src` exits 1 when any file would
  change, so the pipeline rejects them before a human wastes an hour on an invisible bug. It also strips the
  UTF-8 BOM that breaks a shell script's shebang line.
- **lookup for bare machines**: content search (`lookup text "TODO" -e rs`) and filename search
  (`lookup files -s regex "^mydoc\.(pdf|epub|mobi)$"`) on boxes where grep and find are not available. Matches
  go to stdout and the summary to stderr, so piping stays clean.
- **b64 beyond plain encoding**: `--ignore-garbage` rescues base64 that got line-wrapped and
  whitespace-mangled in an email or ticket; `b64 --wrap 0 logo.png` emits a single line ready for a CSS data
  URI or a YAML field; and decoding a value out of `kubectl get secret -o yaml` is a one-liner instead of a
  Python detour.

### Moving files and secrets around

- **https + qrcode, the cable-free file transfer**: serve a folder with `https --host 0.0.0.0`, print the URL
  as a QR right in the terminal (`qrcode --text "http://192.168.1.50:4200"`), scan it with your phone, and
  download away. Each directory listing has a zip link, and checkboxes let you grab a hand-picked set of files
  as one archive.
- **https as an HTTP test fixture**: it implements Range requests, ETags, `If-Range`, and 304 revalidation
  properly, so resumable-download code, media-player seeking, and cache logic can be exercised against a real
  server without configuring nginx. Scripts can join in:
  `curl -o parts.zip "http://127.0.0.1:4200/project?download=zip&pick=src&pick=readme.md"`.
- **seal watch + the sync client you already run**: point the watch folder at a scanner or download inbox and
  the safe folder at whatever Dropbox, OneDrive, or Syncthing replicates. Every file is encrypted to your
  public key before the sync client sees it, and the watching machine never holds a secret key. That is
  end-to-end encrypted cloud backup assembled from parts you already have.
- **seal in a cron job**: `tar cz docs | seal encrypt -R team.txt -o "docs-$(date -I).tar.gz.age"` backs up to
  a file that several named people can open and nobody else. seal does not replace an existing file, so the
  date gives each day its own archive. Since seal implements the age format, the archives also open with `age`
  or `rage`; no lock-in to this repo.
- **seal-gui for the colleague who will not touch a terminal**: they get drag-and-drop file batches, a
  recipient book, and a Text tab that turns a secret into ASCII armor ready to paste into chat; you stay on
  the CLI. Both speak the same format, so files cross between them freely.
- **whisper instead of pasting credentials into chat**: spin up a direct encrypted session between two
  machines (`whisper --wait --bind-to-all-interfaces` on one, `whisper --connect host:2428` on the other),
  exchange the secret, close it. Fresh keys per session, no server in the middle, no history written anywhere.
  `whisper` does not check who is at the other end, so use it on a network that you trust.
- **qrcode for the guest network**: `qrcode --wifi-ssid Guest --wifi-password "..." -f svg -o guest-wifi`
  makes a printable vector QR; frame it by the door and stop dictating the password. The terminal output mode
  is also the fastest way to get a URL from an SSH session onto your phone.

### Test data and API work

- **mock + guid for fixtures**: loop them into CSVs or INSERT statements for seed data. The locale flag
  doubles as an encoding test: `mock person.full-name --locale ja-jp` produces names (and emails with
  non-ASCII local parts) that flush out UTF-8 bugs long before a real Japanese customer does.
- **guid's edge cases**: `guid --empty` prints the all-zeros GUID for testing the `Guid.Empty` code path
  everyone forgets, and `guid -m 500` fills a spreadsheet column in one paste.
- **jwt + ts**: `jwt` decodes a token (it strips the `Bearer ` prefix itself, so paste straight from devtools)
  and shows `iat`/`exp` as epoch values; hand those to `ts` for UTC and local time side by side. "Why did this
  token stop working" rarely survives the pair. For a pile of tokens, `jwt --print csv` builds a comparable
  claims table.
- **whurl for the auth wall**: write the login request once, `# @include auth/login` everywhere else, and the
  captured token flows into every request that follows. A `.dvars` line like
  `api_token=$shell(az keyvault secret show ...)` (behind an explicit env-var gate) fetches the credential at
  run start so it never sits in a file, and `--test --json report.json` turns the same collection into a
  post-deploy smoke test for CI.
- **mqtt + mock as a fake sensor fleet**:
  `mqtt publish --topic home/office/temp --message "$(mock random.float --min 18 --max 26 --precision 1)"`
  in a loop feeds a dashboard before the hardware exists. On the read side, payloads print one per line with
  logs on stderr, so `mqtt read --topic "home/+/temp" --payload-only | jq .` works as-is.
- **touch -d for time travel**: code that acts on file age (cache eviction, "stale after 30 days" cleanup) is
  a pain to test until you manufacture old files: `touch -d "2024-01-15 10:30:00" cache.bin`. And
  `touch -r original.txt edited.txt` copies timestamps from a reference file, so a bulk edit does not make
  incremental build tools and backup dedupers reprocess the world.
- **gitignore --ai before the agents arrive**: a fresh checkout has no `.claude/` or `.cursor/` footprint yet,
  so the flag queues the agent-artifacts template preemptively and that state never lands in a commit. Plain
  `gitignore` re-run on a polyglot repo picks up newly added languages and merges with the existing file
  instead of clobbering it.
- **imgx as a metadata scrub**: EXIF orientation is baked into the pixels and the EXIF block (GPS coordinates
  included) is dropped, so a batch resize doubles as a privacy pass before photos leave your machine. It uses
  every core, so `imgx photos/ --resize 50 --convert webp` chews through a vacation folder quickly.

### Watching the network

- **pingx as evidence**: `pingx 192.168.1.1 -T -D -o csv -e 60 > overnight.csv` runs all night and leaves a
  timestamped, machine-readable record with a loss-stats line every minute. Import it into a spreadsheet and
  the "the WiFi drops every evening" argument settles itself. `--beep` gives audible packet-loss feedback
  while you walk around repositioning the router, and custom templates (`-o "%timestamp% %time%ms"`) emit
  exactly the fields a downstream script wants.
- **netquality as the long game**: the always-on version of the same argument. It keeps a year of
  connectivity checks and speed tests in SQLite, pings you on Telegram when speed degrades or an outage ends,
  and exports to OpenTelemetry for a Grafana dashboard. Run the Docker image on any always-on box and the next
  support call to your ISP comes with receipts.

## Privacy and observability
The tools collect no data about you and send nothing to me. [Privacy and observability](privacy-and-observability.md) says
where the tools connect, where they keep their data, and how to use OpenTelemetry with them.

## Installation
### Building all tools locally
Considering you have Rust installed, you can build all tools by running:

**On Windows:**
```terminal
build.bat
```

**On Linux/MacOs:**
```bash
chmod +x ./build.sh
./build.sh
```
### Convenience Scripts
You can use the convenience scripts which will:
1. Install Rust if you don't already have it;
2. Clone the repo;
3. Build the tools;
4. Make the tools available globally for the current user;

Running this script again will update the tools (but not Rust).

#### Convenience build for Ubuntu
Convenience command:
```bash
curl -sSL https://raw.githubusercontent.com/brenordv/rusted-toolbox/refs/heads/master/convenience-build-ubuntu.sh | bash
```
The tools that play sound (`speak` and `alert`) need the ALSA development files (`libasound2-dev`) to build. When the
script cannot install them it says so, leaves those tools out, and installs every other tool.

#### Convenience build for MacOs
Convenience command:
```bash
curl -sSL https://raw.githubusercontent.com/brenordv/rusted-toolbox/refs/heads/master/convenience-build-macos.sh | bash
```

#### Convenience build for Windows
Convenience command, in PowerShell:
```powershell
irm https://raw.githubusercontent.com/brenordv/rusted-toolbox/refs/heads/master/convenience-build-windows.ps1 | iex
```
The script needs `git` and the Microsoft C++ build tools. When one of them is missing, the script stops and prints the
command that installs it.

`whurl` also needs `libxml2` from vcpkg, and LLVM. When the script cannot build `whurl`, it says so, leaves `whurl` out, and
installs every other tool.

In PowerShell, `cat` is an alias of `Get-Content`. Type `cat.exe` to use the tool.

## Contributing
By the time I'm writing this, we have about 8.2 billion people in the world. Being optimistic, this means that the 
chances of someone wanting to contribute (or maybe even use the tools here) are about `1:8,200,000,000` (that one 
person being me).

Even so, I've created the [contributing readme](CONTRIBUTING.md) so future-me can remember how to organize things
when I come back to this project after a while. 
