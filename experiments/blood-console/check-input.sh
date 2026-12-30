#!/usr/bin/env bash
# Both the input method and clipboard live only in the private namespace.
set -euo pipefail
cd "$(dirname "$0")"
xml=$(realpath -e "${1:?pass the wlroots input-method-unstable-v2.xml}")
wgpu=${LINX_WGPU_DIR:-$HOME/git/blood-lab/tools/wgpu-native/lib}
tmp=$(mktemp -d)
trap 'rm -r -- "$tmp"' EXIT
wayland-scanner client-header "$xml" "$tmp/ime.h"
wayland-scanner private-code "$xml" "$tmp/ime.c"
cc -std=gnu11 -Wall -Werror -I"$tmp" input-test.c "$tmp/ime.c" -lwayland-client -o "$tmp/ime"
tools=()
for tool in sway swaymsg wtype wl-paste; do
    tools+=(--ro-bind "$(command -v "$tool")" "/tools/$tool")
done
# Optional local wlroots for a standalone Sway binary.
if [[ -n ${LINX_WLROOTS:-} ]]; then
    tools+=(--ro-bind "$LINX_WLROOTS" "/tools/$(basename "$LINX_WLROOTS")")
fi
exec 9>"$HOME/.cache/blood-heavy.lock"
flock 9
bwrap --unshare-all --die-with-parent --new-session --clearenv \
    --ro-bind /usr /usr --symlink usr/bin /bin --symlink usr/lib64 /lib64 --symlink usr/lib /lib \
    --proc /proc --dev /dev --dir /sys --tmpfs /etc --tmpfs /run --tmpfs /tmp \
    --ro-bind /etc/fonts /etc/fonts --ro-bind "$wgpu/libwgpu_native.so" /wgpu/libwgpu_native.so \
    --ro-bind build/linx-console /linx-console --ro-bind "$tmp/ime" /ime "${tools[@]}" --chdir /tmp \
    --setenv PATH /tools:/usr/bin --setenv LANG C.UTF-8 --setenv HOME /tmp/home \
    --setenv XDG_RUNTIME_DIR /run/linx --setenv XDG_SESSION_TYPE wayland \
    --setenv WLR_BACKENDS headless --setenv WLR_RENDERER pixman --setenv WLR_HEADLESS_OUTPUTS 1 \
    --setenv WLR_LIBINPUT_NO_DEVICES 1 --setenv LINX_PRIVATE_IME 1 \
    --setenv VK_DRIVER_FILES /usr/share/vulkan/icd.d/lvp_icd.x86_64.json \
    --setenv LD_LIBRARY_PATH /wgpu:/tools timeout -k 2 26 bash -se <<'PRIVATE'
set -o pipefail
umask 077
mkdir -p /run/linx /tmp/home
printf 'linx:x:%s:%s:LinX:/tmp/home:/bin/bash\n' "$(id -u)" "$(id -g)" >/etc/passwd
cat >/tmp/sway.conf <<'CONF'
output * mode 940x632
default_border none
for_window [title="LinX.*"] floating enable, move position center
focus_follows_mouse no
xwayland disable
CONF
sway --unsupported-gpu -c /tmp/sway.conf >/tmp/wm.log 2>&1 &
wm=$!
trap 'rc=$?; if ((rc)); then tail -10 /tmp/wm.log; cat /tmp/ime.log /tmp/app.log 2>/dev/null; fi; exit "$rc"' EXIT
for i in {1..80}; do
    WAYLAND_DISPLAY=$(find /run/linx -name 'wayland-*' -type s -printf '%f' -quit)
    SWAYSOCK=$(find /run/linx -name 'sway-ipc*' -type s -print -quit)
    [[ -n $WAYLAND_DISPLAY && -n $SWAYSOCK ]] && break
    kill -0 "$wm"
    sleep .08
done
export WAYLAND_DISPLAY SWAYSOCK
wayland-info >/tmp/globals
grep -q "interface: 'zwp_input_method_manager_v2'" /tmp/globals
grep -q "interface: 'zwp_text_input_manager_v3'" /tmp/globals
/ime >/tmp/ime.log 2>&1 &
im=$!
waitline() {
    for i in {1..60}; do
        if grep -qx "$1" /tmp/ime.log; then return; fi
        kill -0 "$im"
        sleep .08
    done
    echo "Missing IME event $1"
    return 1
}
waitline ready
/linx-console >/tmp/app.log 2>&1 &
app=$!
for i in {1..60}; do
    if swaymsg -t get_tree -r | grep -q 'LinX · Offline console'; then break; fi
    kill -0 "$app"
    sleep .1
done
key() { wtype -s 150 "$@" -s 110; sleep .15; }
copycheck() {
    # wtype assigns successive symbols synthetic keycodes in a sparse
    # keymap. Blood 0.0.28 can remap the second Ctrl chord as a US key.
    # Give each shortcut its own keymap, then check the actual selection.
    key -M ctrl -k a -m ctrl
    key -M ctrl -k c -m ctrl
    [[ $(timeout 3 wl-paste --no-newline) == "$1" ]]
}
key -M ctrl -k f -m ctrl
waitline preedit
touch /tmp/commit
waitline committed
copycheck Firefox
echo 'PASS picker IME preedit replaced by Firefox'
key -k BackSpace
key -k dead_acute -s 200 -k e
copycheck é
echo 'PASS picker dead acute plus e composed as é'
swaymsg '[title="LinX.*"] kill' >/dev/null
wait "$app"
wait "$im"
swaymsg exit >/dev/null 2>&1 || true
wait "$wm"
PRIVATE
