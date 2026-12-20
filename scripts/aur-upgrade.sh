#!/usr/bin/env bash
# Test local packages in a temporary pacman root as an ordinary user.
set -euo pipefail
export LC_ALL=C
if (( $# != 4 || EUID == 0 )); then
  echo 'usage: scripts/aur-upgrade.sh OLD_CORE CORE DESKTOP NEXT_DESKTOP' >&2
  exit 1
fi
old=$(realpath -e -- "$1")
core=$(realpath -e -- "$2")
first=$(realpath -e -- "$3")
next=$(realpath -e -- "$4")
read -r runtime version < <(pacman -Qp "$core")
read -r desktop before < <(pacman -Qp "$first")
read -r newer after < <(pacman -Qp "$next")
read -r previous from < <(pacman -Qp "$old")
[[ $runtime == mcbtodo || $runtime == mcbtodo-bin ]]
[[ $desktop == mcbtodo-desktop || $desktop == mcbtodo-desktop-bin ]]
[[ $runtime == "$previous" && $(vercmp "$version" "$from") == 1 ]]
[[ $desktop == "$newer" && $(vercmp "$after" "$before") == 1 ]]

work=$(mktemp -d)
trap 'rm -r -- "$work"' EXIT
root="$work/root"
export HOME="$work/home"
mkdir -p "$HOME" "$root/var/lib/pacman" "$root/var/cache/pacman/pkg"
# Use a private copy of real runtime library metadata. Exclude host installations.
tar -C /var/lib/pacman --exclude='local/mcbtodo-*' -cf - local |
  tar -C "$root/var/lib/pacman" -xf -
printf '[options]\nArchitecture = auto\nLocalFileSigLevel = Never\n' > "$work/pacman.conf"
transaction() {
  fakeroot -- pacman --root "$root" --dbpath "$root/var/lib/pacman" --logfile "$work/log" \
    --config "$work/pacman.conf" --noconfirm --noscriptlet "$@"
}
reject() {
  if transaction "$@" >"$work/rejected" 2>&1 || ! grep -Fq 'mcbtodo=' "$work/rejected"; then
    cat "$work/rejected" >&2
    exit 1
  fi
}
cd "$root"
bin=usr/bin/mcbtodo-desktop
entry=usr/share/applications/mcbtodo.desktop
icon=usr/share/icons/hicolor/scalable/apps/mcbtodo.svg
service=usr/lib/systemd/user/mcbtodo-daemon.service
reject -U "$first"
transaction -U "$old"
reject -U "$first"
transaction -U "$core"
[[ ! -e $bin && ! -e $entry && ! -e $icon ]]
sha256sum usr/bin/mcbtodo "$service" usr/share/doc/mcbtodo/version > "$work/core.sha256"
for package in "$first" "$next"; do
  transaction -U "$package"
  sha256sum --check "$work/core.sha256"
  [[ -f $entry && -f $icon ]]
  "$bin" --build-info | jq -e --arg core "${version%-*}" --arg app "$(pacman -Qp "$package" | cut -d' ' -f2)" \
    --slurpfile req usr/share/doc/mcbtodo-desktop/requires.json \
    '.core == $core and (.version == ($app | split("-")[0])) and $req == [{mcbtodo: ("=" + .core), workspace_ipc}]'
  reject -R "$runtime"
  reject -U "$old"
done
transaction -R "$desktop"
[[ ! -e $bin && ! -e $entry && ! -e $icon && ! -e usr/share/doc/mcbtodo-desktop ]]
sha256sum --check "$work/core.sha256"
usr/bin/mcbtodo serve --help >/dev/null
transaction -R "$runtime"
[[ ! -e usr/bin/mcbtodo && ! -e $service ]]
