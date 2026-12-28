// Optional single-surface probe for the private Wayland input trials.
// Bind on a separate queue so the app never dispatches our callbacks.
#include <wayland-client.h>
#include <vulkan/vulkan_wayland.h>
#include "presentation-time.h"

static struct wl_display *display;
static struct wl_event_queue *events;
static struct wl_surface *surface;
static struct wp_presentation *presentation;
static int clock_ready;
static uintptr_t serial;

static void on_clock(void *data, struct wp_presentation *p, uint32_t id) {
    (void)data;
    if (p != presentation || id != CLOCK_MONOTONIC) abort();
    clock_ready = 1;
}

static const struct wp_presentation_listener clocks = { .clock_id = on_clock };

static void found(void *data, struct wl_registry *registry, uint32_t id,
                  const char *name, uint32_t version) {
    (void)data;
    if (strcmp(name, wp_presentation_interface.name)) return;
    if (presentation || !version) abort();
    presentation = wl_registry_bind(registry, id, &wp_presentation_interface, 1);
    if (!presentation || wp_presentation_add_listener(presentation, &clocks, NULL)) abort();
}

static void lost(void *data, struct wl_registry *registry, uint32_t id) {
    (void)data;
    (void)registry;
    (void)id;
}

static const struct wl_registry_listener globals = { .global = found, .global_remove = lost };

static VkResult VKAPI_CALL open_wayland(VkInstance i, const VkWaylandSurfaceCreateInfoKHR *info,
                                         const VkAllocationCallbacks *alloc, VkSurfaceKHR *out) {
    PFN_vkCreateWaylandSurfaceKHR create =
        (PFN_vkCreateWaylandSurfaceKHR)next_instance(i, "vkCreateWaylandSurfaceKHR");
    if (!create || surface || !getenv("LINX_BENCHMARK_PRIVATE")) abort();
    VkResult result = create(i, info, alloc, out);
    if (result != VK_SUCCESS) return result;
    display = info->display;
    surface = info->surface;
    events = wl_display_create_queue(display);
    struct wl_display *wrapper = wl_proxy_create_wrapper(display);
    if (!events || !wrapper) abort();
    wl_proxy_set_queue((struct wl_proxy *)wrapper, events);
    struct wl_registry *registry = wl_display_get_registry(wrapper);
    wl_proxy_wrapper_destroy(wrapper);
    if (!registry || wl_registry_add_listener(registry, &globals, NULL) ||
        wl_display_roundtrip_queue(display, events) < 0 || !presentation ||
        wl_display_roundtrip_queue(display, events) < 0 || !clock_ready) abort();
    wl_registry_destroy(registry);
    return result;
}

static void close_wayland(VkInstance i, VkSurfaceKHR handle, const VkAllocationCallbacks *alloc) {
    PFN_vkDestroySurfaceKHR destroy =
        (PFN_vkDestroySurfaceKHR)next_instance(i, "vkDestroySurfaceKHR");
    if (!destroy) abort();
    if (handle && events) {
        // Collect the last responses after the measurement interval.
        if (wl_display_roundtrip_queue(display, events) < 0) abort();
        wp_presentation_destroy(presentation);
        wl_event_queue_destroy(events);
        events = NULL;
    }
    destroy(i, handle, alloc);
}

static void record_feedback(void *data, struct wp_presentation_feedback *feedback,
                            int64_t when, int64_t flags) {
    // A zero entry time identifies feedback. The timestamp is Sway's,
    // independent of when we get around to dispatching this callback.
    int64_t row[] = { (int64_t)(uintptr_t)data, 0, when, flags };
    if (write(fd, row, sizeof row) != sizeof row) abort();
    wp_presentation_feedback_destroy(feedback);
}

static void sync_output(void *data, struct wp_presentation_feedback *feedback,
                        struct wl_output *output) {
    (void)data;
    (void)feedback;
    (void)output;
}

static void presented(void *data, struct wp_presentation_feedback *feedback, uint32_t high,
                      uint32_t low, uint32_t nsec, uint32_t refresh, uint32_t seq_hi,
                      uint32_t seq_lo, uint32_t flags) {
    (void)refresh;
    (void)seq_hi;
    (void)seq_lo;
    uint64_t sec = ((uint64_t)high << 32) | low;
    if (nsec >= 1000000000 || sec > (INT64_MAX - nsec) / UINT64_C(1000000000)) abort();
    record_feedback(data, feedback, sec * UINT64_C(1000000000) + nsec, flags);
}

static void discarded(void *data, struct wp_presentation_feedback *feedback) {
    record_feedback(data, feedback, 0, -1);
}

static const struct wp_presentation_feedback_listener callbacks = {
    .sync_output = sync_output, .presented = presented, .discarded = discarded
};

static int64_t request_feedback(void) {
    // No round trip in the sample window. Attach the feedback request
    // immediately before the WSI commits the next buffer on this surface.
    if (!events || wl_display_dispatch_queue_pending(display, events) < 0) abort();
    struct timespec ts;
    if (clock_gettime(CLOCK_MONOTONIC, &ts)) abort();
    ++serial;
#ifdef LINX_FEEDBACK_CONTROL
    // Every four consecutive calls include two with and two without feedback.
    if (serial % 4 >= 2) return ts.tv_sec * INT64_C(1000000000) + ts.tv_nsec;
#endif
    struct wp_presentation_feedback *feedback = wp_presentation_feedback(presentation, surface);
    if (!feedback || wp_presentation_feedback_add_listener(feedback, &callbacks, (void *)serial))
        abort();
    return ts.tv_sec * INT64_C(1000000000) + ts.tv_nsec;
}
