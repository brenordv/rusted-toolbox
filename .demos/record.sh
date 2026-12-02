#!/usr/bin/env bash
# Records the tool demos under crates/tools/<tool-folder>/.demo/.
#
#   bash .demos/record.sh cli [tool-folder ...]
#   bash .demos/record.sh browser [tool-folder ...]
#   bash .demos/record.sh gui [tool-folder ...]
#
# `cli` records every terminal tape (.demo/<stem>.tape) of the named tool folders, or of
# every tool folder that has a .demo/ when none is named, with VHS. `browser` records every
# browser clip (.demo/browser/<stem>.mjs) the same way with Node and Playwright, then turns
# the clip's video into .demo/browser/<stem>.gif with ffmpeg. Build first:
# cargo build --workspace --locked.
#
# A browser clip starts its own server, drives a headless Chromium, saves <stem>.webm in its
# working folder, and exits 0, or one of 20 port busy, 21 server start, 22 step, 23 server
# exit, 24 browser, which the report shows as words. Node runs through an allowlisted
# environment with the caller's HOME, where Playwright keeps its browser.
#
# `gui` records every Rune script (.demo/gui/<stem>.json) of a desktop tool. It builds the
# tool's dev-only demo binary itself (cargo build -p <package> --features demo --bin
# <package>-demo), runs it headless at its own window size, lets Rune write the video, and
# turns it into .demo/gui/<stem>.gif with ffmpeg. A stem <scenario>--<name> runs under
# <PACKAGE>_DEMO=<scenario> (the package name upper-cased with dashes as underscores:
# EH_GUI_DEMO, SPEAK_DEMO); any other stem sets no scenario. A script may name relative paths
# only: one holding a backslash, "..", or a string that starts with / or a drive letter stops
# the run before anything records. Runs in Git Bash on Windows.
#
# Each run gets a new folder under DEMO_TMP, and each demo gets its own subfolder there:
# a copy of its tool's .demo/ (committed GIFs left out, header.tape added for a tape), and
# an empty home next to it. VHS, Node, or the demo binary starts in that copy with an
# allowlisted environment, so the recorded shell, clip, or window sees only the allowlisted
# variables; a demo binary's HOME, USERPROFILE, TMP, TEMP, and TMPDIR all point at its empty
# home.
# A tape passes when VHS exits 0, the prologue's marker is in the tape's home, and
# <stem>.gif exists in the copy; a clip or a GUI script passes when Node or the demo binary
# exits 0 and ffmpeg turns its video into a GIF. Only then is the GIF copied into the run's
# gifs/ folder and moved into .demo/, replacing the committed one.
#
# What it writes: the run folder, and .demo/<stem>.gif, .demo/browser/<stem>.gif, or
# .demo/gui/<stem>.gif for each demo that passed; `gui` also builds into cargo's target
# folder.
# What it never does: change its own PATH, run cargo for `cli` or `browser`, write to the
# caller's home (VHS, and Playwright with its Chromium, may keep fonts or a downloaded
# browser there), or write any other repository file.
#
# Environment:
#   DEMO_TMP          root for run folders, outside HOME and USERPROFILE and with no folder
#                     named after the user (default /tmp/rt-demos, C:/rt-demos on Windows)
#   DEMO_TIMEOUT      seconds one demo may run before it is stopped (default 300)
#   CARGO_TARGET_DIR  cargo's target folder (default <repo>/target); the binaries come
#                     from its debug/ folder
#   XDG_CACHE_HOME, PLAYWRIGHT_BROWSERS_PATH
#                     passed on to a browser clip when set, since Playwright looks for its
#                     browser there
#
# Exit status: 0 when every selected demo passed, 1 when any failed or timed out, 2 for a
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
readonly browser_deps="$script_dir/browser"
readonly vhs_install_hint='On Ubuntu: add the charm apt repo, then sudo apt install vhs ttyd ffmpeg (.demos/README.md has the steps)'
readonly browser_install_hint='Install Node.js 22, 24, or 26 and ffmpeg, then run npm ci --ignore-scripts and npx --no playwright install --with-deps --only-shell chromium in .demos/browser (.demos/README.md has the steps)'
readonly gui_install_hint='Install Rust and ffmpeg; on Windows: winget install Gyan.FFmpeg, then open a new Git Bash (.demos/README.md has the steps)'

case "$(uname -s)" in
    MINGW* | MSYS* | CYGWIN*) on_windows=1 exe_suffix=".exe" ;;
    *) on_windows=0 exe_suffix="" ;;
esac
readonly on_windows exe_suffix

mode=""
timeout_seconds=""
demo_bin=""
demo_tmp=""
run_dir=""
recorded=0
failures=0
declare -a entries=()
declare -a summary_lines=()
declare -a passed_dirs=()
declare -a gui_packages=()

usage() {
    printf '%s\n' \
        'Usage: bash .demos/record.sh cli [tool-folder ...]' \
        '       bash .demos/record.sh browser [tool-folder ...]' \
        '       bash .demos/record.sh gui [tool-folder ...]' \
        '' \
        'cli records the VHS tapes in crates/tools/<tool-folder>/.demo/; browser records the' \
        'Playwright clips in crates/tools/<tool-folder>/.demo/browser/. With no tool folder' \
        'named, every tool folder that has them. Linux or WSL only. Build first with' \
        'cargo build --workspace --locked.' \
        '' \
        'gui records the Rune scripts in crates/tools/<tool-folder>/.demo/gui/ through the' \
        "tool's demo binary, which it builds. Git Bash on Windows. See .demos/README.md."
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
    local hint="$1"
    shift
    local -a missing=()
    local tool
    for tool in "$@"; do
        command -v -- "$tool" >/dev/null 2>&1 || missing+=("$tool")
    done
    if ((${#missing[@]} > 0)); then
        die "missing ${missing[*]}. $hint"
    fi
}

# Playwright supports Node.js 22, 24, and 26; the pinned package has to be installed.
require_browser_deps() {
    local major
    major="$(node -p 'process.versions.node.split(".")[0]' </dev/null)"
    case "$major" in
        22 | 24 | 26) ;;
        *) die "Node.js $major isn't one Playwright supports (22, 24, or 26). $browser_install_hint" ;;
    esac
    if [[ ! -f "$browser_deps/node_modules/playwright/package.json" ]]; then
        die "playwright isn't installed in .demos/browser. $browser_install_hint"
    fi
}

# The path in the form the demo binary reads: Windows form under Git Bash, as is elsewhere.
native_path() {
    if ((on_windows)); then
        cygpath -w -- "$1"
    else
        printf '%s' "$1"
    fi
}

# Windows compares paths without regard to case.
comparable_path() {
    if ((on_windows)); then
        printf '%s' "${1,,}"
    else
        printf '%s' "$1"
    fi
}

# A run folder inside a home folder, or under a folder named after the user, would put that
# path into anything a tool prints about its working folder.
refuse_root_inside_home() {
    local root="$1" compared home_dir resolved user segment
    local -a segments=()
    compared="$(comparable_path "$root")"
    for home_dir in "${HOME:-}" "${USERPROFILE:-}"; do
        [[ -n "$home_dir" && -d "$home_dir" ]] || continue
        resolved="$(comparable_path "$(resolve_dir "$home_dir")")"
        if [[ "$compared" == "$resolved" || "$compared" == "$resolved"/* ]]; then
            die "DEMO_TMP resolves to $root, inside the home folder $home_dir; use a root outside it, such as /tmp/rt-demos or C:/rt-demos"
        fi
    done

    user="$(id -un 2>/dev/null </dev/null)" || user="${USER:-${USERNAME:-}}"
    user="$(comparable_path "$user")"
    IFS=/ read -ra segments <<<"$compared"
    for segment in "${segments[@]}"; do
        if [[ -n "$user" && "$segment" == "$user" ]]; then
            die "DEMO_TMP resolves to $root, which has a folder named after the user; use a root such as /tmp/rt-demos or C:/rt-demos"
        fi
    done
}

read_settings() {
    timeout_seconds="${DEMO_TIMEOUT:-300}"
    if [[ ! "$timeout_seconds" =~ ^[1-9][0-9]*$ ]]; then
        die "DEMO_TIMEOUT must be a positive whole number of seconds (got '$timeout_seconds')"
    fi

    local tmp_root="${DEMO_TMP:-/tmp/rt-demos}"
    if ((on_windows)); then
        tmp_root="${DEMO_TMP:-${SYSTEMDRIVE:-C:}/rt-demos}"
    fi
    mkdir -p -- "$tmp_root"
    demo_tmp="$(resolve_dir "$tmp_root")"
    refuse_root_inside_home "$demo_tmp"
}

locate_binaries() {
    local target_dir="${CARGO_TARGET_DIR:-$repo_root/target}"
    if [[ ! -d "$target_dir/debug" ]]; then
        die "no debug build under $target_dir; run cargo build --workspace --locked first"
    fi
    demo_bin="$(resolve_dir "$target_dir/debug")"
}

# Prints the [package] name of a Cargo.toml, which is also the name of its binary.
package_name() {
    awk -F'"' '
        /^\[/ { in_package = ($0 == "[package]") }
        in_package && /^name[[:space:]]*=/ { print $2; exit }
    ' "$1"
}

# Stops the run when a GUI script could name a path outside its working folder. Rune hands
# a file-dialog answer to the app as written, so a script may hold relative paths only. The
# check reads the whole text and fails closed: any backslash (which also covers \u escapes
# and an escaped newline in typed text), any "..", and any string that starts with / or a
# drive letter.
refuse_unsafe_script() {
    local file="$1" text
    local shown="${file#"$repo_root"/}"
    text="$(<"$file")"
    if [[ "$text" == *\\* ]]; then
        die "$shown holds a backslash; GUI scripts take no escapes and no Windows paths"
    fi
    if [[ "$text" == *..* ]]; then
        die "$shown holds '..'; GUI scripts name relative paths inside their folder only"
    fi
    if [[ "$text" =~ \"[[:space:]]*(/|[A-Za-z]:) ]]; then
        die "$shown holds a string that starts with / or a drive letter; GUI scripts name relative paths only"
    fi
}

# Adds the tool's demos for the current mode to `entries`: its tapes (cli), its browser
# clips (browser), or its Rune scripts (gui), each as "<tool> <stem> <binary>".
add_tool_entries() {
    local tool="$1"
    local tool_dir="$repo_root/crates/tools/$tool"
    local link binary file stem kind
    local -a files=()

    link="$(find "$tool_dir/.demo" -type l -print -quit)"
    if [[ -n "$link" ]]; then
        die "${link#"$repo_root"/} is a symbolic link; .demo folders can't hold links"
    fi

    binary="$(package_name "$tool_dir/Cargo.toml")"
    if [[ ! "$binary" =~ $name_pattern ]]; then
        die "can't read a package name from crates/tools/$tool/Cargo.toml"
    fi

    case "$mode" in
        browser)
            files=("$tool_dir"/.demo/browser/*.mjs)
            kind="browser clip"
            ;;
        gui)
            files=("$tool_dir"/.demo/gui/*.json)
            kind="GUI script"
            if ((${#files[@]} > 0)); then
                gui_packages+=("$binary")
            fi
            binary="$binary-demo"
            ;;
        *)
            files=("$tool_dir"/.demo/*.tape)
            kind="tape"
            ;;
    esac
    for file in "${files[@]}"; do
        stem="${file##*/}"
        stem="${stem%.*}"
        if [[ ! "$stem" =~ $name_pattern ]]; then
            die "${file#"$repo_root"/}: $kind names take lowercase letters, digits, and dashes only"
        fi
        if [[ "$mode" == gui ]]; then
            refuse_unsafe_script "$file"
        fi
        entries+=("$tool $stem $binary")
    done
}

select_tools() {
    local -a names=("$@")
    local dir name

    if ((${#names[@]} == 0)); then
        for dir in "$repo_root"/crates/tools/*/.demo; do
            if [[ "$mode" == browser && ! -d "$dir/browser" ]] ||
                [[ "$mode" == gui && ! -d "$dir/gui" ]]; then
                continue
            fi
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
        add_tool_entries "$name"
    done

    if ((${#entries[@]} == 0)); then
        case "$mode" in
            browser) die "no browser clips selected" ;;
            gui) die "no GUI scripts selected" ;;
            *) die "no tapes selected" ;;
        esac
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
    if [[ "$mode" == gui ]]; then
        printf 'commit %s | %s | %s\n\n' "$commit" \
            "$(first_line cargo --version)" "$(first_line ffmpeg -version)"
        return 0
    fi
    if [[ "$mode" == browser ]]; then
        printf 'commit %s | node %s | playwright %s | %s\n\n' "$commit" \
            "$(first_line node --version)" \
            "$(first_line node -p 'require(process.argv[1]).version' \
                "$browser_deps/node_modules/playwright/package.json")" \
            "$(first_line ffmpeg -version)"
        return 0
    fi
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

# Makes a demo's working copy of its tool's .demo/, committed GIFs left out, and the empty
# home next to it.
prepare_work() {
    local tool="$1" work="$2" home="$3"
    mkdir -p -- "$run_dir/$tool"
    mkdir -- "$work" "$home"
    cp -R -- "$repo_root/crates/tools/$tool/.demo/." "$work/"
    find "$work" -type f -name '*.gif' -delete
}

# Returns 0 when the tool's binary was built; otherwise reports the demo as failed and
# returns 1.
require_binary() {
    local tool="$1" label="$2" binary="$3" started="$4"
    if [[ -x "$demo_bin/$binary" ]]; then
        return 0
    fi
    report "$tool" "$label" "failed (no binary)" "$started" 0 ""
    printf '    %s/%s is missing; build the workspace first\n' "$demo_bin" "$binary"
    return 1
}

# Publishes a demo that passed: copies its GIF to gifs/<tool>/<gif_path> in the run folder,
# moves it to .demo/<gif_path>, and reports it.
publish_gif() {
    local tool="$1" label="$2" gif="$3" gif_path="$4" started="$5" log="$6"
    local run_copy="$run_dir/gifs/$tool/$gif_path"
    local bytes result="ok"

    bytes="$(wc -c <"$gif")"
    bytes=$((bytes))
    mkdir -p -- "${run_copy%/*}"
    cp -- "$gif" "$run_copy"
    mv -f -- "$gif" "$repo_root/crates/tools/$tool/.demo/$gif_path"
    if ((bytes > oversize_bytes)); then
        result="ok (oversize)"
    fi
    report "$tool" "$label" "$result" "$started" "$bytes" "$log"
}

# Records one tape. A failed tape is reported and counted; it never stops the run.
record_tape() {
    local tool="$1" stem="$2" binary="$3"
    local work="$run_dir/$tool/$stem"
    local home="$run_dir/$tool/$stem-home"
    local log="$run_dir/logs/$tool-$stem.log"
    local gif="$work/$stem.gif"
    local started=$SECONDS status=0 result=""

    prepare_work "$tool" "$work" "$home"
    cp -- "$script_dir/header.tape" "$work/header.tape"
    if ! require_binary "$tool" "$stem" "$binary" "$started"; then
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

    publish_gif "$tool" "$stem" "$gif" "$stem.gif" "$started" "$log"
    passed_dirs+=("$work" "$home")
}

# Turns a video into a GIF with ffmpeg's two-pass palette, at most 960 px wide (a narrower
# video keeps its size) at 15 frames a second, appending ffmpeg's output to the log.
encode_gif() {
    local input="$1" output="$2" log="$3"
    local palette="${output%.gif}.palette.png"
    local filters="fps=15,scale='min(960,iw)':-1:flags=lanczos"

    ffmpeg -nostdin -y -loglevel error -i "$input" -vf "$filters,palettegen" "$palette" \
        </dev/null >>"$log" 2>&1 &&
        ffmpeg -nostdin -y -loglevel error -i "$input" -i "$palette" \
            -lavfi "$filters [x]; [x][1:v] paletteuse" "$output" </dev/null >>"$log" 2>&1
}

# Records one browser clip. A failed clip is reported and counted; it never stops the run.
record_clip() {
    local tool="$1" stem="$2" binary="$3"
    local work="$run_dir/$tool/browser-$stem"
    local home="$run_dir/$tool/browser-$stem-home"
    local log="$run_dir/logs/$tool-browser-$stem.log"
    local video="$work/$stem.webm"
    local gif="$work/browser/$stem.gif"
    local started=$SECONDS status=0 result=""

    prepare_work "$tool" "$work" "$home"
    mkdir -- "$work/.clip-tmp"
    if ! require_binary "$tool" "browser/$stem" "$binary" "$started"; then
        return 0
    fi

    (
        cd -- "$work" &&
            exec timeout -k 10 "$timeout_seconds" env -i \
                PATH="$PATH" HOME="$HOME" LANG=C.UTF-8 TMPDIR="$work/.clip-tmp" \
                DEMO_BIN="$demo_bin" DEMO_HOME="$home" DEMO_BROWSER_DEPS="$browser_deps" \
                ${XDG_CACHE_HOME:+"XDG_CACHE_HOME=$XDG_CACHE_HOME"} \
                ${PLAYWRIGHT_BROWSERS_PATH:+"PLAYWRIGHT_BROWSERS_PATH=$PLAYWRIGHT_BROWSERS_PATH"} \
                node "browser/$stem.mjs"
    ) </dev/null >"$log" 2>&1 || status=$?

    case "$status" in
        0) ;;
        20) result="failed (port busy)" ;;
        21) result="failed (server start)" ;;
        22) result="failed (step)" ;;
        23) result="failed (server exit)" ;;
        24) result="failed (browser)" ;;
        124 | 137) result="timed out after ${timeout_seconds}s" ;;
        *) result="failed (exit $status)" ;;
    esac
    if [[ -z "$result" && ! -s "$video" ]]; then
        result="failed (no video)"
    fi
    if [[ -z "$result" ]] && ! encode_gif "$video" "$gif" "$log"; then
        result="failed (gif encode)"
    fi
    if [[ -z "$result" && ! -s "$gif" ]]; then
        result="failed (no gif)"
    fi
    if [[ -n "$result" ]]; then
        report "$tool" "browser/$stem" "$result" "$started" 0 "$log"
        return 0
    fi

    publish_gif "$tool" "browser/$stem" "$gif" "browser/$stem.gif" "$started" "$log"
    passed_dirs+=("$work" "$home")
}

# Prints the variable a demo binary of package $1 reads its scenario from: the name upper-cased,
# dashes as underscores, then _DEMO. The C locale keeps the upper-casing ASCII (a Turkish
# locale turns i into a dotted capital I).
scenario_variable() {
    local LC_ALL=C
    local name="${1^^}"
    printf '%s_DEMO' "${name//-/_}"
}

# Records one GUI script, at the demo binary's own window size. A stem <scenario>--<name> runs
# under the binary's scenario variable set to <scenario>. A failed script is reported and
# counted; it never stops the run.
record_gui_script() {
    local tool="$1" stem="$2" binary="$3"
    local work="$run_dir/$tool/gui-$stem"
    local home="$run_dir/$tool/gui-$stem-home"
    local log="$run_dir/logs/$tool-gui-$stem.log"
    local video="$work/$stem.mp4"
    local gif="$work/gui/$stem.gif"
    local started=$SECONDS status=0 result="" native_home variable scenario=""

    prepare_work "$tool" "$work" "$home"
    if ! require_binary "$tool" "gui/$stem" "$binary$exe_suffix" "$started"; then
        return 0
    fi
    native_home="$(native_path "$home")"
    variable="$(scenario_variable "${binary%-demo}")"
    if [[ "$stem" == ?*--?* ]]; then
        scenario="${stem%%--*}"
    fi

    (
        cd -- "$work" &&
            exec timeout -k 10 "$timeout_seconds" env -i \
                PATH="$PATH" HOME="$native_home" USERPROFILE="$native_home" \
                TMP="$native_home" TEMP="$native_home" TMPDIR="$native_home" \
                ${SYSTEMROOT:+"SYSTEMROOT=$SYSTEMROOT"} ${WINDIR:+"WINDIR=$WINDIR"} \
                ${scenario:+"$variable=$scenario"} \
                "$demo_bin/$binary$exe_suffix" --script "gui/$stem.json" --video "$stem.mp4" \
                --keys --pointer --scale 1 --realtime
    ) </dev/null >"$log" 2>&1 || status=$?

    if ((status == 124 || status == 137)); then
        result="timed out after ${timeout_seconds}s"
    elif ((status != 0)); then
        result="failed (exit $status)"
    elif [[ ! -s "$video" ]]; then
        result="failed (no video)"
    elif ! encode_gif "$video" "$gif" "$log"; then
        result="failed (gif encode)"
    elif [[ ! -s "$gif" ]]; then
        result="failed (no gif)"
    fi
    if [[ -n "$result" ]]; then
        report "$tool" "gui/$stem" "$result" "$started" 0 "$log"
        return 0
    fi

    publish_gif "$tool" "gui/$stem" "$gif" "gui/$stem.gif" "$started" "$log"
    passed_dirs+=("$work" "$home")
}

# Runs on every exit once the run folder exists: prints the summary, removes the folders
# of demos that passed, and keeps gifs/, logs/, and the folders of failed demos.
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
    printf '%s\n' "  gifs/ holds this run's recordings and logs/ every demo's output; folders of" \
        "  failed demos are kept. Delete the run folder by hand when you're done with it."

    if ((status == 0 && failures > 0)); then
        status=1
    fi
    exit "$status"
}

record_cli() {
    mode=cli
    require_linux
    require_tools "$vhs_install_hint" vhs ttyd ffmpeg timeout
    read_settings
    locate_binaries
    select_tools "$@"

    run_dir="$(mktemp -d "$demo_tmp/run-XXXXXX")"
    trap finish EXIT
    mkdir -- "$run_dir/logs" "$run_dir/gifs"
    print_versions

    local entry tool stem binary
    for entry in "${entries[@]}"; do
        read -r tool stem binary <<<"$entry"
        record_tape "$tool" "$stem" "$binary"
    done
}

record_browser() {
    mode=browser
    require_linux
    require_tools "$browser_install_hint" node ffmpeg timeout
    require_browser_deps
    read_settings
    locate_binaries
    select_tools "$@"

    run_dir="$(mktemp -d "$demo_tmp/run-XXXXXX")"
    trap finish EXIT
    mkdir -- "$run_dir/logs" "$run_dir/gifs"
    print_versions

    local entry tool stem binary
    for entry in "${entries[@]}"; do
        read -r tool stem binary <<<"$entry"
        record_clip "$tool" "$stem" "$binary"
    done
}

record_gui() {
    mode=gui
    local -a tools=(cargo ffmpeg timeout)
    if ((on_windows)); then
        tools+=(cygpath)
    fi
    require_tools "$gui_install_hint" "${tools[@]}"
    # Windows has a timeout.exe of its own, which pauses and runs no command.
    if ((on_windows)) && [[ "$(command -v timeout)" != /usr/bin/timeout ]]; then
        die "timeout resolves to $(command -v timeout), not Git Bash's /usr/bin/timeout"
    fi
    read_settings
    select_tools "$@"

    local package
    for package in "${gui_packages[@]}"; do
        printf 'Building %s-demo\n' "$package"
        if ! cargo build -p "$package" --features demo --bin "$package-demo" --locked </dev/null; then
            die "cargo build of $package-demo failed"
        fi
    done
    locate_binaries

    run_dir="$(mktemp -d "$demo_tmp/run-XXXXXX")"
    trap finish EXIT
    mkdir -- "$run_dir/logs" "$run_dir/gifs"
    print_versions

    local entry tool stem binary
    for entry in "${entries[@]}"; do
        read -r tool stem binary <<<"$entry"
        record_gui_script "$tool" "$stem" "$binary"
    done
}

main() {
    case "${1:-}" in
        cli)
            shift
            record_cli "$@"
            ;;
        browser)
            shift
            record_browser "$@"
            ;;
        gui)
            shift
            record_gui "$@"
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
