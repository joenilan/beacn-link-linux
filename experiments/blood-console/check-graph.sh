#!/usr/bin/env bash
# No host devices, sysfs, configuration, IPC, network or desktop sockets.
# Optional --console adds a read-only Blood binary and a private X server.
set -euo pipefail
test_bin=$(realpath -e "${1:?pass the private-graph-test app-core test executable}")
[[ -x "$test_bin" ]]
gui=()
if [[ $# == 2 && $2 == --console ]]; then
    here=$(dirname "$(realpath -e "$0")")
    plasma=${PLASMA_DIR:-"$here/../../../plasma-ui"}
    wgpu=${LINX_WGPU_DIR:-"$HOME/git/blood-lab/tools/wgpu-native/lib"}
    gui=(--ro-bind "${LINX_TEST_PREVIEW:-$here/build/linx-console}" /linx-console
         --ro-bind "$plasma/scripts/native/idle/control.c" /control.c
         --ro-bind "$wgpu/libwgpu_native.so" /wgpu/libwgpu_native.so
         --ro-bind /etc/fonts /etc/fonts --symlink /usr/bin/ld.bfd /etc/alternatives/ld
         --setenv LD_LIBRARY_PATH /wgpu --setenv DISPLAY :93
         --setenv PLASMA_PRIVATE_XVFB 1 --setenv XDG_SESSION_TYPE x11
         --setenv VK_DRIVER_FILES /usr/share/vulkan/icd.d/lvp_icd.x86_64.json
         --setenv LINX_BLOOD_CONTROL /linx-console)
elif [[ $# != 1 ]]; then
    echo "usage: $0 TEST_BINARY [--console]" >&2
    exit 2
fi
exec bwrap --unshare-all --die-with-parent --new-session --clearenv \
    --ro-bind /usr /usr --symlink usr/bin /bin --symlink usr/lib64 /lib64 --symlink usr/lib /lib \
    --proc /proc --dev /dev --dir /sys --tmpfs /etc --tmpfs /run --tmpfs /tmp \
    --ro-bind "$test_bin" /probe --chdir /tmp \
    --setenv PATH /usr/bin --setenv LANG C.UTF-8 --setenv HOME /tmp/home \
    --setenv XDG_CONFIG_HOME /tmp/config --setenv XDG_STATE_HOME /tmp/state \
    --setenv XDG_DATA_HOME /tmp/data --setenv XDG_CACHE_HOME /tmp/cache \
    --setenv XDG_RUNTIME_DIR /run/linx --setenv PIPEWIRE_RUNTIME_DIR /run/linx \
    --setenv PIPEWIRE_REMOTE linx-m6 --setenv LINX_PRIVATE_GRAPH 1 \
    --setenv DBUS_SYSTEM_BUS_ADDRESS unix:path=/run/missing-system-bus \
    "${gui[@]}" \
    /usr/bin/bash -se <<'PRIVATE'
set -o pipefail
ulimit -c 0
umask 077
mkdir -p /run/linx /tmp/{home,state,data,cache,config/pipewire/pipewire.conf.d}
printf 'linx:x:%s:%s:LinX:/tmp/home:/bin/bash\n' "$(id -u)" "$(id -g)" >/etc/passwd
dbus-uuidgen >/etc/machine-id
if [[ -n ${LINX_BLOOD_CONTROL:-} ]]; then
    mkdir -p /tmp/.X11-unix /var/lib/xkb /dev/dri
    chmod 1777 /tmp/.X11-unix
    cc /control.c -o /tmp/control -lXtst -lX11
fi
cat >/tmp/bus.conf <<'BUS'
<busconfig>
  <type>session</type><listen>unix:path=/run/linx/bus</listen><auth>EXTERNAL</auth>
  <policy context="default">
    <allow send_destination="*"/><allow receive_sender="*"/><allow own="*"/>
  </policy>
</busconfig>
BUS
cat >/tmp/config/pipewire/pipewire.conf.d/99-linx.conf <<'PW'
context.properties = {
  core.name = linx-m6
  module.rt = false
  module.raop = false
  module.portal = false
  module.jackdbus-detect = false
  module.x11.bell = false
}
context.objects = [
  { factory = adapter args = {
      factory.name = support.null-audio-sink
      node.name = linx_test_primary
      node.description = "Private speakers"
      media.class = Audio/Sink
      priority.session = 2000
      audio.position = [ FL FR ]
  } }
  { factory = adapter args = {
      factory.name = support.null-audio-sink
      node.name = linx_test_secondary
      node.description = "Private headset"
      media.class = Audio/Sink
      priority.session = 1000
      audio.position = [ FL FR ]
  } }
]
PW
dbus-run-session --config-file=/tmp/bus.conf -- timeout 55 /probe --ignored --exact \
    link::map::guarded::client::private_graph::native_guarded_graph --nocapture 2>&1 | tee /tmp/result
# libtest also exits successfully when the wrong executable selects zero tests.
grep -Fq 'test result: ok. 1 passed' /tmp/result
PRIVATE
