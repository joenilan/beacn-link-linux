// Included in wgpu_linux.c for the LinX Wayland overlay only. The parent
// and overlay draw serially on the same UI thread. Each keeps its own
// surface, swapchain, alpha mode, text state, atlas, images and buffers.
extern bool linx_try_mixer_device(UiGpu *map);

bool linx_copy_device(UiGpu *map, UiGpu *mixer) {
    if (!mixer || !mixer->device || !mixer->queue || !mixer->device_lost
        || mixer->instance != map->instance || is_device_lost(mixer)) return false;

    // Probe this surface against the existing adapter. The pipeline color
    // target must match. On refusal leave the independent setup untouched.
    map->adapter = mixer->adapter;
    if (!choose_surface_format(map, UI_SURFACE_WAYLAND) ||
        map->view_fmt != mixer->view_fmt || is_device_lost(mixer)) {
        map->adapter = NULL;
        map->surface_fmt = map->view_fmt = WGPUTextureFormat_BGRA8UnormSrgb;
        map->alpha_mode = map->panel_alpha_mode = WGPUCompositeAlphaMode_Auto;
        return false;
    }

    // Every retained handle has its corresponding release in the existing
    // ui_gpu_destroy. Retain the callback's latch until after those releases.
    map->device_lost = device_lost_retain(mixer->device_lost);
    wgpuAdapterAddRef(map->adapter);
#define LINX_RETAIN(field, type) do {             \
    map->field = mixer->field;                    \
    wgpu##type##AddRef(map->field);               \
} while (0)
    LINX_RETAIN(device, Device);
    LINX_RETAIN(queue, Queue);
    LINX_RETAIN(shader, ShaderModule);
    LINX_RETAIN(frame_bgl, BindGroupLayout);
    LINX_RETAIN(image_bgl, BindGroupLayout);
    LINX_RETAIN(frame_pl, PipelineLayout);
    LINX_RETAIN(image_pl, PipelineLayout);
    LINX_RETAIN(quad_pso, RenderPipeline);
    LINX_RETAIN(vibrancy_pso, RenderPipeline);
    LINX_RETAIN(glyph_pso, RenderPipeline);
    LINX_RETAIN(color_glyph_pso, RenderPipeline);
    LINX_RETAIN(tri_pso, RenderPipeline);
    LINX_RETAIN(stroke_pso, RenderPipeline);
    LINX_RETAIN(image_pso, RenderPipeline);
#undef LINX_RETAIN
    return true;
}
