#!/usr/bin/env bash
# The real graphical primary and its trusted child get only a disposable
# home, software renderer, isolated compositor, private bus and no network.
set -euo pipefail
cd "$(dirname "$0")"
mounts=()
if [[ ${1:-} == --bundle ]]; then
    shift
    bundle=$(realpath -e "${1:?pass a staged desktop directory}")
    (cd "$bundle" && sha256sum --check SHA256SUMS)
    mounts=(--ro-bind "$bundle" /bundle --ro-bind "$bundle/linx" /fallback/linx
            --setenv LINX_TEST_BUNDLE 1)
else
    primary=$(realpath -e "${1:?pass the graphical primary test binary}")
    console=$(realpath -e "${3:-build/linx-console}")
    wgpu=${LINX_WGPU_DIR:-$HOME/git/blood-lab/tools/wgpu-native/lib}
    test -x "$primary" && test -x "$console" || exit 1
    mounts=(--ro-bind "$wgpu/libwgpu_native.so" /wgpu/libwgpu_native.so
            --ro-bind "$console" /console --ro-bind "$primary" /primary
            --setenv LD_LIBRARY_PATH /wgpu --setenv LINX_WAYLAND_ACTIVATION 1
            --setenv LINX_TEST_BIN /primary --setenv LINX_BLOOD_CONTROL /console)
fi
xml=$(realpath -e "${2:?pass the KDE fake-input.xml protocol definition}")
tmp=$(mktemp -d)
trap 'rm -r -- "$tmp"' EXIT
wayland-scanner client-header "$xml" "$tmp/event.h"
wayland-scanner private-code "$xml" "$tmp/event.c"
cc -std=gnu11 -Wall -Werror -I"$tmp" settings-input.c "$tmp/event.c" -lwayland-client -o "$tmp/control"
exec 9>"$HOME/.cache/blood-heavy.lock"
flock 9
bwrap --unshare-all --die-with-parent --new-session --clearenv \
    --ro-bind /usr /usr --symlink usr/bin /bin --symlink usr/lib64 /lib64 --symlink usr/lib /lib \
    --proc /proc --dev /dev --dir /sys --tmpfs /etc --tmpfs /run --tmpfs /tmp \
    --ro-bind /etc/fonts /etc/fonts "${mounts[@]}" --ro-bind "$tmp/control" /control \
    --ro-bind check-primary.py /check-primary.py --setenv PATH /usr/bin --setenv LANG C.UTF-8 \
    --setenv DBUS_SYSTEM_BUS_ADDRESS unix:path=/run/missing \
    --setenv VK_DRIVER_FILES /usr/share/vulkan/icd.d/lvp_icd.x86_64.json --chdir /tmp \
    timeout -k 3 50 bash -se <<'PRIVATE'
umask 077
ulimit -c 0
export HOME=/run/linx XDG_RUNTIME_DIR=/run/linx XDG_SESSION_TYPE=wayland
export XDG_CONFIG_HOME="$HOME/config" XDG_DATA_HOME="$HOME/data" XDG_CACHE_HOME="$HOME/cache" XDG_STATE_HOME="$HOME/state"
mkdir -p "$XDG_CONFIG_HOME/linx" "$XDG_DATA_HOME" "$XDG_CACHE_HOME" "$XDG_STATE_HOME" /dev/dri /var/lib/xkb
printf 'linx:x:%s:%s:LinX:/run/linx:/bin/bash\n' "$(id -u)" "$(id -g)" >/etc/passwd
printf 'linx-updates=1\nmode=off\n' > "$XDG_CONFIG_HOME/linx/updates"
dbus-uuidgen >/etc/machine-id
export LINX_BENCH_ROOT="$HOME" LINX_BENCHMARK_PRIVATE=1
export LINX_PRIVATE_SETTINGS_TEST=1 LINX_PRIVATE_DESKTOP_TEST=1
cat >/tmp/bus.conf <<'XML'
<busconfig>
  <type>session</type><listen>unix:path=/run/linx/bus</listen><auth>EXTERNAL</auth>
  <policy context="default">
    <allow send_destination="*"/><allow receive_sender="*"/><allow own="*"/>
  </policy>
</busconfig>
XML
dbus-run-session --config-file=/tmp/bus.conf -- bash -se <<'SESSION'
kwin_wayland --virtual --no-lockscreen --no-global-shortcuts --no-kactivities \
    --width 960 --height 720 --socket linx-private-focus >/tmp/kwin.log 2>&1 &
wm=$!
export WAYLAND_DISPLAY=linx-private-focus
for i in {1..100}; do
    [[ -S "$HOME/$WAYLAND_DISPLAY" ]] && break
    kill -0 "$wm" || { tail -12 /tmp/kwin.log; exit 1; }
    sleep .1
done
[[ -S "$HOME/$WAYLAND_DISPLAY" ]]
sleep .6
python3 -Bu /check-primary.py
SESSION
PRIVATE
