#!/usr/bin/env bash
# Fetch in one batch every blob the extractor reads between the last extracted commit and
# origin/main, instead of letting the update fetch them lazily one at a time.
set -euo pipefail

if [ $# -ne 2 ]; then
  echo "usage: $0 <browser> <dir>" >&2
  exit 2
fi
browser=$1
dir=$2
meta=${META_JSON:-data/$browser/meta.json}
bin=${BROWSER_FLAGS_BIN:-target/release/browser-flags}

export GIT_NO_LAZY_FETCH=1
last=$(jq -er '.last_commit' "$meta")
if ! git -C "$dir" cat-file -e "$last^{commit}" 2> /dev/null; then
  # update.sh deepens the clone and fetches the blobs it then needs lazily.
  echo "last commit $last is not in $dir; skipping the prefetch"
  exit 0
fi
paths=()
while IFS= read -r p; do paths+=("$p"); done < <("$bin" paths --browser "$browser")
if [ "${#paths[@]}" -eq 0 ]; then
  echo "error: no paths for $browser" >&2
  exit 1
fi
list=$(mktemp "${TMPDIR:-/tmp}/blobs.XXXXXX")
trap 'rm -f "$list"' EXIT

{
  git -C "$dir" ls-tree -r "$last" -- "${paths[@]}" | awk '{print $3}'
  git -C "$dir" ls-tree -r origin/main -- "${paths[@]}" | awk '{print $3}'
  git -C "$dir" log --format= --raw --no-abbrev --no-renames "$last..origin/main" -- "${paths[@]}" |
    awk '{print $3; print $4}'
} | { grep -v '^0*$' || true; } | sort -u > "$list"

missing() {
  git -C "$dir" cat-file --batch-check < "$list" | awk '$2 == "missing" {print $1}'
}

count=$(missing | wc -l)
echo "$(wc -l < "$list") blobs needed, $count missing"
if [ "$count" -eq 0 ]; then
  exit 0
fi
# Without the noop negotiation the server assumes that commits we have imply their blobs.
missing | xargs -n 1000 git -C "$dir" -c fetch.negotiationAlgorithm=noop fetch -q --no-tags \
  --no-write-fetch-head --recurse-submodules=no --filter=blob:none origin
left=$(missing | wc -l)
if [ "$left" -gt 0 ]; then
  echo "error: $left blobs still missing after the fetch" >&2
  exit 1
fi
