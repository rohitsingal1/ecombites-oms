#!/usr/bin/env bash
# Build UNSIGNED test installers for ecombites OMS.
#
#   scripts/package.sh linux     # AppImage + .deb + .rpm   (on Linux, native or in Docker)
#   scripts/package.sh windows   # NSIS -setup.exe, cross-compiled from Linux via cargo-xwin
#   scripts/package.sh mac       # .app + .dmg — only works ON a Mac (else: use GitHub Actions)
#   scripts/package.sh all       # everything possible on this machine
#
# Output goes to dist/<target>/ with SHA-256 checksums.
# These builds are unsigned: Windows SmartScreen and macOS Gatekeeper will warn (see README).
set -euo pipefail

TARGET="${1:-linux}"
ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
TARGET_DIR="${CARGO_TARGET_DIR:-$ROOT/target}"
DIST="$ROOT/dist"
OS="$(uname -s)"

log()  { printf '\033[1;34m==>\033[0m %s\n' "$*"; }
warn() { printf '\033[1;33mwarning:\033[0m %s\n' "$*" >&2; }
die()  { printf '\033[1;31merror:\033[0m %s\n' "$*" >&2; exit 1; }

need() { command -v "$1" >/dev/null 2>&1 || die "'$1' not found. $2"; }

# The Tauri bundler downloads helper tools from GitHub (AppImage tooling, and since bundler 2.11
# a GStreamer plugin for deb/rpm). Downloads are hash-checked and cached in ~/.cache/tauri, so a
# retry after a network hiccup only re-bundles; it does not recompile.
with_retries() {
  local n=1 max="${BUNDLE_ATTEMPTS:-3}"
  until "$@"; do
    [ "$n" -ge "$max" ] && die "bundling failed $max times; check the network (downloads from github.com) and try again"
    warn "bundling failed (attempt $n of $max), retrying in $((n * 10))s"
    sleep $((n * 10)); n=$((n + 1))
  done
}

checksums() {
  local dir="$1"
  ( cd "$dir"
    if command -v sha256sum >/dev/null 2>&1; then sha256sum -- * > SHA256SUMS.txt
    else shasum -a 256 -- * > SHA256SUMS.txt; fi )
}

# ---------- in-app updates: signing ----------
# The owner's updater key signs every installer; the app only installs updates whose signature
# matches the public key in tauri.conf.json. Make the key once with scripts/updater-key.sh.
# The private key never goes into the repo. Without it, builds still work but can't update
# themselves (the seller downloads new versions from the site instead).
UPDATER_KEY="${UPDATER_KEY:-$HOME/.config/ecombites/oms-updater.key}"
SIGNED=0

pubkey_in_conf() {
  grep -q '"pubkey": "[^"]' "$ROOT/desktop/src-tauri/tauri.conf.json"
}

setup_signing() {
  if [ ! -f "$UPDATER_KEY" ]; then
    warn "no updater key at $UPDATER_KEY: this build can't update itself (run scripts/updater-key.sh once)"
    return
  fi
  pubkey_in_conf || die "updater key found but tauri.conf.json has no pubkey; run scripts/updater-key.sh again"
  export TAURI_SIGNING_PRIVATE_KEY="$UPDATER_KEY"
  if [ -z "${TAURI_SIGNING_PRIVATE_KEY_PASSWORD+x}" ]; then
    if [ -t 0 ]; then
      read -rsp "Updater key password: " TAURI_SIGNING_PRIVATE_KEY_PASSWORD; echo
    else
      TAURI_SIGNING_PRIVATE_KEY_PASSWORD=""
    fi
    export TAURI_SIGNING_PRIVATE_KEY_PASSWORD
  fi
  SIGNED=1
  log "Installers will be signed for in-app updates"
}

# Extra Tauri config for this build (merged over tauri.conf.json): updater artifacts when
# signing, plus whatever JSON fragment is passed for "bundle" (Windows: DLLs, NSIS template).
build_conf() {
  local out="$1" bundle_extra="${2:-}" parts=()
  [ "$SIGNED" = 1 ] && parts+=('"createUpdaterArtifacts": true')
  [ -n "$bundle_extra" ] && parts+=("$bundle_extra")
  local IFS=,
  printf '{ "bundle": { %s } }\n' "${parts[*]}" > "$out"
}

ensure_ui_deps() {
  if [ ! -d "$ROOT/desktop/ui/node_modules" ] || [ -z "$(ls -A "$ROOT/desktop/ui/node_modules" 2>/dev/null)" ]; then
    log "Installing UI dependencies"
    npm --prefix "$ROOT/desktop/ui" ci
  fi
}

preflight() {
  need cargo "Install Rust from https://rustup.rs"
  need npm   "Install Node.js LTS from https://nodejs.org"
  cargo tauri --version >/dev/null 2>&1 || die "Tauri CLI missing: cargo install --locked tauri-cli --version '^2'"
  [ -f "$ROOT/desktop/src-tauri/tauri.conf.json" ] || die "desktop/src-tauri/tauri.conf.json not found."
  ensure_ui_deps
}

package_linux() {
  [ "$OS" = "Linux" ] || die "Linux packages must be built on Linux (or: just docker-package linux)."
  log "Building Linux packages (AppImage, deb, rpm)"
  export APPIMAGE_EXTRACT_AND_RUN="${APPIMAGE_EXTRACT_AND_RUN:-1}"   # linuxdeploy without FUSE (Docker-safe)
  local extra="$ROOT/desktop/src-tauri/tauri.build.conf.json"
  build_conf "$extra" "$(stage_tunnel linux x86_64-unknown-linux-gnu)"
  with_retries bash -c 'cd "$1/desktop" && cargo tauri build --bundles appimage,deb,rpm --config "$2"' _ "$ROOT" "$extra"
  local out="$DIST/linux"; rm -rf "$out"; mkdir -p "$out"
  local b="$TARGET_DIR/release/bundle"
  cp "$b"/appimage/*.AppImage "$out"/ 2>/dev/null || warn "no AppImage produced"
  cp "$b"/deb/*.deb           "$out"/ 2>/dev/null || warn "no .deb produced"
  cp "$b"/rpm/*.rpm           "$out"/ 2>/dev/null || warn "no .rpm produced"
  if [ "$SIGNED" = 1 ]; then
    cp "$b"/appimage/*.AppImage.sig "$b"/deb/*.deb.sig "$b"/rpm/*.rpm.sig "$out"/ 2>/dev/null || true
  fi
  chmod +x "$out"/*.AppImage 2>/dev/null || true
  checksums "$out"
  log "Linux packages → $out"
  log "Test now:  $out/*.AppImage   (or: sudo apt install $out/*.deb)"
}

# Pre-built OpenSSL for the Windows cross-build. SQLCipher (the encrypted database) needs
# OpenSSL's crypto library, and OpenSSL can't be compiled for MSVC from Linux. We use FireDaemon's
# signed OpenSSL build (LTS), pinned by version and SHA-256; the installer ships its DLLs.
# To update: change the two values below (from https://kb.firedaemon.com/support/solutions/articles/4000121705),
# delete vendor/openssl-win/ and rebuild. Checked in the 3-monthly review (CLAUDE.md).
OPENSSL_WIN_VERSION="3.5.10"
OPENSSL_WIN_SHA256="4526dede16e734b270873920ff5c49b3902bdc00c63dd8fb140e76d225553c98"

fetch_openssl_win() {
  local dir="$ROOT/vendor/openssl-win" zip
  zip="$dir/dl/openssl-$OPENSSL_WIN_VERSION.zip"
  if [ -f "$dir/x64/lib/libcrypto.lib" ] && [ "$(cat "$dir/VERSION" 2>/dev/null)" = "$OPENSSL_WIN_VERSION" ]; then
    return
  fi
  need unzip "Install unzip (Debian/Ubuntu: sudo apt install unzip)"
  mkdir -p "$dir/dl"
  if [ ! -f "$zip" ]; then
    log "Downloading OpenSSL $OPENSSL_WIN_VERSION for Windows (FireDaemon, ~44 MB)"
    curl -fSL --retry 3 -o "$zip.part" "https://download.firedaemon.com/FireDaemon-OpenSSL/openssl-$OPENSSL_WIN_VERSION.zip"
    mv "$zip.part" "$zip"
  fi
  echo "$OPENSSL_WIN_SHA256  $zip" | sha256sum -c --quiet - \
    || { rm -f "$zip"; die "OpenSSL download doesn't match the pinned SHA-256; not using it."; }
  rm -rf "$dir/x64" && mkdir -p "$dir/x64"
  unzip -q -o "$zip" 'x64/include/*' 'x64/lib/libcrypto.lib' 'x64/lib/libssl.lib' \
    'x64/bin/libcrypto-3-x64.dll' 'x64/bin/libssl-3-x64.dll' -d "$dir"
  echo "$OPENSSL_WIN_VERSION" > "$dir/VERSION"
  log "OpenSSL $OPENSSL_WIN_VERSION for Windows ready in vendor/openssl-win/x64"
}

# One-step upgrades on Windows. Tauri's stock NSIS installer, when an older version is
# installed, offers "Uninstall before installing" (the default): the uninstaller runs as its own
# wizard and then setup starts again. The in-app update skips that page (/UPDATE). For manual
# downloads we patch the same version's stock template to skip it too when upgrading, so setup
# simply installs over the old version, as the in-app update does. Same-version reinstall and
# downgrade keep the stock page. Data in AppData is never touched by an upgrade.
nsis_template() {
  local out="$1" cargo_home="${CARGO_HOME:-$HOME/.cargo}" cli_ver cli_src bver tpl
  cli_ver="$(cargo tauri --version 2>/dev/null | awk '{print $2}')"
  cli_src="$(ls -d "$cargo_home"/registry/src/*/tauri-cli-"$cli_ver" 2>/dev/null | head -1)"
  bver="$(awk '/^name = "tauri-bundler"$/{getline; gsub(/version = |"/,""); print; exit}' "$cli_src/Cargo.lock" 2>/dev/null)"
  [ -n "$bver" ] || { warn "can't tell which Tauri bundler built this CLI ($cli_ver); keeping the stock installer"; return 1; }
  tpl="$(ls "$cargo_home"/registry/src/*/tauri-bundler-"$bver"/src/bundle/windows/nsis/installer.nsi 2>/dev/null | head -1)"
  if [ -z "$tpl" ]; then
    # Fetch exactly that bundler's source (it's on crates.io) to read its template.
    local tmp; tmp="$(mktemp -d)"
    printf '[package]\nname = "nsis-tpl"\nversion = "0.0.0"\nedition = "2021"\n[dependencies]\ntauri-bundler = "=%s"\n' "$bver" > "$tmp/Cargo.toml"
    mkdir -p "$tmp/src" && : > "$tmp/src/lib.rs"
    cargo fetch --quiet --manifest-path "$tmp/Cargo.toml" >/dev/null 2>&1 || true
    rm -rf "$tmp"
    tpl="$(ls "$cargo_home"/registry/src/*/tauri-bundler-"$bver"/src/bundle/windows/nsis/installer.nsi 2>/dev/null | head -1)"
  fi
  [ -n "$tpl" ] || { warn "Tauri bundler $bver template not found; keeping the stock installer"; return 1; }
  sed '/^  ; Upgrading$/{n;s/^\(  \${ElseIf} \$R0 = 1\)$/\1\n    Abort ; ecombites: older version installed, install over it in one step/}' "$tpl" > "$out"
  if ! grep -q 'ecombites: older version installed' "$out"; then
    warn "Tauri bundler $bver changed its installer template; keeping the stock installer (asks to uninstall first)"
    rm -f "$out"; return 1
  fi
  log "One-step upgrade installer (template from Tauri bundler $bver)"
}

# Cloudflare's tunnel program, shipped inside the installers for "Access from anywhere" (off
# until the seller switches it on). Official release from github.com/cloudflare/cloudflared,
# pinned by version and SHA-256 (from the release notes; GitHub's asset digest agrees).
# Checked in the 3-monthly review (CLAUDE.md).
CLOUDFLARED_VERSION="2026.12.0"
CLOUDFLARED_SHA256_LINUX="55a73f40dfac9bee4a3bde83d8e8ff9364ba35816c4921adca949dc4fb9ba3ef"
CLOUDFLARED_SHA256_WINDOWS="d0e5ea55d46d0d28e5b55029f5a960b08751594634eb75e43652aeeb0082bcba"

# fetch_cloudflared linux|windows → prints the path of the checked binary
fetch_cloudflared() {
  local os="$1" asset sum dir="$ROOT/vendor/cloudflared/$CLOUDFLARED_VERSION" f
  case "$os" in
    linux)   asset="cloudflared-linux-amd64";       sum="$CLOUDFLARED_SHA256_LINUX" ;;
    windows) asset="cloudflared-windows-amd64.exe"; sum="$CLOUDFLARED_SHA256_WINDOWS" ;;
  esac
  f="$dir/$asset"
  mkdir -p "$dir"
  if [ ! -f "$f" ] || ! echo "$sum  $f" | sha256sum -c --quiet - >/dev/null 2>&1; then
    log "Downloading cloudflared $CLOUDFLARED_VERSION ($os)" >&2
    curl -fSL --retry 3 -o "$f.part" "https://github.com/cloudflare/cloudflared/releases/download/$CLOUDFLARED_VERSION/$asset" >&2
    echo "$sum  $f.part" | sha256sum -c --quiet - >&2 \
      || { rm -f "$f.part"; die "cloudflared download doesn't match the pinned SHA-256; not using it."; }
    mv "$f.part" "$f"
  fi
  chmod +x "$f"
  echo "$f"
}

# Put the tunnel program where Tauri expects a bundled helper ("externalBin"); it is installed
# next to the app as `ecombites-tunnel` (own name, so it never clashes with a system cloudflared).
stage_tunnel() {
  local os="$1" triple="$2" ext="${3:-}" src dst
  src="$(fetch_cloudflared "$os")"
  dst="$ROOT/desktop/src-tauri/binaries/ecombites-tunnel-$triple$ext"
  mkdir -p "$(dirname "$dst")"
  rm -f "$ROOT"/desktop/src-tauri/binaries/ecombites-tunnel-*
  cp "$src" "$dst" && chmod +x "$dst"
  printf '"externalBin": ["binaries/ecombites-tunnel"]'
}

package_windows() {
  if [[ "$OS" == MINGW* || "$OS" == MSYS* || "$OS" == CYGWIN* ]]; then
    log "On Windows: building natively (NSIS + MSI)"
    ( cd "$ROOT/desktop" && cargo tauri build )
    local out="$DIST/windows"; rm -rf "$out"; mkdir -p "$out"
    cp "$TARGET_DIR"/release/bundle/nsis/*.exe "$out"/ 2>/dev/null || true
    cp "$TARGET_DIR"/release/bundle/msi/*.msi  "$out"/ 2>/dev/null || true
    checksums "$out"; log "Windows installers → $out"; return
  fi
  log "Cross-compiling Windows NSIS installer (cargo-xwin; less-tested path — CI on Windows is the reference build)"
  need makensis   "Install NSIS (Debian/Ubuntu: sudo apt install nsis)"
  need lld        "Install LLD (Debian/Ubuntu: sudo apt install lld llvm)"
  need llvm-rc    "Install LLVM (Debian/Ubuntu: sudo apt install llvm)"
  need cargo-xwin "Install with: cargo install --locked cargo-xwin"
  rustup target add x86_64-pc-windows-msvc >/dev/null
  fetch_openssl_win
  # Use the pre-built OpenSSL (DLL) instead of compiling it; only for the Windows target.
  export X86_64_PC_WINDOWS_MSVC_OPENSSL_NO_VENDOR=1
  export X86_64_PC_WINDOWS_MSVC_OPENSSL_DIR="$ROOT/vendor/openssl-win/x64"
  export X86_64_PC_WINDOWS_MSVC_OPENSSL_STATIC=0
  # Ship the DLLs next to the app (Windows-only Tauri config, merged by `tauri build`).
  local extra="$ROOT/desktop/src-tauri/tauri.windows-cross.conf.json" bundle tpl="$ROOT/target/nsis-installer.nsi"
  bundle="$(printf '"resources": { "%s": "libcrypto-3-x64.dll", "%s": "libssl-3-x64.dll" }' \
    "$ROOT/vendor/openssl-win/x64/bin/libcrypto-3-x64.dll" "$ROOT/vendor/openssl-win/x64/bin/libssl-3-x64.dll")"
  mkdir -p "$ROOT/target"
  if nsis_template "$tpl"; then
    bundle="$bundle, \"windows\": { \"nsis\": { \"template\": \"$tpl\" } }"
  fi
  bundle="$bundle, $(stage_tunnel windows x86_64-pc-windows-msvc .exe)"
  build_conf "$extra" "$bundle"
  with_retries bash -c 'cd "$1/desktop" && cargo tauri build --runner cargo-xwin --target x86_64-pc-windows-msvc --bundles nsis --config "$2"' _ "$ROOT" "$extra"
  local out="$DIST/windows"; rm -rf "$out"; mkdir -p "$out"
  cp "$TARGET_DIR"/x86_64-pc-windows-msvc/release/bundle/nsis/*.exe "$out"/ || die "no installer produced"
  if [ "$SIGNED" = 1 ]; then cp "$TARGET_DIR"/x86_64-pc-windows-msvc/release/bundle/nsis/*.exe.sig "$out"/ || warn "no .sig produced"; fi
  checksums "$out"
  log "Windows installer → $out  (copy to a Windows PC/VM to test; SmartScreen: More info → Run anyway)"
}

package_mac() {
  if [ "$OS" != "Darwin" ]; then
    warn "macOS apps can only be built on a Mac."
    warn "Use GitHub Actions instead: push a tag like 'v0.0.1' (or run the 'release' workflow manually);"
    warn "the macOS .dmg appears in the draft GitHub release."
    return 2
  fi
  log "Building macOS universal app + dmg"
  rustup target add aarch64-apple-darwin x86_64-apple-darwin >/dev/null
  ( cd "$ROOT/desktop" && cargo tauri build --target universal-apple-darwin --bundles app,dmg )
  local out="$DIST/mac"; rm -rf "$out"; mkdir -p "$out"
  cp "$TARGET_DIR"/universal-apple-darwin/release/bundle/dmg/*.dmg "$out"/ || die "no dmg produced"
  checksums "$out"
  log "macOS dmg → $out  (unsigned: right-click → Open, or: xattr -cr "/Applications/ecombites OMS.app")"
}

preflight
setup_signing
case "$TARGET" in
  linux)   package_linux ;;
  windows) package_windows ;;
  mac|macos|darwin) package_mac ;;
  all)
    [ "$OS" = "Linux" ] && package_linux
    package_windows
    package_mac || true
    ;;
  *) die "unknown target '$TARGET' (use: linux | windows | mac | all)" ;;
esac
