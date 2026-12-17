#!/usr/bin/env bash
# Run the incremental extractor, deepening the shallow clone and retrying on exit 3 or 4.
# The optional third argument is a full-history (treeless) clone for the replay order.
set -euo pipefail

if [ $# -lt 2 ] || [ $# -gt 3 ]; then
  echo "usage: $0 <browser> <dir> [<graph-dir>]" >&2
  exit 2
fi
browser=$1
dir=$2
graph_args=()
if [ $# -eq 3 ]; then
  graph_args=(--graph-repo "$3")
fi
meta=${META_JSON:-data/$browser/meta.json}
bin=${BROWSER_FLAGS_BIN:-target/release/browser-flags}
max_retries=2

last_date=$(jq -er '.last_commit_date' "$meta")
days=21

for attempt in $(seq 0 "$max_retries"); do
  status=0
  "$bin" update --browser "$browser" --repo "$dir" ${graph_args[@]+"${graph_args[@]}"} \
    --data data --ref origin/main || status=$?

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
