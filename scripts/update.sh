#!/usr/bin/env bash
# Run the incremental extractor, deepening the shallow clone and retrying on exit 3 or 4.
# The optional second argument is a full-history (treeless) clone for the replay order.
set -euo pipefail

if [ $# -lt 1 ] || [ $# -gt 2 ]; then
  echo "usage: $0 <dir> [<graph-dir>]" >&2
  exit 2
fi
dir=$1
graph_args=()
if [ $# -eq 2 ]; then
  graph_args=(--graph-repo "$2")
fi
meta=${META_JSON:-data/firefox/meta.json}
bin=${BROWSER_FLAGS_BIN:-target/release/browser-flags}
max_retries=2

last_date=$(jq -er '.last_commit_date' "$meta")
days=21

for attempt in $(seq 0 "$max_retries"); do
  status=0
  "$bin" update --browser firefox --repo "$dir" ${graph_args[@]+"${graph_args[@]}"} --data data --ref origin/main ||
    status=$?

  case "$status" in
    0) exit 0 ;;
    3 | 4)
      if [ "$attempt" -eq "$max_retries" ]; then
        echo "error: extractor still exits $status after $max_retries deepening retries" >&2
        exit "$status"
      fi
      days=$((days * 2))
      since=$(date -u -d "$last_date - $days days" +%Y-%m-%dT%H:%M:%SZ)
      echo "extractor exited $status; deepening to --shallow-since=$since" >&2
      git -C "$dir" fetch --filter=blob:none --no-tags --shallow-since="$since" origin main
      ;;
    *) exit "$status" ;;
  esac
done
