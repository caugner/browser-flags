#!/usr/bin/env bash
# Shallow blobless clone of Firefox, deep enough to contain the last extracted commit.
set -euo pipefail

if [ $# -ne 1 ]; then
  echo "usage: $0 <dir>" >&2
  exit 2
fi
dir=$1
meta=${META_JSON:-data/firefox/meta.json}

if [ ! -f "$meta" ]; then
  echo "error: $meta not found; check out the data branch into ./data first" >&2
  exit 1
fi

last_date=$(jq -er '.last_commit_date' "$meta")
since=$(date -u -d "$last_date - 21 days" +%Y-%m-%dT%H:%M:%SZ)
echo "last_commit_date=$last_date, shallow-since=$since"

git clone --filter=blob:none --no-checkout --single-branch --branch main --no-tags \
  --shallow-since="$since" https://github.com/mozilla-firefox/firefox.git "$dir"
