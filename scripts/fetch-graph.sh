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

# Chromium milestones come from the `<milestone>.0.<build>.0` release tags; fetch only new ones.
if [ "$browser" = chromium ]; then
  have=$(mktemp "${TMPDIR:-/tmp}/tags.XXXXXX")
  trap 'rm -f "$have"' EXIT
  git -C "$dir" for-each-ref --format='%(refname)' refs/tags > "$have"
  new=$(git -C "$dir" ls-remote --tags --refs origin |
    awk '$2 ~ /^refs\/tags\/[0-9]+\.0\.[0-9]+\.0$/ {print $2}' |
    { grep -vxFf "$have" || true; })
  if [ -n "$new" ]; then
    while IFS= read -r ref; do echo "+$ref:$ref"; done <<< "$new" |
      git -C "$dir" fetch -q --filter=tree:0 --no-tags --stdin origin
  fi
  echo "$(git -C "$dir" tag -l '*.0.*.0' | wc -l) release tags"
fi
