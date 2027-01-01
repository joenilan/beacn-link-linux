#!/usr/bin/env bash
# Drive both engines through the same random actions and desktop events over
# fake_bus.c, and compare every result, state and native call. The sandbox has
# no audio, USB, settings, network or desktop session.
set -euo pipefail
cd "$(dirname "$0")"
export PATH="$PATH:$HOME/.blood/bin" BLOOD_TOOLCHAIN_AUTO=0 BLOOD_TOOLCHAIN=0.0.29
cases=${LINX_ENGINE_CASES:-4000} seed=${LINX_ENGINE_SEED:-1} ops=${LINX_ENGINE_OPS:-150}
work=$(mktemp -d)
trap 'rm -r -- "$work"' EXIT
mkdir -p build "$HOME/.cache" "$work/engine"
# The Rust library already contains link_bus.c, so its calls are redirected.
rename=() wrap=()
for call in $(grep -o '^[a-z].*\blb_[a-z_]*(struct link_bus\|^struct link_bus \*lb_open(' fake_bus.c | grep -o 'lb_[a-z_]*'); do
    rename+=("-D$call=__wrap_$call") wrap+=(-C "link-arg=-Wl,--wrap=$call")
done
cc -std=gnu11 -D_GNU_SOURCE -O2 -fPIC -Wall -Wextra -Werror "${rename[@]}" -c fake_bus.c -o build/fake_bus.o
# The same engine with the fake in place of link_bus.c.
cp -- *.blood fake_bus.c usb.c meters.c instance.c tray.c fake_window.c shortcut.c update.c "$work/engine/"
sed -i 's/c_sources: \["watch.c", "usb.c", "meters.c", "instance.c", "tray.c", "window.c", "shortcut.c", "update.c"\]/c_sources: ["fake_bus.c", "usb.c", "meters.c", "instance.c", "tray.c", "fake_window.c", "shortcut.c", "update.c"]/' "$work/engine/package.blood"
grep -q 'c_sources: \["fake_bus.c", "usb.c", "meters.c", "instance.c", "tray.c", "fake_window.c", "shortcut.c", "update.c"\]' "$work/engine/package.blood"
exec 9>"$HOME/.cache/blood-heavy.lock"
flock 9
(cd "$work/engine" && blood build engine.main --release -o "$PWD/../blood")
(cd ../app-core && cargo rustc --release --locked --features blood-control,perf-harness --example engine_drive \
    -- "${wrap[@]}" -C link-arg="$PWD/../engine/build/fake_bus.o")
flock -u 9
rust=$(realpath -e ../app-core/target/release/examples/engine_drive)

compare() { # name, studio, first seed, cases
    local dir="$work/$1" usb=(--dir /sys/bus/usb/devices) full=${5:-}
    mkdir "$dir"
    if [[ $2 == 1 ]]; then
        mkdir -p "$dir"/sys/{bus/usb/devices/linx-pretend,class/sound/card0}
        local u="$dir/sys/bus/usb/devices/linx-pretend"
        echo 33ae >"$u/idVendor"; echo 4003 >"$u/idProduct"; echo 1 >"$u/busnum"; echo 2 >"$u/devnum"; : >"$u/descriptors"
        ln -s ../../../bus/usb/devices/linx-pretend "$dir/sys/class/sound/card0/device"
        usb=(--ro-bind "$dir/sys" /sys)
    fi
    bwrap --unshare-all --die-with-parent --new-session --clearenv \
        --ro-bind /usr /usr --symlink usr/bin /bin --symlink usr/lib64 /lib64 --symlink usr/lib /lib \
        --proc /proc --dev /dev --tmpfs /tmp "${usb[@]}" --bind "$dir" /work --chdir /work \
        --ro-bind "$rust" /rust --ro-bind "$work/blood" /blood --setenv LINX_FAKE_SEED "$3" \
        /usr/bin/bash -c "/rust $3 $4 $ops /work $full 2>/work/log && /blood drive${full:+-full} </work/cases >/work/got" \
        || { tail -3 "$dir/log" >&2; return 1; }
    [[ $(grep -c . "$dir/cases") == "$4" ]] && cmp -s "$dir/expected" "$dir/got"
}

jobs=$(( $(nproc) / 2 )); (( jobs > 8 )) && jobs=8; (( jobs < 2 )) && jobs=2
each=$(( cases / jobs )) failed=0 pids=()
for (( i = 0; i < jobs; i++ )); do
    compare "$i" $(( i % 4 != 0 )) $(( seed * 1000000 + i * each )) "$each" & pids+=($!)
done
for i in "${!pids[@]}"; do
    wait "${pids[i]}" && continue
    failed=1
    [[ -e "$work/$i/got" ]] || continue
    line=$(cmp "$work/$i/expected" "$work/$i/got" 2>/dev/null | sed 's/.* //') || true
    at=$(( seed * 1000000 + i * each + ${line:-1} - 1 ))
    echo "Different: seed $at, studio $(( i % 4 != 0 ))" >&2
    compare "$i-full" $(( i % 4 != 0 )) "$at" 1 full || true
    [[ -z ${LINX_KEEP:-} ]] || cp -r -- "$work/$i-full" "$LINX_KEEP/$at"
    diff <(head -n 400 "$work/$i-full/expected") <(head -n 400 "$work/$i-full/got") | head -n 4 | cut -c1-9000 >&2 || true
done
(( failed == 0 )) || exit 1
if [[ -n ${LINX_ENGINE_STATS:-} ]]; then # what the actions came to, in one readable batch
    compare stats 1 "$seed" 300 full
    awk '/^C,/ {tag = substr($1, 11, 2)} /^[CE]/ && $3 ~ /^4c584131/ {print "request", tag, "answer", substr($3, 9, 2)}
        !/^[CEK]/ {print substr($1, 1, 1), $2}' "$work/stats/expected" | sort | uniq -c | sort -k2,5 -k1,1rn
fi
echo "PASS $(( each * jobs )) random sessions of about $ops actions, seed $seed: identical results, states and native calls"
