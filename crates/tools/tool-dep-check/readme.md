# dep-check

Checks packages of one ecosystem for known vulnerabilities and supply-chain facts. It asks
OSV.dev, deps.dev, and the GitHub Advisory Database about each package, merges what they say
into one report, and prints it as text or JSON. The exit code says whether anything was found, so a script can gate on it.
With `--file` or `--all`, dep-check takes the packages from the lock and project files of a
project.

```bash
dep-check -e cargo tokio@1.20.0 serde
dep-check -e npm --format json @types/node@20.1.0 left-pad@1.3.0
printf 'tokio@1.20.0\nserde@1.0.215\n' | dep-check -e cargo
dep-check --file Cargo.lock
dep-check --all
```

## Demo

![dep-check finding two advisories for chrono 0.4.19 and none for the latest serde](.demo/dep-check.gif)

The services were asked live when the demo was recorded, so advisories and scores follow them.

## Usage

```
dep-check [OPTIONS] --ecosystem <ECOSYSTEM> [PACKAGE]...
dep-check [OPTIONS] --file <PATH>
dep-check [OPTIONS] --all [--follow-links]

  PACKAGE                     name or name@version; when none is given and stdin is piped,
                              one per line from stdin
  -e, --ecosystem ECOSYSTEM   cargo, nuget, pypi, npm, rubygems (also rust, crates, crates.io,
                              dotnet, csharp, c#, python, pip, node, javascript, js,
                              typescript, ts, ruby, gem)
      --file PATH             one lock or project file; a relative path starts at the
                              current folder
      --all                   every lock and project file under the current folder
      --follow-links          with --all, follow links; only for a project you trust
  -f, --format FORMAT         text (default) or json
```

`--file` and `--all` each replace `-e` and the package list, and dep-check then does not read
stdin. The section "Lock and project files" gives the rules.

plus the shared logging flags (`--log-level`, `--log-to-file`, `--log-to-console`,
`--rotate-log-file-by-day`, `--app-header`). With `--format json`, `--log-to-console` and
`--app-header` are refused: both write to stdout, which then holds the JSON report and nothing
else.

`--help` and `--version` work only on their own: among other arguments they are a usage error
(exit 2), so a package list built by a script can never print the help and exit 0 with nothing
checked. A list that may hold a name starting with `-` goes after `--`:

```bash
dep-check -e cargo -- "$@"
```

Log lines go to stderr, warnings and up by default: one line per service that did not answer
every package, and one error line on exit 2 or 4. A run with `--all` also writes one warning
for each entry that the scan could not read.

## Exit codes

| Code | When |
|---|---|
| 0 | every package was checked and nothing was found |
| 1 | at least one package has a finding: a vulnerability or a malicious-package advisory |
| 2 | a usage error, or the packages could not be read |
| 3 | nothing was found, but some package is not known to deps.dev or could not be checked, or a lock or project file had an entry that dep-check could not check or read |
| 4 | no service answered for any package, or the run itself failed (stdin unreadable, stdout unwritable) |

A package no service knows (a typo, or a name someone is squatting on) ends in 3, never 0. A
vulnerability beats everything else: one vulnerable package and one unchecked one end in 1.

## Input

- One package per argument, or per stdin line: `name` or `name@version`. npm's scoped names
  keep their scope: `@types/node@20.1.0`.
- A package without a version is checked at the version deps.dev installs by default, and
  the report says so ("(latest, from deps.dev)").
- Names are ASCII letters, digits, and `-._~`, starting with a letter or a digit; versions add
  `+` and `!`. npm allows `!*'()` in names too, and dep-check refuses them. Anything else is
  refused with the argument or line number.
- At most 1,000 packages, 1 MiB of stdin (UTF-8, a leading BOM and CRLF line ends are fine).
  Blank lines are skipped and a package given twice is checked once.

## Lock and project files

`--file <PATH>` reads one file. `--all` reads every file that it finds under the current
folder. The file name tells dep-check how to read the file.

| File | Ecosystem | `--file` | `--all` |
|---|---|---|---|
| `Cargo.lock` | Cargo | yes | yes |
| `package-lock.json` | npm | yes | yes |
| `uv.lock` | PyPI | yes | yes |
| pip requirements | PyPI | any `*.txt` | `requirements.txt` only |
| `pyproject.toml` | PyPI | yes | yes |
| `*.csproj` | NuGet | yes | yes |
| `*.props` | NuGet | any `*.props` | `Directory.Packages.props` and `Directory.Build.props` only |

dep-check refuses a file with any other name (exit 2).

### What happens to each entry

Each entry of a file has one of four results:

- **Taken**: the entry becomes a package, and dep-check checks it.
- **Skipped**: the entry is the code of the project itself (the root project, a workspace
  member, a local folder). The exit code does not change.
- **Not checked**: the entry is third-party code that the services do not know. A clean result
  then becomes incomplete (exit 3).
- **Refused**: the file is malformed or breaks a rule. The run stops (exit 2), and dep-check
  asks no service.

The rules for each file:

- **Cargo.lock**: dep-check takes each crates.io package. A package with no `source` is
  skipped. A git package, or a package from another registry, is not checked.
- **package-lock.json**: `lockfileVersion` must be 2 or 3. Run `npm install` with npm 7 or
  later to rewrite an older file. The root project, the workspace folders, and `link` entries
  are skipped. An entry with a git or `file:` address is not checked. dep-check takes all the
  other entries, from any registry.
- **uv.lock**: `version` must be 1. dep-check takes each package from a registry address.
  `editable`, `virtual`, and `directory` packages are skipped. A package from git, a URL, a
  path, or a local registry is not checked.
- **pip requirements**: dep-check reads one requirement for each line. It ignores the text
  after `;`. A `-r` line is not checked, because dep-check does not read the file that the
  line names. A `-e` line for a local folder is skipped. A path, a URL, and a `name @ url`
  line are not checked. dep-check ignores all the other option lines.
- **pyproject.toml**: dep-check reads `project.dependencies`,
  `project.optional-dependencies`, and `dependency-groups`. An `include-group` table and a
  requirement that names the project itself are skipped.
- **.csproj**: dep-check reads each `PackageReference` and each `PackageVersion`. When a
  reference has no version, dep-check takes the versions from two places. The first is the
  nearest `Directory.Packages.props` above the project. The second is the `PackageVersion`
  items of the project file, which apply to that project only. dep-check also checks a
  `PackageVersion` item of the project file when no reference in that file names its package.
  A `.csproj` that you give to `--file` does not include the references of
  `Directory.Build.props` or the `GlobalPackageReference` items of `Directory.Packages.props`.
  `--all` reads these two files when they are under the current folder.
- **.props**: dep-check reads `PackageReference`, `PackageVersion`, and
  `GlobalPackageReference` items.

These rules apply to the items of both .NET files:

- dep-check does not evaluate conditions. When an item can have more than one version,
  dep-check checks each version. An example is a different version for each target framework.
- A version that holds an MSBuild property (`$(...)`) is not checked.
- An `Update` item that sets a version counts as a version of that package. An `Update` item
  without a version is skipped.
- An `Update` item that sets a version for a wildcard, a list, or an MSBuild reference is not
  checked. dep-check does not know which packages that item changes. For a `.csproj`, this
  rule also applies to each `PackageVersion` item with `Include`, in the project file and in
  `Directory.Packages.props`.

A lock file gives an exact version for each package. In a Python requirement, only `==X` and
`===X` give a version. In a NuGet file, only `X` and `[X]` give a version. dep-check checks a
package without an exact version at the latest version from deps.dev, and the report says so.

A file that holds a package twice gives it one time. The same is true for two files of one
ecosystem.

A clean result is about the package names and versions. dep-check does not examine the
registry address that a lock file gives for a package. It checks a package from a private
registry as the public package of that name.

### How `--all` finds files

- The scan starts at the current folder and shows each path relative to that folder.
- The scan does not enter folders named `node_modules`, `target`, `bin`, or `obj`, or
  folders with a name that starts with `.`.
- In each folder, dep-check reads one Python file: `uv.lock`, or `requirements.txt` when
  there is no `uv.lock`, or `pyproject.toml` when there is neither. The output names each
  Python file that it did not read.
- The scan does not follow links. A folder link, and a link with the name of a lock or
  project file, is an entry that dep-check could not read.
- An entry that dep-check could not read gets one line in the output and one warning in the
  log. A clean result then becomes incomplete (exit 3).
- When the scan finds no file, dep-check stops with exit 2. The error line names up to five
  entries that dep-check could not read.

### `--follow-links`

With `--all --follow-links`, the scan enters linked folders and reads linked files. A link
can point outside the current folder. dep-check then shows the package names and versions of
the file behind the link and sends them to the three services. One folder link to a home
folder sends every lock file under that folder. Use this flag only for a project that you
trust.

These limits stay on with the flag:

- dep-check reads a linked file only when the file behind the link has a name from the
  `--all` column for the same file type. For example, a `requirements.txt` link must point
  at a file named `requirements.txt`. dep-check then sends the package names in that file.
- When a file does not parse, the error line gives the file and the line number. It shows no
  text from the file.
- A link loop is an entry that dep-check could not read (exit 3).
- The scan stops at 1,000,000 entries and refuses the run (exit 2).

### Limits

- dep-check reads at most 64 MiB from one file. It refuses a larger file.
- dep-check checks at most 5,000 packages for each ecosystem. It refuses more and names the
  ecosystem. Check the files one at a time in that case.
- dep-check checks the ecosystems one after another. A run with thousands of packages takes
  minutes.
- GitHub allows 60 requests in one hour without a token. A large run can use all of them.
  dep-check then skips GitHub for the remaining packages and for later runs in that hour.
  OSV.dev and deps.dev still answer.

## What each service gets

| Service | Gets |
|---|---|
| OSV.dev | each package's name, ecosystem, and version |
| deps.dev | the same, plus the source repository ids and advisory ids its own answers named |
| GitHub Advisory Database | the same names and versions, up to 100 in one request |

No service needs a key, and no flag changes which services are asked or where: the addresses
are built in. The process environment still steers the connection, as for any program built
on reqwest: `HTTPS_PROXY` and `ALL_PROXY` set a proxy, and on Linux `SSL_CERT_FILE` and
`SSL_CERT_DIR` replace the system's trusted certificates.

## Rate limits

When a service answers 429, dep-check stops asking it for that run and saves when it may be
asked again in `~/.rusted-toolbox/dep-check/rate-limits.json`. The next run (of dep-check or
dep-check-gui, which share the file) skips that service until then, and the other services
still answer. A service that answered clears the block it found. The file holds those times
and nothing else; deleting it is safe.

The GitHub Advisory Database allows 60 unauthenticated requests an hour per IP address, shared
with every other program on that address that calls GitHub without a token. A call with up to
100 packages costs dep-check 2 requests (one for reviewed advisories, one for malware), plus
one per extra page, plus one for each package that an advisory names beside another package of
the call (that package is then asked alone, once per advisory type). GitHub's requests run one
at a time. When GitHub refuses (a 403 or 429), or an answer leaves no requests for the hour,
GitHub is skipped until the time it named (a minute when it named none, doubled for each run in
a row that ended blocked before any package was answered, at most an hour); the other services
still answer, and the exit code follows them.

GitHub matches a package name exactly as its advisories spell it, and one package's advisories
can use more than one spelling: on 2026-11-26, `Django` and `django` each found advisories the
other did not, and `newtonsoft.json` found none of `Newtonsoft.Json`'s. GitHub's row can
therefore miss advisories for a name spelled another way. OSV.dev holds GitHub's reviewed
advisories under normalized names and still finds them: in those checks the merged report was
the same for every spelling.

## The report

Text output, one block per package:

```
dep-check 1.1.1  Cargo  3 packages: 1 vulnerable, 1 clean, 1 not found
OSV.dev answered; deps.dev answered

tokio 1.20.0  vulnerable, 1 advisory
  RUSTSEC-2023-0005  medium  fixed in 1.18.4, 1.20.3, 1.23.1
    tokio::io::ReadHalf<T>::unsplit is unsound
    also CVE-2023-22466, GHSA-7rrj-xr53-82p7
    CVSS 3 5.4 (deps.dev). From OSV.dev, deps.dev
    https://rustsec.org/advisories/RUSTSEC-2023-0005.html
  MIT. Source github.com/tokio-rs/tokio (unverified metadata). Scorecard 8.1 (2026-11-17). Published 2022-07-12. Not the latest version.

serde 1.0.215 (latest, from deps.dev)  clean
  MIT OR Apache-2.0. Source github.com/serde-rs/serde (unverified metadata). Scorecard 7.6 (2026-11-17). Published 2024-11-11.

left-padd  not found: deps.dev does not know this package
```

Every text from a service or a package's metadata is shown on one line, with control and
bidirectional characters as spaces, and only `https://` links are shown.

`--format json` prints the same report as one JSON document with `snake_case` fields. A script
reads `outcome` (`clean`, `vulnerable`, `incomplete`; when no service answered there is no
report, only exit 4 and the error line) and each package's `status`
(`vulnerable`, `not_found`, `clean`, `not_checked`); `findings`, `supply_chain`, `answers` (one
word per service), and `sources` (what each service did) carry the rest. A finding's `epss`
holds GitHub's EPSS values as GitHub sends them; the text report leaves them out. Strings in the JSON
are as the services sent them: a program that shows them must clean them first.

### With `--file` or `--all`

The text output has one line for each file that dep-check read. The report for each ecosystem
follows the lines of its files. Lines for entries that dep-check could not read come first.

```
Cargo.lock: 312 packages, 3 skipped, 1 not checked
dep-check 1.1.1  Cargo  312 packages: 312 clean
OSV.dev answered; deps.dev answered; GitHub Advisory Database answered
...

src/App/App.csproj: 12 packages (2 without a pinned version), versions from ../../Directory.Packages.props
dep-check 1.1.1  NuGet  12 packages: 12 clean
...
```

`--format json` prints one document that holds the reports. Its `kind` is always
`project_files`, so a script can tell it from a report for a typed list.

```json
{
  "kind": "project_files",
  "tool": "dep-check 1.1.1",
  "outcome": "incomplete",
  "files": [
    {
      "path": "Cargo.lock",
      "ecosystem": "cargo",
      "packages": 312,
      "unpinned": 0,
      "skipped": 3,
      "not_checked": 1,
      "versions_from": null
    }
  ],
  "passed_over": [],
  "unreadable": [],
  "reports": []
}
```

- `outcome` covers every package of every report, and the exit code follows it.
- `files` has one item for each file that dep-check read.
- `passed_over` has a `path` and a `read` for each Python file that dep-check did not read.
- `unreadable` has a `path` and an `error_kind` for each entry that dep-check could not read.
- `reports` has one report for each ecosystem that has packages. Each report has the fields
  that a typed list gives.
