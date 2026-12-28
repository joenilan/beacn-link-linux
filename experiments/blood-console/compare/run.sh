#!/usr/bin/env bash
# Called by run.sh with its shared Blood lock held. Keep both clients on the
# same private headless compositor. Hardware rendering is opt-in.
set -euo pipefail
peer=$(realpath -e "${1:?comparison binary}")
blood=$(realpath -e "${2:?Blood paired benchmark}")
suite=${3:?suite}
case "$suite" in map|console|reopen|worker) peer_path=/gpui ;; raster) peer_path=/no-ink ;; *) exit 2 ;; esac
shift 3
cd "$(dirname "$0")"
test -x "$peer" && test -x "$blood"
out="$PWD/../build/$suite-comparison"
renderer=pixman
icd=/usr/share/vulkan/icd.d/lvp_icd.x86_64.json
tools=()
case ${LINX_COMPARE_NVIDIA:-0} in
    0) ;;
    1)
        # Private headless Sway on a single NVIDIA adapter. Driver 620
        # needs nvidia-modeset to present to Wayland even here. No DRM
        # card node, host display, home directory or sound device.
        gpu=/dev/dri/renderD128
        icd=/usr/share/vulkan/icd.d/nvidia_icd.x86_64.json
        if [[ ( $suite != worker && $suite != reopen ) || ! -f $icd || ! -c $gpu || -e /dev/nvidia1 ||
              -e /dev/dri/renderD129 || $(basename "$(realpath /sys/class/drm/renderD128/device/driver)") != nvidia ]]; then
            echo 'Hardware comparison needs worker or reopen and a single NVIDIA render node' >&2
            exit 2
        fi
        for node in /dev/nvidia0 /dev/nvidiactl /dev/nvidia-uvm /dev/nvidia-modeset "$gpu"; do
            [[ -c $node && -r $node && -w $node ]] || { echo "Unavailable $node" >&2; exit 2; }
            tools+=(--dev-bind "$node" "$node")
        done
        for dir in /proc/driver/nvidia /sys/class/drm /sys/dev/char /sys/bus/pci /sys/module/nvidia \
                   /sys/module/nvidia_drm /sys/devices/system/cpu "$(realpath -e /sys/class/drm/renderD128/device)"; do
            tools+=(--ro-bind "$dir" "$dir")
        done
        renderer=gles2
        tools+=(--setenv WLR_RENDER_DRM_DEVICE "$gpu" --setenv LINX_BENCH_NVIDIA "$(cat /sys/module/nvidia/version)")
        out="$out-nvidia"
        ;;
    *) echo 'LINX_COMPARE_NVIDIA must be 0 or 1' >&2; exit 2 ;;
esac
case ${LINX_COMPARE_ALLOCATIONS:-0} in
    0) ;;
    1)
        [[ $renderer == gles2 && $suite == worker ]] || { echo 'Allocation tracing needs the NVIDIA worker suite' >&2; exit 2; }
        tools+=(--setenv LINX_BENCH_ALLOCATIONS 1)
        out="$out-allocations"
        ;;
    *) echo 'LINX_COMPARE_ALLOCATIONS must be 0 or 1' >&2; exit 2 ;;
esac
library="${LINX_WGPU_DIR:-$HOME/git/blood-lab/tools/wgpu-native/lib}/libwgpu_native.so"
case ${LINX_COMPARE_HINT:-} in
    "") ;;
    default|memory)
        [[ $suite == worker || $suite == reopen ]] || { echo 'Memory comparison needs worker or reopen' >&2; exit 2; }
        library=$(cat ../build/wgpu-trial/library.path)
        [[ -r $library && $library == /*/libwgpu_native.so ]] || { echo 'Missing trial library' >&2; exit 2; }
        tools+=(--setenv LINX_WGPU_HINT "$LINX_COMPARE_HINT")
        out="$out-$LINX_COMPARE_HINT"
        ;;
    *) echo 'LINX_COMPARE_HINT must be default or memory' >&2; exit 2 ;;
esac
case ${LINX_COMPARE_STARTUP:-0} in
    0) ;;
    1)
        [[ $suite == reopen ]] || { echo 'Startup timing needs reopen' >&2; exit 2; }
        tools+=(--setenv LINX_BENCH_STARTUP 1 --ro-bind startup.py /startup.py)
        out="$out-startup"
        ;;
    *) echo 'LINX_COMPARE_STARTUP must be 0 or 1' >&2; exit 2 ;;
esac
case ${LINX_MAP_GPU_REUSE:-0} in
    0) ;;
    1)
        [[ $suite == reopen && ${LINX_COMPARE_STARTUP:-0} == 0 ]] || { echo 'Reuse needs a separate reopening run' >&2; exit 2; }
        tools+=(--setenv LINX_BENCH_REUSE 1)
        out="$out-reuse"
        ;;
    *) echo 'LINX_MAP_GPU_REUSE must be 0 or 1' >&2; exit 2 ;;
esac
for option in "$@"; do
    if [[ $option == --threads ]]; then out="$out-threads"; fi
done
feedback=0
if [[ " $* " == *" --feedback "* || " $* " == *" --feedback-control "* ]]; then
    [[ $suite == map || $suite == console ]] || { echo 'Feedback needs map or console' >&2; exit 2; }
    feedback=1
    out="$out-feedback"
    if [[ " $* " == *" --feedback-control "* ]]; then
        feedback=2
        out="$out-control"
    fi
fi
resumes=0
if [[ " $* " == *" --resumes "* ]]; then
    [[ $suite == map || $suite == console ]] || { echo 'Resumes needs map or console' >&2; exit 2; }
    resumes=1
    out="$out-resumes"
fi
# A separate evidence directory for longer checks or follow-up runs.
if [[ -n ${LINX_COMPARE_TAG:-} ]]; then
    [[ $LINX_COMPARE_TAG =~ ^[a-z0-9][a-z0-9-]{0,31}$ ]] || { echo 'Invalid comparison tag' >&2; exit 2; }
    out="$out-$LINX_COMPARE_TAG"
fi
mkdir -p "$out"
tmp=$(mktemp -d)
trap 'rm -r -- "$tmp"' EXIT
script=/measure.py
if (( resumes )); then
    cc -O2 -Wall -Wextra -Werror -shared -fPIC switches.c -o "$tmp/switches.so"
fi
if [[ $suite == reopen || $suite == worker ]]; then
    script="/$suite.py"
    cc -O2 -Wall -Wextra -Werror -shared -fPIC layers.c -lwayland-server -ldl -o "$tmp/layers.so"
fi
if [[ $script == /measure.py || ${LINX_COMPARE_ALLOCATIONS:-0} == 1 ]]; then
    probe=present
    flags=()
    if [[ $suite == worker ]]; then
        probe=allocations
        flags=(-DLINX_ALLOCATIONS)
    elif (( feedback )); then
        xml=${LINX_PRESENTATION_XML:-/usr/share/wayland-protocols/stable/presentation-time/presentation-time.xml}
        if [[ -z ${LINX_PRESENTATION_XML:-} && ! -f $xml ]]; then
            xml=/usr/share/qt6/wayland/protocols/presentation-time/presentation-time.xml
        fi
        wayland-scanner client-header "$xml" "$tmp/presentation-time.h"
        wayland-scanner private-code "$xml" "$tmp/presentation-time.c"
        flags=(-DLINX_FEEDBACK -I"$tmp" "$tmp/presentation-time.c" -lwayland-client)
        if (( feedback == 2 )); then flags+=(-DLINX_FEEDBACK_CONTROL); fi
    fi
    cc -O2 -Wall -Wextra -Werror -shared -fPIC present.c "${flags[@]}" -o "$tmp/$probe.so"
    cat >"$tmp/$probe.json" <<JSON
{"file_format_version":"1.1.2","layer":{
    "name":"VK_LAYER_LINX_$probe","type":"GLOBAL","api_version":"1.3.0",
    "library_path":"/probe/$probe.so","implementation_version":"1",
    "description":"Private LinX $probe probe"}}
JSON
fi
if [[ $suite == console || $suite == reopen || " $* " == *" map-drag "* ]]; then
    xml=${LINX_POINTER_XML:-/usr/share/wlr-protocols/unstable/wlr-virtual-pointer-unstable-v1.xml}
    wayland-scanner client-header "$xml" "$tmp/pointer.h"
    wayland-scanner private-code "$xml" "$tmp/wire.c"
    cc -Wall -Wextra -Werror -I"$tmp" pointer.c "$tmp/wire.c" -lwayland-client -o "$tmp/pointer"
fi
if [[ $suite == reopen || $suite == worker ]]; then
    # Both clients use fallback initials. No external app icon loading.
    tools+=(--ro-bind reopen.py /reopen.py --ro-bind renderer.py /renderer.py --tmpfs /usr/share/icons)
fi
if [[ $suite == worker ]]; then
    tools+=(--ro-bind worker.py /worker.py)
fi
for tool in sway swaymsg swaybg grim; do
    binary=$(command -v "$tool") || { echo "Missing $tool" >&2; exit 1; }
    tools+=(--ro-bind "$binary" "/tools/$tool")
done
if [[ -n ${LINX_WLROOTS:-} ]]; then
    tools+=(--ro-bind "$LINX_WLROOTS" "/tools/$(basename "$LINX_WLROOTS")")
fi
bwrap --unshare-all --die-with-parent --new-session --clearenv \
    --ro-bind /usr /usr --symlink usr/bin /bin --symlink usr/lib64 /lib64 --symlink usr/lib /lib \
    --proc /proc --dev /dev --dir /sys --tmpfs /etc --tmpfs /run --tmpfs /tmp \
    --ro-bind /etc/fonts /etc/fonts --ro-bind "$library" /wgpu/libwgpu_native.so \
    --ro-bind "$peer" "$peer_path" --ro-bind "$blood" /blood --ro-bind "$tmp" /probe \
    --ro-bind measure.py /measure.py --bind "$out" /evidence "${tools[@]}" --chdir /tmp \
    --setenv PATH /tools:/usr/bin --setenv LANG C.UTF-8 --setenv LD_LIBRARY_PATH /wgpu:/tools \
    --setenv HOME /tmp/linx --setenv XDG_RUNTIME_DIR /tmp/linx --setenv XDG_SESSION_TYPE wayland \
    --setenv LINX_BENCHMARK_PRIVATE 1 --setenv LINX_BENCH_ROOT /tmp/linx \
    --setenv DBUS_SYSTEM_BUS_ADDRESS unix:path=/run/no-system-bus \
    --setenv WLR_BACKENDS headless --setenv WLR_RENDERER "$renderer" --setenv WLR_HEADLESS_OUTPUTS 1 \
    --setenv WLR_LIBINPUT_NO_DEVICES 1 --setenv VK_DRIVER_FILES "$icd" \
    timeout -k 3 360 bash -se -- "$script" "$suite" "$@" <<'PRIVATE'
set -o pipefail
ulimit -c 0
umask 077
mkdir -p /tmp/linx /dev/dri
printf 'linx:x:%s:%s:LinX:/tmp/linx:/bin/bash\n' "$(id -u)" "$(id -g)" >/etc/passwd
dbus-uuidgen >/etc/machine-id
cat >/tmp/bus.conf <<'BUS'
<busconfig>
  <type>session</type><listen>unix:path=/tmp/linx/bus</listen><auth>EXTERNAL</auth>
  <policy context="default">
    <allow send_destination="*"/><allow receive_sender="*"/><allow own="*"/>
  </policy>
</busconfig>
BUS
script=$1
shift
exec dbus-run-session --config-file=/tmp/bus.conf -- python3 -Bu "$script" "$@"
PRIVATE
