/* Test only: the calls of native/link_bus.c over a small made-up desktop, so
 * both engines can be driven through the same random events without PipeWire.
 * Every call goes into a hash shown as the bus error text, so one call more,
 * fewer or in another order makes the two engines' states differ. */
#include <inttypes.h>
#include <stdarg.h>
#include <stdatomic.h>
#include <stdbool.h>
#include <stdint.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>

enum { SINKS = 9, STREAMS = 7, APPS = 8, NONE = -1, UNCLEAR = -2 };
struct fake_sink { bool here, mute, known; uint32_t id; uint64_t serial; float volume; const char *name, *text; };
struct fake_stream {
  bool here, mute, known, info, fixed;
  uint32_t id; uint64_t serial;
  int app, state, target, linked;
  float volume;
};
struct link_bus {
  uint64_t random, calls, generation, serial;
  uint32_t next_id, rounds, looks;
  int card, now, chosen, last[APPS];
  bool broken, metadata, ready;
  struct fake_sink sinks[SINKS];
  struct fake_stream streams[STREAMS];
};
struct lb_endpoint { uint64_t serial; uint32_t node, channel; };
struct lb_change { struct lb_endpoint stream, target; };

/* name, binary, node name. Two share a published name, one has no name. */
static const char *const apps[APPS][3] = {
    {"Music", "music", "m"}, {"Spiel ümlaut ♫", "spiel", "s"}, {"Spiel ?mlaut ?", "other", "o"},
    {"", "Game.exe", "g"}, {"Chromium", "discord", "d"}, {"ALSA plug-in [mpv]", "mpv", "a"},
    {"", "", "bare"}, {"", "", ""}};

static uint64_t draw(struct link_bus *b) {
  uint64_t x = b->random;
  x ^= x << 13; x ^= x >> 7; x ^= x << 17;
  return b->random = x;
}
static uint32_t roll(struct link_bus *b, uint32_t n) { return (uint32_t)((draw(b) >> 20) % n); }
static int called(struct link_bus *b, int result, const char *fmt, ...) {
  char text[700];
  va_list ap;
  va_start(ap, fmt);
  int n = vsnprintf(text, sizeof(text) - 16, fmt, ap);
  va_end(ap);
  if (n > (int)sizeof(text) - 17) n = (int)sizeof(text) - 17;
  n += snprintf(text + n, 16, "=%d;", result);
  for (int i = 0; i < n; i++) b->calls = (b->calls ^ (unsigned char)text[i]) * 0x100000001b3u;
  return result;
}
static void renew(struct link_bus *b, struct fake_sink *s) {
  s->here = true; s->id = b->next_id++; s->serial = b->serial++;
  if (s - b->sinks > 4 && roll(b, 12) == 0) s->serial = b->sinks[4].serial; /* two alike */
  s->known = roll(b, 12) != 0; s->volume = (float)roll(b, 5) / 4.f; s->mute = roll(b, 5) == 0;
}
static void arrive(struct link_bus *b) {
  for (int i = 0; i < STREAMS; i++) {
    struct fake_stream *s = &b->streams[i];
    if (s->here) continue;
    *s = (struct fake_stream){.here = true, .id = b->next_id++, .serial = b->serial++, .linked = NONE};
    s->app = (int)roll(b, APPS); s->info = roll(b, 4) != 0; s->fixed = roll(b, 14) == 0;
    s->state = roll(b, 4) ? 3 : 2; s->known = roll(b, 10) != 0;
    s->volume = (float)roll(b, 7) / 4.f; s->mute = roll(b, 5) == 0;
    /* The session manager restores an application's last output. */
    s->target = roll(b, 2) && b->last[s->app] != NONE && b->sinks[b->last[s->app]].here ? b->last[s->app] : NONE;
    return;
  }
}
static void vanish(struct link_bus *b, int sink) {
  b->sinks[sink].here = false;
  for (int i = 0; i < STREAMS; i++) {
    if (b->streams[i].target == sink) b->streams[i].target = roll(b, 2) ? NONE : UNCLEAR;
    if (b->streams[i].linked == sink) b->streams[i].linked = NONE;
  }
  if (b->now == sink) b->now = 4;
}
static void happen(struct link_bus *b) {
  struct fake_stream *s = &b->streams[roll(b, STREAMS)];
  int sink = (int)roll(b, SINKS);
  switch (roll(b, 20)) {
    case 0: case 1: case 2: arrive(b); break;
    case 3: case 4: s->here = false; break;
    case 5: s->info = true; break;
    case 6: s->state = s->state == 3 ? 2 : 3; break;
    case 7: case 8: /* the user moves it in a desktop mixer */
      if (s->here && !s->fixed) {
        s->target = b->sinks[sink].here && roll(b, 4) ? sink : NONE;
        b->last[s->app] = s->target;
      }
      break;
    case 9: s->volume = (float)roll(b, 7) / 4.f; s->mute = !s->mute; break;
    case 10: /* another device comes or goes; the first one stays */
      sink = 5 + (int)roll(b, SINKS - 5);
      if (b->sinks[sink].here) vanish(b, sink); else renew(b, &b->sinks[sink]);
      break;
    case 11:
      if (roll(b, 3) == 0) { /* a channel is made anew */
        sink = (int)roll(b, 4); vanish(b, sink); renew(b, &b->sinks[sink]);
      }
      break;
    case 12: if (roll(b, 4) == 0) b->generation += 1; break;
    case 13: /* the user picks another output, or automatic */
      if (roll(b, 3) == 0 && b->sinks[sink].here) { b->chosen = roll(b, 3) ? sink : NONE; b->now = sink; }
      break;
    case 14: if (roll(b, 3) == 0) b->ready = !b->ready; else b->ready = true; break;
    case 15: b->sinks[sink].volume = (float)roll(b, 5) / 4.f; b->sinks[sink].known = true; break;
    case 16: if (roll(b, 6) == 0) b->metadata = false; break;
    default: b->metadata = true; break;
  }
  if (!b->sinks[b->now].here) b->now = 4;
}

static _Thread_local uint64_t fake_seed;
static _Atomic uint64_t fake_opened;
void fake_next_seed(uint64_t seed) { fake_seed = seed; }

struct link_bus *lb_open(void *meters) {
  (void)meters;
  const char *base = getenv("LINX_FAKE_SEED");
  uint64_t seed = fake_seed ? fake_seed : strtoull(base ? base : "1", NULL, 10) + atomic_fetch_add(&fake_opened, 1);
  struct link_bus *b = calloc(1, sizeof(*b));
  if (!b) return NULL;
  b->random = seed * 0x9E3779B97F4A7C15u ^ 0xD1B54A32D192ED03u;
  if (!b->random) b->random = 1;
  for (int i = 0; i < 8; i++) draw(b);
  static const char *const names[SINKS] = {"linx_link_in_1", "linx_link_in_2", "linx_link_in_3", "linx_link_in_4",
      "alsa_speakers", "alsa_headset", "usb_Ärger", "alsa_hdmi", "alsa_hdmi"};
  static const char *const texts[SINKS] = {"LinX Link Out", "LinX Link 2 Out", "LinX Link 3 Out", "LinX Link 4 Out",
      "Speakers", "headset", "Ärger", "HDMI", "hdmi 2"};
  b->card = -1; b->next_id = 30; b->serial = 1000 + seed % 7; b->calls = 0xcbf29ce484222325u;
  b->metadata = b->ready = true;
  for (int i = 0; i < SINKS; i++) { b->sinks[i].name = names[i]; b->sinks[i].text = texts[i]; }
  for (int i = 0; i < SINKS; i++) if (i < 5 || roll(b, 2)) if (i != 8) renew(b, &b->sinks[i]);
  for (int i = 0; i < APPS; i++) b->last[i] = NONE;
  b->now = roll(b, 3) ? 0 : 4;
  b->chosen = roll(b, 4) ? b->now : NONE;
  for (uint32_t n = roll(b, 5); n; n--) arrive(b);
  return b;
}
void lb_close(struct link_bus *b) { free(b); }
void lb_set_card(struct link_bus *b, int card) { b->card = card; called(b, 0, "card %d", card); }
int lb_maintain(struct link_bus *b) {
  b->rounds++;
  if (b->rounds > 1) {
    if (roll(b, 24) == 0) return called(b, -2, "maintain");
    if (roll(b, 900) == 0) b->broken = true;
    for (uint32_t n = roll(b, 3); n; n--) happen(b);
  }
  return called(b, b->broken ? -1 : 0, "maintain");
}

static void put(char **p, size_t *left, const char *fmt, ...) {
  va_list ap;
  va_start(ap, fmt);
  int n = vsnprintf(*p, *left, fmt, ap);
  va_end(ap);
  if (n < 0 || (size_t)n >= *left) n = (int)*left - 1;
  *p += n; *left -= (size_t)n;
}
static void hex(char **p, size_t *left, const char *s) { for (; *s; s++) put(p, left, "%02x", (unsigned char)*s); }
static void seen(struct link_bus *b, char **p, size_t *left, int at) {
  if (at == UNCLEAR) put(p, left, "\t2\t0\t0");
  else if (at == NONE) put(p, left, "\t0\t0\t0");
  else put(p, left, "\t1\t%u\t%" PRIu64, b->sinks[at].id, b->sinks[at].serial);
}
static void text_of(struct link_bus *b, char *p, size_t left) {
  char error[32];
  int ready = 0;
  for (int i = 0; i < 4; i++) ready += b->sinks[i].here;
  snprintf(error, sizeof(error), "%016" PRIx64, b->calls);
  bool complete = b->card >= 0 && b->ready;
  put(&p, &left, "bus\t%d\t%d\t%d\t%d\t%d\t%d\t%" PRIu64 "\t", !b->broken, b->metadata, ready, b->card,
      b->card < 0 ? 0 : b->ready ? 3 : 1, complete ? 8 : 0, b->generation * 100000 + b->sinks[0].serial +
      b->sinks[1].serial * 3 + b->sinks[2].serial * 5 + b->sinks[3].serial * 7);
  hex(&p, &left, error);
  put(&p, &left, "\nout\t0\t0\t0\t0\t\t\n");
  for (int i = 0; i < 4; i++) {
    struct fake_sink *s = &b->sinks[i];
    put(&p, &left, "level\t%d\t%d\t%.6f\t%d\n", i + 1, s->known, s->known ? (double)s->volume : 0.0, s->known && s->mute);
    put(&p, &left, "owned\t%d\t%u\t%" PRIu64 "\n", i + 1, s->id, s->serial);
  }
  for (int i = STREAMS - 1; i >= 0; i--) {
    struct fake_stream *s = &b->streams[i];
    if (!s->here) continue;
    const char *const *a = apps[s->app];
    put(&p, &left, "stream\t%u\t%" PRIu64 "\t%d\t%d\t%d\t%d\t%d\t%d\t%d\t", s->id, s->serial, 20 + s->app, 400 + s->app,
        s->state, s->linked >= 0 && s->linked < 4 ? s->linked + 1 : 0, s->fixed,
        s->target >= 0 && s->target < 4 ? s->target + 1 : 0, s->info);
    for (int k = 0; k < 2; k++) { hex(&p, &left, s->info ? a[k] : ""); put(&p, &left, "\t"); }
    put(&p, &left, "\t"); hex(&p, &left, a[2]);
    put(&p, &left, "\t\t%.6f\t%d\n", s->known ? (double)s->volume : -1.0, s->known && s->mute);
    put(&p, &left, "route\t%u\t%" PRIu64, s->id, s->serial);
    seen(b, &p, &left, s->target); seen(b, &p, &left, s->linked);
    put(&p, &left, "\n");
  }
  put(&p, &left, "default\t"); hex(&p, &left, b->sinks[b->now].name);
  put(&p, &left, "\t"); if (b->chosen >= 0) hex(&p, &left, b->sinks[b->chosen].name);
  put(&p, &left, "\n");
  for (int i = SINKS - 1; i >= 0; i--) {
    struct fake_sink *s = &b->sinks[i];
    if (!s->here) continue;
    put(&p, &left, "output\t%u\t%" PRIu64 "\t", s->id, s->serial);
    hex(&p, &left, s->name); put(&p, &left, "\t"); hex(&p, &left, s->text);
    put(&p, &left, "\t\t\t0\t\t%.6f\t%d\n", s->known ? (double)s->volume : -1.0, s->known && s->mute);
  }
}
int lb_routing_snapshot(struct link_bus *b, char *out, size_t size) {
  b->looks++;
  if (b->looks > 1 && roll(b, 80) == 0) return called(b, -1, "look");
  for (int i = 0; i < STREAMS; i++) { /* links follow a little later */
    struct fake_stream *s = &b->streams[i];
    if (s->here && roll(b, 5)) s->linked = s->target == UNCLEAR ? NONE : s->target == NONE ? b->now : s->target;
  }
  called(b, 0, "look");
  text_of(b, out, size);
  return 0;
}
int lb_snapshot(struct link_bus *b, char *out, size_t size) { (void)b; (void)out; (void)size; return -1; }

static struct fake_stream *stream_at(struct link_bus *b, uint32_t node, uint64_t serial) {
  for (int i = 0; i < STREAMS; i++)
    if (b->streams[i].here && b->streams[i].id == node && (!serial || b->streams[i].serial == serial)) return &b->streams[i];
  return NULL;
}
static int sink_named(struct link_bus *b, const char *name) {
  for (int i = 0; i < SINKS; i++) if (b->sinks[i].here && !strcmp(b->sinks[i].name, name)) return i;
  return NONE;
}
static int point(struct link_bus *b, struct fake_stream *s, int target) {
  if (!s || s->fixed || !b->metadata || roll(b, 14) == 0) return -1;
  s->target = target; b->last[s->app] = target;
  return 0;
}
int lb_route(struct link_bus *b, uint32_t node, uint64_t serial, int channel) {
  return called(b, point(b, stream_at(b, node, serial), channel ? channel - 1 : NONE), "route %u %" PRIu64 " %d", node, serial, channel);
}
int lb_target_name(struct link_bus *b, uint32_t node, char *out, size_t size) {
  struct fake_stream *s = stream_at(b, node, 0);
  if (!s || s->target < 4) return called(b, -1, "name %u", node);
  snprintf(out, size, "%s", b->sinks[s->target].name);
  return called(b, 0, "name %u", node);
}
int lb_route_named(struct link_bus *b, uint32_t node, uint64_t serial, const char *name) {
  int sink = sink_named(b, name);
  return called(b, point(b, stream_at(b, node, serial), sink < 4 ? NONE : sink), "named %u %" PRIu64 " %s", node, serial, name);
}
static void adjust(float *volume, bool *mute, bool *known, float v, int m) {
  if (v >= 0.f) *volume = v;
  if (m >= 0) *mute = m != 0;
  *known = true;
}
int lb_set_level(struct link_bus *b, int channel, float v, int m) {
  struct fake_sink *s = &b->sinks[channel - 1];
  int result = roll(b, 14) ? 0 : -1;
  if (!result) adjust(&s->volume, &s->mute, &s->known, v, m);
  return called(b, result, "level %d %a %d", channel, (double)v, m);
}
int lb_set_stream_level(struct link_bus *b, uint32_t node, float v, int m) {
  struct fake_stream *s = stream_at(b, node, 0);
  int result = s && roll(b, 14) ? 0 : -1;
  if (!result) adjust(&s->volume, &s->mute, &s->known, v, m);
  return called(b, result, "stream %u %a %d", node, (double)v, m);
}
int lb_set_output_level(struct link_bus *b, const char *name, float v, int m) {
  int at = sink_named(b, name);
  if (at >= 0) adjust(&b->sinks[at].volume, &b->sinks[at].mute, &b->sinks[at].known, v, m);
  return called(b, at >= 0 ? 0 : -1, "output %s %a %d", name, (double)v, m);
}
int lb_set_default_output(struct link_bus *b, const char *name) {
  int at = sink_named(b, name);
  if (at >= 0 && roll(b, 14) == 0) at = NONE;
  if (at >= 0) b->now = b->chosen = at;
  return called(b, at >= 0 ? 0 : -1, "default %s", name);
}

/* As in link_bus_guarded.inc: refused when anything differs from the look it
 * was planned on, and may stop halfway. */
static int guard(struct link_bus *b, const char *expected, size_t len, char *scratch, size_t size) {
  text_of(b, scratch, size);
  if (strlen(scratch) != len || memcmp(expected, scratch, len) || roll(b, 25) == 0) return -1;
  return roll(b, 30) == 0 ? -3 : 0;
}
static int sink_at(struct link_bus *b, struct lb_endpoint e) {
  if (!e.node && !e.serial && !e.channel) return NONE;
  for (int i = 0; i < SINKS; i++)
    if (b->sinks[i].here && b->sinks[i].id == e.node && b->sinks[i].serial == e.serial && (int)e.channel == (i < 4 ? i + 1 : 0)) return i;
  return UNCLEAR;
}
int lb_guarded_apply(struct link_bus *b, const char *expected, size_t len, char *scratch, size_t size,
                     const struct lb_change *changes, size_t count, const struct lb_endpoint *set_default, uint32_t ms) {
  int result = ms ? guard(b, expected, len, scratch, size) : -3;
  for (size_t i = 0; i < count; i++) {
    struct lb_change c = changes[i];
    struct fake_stream *s = stream_at(b, c.stream.node, c.stream.serial);
    int to = sink_at(b, c.target);
    if (!s || s->fixed || to == UNCLEAR) { if (!result) result = -1; }
    else if (!result && roll(b, 20) == 0) result = -2;
    else if (!result) { s->target = to; b->last[s->app] = to; }
    called(b, result, "apply %u %" PRIu64 " %u %" PRIu64 " %u", c.stream.node, c.stream.serial, c.target.node, c.target.serial, c.target.channel);
  }
  if (set_default) {
    int to = sink_at(b, *set_default);
    if (!result && to == UNCLEAR) result = -2;
    if (!result) { b->chosen = to; if (to >= 0) b->now = to; }
    called(b, result, "apply default %u %" PRIu64 " %u", set_default->node, set_default->serial, set_default->channel);
  }
  return called(b, result, "applied %zu", count);
}
int lb_guarded_level(struct link_bus *b, const char *expected, size_t len, char *scratch, size_t size,
                     const struct lb_endpoint *ids, size_t count, uint32_t kind, float v, int m, uint32_t ms) {
  int result = ms ? guard(b, expected, len, scratch, size) : -3;
  for (size_t i = 0; i < count; i++) {
    struct fake_stream *s = kind == 3 ? stream_at(b, ids[i].node, ids[i].serial) : NULL;
    int at = kind == 3 ? NONE : sink_at(b, ids[i]);
    if (!result && !s && at < 0) result = -1;
    else if (!result && roll(b, 20) == 0) result = -2;
    else if (!result && s) adjust(&s->volume, &s->mute, &s->known, v, m);
    else if (!result) adjust(&b->sinks[at].volume, &b->sinks[at].mute, &b->sinks[at].known, v, m);
    called(b, result, "adjust %u %u %" PRIu64 " %u %a %d", kind, ids[i].node, ids[i].serial, ids[i].channel, (double)v, m);
  }
  return result;
}

/* The watcher isn't part of this test. */
uint64_t lw_open(void) { return 0; }
int32_t lw_refresh(uint64_t w) { (void)w; return -1; }
int32_t lw_snapshot(uint64_t w, uint8_t *out, size_t size) { (void)w; (void)out; (void)size; return -1; }
void lw_close(uint64_t w) { (void)w; }
