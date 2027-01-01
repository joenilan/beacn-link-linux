#!/usr/bin/env bash
# On private PipeWires with fake outputs: compare what both engines see, and
# let the Blood engine make changes, checked with PipeWire's own tools. Then
# give each engine a pretend Studio (fake_usb.c) that comes and goes.
# No real audio, devices, settings, network or desktop session is reachable.
set -euo pipefail
cd "$(dirname "$0")"
mkdir -p build "$HOME/.cache"
# The checks start several desktops and PipeWires, so they hold the lock too.
exec 9>"$HOME/.cache/blood-heavy.lock"
flock 9
(cd ../app-core && cargo build --release --locked --features link --example engine_watch --example engine_live --example engine_host)
engine=$(realpath -e "${1:-build/engine}")
cc -std=gnu11 -D_GNU_SOURCE -Wall -Wextra -Werror $(pkg-config --cflags libpipewire-0.3) \
    watch_probe.c -o build/watch-probe -lpipewire-0.3
cc -std=gnu11 -O2 -shared -fPIC -Wall -Wextra -Werror -Wl,-soname,libusb-1.0.so.0 $(pkg-config --cflags libusb-1.0) \
    fake_usb.c -o build/fake_usb.so
# An installed Rust LinX, to put beside the Blood one.
rust=${LINX_RUST:-$HOME/.local/lib/linx-blood-preview/linx}
# The window's own program, next to its libraries.
window=${LINX_WINDOW:-$HOME/.local/lib/linx-blood-preview}
sandbox() { # example or app, its arguments
local usb=() check="../app-core/target/release/examples/$1"
[[ $1 == engine_* ]] || check=$1_check.py
[[ $1 != engine_host && $1 == engine_* ]] || usb=(--tmpfs /fake --ro-bind "$PWD/build/fake_usb.so" /fake/lib/libusb-1.0.so.0
    --dev-bind /dev/null /dev/bus/usb/001/007 --dev-bind /dev/null /dev/bus/usb/001/008
    --ro-bind "$PWD/../fixtures/usb-handshake.synthetic.hex" /descriptors)
[[ $1 == engine_* ]] || usb+=(--ro-bind app_tools.py /app_tools.py --ro-bind window_tools.py /window_tools.py --ro-bind fake_console.py /console)
[[ $1 != app || ! -x $rust ]] || usb+=(--ro-bind "$(realpath -e "$rust")" /rust)
[[ $1 != look ]] || usb+=(--ro-bind "$(realpath -e "$window")" /window --dir /var/lib/xkb
    --ro-bind /etc/fonts /etc/fonts)
[[ $1 != update ]] || usb+=(--uid 0 --gid 0 --cap-add CAP_NET_BIND_SERVICE --cap-add CAP_NET_ADMIN)
[[ "$*" != "update system"* ]] || usb+=(--overlay-src /usr --overlay-src "$PWD/build/system" --ro-overlay /usr)
shift
bwrap --unshare-all --die-with-parent --new-session --clearenv \
    --ro-bind /usr /usr --symlink usr/bin /bin --symlink usr/lib64 /lib64 --symlink usr/lib /lib \
    --proc /proc --dev /dev --dir /sys "${usb[@]}" --tmpfs /etc --tmpfs /run --tmpfs /tmp --chdir /tmp \
    --ro-bind "$(realpath -e "$check")" /check \
    --ro-bind "$engine" /engine --ro-bind "$(realpath -e build/watch-probe)" /probe \
    --setenv PATH /usr/bin --setenv LANG C.UTF-8 --setenv HOME /tmp/home \
    --setenv XDG_CONFIG_HOME /tmp/config --setenv XDG_STATE_HOME /tmp/state \
    --setenv XDG_DATA_HOME /tmp/data --setenv XDG_CACHE_HOME /tmp/cache \
    --setenv XDG_RUNTIME_DIR /run/linx --setenv PIPEWIRE_RUNTIME_DIR /run/linx \
    --setenv PIPEWIRE_REMOTE linx-m6 --setenv LINX_PRIVATE_GRAPH 1 \
    --setenv DBUS_SYSTEM_BUS_ADDRESS unix:path=/run/missing-system-bus \
    /usr/bin/bash -se -- "$@" <<'PRIVATE'
set -o pipefail
ulimit -c 0
umask 077
mkdir -p /run/linx /tmp/{home,state,data,cache,config/pipewire/pipewire.conf.d}
printf 'linx:x:%s:%s:LinX:/tmp/home:/bin/bash\n' "$(id -u)" "$(id -g)" >/etc/passwd
dbus-uuidgen >/etc/machine-id
cat >/tmp/bus.conf <<'BUS'
<busconfig>
  <type>session</type><listen>unix:path=/run/linx/bus</listen><auth>EXTERNAL</auth>
  <policy context="default">
    <allow send_destination="*"/><allow receive_sender="*"/><allow own="*"/>
  </policy>
</busconfig>
BUS
sink() {
    printf '{ factory = adapter args = { factory.name = support.null-audio-sink node.name = %s
        node.description = "%s" media.class = Audio/Sink priority.session = %s audio.position = [ FL FR ] } }\n' "$@"
}
cat >/tmp/config/pipewire/pipewire.conf.d/99-linx.conf <<PW
context.properties = {
  core.name = linx-m6
  module.rt = false
  module.raop = false
  module.portal = false
  module.jackdbus-detect = false
  module.x11.bell = false
}
context.objects = [
  $(sink linx_test_primary "Private speakers" 2000)
  $(sink linx_test_secondary "Ärger headset" 1000)
]
PW
dbus-run-session --config-file=/tmp/bus.conf -- timeout 55 /check "$@"
PRIVATE
}
# A system where LinX came from a package, with a pretend installer.
mkdir -p build/system/bin
cp "$engine" build/system/bin/linx
printf '#!/bin/sh\n[ "$*" = "-qf /usr/bin/linx" ]\n' >build/system/bin/rpm
cat >build/system/bin/pkexec <<'PKEXEC'
#!/usr/bin/python3 -I
import json, sys
open("/tmp/installer", "a").write(json.dumps(sys.argv[1:]) + "\n")
code, text = open("/tmp/installer-says").read().split("\n", 1)
sys.stderr.write(text); sys.exit(int(code))
PKEXEC
chmod 755 build/system/bin/*
version=$(sed -n 's/^const LINX_VERSION: str = "\(.*\)"$/\1/p' updates.blood)
pids=() failed=0
apps="rust blood"
[[ -x $rust ]] || { apps=blood; echo "No Rust LinX at $rust: the tray is checked without it"; }
jobs=("engine_live" "engine_host rust" "engine_host blood" "app $apps" window "update home $version" "update system $version" engine_watch)
[[ ! -x $window/linx-console ]] || ! command -v kwin_wayland >/dev/null || jobs+=(look)
[[ -z ${LINX_GRAPH_JOB:-} ]] || IFS=, read -ra jobs <<<"$LINX_GRAPH_JOB"   # several with commas
for job in "${jobs[@]}"; do
    sandbox $job >"build/${job// /-}.log" 2>&1 & pids+=($!)
done
for i in "${!pids[@]}"; do wait "${pids[i]}" || { failed=1; echo "FAILED ${jobs[i]}" >&2; }; done
for job in "${jobs[@]}"; do cat "build/${job// /-}.log"; done
(( failed == 0 ))
