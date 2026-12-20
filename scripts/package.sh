#!/usr/bin/env bash
# Build only the sources in the exact desktop release tag, in an empty target.
set -euo pipefail
umask 022
out=$(realpath -m "${1:?usage: scripts/package.sh NEW_OUTPUT_DIRECTORY}")
test ! -e "$out"
cd "$(dirname "$0")/.."
commit=$(git rev-parse HEAD)
test -z "$(git status --porcelain --untracked-files=all)"
version=$(cargo metadata --locked --no-deps --format-version 1 | jq -er '.packages[0].version')
tag="v$version"
test "$(git rev-parse "refs/tags/$tag^{commit}")" = "$commit"
arch=$(uname -m)
case "$arch" in x86_64|aarch64) ;; *) exit 1 ;; esac
test "$(rustc -vV | sed -n 's/^host: //p')" = "$arch-unknown-linux-gnu"
SOURCE_DATE_EPOCH=$(git show -s --format=%ct "$commit")
export SOURCE_DATE_EPOCH
work=$(mktemp -d)
trap 'rm -rf -- "$work"' EXIT
root="mcbtodo-desktop-$version"
source="$root-source.tar.gz"
archive="mcbtodo-desktop-linux-$arch.tar.gz"
record="provenance-desktop-linux-$arch.json"
mkdir "$work/dist"
git archive --format=tar --prefix="$root/" "$commit" | gzip -n > "$work/dist/$source"
tar -C "$work" -xzf "$work/dist/$source"
(
  cd "$work/$root"
  for key in $(compgen -e); do
    case "$key" in
      *RUSTFLAGS|CARGO_PROFILE_RELEASE_*|*RUSTC_WRAPPER|*RUSTC_WORKSPACE_WRAPPER|CARGO_BUILD_TARGET|CARGO_BUILD_BUILD_DIR|CARGO_INCREMENTAL)
        unset "$key" ;;
    esac
  done
  export CARGO_TARGET_DIR="$work/target"
  cargo metadata --locked --format-version 1 --filter-platform "$arch-unknown-linux-gnu" |
    jq -e -f scripts/sdk-graph.jq >/dev/null
  cargo build --locked --release --bin mcbtodo-desktop --message-format=json-render-diagnostics > "$work/messages"
  binary="$CARGO_TARGET_DIR/release/mcbtodo-desktop"
  jq -se --arg bin "$binary" 'any(.[]; .reason=="compiler-artifact" and .target.name=="mcbtodo-desktop" and
      .executable==$bin and .profile.opt_level=="3" and .profile.test==false and .profile.debug_assertions==false and .fresh==false)' "$work/messages"
  test "$("$binary" --version)" = "mcbtodo-desktop $version"
  contract=$(scripts/check-sdk.sh "$binary")
  usr="$work/stage/usr"
  install -Dm755 "$binary" "$usr/bin/mcbtodo-desktop"
  desktop-file-validate distro/mcbtodo.desktop
  install -Dm644 distro/mcbtodo.desktop "$usr/share/applications/mcbtodo.desktop"
  install -Dm644 distro/mcbtodo.svg "$usr/share/icons/hicolor/scalable/apps/mcbtodo.svg"
  install -Dm644 README.md "$usr/share/doc/mcbtodo-desktop/README.md"
  jq '{mcbtodo: ("=" + .core), workspace_ipc}' <<< "$contract" > "$usr/share/doc/mcbtodo-desktop/requires.json"
  install -Dm644 LICENSE "$usr/share/licenses/mcbtodo-desktop/LICENSE"
  install -Dm644 THIRD-PARTY-NOTICES.md "$usr/share/licenses/mcbtodo-desktop/third-party-notices.md"
  scripts/system-packages.sh "$work/stage" "$work/dist"
  cd "$work/dist"
  tar --sort=name --mtime="@$SOURCE_DATE_EPOCH" --owner=0 --group=0 --numeric-owner -C "$work/stage" -cf - usr | gzip -n > "$archive"
  mkdir "$work/test"
  tar -C "$work/test" -xzf "$archive"
  diff -r "$usr" "$work/test/usr"
  "$work/test/usr/bin/mcbtodo-desktop" --help >/dev/null
  digest() { sha256sum "$1" | cut -d' ' -f1; }
  assets=("$archive" "$source" *.deb *.rpm)
  for name in "${assets[@]}"; do sha256sum "$name" > "$name.sha256"; done
  jq -n --arg commit "$commit" --arg tag "$tag" --arg arch "$arch" --argjson contract "$contract" \
    --arg binary "$(digest "$binary")" --rawfile hashes <(cat ./*.sha256) \
    '{repository:"MCB-SMART-BOY/mcbtodo-desktop",commit:$commit,tag:$tag,platform:("linux-"+$arch),
      profile:"release",sdk:$contract.sdk,core:$contract.core,workspace_ipc:$contract.workspace_ipc,
      binary_sha256:{"mcbtodo-desktop":$binary},
      asset_sha256:($hashes | split("\n") | map(select(length > 0) | split("  ") | {(.[1]):.[0]}) | add)}' > "$record"
  sha256sum "$record" > "$record.sha256"
  sha256sum -c ./*.sha256
)
test "$(git rev-parse HEAD)" = "$commit"
test "$(git rev-parse "refs/tags/$tag^{commit}")" = "$commit"
test -z "$(git status --porcelain --untracked-files=all)"
mkdir "$out"
cp "$work/dist/"* "$out/"
