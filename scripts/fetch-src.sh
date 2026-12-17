#!/usr/bin/env bash
# Shallow blobless clone of a browser's source, deep enough to contain the last extracted commit.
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
meta=${META_JSON:-data/$browser/meta.json}

if [ ! -f "$meta" ]; then
  echo "error: $meta not found; check out the data branch into ./data first" >&2
  exit 1
fi

last_date=$(jq -er '.last_commit_date' "$meta")
since=$(date -u -d "$last_date - 21 days" +%Y-%m-%dT%H:%M:%SZ)
echo "last_commit_date=$last_date, shallow-since=$since"

git clone --filter=blob:none --no-checkout --single-branch --branch main --no-tags \
  --shallow-since="$since" "$url" "$dir"
