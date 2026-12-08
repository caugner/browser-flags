#!/usr/bin/env bash
# Treeless clone of Firefox (commit graph only) for the replay order of flags.json, or update it.
set -euo pipefail

if [ $# -ne 1 ]; then
  echo "usage: $0 <dir>" >&2
  exit 2
fi
dir=$1

if [ -d "$dir" ]; then
  git -C "$dir" fetch -q --filter=tree:0 --no-tags origin +refs/heads/main:refs/heads/main
else
  git clone -q --bare --filter=tree:0 --single-branch --branch main --no-tags \
    https://github.com/mozilla-firefox/firefox.git "$dir"
fi
git -C "$dir" log -1 --format='graph at %H (%cI)' main
