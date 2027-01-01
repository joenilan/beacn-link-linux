#!/usr/bin/env bash
# On private PipeWires with fake outputs: compare what both engines see, and
# let the Blood engine make changes, checked with PipeWire's own tools.
# No real audio, devices, settings, network or desktop session is reachable.
set -euo pipefail
cd "$(dirname "$0")"
(cd ../app-core && cargo build --release --locked --features link --example engine_watch --example engine_live)
engine=$(realpath -e "${1:-build/engine}")
cc -std=gnu11 -D_GNU_SOURCE -Wall -Wextra -Werror $(pkg-config --cflags libpipewire-0.3) \
    watch_probe.c -o build/watch-probe -lpipewire-0.3
sandbox() {
bwrap --unshare-all --die-with-parent --new-session --clearenv \
    --ro-bind /usr /usr --symlink usr/bin /bin --symlink usr/lib64 /lib64 --symlink usr/lib /lib \
    --proc /proc --dev /dev --dir /sys --tmpfs /etc --tmpfs /run --tmpfs /tmp --chdir /tmp \
    --ro-bind "$(realpath -e "../app-core/target/release/examples/$1")" /check \
    --ro-bind "$engine" /engine --ro-bind "$(realpath -e build/watch-probe)" /probe \
    --setenv PATH /usr/bin --setenv LANG C.UTF-8 --setenv HOME /tmp/home \
    --setenv XDG_CONFIG_HOME /tmp/config --setenv XDG_STATE_HOME /tmp/state \
    --setenv XDG_DATA_HOME /tmp/data --setenv XDG_CACHE_HOME /tmp/cache \
    --setenv XDG_RUNTIME_DIR /run/linx --setenv PIPEWIRE_RUNTIME_DIR /run/linx \
    --setenv PIPEWIRE_REMOTE linx-m6 --setenv LINX_PRIVATE_GRAPH 1 \
    --setenv DBUS_SYSTEM_BUS_ADDRESS unix:path=/run/missing-system-bus \
    /usr/bin/bash -se <<'PRIVATE'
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
dbus-run-session --config-file=/tmp/bus.conf -- timeout 50 /check
PRIVATE
}
sandbox engine_live >build/live.log 2>&1 & live=$!
sandbox engine_watch && watch=0 || watch=$?
wait "$live" && live=0 || live=$?
cat build/live.log
(( watch == 0 && live == 0 ))
