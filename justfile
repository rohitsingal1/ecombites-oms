# ecombites OMS task runner — works on Linux, macOS and Windows (PowerShell).
# Install just: `cargo install just` (or your package manager). Run `just` to list recipes.

set windows-shell := ["powershell.exe", "-NoLogo", "-NoProfile", "-Command"]

# List all recipes
default:
    @just --list

# ---------- setup ----------

# Install frontend dependencies and show the Rust toolchain
setup:
    rustup show
    npm --prefix desktop/ui ci

# ---------- quality ----------

# Format all Rust code
fmt:
    cargo fmt --all

# Lint (warnings are errors)
lint:
    cargo clippy --workspace --all-targets -- -D warnings

# Run all Rust tests
test:
    cargo test --workspace

# Tests for everything except the desktop shell (no webkit2gtk needed)
test-crates:
    cargo test --workspace --exclude ecombites-oms-desktop

# Type-check the Svelte UI
ui-check:
    npm --prefix desktop/ui run check

# Format check + lint + tests + UI type-check (run before every commit)
check:
    cargo fmt --all -- --check
    cargo clippy --workspace --all-targets -- -D warnings
    cargo test --workspace
    npm --prefix desktop/ui run check

# ---------- run ----------

# Desktop app in dev mode (native; needs a display)
[working-directory: 'desktop']
dev:
    cargo tauri dev

# ---------- packaging (unsigned) ----------

# Build installers natively for the OS you're on (Linux: AppImage/deb/rpm, Windows: nsis/msi, macOS: app/dmg)
[working-directory: 'desktop']
bundle:
    cargo tauri build

# Unsigned packages via script: linux | windows | mac | all  (needs bash: Linux/macOS, or Git Bash on Windows)
package target="linux":
    bash scripts/package.sh {{target}}

# Regenerate all app icons from desktop/src-tauri/icons/icon-source.png (1024x1024)
[working-directory: 'desktop']
icons:
    cargo tauri icon src-tauri/icons/icon-source.png

# ---------- docker ----------

# Build the dev image
docker-build:
    docker compose build dev

# Shell inside the dev container
docker-shell:
    docker compose run --rm dev bash

# Run checks inside Docker
docker-check:
    docker compose run --rm dev just check

# Package inside Docker: linux | windows
docker-package target="linux":
    docker compose run --rm dev just package {{target}}

# Remove build artifacts
clean:
    cargo clean
