#!/usr/bin/env bash
# Compare how both engines find, open and talk to a Studio. The Studio is
# fake_usb.c and a pretend /sys: no real USB, audio, settings or network is
# reachable. Run after run.sh, which builds the engine.
set -euo pipefail
cd "$(dirname "$0")"
cases=${LINX_ENGINE_CASES:-20000} seed=${LINX_ENGINE_SEED:-1}
mkdir -p build "$HOME/.cache"
(cd ../app-core && flock "$HOME/.cache/blood-heavy.lock" cargo build --release --locked --features link --example engine_usb)
engine=$(realpath -e "${1:-build/engine}") rust=$(realpath -e ../app-core/target/release/examples/engine_usb)
cc -std=gnu11 -O2 -shared -fPIC -Wall -Wextra -Werror -Wl,-soname,libusb-1.0.so.0 $(pkg-config --cflags libusb-1.0) \
    fake_usb.c -o build/fake_usb.so
work=$(mktemp -d)
trap 'rm -r -- "$work"' EXIT
jobs=$(( $(nproc) / 2 )); (( jobs > 8 )) && jobs=8; (( jobs < 1 )) && jobs=1
each=$(( cases / jobs )) pids=()
for (( i = 0; i < jobs; i++ )); do
    bwrap --unshare-all --die-with-parent --new-session --clearenv \
        --ro-bind /usr /usr --symlink usr/bin /bin --symlink usr/lib64 /lib64 --symlink usr/lib /lib \
        --proc /proc --dev /dev --tmpfs /sys --tmpfs /tmp --tmpfs /fake --chdir /tmp \
        --dev-bind /dev/null /dev/bus/usb/001/007 --dev-bind /dev/null /dev/bus/usb/001/008 \
        --symlink 007 /dev/bus/usb/001/010 --file 9 /dev/bus/usb/001/011 \
        --ro-bind "$PWD/build/fake_usb.so" /fake/lib/libusb-1.0.so.0 \
        --ro-bind "$rust" /check --ro-bind "$engine" /blood --setenv LINX_PRIVATE_GRAPH 1 --setenv LANG C.UTF-8 \
        /usr/bin/timeout 120 /check $(( seed * 1000000 + i * each )) "$each" >"$work/$i" 2>"$work/$i.log" 9</dev/null & pids+=($!)
done
failed=0
for i in "${!pids[@]}"; do wait "${pids[i]}" || { failed=1; tail -n 20 "$work/$i.log" >&2; }; done
(( failed == 0 )) || exit 1
[[ -z ${LINX_ENGINE_STATS:-} ]] || cat "$work"/[0-9] | awk -F'\t' '{n[$2]+=$1} END {for (k in n) print n[k] "\t" k}' | sort -rn
echo "PASS $(( each * jobs )) pretend Studios, seed $seed: identical answers and USB calls"
