#!/usr/bin/env bash
# Exercise the same graph checks as packaging without changing manifests or locks.
set -euo pipefail
cd "$(dirname "$0")/.."
host=$(rustc -vV | sed -n 's/^host: //p')
work=$(mktemp -d)
trap 'rm -rf -- "$work"' EXIT
cargo metadata --locked --format-version 1 --filter-platform "$host" > "$work/graph"
jq -e -f scripts/sdk-graph.jq "$work/graph" >/dev/null
reject() {
  jq -ce "$1" "$work/graph" > "$work/bad"
  if jq -e -f scripts/sdk-graph.jq "$work/bad" > /dev/null 2>"$work/error" ||
     ! grep -Fq -- "$2" "$work/error"; then
    echo "Expected '$2' for graph mutation $1" >&2
    cat "$work/error" >&2
    exit 1
  fi
}
# A patch release of either component can ship without the other.
app='(.packages[] | select(.name == "mcbtodo-desktop") | .version)'
jq -ce "$app |= (split(\".\") | .[2] |= (tonumber + 1 | tostring) | join(\".\"))" "$work/graph" |
  jq -e -f scripts/sdk-graph.jq >/dev/null
for part in 0 1; do
  reject "$app |= (split(\".\") | .[$part] |= (tonumber + 1 | tostring) | join(\".\"))" 'share major and minor'
done
for invalid in 999 -3.5; do
  reject "(.packages[] | select(.name == \"mcbtodo-desktop\") | .metadata.mcbtodo[\"workspace-ipc\"]) = $invalid" 'workspace IPC'
done
sdk='(.packages[] | select(.name == "mcbtodo-client") | .id) as $sdk |'
features="$sdk "'(.resolve.nodes[] | select(.id == $sdk) | .features)'
reject "$features += [\"markdown-local\"]" 'resolved SDK features'
reject "$features += [\"terminal\"]" 'resolved SDK features'
reject "$features -= [\"markdown\"]" 'resolved SDK features'
reject '(.packages[] | select(.name == "mcbtodo-client") | .source) = null' 'crates.io packages'
reject '(.packages[] | select(.name == "mcbtodo-domain") | .version) = "0.0.0"' 'mixed workspace library versions'
reject '(.packages[] | select(.name == "mcbtodo-desktop") | .dependencies[] | select(.name == "mcbtodo-client") | .req) = "*"' 'pin the SDK'
reject '(.packages[] | select(.name == "mcbtodo-desktop") | .dependencies) += [{"name":"mcbtodo-domain"}]' 'only the client SDK'
for package in application storage-sqlite vault local; do
  reject ".packages += [(.packages[] | select(.name == \"mcbtodo-domain\") | .name = \"mcbtodo-$package\")]" 'unexpected first-party'
done
