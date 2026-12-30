#!/usr/bin/env bash
#
# Ubuntu/Linux Installation Script for Rust Tools
#
# Usage:
#   chmod +x convenience-build-ubuntu.sh && ./convenience-build-ubuntu.sh
#   Or via curl:
#     curl -sSL https://raw.githubusercontent.com/brenordv/rusted-toolbox/refs/heads/master/convenience-build-ubuntu.sh | bash
#
# This script will:
# 1. Check/install Rust via rustup
# 2. Clone/update the repository in $CLONE_BASE
# 3. Build the project for Linux
# 4. Install tools from target/release to $INSTALL_DIR and update PATH
# 5. Exclude the ported Unix tools (cat, head, tail, touch, wc) to avoid shadowing coreutils
#
# Notes:
# - Recommended (optional) packages for common Rust crates on Ubuntu:
#     sudo apt-get update && sudo apt-get install -y build-essential pkg-config libssl-dev
# - The tools that play sound (speak, alert) need the ALSA development files (libasound2-dev). When
#   they cannot be installed, the script warns, leaves those tools out, and installs the rest.
# - rustup docs: https://rustup.rs/

set -euo pipefail
IFS=$'\n\t'

# ---------- Colors ----------
RED='\033[0;31m'
GREEN='\033[0;32m'
YELLOW='\033[1;33m'
BLUE='\033[0;34m'
NC='\033[0m'

# ---------- Config ----------
REPO_URL="https://github.com/brenordv/rusted-toolbox.git"
REPO_NAME="rusted-toolbox"
INSTALL_DIR="${INSTALL_DIR:-$HOME/.local/bin}"
CLONE_BASE="${CLONE_BASE:-$HOME/projects}"
# The tools that depend on common-audio (sound playback). They build only with the ALSA
# development files installed.
AUDIO_TOOLS=(speak alert)
ALSA_PACKAGE="libasound2-dev"
# Set by build_project when the audio tools were left out; repeated at the end of the run.
SKIPPED_AUDIO_TOOLS=""

# ---------- Helpers ----------
print_status()  { echo -e "${BLUE}[INFO]${NC}  $1"; }
print_success() { echo -e "${GREEN}[OK]${NC}    $1"; }
print_warning() { echo -e "${YELLOW}[WARN]${NC}  $1"; }
print_error()   { echo -e "${RED}[ERROR]${NC} $1"; }

command_exists() { command -v "$1" &>/dev/null; }

# Ensure we're on Linux (preferably Ubuntu, but allow other distros)
ensure_linux() {
  case "$(uname -s | tr '[:upper:]' '[:lower:]')" in
    linux) : ;;
    *)
      print_error "This script targets Linux. Detected: $(uname -s)"
      exit 1
      ;;
  esac

  if [ -r /etc/os-release ]; then
    # shellcheck disable=SC1091
    . /etc/os-release
    if [ "${ID:-}" = "ubuntu" ] || [[ "${ID_LIKE:-}" == *debian* ]]; then
      print_success "Linux detected (${PRETTY_NAME:-Ubuntu/Debian-like})"
    else
      print_warning "Non-Ubuntu distro detected (${PRETTY_NAME:-unknown}). Proceeding generically."
    fi
  else
    print_warning "/etc/os-release not found; proceeding on generic Linux."
  fi
}

create_install_dir() {
  if [ ! -d "$INSTALL_DIR" ]; then
    print_status "Creating install directory: $INSTALL_DIR"
    mkdir -p "$INSTALL_DIR"
    print_success "Directory created"
  else
    print_success "Install directory exists: $INSTALL_DIR"
  fi
}

# Idempotently add INSTALL_DIR to user's shell rc
update_path() {
  local shell_name rc_file export_line
  shell_name=$(basename "${SHELL:-/bin/bash}")

  case "$shell_name" in
    bash) rc_file="$HOME/.bashrc" ;;
    zsh)  rc_file="$HOME/.zshrc" ;;
    fish)
      # fish uses a different mechanism; still export for current session
      rc_file="$HOME/.config/fish/config.fish"
      ;;
    *)    rc_file="$HOME/.${shell_name}rc" ;;
  esac

  export_line="export PATH=\"\$PATH:$INSTALL_DIR\""

  if [ ! -f "$rc_file" ]; then
    print_warning "Shell rc file not found ($rc_file). Creating it."
    touch "$rc_file"
  fi

  if ! grep -qxF "$export_line" "$rc_file" 2>/dev/null; then
    print_status "Adding $INSTALL_DIR to PATH in $rc_file"
    echo "$export_line" >> "$rc_file"
    # apply to current session too
    export PATH="$PATH:$INSTALL_DIR"
    print_warning "Run 'source $rc_file' or open a new shell to apply PATH changes"
  else
    print_success "PATH already updated in $rc_file"
  fi
}

# Check/install Rust via rustup
check_rust() {
  if ! command_exists rustc || ! command_exists cargo; then
    if ! command_exists curl; then
      print_error "'curl' is required to install rustup. Install it (e.g., 'sudo apt-get install -y curl') and rerun."
      exit 1
    fi
    print_status "Rust not found. Installing via rustup..."
    # Ref: https://rustup.rs/
    curl --proto '=https' --tlsv1.2 -sSf https://sh.rustup.rs | sh -s -- -y
    # shellcheck disable=SC1090
    source "$HOME/.cargo/env"
    print_success "Rust installed ($(rustc --version))"
  else
    print_success "Rust is already installed ($(rustc --version))"
  fi
}

# Clone or update repository
setup_repository() {
  if ! command_exists git; then
    print_error "'git' is required. Install it (e.g., 'sudo apt-get install -y git') and rerun."
    exit 1
  fi

  mkdir -p "$CLONE_BASE"
  cd "$CLONE_BASE"
  if [ -d "$REPO_NAME/.git" ]; then
    print_status "Updating existing repo: $REPO_NAME"
    cd "$REPO_NAME"
    # stash local changes
    if ! git diff --quiet || ! git diff --cached --quiet; then
      print_warning "Stashing local changes"
      git stash push -m "Auto-stash before update $(date)"
    fi
    git pull --ff-only origin master
    print_success "Repository updated"
  else
    print_status "Cloning repo: $REPO_URL"
    git clone "$REPO_URL"
    cd "$REPO_NAME"
    print_success "Repository cloned"
  fi
}

install_prerequisites() {
  print_status "Installing pre-requisites"
  # The libxcb/libxkbcommon packages are needed by Rune (the GUI tools) to build
  # on Linux; the same list lives in ci.yml and release.yml.
  sudo apt-get install -y build-essential pkg-config libssl-dev libcurl4-openssl-dev libxml2-dev libclang-dev \
    libxcb-render0-dev libxcb-shape0-dev libxcb-xfixes0-dev libxkbcommon-dev
  # The ALSA development files are needed only by the tools that play sound, so they install
  # in their own call: when it fails, build_project leaves those tools out and builds the rest.
  if ! sudo apt-get install -y "$ALSA_PACKAGE"; then
    print_warning "Could not install $ALSA_PACKAGE; the tools that play sound will be left out"
  fi
  print_status "Installation completed"
}

# Build project for Linux
build_project() {
  print_status "Building project (release)"
  # pkg-config is how the ALSA binding's build finds the library, so it gives the same answer.
  if pkg-config --exists alsa; then
    cargo build --release
  else
    local exclude=()
    local names=""
    local tool
    for tool in "${AUDIO_TOOLS[@]}"; do
      exclude+=(--exclude "$tool")
      names+="${names:+, }$tool"
    done
    SKIPPED_AUDIO_TOOLS="Left out (they play sound and need the ALSA development files): $names. Install the files with 'sudo apt-get install -y $ALSA_PACKAGE' and rerun to get them."
    print_warning "$SKIPPED_AUDIO_TOOLS"
    cargo build --release --workspace "${exclude[@]}"
  fi
  print_success "Build succeeded"
}

# Install built tools
install_tools() {
  local release_dir="./target/release"
  if [ ! -d "$release_dir" ]; then
    print_error "Release directory $release_dir missing"
    exit 1
  fi

  print_status "Installing tools from $release_dir to $INSTALL_DIR"

  # Install every built binary except the ported Unix tools (cat, head, tail, touch, wc), which
  # coreutils already provides. The same ported list lives in build.sh and release.yml.
  # Binaries are the extension-less files at the top of target/release; .d files are build metadata.
  local installed=0
  for tool_path in "$release_dir"/*; do
    [ -f "$tool_path" ] || continue
    local tool
    tool="$(basename "$tool_path")"
    case "$tool" in
      *.d | cat | head | tail | touch | wc) continue ;;
    esac
    [ -x "$tool_path" ] || continue
    cp "$tool_path" "$INSTALL_DIR/"
    print_success "Installed $tool"
    installed=$((installed + 1))
  done
  print_status "Installed $installed tool(s)"
}

main() {
  print_status "Starting installer for Linux/Ubuntu..."
  ensure_linux
  check_rust
  create_install_dir
  setup_repository
  install_prerequisites
  build_project
  install_tools
  update_path
  if [ -n "$SKIPPED_AUDIO_TOOLS" ]; then
    print_warning "$SKIPPED_AUDIO_TOOLS"
  fi
  print_success "All done! Tools are in $INSTALL_DIR"
}

main "$@"