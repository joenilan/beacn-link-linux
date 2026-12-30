#!/usr/bin/env bash
# Called by run.sh --test-reader with the shared lock held. No host X socket,
# accessibility bus, speech service, audio devices or writable mounts.
set -euo pipefail
cd "$(dirname "$0")"
binary=${1:?missing staged reader}
plasma=${2:?missing Plasma checkout}
wgpu=${LINX_WGPU_DIR:-$HOME/git/blood-lab/tools/wgpu-native/lib}
test -x "$binary"
exec bwrap --unshare-all --die-with-parent --new-session --clearenv \
 --ro-bind /usr /usr --symlink usr/bin /bin --symlink usr/lib64 /lib64 --symlink usr/lib /lib \
 --proc /proc --dev /dev --dir /sys --tmpfs /etc --tmpfs /run --tmpfs /tmp \
 --symlink /usr/bin/ld.bfd /etc/alternatives/ld \
 --ro-bind /etc/fonts /etc/fonts --ro-bind /etc/speech-dispatcher /etc/speech-dispatcher \
 --ro-bind "$binary" /console --ro-bind check-reader.py /read.py \
 --ro-bind ../../integrations/orca/orca-customizations.py /tmp/data/orca/orca-customizations.py \
 --ro-bind ../../integrations/orca/linx-apps /tmp/data/orca/linx-apps \
 --ro-bind "$plasma/scripts/native/idle/control.c" /control.c \
 --ro-bind "$wgpu/libwgpu_native.so" /wgpu/libwgpu_native.so \
 --setenv PATH /usr/bin --setenv LD_LIBRARY_PATH /wgpu --setenv XDG_RUNTIME_DIR /run/linx \
 --setenv HOME /tmp/home --setenv DISPLAY :94 --setenv XDG_SESSION_TYPE x11 --setenv GDK_BACKEND x11 \
 --setenv LANG C.UTF-8 --setenv XDG_CONFIG_HOME /tmp/config --setenv XDG_CACHE_HOME /tmp/cache \
 --setenv XDG_DATA_HOME /tmp/data \
 --setenv GSETTINGS_BACKEND memory --setenv GIO_USE_VFS local --setenv PLASMA_PRIVATE_XVFB 1 \
 --setenv VK_DRIVER_FILES /usr/share/vulkan/icd.d/lvp_icd.x86_64.json --chdir /tmp \
 --setenv DBUS_SYSTEM_BUS_ADDRESS unix:path=/run/missing \
 timeout -k 3 50 bash -se <<'PRIVATE'
set -o pipefail
ulimit -c 0
umask 077
mkdir -p /run/linx /tmp/{home,state,data,cache,config,.X11-unix,log,modules} /dev/dri /var/lib/xkb
chmod 1777 /tmp/.X11-unix
printf 'linx:x:%s:%s:LinX:/tmp/home:/bin/bash\n' "$(id -u)" "$(id -g)" >/etc/passwd
dbus-uuidgen >/etc/machine-id
cc /control.c -o /control -lXtst -lX11
cat >/tmp/bus.conf <<'BUS'
<busconfig>
  <type>session</type><listen>unix:path=/run/linx/bus</listen><auth>EXTERNAL</auth>
  <policy context="default">
    <allow send_destination="*"/><allow receive_sender="*"/><allow own="*"/>
  </policy>
</busconfig>
BUS
Xvfb :94 -screen 0 1280x800x24 -nolisten tcp -noreset -extension GLX -ac >/tmp/wm.log 2>&1 &
for i in {1..55};do if xdpyinfo >/dev/null 2>&1;then break;fi; sleep .08;done
xdpyinfo >/dev/null
dbus-run-session --config-file=/tmp/bus.conf -- bash -se <<'SESSION'
set -o pipefail
/usr/libexec/at-spi-bus-launcher --launch-immediately >/tmp/bus.log 2>&1 &
gdbus wait --session --timeout 5 org.a11y.Bus || { tail /tmp/bus.log; exit 1; }
address=$(gdbus call --session --dest org.a11y.Bus --object-path /org/a11y/bus --method org.a11y.Bus.GetAddress |cut -d"'" -f2)
[[ -n $address && $address != "$DBUS_SESSION_BUS_ADDRESS" ]]
export AT_SPI_BUS_ADDRESS="$address"
/usr/libexec/at-spi2-registryd >/tmp/registry.log 2>&1 &
gdbus wait --address "$address" --timeout 5 org.a11y.atspi.Registry
export SPEECHD_ADDRESS=unix_socket:/tmp/sp.sock SPEECHD_CMD=/bin/false ALSA_CONFIG_PATH=/tmp/alsa.conf
echo 'pcm.default { type null }' >/tmp/alsa.conf
cat >/tmp/speechd.conf <<'CONFIG'
LogLevel 5
AudioOutputMethod "alsa"
AudioALSADevice "default"
AddModule "espeak-ng" "sd_espeak-ng" "espeak-ng.conf"
DefaultModule espeak-ng
DisableAutoSpawn
CONFIG
cp /etc/speech-dispatcher/modules/espeak-ng.conf /tmp/modules/
speech-dispatcher -s -t 0 -C /tmp -L /tmp/log -P /tmp/speech.pid -c unix_socket -S /tmp/sp.sock >/tmp/sd.log 2>&1 &
for i in {1..100};do [[ -S /tmp/sp.sock ]] && break;sleep .05;done
[[ -S /tmp/sp.sock ]] || { tail /tmp/sd.log;exit 1; }
orca >/tmp/reader.log 2>&1 &
reader=$!
for i in {1..120}; do
    if grep -q 'Command sent to output module: |<speak>' /tmp/log/speech-dispatcher.log 2>/dev/null; then break; fi
    kill -0 "$reader" || { tail /tmp/reader.log; exit 1; }
    sleep .1
done
grep -q 'Command sent to output module: |<speak>' /tmp/log/speech-dispatcher.log
python3 -Bu /read.py || { tail -5 /tmp/reader.log; tail -5 /tmp/registry.log;exit 1; }
kill -0 "$reader"
SESSION
PRIVATE
