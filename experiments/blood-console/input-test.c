// A test-only input method on an isolated compositor. Offer preedit, wait
// for the fixture, then replace the preedit with a single commit.
#include "ime.h"
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <unistd.h>

typedef struct zwp_input_method_v2 Method;
static struct wl_seat *seat;
static struct zwp_input_method_manager_v2 *manager;
static uint32_t serial;
static int pending, active;

static void found(void *data, struct wl_registry *r, uint32_t id,
                  const char *name, uint32_t version) {
    if (!strcmp(name, "wl_seat")) seat = wl_registry_bind(r, id, &wl_seat_interface, 1);
    if (!strcmp(name, zwp_input_method_manager_v2_interface.name))
        manager = wl_registry_bind(r, id, &zwp_input_method_manager_v2_interface, 1);
}
static void lost(void *data, struct wl_registry *r, uint32_t id) {}
static void enter(void *data, Method *m) { pending = 1; }
static void leave(void *data, Method *m) { pending = 0; }
static void surrounding(void *data, Method *m, const char *s, uint32_t cursor, uint32_t anchor) {}
static void cause(void *data, Method *m, uint32_t reason) {}
static void content(void *data, Method *m, uint32_t hints, uint32_t purpose) {}
static void done(void *data, Method *m) {
    serial++;
    active = pending;
}
static void unavailable(void *data, Method *m) { exit(5); }

static const struct wl_registry_listener registry = {found, lost};
static const struct zwp_input_method_v2_listener events = {
    enter, leave, surrounding, cause, content, done, unavailable
};

int main(void) {
    if (!getenv("LINX_PRIVATE_IME") || !getenv("XDG_RUNTIME_DIR") ||
        strcmp(getenv("XDG_RUNTIME_DIR"), "/run/linx") || !access("/run/user", F_OK))
        return 2;
    struct wl_display *d = wl_display_connect(NULL);
    if (!d) return 3;
    struct wl_registry *r = wl_display_get_registry(d);
    wl_registry_add_listener(r, &registry, NULL);
    if (wl_display_roundtrip(d) < 0 || !seat || !manager) return 4;
    Method *m = zwp_input_method_manager_v2_get_input_method(manager, seat);
    zwp_input_method_v2_add_listener(m, &events, NULL);
    if (wl_display_roundtrip(d) < 0) return 6;
    setlinebuf(stdout);
    puts("ready");
    while (!active) if (wl_display_dispatch(d) < 0) return 7;
    zwp_input_method_v2_set_preedit_string(m, "fir", 3, 3);
    zwp_input_method_v2_commit(m, serial);
    if (wl_display_roundtrip(d) < 0) return 8;
    puts("preedit");
    while (access("/tmp/commit", F_OK)) {
        if (wl_display_roundtrip(d) < 0 || !active) return 9;
        usleep(30000);
    }
    zwp_input_method_v2_set_preedit_string(m, "", 0, 0);
    zwp_input_method_v2_commit_string(m, "Firefox");
    zwp_input_method_v2_commit(m, serial);
    if (wl_display_roundtrip(d) < 0) return 10;
    puts("committed");
    while (active) if (wl_display_dispatch(d) < 0) return 11;
    wl_display_disconnect(d);
    return 0;
}
