# ecombites OMS (beta)

Free order management for Indian sellers: orders from every channel, picklists, scan-checked
packing, stock, returns, fee checks and claims, in one keyboard-first desktop app.
Amazon, Flipkart, Meesho, Myntra, AJIO, JioMart, Shopify, WooCommerce, or your own website.

- **Your data stays on your computer**, encrypted. There is no ecombites server holding your orders.
- **Your own API keys** on every channel. We never ask for a seller-panel password.
- **Windows and Linux** (macOS later). Optional access from your phone through your own computer.

> **Beta.** It works, but it is still being tested. Keep a backup (Setup → Backup & restore) and
> tell us about problems in the [seller community on WhatsApp](https://chat.whatsapp.com/JXnb4ZMEYtU5R2rZ6OZtVe).

## Download

**[Download page](https://rohitsingal1.github.io/ecombites-oms/)** · all versions on
[GitHub Releases](https://github.com/rohitsingal1/ecombites-oms/releases) · also on
[apps.ecombites.com](https://apps.ecombites.com/)

| System | File | Notes |
|---|---|---|
| Windows 10/11 | `ecombites-oms_<version>_x64-setup.exe` | SmartScreen may warn: *More info* → *Run anyway* |
| Linux (Ubuntu/Debian) | `.deb` | `sudo apt install ./ecombites-oms_<version>_amd64.deb` |
| Linux (Fedora/openSUSE) | `.rpm` | `sudo dnf install ./ecombites-oms-<version>-1.x86_64.rpm` |
| Linux (any) | `.AppImage` | `chmod +x` and run |

Each release has a `SHA256SUMS.txt` to check your download. Once installed, the app updates
itself: Settings → Updates → **Update now** (only installers signed by ecombites are accepted).

Questions, ideas, problems: [WhatsApp community](https://chat.whatsapp.com/JXnb4ZMEYtU5R2rZ6OZtVe)
· exportnook@gmail.com

## Build it yourself

### Option 1: Docker (easiest, Linux host)

Needs only [Docker](https://docs.docker.com/engine/install/). Everything else (Rust, Node.js,
the Windows cross-compiler) is inside the container.

```bash
git clone https://github.com/rohitsingal1/ecombites-oms.git
cd ecombites-oms
./dev.sh                          # build the image, then format check + lint + all tests
./dev.sh just package linux       # → dist/linux/  (.AppImage, .deb, .rpm)
./dev.sh just package windows     # → dist/windows/ (setup .exe, cross-built)
```

`./dev.sh <command>` runs any command in the container. Without `sudo` access to Docker you can
use compose directly:

```bash
export USER_ID=$(id -u) GROUP_ID=$(id -g)
docker compose build dev
docker compose run --rm dev just package linux
```

The Windows build downloads two things and checks each against a pinned SHA-256 before use:
FireDaemon's OpenSSL 3.5 LTS (needed by the encrypted database) and Cloudflare's `cloudflared`
(used only by the optional *Access from anywhere*). Versions and checksums are at the top of
`scripts/package.sh`.

### Option 2: directly on your system

1. Install the system libraries:

   | OS | Install |
   |---|---|
   | Ubuntu/Debian | `sudo apt install libwebkit2gtk-4.1-dev build-essential curl wget file libxdo-dev libssl-dev libayatana-appindicator3-dev librsvg2-dev rpm` |
   | Windows | Microsoft C++ Build Tools ("Desktop development with C++"). WebView2 is built into Windows 10/11 |

2. Install [Rust](https://rustup.rs) (the version in `rust-toolchain.toml` is picked up
   automatically), [Node.js LTS](https://nodejs.org), then:

   ```bash
   cargo install --locked tauri-cli --version "^2"
   cargo install --locked just
   just setup          # UI dependencies
   just dev            # run the app in development mode
   just check          # format, lint, tests, UI type-check
   just package linux  # installers in dist/linux
   ```

The Rust crates also build and test without the desktop libraries:

```bash
cargo test --workspace --exclude ecombites-oms-desktop
```

To look at the screens in a browser with made-up data (nothing real, nothing saved):
`cd desktop/ui && npm run preview-ui`.

Builds you make yourself can't update themselves (only the owner's signed builds can); install
new versions over the old one.

## Where your data lives

| OS | Folder |
|---|---|
| Windows | `%APPDATA%\com.ecombites.oms\` |
| Linux | `~/.local/share/com.ecombites.oms/` |

- `workspace/oms.db`: the encrypted database (SQLCipher, key protected by your app password via Argon2id)
- `workspace/credentials.vault`: channel keys, only if the system keychain isn't available
- `logs/app.log`: secrets are removed before anything is written

## Code layout

```
crates/core      money (integer paise), encryption, database, orders, stock, fees, channel guides
crates/vault     channel keys: system keychain or encrypted vault file
crates/amazon    Amazon SP-API connection (seller's own private app)
crates/channels  Flipkart, Shopify, WooCommerce connections; WooCommerce sync
crates/app       everything the screens call, testable without a window
crates/web       optional Access from anywhere (local server + Cloudflare quick tunnel)
desktop/         Tauri 2 shell (src-tauri) and Svelte 5 screens (ui)
docs/            download page (GitHub Pages) and API notes
```

[CHANGELOG.md](CHANGELOG.md) lists what changed in each version.
[MAINTAINING.md](MAINTAINING.md) explains releases and upkeep.
[CLAUDE.md](CLAUDE.md) holds the rules every change must follow.

## Status

Beta. Working: orders, picklists, packing, stock, returns, fee rules, claims, backups, automatic WooCommerce
sync, connection tests for Amazon, Flipkart and Shopify. Next: Shopify sync, then Amazon and
Flipkart sync, reconciliation and Tally export. File import for marketplace reports waits for
real (anonymised) sample files from sellers; if you can share some, say so in the community.

ecombites OMS is free. Created by Rohit Singal ([ExportNook](https://exportnook.com)).
