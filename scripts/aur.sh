#!/usr/bin/env bash
# Render both Arch recipes from the same signed-off Desktop release.
set -euo pipefail
umask 022
export LC_ALL=C
fail() { echo "Desktop AUR: $*" >&2; exit 1; }
(( $# == 2 )) || fail 'usage: scripts/aur.sh RELEASE_ASSETS_DIR NEW_OUTPUT_DIR'
dist=$(realpath -e -- "$1")
out=$(realpath -m -- "$2")
[[ -d $dist && ! -e $out && ! -L $out ]] || fail 'expected an existing input and a new output directory'
cd "$(dirname "$0")/.."
work=$(mktemp -d)
trap 'rm -r -- "$work"' EXIT

digest() { sha256sum "$1" | cut -d' ' -f1; }
verified_hash() {
  local sum
  sum=$(digest "$dist/$1") || return 1
  [[ $(cat "$dist/$1.sha256") == "$sum  $1" ]] || fail "checksum or name mismatch for $1"
  echo "$sum"
}
name=mcbtodo-desktop
version=$(cargo metadata --locked --no-deps --format-version 1 | jq -er '.packages[0].version')
tag=v$version
commit=$(git rev-parse --verify "refs/tags/$tag^{commit}")
source="$name-$version-source.tar.gz"
src_hash=$(verified_hash "$source")
git archive --format=tar --prefix="$name-$version/" "$commit" > "$work/source.tar"
gzip -dc "$dist/$source" | cmp - "$work/source.tar" || fail "source does not match $tag"
tar -xf "$work/source.tar" -C "$work"
src="$work/$name-$version"
host=$(rustc -vV | sed -n 's/^host: //p')
expected=$(cargo metadata --locked --manifest-path "$src/Cargo.toml" --format-version 1 --filter-platform "$host" |
  jq -ce -f scripts/sdk-graph.jq)
jq -e --arg v "$version" '.version == $v and all(.[]; test("^[0-9]+[.][0-9]+[.][0-9]+$"))' \
  <<< "$expected" >/dev/null || fail 'invalid release versions'
core=$(jq -r .core <<< "$expected")

# Read ELF headers and recorded hashes without executing downloaded programs.
declare -A hashes
contract=
for cpu in x86_64 aarch64; do
  file="$name-linux-$cpu.tar.gz"
  record="provenance-desktop-linux-$cpu.json"
  verified_hash "$record" >/dev/null
  hashes[$cpu]=$(verified_hash "$file")
  tar -xOzf "$dist/$file" "usr/bin/$name" > "$work/bin"
  machine=AArch64
  if [[ $cpu == x86_64 ]]; then machine='Advanced Micro Devices X86-64'; fi
  [[ $(readelf -h "$work/bin" | awk -F ': *' '/Machine:/{print $2}') == "$machine" ]] ||
    fail "wrong architecture for $file"
  tar -xOzf "$dist/$file" "usr/share/doc/$name/requires.json" > "$work/req"
  current=$(jq -sce --argjson expected "$expected" --arg commit "$commit" --arg tag "$tag" \
    --arg cpu "$cpu" --arg source "$source" --arg src "$src_hash" --arg file "$file" \
    --arg hash "${hashes[$cpu]}" --arg bin "$(digest "$work/bin")" --slurpfile req "$work/req" '
    if length == 1 and (.[0] |
      .repository == "MCB-SMART-BOY/mcbtodo-desktop" and .commit == $commit and .tag == $tag and
      .platform == ("linux-" + $cpu) and .profile == "release" and
      .asset_sha256[$source] == $src and .asset_sha256[$file] == $hash and
      .binary_sha256 == {"mcbtodo-desktop": $bin} and
      .sdk == $expected.sdk and .core == $expected.core and
      (.workspace_ipc | type == "number" and . > 0 and . <= 65535 and . == floor) and
      $req == [{mcbtodo: ("=" + .core), workspace_ipc}])
    then $expected + {workspace_ipc: .[0].workspace_ipc}
    else error("invalid desktop provenance for " + $cpu) end' "$dist/$record")
  [[ -z $contract || $contract == "$current" ]] || fail 'runtime contract differs by architecture'
  contract=$current
done

for suffix in '' -bin; do
  recipe="$work/$name$suffix"
  mkdir "$recipe"
  sed -e "s/@VERSION@/$version/g" -e "s/@CORE@/$core/g" -e "s/@CONTRACT@/$contract/g" \
      -e "s/@SOURCE_SHA256@/$src_hash/g" -e "s/@X86_64_SHA256@/${hashes[x86_64]}/g" \
      -e "s/@AARCH64_SHA256@/${hashes[aarch64]}/g" \
      "distro/aur$suffix/PKGBUILD.in" > "$recipe/PKGBUILD"
  (
    cd "$recipe"
    bash -n PKGBUILD
    makepkg --printsrcinfo > .SRCINFO
    grep -Fxq "pkgname = $name$suffix" .SRCINFO
    grep -Fxq $'\tdepends = mcbtodo='"$core" .SRCINFO
    if grep -Eq '@[A-Z0-9_]+@|= SKIP' PKGBUILD; then fail 'unresolved release pins'; fi
  )
done
mkdir "$out"
mv "$work/$name" "$work/$name-bin" "$out/"
