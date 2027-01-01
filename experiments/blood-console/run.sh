#!/usr/bin/env bash
# Stage Linux UI sources locally so the native linker can use wgpu-native.
set -euo pipefail
cd "$(dirname "$0")"
case "${1:---build}" in
    --build|--build-reader|--test|--test-reader|--test-primary|--bench|--check|--check-bench|--check-map|--compare-map|--compare-console|--compare-reopen|--compare-worker|--profile-mixer) mode=${1:---build} ;;
    *) echo "Usage: $0 [--check|--check-bench|--test|--test-reader|--test-primary TEST_BINARY|--bench|--build|--build-reader|--check-map|--compare-map GPUI_BINARY|--compare-console GPUI_BINARY|--compare-reopen GPUI_BINARY|--compare-worker GPUI_BINARY|--profile-mixer]" >&2; exit 2 ;;
esac
case ${LINX_COMPARE_STARTUP:-0} in
    0) ;;
    1) [[ $mode == --compare-reopen ]] || { echo "Startup timing needs --compare-reopen" >&2; exit 2; } ;;
    *) echo "LINX_COMPARE_STARTUP must be 0 or 1" >&2; exit 2 ;;
esac
case ${LINX_MAP_GPU_REUSE:-0} in
    0) ;;
    1)
        case "$mode" in
            --compare-reopen|--build|--test|--check|--test-reader|--test-primary) ;;
            *) echo "GPU reuse needs the regular console" >&2; exit 2 ;;
        esac
        [[ ${LINX_COMPARE_STARTUP:-0} == 0 ]] || { echo "Profile independent device startup separately" >&2; exit 2; }
        ;;
    *) echo "LINX_MAP_GPU_REUSE must be 0 or 1" >&2; exit 2 ;;
esac
export PATH="$PATH:$HOME/.blood/bin" BLOOD_TOOLCHAIN_AUTO=0 BLOOD_TOOLCHAIN=0.0.29
plasma=${PLASMA_DIR:-"$PWD/../../../plasma-ui"}
sdk=${BLOOD_SOURCE:-"$plasma/build/blood-$BLOOD_TOOLCHAIN"}
if [[ ! -f $sdk/pkg/ui/package.blood ]] ||
    ! grep -Eq '^[[:space:]]*version: "0\.4\.0"$' "$plasma/plasma/package.blood" ||
    ! grep -Fq "Blood $BLOOD_TOOLCHAIN " "$plasma/scripts/stage-activation"; then
    # The v0.4.0 tag has the same package version but targets Blood 0.0.28.
    echo "Set PLASMA_DIR to Plasma UI main at d8216f9 or newer and BLOOD_SOURCE to the Blood $BLOOD_TOOLCHAIN source root." >&2
    exit 1
fi
if [[ -z ${BLOOD_CC:-} && -x $HOME/git/blood-lab/tools/bin/wgpu-cc ]]; then
    export BLOOD_CC="$HOME/git/blood-lab/tools/bin/wgpu-cc"
fi
mkdir -p build "$HOME/.cache"
exec 9>"$HOME/.cache/blood-heavy.lock"
flock 9
out=${LINX_CONSOLE_OUT:-"$PWD/build"}
[[ $out == /* && -d $out ]] || { echo "Expected an absolute console build directory" >&2; exit 1; }
stage=$(mktemp -d)
trap 'rm -r -- "$stage"' EXIT
mkdir "$stage"/{pkg,meters}
cp -R "$sdk"/pkg/{abi,color,gpu,motion,svg,verify,xml} "$stage/pkg/"
adapter=()
benchmark=false
case "$mode" in --bench|--check-bench|--check-map|--compare-map|--compare-console|--profile-mixer) benchmark=true ;; esac
if [[ $mode == --compare-worker || $mode == --test-primary || ( ${LINX_WAYLAND_ACTIVATION:-0} == 1 && $benchmark == false ) ]]; then
    "$plasma/scripts/stage-activation" "$sdk" "$stage"
    adapter=(pkg/ui/wayland.blood pkg/ui/window/plasma_activation.blood pkg/ui/linux/{wayland_linux.c,wayland_stubs.c,shell_linux.c,plasma-activation.inc,plasma-xdg.h,plasma-xdg.inc})
    echo "Staged Wayland host $(cd "$stage" && sha256sum "${adapter[@]}" | sha256sum | cut -d' ' -f1)"
else
    cp -RL "$sdk/pkg/ui" "$stage/pkg/"
fi
cp -R "$plasma/plasma" workspace.blood "$stage/"
if $benchmark; then
    mkdir "$stage/console"
    cp console/{model,view,local_view,sheets,settings,mix,picker,picker_view,outputs,outputs_view,fade,monitor,access_backend,map,map_access,map_trial,map_cables,map_flow,map_layout,orbit,map_motion,map_view,map_rows,package}.blood "$stage/console/"
    cp console/monitor.c "$stage/console/"
    if [[ $mode == --compare-* || $mode == --check-map || $mode == --profile-mixer ]]; then
        cp compare/map.blood "$stage/console/main.blood"
        sed -i 's/caps: \[.Fs\]/caps: [.Stdio, .Env]/' "$stage/console/package.blood"
    else
        cp bench.blood "$stage/console/main.blood"
        sed -i 's/caps: \[.Fs\]/caps: [.Stdio]/' "$stage/console/package.blood"
    fi
else
    cp -R console "$stage/"
    if (( ${#adapter[@]} )); then
        cp adapters/wayland.blood "$stage/console/activation_backend.blood"
    fi
    # The Linux host exposes only the fullscreen request publicly. Add
    # the read-only configure query to a private copy of this exact host.
    linux="$stage/pkg/ui/linux"
    (cd "$linux" && sha256sum --check --status <<'HASHES'
1c810868660e3078486dae456fd91c467411927f53f597f8a9e4c3db4e2a4a0a  shell_linux.c
5dd2ecd955d6de3fa4ae162cb1d87956d011da44806ecc4d412aea7749949fd5  shell_linux.h
HASHES
    ) || { echo "Unsupported Blood Linux host for Sound Map geometry" >&2; exit 1; }
    # Honor the offline mixer's IDLE_POLL_MS on the verified window host.
    # Keep the stock cap for all other waits. The SDK still shortens this
    # for keyboard repeat, compositor ticks, queued events and fd wakes.
    sed -i '/^        int timeout = !empty ? 0 : (wait_ms > 2000u ? 2000 : (int)wait_ms);$/a\        if (empty \&\& !s->dead \&\& wait_ms == 2147483647u) timeout = (int)wait_ms;' "$linux/shell_linux.c"
    grep -Fq 'if (empty && !s->dead && wait_ms == 2147483647u) timeout = (int)wait_ms;' "$linux/shell_linux.c" ||
        { echo "Unsupported Blood Linux poll loop" >&2; exit 1; }
    cp adapters/map_geometry.inc "$linux/linx-map-geometry.inc"
    printf '\n#include "linx-map-geometry.inc"\n' >> "$linux/shell_linux.c"
    if (( ! ${#adapter[@]} )); then adapter+=(pkg/ui/linux/shell_linux.c); fi
    adapter+=(pkg/ui/linux/{shell_linux.h,linx-map-geometry.inc})
    # Stage the unified toolbar on the verified Linux host only. Its
    # Wayland source may already include Plasma's activation adapter.
    (cd "$sdk/pkg/ui/linux" && sha256sum --check --status <<'HASHES'
3dae538062725fd546ff6377f243a57b6b513c20783d374a32fd65c3e8c7de52  wayland_linux.c
e0c2083f8967c94ae3298a19e558219376927ee59dca772be75716a352bc6a11  x11_linux.c
HASHES
    ) || { echo "Unsupported Blood Linux host for window controls" >&2; exit 1; }
    python3 -B adapters/stage_window.py "$stage"
    adapter+=(pkg/ui/linux/{wayland_linux.c,x11_linux.c,linx-window.inc})
    if [[ ${LINX_COMPARE_STARTUP:-0} == 1 ]]; then
        python3 -B compare/startup.py "$stage"
        adapter+=(pkg/ui/linux/wgpu_linux.c)
    fi
    if [[ ${LINX_MAP_GPU_REUSE:-0} == 1 ]]; then
        python3 -B adapters/stage_map_gpu.py "$stage"
        adapter+=(pkg/ui/linux/{ui_linux.h,wgpu_linux.c,wayland_linux.c,linx-map-device.inc,linx-map-parent.inc})
        echo "Staged Sound Map device reuse"
    fi
    # 0.0.29 has a text-input-v3 implementation but omits its optional
    # bindings. Generate both files together, only inside the temporary UI.
    protocol=text-input-unstable-v3
    xml=${LINX_TEXT_INPUT_XML:-}
    if [[ -z $xml ]]; then
        for candidate in /usr/share/wayland-protocols/unstable/text-input/$protocol.xml \
                         /usr/share/qt6/wayland/protocols/text-input/v3/$protocol.xml; do
            if [[ -r $candidate ]]; then xml=$candidate; break; fi
        done
    fi
    if [[ -n $xml ]] && command -v wayland-scanner >/dev/null; then
        wayland-scanner client-header "$xml" "$linux/third_party/$protocol-client-protocol.h"
        wayland-scanner private-code "$xml" "$linux/third_party/$protocol-protocol.c"
        adapter+=(pkg/ui/linux/third_party/"$protocol"-{client-protocol.h,protocol.c})
        echo "Wayland text-input-v3 staged"
    elif [[ -n ${LINX_TEXT_INPUT_XML:-} ]]; then
        echo "LINX_TEXT_INPUT_XML requires wayland-scanner" >&2
        exit 1
    else
        echo "Wayland text-input-v3 unavailable (need protocol XML and wayland-scanner)" >&2
    fi
    echo "LinX host inputs $(cd "$stage" && sha256sum "${adapter[@]}" | sha256sum | cut -d' ' -f1)"
fi
# The reopen and worker suites keep console/main.blood and its real window lifecycle.
runner="$PWD/compare/run.sh"
if [[ $mode == --compare-* ]]; then
    gpui=$(realpath -e "${2:?pass the release GPUI perf-harness executable}")
elif [[ $mode == --test-primary ]]; then
    primary_test=$(realpath -e "${2:?pass the compiled GPUI graphical test executable}")
    focus_test="$PWD/check-focus.sh"
fi
# Match the version shown by the Rust desktop in this checkout.
desktop_version=$(sed -n 's/^version = "\([^"]*\)"$/\1/p' ../../app-gpui/Cargo.toml)
[[ $desktop_version =~ ^[0-9]+\.[0-9]+\.[0-9]+(-beta\.[0-9]+)?$ ]] || { echo "Missing LinX desktop version" >&2; exit 1; }
printf 'namespace console\nconst DESKTOP_VERSION: str = "%s"\n' "$desktop_version" > "$stage/console/version.blood"
cp ../blood-meter/*.blood "$stage/meters/"
if [[ $mode == --test || $mode == --test-reader || $mode == --build-reader ]]; then
    # Only the optional bridge announces map navigation. Exercise the same
    # cursor in the offline suite without bringing ATK into regular builds.
    cp adapters/map_voice.blood "$stage/console/"
fi
if [[ $mode == --test-reader || $mode == --build-reader ]]; then
    plasma=$(realpath -e "$plasma")
    cp -R "$plasma/linux/atspi" "$stage/atspi"
    # The reader test needs native range readback, which a button cannot provide.
    if ! grep -Fxq '#define PLASMA_ATSPI_SLIDER_VALUE_V1 1' "$stage/atspi/slider.h" 2>/dev/null; then
        echo "The Orca test needs Plasma's complete linux/atspi bridge with PLASMA_ATSPI_SLIDER_VALUE_V1. Check PLASMA_DIR." >&2
        exit 1
    fi
    cp adapters/atspi.blood "$stage/console/access_backend.blood"
    sed -i 's/members: \[/members: ["atspi",/' "$stage/workspace.blood"
    sed -i '/deps: \[/a\        Dep { name: "plasma.atspi", allow_ffi: true }' "$stage/console/package.blood"
    sed -i 's/, source: \.Blood//g; s/, allow_callbacks: \["blood_ui_live_relayout_cb"\]//g' "$stage/atspi/package.blood"
    # Grant only the entry point and its two Wayland window helpers access
    # to the optional service. The input and presentation logic is shared.
    sed -i '/ui.WaylandHost.*MonitorHost }/s/MonitorHost }/MonitorHost, plasma.atspi.Host }/' "$stage/console/main.blood"
    export PLASMA_TEST_CC="${BLOOD_CC:?set BLOOD_CC to the wgpu compiler wrapper}"
    export BLOOD_CC="$plasma/scripts/native/atspi/cc" PLASMA_UI_INCLUDE="$stage/pkg/ui"
    reader_test="$PWD/check-reader.sh"
fi
cd "$stage"
# Identify the whole trial package before adapting its manifest for staging.
package_hash=$(cd plasma && sha256sum *.blood | sha256sum | cut -d" " -f1)
echo "Plasma package $package_hash"
# A local workspace member inherits the compiler pin and needs no external grants.
sed -i '/toolchain:/d' meters/package.blood
sed -i 's/, source: \.Blood//g; s/, allow_callbacks: \["blood_ui_live_relayout_cb"\]//' plasma/package.blood
blood --version
case "$mode" in
    --check|--check-bench|--check-map) blood check console; blood lint console ;;
    --profile-mixer)
        blood check console
        blood lint console
        blood build console.main --release -o "$stage/full"
        # Discard only Level's strokes after its painter runs. Keep the
        # canvas, bounds, sample processing and the rest of the UI intact.
        level=plasma/level.blood
        [[ $(grep -c 'if s.hold is .Some(n) { level_marker' "$level") == 1 ]] || {
            echo 'Plasma Level changed. Check the diagnostic stroke reset.' >&2; exit 1
        }
        sed -i '/if s.hold is .Some(n) { level_marker/a\        c.begin()' "$level"
        blood check console
        blood lint console
        blood build console.main --release -o "$stage/no-ink"
        sha256sum "$stage/full" "$stage/no-ink" "$level"
        "$runner" "$stage/no-ink" "$stage/full" raster "${@:2}"
        ;;
    --compare-map|--compare-console|--compare-reopen|--compare-worker)
        blood check console
        blood lint console
        blood build console.main --release -o "$stage/paired-map"
        sha256sum "$stage/paired-map" "$gpui"
        "$runner" "$gpui" "$stage/paired-map" "${mode#--compare-}" "${@:3}"
        ;;
    --test) blood test console ;;
    --test-primary)
        blood check console
        blood lint console
        blood build console.main --release -o "$stage/linx-console"
        sha256sum "$stage/linx-console" "$primary_test"
        # check-focus owns the same lock during the virtual KWin session.
        flock -u 9
        LINX_EXPECT_GPU_REUSE=${LINX_MAP_GPU_REUSE:-0} "$focus_test" --primary "$primary_test" "$stage/linx-console"
        ;;
    --test-reader|--build-reader)
        echo "Plasma AT-SPI inputs $(sha256sum atspi/* | sha256sum | cut -d' ' -f1)"
        blood check console
        blood lint console
        blood build console.main --release -o "$stage/reader"
        sha256sum "$stage/reader"
        "$reader_test" "$stage/reader" "$plasma"
        if [[ $mode == --build-reader ]]; then
            install -m 700 "$stage/reader" "$out/linx-console-reader"
            echo "Verified reader build: $out/linx-console-reader"
        fi
        ;;
    --bench)
        blood build console.main --release -o "$stage/measure"
        "$stage/measure"
        ;;
    --build)
        blood build console.main --release -o "$out/linx-console"
        echo "$package_hash" > "$out/plasma.sha256"
        sha256sum plasma/*.blood console/*.blood console/monitor.c meters/*.blood workspace.blood "${adapter[@]}" > "$out/sources.sha256"
        ;;
esac
