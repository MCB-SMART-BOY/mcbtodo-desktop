#!/usr/bin/env bash
# Exercise both PKGBUILD file lists and checks on a native build, before tagging.
set -euo pipefail
binary=$(realpath -e -- "${1:?usage: scripts/aur-test.sh DESKTOP_BINARY}")
cd "$(dirname "$0")/.."
work=$(mktemp -d)
trap 'rm -r -- "$work"' EXIT
contract=$(scripts/check-sdk.sh "$binary")
version=$(jq -r .version <<< "$contract")
core=$(jq -r .core <<< "$contract")
name=mcbtodo-desktop
release="https://github.com/MCB-SMART-BOY/$name/releases/download/v$version"
root="$work/source/$name-$version"
mkdir -p "$root/target/release"
cp -r distro LICENSE README.md THIRD-PARTY-NOTICES.md "$root/"
cp "$binary" "$root/target/release/$name"
printf '%s\n' "$contract" > "$root/target/build-info.json"

# Keep checksum tokens intact. Only scripts/aur.sh may pin release files.
for kind in aur aur-bin; do
  sed -e "s/@VERSION@/$version/g" -e "s/@CORE@/$core/g" -e "s/@CONTRACT@/$contract/g" \
    "distro/$kind/PKGBUILD.in" > "$work/$kind"
done
stage() (
  local kind=$1 srcdir=$2 pkgdir=$3
  source "$work/$kind"
  [[ $pkgver == "$version" && ${arch[*]} == 'x86_64 aarch64' ]]
  printf '%s\n' "${depends[@]}" > "$work/$kind.deps"
  [[ $(grep '^mcbtodo' "$work/$kind.deps") == "mcbtodo=$core" ]]
  for font in noto-fonts noto-fonts-cjk; do grep -Fxq "$font" "$work/$kind.deps"; done
  if [[ $kind == aur ]]; then
    local file="$name-$version-source.tar.gz"
    [[ $pkgname == "$name" && ${source[*]} == "$file::$release/$file" ]]
  else
    [[ $pkgname == "$name-bin" && ${provides[*]} == "$name=$version" && ${conflicts[*]} == "$name" ]]
    for cpu in "${arch[@]}"; do
      local -n files="source_$cpu"
      [[ ${files[*]} == "$name-$version-linux-$cpu.tar.gz::$release/$name-linux-$cpu.tar.gz" ]]
    done
  fi
  (check)
  (package)
)
stage aur "$work/source" "$work/stage"
stage aur-bin "$work/stage" "$work/repacked"
cmp "$work/aur.deps" "$work/aur-bin.deps"
diff -qr "$work/stage" "$work/repacked"
cd "$work/repacked"
diff -u - <(find usr ! -type d | LC_ALL=C sort) <<'FILES'
usr/bin/mcbtodo-desktop
usr/share/applications/mcbtodo.desktop
usr/share/doc/mcbtodo-desktop/README.md
usr/share/doc/mcbtodo-desktop/requires.json
usr/share/icons/hicolor/scalable/apps/mcbtodo.svg
usr/share/licenses/mcbtodo-desktop/LICENSE
usr/share/licenses/mcbtodo-desktop/third-party-notices.md
FILES
desktop-file-validate usr/share/applications/mcbtodo.desktop
cmp "$binary" usr/bin/mcbtodo-desktop
# Reject a prebuilt package with a stale core pin even when the binary is correct.
echo '{}' > usr/share/doc/mcbtodo-desktop/requires.json
srcdir=$PWD
source "$work/aur-bin"
if (check); then
  echo 'PKGBUILD accepted a mismatched runtime requirement' >&2
  exit 1
fi
