# Changelog

All versions are **beta**. Dates are release dates (India). Downloads for every version:
[GitHub Releases](https://github.com/rohitsingal1/ecombites-oms/releases) or
[apps.ecombites.com/versions.html](https://apps.ecombites.com/versions.html).

Versions up to 0.2.1 were built before the code was published on GitHub; their release pages
carry the original installers, but the attached source is the first published code.

## 0.2.2 (not released yet)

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
