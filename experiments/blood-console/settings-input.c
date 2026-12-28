// Private KWin only. Absolute coordinates are relative to the isolated output.
#include "event.h"
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <unistd.h>

static struct org_kde_kwin_fake_input *input;

static void found(void *data, struct wl_registry *registry, uint32_t id,
                  const char *iface, uint32_t version) {
    if (!strcmp(iface, org_kde_kwin_fake_input_interface.name) && version >= 5)
        input = wl_registry_bind(registry, id, &org_kde_kwin_fake_input_interface, 5);
}
static void lost(void *data, struct wl_registry *registry, uint32_t id) {}
static const struct wl_registry_listener listener = {found, lost};

int main(void) {
    if (!getenv("LINX_PRIVATE_SETTINGS_TEST") || !getenv("XDG_RUNTIME_DIR") ||
        strcmp(getenv("XDG_RUNTIME_DIR"), "/run/linx") || !getenv("WAYLAND_DISPLAY") ||
        strcmp(getenv("WAYLAND_DISPLAY"), "linx-private-focus") ||
        !access("/run/user", F_OK) || !access("/dev/snd", F_OK) || getpid() > 9999)
        return 1;
    struct wl_display *display = wl_display_connect("linx-private-focus");
    if (!display) return 2;
    struct wl_registry *registry = wl_display_get_registry(display);
    wl_registry_add_listener(registry, &listener, NULL);
    wl_display_roundtrip(display);
    if (!input) return 3;
    org_kde_kwin_fake_input_authenticate(input, "LinX private desktop", "Exercise Settings");
    int x, y, button;
    while (scanf("%d%d%d", &x, &y, &button) == 3) {
        if (x >= 0)
            org_kde_kwin_fake_input_pointer_motion_absolute(input, wl_fixed_from_int(x), wl_fixed_from_int(y));
        if (button >= 0)
            org_kde_kwin_fake_input_button(input, 0x110, button);
        if (wl_display_roundtrip(display) < 0) return 4;
        puts("ok");
        fflush(stdout);
    }
    org_kde_kwin_fake_input_destroy(input);
    wl_display_disconnect(display);
    return 0;
}
