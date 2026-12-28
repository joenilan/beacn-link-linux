#!/usr/bin/env bash
# Exercise the real handoff using only a synthetic LinkWorker and private clients.
set -euo pipefail
cd "$(dirname "$0")"
mode=core
if [[ ${1:-} == --primary ]]; then mode=primary; shift; fi
test_bin=$(realpath -e "${1:?pass the compiled test executable}")
console=$(realpath -e "${2:-build/linx-console}")
[[ -x "$test_bin" && -x "$console" ]]
exec 9>"$HOME/.cache/blood-heavy.lock"
flock 9
root=$(mktemp -d)
trap 'rm -r -- "$root"' EXIT
mkdir "$root"/{config,data,cache,state}

for name in xdg-shell xdg-activation; do
    if [[ $name == xdg-shell ]]; then f=xdg-shell.xml; tier=stable
    else f=xdg-activation-v1.xml; tier=staging; fi
    xml=/usr/share/wayland-protocols/$tier/$name/$f
    if [[ ! -r $xml ]]; then xml=/usr/share/qt6/wayland/protocols/$name/$f; fi
    wayland-scanner client-header "$xml" "$root/$name.h"
    wayland-scanner private-code "$xml" "$root/$name.c"
done
cc -std=gnu11 -Wall -Wextra -Werror -I"$root" focus-test.c "$root"/*.c \
    -lwayland-client -o "$root/issuer"
# No session service directories. Only the private fixture can own the portal.
cat > "$root/bus.conf" <<CONF
<busconfig>
  <type>session</type><listen>unix:path=$root/bus</listen><auth>EXTERNAL</auth>
  <policy context="default">
    <allow send_destination="*"/><allow receive_sender="*"/><allow own="*"/>
  </policy>
</busconfig>
CONF
env -i PATH=/usr/bin:/bin LANG=C.UTF-8 HOME="$root" XDG_RUNTIME_DIR="$root" \
    DBUS_SYSTEM_BUS_ADDRESS="unix:path=$root/no-system-bus" \
    XDG_CONFIG_HOME="$root/config" XDG_DATA_HOME="$root/data" XDG_CACHE_HOME="$root/cache" \
    XDG_SESSION_TYPE=wayland LINX_PRIVATE_DESKTOP_TEST=1 LINX_TEST_ISSUER="$root/issuer" \
    LINX_BLOOD_CONTROL="$console" LINX_TEST_BIN="$test_bin" LINX_TEST_MODE="$mode" \
    LINX_EXPECT_GPU_REUSE="${LINX_EXPECT_GPU_REUSE:-0}" \
    XDG_STATE_HOME="$root/state" \
    LD_LIBRARY_PATH="${LINX_WGPU_DIR:-$HOME/git/blood-lab/tools/wgpu-native/lib}" \
    VK_DRIVER_FILES="${LINX_TEST_ICD:-/usr/share/vulkan/icd.d/lvp_icd.x86_64.json}" \
    dbus-run-session --config-file="$root/bus.conf" -- bash -eu <<'SESSION'
kwin_wayland --virtual --no-lockscreen --no-global-shortcuts --no-kactivities \
    --width 960 --height 720 --socket linx-private-focus >"$HOME/kwin.log" 2>&1 &
wm=$!
start=$(awk '{print $22}' /proc/"$wm"/stat)
cleanup() {
    if [[ -r /proc/$wm/stat ]] && [[ $(awk '{print $22}' /proc/"$wm"/stat) == "$start" ]] \
        && grep -aq 'linx-private-focus' /proc/"$wm"/cmdline; then
        kill "$wm" 2>/dev/null || true
    fi
    wait "$wm" || true
}
trap cleanup EXIT
export WAYLAND_DISPLAY=linx-private-focus
for i in {1..100}; do
    [[ -S "$HOME/$WAYLAND_DISPLAY" ]] && break
    kill -0 "$wm"
    sleep .1
done
[[ -S "$HOME/$WAYLAND_DISPLAY" ]]
timeout 6 wayland-info > "$HOME/globals"
grep -q "interface: 'xdg_activation_v1'" "$HOME/globals"
grep -q "interface: 'zwlr_layer_shell_v1'" "$HOME/globals"
if [[ $LINX_TEST_MODE == primary ]]; then
    export LINX_BENCH_ROOT="$HOME" LINX_BENCHMARK_PRIVATE=1 LINX_WAYLAND_ACTIVATION=1
    python3 check-primary.py
    exit
fi
timeout 35 "$LINX_TEST_BIN" --ignored --exact \
    link::map::guarded::client::shortcut::activation::tests::private_activation_window \
    --nocapture >"$HOME/result" 2>&1 || { cat "$HOME/result"; exit 1; }
cat "$HOME/result"
grep -q '1 passed' "$HOME/result"
SESSION
