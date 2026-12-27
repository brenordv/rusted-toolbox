# Rusted Toolbox 🦀
This is a collection of free command-line tools I made in an attempt to learn Rust.

We currently have the following tools:
1. A tool to read the [public info on JWT tokens](crates/tools/tool-jwt/readme.md);
2. An Azure Event Hubs tool called [eh](crates/tools/tool-eh/readme.md): `eh read` captures events into a local archive (it replaces `eh-read`), `eh export` writes them to txt, csv, or json (it replaces `eh-export`), and `eh send` publishes test events. [eh-gui](crates/tools/tool-eh-gui/readme.md) does both in a GPU-drawn desktop window built on Rune, and searches the archive;
3. A [CSV data normalizer](crates/tools/tool-csvn/readme.md) tool;
4. A tool that [splits large files](crates/tools/tool-csv-split/readme.md) (including CSV) into smaller ones;
5. A tool [that searches for multiple terms](crates/tools/tool-get-lines/readme.md) inside a text file and creates one output file per search term;
6. A tool that mimics the [cat](crates/tools/tool-cat/readme.md) command from Unix (useful on Windows);
7. A tool that mimics the [touch](crates/tools/tool-touch/readme.md) command from Unix (also useful on Windows);
8. A tool that [generates GUID](crates/tools/tool-guid/readme.md) (uuidv4) in the terminal with some nice options;
9. A tool that [converts unix timestamp](crates/tools/tool-timestamp/readme.md) to readable format and vice versa;
10. A lightweight [HTTP server](crates/tools/tool-http-server/readme.md) for serving static files during development;
11. A [mock data generator](crates/tools/tool-mock/readme.md) for creating test data with various types of realistic information;
12. A bare-bones, fully private, encrypted P2P chat tool called [Whisper](crates/tools/tool-whisper/readme.md);
13. A tool called [Gitignore](crates/tools/tool-gitignore/readme.md) that generates/updates the `.gitignore` file of your project automatically;
14. An image editor called [IMGx](crates/tools/tool-image/readme.md) that allows you to quickly do common operations like resizing, converting to another format, and to greyscale;
15. An [MQTT cli tool](crates/tools/tool-mqtt/readme.md) that reads topics into a local archive, exports what it read, publishes messages, and saves connection profiles;
16. A desktop window for mqtt called [mqtt-gui](crates/tools/tool-mqtt-gui/readme.md): it reads topics into the same local archive, searches and exports that archive, and publishes messages. It is GPU-drawn, built on Rune, and uses the same saved profiles as the CLI;
17. A tool to generate [QRCodes](crates/tools/tool-qrcode/readme.md) that, as the name suggests, can be used to generate QRCodes to file or just print them to the terminal;
18. A [lookup](crates/tools/tool-lookup/readme.md) tool that can either find text in multiple files or find files where the filename contains a specific text/pattern/regex;
19. A tool that is like ping, but with extra features. It is called [pingx](crates/tools/tool-pingx/readme.md);
20. A wrapper tool called [Whurl](crates/tools/tool-whurl/readme.md), that allows referencing one hurl file in another;
21. A drop-in replacement for base64 called [b64](crates/tools/tool-b64/readme.md) that comes with a few extra features;
22. A network quality monitor called [netquality](crates/tools/tool-netquality/readme.md) that checks connectivity and speed, and reports when things are not as expected;
23. A tool called [remove-zw](crates/tools/tool-remove-zw/readme.md) that removes zero-width Unicode format characters and a leading byte-order mark (BOM) from text, with a `--dry-run` preview and a `--check` mode for pipelines;
24. A tool that mimics the [head](crates/tools/tool-head/readme.md) command from Unix (also useful on Windows);
25. A tool that mimics the [tail](crates/tools/tool-tail/readme.md) command from Unix, including follow mode (also useful on Windows);
26. A regex value extractor called [rxget](crates/tools/tool-rxget/readme.md) that pulls matched values out of text files, with per-file or per-run uniqueness and optional filename prefixes;
27. A file encryption tool called [seal](crates/tools/tool-seal/readme.md) that seals files to `age1pq1...` public keys and opens them with identity files (the age format, key-based only).
28. A desktop companion to seal called [seal-gui](crates/tools/tool-seal-gui/readme.md): the same key-based age encryption in a GPU-drawn window built on Rune, with text sealing to ASCII armor, drag-and-drop file batches, key generation, and a saved recipient book.
29. A text-to-speech client called [speak](crates/tools/tool-speak/readme.md) that sends text (an argument, or stdin) to a speech server you run and plays the audio, so an agent can say an explanation aloud. `speak --gui` opens a window to try a text and change the settings. It ships with an agent skill.
30. A desktop alert called [alert](crates/tools/tool-alert/readme.md) that shows a window above your other windows with a message, an optional title, and an optional sound, and waits until you close it, so an agent can ping you when it is done. It ships with an agent skill.
31. A dependency vulnerability checker called [dep-check](crates/tools/tool-dep-check/readme.md) that asks OSV.dev, deps.dev, and the GitHub Advisory Database about the packages of one ecosystem (Cargo, NuGet, PyPI, npm, RubyGems), given as arguments, on stdin, or by a project's lock and project files (`--file`, `--all`), and prints one merged report as text or JSON with vulnerabilities, malicious-package advisories, and supply-chain facts. Its exit code says whether anything was found.
32. A window for dep-check called [dep-check-gui](crates/tools/tool-dep-check-gui/readme.md): pick an ecosystem, paste the packages, press Check, and read one row per package with its badge, findings, and supply-chain facts, from the same engine and rate-limit file as the CLI.

## Ok, but why?
Well, three main reasons:
- **1st**: I have a few tools and helpers made using Go, like my [Azure Eventhub Tools](https://github.com/brenordv/azure-eventhub-tools),
the [go Whisper](https://github.com/brenordv/go-whisper), [gitignore](https://github.com/brenordv/gitignore), and the [go help tools](https://github.com/brenordv/go-help).

While I love Golang, it had a few incidents where malicious software was sneakily added to legit packages:
1. https://thehackernews.com/2025/02/malicious-go-package-exploits-module.html
2. https://thehackernews.com/2025/03/seven-malicious-go-packages-found.html

So I decided to recreate them using Rust. I'm not abandoning Go or saying we shouldn't use it or anything like that. 
I still love Go, I'm using those incidents as an opportunity to improve my knowledge in another great programming 
language and centralizing my tools and helpers in one place.

- **2nd**: I use a couple of tools that are spread around a bunch of repositories, and that's a bit annoying to set up on new
machines. So I also ported the [JWT decoder tool](https://github.com/brenordv/python-snippets/tree/master/jwt_decoder_cli) that I created using Python, and the csv-split tool is an evolution of
a powershell script I wrote a long time ago in a blog post.

- **3rd**: Nice to have all the tools in a single repository, and being able to generate a cross-platform executable, which
helps a lot when you have to use Linux, MacOS, and Windows machines frequently.

## Use cases
The list above says what each tool is. This section is about what they are good for: the tricks that are not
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
  machines (`whisper --wait` on one, `whisper --connect host:2428` on the other), exchange the secret, close
  it. Fresh keys per session, no server in the middle, no history written anywhere; compare the displayed
  fingerprints out loud and you have also ruled out a man in the middle.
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

## Demos
Each terminal tool's readme has a Demo section with a short recording of the tool at work:
[b64](crates/tools/tool-b64/readme.md#demo), [cat](crates/tools/tool-cat/readme.md#demo),
[csv-split](crates/tools/tool-csv-split/readme.md#demo), [csvn](crates/tools/tool-csvn/readme.md#demo),
[dep-check](crates/tools/tool-dep-check/readme.md#demo), [eh](crates/tools/tool-eh/readme.md#demo),
[get-lines](crates/tools/tool-get-lines/readme.md#demo), [gitignore](crates/tools/tool-gitignore/readme.md#demo),
[guid](crates/tools/tool-guid/readme.md#demo), [head](crates/tools/tool-head/readme.md#demo),
[https](crates/tools/tool-http-server/readme.md#demo), [imgx](crates/tools/tool-image/readme.md#demo),
[jwt](crates/tools/tool-jwt/readme.md#demo), [lookup](crates/tools/tool-lookup/readme.md#demo),
[mock](crates/tools/tool-mock/readme.md#demo), [mqtt](crates/tools/tool-mqtt/readme.md#demo),
[netquality](crates/tools/tool-netquality/readme.md#demo), [pingx](crates/tools/tool-pingx/readme.md#demo),
[qrcode](crates/tools/tool-qrcode/readme.md#demo), [remove-zw](crates/tools/tool-remove-zw/readme.md#demo),
[rxget](crates/tools/tool-rxget/readme.md#demo), [seal](crates/tools/tool-seal/readme.md#demo),
[speak](crates/tools/tool-speak/readme.md#demo), [tail](crates/tools/tool-tail/readme.md#demo),
[touch](crates/tools/tool-touch/readme.md#demo), [ts](crates/tools/tool-timestamp/readme.md#demo),
[whisper](crates/tools/tool-whisper/readme.md#demo), and [whurl](crates/tools/tool-whurl/readme.md#demo).
The desktop tools have one too, recorded in their demo modes:
[alert](crates/tools/tool-alert/readme.md#demo),
[dep-check-gui](crates/tools/tool-dep-check-gui/readme.md#demo),
[eh-gui](crates/tools/tool-eh-gui/readme.md#demo),
[mqtt-gui](crates/tools/tool-mqtt-gui/readme.md#demo), and
[seal-gui](crates/tools/tool-seal-gui/readme.md#demo); speak's readme shows its window as well.

## Where tools keep their data
Every tool keeps what it saves in a folder named after it under `~/.rusted-toolbox` in your home
folder: `~/.rusted-toolbox/<tool>` (`%USERPROFILE%\.rusted-toolbox\<tool>` on Windows). On Linux
and macOS the tool folders are created readable by you only.

| What | Where | To put it somewhere else |
|---|---|---|
| Log files: with `--log-to-file`, and always for alert, dep-check-gui, eh-gui, mqtt-gui, seal-gui, and `speak --gui` | `~/.rusted-toolbox/<tool>/logs` (with no home folder, `.rusted-toolbox/<tool>/logs` in the current folder) | nothing |
| speak's settings | `~/.rusted-toolbox/speak/config.json` | nothing, on purpose |
| seal-gui's settings (the recipient book) | `~/.rusted-toolbox/seal-gui/config.json` | nothing |
| eh and eh-gui's profiles (one workspace for both) | `~/.rusted-toolbox/eh/profiles` | `EH_WORKSPACE` (an absolute folder) |
| mqtt and mqtt-gui's profiles (one workspace for both) | `~/.rusted-toolbox/mqtt/profiles` | `MQTT_WORKSPACE` (an absolute folder) |
| netquality's database | `~/.rusted-toolbox/netquality/netquality.db` | `--db-path`, or `db_path` in its config file |
| dep-check and dep-check-gui's rate-limit blocks (when each service may be asked again; nothing else) | `~/.rusted-toolbox/dep-check/rate-limits.json` | nothing |

The desktop windows draw with Rune, which keeps a cache of compiled graphics code outside this
folder. The cache is in `%LOCALAPPDATA%\rune\pipeline-cache` on Windows, and in
`~/Library/Caches/rune/pipeline-cache` on macOS. On Linux it is in `rune/pipeline-cache` under
`$XDG_CACHE_HOME` or `~/.cache`. It holds no data of yours.

Older versions kept these elsewhere, and each tool moves what it finds in its old default place on
its first start, logging a warning that names both places. A place you chose with `EH_WORKSPACE`,
`--db-path`, or `db_path` is never a source.

- Log folders were `~/.<tool>/logs`. They are not moved: with names like `~/.cat` or `~/.ts`, the
  folder may belong to another program. Delete the ones that hold only this toolbox's logs.
- speak's settings were in `~/.rusted-toolbox/tool-speak`; the empty `tool-speak` folder left
  behind can be deleted.
- seal-gui's settings were in `%APPDATA%\seal\` on Windows, `$XDG_CONFIG_HOME/seal/` or
  `~/.config/seal/` elsewhere. Only a file carrying seal's marker is moved; anything else there is
  left alone.
- eh's profiles were in `~/.eh/profiles`. The whole folder moves in one rename the first time eh or
  eh-gui looks for the workspace. Upgrade eh and eh-gui together: an older one keeps reading the
  old folder.
- netquality's database was `netquality.db` next to the executable. **Stop every running
  netquality before the first start of the new version**: a database moved under a running
  netquality on Linux or macOS can be corrupted. While a `-journal`, `-wal`, or `-shm` file sits
  beside the old or the new database, nothing moves and the old one stays in use.

When data cannot be moved (it is on another drive, the old place is a symbolic link), the tool
keeps using the old place and warns on every start until you move it there yourself. When a file
reached the new place but another program held the old one open, so it could not be removed
(Windows), speak and seal-gui use the new one and warn on every start until you delete the old
one, while netquality keeps using the old database until a later start finishes the move. When
both places hold data, the tool uses the new one and warns on every start: copy what you need from
the old one, then delete it. On a ReFS volume Windows can give two
different files the same identity, which makes a copy in the old place look like the file that
moved and gets it removed; back up data kept on ReFS before upgrading.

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

## Contributing
By the time I'm writing this, we have about 8.2 billion people in the world. Being optimistic, this means that the 
chances of someone wanting to contribute (or maybe even use the tools here) are about `1:8,200,000,000` (that one 
person being me).

Even so, I've created the [contributing readme](CONTRIBUTING.md) so future-me can remember how to organize things
when I come back to this project after a while. 

## License
Everything under [GNU Public License V3](LICENSE.md). 

TL;DR:
1. Anyone can copy, modify, and distribute this software.
2. You have to include the license and copyright notice with every distribution.
3. You can use this software privately.
4. You can use this software for commercial purposes.
5. If you dare to build your business solely from this code, you risk open-sourcing the whole code base.
6. If you modify it, you have to indicate changes made to the code.
7. Any modifications of this code base MUST be distributed with the same license, GPLv3.
8. This software is provided without a warranty.
9. The software author or license cannot be held liable for any damage inflicted by the software.