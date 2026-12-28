// Only the console opts into a unified toolbar. Sound Map keeps its own
// native surface and input, including its opaque fullscreen fallback.
#if UI_LINUX_HAS_SHELL
// EWMH directions, clockwise starting at the top left. Resize by the outer
// four points even when a sheet covers the draggable part of the title bar.
static int linx_window_hit(LinuxShell *s, double x, double y) {
    if (!s->linx_toolbar || s->fullscreen || s->acked_full || x < 0 || y < 0) return -1;
    double w = s->w_pt / ui_scale_of(s), h = s->h_pt / ui_scale_of(s);
    if (x >= w || y >= h) return -1;
    if (y < 4) return x < 8 ? 0 : x >= w - 8 ? 2 : 1;
    if (y >= h - 4) return x < 8 ? 6 : x >= w - 8 ? 4 : 5;
    if (x < 4) return 7;
    if (x >= w - 4) return 3;
    return x < s->linx_drag_w && y < s->linx_drag_h ? 8 : -1;
}

// Use the press serial while the seat has an implicit grab. Do not forward
// a consumed press into Blood, as a compositor move can swallow its release.
UI_LINUX_INTERNAL bool linx_wayland_press(LinuxShell *s, uint32_t serial) {
    if (!s->xdg_top || !s->wl_seat || s->ptr_buttons || !s->ptr_inside) return false;
    int hit = linx_window_hit(s, s->ptr_x, s->ptr_y);
    if (hit < 0) return false;
    static const uint32_t edges[] = {
        XDG_TOPLEVEL_RESIZE_EDGE_TOP_LEFT, XDG_TOPLEVEL_RESIZE_EDGE_TOP,
        XDG_TOPLEVEL_RESIZE_EDGE_TOP_RIGHT, XDG_TOPLEVEL_RESIZE_EDGE_RIGHT,
        XDG_TOPLEVEL_RESIZE_EDGE_BOTTOM_RIGHT, XDG_TOPLEVEL_RESIZE_EDGE_BOTTOM,
        XDG_TOPLEVEL_RESIZE_EDGE_BOTTOM_LEFT, XDG_TOPLEVEL_RESIZE_EDGE_LEFT
    };
    if (hit == 8) xdg_toplevel_move(s->xdg_top, s->wl_seat, serial);
    else xdg_toplevel_resize(s->xdg_top, s->wl_seat, serial, edges[hit]);
    return true;
}

static void linx_wm_request(LinuxShell *s, xcb_client_message_event_t *event) {
    event->response_type = XCB_CLIENT_MESSAGE;
    event->format = 32;
    event->window = s->xwin;
    xcb_send_event(s->xcb, 0, s->xroot,
        XCB_EVENT_MASK_SUBSTRUCTURE_REDIRECT | XCB_EVENT_MASK_SUBSTRUCTURE_NOTIFY,
        (const char *)event);
    xcb_flush(s->xcb);
}

UI_LINUX_INTERNAL bool linx_x11_press(LinuxShell *s, const xcb_button_press_event_t *bp) {
    if (!s->linx_move || bp->event != s->xwin || bp->detail != 1) return false;
    float scale = effective_scale(s);
    int hit = linx_window_hit(s, bp->event_x / scale, bp->event_y / scale);
    if (hit < 0) return false;
    xcb_client_message_event_t e = { .type = s->linx_move };
    e.data.data32[0] = (uint32_t)bp->root_x;
    e.data.data32[1] = (uint32_t)bp->root_y;
    e.data.data32[2] = (uint32_t)hit;
    e.data.data32[3] = bp->detail;
    e.data.data32[4] = 1; // application
    xcb_ungrab_pointer(s->xcb, bp->time);
    linx_wm_request(s, &e);
    return true;
}
#endif

void linx_monitor_title_drag(uint64_t handle, float w, float h) {
#if UI_LINUX_HAS_SHELL
    BORROW_SHELL(s, handle);
    if (!s || s->dead || !s->linx_toolbar) return;
    s->linx_drag_w = w;
    s->linx_drag_h = h;
#else
    (void)handle; (void)w; (void)h;
#endif
}

// Keep the surface mapped and the feed attached. Only the compositor can
// minimize the window and restore it from its task switcher.
void linx_monitor_minimize(uint64_t handle) {
#if UI_LINUX_HAS_SHELL
    BORROW_SHELL(s, handle);
    if (!s || s->dead || !s->linx_toolbar || !ui_shell_core_is_visible(&s->core)) return;
    if (s->kind == UI_SURFACE_WAYLAND && s->xdg_top) {
        xdg_toplevel_set_minimized(s->xdg_top);
        wl_display_flush(s->wl_dpy);
    } else if (s->kind == UI_SURFACE_XCB && s->xcb && s->xwin && s->linx_change_state) {
        xcb_client_message_event_t e = { .type = s->linx_change_state };
        e.data.data32[0] = 3; // ICCCM IconicState
        linx_wm_request(s, &e);
    }
#else
    (void)handle;
#endif
}
