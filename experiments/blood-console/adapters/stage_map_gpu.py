"""Enable mixer device reuse in a private, pinned Blood workspace."""
import hashlib
from pathlib import Path
import shutil
import sys


def replace_once(source, old, new):
    if source.count(old) != 1:
        raise ValueError(f"unexpected host layout near {old!r}")
    return source.replace(old, new)


def stage(root):
    root = root.resolve()
    linux = root / "pkg/ui/linux"
    gpu = linux / "wgpu_linux.c"
    header = linux / "ui_linux.h"
    wayland = linux / "wayland_linux.c"
    shell = linux / "shell_linux.c"
    main = root / "console/main.blood"
    if (not (linux / "linx-map-geometry.inc").is_file()
            or any(p.resolve() != p for p in (gpu, header, wayland, shell, main))):
        raise ValueError("expected a private LinX build workspace")
    for path, digest in (
        (gpu, "7dedba8107602987fc8f1f6aa7805bce5100cd2d0f02ec713e951b79197f0dd7"),
        (header, "3d8797a03c00c89498f1308ec3109e5b4de44b9123117d46a2c94ff7bc003aff"),
    ):
        if hashlib.sha256(path.read_bytes()).hexdigest() != digest:
            raise ValueError(f"unsupported Blood 0.0.30 host file {path.name}")

    # The launcher already pins the Wayland host before staging activation.
    # Mark only an actual layer-shell overlay, never the xdg or X11 fallback.
    h = replace_once(header.read_text(), "} UiSurface;", "    bool linx_overlay;\n} UiSurface;")
    opening = "    s->gpu = ui_gpu_create(&sd, s->w_pt, s->h_pt, effective_scale(s));"
    wl = replace_once(wayland.read_text(), opening, """
    sd.linx_overlay = reg->surface && reg->request.layer == ZWLR_LAYER_SHELL_V1_LAYER_OVERLAY;
""" + opening)
    app = replace_once(main.read_text(), "pub extern service MonitorHost {", """pub extern service MonitorHost {
    fn map_parent(handle: u64) -> i32 = "linx_monitor_map_parent" """.rstrip())
    app = replace_once(app, "needs { ui.WindowHost, ui.WaylandHost } {\n    if parent.has_cap",
                       "needs { ui.WindowHost, ui.WaylandHost, MonitorHost } {\n    if parent.has_cap")
    app = replace_once(app, "        let layer = ui.Window.open_layer(",
                       "        let _ = MonitorHost.map_parent(parent.host_handle())\n"
                       "        let layer = ui.Window.open_layer(")
    app = replace_once(app, "        if layer.uses_layer_shell()",
                       "        let _ = MonitorHost.map_parent(0)\n        if layer.uses_layer_shell()")

    src = replace_once(gpu.read_text(), "static void choose_surface_format(",
                       "static bool choose_surface_format(")
    src = replace_once(src, "g->adapter, &caps) != WGPUStatus_Success) return;",
                       "g->adapter, &caps) != WGPUStatus_Success) return false;")
    src = replace_once(src, "    wgpuSurfaceCapabilitiesFreeMembers(caps);\n}",
                       "    wgpuSurfaceCapabilitiesFreeMembers(caps);\n"
                       "    return pick != WGPUTextureFormat_Undefined;\n}")
    point = "UiGpu *ui_gpu_create(const UiSurface *surf, uint32_t width_pt, uint32_t height_pt, float scale) {\n    UiGpu *g = calloc"
    src = replace_once(src, point, '#if UI_LINUX_HAS_SHELL\n#include "linx-map-device.inc"\n#endif\n\n' + point)
    request = "    WGPURequestAdapterOptions aopts = WGPU_REQUEST_ADAPTER_OPTIONS_INIT;"
    src = replace_once(src, request, """#if UI_LINUX_HAS_SHELL
    if (surf && surf->kind == UI_SURFACE_WAYLAND && surf->linx_overlay && linx_try_mixer_device(g)) {
        g->text = ui_text_create(g->scale);
        if (!g->text || !make_resources(g) || is_device_lost(g)) {
            ui_gpu_destroy(g);
            return NULL;
        }
        if (getenv("LINX_BENCHMARK_PRIVATE")) fputs("LINX_MAP_SHARED\\n", stderr);
        return g;
    }
#endif
""" + request)
    for name in ("device", "parent"):
        shutil.copyfile(Path(__file__).with_name(f"map_{name}.inc"), linux / f"linx-map-{name}.inc")
    shell.write_text(shell.read_text() + '\n#include "linx-map-parent.inc"\n')
    header.write_text(h)
    wayland.write_text(wl)
    main.write_text(app)
    gpu.write_text(src)


if __name__ == "__main__":
    stage(Path(sys.argv[1]))
