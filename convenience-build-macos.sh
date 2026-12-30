#!/usr/bin/env bash

# macOS Installation Script for Rust Tools (Fixed & Improved)
#
# Usage:
#   chmod +x convenience-build-macos.sh && ./convenience-build-macos.sh
#   Or via curl:
#     curl -sSL https://raw.githubusercontent.com/brenordv/rusted-toolbox/refs/heads/master/convenience-build-macos.sh | bash
#
# This script will:
# 1. Check/install Rust via rustup
# 2. Clone/update the repository in $CLONE_BASE
# 3. Build the project for macOS
# 4. Install tools from target/release to $INSTALL_DIR and update PATH
# 5. Exclude the ported Unix tools (cat, head, tail, touch, wc) to avoid shadowing macOS built-ins

set -euo pipefail
IFS=$'\n\t'

# Colors for output
RED='\033[0;31m'
GREEN='\033[0;32m'
YELLOW='\033[1;33m'
BLUE='\033[0;34m'
NC='\033[0m'

# Configuration
REPO_URL="https://github.com/brenordv/rusted-toolbox.git"
REPO_NAME="rusted-toolbox"
INSTALL_DIR="$HOME/.local/bin"
CLONE_BASE="$HOME/projects"

# Helper printers
print_status()  { echo -e "${BLUE}[INFO]${NC}  $1"; }
print_success() { echo -e "${GREEN}[OK]${NC}    $1"; }
print_warning() { echo -e "${YELLOW}[WARN]${NC}  $1"; }
print_error()   { echo -e "${RED}[ERROR]${NC} $1"; }

# Check whether a command exists
command_exists() { command -v "$1" &>/dev/null; }

# Create installation directory
create_install_dir() {
  if [ ! -d "$INSTALL_DIR" ]; then
    print_status "Creating install directory: $INSTALL_DIR"
    mkdir -p "$INSTALL_DIR"
    print_success "Directory created"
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
    export PATH="$PATH:$INSTALL_DIR"
    print_warning "Please run 'source $rc_file' or restart your shell to apply PATH changes"
  else
    print_success "PATH already updated in $rc_file"
  fi
}

# Check/install Rust via rustup
check_rust() {
  if ! command_exists rustc || ! command_exists cargo; then
    if ! command_exists curl; then
      print_error "'curl' is required to install rustup. Install it (e.g., 'brew install curl') and rerun."
      exit 1
    fi
    print_status "Rust not found. Installing with rustup..."
    curl --proto '=https' --tlsv1.2 -sSf https://sh.rustup.rs | sh -s -- -y
    # shellcheck disable=SC1090
    source "$HOME/.cargo/env"
    print_success "Rust installed"
  else
    print_success "Rust is already installed ($(rustc --version))"
  fi
}

install_prerequisites() {
  print_status "Installing pre-requisites"

  if ! xcode-select -p &>/dev/null; then
    print_status "Installing Xcode Command Line Tools..."
    xcode-select --install

    until xcode-select -p &>/dev/null; do
      sleep 5
    done
  else
    print_status "Xcode Command Line Tools already installed."
  fi

  if command_exists pkg-config; then
    print_success "pkg-config already installed ($(pkg-config --version))"
  else
    if command_exists brew; then
      print_status "pkg-config not found. Installing with Homebrew..."
      brew install pkg-config
      print_success "pkg-config installed"
    else
      print_warning "Homebrew not found. Please install pkg-config manually."
    fi
  fi

  print_status "Installation completed"
}

# Clone or update repository
setup_repository() {
  if ! command_exists git; then
    print_error "'git' is required. Install the Xcode Command Line Tools ('xcode-select --install') and rerun."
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

# Build project for macOS
build_project() {
  print_status "Building project for macOS"
  cargo build --release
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
  # macOS already provides. The same ported list lives in build.sh and release.yml.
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

# Main
main() {
  print_status "Starting installer..."

  # Ensure macOS
  if [[ "$OSTYPE" != darwin* ]]; then
    print_error "This script is for macOS only"
    exit 1
  fi

  check_rust
  create_install_dir
  setup_repository
  install_prerequisites
  build_project
  install_tools
  update_path

  print_success "All done! Tools are in $INSTALL_DIR"
}

main "$@"