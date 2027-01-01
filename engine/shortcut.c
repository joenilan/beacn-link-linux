/* The system-wide Sound map shortcut, through the desktop's Global Shortcuts
 * portal. The desktop asks once, and the key can be changed in its settings.
 * Ported from app-gpui/src/hotkey.rs. lk_poll never waits. */
#include <stdbool.h>
#include <stdint.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <systemd/sd-bus.h>
#include <unistd.h>

#define PORTAL "org.freedesktop.portal.Desktop"
#define DESKTOP "/org/freedesktop/portal/desktop"
#define SHORTCUTS "org.freedesktop.portal.GlobalShortcuts"
#define REQUEST "org.freedesktop.portal.Request"
#define ID "sound-map"
#define APP "io.github.linx"

/* A connection of its own: the portal ties the app's name to the connection
 * that registers it. */
struct lk_shortcut {
  sd_bus *bus;
  bool failed;
  uint32_t presses;
  char sender[128], session[256], key[128], why[96];
};

static int lk_fail(struct lk_shortcut *k, const char *why) {
  k->failed = true;
  snprintf(k->why, sizeof(k->why), "%s", why);
  return 0;
}
static int lk_called(sd_bus_message *m, void *data, sd_bus_error *error) {
  (void)error;
  struct lk_shortcut *k = data;
  if (!sd_bus_message_is_method_error(m, NULL)) return 0;
  const sd_bus_error *e = sd_bus_message_get_error(m);
  return lk_fail(k, e && e->name ? e->name : "the desktop refused");
}
/* Listens before asking, since the answer may come before the call returns. */
static int lk_answer(struct lk_shortcut *k, const char *token, sd_bus_message_handler_t then) {
  char path[256];
  int n = snprintf(path, sizeof(path), DESKTOP "/request/%s/%s", k->sender, token);
  if (n < 0 || (size_t)n >= sizeof(path)) return -1;
  return sd_bus_match_signal_async(k->bus, NULL, PORTAL, path, REQUEST, "Response", then, NULL, k);
}

static int lk_closed(sd_bus_message *m, void *data, sd_bus_error *error) {
  (void)m; (void)error;
  return lk_fail(data, "the desktop closed it");
}
static int lk_left(sd_bus_message *m, void *data, sd_bus_error *error) {
  (void)error;
  const char *name, *old, *new;
  if (sd_bus_message_read(m, "sss", &name, &old, &new) < 0 || !*old) return 0;
  return lk_fail(data, "the desktop's portal stopped");
}
static int lk_pressed(sd_bus_message *m, void *data, sd_bus_error *error) {
  (void)error;
  struct lk_shortcut *k = data;
  const char *session, *id;
  if (sd_bus_message_read(m, "os", &session, &id) < 0) return 0;
  /* The name alone is only unique within a session. */
  if (*k->session && !strcmp(session, k->session) && !strcmp(id, ID) && k->presses < 1000) k->presses++;
  return 0;
}
static int lk_bound(sd_bus_message *m, void *data, sd_bus_error *error) {
  (void)error;
  struct lk_shortcut *k = data;
  uint32_t code;
  const char *name;
  bool ours = false;
  if (sd_bus_message_read(m, "u", &code) < 0 || code) return lk_fail(k, "the desktop did not set it up");
  if (sd_bus_message_enter_container(m, 'a', "{sv}") < 0) return lk_fail(k, "the desktop's answer made no sense");
  while (sd_bus_message_enter_container(m, 'e', "sv") > 0) {
    if (sd_bus_message_read(m, "s", &name) < 0) break;
    if (strcmp(name, "shortcuts")) { if (sd_bus_message_skip(m, "v") < 0) break; }
    else {
      if (sd_bus_message_enter_container(m, 'v', "a(sa{sv})") < 0 || sd_bus_message_enter_container(m, 'a', "(sa{sv})") < 0) break;
      while (sd_bus_message_enter_container(m, 'r', "sa{sv}") > 0) {
        const char *id, *what, *text;
        if (sd_bus_message_read(m, "s", &id) < 0 || sd_bus_message_enter_container(m, 'a', "{sv}") < 0) break;
        bool mine = !strcmp(id, ID);
        ours |= mine;
        while (sd_bus_message_enter_container(m, 'e', "sv") > 0) {
          if (sd_bus_message_read(m, "s", &what) < 0) break;
          if (mine && !strcmp(what, "trigger_description") && sd_bus_message_read(m, "v", "s", &text) >= 0)
            snprintf(k->key, sizeof(k->key), "%s", text);
          else if (sd_bus_message_skip(m, "v") < 0) break;
          if (sd_bus_message_exit_container(m) < 0) break;
        }
        if (sd_bus_message_exit_container(m) < 0 || sd_bus_message_exit_container(m) < 0) break;
      }
      if (sd_bus_message_exit_container(m) < 0 || sd_bus_message_exit_container(m) < 0) break;
    }
    if (sd_bus_message_exit_container(m) < 0) break;
  }
  return ours ? 0 : lk_fail(k, "the desktop has no Sound map shortcut");
}
static int lk_session(sd_bus_message *m, void *data, sd_bus_error *error) {
  (void)error;
  struct lk_shortcut *k = data;
  uint32_t code;
  const char *name, *session;
  if (sd_bus_message_read(m, "u", &code) < 0 || code) return lk_fail(k, "the desktop refused a session");
  if (sd_bus_message_enter_container(m, 'a', "{sv}") < 0) return lk_fail(k, "the desktop's answer made no sense");
  while (sd_bus_message_enter_container(m, 'e', "sv") > 0) {
    if (sd_bus_message_read(m, "s", &name) < 0) break;
    if (strcmp(name, "session_handle")) { if (sd_bus_message_skip(m, "v") < 0) break; }
    else {
      if (sd_bus_message_read(m, "v", "s", &session) < 0) break;
      int n = snprintf(k->session, sizeof(k->session), "%s", session);
      if (n < 0 || (size_t)n >= sizeof(k->session)) *k->session = 0;
    }
    if (sd_bus_message_exit_container(m) < 0) break;
  }
  if (!sd_bus_object_path_is_valid(k->session)) { *k->session = 0; return lk_fail(k, "missing session path"); }
  if (sd_bus_match_signal_async(k->bus, NULL, PORTAL, k->session, "org.freedesktop.portal.Session", "Closed", lk_closed, NULL, k) < 0 ||
      lk_answer(k, "linx_bind", lk_bound) < 0 ||
      sd_bus_call_method_async(k->bus, NULL, PORTAL, DESKTOP, SHORTCUTS, "BindShortcuts", lk_called, k, "oa(sa{sv})sa{sv}",
                               k->session, 1, ID, 2, "description", "s", "Open or close the LinX Sound map",
                               "preferred_trigger", "s", "CTRL+ALT+M", "", 1, "handle_token", "s", "linx_bind") < 0)
    return lk_fail(k, "the desktop's portal can't be reached");
  return 0;
}
static int lk_registered(sd_bus_message *m, void *data, sd_bus_error *error) {
  (void)error; (void)m; /* older portals have no such call, and work without it */
  struct lk_shortcut *k = data;
  if (lk_answer(k, "linx_session", lk_session) < 0 ||
      sd_bus_call_method_async(k->bus, NULL, PORTAL, DESKTOP, SHORTCUTS, "CreateSession", lk_called, k, "a{sv}", 2,
                               "handle_token", "s", "linx_session", "session_handle_token", "s", "linx") < 0)
    return lk_fail(k, "the desktop's portal can't be reached");
  return 0;
}

void lk_close(uint64_t shortcut) {
  struct lk_shortcut *k = (struct lk_shortcut *)(uintptr_t)shortcut;
  if (!k) return;
  if (k->bus) sd_bus_flush_close_unref(k->bus);
  free(k);
}
uint64_t lk_open(void) {
  struct lk_shortcut *k = calloc(1, sizeof(*k));
  const char *name;
  if (!k) return 0;
  if (sd_bus_open_user(&k->bus) < 0 || sd_bus_get_unique_name(k->bus, &name) < 0 || *name != ':' ||
      strlen(name) > sizeof(k->sender)) {
    lk_close((uint64_t)(uintptr_t)k);
    return 0;
  }
  snprintf(k->sender, sizeof(k->sender), "%s", name + 1);
  for (char *c = k->sender; *c; c++) if (*c == '.') *c = '_';
  if (sd_bus_match_signal_async(k->bus, NULL, PORTAL, DESKTOP, SHORTCUTS, "Activated", lk_pressed, NULL, k) < 0 ||
      sd_bus_add_match_async(k->bus, NULL, "type='signal',sender='org.freedesktop.DBus',interface='org.freedesktop.DBus',"
                             "member='NameOwnerChanged',arg0='" PORTAL "'", lk_left, NULL, k) < 0 ||
      sd_bus_call_method_async(k->bus, NULL, PORTAL, DESKTOP, "org.freedesktop.host.portal.Registry", "Register",
                               lk_registered, k, "sa{sv}", APP, 0) < 0) {
    lk_close((uint64_t)(uintptr_t)k);
    return 0;
  }
  return (uint64_t)(uintptr_t)k;
}
/* Presses since the last call, or -1 once there is no shortcut any more. */
int32_t lk_poll(uint64_t shortcut) {
  struct lk_shortcut *k = (struct lk_shortcut *)(uintptr_t)shortcut;
  if (!k) return -1;
  int r = 0;
  while (!k->failed && (r = sd_bus_process(k->bus, NULL)) > 0) {}
  if (r < 0 && !k->failed) lk_fail(k, "the desktop's bus is gone");
  if (k->failed) return -1;
  int32_t n = (int32_t)k->presses;
  k->presses = 0;
  return n;
}
/* The key in the desktop's words, or why there is none. Empty while it is
 * still being set up. Returns its length. */
int32_t lk_text(uint64_t shortcut, uint8_t *text, size_t room) {
  struct lk_shortcut *k = (struct lk_shortcut *)(uintptr_t)shortcut;
  const char *s = !k ? "" : k->failed ? k->why : k->key;
  size_t n = strlen(s);
  if (n > room) n = room;
  memcpy(text, s, n);
  return (int32_t)n;
}
