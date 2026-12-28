// Private headless Sway only. Track each mixer and overlay wl_surface from
// role request to resource teardown. No input, titles or buffer data.
#define _GNU_SOURCE
#include <dlfcn.h>
#include <inttypes.h>
#include <stdbool.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <time.h>
#include <wayland-server-core.h>

struct surface {
    struct wl_listener destroy;
    pid_t pid;
    unsigned generation;
    char role;
    bool pending_buffer;
};

static FILE *events;
static unsigned generation;

static void record(const struct surface *s, const char *event) {
    struct timespec t;
    if (clock_gettime(CLOCK_MONOTONIC, &t)) abort();
    int64_t ns = t.tv_sec * INT64_C(1000000000) + t.tv_nsec;
    if (fprintf(events, "%" PRId64 " %d %u %c %s\n", ns, s->pid,
                s->generation, s->role, event) < 0 || fflush(events)) abort();
}

static void destroyed(struct wl_listener *listener, void *data) {
    (void)data;
    struct surface *s = wl_container_of(listener, s, destroy);
    record(s, "destroy");
    wl_list_remove(&listener->link);
    free(s);
}

static void observe(void *data, enum wl_protocol_logger_type direction,
                    const struct wl_protocol_logger_message *m) {
    (void)data;
    if (direction != WL_PROTOCOL_LOGGER_REQUEST) return;
    const char *name = m->message->name;
    const char *type = wl_resource_get_class(m->resource);
    bool layer = !strcmp(type, "zwlr_layer_shell_v1") && !strcmp(name, "get_layer_surface")
                 && m->arguments_count == 5 && m->arguments[3].u == 3; // overlay only
    bool mixer = !strcmp(type, "xdg_wm_base") && !strcmp(name, "get_xdg_surface")
                 && m->arguments_count == 2;
    if (layer || mixer) {
        struct wl_resource *resource = (struct wl_resource *)m->arguments[1].o;
        if (!resource || strcmp(wl_resource_get_class(resource), "wl_surface")) abort();
        struct surface *s = calloc(1, sizeof *s);
        if (!s) abort();
        wl_client_get_credentials(wl_resource_get_client(resource), &s->pid, NULL, NULL);
        s->generation = ++generation;
        s->role = layer ? 'L' : 'M';
        s->destroy.notify = destroyed;
        wl_resource_add_destroy_listener(resource, &s->destroy);
        record(s, "create");
    } else if (!strcmp(type, "wl_surface")) {
        struct wl_listener *listener = wl_resource_get_destroy_listener(m->resource, destroyed);
        if (!listener) return;
        struct surface *s = wl_container_of(listener, s, destroy);
        if (!strcmp(name, "attach")) {
            s->pending_buffer = m->arguments[0].o != NULL;
        } else if (!strcmp(name, "commit") && s->pending_buffer) {
            record(s, "buffer");
            s->pending_buffer = false;
        }
    }
}

struct wl_display *wl_display_create(void) {
    struct wl_display *(*next)(void) = dlsym(RTLD_NEXT, "wl_display_create");
    if (!next || !getenv("LINX_BENCHMARK_PRIVATE") || !getenv("WLR_BACKENDS") ||
        strcmp(getenv("WLR_BACKENDS"), "headless") || !getenv("XDG_RUNTIME_DIR") ||
        strcmp(getenv("XDG_RUNTIME_DIR"), "/tmp/linx")) abort();
    unsetenv("LD_PRELOAD");
    struct wl_display *display = next();
    if (!display) return NULL;
    events = fopen("/tmp/linx/layers", "wex");
    if (!events || !wl_display_add_protocol_logger(display, observe, NULL)) abort();
    return display;
}
