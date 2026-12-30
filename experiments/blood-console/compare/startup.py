"""Trace the first Wayland frame of each private Blood window."""
import hashlib
from pathlib import Path
import statistics
import sys

GPU_SHA = "1f11d9bb31898c650e35298c1d50113e1968fa70fc6e447b5fa5ffe32689ce92"
PREFIX = "LINX_OPEN_V1 "
# Marks are taken immediately before these statements. Store them in the
# renderer until present returns so no file I/O delays the timed work.
MARKS = {
    "configured": "    g->headless = !surf || surf->kind == UI_SURFACE_HEADLESS;",
    "surface": "    WGPURequestAdapterOptions aopts = WGPU_REQUEST_ADAPTER_OPTIONS_INIT;",
    "adapter": "    // A device allows textures up to 8192 pixels a side unless asked for more.",
    "device": "    g->queue = wgpuDeviceGetQueue(g->device);",
    "text": "    WGPUShaderSourceWGSL wgsl = WGPU_SHADER_SOURCE_WGSL_INIT;",
    "shader": "    // Group 0, every pipeline:",
    "layouts": "    g->quad_pso = make_pso(",
    "pipelines": "    return g->tri_pso && g->quad_pso",
    "resources": "    return g->frame_bg && g->quads",
    "scene": "    uint32_t ic_prefix = g->icon_run_prefix;",
    "swapchain": "    bool sidebar = isfinite(sidebar_w_pt)",
    "prepare": "    WGPUTextureView view = acquire(g, &frame_tex);",
    "acquire": "    WGPUTextureView view = acquire(g, &frame_tex);\n",  # placed after this line
    "encode": "    wgpuQueueSubmit(g->queue, 1, &cb);\n    wgpuCommandBufferRelease(cb);\n    bool presented",
    "submit": "            presented = wgpuSurfacePresent(g->surface)",
}


def insert(source, needle, added):
    if source.count(needle) != 1:
        raise ValueError(f"unexpected renderer layout near {needle!r}")
    return source.replace(needle, added + needle)


def instrument(src):
    src = insert(src, "    uint32_t            icon_run_prefix;",
                 f"    uint64_t linx_open[{len(MARKS)}];\n    bool linx_logged;\n")
    for i, (name, needle) in enumerate(MARKS.items()):
        stamp = f"    if (!g->linx_logged) g->linx_open[{i}] = now_ns();\n"
        if name == "acquire":
            if src.count(needle) != 1:
                raise ValueError("unexpected acquire call")
            src = src.replace(needle, needle + stamp)
        else:
            src = insert(src, needle, stamp)
    fmt = PREFIX + " ".join(["%llu"] * (len(MARKS)+1))
    args = ", ".join(f"(unsigned long long)g->linx_open[{i}]" for i in range(len(MARKS)))
    return insert(src, "    if (!is_device_lost(g)) wgpuDevicePoll(g->device, g->headless, NULL);",
                  '    if (presented && !g->linx_logged) {\n'
                  '        g->linx_logged = true;\n'
                  f'        fprintf(stderr, "{fmt}\\n", {args}, (unsigned long long)t1);\n'
                  '    }\n')


def stage(directory):
    # Only operate on a fresh workspace staged by the LinX launcher.
    directory = directory.resolve()
    target = directory / "pkg/ui/linux/wgpu_linux.c"
    if (target.resolve() != target or not (directory / "console/main.blood").is_file()
            or not (directory / "pkg/ui/linux/linx-map-geometry.inc").is_file()):
        raise ValueError("expected a private LinX build workspace")
    raw = target.read_bytes()
    if hashlib.sha256(raw).hexdigest() != GPU_SHA:
        raise ValueError("unsupported Blood renderer for opening diagnostics")
    target.write_text(instrument(raw.decode()))


def add_timings(lines, events, records):
    marks = [[int(value) for value in line[len(PREFIX):].split()]
             for line in lines if line.startswith(PREFIX)]
    if len(marks) != len(records)+1:
        raise ValueError("expected one device trace per window including the mixer")
    for stamps in marks:
        if len(stamps) != len(MARKS)+1 or stamps[0] <= 0 or stamps != sorted(stamps):
            raise ValueError("invalid first-frame timestamps")
    for cycle, stamps in zip(records, marks[1:], strict=True):
        layer = [(ns, event) for ns, gen, role, event in events
                 if gen == cycle["generation"] and role == "L"]
        created, first = layer[0][0], layer[1][0]
        if not (marks[0][-1] < created <= stamps[0] and stamps[-2] <= first
                and max(first, stamps[-1]) < layer[-1][0]):
            raise ValueError("first frame does not match overlay lifetime")
        # Presentation returns and the compositor's commit are asynchronous.
        # End the additive timeline at the same server event as check_cycle.
        offsets = [v-created for v in stamps[:-1]] + [first-created]
        cycle["startup_ns"] = dict(zip([*MARKS, "server"], offsets, strict=True))
        cycle["present_call_ns"] = stamps[-1]-stamps[-2]


def warm_medians(records):
    groups = {}
    for cycle in records[1:]:
        previous = 0
        for name in (*MARKS, "server"):
            stamp = cycle["startup_ns"][name]
            groups.setdefault(name, []).append(stamp-previous)
            previous = stamp
    return {key: round(statistics.median(values)/1e6, 3) for key, values in groups.items()}


if __name__ == "__main__":
    stage(Path(sys.argv[1]))
