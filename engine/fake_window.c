/* window.c without a window: both ends of its sockets stay here. Socket n + 8
 * is the window's end of socket n. Used only by run-changes.sh. */
#include <errno.h>
#include <stdint.h>
#include <stdlib.h>
#include <sys/socket.h>
#include <unistd.h>

enum { SOCKETS = 5 };
struct lv_window { int fd[2][SOCKETS]; };

int32_t lv_open(const char *path, const uint8_t *style, size_t size, uint32_t hidden, uint64_t *out) {
  (void)path; (void)style; (void)size; (void)hidden;
  struct lv_window *w = calloc(1, sizeof(*w));
  if (!w) return -ENOMEM;
  for (int i = 0; i < SOCKETS; i++) {
    int pair[2];
    if (socketpair(AF_UNIX, SOCK_DGRAM | SOCK_CLOEXEC | SOCK_NONBLOCK, 0, pair)) abort();
    w->fd[0][i] = pair[0];
    w->fd[1][i] = pair[1];
  }
  *out = (uint64_t)(uintptr_t)w;
  return 0;
}
static int lv_end(uint64_t window, uint32_t which) {
  return ((struct lv_window *)(uintptr_t)window)->fd[which >= 8][which & 7];
}
int32_t lv_alive(uint64_t window) { return window != 0; }
int32_t lv_send(uint64_t window, uint32_t which, const uint8_t *bytes, size_t size) {
  return send(lv_end(window, which), bytes, size, MSG_NOSIGNAL) == (ssize_t)size;
}
int32_t lv_receive(uint64_t window, uint32_t which, uint8_t *bytes, size_t room) {
  return (int32_t)recv(lv_end(window, which), bytes, room, MSG_TRUNC);
}
void lv_close(uint64_t window) {
  struct lv_window *w = (struct lv_window *)(uintptr_t)window;
  for (int i = 0; i < SOCKETS; i++) { close(w->fd[0][i]); close(w->fd[1][i]); }
  free(w);
}
