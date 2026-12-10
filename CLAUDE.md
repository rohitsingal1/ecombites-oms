# CLAUDE.md — ecombites OMS

A local-first, multi-channel OMS and reconciliation desktop app for Indian sellers: Amazon,
Flipkart, Meesho, Myntra, AJIO, JioMart, Shopify, WooCommerce, or any other channel by file.
Tauri 2 + Rust + Svelte 5. Part of the ecombites family of apps (identifier `com.ecombites.oms`).

## Golden rules (never break these)

1. **Money is integer paise (`i64`).** Never `f32`/`f64` for amounts. Display with Indian
   grouping (`₹1,00,000.00`).
2. **Secrets never in plain text**: not in the database, config, logs, crash reports, test
   fixtures or the frontend. They live in the OS keychain or the encrypted vault file, travel as
   `secrecy::SecretString`, and are decrypted only in the backend at the moment of an API call.
   The UI receives masked hints only (`••••abcd`); it can replace a secret but never read it.
3. **Access tokens live in memory only** and are dropped on lock.
4. **Data is encrypted at rest** (SQLCipher, key from Argon2id-wrapped master key). Only
   well-known crypto crates (RustCrypto, SQLCipher); never hand-rolled crypto.
5. **No secret in logs.** All logging goes through `core::logging` (redacting writer). Every new
   secret source must call `logging::register_secret`. The leak tests must keep passing.
6. **The UI never touches the database or network.** Every action is a Tauri command over
   `crates/app`.
7. **Multi-channel by design.** Channels are data in `core::channels` (keys, settings,
   fulfilment options, setup guide, official links). Every seller uses **their own** API keys
   on every channel; there is no shared ecombites app and we never ask for a seller-panel
   password. Every channel with an API must ship a detailed step-by-step guide to set up the
   seller's own access, written in our words from the channel's official docs, linking to them.
8. **One common ledger.** Every source (API or file upload, any marketplace) is converted to the
   same ledger rows, each linked back to its raw source row. Reconciliation is written once.
9. **Imports are idempotent**: file SHA-256 plus row-level keys; re-importing never duplicates.
10. **Column mappings are data, not code** (versioned mapping files), so a layout change needs
   only a new mapping.
11. **No real seller data in the repo.** Fixtures are anonymised or invented.
12. **No calls to the internet the user didn't ask for**, except the once-a-day update check
    (`core::update`): it sends only a random install id, the app version and the OS to
    apps.ecombites.com/check, so the owner can count copies in use. Nothing else is sent, ever.
    It is explained on first run and can be switched off in Settings. No other telemetry. Only
    the marketplace APIs, with the seller's own keys. The in-app update (`desktop/src-tauri/src/
    security.rs`) downloads only when the seller presses **Update now**, and installs only
    installers signed with the owner's updater key (public key in `tauri.conf.json`).
    **Access from anywhere** (`crates/web`, `desktop/src-tauri/src/web.rs`) is off by default;
    only the seller switches it on, and only with two-step login on. Then a server on
    127.0.0.1 serves the same screens and the bundled `cloudflared` (as `ecombites-tunnel`)
    opens a Cloudflare quick tunnel (`https://….trycloudflare.com`, new address each start).
    Browser login = password + code every time; desktop-only actions are refused
    (`commands::DESKTOP_ONLY`). A test fails if a desktop command isn't answered for browsers.
    **Automatic sync** (`core::autosync` timing, `crates/app/src/autosync.rs` loop, driven every
    5 s by `desktop/src-tauri/src/background.rs`) calls only the channel APIs, with the seller's
    keys, for accounts with "bring in orders"/"send stock" on, and only while unlocked (data is
    encrypted; no auto-unlock). Never faster than `autosync::channel_floor_secs`: add each
    channel's official rate limit there when its sync is built.
13. **Cross-platform always.** No hard-coded paths or separators; app data via Tauri's path API.
14. **No competitor data, anywhere in any repo.** No competitor names, screenshots, wording,
    layouts, notes, configs or data in code, comments, tests, fixtures, docs, commit messages,
    issues or release notes, in this repo or any other (site, backups shared online, gists).
    Notes from looking at other products stay outside every repo, in
    `~/projects/ecombites-private/` (never pushed). Write our own features in our own words.
    Before every push, search the changes for competitor names and remove any hit.

## Commands

| Task | Command |
|---|---|
| Format / lint / test / UI type-check | `just check` |
| Crate tests without webkit | `just test-crates` |
| Desktop app in dev mode | `just dev` |
| Unsigned Linux packages | `just package linux` |
| Unsigned Windows installer (cross-built) | `just package windows` |
| Same inside Docker | `./dev.sh just check`, `./dev.sh just package linux` |
| Regenerate icons from `icons/icon-source.png` | `just icons` |
| Look at the UI in a browser with fake data (never shipped) | `cd desktop/ui && npm run preview-ui` (opens `/preview/`) |

## UI rules

- Keyboard-first: every action reachable without a mouse. Enter = next/choose, Esc = back
  (asks before discarding), Ctrl+S = save, `/` = filter lists, single-key shortcuts shown on screen.
- Plain language for sellers, not accountants. Errors say what to do next.
- Works at 1366×768, light and dark themes.
- Typed amounts, percentages, weights, sizes and dates go to Rust as text and are parsed in
  `core::forms` (no floats, plain-language errors naming the field). Screens with a list and
  an add form use separate modes, so typing never triggers list shortcuts.
- Link to each channel's official pages; don't copy their text.
- Layout: dark sidebar (`screens/Home.svelte`) with Alt+letter for every section, F2 quick find
  (order id / AWB / invoice / return id, works with barcode scanners), page header + cards +
  tables from `app.css` (ExportMate-like look, own design). Lists of records use
  `lib/DataTable.svelte` (↑↓ PgUp/PgDn, Enter open, Space select, `/` filter); short menus use
  `lib/Menu.svelte`. New fake-data handlers for the preview go in `desktop/ui/preview/mock.ts`.

## Milestones

1. Discovery ✔
2. Skeleton: app password, encrypted DB, profiles + credentials, setup guide, test connection ✔
2b. Multi-channel core ✔: channel registry + per-channel guides, channel accounts, catalogue and
    listing mapping, GST slabs, fee rules + expected-fee engine, common ledger, reconciliation
    problems + claims, setup checklist; connection tests for Amazon, Flipkart, Shopify, WooCommerce
3. File import: Amazon, Flipkart and Meesho reports (then the rest) into the ledger, with dedupe;
   screens for catalogue, fee rules, problems and claims; encrypted profile backup/restore.
   **On hold:** the owner has no seller access to Amazon India, Flipkart or Meesho, so there are
   no real report layouts to build importers against. Don't guess column layouts from memory or
   the web. Resume when anonymised sample files arrive (e.g. from the seller community).
   Work that doesn't need real files can go ahead: catalogue, fee-rules, problems and claims
   screens ✔; encrypted backup/restore ✔.
3b. Operations ✔: order stages for seller-shipped orders (new → picklist → packed → courier/AWB →
    dispatched; `orders.status` stays the channel's own status), typed-in orders, picklists with
    combos split into parts, scan-checked packing, stock as a movement ledger (counts, purchases,
    transfers, write-offs, sales on dispatch, returns), blocked/buffer/available, low-stock
    warnings, channel quantity plan per listing (full / split / manual / off), returns desk
    (receive good/damaged, lost, missing → claims), dashboard. Sending quantities to channels
    automatically waits for API sync (milestone 5); until then the seller copies them.
4. Reconciliation rules + case tracker + dashboard (dashboard ✔)
5. API sync (Amazon SP-API, Flipkart, Shopify, WooCommerce) feeding the same ledger
6. Tally export (XML file + direct push)
7. Seller-shipped orders: Easy Ship / self-ship returns, inventory sync across channels

## Channel API status

**Review every 3 months.** Channel APIs, scopes, token rules, console menus and API versions
change. Every quarter, re-check each channel's official connection docs against the setup guide
steps, help links, credential formats, scopes and API version constants (e.g.
`SHOPIFY_API_VERSION`) in `core::channels` and `crates/channels`, and update them. Record the
date below.

Also check `cloudflared` (`CLOUDFLARED_VERSION` and its two SHA-256 values in
`scripts/package.sh`) and move to the latest release. Also check the pre-built OpenSSL used for the Windows build (`OPENSSL_WIN_VERSION` and
`OPENSSL_WIN_SHA256` in `scripts/package.sh`, FireDaemon 3.5 LTS) and move to the latest security
release; sooner if OpenSSL announces a high-severity fix.

- Last reviewed: 2026-12-06 · Next review due: 2027-03-06

| Channel | API | Notes |
|---|---|---|
| Amazon India | Seller's own private SP-API app | Connection test done; sync in milestone 5 |
| Flipkart | Seller's own self-access application | Connection test done; never share self-access keys with third parties (Flipkart rule) |
| Shopify | Seller's own Dev Dashboard app (client credentials) | Connection test done |
| WooCommerce | Seller's own REST API key (Read/Write) over https | Connection test; automatic sync (and **Sync now**) reads orders since the last run and sends changed stock (`crates/channels/src/woo.rs`, `crates/app/src/sync.rs`) |
| Meesho | No seller API | Files only |
| Myntra, AJIO, JioMart | Not offered to individual sellers: API access is set up per partner app (aggregators/integrators) | Files only for now. Add API support only if the seller community helps us get access and docs; then add a self-setup guide like the others |

## Automatic sync and running in the background

- Timing is pure logic in `core::autosync::next_delay_secs` (Auto: 1 min if ≥3 fresh orders,
  2 min if ≥1, 15 min if none for an hour, else 5; Peak = 1 min; failures back off 1/2/5/15/30;
  never below the channel floor). Changed stock (`push_plan` lines changed and not failed) is
  sent `STOCK_SETTLE_SECS` after it's noticed. One sync at a time (`AutoSync::running`).
- Refused keys mark the account broken (`profiles::mark_broken`) and drop it from automatic
  sync until a connection test succeeds.
- Lock = full lock (keys dropped, sync stops). Closing the window hides to the tray
  (`hide_window`, false if no tray → quit as before). Start with the computer =
  `tauri-plugin-autostart`, off by default; a second start shows the running app
  (`tauri-plugin-single-instance`). Pause is in memory only (until quit).
- To add a channel to automatic sync: `autosync::supported`, its floor, and its arm in
  `App::sync_feeds` (orders feed + stock feed, honouring `Feeds`).

## Data rules for operations

- Stock is never stored as a number: it is the sum of `stock_moves`. Automatic moves carry a
  `row_key` so repeating an action never moves stock twice.
- Only orders seen **open** and later dispatched move stock. Orders first seen already shipped
  are history (`stage = done`) and don't; channel-fulfilled (FBA etc.) orders never do.
- Combos have no stock of their own; sales, returns and picklists use their parts.
- Nested writes use `db::atomic` (SAVEPOINT), never `unchecked_transaction` inside another one.

## GitHub

- Public repo: https://github.com/rohitsingal1/ecombites-oms (owner's `gh` login). Push **only this
  project**; never push the download site (`~/projects/ecombites-site`), private notes or anything
  else. Commit or push only when the owner asks.
- Download page: `docs/index.html` on GitHub Pages (https://rohitsingal1.github.io/ecombites-oms/),
  lists GitHub Releases automatically. Releases: `scripts/github-release.sh <version> ~/projects/ecombites-site/site/downloads/oms/<version>`
  (see MAINTAINING.md). Versions 0.1.0–0.2.1 predate the repo (their installers were uploaded
  to releases tagged on the first commit).
- No LICENSE file yet (owner's decision): all rights reserved until the owner picks one.
- Seller community: WhatsApp, https://chat.whatsapp.com/JXnb4ZMEYtU5R2rZ6OZtVe (`core::update::COMMUNITY_URL`,
  shown on the login screen and in Settings → About). The app shows **beta** (login, sidebar,
  Settings) until the owner says otherwise.

## Don'ts

- Don't add a LICENSE, create another remote repo, commit or push unless the user asks.
- Don't ask users for AWS keys (SP-API doesn't need them).
- Don't weaken a security rule to make a test pass; fix the code.

## Releases and in-app updates

- Owner's updater key: `~/.config/ecombites/oms-updater.key` (made once by
  `./dev.sh scripts/updater-key.sh`; mounted into Docker by `dev.sh`). Never in the repo; if
  lost, installed copies can't self-update. Builds without it still work (no self-update).
- `just package linux|windows` signs when the key exists (`.sig` files in `dist/`); the site's
  `publish-oms.sh` writes `site/oms/latest.json` from them (keys `{os}-{arch}-{installer}`).
- Windows: `scripts/package.sh` patches the same Tauri bundler's stock NSIS template so a
  manual upgrade installs over the old version in one step (no separate uninstall wizard).
- Two-step login (`core::twofa`, off by default): TOTP seed sealed with a workspace subkey,
  codes single-use, 8 hashed recovery codes, 5 wrong codes → password again.

## Next session (to do, in order)

1. ✔ WooCommerce sync (Sync now in Channel stock, whole-sync test, guide asks for Read/Write).
2. ✔ Less text: one-line page descriptions, quieter shortcut bar. Keep new screens the same way.
3. ✔ Toggles: `lib/Toggle.svelte` replaces settings checkboxes (table row selection keeps checkboxes).
4. ✔ Public download page: `~/projects/ecombites-site` (static site + `releases.json` version list,
   Docker on 127.0.0.1:8085, owner proxies apps.ecombites.com; never touch the owner's nginx).
   When an OMS build is ready, add it to `site/releases.json` and `site/downloads/`.
5. ✔ GitHub: public repo, README (Docker + native build), download page, CHANGELOG, MAINTAINING.
6. ✔ Automatic sync (0.3.0): background loop, adaptive timing, peak season, quick stock send,
   tray, start with the computer. Next: Shopify sync, then Amazon/Flipkart (each adds its
   official rate limit to `autosync::channel_floor_secs`).
7. **macOS build (later, owner skipped it for now):** follow MAINTAINING.md → "macOS (later)":
   cloudflared for macOS in `scripts/package.sh`, GitHub Actions macOS job (template
   `scripts/ci/release.yml`, copy to `.github/workflows/`) signed via repo secrets the owner adds, `darwin-*` entries in
   `latest.json`, unsigned-app note on the download page.
