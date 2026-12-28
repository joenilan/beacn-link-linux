#!/usr/bin/env bash
# A real compositor without layer shell or activation. The child can see
# neither the host's displays nor its devices, bus, config or audio sockets.
set -euo pipefail
cd "$(dirname "$0")"
probe=$(realpath -e "${1:?pass the blood-control core test executable}")
wgpu=${LINX_WGPU_DIR:-$HOME/git/blood-lab/tools/wgpu-native/lib}
exec 9>"$HOME/.cache/blood-heavy.lock"
flock 9
exec bwrap --unshare-all --die-with-parent --new-session --clearenv \
    --ro-bind /usr /usr --symlink usr/bin /bin --symlink usr/lib64 /lib64 --symlink usr/lib /lib \
    --proc /proc --dev /dev --dir /sys --tmpfs /etc --tmpfs /run --tmpfs /tmp \
    --ro-bind /etc/fonts /etc/fonts --ro-bind "$probe" /probe \
    --ro-bind "$wgpu/libwgpu_native.so" /wgpu/libwgpu_native.so \
    --ro-bind build/linx-console /linx-console \
    --ro-bind "$(command -v cage)" /tools/cage --ro-bind "$(command -v wtype)" /tools/wtype \
    --ro-bind "$(command -v wlrctl)" /tools/wlrctl --chdir /tmp \
    --setenv PATH /tools:/usr/bin --setenv LANG C.UTF-8 --setenv HOME /tmp/home \
    --setenv XDG_RUNTIME_DIR /run/linx --setenv XDG_SESSION_TYPE wayland \
    --setenv WLR_BACKENDS headless --setenv WLR_RENDERER pixman --setenv WLR_HEADLESS_OUTPUTS 1 \
    --setenv VK_DRIVER_FILES /usr/share/vulkan/icd.d/lvp_icd.x86_64.json \
    --setenv LD_LIBRARY_PATH /wgpu --setenv LINX_PRIVATE_CAGE 1 \
    --setenv LINX_BLOOD_CONTROL /linx-console \
    bash -se <<'PRIVATE'
set -o pipefail
umask 077
mkdir -p /run/linx /tmp/home
printf 'linx:x:%s:%s:LinX:/tmp/home:/bin/bash\n' "$(id -u)" "$(id -g)" >/etc/passwd
cat > /tmp/client <<'CLIENT'
set -euo pipefail
unset DISPLAY
wayland-info >/tmp/globals
grep -q "interface: 'xdg_wm_base'" /tmp/globals
if grep -Eq "interface: '(zwlr_layer_shell_v1|xdg_activation_v1)'" /tmp/globals; then exit 1; fi
/probe --ignored --exact link::map::guarded::client::shortcut::activation::tests::private_missing_activation \
    --nocapture 2>&1 | tee /tmp/log
grep -q 'test result: ok. 1 passed' /tmp/log
echo 'PASS missing activation leaves both destinations with the primary'
unset LINX_BLOOD_CONTROL
/linx-console &
app=$!
console='title:LinX · Offline console'
map='title:LinX · Sound Map'
await_window() {
    for i in {1..50}; do
        if wlrctl toplevel find "$@" >/dev/null; then return; fi
        kill -0 "$app"
        sleep .1
    done
    wlrctl toplevel list
    exit 1
}
await_window "$console" state:active
for pass in 1 2; do
    sleep .35
    # Dismissal restores focus to the opener.
    if [[ $pass == 1 ]]; then wtype -s 150 -k Tab -s 100; fi
    wtype -s 150 -k Return -s 100
    await_window "$map" state:active
    await_window "$map" state:fullscreen
    sleep .5
    [[ $(wlrctl toplevel list | grep -c 'LinX · Sound Map') == 1 ]]
    wtype -s 150 -k Escape -s 100
    await_window "$console" state:active
    if wlrctl toplevel find "$map"; then exit 1; fi
    echo "PASS fullscreen Sound Map and Escape on Cage, opening $pass"
done
wlrctl toplevel close "$console"
wait "$app"
touch /tmp/passed
CLIENT
timeout -k 2 30 cage -- bash /tmp/client
test -e /tmp/passed
PRIVATE
