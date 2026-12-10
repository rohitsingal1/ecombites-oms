#!/usr/bin/env bash
# Code backup: a single .tar.gz you can copy to another machine and keep developing from.
#
#   ./backup.sh            # writes backup/ecombites-oms-YYYYmmdd-HHMMSS.tar.gz (+ .sha256)
#
# Includes source, docs, lockfiles and .git history. Excludes anything rebuildable
# (target/, node_modules/, dist/, dev-data/), downloaded programs that scripts/package.sh
# fetches again and checks by SHA-256 (vendor/, the bundled tunnel), and the backup folder itself.
#
# Restore on another system:
#   tar -xzf ecombites-oms-<stamp>.tar.gz && cd ecombites-oms && ./dev.sh        (Docker)
#   or: just setup && just check                               (native toolchain)
set -euo pipefail
cd "$(dirname "$0")"

stamp="$(date +%Y%m%d-%H%M%S)"
out="backup/ecombites-oms-$stamp.tar.gz"
mkdir -p backup

# Archive from the parent directory so it extracts to a single "ecombites-oms/" folder.
name="$(basename "$PWD")"
tar -C .. -czf "$out" \
  --exclude="$name/backup" \
  --exclude="$name/target" \
  --exclude="$name/dist" \
  --exclude="$name/dev-data" \
  --exclude="$name/desktop/ui/dist" \
  --exclude="$name/desktop/src-tauri/gen" \
  --exclude="$name/desktop/src-tauri/binaries" \
  --exclude="$name/desktop/src-tauri/tauri.build.conf.json" \
  --exclude="$name/desktop/src-tauri/tauri.windows-cross.conf.json" \
  --exclude="$name/vendor" \
  --exclude='*.key' \
  --exclude='node_modules' \
  --exclude='.DS_Store' \
  "$name"

# A backup is only good once it has been read back (CLAUDE.md rule 10).
tar -tzf "$out" >/dev/null || { echo "backup verification FAILED: $out" >&2; exit 1; }
listing="$(tar -tzf "$out")"
for f in Cargo.toml Cargo.lock CLAUDE.md desktop/ui/package-lock.json; do
  grep -qx "$name/$f" <<<"$listing" || { echo "backup is missing $f" >&2; exit 1; }
done

( cd backup && sha256sum "$(basename "$out")" > "$(basename "$out").sha256" )
echo "OK  $out  ($(du -h "$out" | cut -f1)), verified"
echo "Copy both the .tar.gz and .sha256 to the other machine; check with: sha256sum -c <file>.sha256"
