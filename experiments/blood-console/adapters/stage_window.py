"""Opt just the LinX companion into a client-drawn Linux title bar."""
from pathlib import Path
import shutil
import sys


def patch(path, *changes):
    text = path.read_text()
    for old, new in changes:
        if text.count(old) != 1:
            raise ValueError(f"unsupported {path.name} near {old!r}")
        text = text.replace(old, new)
    path.write_text(text)


def stage(root):
    linux = root.resolve() / "pkg/ui/linux"
    header, shell, wayland, x11 = [linux / name for name in
        ("shell_linux.h", "shell_linux.c", "wayland_linux.c", "x11_linux.c")]
    if (not (linux / "linx-map-geometry.inc").is_file()
            or any(p.resolve() != p for p in (header, shell, wayland, x11))):
        raise ValueError("expected a private LinX build workspace")
    shutil.copyfile(Path(__file__).with_name("window.inc"), linux / "linx-window.inc")
    patch(header, ("} LinuxShell;", """    bool linx_toolbar;
    const char *linx_app_id;
    float linx_drag_w, linx_drag_h;
    xcb_atom_t linx_move, linx_change_state;
} LinuxShell;
UI_LINUX_INTERNAL bool linx_wayland_press(LinuxShell *, uint32_t);
UI_LINUX_INTERNAL bool linx_x11_press(LinuxShell *, const xcb_button_press_event_t *);"""))
    anchor = "    s->is_overlay = base_kind == UI_WINDOW_OVERLAY_HUD;"
    patch(shell, (anchor, anchor + """
    s->linx_toolbar = base_kind == UI_WINDOW_STANDARD && (kind & UI_WINDOW_UNIFIED_TOOLBAR);
    // Match the desktop files on both backends. Keep monitor placement
    // independent of the main console and leave test titles alone.
    s->linx_app_id = NULL;
    if (s->linx_toolbar) {
        if (getenv("LINX_MONITOR_READER")) s->linx_app_id = "io.github.linx.monitor";
        else if (getenv("LINX_MAP_CONTROL")) s->linx_app_id = "io.github.linx";
    }"""),
          # Reuse Blood's transparent swapchain for the four frame corners.
          # Keep a standard toplevel with normal task switching and resize.
          ("if (s->is_panel && (s->kind == UI_SURFACE_WAYLAND || s->x11_argb_colormap))",
           "if ((s->is_panel || s->linx_toolbar) && (s->kind == UI_SURFACE_WAYLAND || s->x11_argb_colormap))"),
          ('#include "linx-map-geometry.inc"', '#include "linx-map-geometry.inc"\n#include "linx-window.inc"'))
    anchor = "        bool pressed = state == WL_POINTER_BUTTON_STATE_PRESSED;"
    patch(wayland, ("uint32_t mode = s->is_panel", "uint32_t mode = s->is_panel || s->linx_toolbar"),
          ("app_id_of(s->title, reg->app_id, sizeof(reg->app_id));",
           "app_id_of(s->linx_app_id ? s->linx_app_id : s->title, reg->app_id, sizeof(reg->app_id));"),
          (anchor, anchor + """
        if (pressed && btn == UI_BUTTON_LEFT && linx_wayland_press(s, ser)) return;"""))
    anchor = "    if (override_redirect || s->is_panel) {"
    button = "                if (x11_button_code(bp->detail, &btn)) {"
    patch(x11, ("s->is_panel ? x11_argb_visual(scr)", "(s->is_panel || s->linx_toolbar) ? x11_argb_visual(scr)"),
          # ICCCM instance and class must retain the exact case of StartupWMClass.
          ("size_t pos = x11_format_wm_class(inst, buf);",
           """size_t pos;
    if (s->linx_app_id && strlen(s->linx_app_id) < sizeof(buf) / 2) {
        size_t n = strlen(s->linx_app_id) + 1;
        memcpy(buf, s->linx_app_id, n);
        memcpy(buf + n, s->linx_app_id, n);
        pos = 2 * n;
    } else {
        pos = x11_format_wm_class(inst, buf);
    }"""),
          (anchor, """    if (s->linx_toolbar) {
        xcb_atom_t motif = intern(s->xcb, "_MOTIF_WM_HINTS");
        uint32_t hints[5] = { 2, 0, 0, 0, 0 }; // MWM_HINTS_DECORATIONS, no WM frame
        if (motif) xcb_change_property(s->xcb, XCB_PROP_MODE_REPLACE, s->xwin, motif, motif, 32, 5, hints);
        s->linx_move = intern(s->xcb, "_NET_WM_MOVERESIZE");
        s->linx_change_state = intern(s->xcb, "WM_CHANGE_STATE");
    }
""" + anchor), (button, """                if (type == XCB_BUTTON_PRESS && linx_x11_press(s, bp)) {
                    // The WM owns this gesture.
                } else if (x11_button_code(bp->detail, &btn)) {"""))


if __name__ == "__main__":
    stage(Path(sys.argv[1]))
