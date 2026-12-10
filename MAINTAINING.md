# Maintaining ecombites OMS

For the owner and anyone helping. The rules every change must follow are in [CLAUDE.md](CLAUDE.md).

## Versions

- One version number in three places: `Cargo.toml` (`[workspace.package] version`),
  `desktop/src-tauri/tauri.conf.json` and `desktop/ui/package.json` (+ its lock file).
- `0.x.y` while in beta: bump `y` for fixes and small changes, `x` for new features.
- Every version gets an entry in [CHANGELOG.md](CHANGELOG.md) in plain seller language.
- A published version is never rebuilt or replaced. A fix is a new version.

## Making a release

1. Bump the version (above), update `CHANGELOG.md`, run `./dev.sh` (all checks must pass).
2. Build, signed with the updater key (asks for its password):
   ```bash
   ./dev.sh just package windows
   ./dev.sh just package linux
   ```
3. Publish to apps.ecombites.com and the in-app updater (separate, private project):
   ```bash
   cd ~/projects/ecombites-site && ./publish-oms.sh <version> "One-line notes"
   ```
4. Commit, tag and publish on GitHub (needs the `gh` CLI, logged in):
   ```bash
   git commit -am "Release <version>" && git tag v<version> && git push && git push --tags
   scripts/github-release.sh <version> ~/projects/ecombites-site/site/downloads/oms/<version>
   ```
   (The site folder has the installers under their download names; `dist/` names contain spaces.)
   The release notes come from this version's section in `CHANGELOG.md`; the files are the
   installers in `dist/` plus a `SHA256SUMS.txt`. The [download page](https://rohitsingal1.github.io/ecombites-oms/)
   (`docs/index.html`, GitHub Pages) lists releases automatically.
5. Check: download page, `https://apps.ecombites.com/oms/latest.json`, and an in-app update from
   the previous version.

## Keys and secrets

- **Updater key** `~/.config/ecombites/oms-updater.key` (+ its password): signs every installer.
  Never in the repo or in backups. Keep a private copy; if it's lost, installed copies can't
  update themselves any more. The public half is in `tauri.conf.json`.
- Never commit `.env`, `*.key`, `*.vault`, `*.ecomoms`, `dev-data/`, real seller files or logs
  (`.gitignore` covers them).

## Regular upkeep

**Every 3 months** (dates in CLAUDE.md, "Channel API status"):

- Re-check every channel's official API docs against the setup guides, help links, scopes and
  API versions in `crates/core/src/channels.rs` and `crates/channels`.
- Move `cloudflared` (`CLOUDFLARED_VERSION` + both SHA-256 values) and the Windows OpenSSL
  (`OPENSSL_WIN_VERSION`, `OPENSSL_WIN_SHA256`) in `scripts/package.sh` to the latest release.
  OpenSSL: sooner if a high-severity fix is announced.
- `cargo update` and `npm --prefix desktop/ui update`, then `./dev.sh`, and release if anything
  security-related changed.

## Backups

`./backup.sh` writes a code-only archive to `backup/` (no installers, downloaded programs, build
output, keys or logs). The download site has its own `backup.sh`.

## macOS (later)

Not built yet. To add it:

1. Add the macOS `cloudflared` builds to `scripts/package.sh` (pinned version and SHA-256 for
   `darwin-arm64` and `darwin-amd64`) and stage them as
   `desktop/src-tauri/binaries/ecombites-tunnel-{aarch64,x86_64}-apple-darwin`.
2. Copy the template `scripts/ci/release.yml` to `.github/workflows/release.yml` (pushing it needs `gh auth refresh -s workflow`) and turn it into a macOS build that signs
   updates with the `TAURI_SIGNING_PRIVATE_KEY` / `TAURI_SIGNING_PRIVATE_KEY_PASSWORD` repo
   secrets (added by the owner) and attaches the `.dmg` and `.app.tar.gz` (+ `.sig`) to the
   release.
3. Teach `publish-oms.sh` to add `darwin-aarch64` / `darwin-x86_64` to `latest.json`.
4. Without an Apple Developer account the app isn't notarized: first launch needs right-click →
   Open (or `xattr -cr "/Applications/ecombites OMS.app"`). Say so on the download page.

## Community

Support and feedback: [WhatsApp community](https://chat.whatsapp.com/JXnb4ZMEYtU5R2rZ6OZtVe),
exportnook@gmail.com.
