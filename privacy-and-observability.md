# Privacy and observability
There is no data collection whatsoever in this toolbox. No tool has analytics, telemetry, crash reports, or an update
check, and nothing about you or your use of the tools comes to me.

Your data and your privacy are always top of mind, and I do my best to protect them. I am not responsible for the safety
of your machine: keep it updated, and control who can use it.

- [Where the tools connect](#where-the-tools-connect)
- [Where tools keep their data](#where-tools-keep-their-data)
- [OpenTelemetry](#opentelemetry)

## Where the tools connect
Most of the tools never open a network connection of their own. These are `alert`, `b64`, `cat`, `csv-split`, `csvn`,
`get-lines`, `guid`, `head`, `imgx`, `jwt`, `lookup`, `mock`, `qrcode`, `remove-zw`, `rxget`, `seal`, `seal-gui`, `tail`,
`touch`, `ts`, and `wc`.

The other tools need the network to do their work. The services in this table receive the requests that a tool makes, and
each service has its own privacy policy.

| Tool | Connects to | What it sends |
|---|---|---|
| `dep-check`, `dep-check-gui` | `api.osv.dev`, `api.deps.dev`, and `api.github.com`, on each check | The name, the version, and the ecosystem of each package that you check. `api.deps.dev` also gets the source repositories and the advisory ids from its own answers |
| `diffcp` | The SSH server that you name | Your login, and the files that you copy |
| `eh`, `eh-gui` | Your Azure Event Hubs namespace. Also Azure Key Vault and the Microsoft sign-in, when you choose them | Your credentials, and the events that you send |
| `gitignore` | `raw.githubusercontent.com` | Requests for public `.gitignore` templates. Two of the templates are in a repo of mine on GitHub |
| `https` | Nothing. It listens on `127.0.0.1` by default | The files of the folder that you serve, to the people that can reach the address |
| `mqtt`, `mqtt-gui` | Your MQTT broker | Your credentials, and the messages that you publish |
| `netquality` | The addresses that it checks (Google, Cloudflare, `1.1.1.1`, and `8.8.8.8` by default). For the speed test, `speed.cloudflare.com` or the Ookla program. Also Telegram and your OpenTelemetry endpoint, when you set them | Connection checks, speed test traffic, and your notifications |
| `pingx` | The host that you name, and your DNS server | Ping packets |
| `speak` | The speech server that you set | The text to say |
| `whisper` | The other person in the chat. With `--wait` it listens, on `127.0.0.1` by default | Encrypted messages |
| `whurl` | The hosts in your Hurl files | The requests in your Hurl files |

Some details to know before you use them:

- `dep-check --file` and `dep-check --all` read the package names from your project. The names of your private packages go to
  the services too.
- `netquality` always runs a speed test, by default every 4 hours. It uses Cloudflare when you set no Ookla program, and
  when the Ookla program fails. When it starts the Ookla program, it accepts the Ookla license and the Ookla privacy terms
  for you.
- Without TLS, `mqtt` and `mqtt-gui` send the password and every message as plain text.

## Where tools keep their data
Every tool keeps what it saves in a folder named after it under `~/.rusted-toolbox` in your home folder:
`~/.rusted-toolbox/<tool>` (`%USERPROFILE%\.rusted-toolbox\<tool>` on Windows). On Linux and macOS, the
tools create these folders so that only you can read them.

`diffcp` also writes to a file outside that folder. When you accept the key of a new server, it adds the key to
`~/.ssh/known_hosts`, the file that `ssh` uses too.

| What | Where | To put it in a different place |
|---|---|---|
| Log files: with `--log-to-file`, and always for alert, dep-check-gui, eh-gui, mqtt-gui, seal-gui, and `speak --gui` | `~/.rusted-toolbox/<tool>/logs` (with no home folder, `.rusted-toolbox/<tool>/logs` in the current folder) | nothing |
| The settings of speak | `~/.rusted-toolbox/speak/config.json` | nothing, on purpose |
| The settings of seal-gui (the recipient book) | `~/.rusted-toolbox/seal-gui/config.json` | nothing |
| The profiles of eh and eh-gui (one workspace for both) | `~/.rusted-toolbox/eh/profiles` | `EH_WORKSPACE` (an absolute folder) |
| The events that eh and eh-gui capture without a profile | `.eh-data` in the current folder | `--base-data-folder`, or the data folder in the window |
| The profiles of mqtt and mqtt-gui (one workspace for both) | `~/.rusted-toolbox/mqtt/profiles` | `MQTT_WORKSPACE` (an absolute folder) |
| The messages that mqtt and mqtt-gui capture without a profile | `.mqtt-data` in the current folder | `--base-data-folder`, or the data folder in the window |
| The database of netquality | `~/.rusted-toolbox/netquality/netquality.db` | `--db-path`, or `db_path` in its config file |
| The rate-limit blocks of dep-check and dep-check-gui (when each service may be asked again; nothing else) | `~/.rusted-toolbox/dep-check/rate-limits.json` | nothing |

**Saved secrets are not encrypted.** When you save a secret in a profile of eh, eh-gui, mqtt, or mqtt-gui, it goes to a file
in the data folder of the profile. Protect that folder as you protect a password file.

The desktop windows draw with Rune, which keeps a cache of compiled graphics code outside this folder. The cache is in
`%LOCALAPPDATA%\rune\pipeline-cache` on Windows, and in `~/Library/Caches/rune/pipeline-cache` on macOS. On Linux it is in
`rune/pipeline-cache` under `$XDG_CACHE_HOME` or `~/.cache`. It holds no data of yours.

### Data from older versions
Older versions kept some of this data in other places. On its first start, each tool moves what it finds in its old default
place. It also logs a warning that names both places. A place that you chose with `EH_WORKSPACE`, `--db-path`, or `db_path`
is never a source.

- **Log folders** were `~/.<tool>/logs`. The tools do not move them: with names like `~/.cat` or `~/.ts`, the folder can
  belong to another program. Delete the ones that hold only the logs of this toolbox.
- **The settings of speak** were in `~/.rusted-toolbox/tool-speak`. You can delete the empty `tool-speak` folder that stays
  behind.
- **The settings of seal-gui** were in `%APPDATA%\seal\` on Windows, and in `$XDG_CONFIG_HOME/seal/` or `~/.config/seal/` on
  other systems. The tool moves only a file that has the marker of seal. It does not touch anything else there.
- **The profiles of eh** were in `~/.eh/profiles`. The whole folder moves in one rename, the first time that eh or eh-gui
  looks for the workspace. Upgrade eh and eh-gui together: an older one continues to read the old folder.
- **The database of netquality** was `netquality.db` next to the executable. **Stop every running netquality before the
  first start of the new version.** On Linux and macOS, a move under a running netquality can corrupt the database. While a
  `-journal`, `-wal`, or `-shm` file is next to the old or the new database, nothing moves and the old one stays in use.

Sometimes a tool cannot finish the move:

- **The data cannot move** (it is on another drive, or the old place is a symbolic link). The tool continues to use the old
  place, and warns on every start until you move the data yourself.
- **Another program holds the old file open** (Windows). The file reaches the new place, but the old one stays. speak and
  seal-gui use the new file, and warn on every start until you delete the old one. netquality uses the old database until a
  later start finishes the move.
- **Both places hold data.** The tool uses the new place, and warns on every start. Copy what you need from the old place,
  then delete it.
- **The data is on a ReFS volume.** Windows can give two different files the same identity there. A copy in the old place
  then looks like the file that moved, and the tool removes it. Back up data on ReFS before you upgrade.

## OpenTelemetry
OpenTelemetry export is optional, and it is off until you give it an endpoint. The telemetry goes to the collector that you
choose, and to no other place.

| Tool | OpenTelemetry export |
|---|---|
| `netquality` | Traces and logs |
| Every other tool | Not available |

To turn it on, give `netquality` the OTLP endpoint of your collector in one of these ways:

1. Use `--otel-endpoint <URL>`, or the `otel_endpoint` key of the config file.
2. Set the `OTEL_EXPORTER_OTLP_ENDPOINT` environment variable. `netquality` reads it only when you do not use the first way.

Know these facts before you use it:

- The environment variable is enough to start the export, even when you set it for another program.
- The example config file of `netquality` has an endpoint on `localhost`. Remove the `otel_endpoint` key when you do not want
  the export.
- The exported logs can contain file paths and addresses from your machine.
- `--log-level disabled` stops the export too.
- `netquality` never prints or logs the endpoint, because an endpoint can contain credentials.

The [netquality manual](crates/tools/tool-netquality/readme.md#opentelemetry-export) shows how to make alerts from the
exported data.

All the tools start through the same shared code, so it is easy to add OpenTelemetry to any of them. The recipe is in the
readme of [common-logging-otel](crates/libs/common-logging-otel/readme.md#adoption-recipe-a-tool-boots-with-otel). If you
want it in a tool, open an issue.
