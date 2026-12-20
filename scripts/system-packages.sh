#!/usr/bin/env bash
# Package an already verified native desktop payload. No core checkout or binary is used.
set -euo pipefail
umask 022
export LC_ALL=C
fail() { echo "desktop packaging: $*" >&2; exit 1; }
(( $# == 2 )) || fail 'usage: scripts/system-packages.sh STAGED_ROOT OUTPUT_DIR'
stage=$(realpath -e -- "$1")
out=$(realpath -e -- "$2")
[[ -d $stage && -d $out ]] || fail 'expected two directories'
work=$(mktemp -d)
trap 'rm -r -- "$work"' EXIT

arch=$(uname -m)
case $arch in
  aarch64) debarch=arm64; machine=AArch64 ;;
  x86_64)  debarch=amd64; machine='Advanced Micro Devices X86-64' ;;
  *) fail "unsupported architecture $arch" ;;
esac
name=mcbtodo-desktop
bin=usr/bin/$name
doc=usr/share/doc/$name
licenses=usr/share/licenses/$name
entry=usr/share/applications/mcbtodo.desktop
icon=usr/share/icons/hicolor/scalable/apps/mcbtodo.svg
files=("$bin" "$entry" "$icon" "$doc"/{README.md,requires.json} "$licenses"/{LICENSE,third-party-notices.md})

# Verify the full tree before executing the staged binary and after unpacking each format.
check_tree() {
  local root=$1 path mode
  shift
  for path in "${files[@]}" "$@"; do
    mode=644
    if [[ $path == "$bin" ]]; then mode=755; fi
    printf 'f %s %s\0' "$mode" "$path"
    while [[ $path == */* ]]; do
      path=${path%/*}
      printf 'd 755 %s\0' "$path"
    done
  done | sort -zu > "$work/expected"
  find "$root" -mindepth 1 -printf '%y %m %P\0' | sort -z > "$work/actual"
  cmp -s "$work/expected" "$work/actual" || fail "unexpected file, type or mode under $root"
  [[ -z $(find "$root" -type f -links +1 -print -quit) ]] || fail "hard link under $root"
}
check_tree "$stage"
[[ $(readelf -h "$stage/$bin" | awk -F ': *' '/Machine:/{print $2}') == "$machine" ]] ||
  fail "expected native $arch ELF"
desktop-file-validate "$stage/$entry"
awk '
  /^\[/ { section = $0 }
  section == "[Desktop Entry]" { main[$0]++ }
  section == "[Desktop Action Choose]" { choose[$0]++ }
  END {
    exit !(main["Icon=mcbtodo"] && main["Actions=Choose;"] &&
           main["Exec=/usr/bin/mcbtodo-desktop --setup"] && main["TryExec=/usr/bin/mcbtodo-desktop"] &&
           choose["Exec=/usr/bin/mcbtodo-desktop --choose"])
  }
' "$stage/$entry" || fail 'invalid desktop launcher or workspace picker'
info=$("$stage/$bin" --build-info)
jq -se --slurpfile req "$stage/$doc/requires.json" '
  def version: type == "string" and test("^(0|[1-9][0-9]*)([.](0|[1-9][0-9]*)){2}\\z");
  length == 1 and (.[0] |
    (.version | version) and (.core | version) and (.sdk | version) and
    (.workspace_ipc | type == "number" and . > 0 and . <= 65535 and . == floor) and
    $req == [{mcbtodo: ("=" + .core), workspace_ipc}])
' <<< "$info" >/dev/null || fail 'runtime contract does not match the linked SDK'
version=$(jq -r .version <<< "$info")
core=$(jq -r .core <<< "$info")
[[ $("$stage/$bin" --version) == "$name $version" ]] || fail 'mismatched desktop version'
deb="${name}_${version}-1_${debarch}.deb"
rpmfile="$name-$version-1.$arch.rpm"
for file in "$deb" "$rpmfile"; do
  [[ ! -e $out/$file && ! -L $out/$file ]] || fail "refusing to overwrite $file"
done
summary='Desktop client for mcbtodo workspaces'
url=https://github.com/MCB-SMART-BOY/mcbtodo-desktop
cd "$work"
mkdir -p "debian/$name/DEBIAN"
cp -a "$stage/usr" "debian/$name/"
cp "$stage/$licenses/LICENSE" "debian/$name/$doc/copyright"
printf 'Source: %s\n\nPackage: %s\nArchitecture: any\n' "$name" "$name" > debian/control
shared=$(dpkg-shlibdeps -O "debian/$name/$bin")
[[ $shared == shlibs:Depends=*'libc6 (>= '* ]] || fail 'missing Debian libc dependency'
deps="mcbtodo (= $core-1), ${shared#shlibs:Depends=}, libfontconfig1, libwayland-client0, libx11-6, libvulkan1, fonts-noto-core, fonts-noto-cjk"
cat > "debian/$name/DEBIAN/control" <<CONTROL
Package: $name
Version: $version-1
Architecture: $debarch
Section: utils
Priority: optional
Maintainer: MCB-SMART-BOY <2720838051@qq.com>
Homepage: $url
Installed-Size: $(du -sk "debian/$name" | cut -f1)
Depends: $deps
Recommends: mesa-vulkan-drivers | vulkan-icd
Description: $summary
 Includes the graphical client, launcher, icon and documentation.
CONTROL
dpkg-deb --root-owner-group -Zzstd -z8 --build "debian/$name" "$deb"
[[ $(dpkg-deb -f "$deb" Package) == "$name" &&
   $(dpkg-deb -f "$deb" Version) == "$version-1" &&
   $(dpkg-deb -f "$deb" Architecture) == "$debarch" &&
   $(dpkg-deb -f "$deb" Depends) == "$deps" ]] || fail 'wrong DEB metadata'
dpkg-deb -x "$deb" deb-check
check_tree deb-check "$doc/copyright"
diff -qr --no-dereference "debian/$name/usr" deb-check/usr

# Preserve the exact release ELF while still using RPM's automatic ELF dependencies.
cat > desktop.spec <<SPEC
%global debug_package %{nil}
%global _build_id_links none
%global __os_install_post %{nil}
%global _binary_payload w8.zstdio
Name: $name
Version: $version
Release: 1
Summary: $summary
License: Apache-2.0
URL: $url
Requires: mcbtodo = $core-1
Requires: libfontconfig.so.1()(64bit), libwayland-client.so.0()(64bit), libX11.so.6()(64bit), libvulkan.so.1()(64bit)
Requires: font(notosans), font(notosanscjksc)

%description
$summary

%install
mkdir -p "%{buildroot}"
cp -a "%{_topdir}/debian/$name/usr" "%{buildroot}/"
rm "%{buildroot}/$doc/copyright"

%files
%defattr(-,root,root,-)
/$bin
/$entry
/$icon
/$doc
%license /$licenses
SPEC
rpmbuild --define "_topdir $PWD" --define "_dbpath $PWD/rpmdb" -bb desktop.spec
package="RPMS/$arch/$rpmfile"
[[ $(rpm --dbpath "$PWD/rpmdb" -qp --qf '%{NAME} %{VERSION}-%{RELEASE} %{ARCH}' "$package") == "$name $version-1 $arch" ]] ||
  fail 'wrong RPM metadata'
rpm --dbpath "$PWD/rpmdb" -qpR "$package" > requires
grep -Fx "mcbtodo = $core-1" requires >/dev/null || fail 'wrong RPM core dependency'
grep -F 'libc.so.6(GLIBC_' requires >/dev/null || fail 'missing RPM libc dependency'
mkdir rpm-check
rpm2cpio "$package" | (cd rpm-check && cpio -idm --no-absolute-filenames)
check_tree rpm-check
diff -qr --no-dereference "$stage/usr" rpm-check/usr
cp "$deb" "$package" "$out/"
