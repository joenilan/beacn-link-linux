// Included at the end of shell_linux.c in the opt-in LinX host. The
// generation-tagged handle is valid only for this synchronous open_layer.
// Never retain a pointer to the mixer across the host-table borrow.
static _Thread_local uint64_t linx_map_parent;

int32_t linx_monitor_map_parent(uint64_t handle) {
    linx_map_parent = handle;
    return 0;
}

#if UI_LINUX_HAS_SHELL && UI_LINUX_HAS_WGPU
extern bool linx_copy_device(UiGpu *map, UiGpu *mixer);

bool linx_try_mixer_device(UiGpu *map) {
    uint64_t handle = linx_map_parent;
    linx_map_parent = 0;
    if (!handle) return false;
    BORROW_SHELL(s, handle);
    return s && !s->dead && !s->is_panel && s->kind == UI_SURFACE_WAYLAND
        && !ui_shell_core_is_closing(&s->core) && linx_copy_device(map, s->gpu);
}
#endif
