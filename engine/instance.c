/* One LinX per desktop session: the same lock and socket as
 * app-gpui/src/single_instance.rs, so the two engines never run together.
 * What the messages mean is decided in instance.blood. */
#include <errno.h>
#include <fcntl.h>
#include <stdbool.h>
#include <stdint.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <sys/file.h>
#include <sys/socket.h>
#include <sys/stat.h>
#include <sys/time.h>
#include <sys/un.h>
#include <time.h>
#include <unistd.h>

struct li_instance { int lock, listener; struct sockaddr_un at; };

static bool li_address(const char *dir, struct sockaddr_un *at) {
  *at = (struct sockaddr_un){.sun_family = AF_UNIX};
  int n = snprintf(at->sun_path, sizeof(at->sun_path), "%s/linx-instance.sock", dir);
  return n > 0 && (size_t)n < sizeof(at->sun_path);
}
/* 1 and a handle as the only LinX, 0 when another one runs, or -errno. */
int32_t li_claim(const char *dir, uint64_t *out) {
  *out = 0;
  struct li_instance *i = calloc(1, sizeof(*i));
  if (!i) return -ENOMEM;
  i->lock = i->listener = -1;
  char path[4096];
  struct stat s;
  int n = snprintf(path, sizeof(path), "%s/linx.lock", dir), result = -ENAMETOOLONG;
  if (n < 0 || (size_t)n >= sizeof(path) || !li_address(dir, &i->at)) goto failed;
  i->lock = open(path, O_WRONLY | O_CREAT | O_CLOEXEC, 0600);
  if (i->lock < 0) { result = -errno; goto failed; }
  if (flock(i->lock, LOCK_EX | LOCK_NB)) { result = errno == EWOULDBLOCK ? 0 : -errno; goto failed; }
  /* With the lock held, a socket left here is stale. */
  if (!lstat(i->at.sun_path, &s) && S_ISSOCK(s.st_mode) && unlink(i->at.sun_path)) { result = -errno; goto failed; }
  i->listener = socket(AF_UNIX, SOCK_STREAM | SOCK_NONBLOCK | SOCK_CLOEXEC, 0);
  if (i->listener < 0 || bind(i->listener, (struct sockaddr *)&i->at, sizeof(i->at)) ||
      chmod(i->at.sun_path, 0600) || listen(i->listener, 128)) { result = -errno; goto failed; }
  *out = (uint64_t)(uintptr_t)i;
  return 1;
failed:
  if (i->listener >= 0) close(i->listener);
  if (i->lock >= 0) close(i->lock);
  free(i);
  return result;
}
void li_release(uint64_t instance) {
  struct li_instance *i = (struct li_instance *)(uintptr_t)instance;
  if (!i) return;
  unlink(i->at.sun_path);
  close(i->listener);
  close(i->lock);
  free(i);
}
/* A waiting launch, or -1. */
int32_t li_accept(uint64_t instance) {
  struct li_instance *i = (struct li_instance *)(uintptr_t)instance;
  return i ? accept4(i->listener, NULL, NULL, SOCK_NONBLOCK | SOCK_CLOEXEC) : -1;
}
/* Bytes read, 0 when nothing came yet, -1 when it is over. */
int32_t li_read(int32_t client, uint8_t *bytes, size_t room) {
  ssize_t n = recv(client, bytes, room, 0);
  if (n > 0) return (int32_t)n;
  return n < 0 && (errno == EAGAIN || errno == EINTR) ? 0 : -1;
}
void li_done(int32_t client, int32_t accepted) {
  if (accepted && send(client, "ok\n", 3, MSG_NOSIGNAL) != 3) { /* the launcher left */ }
  close(client);
}
/* Hand a launch to the running LinX. 0 once it confirmed, or -errno. */
int32_t li_ask(const char *dir, const uint8_t *bytes, size_t size) {
  struct sockaddr_un at;
  if (!li_address(dir, &at)) return -ENAMETOOLONG;
  int fd = socket(AF_UNIX, SOCK_STREAM | SOCK_CLOEXEC, 0);
  if (fd < 0) return -errno;
  /* A starting LinX opens its socket right after taking the lock. */
  for (int tries = 0; connect(fd, (struct sockaddr *)&at, sizeof(at)); tries++) {
    if (tries == 30) { int e = errno; close(fd); return -e; }
    nanosleep(&(struct timespec){.tv_nsec = 100000000}, NULL);
  }
  struct timeval wait = {.tv_sec = 2};
  setsockopt(fd, SOL_SOCKET, SO_SNDTIMEO, &wait, sizeof(wait));
  setsockopt(fd, SOL_SOCKET, SO_RCVTIMEO, &wait, sizeof(wait));
  char reply[3];
  int result = 0;
  for (size_t at_byte = 0; at_byte < size && !result;) {
    ssize_t n = send(fd, bytes + at_byte, size - at_byte, MSG_NOSIGNAL);
    if (n > 0) at_byte += (size_t)n; else result = n < 0 ? -errno : -EPIPE;
  }
  if (!result) {
    ssize_t n = recv(fd, reply, 3, MSG_WAITALL);
    result = n < 0 ? -errno : n == 3 && !memcmp(reply, "ok\n", 3) ? 0 : -EPROTO;
  }
  close(fd);
  return result;
}
