#!/usr/bin/env bash
# Package the already verified Blood release, preserving the three ELF files.
# No signing, repository changes, user sessions or device triggers here.
set -euo pipefail
cd "$(dirname "$0")/.."
version=$(sed -n 's/^version = "\(.*\)"/\1/p' app-gpui/Cargo.toml)
[[ $version =~ ^[0-9]+\.[0-9]+\.[0-9]+-beta\.[0-9]+$ && $(uname -m) == x86_64 ]]
tag=blood-preview-$version
rev=$(git rev-parse "$tag^{commit}")
release=$PWD/local/release/$tag
out=$PWD/local/release/linx-preview-$version
name=linx-$tag-x86_64-linux
[[ ! -e $out && ! -L $out ]] || { echo "Output already exists" >&2; exit 1; }
(cd "$release" && sha256sum -c SHA256SUMS)
umask 022
work=$(mktemp -d "$PWD/local/release/.packages.XXXXXXXX")
trap 'rm -rf -- "$work"' EXIT
mkdir "$work"/{stage,assets}
tar xzf "$release/$name.tar.gz" -C "$work"
src=$work/$name
grep -Fxq "https://github.com/joenilan/beacn-link-linux/commit/$rev" "$src/BUILD.txt"
(cd "$src" && sha256sum -c SHA256SUMS && test "$(./linx --version)" = "LinX $version")
usr=$work/stage/usr
app=$usr/lib/linx-preview
install -dm755 "$usr/bin" "$app" "$usr/share/doc/linx-preview" "$usr/share/licenses/linx-preview"
install -m755 "$src"/{linx,linx-console} "$app/"
install -m644 "$src/libwgpu_native.so" "$app/"
install -m644 "$src"/{LICENSE,THIRD_PARTY_NOTICES.txt} "$usr/share/licenses/linx-preview/"
install -m644 "$src/BUILD.txt" packaging/preview-linux.md "$usr/share/doc/linx-preview/"
install -Dm644 "$src/io.github.linx.svg" "$usr/share/icons/hicolor/scalable/apps/io.github.linx.preview.svg"
# A distinct filename lets both packages own their own copy. The rule adds a
# tag for the identical USB product, so applying both rules is idempotent.
install -Dm644 integrations/udev/70-linx-beacn-studio.rules "$usr/lib/udev/rules.d/70-linx-preview-beacn-studio.rules"
install -d "$usr/share/applications"
sed -e 's/^Name=LinX$/Name=LinX Preview/' -e 's/^Exec=linx --studio$/Exec=linx-preview/' \
    -e 's/^Icon=io.github.linx$/Icon=io.github.linx.preview/' "$src/io.github.linx.desktop" \
    >"$usr/share/applications/io.github.linx.preview.desktop"
desktop-file-validate "$usr/share/applications/io.github.linx.preview.desktop"
cat >"$usr/bin/linx-preview" <<'LAUNCH'
#!/bin/sh
case "$1" in
    --help|--version) exec /usr/lib/linx-preview/linx "$@" ;;
    *) exec /usr/lib/linx-preview/linx --studio --blood-desktop "$@" ;;
esac
LAUNCH
chmod 755 "$usr/bin/linx-preview"
v=${version/-/\~}
cat > "$work/preview.spec" <<'SPEC'
%global debug_package %{nil}
# Keep the tested payload intact, including the viewer's $ORIGIN RUNPATH.
%global __os_install_post %{nil}
%global __provides_exclude ^libwgpu_native[.]so
%global __requires_exclude ^libwgpu_native[.]so
Name: linx-preview
Version: %{preview_version}
Release: 1%{?dist}
Summary: LinX Blood desktop preview for BEACN Studio
License: GPL-3.0-only
URL: https://github.com/joenilan/beacn-link-linux
Requires: pipewire >= 1.0, wireplumber, libusb1 >= 1.0.27
Requires: vulkan-loader, libwayland-client, libwayland-egl
Requires: libcurl.so.4()(64bit)
Recommends: mesa-vulkan-drivers
%description
Opt-in Linux mixer and Sound Map. This unofficial preview shares LinX
settings and audio. Quit the running tray owner before switching versions.
%install
cp -a %{preview_stage}/. %{buildroot}/
%files
/usr/bin/linx-preview
/usr/lib/linx-preview
/usr/lib/udev/rules.d/70-linx-preview-beacn-studio.rules
/usr/share/applications/io.github.linx.preview.desktop
/usr/share/icons/hicolor/scalable/apps/io.github.linx.preview.svg
%license /usr/share/licenses/linx-preview
%doc /usr/share/doc/linx-preview
SPEC
rpmbuild -bb --define "_topdir $work/rpm" --define "preview_stage $work/stage" \
    --define "preview_version $v" "$work/preview.spec"
cp "$work"/rpm/RPMS/x86_64/linx-preview-*.rpm "$work/assets/"

# Arch uses letters directly after the last digit for prerelease ordering.
cat > "$work/PKGBUILD" <<'ARCH'
pkgname=linx-preview
pkgver=VERSION
pkgrel=1
pkgdesc='Opt-in LinX Blood mixer and Sound Map for BEACN Studio (unofficial)'
arch=(x86_64)
url='https://github.com/joenilan/beacn-link-linux'
license=(GPL-3.0-only)
depends=('glibc>=2.39' systemd-libs curl libxcb libxkbcommon 'libusb>=1.0.27' 'pipewire>=1.0' wireplumber vulkan-icd-loader wayland harfbuzz fontconfig freetype2)
optdepends=('vulkan-driver: hardware rendering')
options=(!strip !debug)
package() {
  cp -a "$startdir/stage/usr" "$pkgdir/"
}
ARCH
sed -i "s/^pkgver=VERSION$/pkgver=${version/-/}/" "$work/PKGBUILD"
podman run --rm --security-opt label=disable -v "$work:/build" docker.io/library/archlinux:latest bash -ec '
  pacman -Sy --needed --noconfirm fakeroot binutils >/dev/null
  useradd -m builder
  cp -a /build/{PKGBUILD,stage} /home/builder/
  chown -R builder:builder /home/builder
  su builder -c "cd /home/builder && makepkg --nodeps --noconfirm"
  install -m644 /home/builder/linx-preview-*.pkg.tar.zst /build/assets/
'

mkdir "$work/stage/DEBIAN"
cat > "$work/stage/DEBIAN/control" <<DEB
Package: linx-preview
Version: $v-1
Architecture: amd64
Maintainer: DreadedZombie <joenilan+dev@gmail.com>
Section: sound
Priority: optional
Homepage: https://github.com/joenilan/beacn-link-linux
Depends: libc6 (>= 2.39), libgcc-s1, libpipewire-0.3-0t64, libusb-1.0-0 (>= 2:1.0.27~rc1), libsystemd0, libcurl4t64, libxcb1, libxcb-randr0, libxkbcommon0, libvulkan1, libwayland-client0, libwayland-egl1, libharfbuzz0b, libfontconfig1, libfreetype6, pipewire (>= 1.0), wireplumber
Recommends: mesa-vulkan-drivers
Description: LinX Blood desktop preview for BEACN Studio
 Opt-in Linux mixer and Sound Map. This unofficial preview shares LinX
 settings and audio. Quit the running tray owner before switching versions.
DEB
dpkg-deb -Zxz --root-owner-group --build "$work/stage" "$work/assets/linx-preview_${v}-1_amd64.deb"
mv -Tn "$work/assets" "$out"
test ! -e "$work/assets"
echo "Built $out"
