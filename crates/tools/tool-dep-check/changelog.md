# Changelog

## Unreleased
- The text of a package count comes from the shared `common_utils::string_utils::count_phrase`. The output is
  the same.

## 1.1.0
- `--file <PATH>` checks the packages of one lock or project file: `Cargo.lock`,
  `package-lock.json`, `uv.lock`, a pip requirements file, `pyproject.toml`, a `.csproj`, or a
  `.props` file.
- `--all` checks every lock and project file under the current folder, one report for each
  ecosystem.
- `--all --follow-links` also follows links. Use it only for a project that you trust.
- An entry that dep-check cannot check or read makes a clean result incomplete (exit 3).
- In a `.csproj` or a `.props` file, dep-check checks every version that an item can have. An
  `Update` item that sets a version counts. dep-check does not evaluate conditions.
- The `PackageVersion` items of a `.csproj` count for that project, beside the versions of
  `Directory.Packages.props`.
- An `Update` item that sets a version for a wildcard or a list is not checked (exit 3).
- `--help`, `--version`, and a usage error keep their exit code when the reader closes the pipe.
- With `--file` or `--all`, `--format json` prints one document of kind `project_files` that
  holds the reports.
- Limits: 64 MiB for each file and 5,000 packages for each ecosystem.

## 1.0.0
- First release: checks the packages of one ecosystem (Cargo, NuGet, PyPI, npm, RubyGems)
  against OSV.dev, deps.dev, and the GitHub Advisory Database and prints one merged report, as
  text or `--format json`.
- Packages come from the arguments or, one per line, from stdin (at most 1,000 packages and
  1 MiB); a package without a version is checked at deps.dev's latest version.
- Exit codes: 0 nothing found, 1 vulnerabilities found, 2 usage or input error, 3 some
  packages unknown or not checked, 4 no service answered.
- Rate-limit blocks are saved in `~/.rusted-toolbox/dep-check/rate-limits.json`.
