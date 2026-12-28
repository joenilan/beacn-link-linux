// Test-only Wayland client for the ignored Rust private_activation_window probe.
// A focused window requests one token. Only the test's inherited socket sees it.
// Keep the window mapped until the compositor takes keyboard focus away.
#define _GNU_SOURCE
#include <stdbool.h>
#include <stdint.h>
#include <stdlib.h>
#include <string.h>
#include <sys/mman.h>
#include <sys/socket.h>
#include <unistd.h>
#include <wayland-client.h>
#include "xdg-shell.h"
#include "xdg-activation.h"

static struct wl_compositor *compositor;
static struct wl_surface *surface;
static struct wl_shm *shm;
static struct wl_seat *seat;
static struct xdg_wm_base *wm;
static struct xdg_activation_v1 *manager;
static bool requested, issued, left, await_return, returned;

static void registry_global(void *ctx, struct wl_registry *registry,
                            uint32_t name, const char *interface, uint32_t version) {
    (void)ctx;
    (void)version;
#define BIND(type, slot) if (!strcmp(interface, #type) && !slot) \
    slot = wl_registry_bind(registry, name, &type##_interface, 1)
    BIND(wl_compositor, compositor);
    BIND(wl_shm, shm);
    BIND(wl_seat, seat);
    BIND(xdg_wm_base, wm);
    BIND(xdg_activation_v1, manager);
#undef BIND
}
static void removed(void *ctx, struct wl_registry *registry, uint32_t name) {
    (void)ctx; (void)registry; (void)name;
}
static const struct wl_registry_listener globals = {registry_global, removed};

static void token_done(void *ctx, struct xdg_activation_token_v1 *request, const char *token) {
    (void)ctx;
    size_t n = strlen(token);
    if (n == 0 || n > 4095 || send(STDIN_FILENO, token, n, MSG_NOSIGNAL) != (ssize_t)n)
        _exit(11);
    issued = true;
    xdg_activation_token_v1_destroy(request);
}
static const struct xdg_activation_token_v1_listener received = {token_done};

static void keymap(void *ctx, struct wl_keyboard *kb, uint32_t format, int fd, uint32_t size) {
    (void)ctx; (void)kb; (void)format; (void)size;
    close(fd);
}
static void enter(void *ctx, struct wl_keyboard *kb, uint32_t serial,
                  struct wl_surface *focused, struct wl_array *keys) {
    (void)ctx; (void)kb; (void)keys;
    if (focused != surface) return;
    if (left) returned = true;
    if (requested) return;
    requested = true;
    struct xdg_activation_token_v1 *request = xdg_activation_v1_get_activation_token(manager);
    xdg_activation_token_v1_add_listener(request, &received, NULL);
    xdg_activation_token_v1_set_surface(request, surface);
    xdg_activation_token_v1_set_serial(request, serial, seat);
    xdg_activation_token_v1_commit(request);
}
static void leave(void *ctx, struct wl_keyboard *kb, uint32_t serial, struct wl_surface *previous) {
    (void)ctx; (void)kb; (void)serial;
    if (!issued || previous != surface) _exit(12);
    left = true;
    if (await_return && send(STDIN_FILENO, "L", 1, MSG_NOSIGNAL) != 1) _exit(13);
}
static void key(void *ctx, struct wl_keyboard *kb, uint32_t serial,
                uint32_t time, uint32_t code, uint32_t state) {
    (void)ctx; (void)kb; (void)serial; (void)time; (void)code; (void)state;
}
static void mods(void *ctx, struct wl_keyboard *kb, uint32_t serial,
                 uint32_t down, uint32_t latched, uint32_t locked, uint32_t group) {
    (void)ctx; (void)kb; (void)serial; (void)down; (void)latched; (void)locked; (void)group;
}
static const struct wl_keyboard_listener keyboard = {
    .keymap = keymap, .enter = enter, .leave = leave, .key = key, .modifiers = mods
};

static void ping(void *ctx, struct xdg_wm_base *base, uint32_t serial) {
    (void)ctx;
    xdg_wm_base_pong(base, serial);
}
static const struct xdg_wm_base_listener wm_events = {ping};
static void configure(void *ctx, struct xdg_surface *xdg, uint32_t serial) {
    xdg_surface_ack_configure(xdg, serial);
    wl_surface_attach(surface, ctx, 0, 0);
    wl_surface_damage(surface, 0, 0, 180, 120);
    wl_surface_commit(surface);
}
static const struct xdg_surface_listener surface_events = {configure};

int main(void) {
    const char *home = getenv("HOME"), *runtime = getenv("XDG_RUNTIME_DIR");
    const char *display = getenv("WAYLAND_DISPLAY");
    if (!home || !runtime || strcmp(home, runtime) || !display ||
        strcmp(display, "linx-private-focus") || !getenv("LINX_PRIVATE_DESKTOP_TEST")) return 2;
    // Model a legacy reader that drains the display feed but never
    // announces a desktop. Only the private primary passes this socket.
    if (getenv("LINX_MAP_CONTROL") && getenv("LINX_ACTIVATION_FD")) {
        alarm(9);
        char tag[4];
        while (recv(STDIN_FILENO, tag, sizeof(tag), 0) == 4) {
            if (!memcmp(tag, "LXBY", 4)) return 0;
        }
        return 7;
    }
    await_return = getenv("LINX_TEST_FOCUS_RETURN") != NULL;
    alarm(await_return ? 15 : 8);
    struct wl_display *d = wl_display_connect(NULL);
    if (!d) return 3;
    struct wl_registry *registry = wl_display_get_registry(d);
    wl_registry_add_listener(registry, &globals, NULL);
    if (wl_display_roundtrip(d) < 0 || !wm || !manager || !seat || !shm || !compositor) return 4;
    xdg_wm_base_add_listener(wm, &wm_events, NULL);
    struct wl_keyboard *kb = wl_seat_get_keyboard(seat);
    wl_keyboard_add_listener(kb, &keyboard, NULL);

    const int bytes = 180 * 120 * 4;
    int fd = memfd_create("linx-focus-test", MFD_CLOEXEC);
    if (fd < 0 || ftruncate(fd, bytes) != 0) return 5;
    struct wl_shm_pool *pool = wl_shm_create_pool(shm, fd, bytes);
    struct wl_buffer *buf = wl_shm_pool_create_buffer(pool, 0, 180, 120, 180 * 4, WL_SHM_FORMAT_XRGB8888);
    close(fd);
    wl_shm_pool_destroy(pool);
    surface = wl_compositor_create_surface(compositor);
    struct xdg_surface *xdg = xdg_wm_base_get_xdg_surface(wm, surface);
    xdg_surface_add_listener(xdg, &surface_events, buf);
    struct xdg_toplevel *top = xdg_surface_get_toplevel(xdg);
    xdg_toplevel_set_title(top, "Private activation source");
    wl_surface_commit(surface);
    while (!(await_return ? returned : left) && wl_display_dispatch(d) >= 0) {}
    wl_display_disconnect(d);
    return (await_return ? returned : left) ? 0 : 6;
}
