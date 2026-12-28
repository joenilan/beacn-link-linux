#!/usr/bin/env bash
# Check the complete installed trees without writing to the host's /usr.
set -euo pipefail
cd "$(dirname "$0")/.."
version=$(sed -n 's/^version = "\(.*\)"/\1/p' app-gpui/Cargo.toml)
[[ $version =~ ^[0-9]+\.[0-9]+\.[0-9]+-beta\.[0-9]+$ ]]
pkg=$PWD/local/release/linx-preview-$version
archive=$PWD/local/release/blood-preview-$version
work=$(mktemp -d)
trap 'rm -rf -- "$work"' EXIT
mkdir "$work"/{rpm,deb,arch}
(cd "$archive" && sha256sum -c SHA256SUMS)
tar xOf "$archive"/linx-*.tar.gz --wildcards '*/SHA256SUMS' >"$work/expected"
[[ $(rpm -qp --qf '%{NAME}' "$pkg"/*.rpm) == linx-preview ]]
[[ $(dpkg-deb -f "$pkg"/*.deb Package) == linx-preview ]]
tar xOf "$pkg"/*.pkg.tar.zst .PKGINFO | grep -Fx 'pkgname = linx-preview'
(cd "$work/rpm" && rpm2cpio "$pkg"/*.rpm > ../preview.cpio && cpio -id --quiet < ../preview.cpio)
dpkg-deb -x "$pkg"/*.deb "$work/deb"
tar xf "$pkg"/*.pkg.tar.zst -C "$work/arch"
for kind in rpm deb arch; do
    dir=$work/$kind/usr
    (cd "$dir/lib/linx-preview" && sha256sum -c "$work/expected")
    desktop-file-validate "$dir/share/applications/io.github.linx.preview.desktop"
    (cd "$dir" && find . -type f -print0 | sort -z | xargs -0 sha256sum) > "$work/$kind.files"
    cmp "$work/rpm.files" "$work/$kind.files"
    for flag in --version --help; do
        bwrap --unshare-all --die-with-parent --ro-bind /usr/lib64 /usr/lib64 --ro-bind /usr/bin/sh /usr/bin/sh \
            --symlink usr/lib64 /lib64 --symlink usr/lib /lib --symlink usr/bin /bin \
            --ro-bind "$dir/lib/linx-preview" /usr/lib/linx-preview \
            --ro-bind "$dir/bin/linx-preview" /usr/bin/linx-preview \
            --proc /proc --dev /dev --tmpfs /tmp --clearenv --setenv HOME /tmp \
            /usr/bin/linx-preview "$flag" > "$work/info"
        if [[ $flag == --version ]]; then
            grep -Fx "LinX $version" "$work/info"
        else
            grep -q '^--blood-desktop:' "$work/info"
        fi
    done
    echo "PASS $kind package and launcher"
done
