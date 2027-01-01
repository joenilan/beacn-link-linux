/* Used only by check-graph.sh on its private PipeWire: over the watcher's
 * connection, try the changes PipeWire should refuse it. */
#include "watch.c"

static uint64_t seen(uint64_t w, char *text, size_t size) {
  for (int i = 0; i < 5; i++) { lw_refresh(w); usleep(60000); }
  return (uint64_t)lw_snapshot(w, (uint8_t *)text, size);
}

int main(void) {
  static char before[1 << 20], after[1 << 20];
  /* One connection tries, a second one reads what PipeWire really did. */
  uint64_t w = lw_open(), eye = lw_open();
  struct link_bus *b = (struct link_bus *)(uintptr_t)w;
  if (!b || seen(w, after, sizeof(after)) < 100 || !eye || seen(eye, before, sizeof(before)) < 100) return 2;
  struct lb_object *s = b->objects;
  while (s && !spa_streq(lb_prop(s, PW_KEY_MEDIA_CLASS), "Stream/Output/Audio")) s = s->next;
  if (!s) return 3;
  const char *names[] = {"route", "app volume", "output volume", "default output"};
  int failed = 0;
  for (int i = 0; i < 4; i++) {
    pw_thread_loop_lock(b->loop);
    uint32_t id = s->id;
    uint64_t serial = s->serial;
    pw_thread_loop_unlock(b->loop);
    if (i == 0) lb_route(b, id, serial, 2);
    if (i == 1) lb_set_stream_level(b, id, 0.1f, 1);
    if (i == 2) lb_set_output_level(b, "linx_test_primary", 0.1f, 1);
    if (i == 3) lb_set_default_output(b, "linx_test_secondary");
    lw_refresh(w);
    if (seen(eye, after, sizeof(after)) > 100 && !strcmp(before, after)) continue;
    fprintf(stderr, "NOT REFUSED: %s\n--- before\n%s--- after\n%s", names[i], before, after);
    failed = 1;
    strcpy(before, after);
  }
  lw_close(eye);
  lw_close(w);
  return failed;
}
