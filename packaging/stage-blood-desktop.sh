#!/usr/bin/env bash
# Local opt-in desktop trial. Produce a new private directory. No installation,
# menu edits, session changes, or write access to either input executable.
set -euo pipefail
umask 077
if [[ $# != 4 ]]; then
    echo "usage: $0 STUDIO_PRIMARY BLOOD_VIEWER LIBWGPU_NATIVE_SO NEW_DIRECTORY" >&2
    exit 2
fi
primary=$(realpath -e "$1")
viewer=$(realpath -e "$2")
library=$(realpath -e "$3")
dest=$(realpath -m "$4")
patch=${PATCHELF:-patchelf}
command -v "$patch" >/dev/null
test -x "$primary" && test -x "$viewer" && test -f "$library" || exit 1
if [[ -e $4 || -L $4 ]]; then
    echo "Choose a new staging directory." >&2
    exit 1
fi
help=$("$primary" --help)
if ! grep -q '^--blood-desktop:' <<<"$help" || grep -q '^Benchmark build:' <<<"$help"; then
    echo "Use a studio,blood-control primary without perf-harness." >&2
    exit 1
fi
"$patch" --print-needed "$viewer" | grep -Fx libwgpu_native.so >/dev/null
tmp=$(mktemp -d "$(dirname "$dest")/.linx-stage.XXXXXXXX")
trap 'rm -r -- "$tmp"' EXIT
install -m 700 "$primary" "$tmp/linx"
install -m 700 "$viewer" "$tmp/linx-console"
install -m 600 "$library" "$tmp/libwgpu_native.so"
(
    cd "$tmp"
    "$patch" --set-rpath '$ORIGIN' linx-console
    test "$("$patch" --print-rpath linx-console)" = '$ORIGIN'
    sha256sum linx linx-console libwgpu_native.so > SHA256SUMS
    sha256sum --check SHA256SUMS
)
mv -Tn -- "$tmp" "$dest"
test ! -e "$tmp"
trap - EXIT
printf 'Staged %s\n' "$dest"
