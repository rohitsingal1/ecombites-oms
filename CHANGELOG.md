# Changelog

All versions are **beta**. Dates are release dates (India). Downloads for every version:
[GitHub Releases](https://github.com/rohitsingal1/ecombites-oms/releases) or
[apps.ecombites.com/versions.html](https://apps.ecombites.com/versions.html).

Versions up to 0.2.1 were built before the code was published on GitHub; their release pages
carry the original installers, but the attached source is the first published code.

## 0.3.0 (2026-12-10)

- **Automatic sync.** While the app is unlocked, WooCommerce accounts bring in orders and send
  stock by themselves: every 5 minutes, every 1–2 minutes when orders are coming in, every 15
  minutes when it's quiet. Or choose a fixed time in Settings → Automatic sync.
- **Peak season** switch: check for orders every minute all day.
- Changed stock goes to your channels within about half a minute, without waiting.
- Problems wait longer before trying again (up to 30 minutes); if your shop refuses the keys,
  sync stops for that account and asks you to fix them.
- Closing the window keeps the app syncing in the background (tray icon near the clock:
  Open, Sync now, Pause sync, Quit). Starting the app again opens the running one.
- **Start with the computer** (off by default). The app opens locked; sync starts after you
  type your password.
- "Send stock" switched off on an account is now respected by Sync now as well.
- Sync status in the sidebar ("Synced 2 min ago").
- Login screen and Settings → About link to the seller community on WhatsApp.
- "Beta" shown on the login screen, in the sidebar and in Settings.
- Flipkart: if the connection test is refused, the message explains that a self-access
  application with status **Pending** must be approved by Flipkart first (raise a ticket under
  API GA). The Flipkart setup guide says the same.

## 0.2.1 (2026-12-07)

- Works well on phones (Access from anywhere): bottom bar with Home, Orders, Pack, Inventory
  and a Menu of all sections; no keyboard popping up on touch screens.

## 0.2.0 (2026-12-07)

- Update inside the app: Settings → Updates → Update now (signed installers only).
- Two-step login (authenticator app codes, recovery codes), off by default.
- Windows: installing a new version over an old one is a single step.
- Access from anywhere (optional, needs two-step login): use the app from a phone or another
  computer through a Cloudflare quick tunnel to your own computer.
- Link back to apps.ecombites.com.

## 0.1.0 (2026-12-07)

First public version.

- Orders from all channels: picklists, scan-checked packing, courier/AWB, dispatch.
- Stock from purchases, counts, sales and returns; channel quantity plan per listing.
- WooCommerce: bring in orders and send stock automatically (Sync now).
- Fee rules, money-owed check and claims; returns desk; encrypted backup and restore.
- Notices for broken channel accounts, failed syncs and new versions.
