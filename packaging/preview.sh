#!/usr/bin/env bash
# Build and test one opt-in x86_64 archive. No publication, signing or installation.
set -euo pipefail
umask 077
cd "$(dirname "$0")/.."
root=$PWD
version=$(sed -n 's/^version = "\(.*\)"/\1/p' app-gpui/Cargo.toml)
[[ $version =~ ^[0-9]+\.[0-9]+\.[0-9]+-beta\.[0-9]+$ && $(uname -m) == x86_64 ]]
tag=blood-preview-$version
name=linx-$tag-x86_64-linux
out=$root/local/release/$tag
rev=$(git rev-parse HEAD)
check_tree() {
    [[ $(git rev-parse HEAD) == "$rev" && -z $(git status --porcelain --untracked-files=normal) ]] ||
        { echo "Build from a clean release commit" >&2; exit 1; }
}
check_tree
[[ ! -e $out ]] || { echo "Already built: $out" >&2; exit 1; }
mkdir -p local/release
work=$(mktemp -d "$root/local/release/.preview.XXXXXXXX")
trap 'rm -rf -- "$work"' EXIT
dest=$work/$name
mkdir "$work"/{plasma,viewer,assets,extracted}
sdk=$(realpath -e "${BLOOD_SOURCE:?set BLOOD_SOURCE to the Blood 0.0.25 source tree}")
plasma=$(realpath -e "${PLASMA_REPO:?set PLASMA_REPO to the Plasma UI Git checkout}")
wgpu=$(realpath -e "${WGPU_ROOT:?set WGPU_ROOT to the wgpu-native v29.0.1.1 binary distribution}")
src=$(realpath -e "${WGPU_SOURCE:?set WGPU_SOURCE to the corresponding wgpu-native sources}")
xml=$(realpath -e "${KDE_FAKE_INPUT_XML:?set KDE_FAKE_INPUT_XML for the private KWin test}")
export LINX_TEXT_INPUT_XML=${LINX_TEXT_INPUT_XML:-/usr/share/wayland-protocols/unstable/text-input/text-input-unstable-v3.xml}
export PLASMA_ACTIVATION_XML=${PLASMA_ACTIVATION_XML:-/usr/share/wayland-protocols/staging/xdg-activation/xdg-activation-v1.xml}
for f in "$LINX_TEXT_INPUT_XML" "$PLASMA_ACTIVATION_XML"; do test -r "$f"; done
sdk_rev=427981f4d5a53da52eaa1f70b75170bd23c2de46
ui_rev=f2beeb2e68a963ba6f801fe0ffe5fe702b5dc0ea
activation_rev=dfe7dbe950267009f0d262c2cdb2d0cf30d32847
[[ $(git -C "$sdk" rev-parse HEAD) == "$sdk_rev" && -z $(git -C "$sdk" status --porcelain -- pkg LICENSE THIRD-PARTY-NOTICES.md UNICODE-LICENSE.txt) ]]
git -C "$plasma" archive "$ui_rev" plasma LICENSE | tar xf - -C "$work/plasma"
git -C "$plasma" archive "$activation_rev" scripts/stage-activation linux/activation | tar xf - -C "$work/plasma"
(cd "$wgpu" && sha256sum -c <<'HASH'
be0d8270dd9d78e1039eeb413ee21be8a89776a752e56d6b0f57eefbbc2d749c  lib/libwgpu_native.so
7bd23656d394f620a804b1f174444ea17082b6d330a2fca0c0e6b1121ec4b284  include/webgpu/wgpu.h
a483031c3fed05ea5dd1c74082a71676c46c5b2b820ccca10da515c033efc997  include/webgpu/webgpu.h
HASH
)
(cd "$src" && sha256sum -c <<'HASH'
19dcd681749325f7b5a8b12f524188d0cfa079ea1d76beb8f251e17bb77164cf  Cargo.toml
9f780c3e7e792c19ae22e708cf899eb177b5696c9ab61215c6ae235adcecbdb0  Cargo.lock
HASH
)

# Build the entire desktop against Debian. Host linking can silently
# import newer, incompatible glibc symbols, including terminal helpers.
compiler=$(realpath -e "${BLOOD_DIST:-$HOME/.blood/toolchains/v0.0.25}")
test -x "$compiler/blood"
mkdir -p "$work/sdk" "$HOME/.cache"
touch "$HOME/.cache/blood-heavy.lock"
git -C "$sdk" archive "$sdk_rev" pkg/{abi,color,gpu,motion,svg,verify,xml,ui} | tar xf - -C "$work/sdk"
cp "$LINX_TEXT_INPUT_XML" "$work/text-input.xml"
cp "$PLASMA_ACTIVATION_XML" "$work/activation.xml"
# Feed only committed source to the release container. Never mount the checkout.
git archive "$rev" | podman run --rm -i --security-opt label=disable \
    -v "$compiler:/opt/blood:ro" -v "$wgpu:/opt/wgpu:ro" \
    -v "$HOME/.cache/blood-heavy.lock:/root/.cache/blood-heavy.lock" \
    -v "$work:/out" -v linx-debian-cargo:/root/.cargo -v linx-debian-rustup:/root/.rustup \
    -v linx-debian-target:/target docker.io/library/debian:13 \
    bash -ec 'mkdir /src; tar -xf - -C /src; exec bash /src/packaging/build-debian.sh "$1" --blood-preview' _ "$version"

packaging/stage-blood-desktop.sh "$work/primary" "$work/viewer/linx-console" "$wgpu/lib/libwgpu_native.so" "$dest"
for elf in "$dest"/{linx,linx-console,libwgpu_native.so}; do
    newest=$(LC_ALL=C readelf --version-info --wide "$elf" | grep -oE 'GLIBC_[0-9]+(\.[0-9]+)+' | sort -Vu | tail -1)
    printf '%s requires %s\n' "$(basename "$elf")" "$newest"
    [[ $(printf '%s\n' "$newest" GLIBC_2.39 | sort -V | tail -1) == GLIBC_2.39 ]] ||
        { echo "Unsupported glibc requirement" >&2; exit 1; }
done
install -m700 packaging/preview.py "$dest/"
install -m600 LICENSE packaging/PREVIEW.md integrations/desktop/io.github.linx.{desktop,svg} "$dest/"
cat > "$dest/BUILD.txt" <<INFO
LinX $version, Linux x86_64
https://github.com/joenilan/beacn-link-linux/commit/$rev
Rust 1.100.1, features studio,blood-control
Blood 0.0.25 $sdk_rev
Plasma UI $ui_rev
Wayland activation adapter $activation_rev
wgpu-native v29.0.1.1 6aed50955d934ac36049ba8d002034841633ae02
INFO
extra=()
if [[ -f local/supplemental-notices.json ]]; then extra=(--supplemental local/supplemental-notices.json); fi
python3 -B scripts/collect_notices.py "${extra[@]}" --notices "$work/rust.txt" --manifest "$work/rust.json" \
    --blood-preview "$src/Cargo.toml"
notices=$dest/THIRD_PARTY_NOTICES.txt
python3 -B packaging/notices.py "$notices" "$work/rust.json" "$work/rust.txt"
{
    printf '\nPlasma UI\n'
    cat "$work/plasma/LICENSE"
    printf '\nBlood 0.0.25\n'
    cat "$sdk"/{LICENSE,THIRD-PARTY-NOTICES.md,UNICODE-LICENSE.txt}
    printf '\nwgpu-native v29.0.1.1 and WebGPU headers\n'
    cat "$src/LICENSE.MIT" "$src/LICENSE.APACHE" packaging/licenses/webgpu-headers.txt
    for protocol in "$LINX_TEXT_INPUT_XML" "$PLASMA_ACTIVATION_XML"; do
        printf '\nWayland protocol %s\n' "$(basename "$protocol")"
        sed -n '/<copyright>/,/<\/copyright>/p' "$protocol"
    done
} >> "$notices"
check_tree
if grep -alF -- "$HOME/" "$dest"/*; then echo "Local path in release" >&2; exit 1; fi
cp "$notices" "$work/assets/"
tar --sort=name --owner=0 --group=0 --numeric-owner --mtime="@$(git show -s --format=%ct "$rev")" \
    -C "$work" -czf "$work/assets/$name.tar.gz" "$name"
(cd "$work/assets" && sha256sum "$name.tar.gz" THIRD_PARTY_NOTICES.txt > SHA256SUMS && sha256sum -c SHA256SUMS)
tar xzf "$work/assets/$name.tar.gz" -C "$work/extracted"
python3 -B packaging/check-preview.py "$work/extracted/$name" "$version"
experiments/blood-console/check-settings.sh --bundle "$work/extracted/$name" "$xml"
check_tree
mv -Tn "$work/assets" "$out"
test ! -d "$work/assets"
echo "Verified $out"
