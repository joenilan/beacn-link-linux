/* Starts the window (linx-console) and owns its private sockets: one pair
 * each for the display, its requests, focus, appearance and settings. Nothing
 * else can reach them. What the messages mean is decided in window.blood. */
#include <errno.h>
#include <fcntl.h>
#include <signal.h>
#include <spawn.h>
#include <stdbool.h>
#include <stdint.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <sys/socket.h>
#include <sys/wait.h>
#include <time.h>
#include <unistd.h>

enum { LV_FEED, LV_CONTROL, LV_FOCUS, LV_STYLE, LV_SETTINGS, LV_SOCKETS };
static const char *const lv_names[] = {NULL, NULL, "LINX_ACTIVATION_FD", "LINX_APPEARANCE_FD", "LINX_SETTINGS_FD"};
/* Never handed on, whatever LinX itself was started with. */
static const char *const lv_dropped[] = {
  "LINX_BLOOD_MONITOR", "LINX_BLOOD_CONTROL", "LINX_MONITOR_READER", "LINX_MAP_TRIAL", "LINX_MAP_CONTROL",
  "LINX_ACTIVATION_FD", "LINX_APPEARANCE_FD", "LINX_SETTINGS_FD", "LINX_WAYLAND_ACTIVATION", "LINX_START_HIDDEN",
  "XDG_ACTIVATION_TOKEN", "WAYLAND_DEBUG"};
struct lv_window { pid_t pid; int fd[LV_SOCKETS]; };
extern char **environ;

static bool lv_kept(const char *entry) {
  size_t n = strcspn(entry, "=");
  for (size_t i = 0; i < sizeof(lv_dropped) / sizeof(*lv_dropped); i++)
    if (strlen(lv_dropped[i]) == n && !strncmp(entry, lv_dropped[i], n)) return false;
  return true;
}
static int lv_spawn(struct lv_window *w, const char *path, bool hidden, const int peer[LV_SOCKETS]) {
  size_t count = 0, used = 0;
  while (environ[count]) count++;
  char text[LV_SOCKETS][40], **env = calloc(count + LV_SOCKETS + 2, sizeof(*env));
  if (!env) return -ENOMEM;
  for (size_t i = 0; i < count; i++) if (lv_kept(environ[i])) env[used++] = environ[i];
  env[used++] = "LINX_MAP_CONTROL=1";
  if (hidden) env[used++] = "LINX_START_HIDDEN=1";
  posix_spawn_file_actions_t files;
  posix_spawnattr_t how;
  sigset_t none, all;
  sigemptyset(&none);
  sigfillset(&all);
  sigdelset(&all, SIGKILL);
  sigdelset(&all, SIGSTOP);
  posix_spawn_file_actions_init(&files);
  posix_spawnattr_init(&how);
  /* LinX waits for its own signals in a way the window must not inherit. */
  int e = posix_spawnattr_setflags(&how, POSIX_SPAWN_SETSIGMASK | POSIX_SPAWN_SETSIGDEF);
  if (!e) e = posix_spawnattr_setsigmask(&how, &none);
  if (!e) e = posix_spawnattr_setsigdefault(&how, &all);
  if (!e) e = posix_spawn_file_actions_adddup2(&files, peer[LV_FEED], 0);
  if (!e) e = posix_spawn_file_actions_adddup2(&files, peer[LV_CONTROL], 1);
  for (int i = LV_FOCUS; i < LV_SOCKETS && !e; i++) {
    snprintf(text[i], sizeof(text[i]), "%s=%d", lv_names[i], peer[i]);
    env[used++] = text[i];
    /* Onto itself: only the window keeps this one open. */
    e = posix_spawn_file_actions_adddup2(&files, peer[i], peer[i]);
  }
  char *const args[] = {(char *)path, NULL};
  if (!e) e = posix_spawn(&w->pid, path, &files, &how, args, env);
  posix_spawn_file_actions_destroy(&files);
  posix_spawnattr_destroy(&how);
  free(env);
  return -e;
}
/* 0 and a handle, or -errno. Hidden, it shows only the Sound map until asked to come forward. The appearance is waiting before the window starts. */
int32_t lv_open(const char *path, const uint8_t *style, size_t size, uint32_t hidden, uint64_t *out) {
  *out = 0;
  struct lv_window *w = calloc(1, sizeof(*w));
  if (!w) return -ENOMEM;
  int peer[LV_SOCKETS], result = 0;
  for (int i = 0; i < LV_SOCKETS; i++) w->fd[i] = peer[i] = -1;
  for (int i = 0; i < LV_SOCKETS && !result; i++) {
    int pair[2];
    if (socketpair(AF_UNIX, SOCK_DGRAM | SOCK_CLOEXEC, 0, pair)) { result = -errno; break; }
    w->fd[i] = pair[0];
    peer[i] = pair[1];
    /* 0, 1 and 2 would be replaced while starting the window. */
    if (peer[i] < 3) result = -EBADF;
    else if (fcntl(pair[0], F_SETFL, O_NONBLOCK)) result = -errno;
  }
  if (!result && send(w->fd[LV_STYLE], style, size, MSG_NOSIGNAL) != (ssize_t)size) result = -EIO;
  if (!result) result = lv_spawn(w, path, hidden != 0, peer);
  for (int i = 0; i < LV_SOCKETS; i++) if (peer[i] >= 0) close(peer[i]);
  if (result) {
    for (int i = 0; i < LV_SOCKETS; i++) if (w->fd[i] >= 0) close(w->fd[i]);
    free(w);
    return result;
  }
  *out = (uint64_t)(uintptr_t)w;
  return 0;
}
/* Whether the window's program still runs. */
int32_t lv_alive(uint64_t window) {
  struct lv_window *w = (struct lv_window *)(uintptr_t)window;
  if (!w || w->pid <= 0) return 0;
  pid_t r = waitpid(w->pid, NULL, WNOHANG);
  if (!r || (r < 0 && errno == EINTR)) return 1;
  w->pid = 0;
  return 0;
}
/* 1 sent, 0 not now, -1 it is gone. */
int32_t lv_send(uint64_t window, uint32_t which, const uint8_t *bytes, size_t size) {
  struct lv_window *w = (struct lv_window *)(uintptr_t)window;
  if (!w || which >= LV_SOCKETS) return -1;
  ssize_t n = send(w->fd[which], bytes, size, MSG_NOSIGNAL);
  if (n == (ssize_t)size) return 1;
  return n < 0 && (errno == EAGAIN || errno == EINTR || errno == ENOBUFS) ? 0 : -1;
}
/* The size of one whole message, which may be more than fits, -1 for none, -2 when it is gone. */
int32_t lv_receive(uint64_t window, uint32_t which, uint8_t *bytes, size_t room) {
  struct lv_window *w = (struct lv_window *)(uintptr_t)window;
  if (!w || which >= LV_SOCKETS) return -2;
  ssize_t n = recv(w->fd[which], bytes, room, MSG_TRUNC);
  if (n >= 0) return n > INT32_MAX ? INT32_MAX : (int32_t)n;
  return errno == EAGAIN || errno == EINTR ? -1 : -2;
}
/* Says goodbye and gives the window a third of a second to close itself. */
void lv_close(uint64_t window) {
  struct lv_window *w = (struct lv_window *)(uintptr_t)window;
  if (!w) return;
  if (send(w->fd[LV_FEED], "LXBY", 4, MSG_NOSIGNAL) != 4) { /* closing the socket says the same */ }
  for (int i = 0; i < LV_SOCKETS; i++) close(w->fd[i]);
  for (int i = 0; i < 33 && lv_alive(window); i++) nanosleep(&(struct timespec){.tv_nsec = 10000000}, NULL);
  /* Only the program started here, which is still ours until it is waited for. */
  if (w->pid > 0) {
    kill(w->pid, SIGKILL);
    while (waitpid(w->pid, NULL, 0) < 0 && errno == EINTR) {}
  }
  free(w);
}
