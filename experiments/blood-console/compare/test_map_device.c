// Exercise the staged parent lookup and reference ownership without a GPU.
#include <assert.h>
#include <stdbool.h>
#include <stdint.h>
#include <stddef.h>

enum { UI_SURFACE_WAYLAND = 1, WGPUTextureFormat_BGRA8UnormSrgb = 2,
       WGPUCompositeAlphaMode_Auto = 0 };

typedef struct {
    unsigned refs;
    bool lost;
} Handle;

typedef struct {
    Handle *adapter, *device, *device_lost, *queue, *shader;
    Handle *frame_bgl, *image_bgl, *frame_pl, *image_pl;
    Handle *quad_pso, *vibrancy_pso, *glyph_pso, *tri_pso, *stroke_pso, *image_pso;
    int instance, view_fmt, surface_fmt, alpha_mode, panel_alpha_mode;
} UiGpu;

typedef struct {
    bool dead, is_panel, core;
    int kind;
    UiGpu *gpu;
} LinuxShell;

static LinuxShell shell;
static bool compatible;
static int format;
static bool lose_during_probe;
static bool ui_shell_core_is_closing(bool *closing) { return *closing; }
static bool is_device_lost(UiGpu *g) { return g->device_lost->lost; }
static bool choose_surface_format(UiGpu *g, int kind) {
    assert(g->adapter == shell.gpu->adapter && kind == UI_SURFACE_WAYLAND);
    if (lose_during_probe) shell.gpu->device_lost->lost = true;
    g->surface_fmt = g->view_fmt = format;
    g->panel_alpha_mode = 3;
    return compatible;
}
static Handle *device_lost_retain(Handle *h) { h->refs++; return h; }
#define DEFINE_REF(type) static void wgpu##type##AddRef(Handle *h) { h->refs++; }
DEFINE_REF(Adapter)
DEFINE_REF(Device)
DEFINE_REF(Queue)
DEFINE_REF(ShaderModule)
DEFINE_REF(BindGroupLayout)
DEFINE_REF(PipelineLayout)
DEFINE_REF(RenderPipeline)

#define UI_LINUX_HAS_SHELL 1
#define UI_LINUX_HAS_WGPU 1
#define BORROW_SHELL(s, handle) LinuxShell *s = (handle) == 41 ? &shell : NULL
#include "../adapters/map_parent.inc"
#include "../adapters/map_device.inc"

static void refuse(UiGpu *map, uint64_t handle) {
    linx_monitor_map_parent(handle);
    assert(!linx_try_mixer_device(map));
    assert(!map->adapter && !map->device && !map->device_lost && !map->queue);
    assert(map->panel_alpha_mode == WGPUCompositeAlphaMode_Auto);
    assert(!linx_try_mixer_device(map));
}

int main(void) {
    Handle handles[15] = {0};
    UiGpu mixer = {
        .adapter = handles, .device = handles+1, .device_lost = handles+2,
        .queue = handles+3, .shader = handles+4, .frame_bgl = handles+5,
        .image_bgl = handles+6, .frame_pl = handles+7, .image_pl = handles+8,
        .quad_pso = handles+9, .vibrancy_pso = handles+10, .glyph_pso = handles+11,
        .tri_pso = handles+12, .stroke_pso = handles+13, .image_pso = handles+14,
        .instance = 1, .view_fmt = WGPUTextureFormat_BGRA8UnormSrgb,
    };
    UiGpu map = {.instance = 1, .view_fmt = mixer.view_fmt};
    shell = (LinuxShell){.kind = UI_SURFACE_WAYLAND, .gpu = &mixer};
    compatible = true;
    format = mixer.view_fmt;
    refuse(&map, 0);
    refuse(&map, 40);
    shell.dead = true; refuse(&map, 41); shell.dead = false;
    shell.core = true; refuse(&map, 41); shell.core = false;
    shell.is_panel = true; refuse(&map, 41); shell.is_panel = false;
    shell.kind = 0; refuse(&map, 41); shell.kind = UI_SURFACE_WAYLAND;
    map.instance = 2; refuse(&map, 41); map.instance = 1;
    mixer.device_lost->lost = true; refuse(&map, 41); mixer.device_lost->lost = false;
    compatible = false; refuse(&map, 41); compatible = true;
    format++; refuse(&map, 41); format--;
    lose_during_probe = true; refuse(&map, 41); lose_during_probe = false;
    mixer.device_lost->lost = false;
    for (size_t i = 0; i < 15; i++) assert(handles[i].refs == 0);
    linx_monitor_map_parent(41);
    linx_monitor_map_parent(0);
    assert(!linx_try_mixer_device(&map));
    linx_monitor_map_parent(41);
    assert(linx_try_mixer_device(&map));
    assert(!linx_try_mixer_device(&map));
    assert(map.panel_alpha_mode == 3 && !mixer.panel_alpha_mode);
    for (size_t i = 0; i < 15; i++) assert(handles[i].refs == 1);
    mixer.device_lost->lost = true;
    assert(is_device_lost(&map));
    return 0;
}
