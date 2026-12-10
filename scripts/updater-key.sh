#!/usr/bin/env bash
# Make the owner's updater key (once) and put its public half into tauri.conf.json.
#
#   ./dev.sh scripts/updater-key.sh      # in Docker (key lands in ~/.config/ecombites on the host)
#   scripts/updater-key.sh               # natively
#
# Every installer is signed with this key; installed apps only accept updates signed by it.
# KEEP THE PRIVATE KEY AND ITS PASSWORD SAFE AND BACKED UP (e.g. password manager + offline copy).
# If it is lost, installed copies can't update themselves any more: sellers would have to
# download the next version by hand once. It is never put in the repo.
set -euo pipefail

ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
KEY="${UPDATER_KEY:-$HOME/.config/ecombites/oms-updater.key}"
CONF="$ROOT/desktop/src-tauri/tauri.conf.json"

if [ -f "$KEY" ]; then
  echo "An updater key already exists at $KEY; not replacing it (that would break updates)."
else
  mkdir -p "$(dirname "$KEY")" && chmod 700 "$(dirname "$KEY")"
  echo "Choose a password for the updater key (you'll type it for every release build)."
  cargo tauri signer generate -w "$KEY"
  chmod 600 "$KEY"
fi

[ -f "$KEY.pub" ] || { echo "error: $KEY.pub not found" >&2; exit 1; }
PUB="$(tr -d '\n\r ' < "$KEY.pub")"
sed -i "s|\"pubkey\": \"[^\"]*\"|\"pubkey\": \"$PUB\"|" "$CONF"
grep -q "\"pubkey\": \"$PUB\"" "$CONF" || { echo "error: could not write the public key into $CONF" >&2; exit 1; }
echo
echo "Public key written to desktop/src-tauri/tauri.conf.json (safe to share)."
echo "Private key: $KEY  ← back it up together with its password."
