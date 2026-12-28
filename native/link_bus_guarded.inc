/* Opt-in Sound Map transactions only. No name-based fallback, link removal,
 * maintenance cycle or wait between checking and queueing a group.
 * WirePlumber still applies metadata asynchronously. A successful enqueue
 * says nothing about the eventual routing result. */
struct lb_endpoint {
  uint64_t serial;
  uint32_t node, channel;
};
struct lb_change {
  struct lb_endpoint stream, target;
};
_Static_assert(sizeof(struct lb_endpoint) == 16 && sizeof(struct lb_change) == 32,
               "guarded route ABI");

typedef int (*lb_emit_fn)(void *, uint32_t, const char *, const char *, const char *);
#ifdef BCL_TEST_FAULTS
/* One process, one private worker. Fail a single metadata call while
 * leaving earlier writes and all subsequent observations real. */
static _Atomic uint32_t lb_test_fail_nth;
static _Atomic uint32_t lb_test_calls;
uint32_t lb_test_guarded_calls(void) {
  return atomic_load(&lb_test_calls);
}
void lb_test_fail_guarded_property(uint32_t nth) {
  atomic_store(&lb_test_fail_nth, nth);
}
#endif
static int lb_emit_metadata(void *ctx, uint32_t subject, const char *key, const char *type,
                            const char *value) {
#ifdef BCL_TEST_FAULTS
  atomic_fetch_add(&lb_test_calls, 1);
  uint32_t left = atomic_load(&lb_test_fail_nth);
  while (left && !atomic_compare_exchange_weak(&lb_test_fail_nth, &left, left - 1)) {}
  if (left == 1) return -EIO;
#endif
  return pw_metadata_set_property((struct pw_metadata *)ctx, subject, key, type, value);
}

static bool lb_empty_endpoint(struct lb_endpoint id) {
  return !id.node && !id.serial && !id.channel;
}

/* A channel must be our exact bound proxy. A local sink must be an
 * unambiguous instance, even when setting the desktop default by name. */
static const char *lb_guard_sink(struct link_bus *b, struct lb_endpoint id) {
  if (!id.node || !id.serial || id.channel > LB_CHANNELS) return NULL;
  struct lb_object *sink = lb_find(b, id.node);
  if (!sink || sink->kind != LB_NODE || sink->serial != id.serial ||
      !spa_streq(lb_prop(sink, PW_KEY_MEDIA_CLASS), "Audio/Sink")) return NULL;
  if (id.channel) {
    if (lb_owned_node(b, &b->sinks[id.channel - 1]) != sink) return NULL;
  } else if (lb_prop(sink, LB_OWNER) || lb_prop(sink, "linx.link-in")) return NULL;
  const char *name = lb_prop(sink, PW_KEY_NODE_NAME);
  if (!name || !*name) return NULL;
  for (struct lb_object *o = b->objects; o; o = o->next)
    if (o != sink && o->kind == LB_NODE &&
        (o->serial == id.serial || spa_streq(lb_prop(o, PW_KEY_NODE_NAME), name))) return NULL;
  return name;
}

/* Compare complete routing records. The only excluded suffixes contain
 * channel levels, stream icons/levels, and output presentation fields.
 * All string fields from the writer are hex, so delimiters are unambiguous. */
static size_t lb_route_prefix(const char *line, const char *end) {
  size_t size = (size_t)(end - line);
  unsigned fields;
  if (size >= 6 && !memcmp(line, "level\t", 6)) fields = 2;
  else if (size >= 7 && !memcmp(line, "stream\t", 7)) fields = 14;
  else if (size >= 7 && !memcmp(line, "output\t", 7)) fields = 4;
  else return size;
  const char *p = line;
  while (fields--) {
    const char *tab = memchr(p, '\t', (size_t)(end - p));
    if (!tab) return size;
    p = tab + 1;
  }
  return (size_t)(p - line);
}

static bool lb_routes_equal(const char *prior, size_t len, const char *now) {
  const char *end = prior + len;
  while (prior < end) {
    const char *a = memchr(prior, '\n', (size_t)(end - prior)), *b = strchr(now, '\n');
    if (!a || !b) return false;
    size_t n = lb_route_prefix(prior, a);
    if (n != lb_route_prefix(now, b) || memcmp(prior, now, n)) return false;
    prior = a + 1;
    now = b + 1;
  }
  return !*now;
}

/* Caller holds the loop lock for the whole call. Use the same writer as
 * the reader so stream membership and routing identity cannot drift.
 * -1 refused before emission, -2 incomplete, -3 expired, 0 submitted. */
static int lb_guarded_locked(struct link_bus *b, const char *expected, size_t len,
                             char *scratch, size_t size, const struct lb_change *changes,
                             size_t count, const struct lb_endpoint *set_default,
                             int64_t deadline, lb_emit_fn emit, void *ctx) {
  if (b->broken || !b->metadata || b->targets_incomplete || !expected || !len ||
      !scratch || size <= len || (count && !changes) ||
      lb_snapshot_locked(b, scratch, size, true) != 0 ||
      !lb_routes_equal(expected, len, scratch)) return -1;
  char value[600];
  bool clear_default = set_default && lb_empty_endpoint(*set_default);
  if (set_default && !clear_default) {
    const char *name = lb_guard_sink(b, *set_default);
    if (!name || strlen(name) >= 200) return -1;
    char quoted[512];
    int n = spa_json_encode_string(quoted, sizeof(quoted), name);
    if (n <= 0 || n >= (int)sizeof(quoted)) return -1;
    snprintf(value, sizeof(value), "{ \"name\": %s }", quoted);
  }
  for (size_t i = 0; i < count; i++) {
    struct lb_endpoint id = changes[i].stream, target = changes[i].target;
    if (!id.node || !id.serial || id.channel) return -1;
    struct lb_object *s = lb_movable(b, id.node, id.serial);
    if (!s || !s->info || lb_prop(s, LB_OWNER)) return -1;
    if (!lb_empty_endpoint(target) && !lb_guard_sink(b, target)) return -1;
  }
  /* All validation precedes the first property. Nothing below waits or
   * releases the lock. A mid-batch error must never cause a blind retry. */
  if (lb_millis() >= deadline) return -3;
  for (size_t i = 0; i < count; i++) {
    uint64_t serial = changes[i].target.serial;
    char number[32];
    snprintf(number, sizeof(number), "%" PRIu64, serial);
    if (emit(ctx, changes[i].stream.node, "target.object", serial ? "Spa:Id" : NULL,
             serial ? number : NULL) < 0) return -2;
  }
  if (set_default && emit(ctx, PW_ID_CORE, "default.configured.audio.sink",
                          clear_default ? NULL : "Spa:String:JSON",
                          clear_default ? NULL : value) < 0) return -2;
  return 0;
}

int lb_guarded_apply(struct link_bus *b, const char *expected, size_t len, char *scratch,
                     size_t size, const struct lb_change *changes, size_t count,
                     const struct lb_endpoint *set_default, uint32_t remaining_ms) {
  if (!b) return -1;
  int64_t deadline = lb_millis() + remaining_ms;
  pw_thread_loop_lock(b->loop);
  int result = lb_guarded_locked(b, expected, len, scratch, size, changes, count,
                                 set_default, deadline, lb_emit_metadata, b->metadata);
  pw_thread_loop_unlock(b->loop);
  return result;
}

/* A gain or mute change addresses either one owned send, the current
 * desktop sink, or all playback streams of one application. The Rust owner
 * checks app grouping. Compare its entire fresh snapshot under this lock,
 * including Props, before the first set_param. */
enum { LB_LEVEL_SEND = 1, LB_LEVEL_LOCAL = 2, LB_LEVEL_APP = 3 };
typedef int (*lb_emit_level_fn)(void *, struct lb_object *, struct lb_owned *, float, int);

static int lb_emit_level(void *ctx, struct lb_object *node, struct lb_owned *owned,
                         float volume, int mute) {
  (void)ctx;
  return owned ? lb_owned_set_level(owned, volume, mute) : lb_node_set_level(node, volume, mute);
}

static int lb_guarded_level_locked(struct link_bus *b, const char *expected, size_t len,
                                   char *scratch, size_t size, const struct lb_endpoint *ids,
                                   size_t count, uint32_t kind, float volume, int mute,
                                   int64_t deadline, lb_emit_level_fn emit, void *ctx) {
  bool gain_only = isfinite(volume) && volume >= 0.f && volume <= 1.f && mute == -1;
  bool mute_only = volume == -1.f && (mute == 0 || mute == 1);
  if ((!gain_only && !mute_only) || !ids || !count || !emit ||
      kind < LB_LEVEL_SEND || kind > LB_LEVEL_APP || (kind != LB_LEVEL_APP && count != 1) ||
      b->broken || !b->metadata || b->targets_incomplete || !expected || !len ||
      !scratch || size <= len || lb_snapshot_locked(b, scratch, size, true) != 0 ||
      strnlen(scratch, size) != len || memcmp(expected, scratch, len)) return -1;

  struct lb_owned *owned = NULL;
  for (size_t i = 0; i < count; i++) {
    struct lb_endpoint id = ids[i];
    if (!id.node || !id.serial || (kind != LB_LEVEL_SEND && id.channel)) return -1;
    for (size_t j = 0; j < i; j++)
      if (ids[j].node == id.node || ids[j].serial == id.serial) return -1;
    struct lb_object *o = lb_find(b, id.node);
    if (!o || o->kind != LB_NODE || o->serial != id.serial) return -1;
    if (kind == LB_LEVEL_SEND) {
      if (!id.channel || !lb_guard_sink(b, id)) return -1;
      owned = &b->sinks[id.channel - 1];
      if (!owned->proxy || !owned->level_known || !isfinite(owned->volume) ||
          owned->volume < 0.f) return -1;
    } else {
      if (!o->proxy || !o->level_known || !isfinite(o->volume) || o->volume < 0.f ||
          lb_prop(o, LB_OWNER)) return -1;
      if (kind == LB_LEVEL_LOCAL) {
        const char *name = lb_guard_sink(b, id);
        if (!name || !spa_streq(name, b->default_sink)) return -1;
      } else if (!o->info || !lb_movable(b, id.node, id.serial)) return -1;
    }
  }
  if (lb_millis() >= deadline) return -3;
  for (size_t i = 0; i < count; i++)
    if (emit(ctx, lb_find(b, ids[i].node), owned, volume, mute) < 0) return -2;
  return 0;
}

int lb_guarded_level(struct link_bus *b, const char *expected, size_t len, char *scratch,
                     size_t size, const struct lb_endpoint *ids, size_t count,
                     uint32_t kind, float volume, int mute, uint32_t remaining_ms) {
  if (!b) return -1;
  int64_t deadline = lb_millis() + remaining_ms;
  pw_thread_loop_lock(b->loop);
  int result = lb_guarded_level_locked(b, expected, len, scratch, size, ids, count, kind,
                                       volume, mute, deadline, lb_emit_level, NULL);
  pw_thread_loop_unlock(b->loop);
  return result;
}
