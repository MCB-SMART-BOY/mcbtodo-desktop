#!/usr/bin/env bash
# Read the IPC version from the actual artifact, never a second manifest.
set -euo pipefail
cd "$(dirname "$0")/.."
host=$(rustc -vV | sed -n 's/^host: //p')
expected=$(cargo metadata --locked --format-version 1 --filter-platform "$host" |
  jq -ce -f scripts/sdk-graph.jq)
if (( $# )); then
  info=$("$1" --build-info)
else
  info=$(cargo run --locked --quiet --bin mcbtodo-desktop -- --build-info)
fi
jq -ce --argjson expected "$expected" '
  if {version, sdk, core} == $expected and
     (.workspace_ipc | type == "number" and . > 0 and . <= 65535 and . == floor)
  then .
  else error("linked desktop, SDK or runtime contract does not match Cargo")
  end
' <<< "$info"
