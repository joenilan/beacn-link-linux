/* Fetches one address at a time over HTTPS, and runs one program at a time,
 * without ever holding up LinX. Redirects are reported, never followed. What
 * may be fetched, kept or run is decided in updates.blood.
 *
 * The system's libcurl is loaded on first use, so LinX also starts without it. */
#include <curl/curl.h>
#include <dlfcn.h>
#include <errno.h>
#include <fcntl.h>
#include <pthread.h>
#include <signal.h>
#include <spawn.h>
#include <stdatomic.h>
#include <stdbool.h>
#include <stdint.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <strings.h>
#include <sys/mman.h>
#include <sys/wait.h>
#include <unistd.h>

extern char **environ;
enum { LC_OK, LC_LATE, LC_AWAY, LC_BIG, LC_DISK, LC_NO_CURL };
#define LC_TEXT 2048

static struct {
  __typeof__(curl_global_init) *global;
  __typeof__(curl_easy_init) *init;
  __typeof__(curl_easy_setopt) *set;
  __typeof__(curl_easy_perform) *perform;
  __typeof__(curl_easy_getinfo) *info;
  __typeof__(curl_easy_cleanup) *cleanup;
  __typeof__(curl_slist_append) *append;
  __typeof__(curl_slist_free_all) *free_all;
} curl;

/* Owned by the thread from lc_fetch until `done`. */
static struct {
  char url[LC_TEXT], agent[64], validator[300];
  uint64_t limit, seconds;
  int fd;                       /* the file to fill, or -1 for memory */
  uint8_t *body;
  size_t used, room;
  char etag[LC_TEXT], location[LC_TEXT];
  long status;
  int result;
} job;
static atomic_bool active, done, stop;
static atomic_uint_fast64_t received;

static bool lc_load(void) {
  static int ready;
  if (ready) return ready > 0;
  ready = -1;
  void *lib = dlopen("libcurl.so.4", RTLD_NOW | RTLD_LOCAL);
  if (!lib) return false;
#define LOAD(name, symbol) if (!(curl.name = (__typeof__(curl.name))dlsym(lib, #symbol))) return false
  LOAD(global, curl_global_init);
  LOAD(init, curl_easy_init);
  LOAD(set, curl_easy_setopt);
  LOAD(perform, curl_easy_perform);
  LOAD(info, curl_easy_getinfo);
  LOAD(cleanup, curl_easy_cleanup);
  LOAD(append, curl_slist_append);
  LOAD(free_all, curl_slist_free_all);
#undef LOAD
  if (curl.global(CURL_GLOBAL_DEFAULT)) return false;
  ready = 1;
  return true;
}

static size_t lc_body(char *data, size_t one, size_t n, void *unused) {
  (void)unused;
  n *= one;
  uint64_t got = atomic_load(&received);
  if (n > job.limit - got) { job.result = LC_BIG; return CURL_WRITEFUNC_ERROR; }
  if (job.fd >= 0) {
    for (size_t at = 0; at < n;) {
      ssize_t w = write(job.fd, data + at, n - at);
      if (w < 0 && errno == EINTR) continue;
      if (w <= 0) { job.result = LC_DISK; return CURL_WRITEFUNC_ERROR; }
      at += (size_t)w;
    }
  } else {
    if (job.used + n > job.room) {
      size_t room = (job.used + n) * 2;
      uint8_t *more = realloc(job.body, room);
      if (!more) { job.result = LC_BIG; return CURL_WRITEFUNC_ERROR; }
      job.body = more;
      job.room = room;
    }
    memcpy(job.body + job.used, data, n);
    job.used += n;
  }
  atomic_store(&received, got + n);
  return n;
}
static size_t lc_header(char *line, size_t one, size_t n, void *unused) {
  (void)unused;
  n *= one;
  if (n > 5 && !strncasecmp(line, "etag:", 5)) {
    size_t from = 5, to = n;
    while (from < to && strchr(" \t", line[from])) from++;
    while (to > from && strchr(" \t\r\n", line[to - 1])) to--;
    job.etag[0] = 0;
    if (to - from < sizeof(job.etag) && !memchr(line + from, 0, to - from)) {
      memcpy(job.etag, line + from, to - from);
      job.etag[to - from] = 0;
    }
  }
  return n;
}
static int lc_progress(void *unused, curl_off_t a, curl_off_t b, curl_off_t c, curl_off_t d) {
  (void)unused, (void)a, (void)b, (void)c, (void)d;
  return atomic_load(&stop);
}

static void *lc_work(void *unused) {
  (void)unused;
  struct curl_slist *headers = NULL;
  CURL *c = curl.init();
  job.result = LC_AWAY;
  if (!c) goto out;
  char text[400];
  headers = curl.append(NULL, job.fd < 0 && strstr(job.url, "://api.") ? "Accept: application/vnd.github+json" : "Accept: */*");
  headers = curl.append(headers, "X-GitHub-Api-Version: 2022-11-28");
  if (job.validator[0]) {
    snprintf(text, sizeof(text), "If-None-Match: %s", job.validator);
    headers = curl.append(headers, text);
  }
  bool set = !curl.set(c, CURLOPT_URL, job.url) && !curl.set(c, CURLOPT_PROTOCOLS_STR, "https") &&
    !curl.set(c, CURLOPT_FOLLOWLOCATION, 0L) && !curl.set(c, CURLOPT_NOSIGNAL, 1L) &&
    !curl.set(c, CURLOPT_SSL_VERIFYPEER, 1L) && !curl.set(c, CURLOPT_SSL_VERIFYHOST, 2L) &&
    !curl.set(c, CURLOPT_TIMEOUT, (long)job.seconds) && !curl.set(c, CURLOPT_CONNECTTIMEOUT, 10L) &&
    !curl.set(c, CURLOPT_USERAGENT, job.agent) && !curl.set(c, CURLOPT_HTTPHEADER, headers) &&
    !curl.set(c, CURLOPT_WRITEFUNCTION, lc_body) && !curl.set(c, CURLOPT_HEADERFUNCTION, lc_header) &&
    !curl.set(c, CURLOPT_XFERINFOFUNCTION, lc_progress) && !curl.set(c, CURLOPT_NOPROGRESS, 0L);
  if (!set) goto out;
  job.result = LC_OK;
  CURLcode e = curl.perform(c);
  if (e && job.result == LC_OK) job.result = e == CURLE_OPERATION_TIMEDOUT ? LC_LATE : LC_AWAY;
  const char *to = NULL;
  if (curl.info(c, CURLINFO_RESPONSE_CODE, &job.status)) job.status = 0;
  if (!curl.info(c, CURLINFO_REDIRECT_URL, &to) && to && strlen(to) < sizeof(job.location)) strcpy(job.location, to);
  if (!e && job.fd >= 0 && fsync(job.fd)) job.result = LC_DISK;
out:
  if (c) curl.cleanup(c);
  curl.free_all(headers);
  if (job.fd >= 0) close(job.fd);
  atomic_store(&done, true);
  return NULL;
}

/* Into `path`, which must be a new file, or into memory when it is empty. */
int32_t lc_fetch(const char *url, const char *path, const char *validator, const char *agent, uint64_t limit, uint64_t seconds) {
  if (atomic_load(&active)) return -EBUSY;
  if (strlen(url) >= sizeof(job.url) || strlen(validator) >= sizeof(job.validator) || strlen(agent) >= sizeof(job.agent)) return -EINVAL;
  if (!lc_load()) return LC_NO_CURL;
  int fd = -1;
  if (*path && (fd = open(path, O_WRONLY | O_CREAT | O_EXCL | O_NOFOLLOW | O_CLOEXEC, 0600)) < 0) return LC_DISK;
  free(job.body);
  memset(&job, 0, sizeof(job));
  strcpy(job.url, url);
  strcpy(job.validator, validator);
  strcpy(job.agent, agent);
  job.limit = limit;
  job.seconds = seconds;
  job.fd = fd;
  atomic_store(&received, 0);
  atomic_store(&done, false);
  atomic_store(&stop, false);
  pthread_attr_t how;
  pthread_t thread;
  sigset_t all, before;
  sigfillset(&all);
  pthread_attr_init(&how);
  pthread_attr_setdetachstate(&how, PTHREAD_CREATE_DETACHED);
  pthread_sigmask(SIG_SETMASK, &all, &before);
  int e = pthread_create(&thread, &how, lc_work, NULL);
  pthread_sigmask(SIG_SETMASK, &before, NULL);
  pthread_attr_destroy(&how);
  if (e) { if (fd >= 0) close(fd); return -e; }
  atomic_store(&active, true);
  return 0;
}
/* 0 while it runs, 1 once it is over. */
int32_t lc_poll(uint64_t *bytes) {
  *bytes = atomic_load(&received);
  return atomic_load(&done);
}
static int32_t lc_text(const char *from, uint8_t *to, uint64_t room) {
  size_t n = strlen(from);
  if (n > room) return 0;
  memcpy(to, from, n);
  return (int32_t)n;
}
/* After lc_poll said 1. */
int32_t lc_result(int32_t *status) { *status = (int32_t)job.status; return job.result; }
int32_t lc_etag(uint8_t *to, uint64_t room) { return lc_text(job.etag, to, room); }
int32_t lc_location(uint8_t *to, uint64_t room) { return lc_text(job.location, to, room); }
uint64_t lc_take(uint64_t at, uint8_t *to, uint64_t room) {
  size_t n = at < job.used ? job.used - at : 0;
  if (n > room) n = room;
  if (n) memcpy(to, job.body + at, n);
  return n;
}
void lc_finish(void) { atomic_store(&active, false); }
/* The thread ends by itself, soon. */
void lc_cancel(void) { atomic_store(&stop, true); }

/* ---------- programs ---------- */
static pid_t child;
static int output = -1;

/* `words` are NUL-ended and follow each other. The first is a full path. With
 * `apart` it outlives LinX, and nobody waits for it. */
int32_t lc_run(const uint8_t *words, uint64_t len, const char *token, int32_t apart) {
  if (!apart && child) return -EBUSY;
  if (!len || words[len - 1] || words[0] != '/') return -EINVAL;
  char *args[24];
  size_t n = 0;
  for (size_t at = 0; at < len; at += strlen((const char *)words + at) + 1) {
    if (n + 1 == sizeof(args) / sizeof(*args)) return -E2BIG;
    args[n++] = (char *)words + at;
  }
  args[n] = NULL;
  size_t count = 0, used = 0;
  while (environ[count]) count++;
  char **env = calloc(count + 2, sizeof(*env)), text[600];
  if (!env) return -ENOMEM;
  for (size_t i = 0; i < count; i++)
    if (strncmp(environ[i], "XDG_ACTIVATION_TOKEN=", 21)) env[used++] = environ[i];
  if (*token && (size_t)snprintf(text, sizeof(text), "XDG_ACTIVATION_TOKEN=%s", token) < sizeof(text)) env[used++] = text;
  int said = apart ? -1 : memfd_create("linx-installer", MFD_CLOEXEC);
  posix_spawn_file_actions_t files;
  posix_spawnattr_t how;
  sigset_t none, all;
  sigemptyset(&none);
  sigfillset(&all);
  sigdelset(&all, SIGKILL);
  sigdelset(&all, SIGSTOP);
  posix_spawn_file_actions_init(&files);
  posix_spawnattr_init(&how);
  int e = posix_spawnattr_setflags(&how, (short)(POSIX_SPAWN_SETSIGMASK | POSIX_SPAWN_SETSIGDEF | (apart ? POSIX_SPAWN_SETSID : 0)));
  if (!e) e = posix_spawnattr_setsigmask(&how, &none);
  if (!e) e = posix_spawnattr_setsigdefault(&how, &all);
  if (!e) e = posix_spawn_file_actions_addopen(&files, 0, "/dev/null", O_RDONLY, 0);
  if (!e) e = posix_spawn_file_actions_addopen(&files, 1, "/dev/null", O_WRONLY, 0);
  if (!e) e = said >= 0 ? posix_spawn_file_actions_adddup2(&files, said, 2) : posix_spawn_file_actions_addopen(&files, 2, "/dev/null", O_WRONLY, 0);
  if (!e) e = posix_spawn_file_actions_addclosefrom_np(&files, 3);
  pid_t pid = 0;
  if (!e) e = posix_spawn(&pid, args[0], &files, &how, args, env);
  posix_spawn_file_actions_destroy(&files);
  posix_spawnattr_destroy(&how);
  free(env);
  if (e) { if (said >= 0) close(said); return -e; }
  if (!apart) { child = pid; output = said; }
  return 0;
}
/* -1 while it runs, else its exit code, or 256 when something ended it. */
int32_t lc_ended(void) {
  int how;
  pid_t got = child ? waitpid(child, &how, WNOHANG) : -1;
  if (!got || (got < 0 && errno == EINTR && child)) return -1;
  child = 0;
  return got > 0 && WIFEXITED(how) ? WEXITSTATUS(how) : 256;
}
/* The end of what it said on stderr. */
int32_t lc_said(uint8_t *to, uint64_t room) {
  if (output < 0) return 0;
  off_t size = lseek(output, 0, SEEK_END);
  ssize_t n = pread(output, to, room, size > (off_t)room ? size - (off_t)room : 0);
  close(output);
  output = -1;
  return n > 0 ? (int32_t)n : 0;
}
uint32_t lc_pid(void) { return (uint32_t)getpid(); }
