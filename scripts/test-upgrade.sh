#!/usr/bin/env bash
# Run with sudo on a disposable CI runner, or inside unshare --user --map-root-user.
set -euo pipefail
umask 022
export LC_ALL=C
if (( $# != 3 || EUID != 0 )); then
  echo 'usage: unshare --user --map-root-user scripts/test-upgrade.sh CORE_DIR DESKTOP_DIR NEXT_DESKTOP_BINARY' >&2
  exit 1
fi
scripts=$(dirname "$(realpath "$0")")
core_dir=$(realpath -e "$1")
desktop_dir=$(realpath -e "$2")
next=$(realpath -e "$3")
work=$(mktemp -d)
trap 'rm -rf -- "$work"' EXIT
cd "$work"
export HOME="$work/home" XDG_CONFIG_HOME="$work/config" XDG_CACHE_HOME="$work/cache"
mkdir "$HOME" "$XDG_CONFIG_HOME" "$XDG_CACHE_HOME" upgrade
arch=$(uname -m)
debarch=$(dpkg --print-architecture)
core=$(dpkg-deb -f "$core_dir"/mcbtodo_*-1_"$debarch".deb Version)
first=$(dpkg-deb -f "$desktop_dir"/mcbtodo-desktop_*-1_"$debarch".deb Version)
last=$("$next" --build-info | jq -er .version)-1
dpkg --compare-versions "$last" gt "$first"
bin=usr/bin/mcbtodo-desktop
service=usr/lib/systemd/user/mcbtodo-daemon.service
entry=usr/share/applications/mcbtodo.desktop
icon=usr/share/icons/hicolor/scalable/apps/mcbtodo.svg
requires=usr/share/doc/mcbtodo-desktop/requires.json

# Rebuild both formats with a newer desktop binary linked to the same SDK.
dpkg-deb -x "$desktop_dir/mcbtodo-desktop_${first}_$debarch.deb" stage
rm stage/usr/share/doc/mcbtodo-desktop/copyright
install -m755 "$next" "stage/$bin"
"$scripts/system-packages.sh" stage upgrade
unset DPKG_ADMINDIR

# Private package databases contain no distro libraries. Model only the external
# runtime and an incompatible virtual core. Keep dependency resolution enabled.
mkdir -p host/DEBIAN
cat > host/DEBIAN/control <<CONTROL
Package: fixture-host
Version: 1
Architecture: $debarch
Maintainer: CI <ci@example.com>
Description: External runtime fixture
Provides: mcbtodo (= 0.0.0-1), $(for f in "$core_dir"/mcbtodo_*_"$debarch".deb "$desktop_dir"/mcbtodo-desktop_*_"$debarch".deb upgrade/*.deb; do
  dpkg-deb -f "$f" Depends
done | tr ',' '\n' | awk '$1 ~ /^(lib|fonts-)/ {print $1 " (= 100.0)"}' | sort -u | paste -sd,)
CONTROL
dpkg-deb --build host host.deb
cat > host.spec <<SPEC
Name: fixture-host
Version: 1
Release: 1
Summary: External runtime fixture
License: Apache-2.0
Provides: mcbtodo = 0.0.0-1
$(rpm --dbpath "$work/db" -qpR "$core_dir"/mcbtodo-[0-9]*."$arch".rpm "$desktop_dir"/mcbtodo-desktop-*."$arch".rpm upgrade/*.rpm |
  awk '/^(lib|ld-|rtld\(|font\()/ {print "Provides: " $0}' | sort -u)
%description
External runtime fixture
%files
SPEC
rpmbuild --quiet --define "_topdir $work" --define "_dbpath $work/db" -bb host.spec

exercise() (
  local format=$1
  local root="$work/$format"
  mkdir -p "$root"/{var/lib,usr,home,run}
  cd "$root"
  export HOME="$root/home" XDG_RUNTIME_DIR="$root/run"
  chmod 700 "$XDG_RUNTIME_DIR"
  if [[ $format == deb ]]; then
    local runtime="$core_dir/mcbtodo_${core}_$debarch.deb"
    local desktop="$desktop_dir/mcbtodo-desktop_${first}_$debarch.deb"
    local fixture="$work/host.deb"
    # Minimal Ubuntu images omit documentation by default, including requires.json.
    local cmd=(dpkg --root="$root" --no-triggers '--path-include=/usr/share/doc/mcbtodo-desktop/*')
    add() { "${cmd[@]}" --install "$@"; }
    remove() { "${cmd[@]}" --purge "$@"; }
  else
    local runtime="$core_dir/mcbtodo-$core.$arch.rpm"
    local desktop="$desktop_dir/mcbtodo-desktop-$first.$arch.rpm"
    local fixture="$work/RPMS/$arch/fixture-host-1-1.$arch.rpm"
    local cmd=(rpm --root "$root" --dbpath /var/lib/rpm --nosignature --noscripts --notriggers)
    add() { "${cmd[@]}" --upgrade --replacepkgs "$@"; }
    remove() { "${cmd[@]}" --erase "$@"; }
  fi
  reject() {
    if "$@" > refusal 2>&1; then echo "unexpected success: $*" >&2; exit 1; fi
    grep -F -e "mcbtodo (= $core)" -e "mcbtodo = $core" refusal
  }
  verify_core() {
    sha256sum -c manifest
    usr/bin/mcbtodo --vault "$HOME/vault" workspace head > current
    cmp initial current
  }
  verify_desktop() {
    "$bin" --version | grep -Fx "mcbtodo-desktop ${1%-1}"
    desktop-file-validate "$entry"
    test -s "$icon"
    "$bin" --build-info | jq -e --arg core "${core%-1}" --slurpfile req "$requires" \
      '.core == $core and $req == [{mcbtodo: ("="+$core), workspace_ipc}]'
    verify_core
  }
  for state in missing incompatible; do
    if [[ $state == incompatible ]]; then add "$fixture"; fi
    reject add "$desktop"
    # dpkg unpacks before it checks Depends during configuration.
    if [[ $format == deb ]]; then remove mcbtodo-desktop; fi
  done
  add "$runtime"
  test ! -e "$bin"
  test ! -e "$entry"
  test ! -e "$icon"
  usr/bin/mcbtodo --version | grep -Fx "mcbtodo ${core%-1}"
  grep -Fx 'ExecStart=/usr/bin/mcbtodo serve' "$service"
  sha256sum usr/bin/mcbtodo "$service" > manifest
  usr/bin/mcbtodo --vault "$HOME/vault" workspace init Regression >/dev/null
  usr/bin/mcbtodo --vault "$HOME/vault" workspace head > initial
  add "$desktop"
  verify_desktop "$first"
  reject remove mcbtodo
  add "$work"/upgrade/*."$format"
  verify_desktop "$last"
  remove mcbtodo-desktop
  for path in "$bin" "$entry" "$icon" "$requires" usr/share/licenses/mcbtodo-desktop/LICENSE; do
    test ! -e "$path"
  done
  verify_core
  add "$work"/upgrade/*."$format"
  verify_desktop "$last"
  remove mcbtodo-desktop
  remove mcbtodo
  test ! -e usr/bin/mcbtodo
  test ! -e "$service"
  test -d "$HOME/vault"
  echo "$format desktop upgrade $first -> $last passed with core $core"
)
exercise deb
exercise rpm
