#!/usr/bin/env bash
# Treeless clone of a browser's source (commit graph only) for the replay order of flags.json,
# or update it.
set -euo pipefail

if [ $# -ne 2 ]; then
  echo "usage: $0 <browser> <dir>" >&2
  exit 2
fi
browser=$1
dir=$2
# shellcheck source=scripts/lib.sh
source "$(dirname "$0")/lib.sh"
url=$(repo_url "$browser")

if [ -d "$dir" ]; then
  git -C "$dir" fetch -q --filter=tree:0 --no-tags origin +refs/heads/main:refs/heads/main
else
  git clone -q --bare --filter=tree:0 --single-branch --branch main --no-tags "$url" "$dir"
fi
git -C "$dir" log -1 --format='graph at %H (%cI)' main
