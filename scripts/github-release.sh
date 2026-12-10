#!/usr/bin/env bash
# Publish one version on GitHub Releases: installers + SHA256SUMS.txt, notes from CHANGELOG.md.
#
#   scripts/github-release.sh <version> <folder-with-installers>
#   e.g. scripts/github-release.sh 0.2.2 dist
#
# Needs the GitHub CLI (`gh`), logged in. Uses tag v<version>: push it first
# (git tag v<version> && git push --tags); if the tag doesn't exist yet, GitHub creates it on
# the current main branch. Never replaces an existing release (a published version is final).
set -euo pipefail
cd "$(dirname "$0")/.."

v="${1:?usage: $0 <version> <folder>}"
src="${2:?usage: $0 <version> <folder>}"
tag="v$v"

if gh release view "$tag" >/dev/null 2>&1; then
  echo "Release $tag already exists on GitHub; a published version is never replaced." >&2
  exit 1
fi

# Installers for exactly this version (Windows setup, deb, rpm, AppImage).
mapfile -t files < <(find "$src" -type f \( \
    -name "ecombites-oms_${v}_x64-setup.exe" -o -name "ecombites-oms_${v}_amd64.deb" -o \
    -name "ecombites-oms-${v}-1.x86_64.rpm" -o -name "ecombites-oms_${v}_amd64.AppImage" \) | sort)
[ ${#files[@]} -gt 0 ] || { echo "No installers for $v in $src" >&2; exit 1; }

tmp="$(mktemp -d)"; trap 'rm -rf "$tmp"' EXIT
for f in "${files[@]}"; do (cd "$(dirname "$f")" && sha256sum "$(basename "$f")"); done > "$tmp/SHA256SUMS.txt"

# Notes: this version's section of CHANGELOG.md (from "## <v>" to the next "## ").
awk -v v="$v" '$0 ~ "^## "v"( |$)" {on=1; next} on && /^## / {exit} on {print}' CHANGELOG.md > "$tmp/notes.md"
[ -s "$tmp/notes.md" ] || { echo "CHANGELOG.md has no section for $v" >&2; exit 1; }
# The download page reads the release day from "Released <date>" (CHANGELOG heading "## <v> (<date>)").
date="$(grep -m1 -E "^## ${v//./\\.} \([0-9]{4}-[0-9]{2}-[0-9]{2}\)" CHANGELOG.md | grep -oE '[0-9]{4}-[0-9]{2}-[0-9]{2}' || true)"
[ -n "$date" ] && sed -i "1i Released $date." "$tmp/notes.md"
cat >> "$tmp/notes.md" <<'EOF'

---
**Beta.** Keep a backup (Setup → Backup & restore). Windows: if SmartScreen warns, click *More info* → *Run anyway*.
Already installed? Settings → Updates → **Update now**. Problems or ideas: [WhatsApp community](https://chat.whatsapp.com/JXnb4ZMEYtU5R2rZ6OZtVe).
Check your download with `sha256sum -c SHA256SUMS.txt`.
EOF
# PRE_GITHUB=1 for versions built before the code was on GitHub (0.1.0–0.2.1).
if [ -n "${PRE_GITHUB:-}" ]; then
  echo "_Built before the code was published on GitHub: these are the original installers; the attached source is the first published code, not this version's exact source._" >> "$tmp/notes.md"
fi

echo "Publishing $tag with ${#files[@]} installers:"; printf '  %s\n' "${files[@]}"
gh release create "$tag" "${files[@]}" "$tmp/SHA256SUMS.txt" \
  --title "ecombites OMS $v (beta)" --notes-file "$tmp/notes.md" ${RELEASE_EXTRA:-}
echo "Done: $(gh release view "$tag" --json url -q .url)"
