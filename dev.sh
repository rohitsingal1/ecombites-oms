#!/usr/bin/env bash
# Run a command in the dev container. Default: just check.   ./dev.sh [command...]
set -euo pipefail
cd "$(dirname "$0")"

export USER_ID=$(id -u) GROUP_ID=$(id -g)
# The owner's updater key lives outside the repo; mounted into the container (see compose file).
export ECOMBITES_KEYS="$HOME/.config/ecombites"
mkdir -p "$ECOMBITES_KEYS" && chmod 700 "$ECOMBITES_KEYS"
if [ $# -eq 0 ]; then set -- just check; fi
sudo -E docker compose run --rm dev "$@"
