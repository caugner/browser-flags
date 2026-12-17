#!/usr/bin/env bash
# Commit-only clone of chromium-releases (one commit per stable release), or update it.
set -euo pipefail

if [ $# -ne 1 ]; then
  echo "usage: $0 <dir>" >&2
  exit 2
fi
dir=$1

if [ -d "$dir" ]; then
  git -C "$dir" fetch -q --filter=tree:0 origin +refs/heads/releases:refs/heads/releases
else
  git clone -q --bare --filter=tree:0 --single-branch --branch releases \
    https://github.com/caugner/chromium-releases.git "$dir"
fi
git -C "$dir" log -1 --format='releases at %s (%ad)' --date=short releases
