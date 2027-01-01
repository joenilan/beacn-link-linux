/* Level meters: native/link_bus.c fills them on PipeWire's audio thread, and
 * meters.blood reads them from any other one without ever making it wait. */
#include <stdatomic.h>
#include <stdint.h>
#include <stdlib.h>
#include <string.h>

enum { LM_METERS = 8 };
/* The same layout as in native/link_bus.c. */
struct meter_mailbox {
  _Atomic uint32_t valid, sequence;
  _Atomic uint32_t peak[2], power[2];
  _Atomic uint64_t frames;
};
_Static_assert(sizeof(struct meter_mailbox) == 32, "meter layout");
struct lm_reading { float peak[2], power[2]; uint64_t frames; uint32_t sequence, unused; };
struct lm_meters { struct meter_mailbox *list[LM_METERS]; struct meter_mailbox box[LM_METERS]; };

/* `list` comes first, so the result is also what lb_open takes. */
uint64_t lm_new(void) {
  struct lm_meters *m = calloc(1, sizeof(*m));
  if (m) for (int i = 0; i < LM_METERS; i++) m->list[i] = &m->box[i];
  return (uint64_t)(uintptr_t)m;
}
/* Only after lb_close. */
void lm_free(uint64_t meters) { free((void *)(uintptr_t)meters); }

/* 1 with one whole reading, 0 without one. */
int32_t lm_read(uint64_t meters, uint32_t which, struct lm_reading *out) {
  struct lm_meters *m = (struct lm_meters *)(uintptr_t)meters;
  if (!m || which >= LM_METERS) return 0;
  struct meter_mailbox *b = &m->box[which];
  for (int tries = 0; tries < 4; tries++) {
    if (atomic_load(&b->valid) != 1) return 0;
    uint32_t sequence = atomic_load(&b->sequence);
    if (sequence & 1) continue;
    struct lm_reading r = {.sequence = sequence, .frames = atomic_load(&b->frames)};
    for (int side = 0; side < 2; side++) {
      uint32_t p = atomic_load(&b->peak[side]), q = atomic_load(&b->power[side]);
      memcpy(&r.peak[side], &p, 4);
      memcpy(&r.power[side], &q, 4);
    }
    if (atomic_load(&b->sequence) != sequence || atomic_load(&b->valid) != 1) continue;
    *out = r;
    return 1;
  }
  return 0;
}
