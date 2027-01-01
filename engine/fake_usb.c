/* A pretend libusb with a pretend Studio, for run-usb.sh and check-graph.sh
 * only. It opens nothing. Without /fake/mode it misbehaves at random, the same
 * way for every engine given the same /fake/seed. With it, it acts like a
 * healthy Studio whose streaming PC does what the file says. */
#define _GNU_SOURCE
#include <fcntl.h>
#include <libusb.h>
#include <stdarg.h>
#include <stdbool.h>
#include <stdint.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <sys/stat.h>
#include <unistd.h>

#define ROOT "/sys/devices/pretend/usb1/1-4"
#define SPARE "/sys/devices/spare"
struct libusb_context { int unused; };
struct libusb_device_handle { bool claimed; int alternate; };
static struct libusb_context context;
static struct libusb_device_handle handle;
static uint64_t state;
static bool scripted;

static uint64_t next(void) {
  uint64_t z = state += 0x9e3779b97f4a7c15;
  z = (z ^ (z >> 30)) * 0xbf58476d1ce4e5b9;
  z = (z ^ (z >> 27)) * 0x94d049bb133111eb;
  return z ^ (z >> 31);
}
static bool one_in(unsigned n) { return !scripted && next() % n == 0; }
static int say(int code, const char *format, ...) {
  FILE *f = fopen("/fake/log", "a");
  if (!f) abort();
  va_list args;
  va_start(args, format);
  vfprintf(f, format, args);
  va_end(args);
  fprintf(f, " = %d\n", code);
  fclose(f);
  return code;
}
/* Unplugged and plugged in again: the same path, but another device. */
static void swap_device(void) {
  if (renameat2(AT_FDCWD, ROOT, AT_FDCWD, SPARE, RENAME_EXCHANGE)) abort();
  say(0, "swapped");
}
static void show_alternate(int n) {
  FILE *f = fopen(ROOT "/1-4:1.3/bAlternateSetting", "w");
  if (!f) return;
  fprintf(f, "%2d\n", n);
  fclose(f);
}
static int fault(void) {
  static const int codes[] = {LIBUSB_ERROR_IO, LIBUSB_ERROR_ACCESS, LIBUSB_ERROR_NO_DEVICE, LIBUSB_ERROR_BUSY,
                              LIBUSB_ERROR_TIMEOUT, LIBUSB_ERROR_PIPE, LIBUSB_ERROR_OTHER};
  return codes[next() % 7];
}

const struct libusb_version *libusb_get_version(void) {
  static const struct libusb_version v = {1, 0, 29, 0, "", ""};
  return &v;
}
int libusb_init_context(libusb_context **ctx, const struct libusb_init_option *options, int count) {
  scripted = !access("/fake/mode", F_OK);
  FILE *f = fopen("/fake/seed", "r+");
  unsigned long long seed = 0;
  if (f) {
    if (fscanf(f, "%llu", &seed) != 1) abort();
    rewind(f);
    fprintf(f, "%llu\n", seed + 1);
    fclose(f);
  }
  state = seed * 0x2545f4914f6cdd1d;
  if (one_in(40)) return say(fault(), "init");
  *ctx = &context;
  return say(0, "init %d %d", count, options->option);
}
void libusb_exit(libusb_context *ctx) { say(0, "exit %d", ctx == &context); }
int libusb_wrap_sys_device(libusb_context *ctx, intptr_t fd, libusb_device_handle **out) {
  char path[64], node[64] = "";
  snprintf(path, sizeof(path), "/proc/self/fd/%d", (int)fd);
  if (readlink(path, node, sizeof(node) - 1) < 0) abort();
  if (one_in(40)) return say(fault(), "wrap");
  handle = (struct libusb_device_handle){0};
  *out = &handle;
  return say(0, "wrap %d %s", ctx == &context, node);
}
void libusb_close(libusb_device_handle *h) { say(0, "close %d", h == &handle); }
int libusb_claim_interface(libusb_device_handle *h, int n) {
  if (one_in(40)) return say(fault(), "claim %d", n);
  if (one_in(40)) swap_device();
  h->claimed = true;
  return say(0, "claim %d", n);
}
int libusb_release_interface(libusb_device_handle *h, int n) {
  if (!h->claimed) return say(LIBUSB_ERROR_NOT_FOUND, "release %d", n);
  h->claimed = false;
  show_alternate(0);
  return say(0, "release %d", n);
}
int libusb_set_interface_alt_setting(libusb_device_handle *h, int n, int alternate) {
  if (one_in(40)) return say(fault(), "select %d %d", n, alternate);
  if (!h->claimed) return say(LIBUSB_ERROR_NOT_FOUND, "select %d %d", n, alternate);
  h->alternate = alternate;
  if (!one_in(40)) show_alternate(alternate);
  return say(0, "select %d %d", n, alternate);
}
int libusb_clear_halt(libusb_device_handle *h, unsigned char endpoint) {
  (void)h;
  if (one_in(40)) return say(fault(), "clear %02x", endpoint);
  return say(0, "clear %02x", endpoint);
}

static size_t unhex(const char *text, uint8_t *out, size_t room) {
  size_t n = 0;
  unsigned byte;
  for (; n < room && sscanf(text, "%2x", &byte) == 1; text += 2) out[n++] = (uint8_t)byte;
  return n;
}
static void word(uint8_t *out, uint32_t w) { for (int i = 0; i < 4; i++) out[i] = (uint8_t)(w >> (8 * i)); }
/* What BEACN App answers. Returns its length, or an error after waiting. */
static int reply(uint8_t *out, int room, unsigned ms, bool hello) {
  memset(out, 0, (size_t)room);
  if (scripted) {
    char mode[2048] = "";
    FILE *f = fopen("/fake/mode", "r");
    if (!f || !fgets(mode, sizeof(mode), f)) abort();
    fclose(f);
    if (!strncmp(mode, "quiet", 5)) { usleep(ms * 1000); return LIBUSB_ERROR_TIMEOUT; }
    if (!hello) return (int)unhex(mode, out, (size_t)room);
  }
  if (hello) {
    word(out, one_in(20) ? (uint32_t)next() : 0xA2000000);
    return one_in(20) ? (int)(next() % 513) : room;
  }
  size_t n = 4;
  for (unsigned i = (unsigned)(next() % 5); i; i--) {
    size_t length = next() % 24 + (one_in(15) ? 230 : 0);
    if (n + length + 3 > (size_t)room) break;
    out[n++] = (uint8_t)length;
    out[n++] = (uint8_t)(one_in(6) ? next() : next() % 5);
    while (length--) out[n++] = (uint8_t)(one_in(60) ? next() : 0x20 + next() % 95);
  }
  n++;
  uint32_t w = 0xAC000000 | (uint32_t)(n - 4);
  if (one_in(6)) w = 0xACFFFFFF;
  if (one_in(6)) w = 0xAC000000;
  if (one_in(25)) w = (uint32_t)next();
  word(out, w);
  if (one_in(25)) return (int)(next() % n);
  return one_in(2) ? room : (int)n;
}
int libusb_bulk_transfer(libusb_device_handle *h, unsigned char endpoint, unsigned char *bytes, int length, int *moved,
                         unsigned int ms) {
  static uint32_t last;
  if (!h->claimed || h->alternate != 1) return say(LIBUSB_ERROR_IO, "bulk %02x while closed", endpoint);
  int code = one_in(50) ? fault() : 0;
  if (endpoint & 0x80) {
    uint8_t own[512];
    int n = reply(own, length, ms, last == 0xA1000000);
    if (n < 0) { code = n; n = 0; }
    memcpy(bytes, own, (size_t)n);
    *moved = n;
    say(code, "read %02x %d %u %d", endpoint, length, ms, n);
  } else {
    char text[1025] = "";
    for (int i = 0; i < length && i < 512; i++) sprintf(text + 2 * i, "%02x", bytes[i]);
    last = length == 4 ? (uint32_t)bytes[0] | (uint32_t)bytes[1] << 8 | (uint32_t)bytes[2] << 16 | (uint32_t)bytes[3] << 24 : 0;
    *moved = one_in(50) ? (int)(next() % (unsigned)(length + 1)) : length;
    say(code, "write %02x %s %u %d", endpoint, text, ms, *moved);
  }
  if (one_in(60)) swap_device();
  return code;
}

/* Linked by the Rust engine for its older tools. Neither engine calls them. */
static int never(void) { say(-99, "unexpected call"); abort(); }
libusb_device *libusb_get_device(libusb_device_handle *h) { (void)h; never(); return NULL; }
int libusb_get_device_descriptor(libusb_device *d, struct libusb_device_descriptor *out) { (void)d; (void)out; return never(); }
uint8_t libusb_get_bus_number(libusb_device *d) { (void)d; return (uint8_t)never(); }
uint8_t libusb_get_device_address(libusb_device *d) { (void)d; return (uint8_t)never(); }
int libusb_get_device_speed(libusb_device *d) { (void)d; return never(); }
int libusb_get_configuration(libusb_device_handle *h, int *out) { (void)h; (void)out; return never(); }
int libusb_kernel_driver_active(libusb_device_handle *h, int n) { (void)h; (void)n; return never(); }
