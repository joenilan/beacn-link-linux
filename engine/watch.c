/* Look at the audio graph, never change it. This reuses LinX's object and
 * metadata tracking, but creates no sink, source, link or meter, and never
 * touches the Studio's profile. PipeWire also refuses this connection any
 * routing, volume, mute or default output change. It has no such limit for
 * creating or deleting objects, so nothing here may do either. */
#include "../native/link_bus.c"

static void lw_subscribe(struct lb_object *o) {
  uint32_t ids[] = {SPA_PARAM_Props};
  if (o->proxy) pw_node_subscribe_params((struct pw_node *)o->proxy, ids, 1);
}

/* LinX's own channels belong to another process. Follow them by name. Returns
 * true when a new one appeared, so its level can be fetched. */
static bool lw_adopt(struct link_bus *b) {
  bool fresh = false;
  for (int i = 0; i < LB_CHANNELS; i++) {
    struct lb_owned *x = &b->sinks[i];
    char name[32];
    snprintf(name, sizeof(name), "linx_link_in_%d", i + 1);
    struct lb_object *o = b->objects;
    while (o && !(o->kind == LB_NODE && spa_streq(lb_prop(o, PW_KEY_NODE_NAME), name) &&
                  spa_streq(lb_prop(o, PW_KEY_MEDIA_CLASS), "Audio/Sink")))
      o = o->next;
    if (!o) {
      lb_owned_reset(x);
      continue;
    }
    if (!x->bound || x->id != o->id) {
      lb_owned_reset(x);
      x->id = o->id;
      x->bound = true;
      lw_subscribe(o);
      fresh = true;
    }
    if (o->level_known) {
      x->level_known = true;
      x->volume = o->volume;
      x->mute = o->mute;
    }
  }
  return fresh;
}

/* WirePlumber gives every new client full rights a moment after it connects,
 * so reading-only has to be asked for again on each look. PipeWire calls even
 * a read "execute"; what is given up is writing. */
static int lw_sync(struct link_bus *b) {
  struct pw_permission read = PW_PERMISSION_INIT(PW_ID_ANY, PW_PERM_R | PW_PERM_X);
  pw_client_update_permissions(pw_core_get_client(b->core), 1, &read);
  int result = lb_sync(b);
  if (result == 0 && lw_adopt(b)) {
    result = lb_sync(b);
    if (result == 0) lw_adopt(b);
  }
  return result;
}

uint64_t lw_open(void) {
  pw_init(NULL, NULL);
  struct link_bus *b = calloc(1, sizeof(*b));
  if (!b) return 0;
  b->card = b->done = b->profile_index = b->off_index = b->profile_restore = -1;
  b->loop = pw_thread_loop_new("linx-watch", NULL);
  if (!b->loop) { free(b); return 0; }
  b->context = pw_context_new(pw_thread_loop_get_loop(b->loop),
                              pw_properties_new(PW_KEY_CONFIG_NAME, "client.conf", NULL), 0);
  if (!b->context || pw_thread_loop_start(b->loop) < 0) {
    if (b->context) pw_context_destroy(b->context);
    pw_thread_loop_destroy(b->loop);
    free(b);
    return 0;
  }
  pw_thread_loop_lock(b->loop);
  b->core = pw_context_connect(b->context,
                               pw_properties_new(PW_KEY_APP_NAME, "LinX watcher", NULL), 0);
  int result = -1;
  if (b->core) {
    pw_core_add_listener(b->core, &b->core_listener, &lb_core_events, b);
    result = lw_sync(b);
    if (result == 0) {
      b->registry = pw_core_get_registry(b->core, PW_VERSION_REGISTRY, 0);
      pw_registry_add_listener(b->registry, &b->registry_listener, &lb_registry_events, b);
      result = lb_sync(b);
      if (result == 0) result = lw_sync(b);
    }
  }
  pw_thread_loop_unlock(b->loop);
  if (result < 0) {
    lb_close(b);
    return 0;
  }
  return (uint64_t)(uintptr_t)b;
}

/* 0 up to date, -1 connection lost, -2 no answer in time. */
int32_t lw_refresh(uint64_t watch) {
  struct link_bus *b = (struct link_bus *)(uintptr_t)watch;
  if (!b) return -1;
  pw_thread_loop_lock(b->loop);
  int result = lw_sync(b);
  pw_thread_loop_unlock(b->loop);
  return result;
}

/* Length of the text written to out, or negative. */
int32_t lw_snapshot(uint64_t watch, uint8_t *out, size_t size) {
  struct link_bus *b = (struct link_bus *)(uintptr_t)watch;
  if (!b || !out || size < 64 || size > INT32_MAX) return -1;
  int result = lb_snapshot(b, (char *)out, size);
  return result < 0 ? result : (int32_t)strlen((char *)out);
}

void lw_close(uint64_t watch) { lb_close((struct link_bus *)(uintptr_t)watch); }
