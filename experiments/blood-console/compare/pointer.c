// Private Sway only. Timestamp each scripted request immediately before
// sending it, using the Vulkan probe's clock. Never inspect real input.
#include <inttypes.h>
#include <linux/input-event-codes.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <time.h>
#include <wayland-client.h>
#include "pointer.h"

static struct zwlr_virtual_pointer_manager_v1 *manager;
static void found(void *data, struct wl_registry *r, uint32_t id, const char *name, uint32_t version) {
    (void)data;
    (void)version;
    if (!strcmp(name, zwlr_virtual_pointer_manager_v1_interface.name))
        manager = wl_registry_bind(r, id, &zwlr_virtual_pointer_manager_v1_interface, 1);
}
static void lost(void *data, struct wl_registry *r, uint32_t id) {
    (void)data;
    (void)r;
    (void)id;
}
static const struct wl_registry_listener listener = {found, lost};

int main(void) {
    const char *runtime = getenv("XDG_RUNTIME_DIR"), *backend = getenv("WLR_BACKENDS");
    if (!runtime || strcmp(runtime, "/tmp/linx") || !backend || strcmp(backend, "headless") ||
        !getenv("LINX_BENCHMARK_PRIVATE") || getenv("WAYLAND_SOCKET")) return 2;
    struct wl_display *d = wl_display_connect(NULL);
    if (!d) return 3;
    struct wl_registry *r = wl_display_get_registry(d);
    wl_registry_add_listener(r, &listener, NULL);
    if (wl_display_roundtrip(d) < 0 || !manager) return 4;
    struct zwlr_virtual_pointer_v1 *p =
        zwlr_virtual_pointer_manager_v1_create_virtual_pointer(manager, NULL);
    if (!p || wl_display_roundtrip(d) < 0) return 5;
    setvbuf(stdout, NULL, _IOLBF, 0);
    puts("ready");
    char line[80];
    while (fgets(line, sizeof line, stdin)) {
        struct timespec ts;
        if (clock_gettime(CLOCK_MONOTONIC, &ts)) return 6;
        uint64_t ns = ts.tv_sec * UINT64_C(1000000000) + ts.tv_nsec;
        uint32_t ms = ns / 1000000;
        unsigned x, y;
        if (sscanf(line, "%u %u", &x, &y) == 2 && x < 1280 && y < 800) {
            zwlr_virtual_pointer_v1_motion_absolute(p, ms, x, y, 1280, 800);
        } else if (!strcmp(line, "down\n") || !strcmp(line, "up\n")) {
            zwlr_virtual_pointer_v1_button(p, ms, BTN_LEFT, line[0] == 'd' ?
                WL_POINTER_BUTTON_STATE_PRESSED : WL_POINTER_BUTTON_STATE_RELEASED);
        } else if (!strcmp(line, "forward\n") || !strcmp(line, "backward\n")) {
            int step = line[0] == 'f' ? 1 : -1;
            zwlr_virtual_pointer_v1_axis_source(p, WL_POINTER_AXIS_SOURCE_WHEEL);
            zwlr_virtual_pointer_v1_axis_discrete(p, ms, WL_POINTER_AXIS_VERTICAL_SCROLL,
                wl_fixed_from_int(15 * step), step);
        } else return 7;
        zwlr_virtual_pointer_v1_frame(p);
        if (wl_display_roundtrip(d) < 0) return 8;
        printf("%" PRIu64 "\n", ns);
    }
    zwlr_virtual_pointer_v1_destroy(p);
    zwlr_virtual_pointer_manager_v1_destroy(manager);
    wl_registry_destroy(r);
    wl_display_flush(d);
    wl_display_disconnect(d);
    return 0;
}
