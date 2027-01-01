/* The Studio's control channel, one pinned device per handle. Which device,
 * which steps and every time limit are decided in studio.blood. Each call first
 * checks that the handle still belongs to the same device node. Only interface
 * 3 is ever claimed: the audio interfaces stay with the kernel. */
#include <errno.h>
#include <fcntl.h>
#include <libusb.h>
#include <limits.h>
#include <stdbool.h>
#include <stdint.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <sys/stat.h>
#include <unistd.h>

enum { LU_FOREIGN = -9001, LU_REFUSED = -9002, LU_INTERFACE = 3, LU_OUT = 0x03, LU_IN = 0x83 };
struct lu_stamp { uint64_t sys_dev, sys_ino, node_dev, node_ino, node_rdev; };
struct lu_device {
  libusb_context *context;
  libusb_device_handle *handle;
  int fd;
  bool claimed;
  char root[PATH_MAX], node[64];
  struct lu_stamp stamp;
};

static bool lu_stamp(const struct lu_device *d, struct lu_stamp *out) {
  struct stat s, n;
  if (stat(d->root, &s) || lstat(d->node, &n) || !S_ISDIR(s.st_mode) || !S_ISCHR(n.st_mode)) return false;
  *out = (struct lu_stamp){s.st_dev, s.st_ino, n.st_dev, n.st_ino, n.st_rdev};
  return true;
}
static bool lu_holds(const struct lu_device *d) {
  struct stat f;
  return d->fd >= 0 && !fstat(d->fd, &f) && f.st_dev == d->stamp.node_dev && f.st_ino == d->stamp.node_ino &&
         f.st_rdev == d->stamp.node_rdev;
}
static bool lu_same(const struct lu_device *d) {
  struct lu_stamp now;
  return d->handle && lu_stamp(d, &now) && !memcmp(&now, &d->stamp, sizeof(now)) && lu_holds(d);
}
static bool lu_cached(const struct lu_device *d, const uint8_t *expected, size_t size) {
  char path[PATH_MAX + 16];
  snprintf(path, sizeof(path), "%s/descriptors", d->root);
  FILE *f = fopen(path, "re");
  uint8_t *now = malloc(size + 1);
  bool same = f && now && fread(now, 1, size + 1, f) == size && !memcmp(now, expected, size);
  free(now);
  if (f) fclose(f);
  return same;
}

/* Releasing the claim puts alternate 0 back. */
void lu_close(uint64_t device) {
  struct lu_device *d = (struct lu_device *)(uintptr_t)device;
  if (!d) return;
  if (d->claimed) libusb_release_interface(d->handle, LU_INTERFACE);
  if (d->handle) libusb_close(d->handle);
  if (d->fd >= 0) close(d->fd);
  if (d->context) libusb_exit(d->context);
  free(d);
}

/* Opens exactly the node of `root`, a canonical sysfs path ending in NUL. */
int32_t lu_open(const char *root, uint32_t bus, uint32_t address, const uint8_t *expected, size_t size, uint64_t *out) {
  *out = 0;
  const struct libusb_version *v = libusb_get_version();
  if (v->major < 1 || (v->major == 1 && v->minor == 0 && v->micro < 27)) return LU_REFUSED;
  if (strlen(root) >= PATH_MAX) return LU_REFUSED;
  struct lu_device *d = calloc(1, sizeof(*d));
  if (!d) return LU_FOREIGN;
  d->fd = -1;
  strcpy(d->root, root);
  snprintf(d->node, sizeof(d->node), "/dev/bus/usb/%03u/%03u", bus, address);
  struct lu_stamp again;
  int result = LU_FOREIGN;
  if (!lu_cached(d, expected, size)) result = LU_REFUSED;
  else if (lu_stamp(d, &d->stamp)) {
    d->fd = open(d->node, O_RDWR | O_CLOEXEC | O_NOFOLLOW);
    if (d->fd < 0) result = errno;
    else if (!lu_holds(d) || !lu_stamp(d, &again) || memcmp(&again, &d->stamp, sizeof(again))) result = LU_REFUSED;
    else {
      struct libusb_init_option option = {.option = LIBUSB_OPTION_NO_DEVICE_DISCOVERY};
      result = libusb_init_context(&d->context, &option, 1);
      if (result >= 0) result = libusb_wrap_sys_device(d->context, d->fd, &d->handle);
    }
  }
  if (result < 0 || !d->handle) { lu_close((uint64_t)(uintptr_t)d); return result; }
  *out = (uint64_t)(uintptr_t)d;
  return 0;
}

int32_t lu_claim(uint64_t device) {
  struct lu_device *d = (struct lu_device *)(uintptr_t)device;
  if (!d || !lu_same(d)) return LU_FOREIGN;
  int result = libusb_claim_interface(d->handle, LU_INTERFACE);
  if (result >= 0) d->claimed = true;
  return result;
}
int32_t lu_select(uint64_t device, uint32_t alternate) {
  struct lu_device *d = (struct lu_device *)(uintptr_t)device;
  if (!d || alternate > 1 || !d->claimed || !lu_same(d)) return LU_FOREIGN;
  return libusb_set_interface_alt_setting(d->handle, LU_INTERFACE, (int)alternate);
}
int32_t lu_clear_input(uint64_t device) {
  struct lu_device *d = (struct lu_device *)(uintptr_t)device;
  if (!d || !d->claimed || !lu_same(d)) return LU_FOREIGN;
  return libusb_clear_halt(d->handle, LU_IN);
}
/* Bytes moved, or negative. Never retried: part of a failed one may count. */
int32_t lu_write(uint64_t device, const uint8_t *bytes, size_t size, uint32_t ms) {
  struct lu_device *d = (struct lu_device *)(uintptr_t)device;
  uint8_t own[512];
  int moved = 0;
  if (!d || !ms || size > sizeof(own) || !d->claimed || !lu_same(d)) return LU_FOREIGN;
  memcpy(own, bytes, size);
  int result = libusb_bulk_transfer(d->handle, LU_OUT, own, (int)size, &moved, ms);
  return result < 0 ? result : moved < 0 || (size_t)moved > size ? LU_FOREIGN : moved;
}
int32_t lu_read(uint64_t device, uint8_t *bytes, size_t size, uint32_t ms) {
  struct lu_device *d = (struct lu_device *)(uintptr_t)device;
  int moved = 0;
  if (!d || !ms || size > 512 || !d->claimed || !lu_same(d)) return LU_FOREIGN;
  int result = libusb_bulk_transfer(d->handle, LU_IN, bytes, (int)size, &moved, ms);
  return result < 0 ? result : moved < 0 || (size_t)moved > size ? LU_FOREIGN : moved;
}
