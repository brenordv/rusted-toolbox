#!/usr/bin/env bash
# Records the tool demos under crates/tools/<tool-folder>/.demo/ with VHS.
#
#   bash .demos/record.sh cli [tool-folder ...]
#
# `cli` records every terminal tape (.demo/<stem>.tape) of the named tool folders, or of
# every tool folder that has a .demo/ when none is named. Build first:
# cargo build --workspace --locked.
#
# Each run gets a new folder under DEMO_TMP, and each tape gets its own subfolder there:
# a copy of its tool's .demo/ (committed GIFs left out) plus header.tape, and an empty
# home next to it. VHS starts in that copy with an allowlisted environment, so the
# recorded shell sees none of the caller's variables. A tape passes when VHS exits 0, the
# prologue's marker is in the tape's home, and <stem>.gif exists in the copy. Only then is
# the GIF copied into the run's gifs/ folder and moved into .demo/, replacing the
# committed one.
#
# What it writes: the run folder, and .demo/<stem>.gif for each tape that passed.
# What it never does: change its own PATH, run cargo, write to the caller's home (VHS
# itself may keep fonts or a downloaded browser there), or write any other repository
# file.
#
# Environment:
#   DEMO_TMP          root for run folders, outside HOME (default /tmp/rt-demos)
#   DEMO_TIMEOUT      seconds one tape may run before it is stopped (default 300)
#   CARGO_TARGET_DIR  cargo's target folder (default <repo>/target); the binaries come
#                     from its debug/ folder
#
# Exit status: 0 when every selected tape passed, 1 when any failed or timed out, 2 for a
# usage or setup error.

set -euo pipefail
shopt -s nullglob
unset CDPATH

script_dir="$(cd -- "$(dirname -- "${BASH_SOURCE[0]}")" && pwd -P)"
repo_root="$(cd -- "$script_dir/.." && pwd -P)"
readonly script_dir repo_root

readonly oversize_bytes=$((2 * 1024 * 1024))
readonly name_pattern='^[a-z0-9-]+$'
# Enough for VHS's error line plus a full 24-row screen dump, which follows it in the log.
readonly log_excerpt_lines=30

timeout_seconds=""
demo_bin=""
demo_tmp=""
run_dir=""
recorded=0
failures=0
declare -a tape_entries=()
declare -a summary_lines=()
declare -a passed_dirs=()

usage() {
    printf '%s\n' \
        'Usage: bash .demos/record.sh cli [tool-folder ...]' \
        '' \
        'Records the VHS tapes in crates/tools/<tool-folder>/.demo/, or in every tool' \
        'folder with a .demo/ when none is named. Linux or WSL only. Build first with' \
        'cargo build --workspace --locked. See .demos/README.md.'
}

die() {
    printf 'record.sh: %s\n' "$*" >&2
    exit 2
}

resolve_dir() {
    (cd -- "$1" && pwd -P)
}

require_linux() {
    local kernel
    kernel="$(uname -s)"
    if [[ "$kernel" != Linux ]]; then
        die "terminal demos record on Linux or WSL only (this shell reports $kernel)"
    fi
}

require_tools() {
    local -a missing=()
    local tool
    for tool in "$@"; do
        command -v -- "$tool" >/dev/null 2>&1 || missing+=("$tool")
    done
    if ((${#missing[@]} > 0)); then
        die "missing ${missing[*]}. On Ubuntu: add the charm apt repo, then sudo apt install vhs ttyd ffmpeg (.demos/README.md has the steps)"
    fi
}

# A run folder inside a home folder would put that home's path into anything a tool
# prints about its working folder.
refuse_root_inside_home() {
    local root="$1" home_dir resolved
    for home_dir in "${HOME:-}" "${USERPROFILE:-}"; do
        [[ -n "$home_dir" && -d "$home_dir" ]] || continue
        resolved="$(resolve_dir "$home_dir")"
        if [[ "$root" == "$resolved" || "$root" == "$resolved"/* ]]; then
            die "DEMO_TMP resolves to $root, inside the home folder $resolved; use a root outside it, such as /tmp/rt-demos"
        fi
    done
}

read_settings() {
    timeout_seconds="${DEMO_TIMEOUT:-300}"
    if [[ ! "$timeout_seconds" =~ ^[1-9][0-9]*$ ]]; then
        die "DEMO_TIMEOUT must be a positive whole number of seconds (got '$timeout_seconds')"
    fi

    local target_dir="${CARGO_TARGET_DIR:-$repo_root/target}"
    if [[ ! -d "$target_dir/debug" ]]; then
        die "no debug build under $target_dir; run cargo build --workspace --locked first"
    fi
    demo_bin="$(resolve_dir "$target_dir/debug")"

    local tmp_root="${DEMO_TMP:-/tmp/rt-demos}"
    mkdir -p -- "$tmp_root"
    demo_tmp="$(resolve_dir "$tmp_root")"
    refuse_root_inside_home "$demo_tmp"
}

# Prints the [package] name of a Cargo.toml, which is also the name of its binary.
package_name() {
    awk -F'"' '
        /^\[/ { in_package = ($0 == "[package]") }
        in_package && /^name[[:space:]]*=/ { print $2; exit }
    ' "$1"
}

add_tool_tapes() {
    local tool="$1"
    local tool_dir="$repo_root/crates/tools/$tool"
    local link binary tape stem

    link="$(find "$tool_dir/.demo" -type l -print -quit)"
    if [[ -n "$link" ]]; then
        die "${link#"$repo_root"/} is a symbolic link; .demo folders can't hold links"
    fi

    binary="$(package_name "$tool_dir/Cargo.toml")"
    if [[ ! "$binary" =~ $name_pattern ]]; then
        die "can't read a package name from crates/tools/$tool/Cargo.toml"
    fi

    for tape in "$tool_dir"/.demo/*.tape; do
        stem="${tape##*/}"
        stem="${stem%.tape}"
        if [[ ! "$stem" =~ $name_pattern ]]; then
            die "crates/tools/$tool/.demo/$stem.tape: tape names take lowercase letters, digits, and dashes only"
        fi
        tape_entries+=("$tool $stem $binary")
    done
}

select_tools() {
    local -a names=("$@")
    local dir name

    if ((${#names[@]} == 0)); then
        for dir in "$repo_root"/crates/tools/*/.demo; do
            name="${dir%/.demo}"
            names+=("${name##*/}")
        done
    fi

    for name in "${names[@]}"; do
        if [[ ! "$name" =~ $name_pattern ]]; then
            die "'$name' isn't a tool folder name (lowercase letters, digits, and dashes only)"
        fi
        if [[ ! -d "$repo_root/crates/tools/$name/.demo" ]]; then
            die "crates/tools/$name/.demo doesn't exist"
        fi
        add_tool_tapes "$name"
    done

    if ((${#tape_entries[@]} == 0)); then
        die "no tapes selected"
    fi
}

first_line() {
    local output
    output="$("$@" </dev/null 2>&1)" || true
    printf '%s' "${output%%$'\n'*}"
}

print_versions() {
    local commit
    commit="$(git -C "$repo_root" rev-parse --short HEAD </dev/null 2>/dev/null)" || commit="unknown"
    printf 'commit %s | %s | %s | %s\n\n' "$commit" \
        "$(first_line vhs --version)" "$(first_line ttyd --version)" "$(first_line ffmpeg -version)"
}

# Prints one demo's result line and keeps it for the summary. A failure also prints the
# end of the demo's log, without the blank, space-padded rows of VHS's screen dump.
report() {
    local tool="$1" stem="$2" result="$3" started="$4" bytes="$5" log="$6"
    local line
    line="$(printf '%-18s %-20s %-30s %4ds %9s bytes' \
        "$tool" "$stem" "$result" "$((SECONDS - started))" "$bytes")"
    printf '%s\n' "$line"
    summary_lines+=("$line")

    if [[ "$result" == ok* ]]; then
        recorded=$((recorded + 1))
        return 0
    fi
    failures=$((failures + 1))
    if [[ -n "$log" && -f "$log" ]]; then
        sed -e 's/[[:space:]]*$//' -e '/^$/d' "$log" | tail -n "$log_excerpt_lines" | sed 's/^/    | /'
        printf '    full log: %s\n' "$log"
    fi
}

# Records one tape. A failed tape is reported and counted; it never stops the run.
record_tape() {
    local tool="$1" stem="$2" binary="$3"
    local demo_dir="$repo_root/crates/tools/$tool/.demo"
    local work="$run_dir/$tool/$stem"
    local home="$run_dir/$tool/$stem-home"
    local log="$run_dir/logs/$tool-$stem.log"
    local gif="$work/$stem.gif"
    local started=$SECONDS status=0 bytes=0 result=""

    mkdir -p -- "$run_dir/$tool"
    mkdir -- "$work" "$home"
    cp -R -- "$demo_dir/." "$work/"
    find "$work" -type f -name '*.gif' -delete
    cp -- "$script_dir/header.tape" "$work/header.tape"

    if [[ ! -x "$demo_bin/$binary" ]]; then
        report "$tool" "$stem" "failed (no binary)" "$started" 0 ""
        printf '    %s/%s is missing; build the workspace first\n' "$demo_bin" "$binary"
        return 0
    fi

    (
        cd -- "$work" &&
            exec timeout -k 10 "$timeout_seconds" env -i \
                PATH="$PATH" HOME="$HOME" LANG=C.UTF-8 TERM=dumb \
                DEMO_BIN="$demo_bin" DEMO_DIR="$work" DEMO_HOME="$home" \
                vhs "$stem.tape"
    ) </dev/null >"$log" 2>&1 || status=$?

    if ((status == 124 || status == 137)); then
        result="timed out after ${timeout_seconds}s"
    elif ((status != 0)); then
        result="failed (exit $status)"
    elif [[ ! -f "$home/.demo-prologue" ]]; then
        result="failed (no marker)"
    elif [[ ! -s "$gif" ]]; then
        result="failed (no gif)"
    fi
    if [[ -n "$result" ]]; then
        report "$tool" "$stem" "$result" "$started" 0 "$log"
        return 0
    fi

    bytes="$(wc -c <"$gif")"
    bytes=$((bytes))
    mkdir -p -- "$run_dir/gifs/$tool"
    cp -- "$gif" "$run_dir/gifs/$tool/$stem.gif"
    mv -f -- "$gif" "$demo_dir/$stem.gif"
    passed_dirs+=("$work" "$home")

    result="ok"
    if ((bytes > oversize_bytes)); then
        result="ok (oversize)"
    fi
    report "$tool" "$stem" "$result" "$started" "$bytes" "$log"
}

# Runs on every exit once the run folder exists: prints the summary, removes the folders
# of tapes that passed, and keeps gifs/, logs/, and the folders of failed tapes.
finish() {
    local status=$?
    local line dir
    trap - EXIT

    printf '\nSummary: %d recorded, %d failed\n' "$recorded" "$failures"
    for line in "${summary_lines[@]}"; do
        printf '  %s\n' "$line"
    done
    for dir in "${passed_dirs[@]}"; do
        rm -rf -- "$dir" || printf 'record.sh: could not remove %s\n' "$dir" >&2
    done
    printf 'Run folder: %s\n' "$run_dir"
    printf '%s\n' "  gifs/ holds this run's recordings and logs/ every tape's VHS output; folders of" \
        "  failed tapes are kept. Delete the run folder by hand when you're done with it."

    if ((status == 0 && failures > 0)); then
        status=1
    fi
    exit "$status"
}

record_cli() {
    require_linux
    require_tools vhs ttyd ffmpeg timeout
    read_settings
    select_tools "$@"

    run_dir="$(mktemp -d "$demo_tmp/run-XXXXXX")"
    trap finish EXIT
    mkdir -- "$run_dir/logs" "$run_dir/gifs"
    print_versions

    local entry tool stem binary
    for entry in "${tape_entries[@]}"; do
        read -r tool stem binary <<<"$entry"
        record_tape "$tool" "$stem" "$binary"
    done
}

main() {
    case "${1:-}" in
        cli)
            shift
            record_cli "$@"
            ;;
        -h | --help)
            usage
            ;;
        *)
            usage >&2
            exit 2
            ;;
    esac
}

main "$@"
