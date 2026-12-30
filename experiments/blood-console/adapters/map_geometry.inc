// Included only in LinX's staged Blood 0.0.28 Linux host. Read the
// compositor's acknowledged state, never the requested fullscreen flag.
// Called during opening only, before any focus ticket can be requested.
int32_t linx_monitor_map_ready(uint64_t handle, float x, float y, float w, float h) {
#if UI_LINUX_HAS_SHELL
    BORROW_SHELL(s, handle);
    if (!s || s->dead || !ui_shell_core_is_visible(&s->core)) return -1;
    if (s->kind == UI_SURFACE_WAYLAND) {
        return s->xdg_top && s->configured && s->acked_full;
    }
    if (s->kind != UI_SURFACE_XCB || !s->xcb || !s->xwin || !(w > 0 && h > 0))
        return -1;

    // The WM may reparent, move or resize even a positioned panel. Query
    // its mapped client bounds in root coordinates in one X round trip.
    xcb_get_window_attributes_cookie_t attr = xcb_get_window_attributes(s->xcb, s->xwin);
    xcb_get_geometry_cookie_t size = xcb_get_geometry(s->xcb, s->xwin);
    xcb_translate_coordinates_cookie_t pos =
        xcb_translate_coordinates(s->xcb, s->xwin, s->xroot, 0, 0);
    xcb_get_window_attributes_reply_t *a = xcb_get_window_attributes_reply(s->xcb, attr, NULL);
    xcb_get_geometry_reply_t *g = xcb_get_geometry_reply(s->xcb, size, NULL);
    xcb_translate_coordinates_reply_t *p = xcb_translate_coordinates_reply(s->xcb, pos, NULL);
    int32_t result = -1;
    if (a && g && p && p->same_screen) {
        // Allow rounding from logical points to backing pixels.
        float tolerance = fmaxf(1.0f, s->scale * 0.5f);
        result = a->map_state == XCB_MAP_STATE_VIEWABLE &&
            fabsf(p->dst_x - x * s->scale) <= tolerance &&
            fabsf(p->dst_y - y * s->scale) <= tolerance &&
            fabsf(g->width - w * s->scale) <= tolerance &&
            fabsf(g->height - h * s->scale) <= tolerance;
    }
    free(a);
    free(g);
    free(p);
    return result;
#else
    (void)handle; (void)x; (void)y; (void)w; (void)h;
    return -1;
#endif
}
