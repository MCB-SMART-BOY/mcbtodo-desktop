#!/usr/bin/env bash
# Emit the release contract only after validating the resolved dependency graph.
set -euo pipefail
cd "$(dirname "$0")/.."
host=$(rustc -vV | sed -n 's/^host: //p')
cargo metadata --locked --format-version 1 --filter-platform "$host" |
  jq -ce '
    "registry+https://github.com/rust-lang/crates.io-index" as $registry |
    .resolve.root as $root |
    (.packages[] | select(.id == $root)) as $app |
    [.packages[] | select(.name == "mcbtodo-client")] as $sdk |
    [$app.dependencies[] | select(.name | startswith("mcbtodo"))] as $direct |
    select(.workspace_members == [$root] and $app.name == "mcbtodo-desktop") |
    select(($direct | length) == 1 and $direct[0].name == "mcbtodo-client") |
    select(($sdk | length) == 1 and $direct[0].req == ("=" + $sdk[0].version)) |
    select(all(.packages[] | select(.id != $root); .source == $registry)) |
    {version: $app.version, sdk: $sdk[0].version, workspace_ipc: $app.metadata.mcbtodo["workspace-ipc"]} |
    select(.workspace_ipc | type == "number")
  '
