/* The tray icon and its menu on the session bus (StatusNotifierItem and
 * com.canonical.dbusmenu). Everything shown comes from tray.blood. st_poll
 * does the bus work and never waits for the desktop. */
#include <stdbool.h>
#include <stdint.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <systemd/sd-bus.h>
#include <unistd.h>

#define WATCHER "org.kde.StatusNotifierWatcher"
#define ITEM "org.kde.StatusNotifierItem"
#define MENU "com.canonical.dbusmenu"
enum { ST_ENABLED = 1, ST_RADIO = 2, ST_CHECKED = 4, ST_MENU = 8, ST_EVENTS = 32, ST_OPEN = -2 };
static const int st_sizes[] = {16, 22, 32, 64};
enum { ST_ICON_BYTES = (16 * 16 + 22 * 22 + 32 * 32 + 64 * 64) * 4 };

struct st_row { int32_t id, parent; uint32_t flags, label; };
struct st_event { int32_t id; char *token; };
struct st_tray {
  sd_bus *bus;
  int hosted; /* -1 until the desktop answered */
  bool attention;
  uint32_t revision;
  char name[64], *title, *tip, *labels, *token;
  uint8_t *icon;
  struct st_row *rows;
  size_t count;
  struct st_event events[ST_EVENTS];
  size_t pending;
};

static void st_event(struct st_tray *t, int32_t id) {
  if (t->pending == ST_EVENTS) return;
  t->events[t->pending++] = (struct st_event){id, NULL};
}
static const struct st_row *st_find(const struct st_tray *t, int32_t id) {
  for (size_t i = 0; i < t->count; i++) if (t->rows[i].id == id) return &t->rows[i];
  return NULL;
}

/* ---------- the icon ---------- */
static int st_pixmaps(sd_bus_message *m, const struct st_tray *t) {
  int r = sd_bus_message_open_container(m, 'a', "(iiay)");
  const uint8_t *at = t->icon;
  for (size_t i = 0; r >= 0 && i < 4; i++) {
    int n = st_sizes[i];
    r = sd_bus_message_open_container(m, 'r', "iiay");
    if (r >= 0) r = sd_bus_message_append(m, "ii", n, n);
    if (r >= 0) r = sd_bus_message_append_array(m, 'y', at, (size_t)(n * n * 4));
    if (r >= 0) r = sd_bus_message_close_container(m);
    at += n * n * 4;
  }
  return r < 0 ? r : sd_bus_message_close_container(m);
}
static int st_item(sd_bus *bus, const char *path, const char *interface, const char *name, sd_bus_message *m,
                   void *data, sd_bus_error *error) {
  (void)bus; (void)path; (void)interface; (void)error;
  struct st_tray *t = data;
  if (!strcmp(name, "Category")) return sd_bus_message_append(m, "s", "ApplicationStatus");
  if (!strcmp(name, "Id")) return sd_bus_message_append(m, "s", "beacn-linx");
  if (!strcmp(name, "Title")) return sd_bus_message_append(m, "s", t->title);
  if (!strcmp(name, "Status")) return sd_bus_message_append(m, "s", t->attention ? "NeedsAttention" : "Active");
  if (!strcmp(name, "WindowId")) return sd_bus_message_append(m, "i", 0);
  if (!strcmp(name, "Menu")) return sd_bus_message_append(m, "o", "/MenuBar");
  if (!strcmp(name, "ItemIsMenu")) return sd_bus_message_append(m, "b", 0);
  if (!strcmp(name, "IconPixmap") || !strcmp(name, "AttentionIconPixmap")) return st_pixmaps(m, t);
  if (!strcmp(name, "OverlayIconPixmap")) return sd_bus_message_append(m, "a(iiay)", 0);
  if (!strcmp(name, "ToolTip")) return sd_bus_message_append(m, "(sa(iiay)ss)", "", 0, "LinX", t->tip);
  return sd_bus_message_append(m, "s", ""); /* the names of icons, which LinX draws itself */
}
static int st_activate(sd_bus_message *m, void *data, sd_bus_error *error) {
  (void)error;
  st_event(data, ST_OPEN);
  return sd_bus_reply_method_return(m, NULL);
}
static int st_ignore(sd_bus_message *m, void *data, sd_bus_error *error) {
  (void)data; (void)error;
  return sd_bus_reply_method_return(m, NULL);
}
/* Sent around a click, so the window LinX opens may come to the front. */
static int st_activation(sd_bus_message *m, void *data, sd_bus_error *error) {
  (void)error;
  struct st_tray *t = data;
  const char *token;
  int r = sd_bus_message_read(m, "s", &token);
  if (r < 0) return r;
  free(t->token);
  t->token = strdup(token);
  return sd_bus_reply_method_return(m, NULL);
}
#define ST_PROP(name, type) SD_BUS_PROPERTY(name, type, st_item, 0, 0)
static const sd_bus_vtable st_item_table[] = {
  SD_BUS_VTABLE_START(0),
  ST_PROP("Category", "s"), ST_PROP("Id", "s"), ST_PROP("Title", "s"), ST_PROP("Status", "s"),
  ST_PROP("WindowId", "i"), ST_PROP("IconThemePath", "s"), ST_PROP("Menu", "o"), ST_PROP("ItemIsMenu", "b"),
  ST_PROP("IconName", "s"), ST_PROP("IconPixmap", "a(iiay)"), ST_PROP("OverlayIconName", "s"),
  ST_PROP("OverlayIconPixmap", "a(iiay)"), ST_PROP("AttentionIconName", "s"),
  ST_PROP("AttentionIconPixmap", "a(iiay)"), ST_PROP("AttentionMovieName", "s"), ST_PROP("ToolTip", "(sa(iiay)ss)"),
  SD_BUS_METHOD("Activate", "ii", "", st_activate, SD_BUS_VTABLE_UNPRIVILEGED),
  SD_BUS_METHOD("SecondaryActivate", "ii", "", st_ignore, SD_BUS_VTABLE_UNPRIVILEGED),
  SD_BUS_METHOD("ContextMenu", "ii", "", st_ignore, SD_BUS_VTABLE_UNPRIVILEGED),
  SD_BUS_METHOD("Scroll", "is", "", st_ignore, SD_BUS_VTABLE_UNPRIVILEGED),
  SD_BUS_METHOD("ProvideXdgActivationToken", "s", "", st_activation, SD_BUS_VTABLE_UNPRIVILEGED),
  SD_BUS_SIGNAL("NewTitle", "", 0), SD_BUS_SIGNAL("NewIcon", "", 0), SD_BUS_SIGNAL("NewAttentionIcon", "", 0),
  SD_BUS_SIGNAL("NewOverlayIcon", "", 0), SD_BUS_SIGNAL("NewToolTip", "", 0), SD_BUS_SIGNAL("NewStatus", "s", 0),
  SD_BUS_VTABLE_END};

/* ---------- the menu ---------- */
/* One property of a row, appended only when it isn't the default. */
static int st_row_property(sd_bus_message *m, const struct st_tray *t, const struct st_row *row, const char *name) {
  if (!strcmp(name, "label") && row->id) return sd_bus_message_append(m, "{sv}", name, "s", t->labels + row->label);
  if (!strcmp(name, "enabled") && !(row->flags & ST_ENABLED)) return sd_bus_message_append(m, "{sv}", name, "b", 0);
  if (!strcmp(name, "children-display") && row->flags & ST_MENU) return sd_bus_message_append(m, "{sv}", name, "s", "submenu");
  if (!strcmp(name, "toggle-type") && row->flags & ST_RADIO) return sd_bus_message_append(m, "{sv}", name, "s", "radio");
  if (!strcmp(name, "toggle-state") && row->flags & ST_RADIO)
    return sd_bus_message_append(m, "{sv}", name, "i", !!(row->flags & ST_CHECKED));
  return 0;
}
static const char *const st_names[] = {"label", "enabled", "children-display", "toggle-type", "toggle-state", NULL};
/* All properties, or only the wanted ones. */
static int st_row_properties(sd_bus_message *m, const struct st_tray *t, const struct st_row *row, char **wanted) {
  int r = sd_bus_message_open_container(m, 'a', "{sv}");
  for (size_t i = 0; r >= 0 && st_names[i]; i++) {
    bool want = !wanted || !*wanted;
    for (char **w = wanted; !want && *w; w++) want = !strcmp(*w, st_names[i]);
    if (want) r = st_row_property(m, t, row, st_names[i]);
  }
  return r < 0 ? r : sd_bus_message_close_container(m);
}
static const struct st_row st_root = {0, -1, ST_ENABLED | ST_MENU, 0};
static int st_layout_row(sd_bus_message *m, const struct st_tray *t, const struct st_row *row, int depth, char **wanted) {
  int r = sd_bus_message_open_container(m, 'r', "ia{sv}av");
  if (r >= 0) r = sd_bus_message_append(m, "i", row->id);
  if (r >= 0) r = st_row_properties(m, t, row, wanted);
  if (r >= 0) r = sd_bus_message_open_container(m, 'a', "v");
  for (size_t i = 0; r >= 0 && depth && i < t->count; i++) {
    if (t->rows[i].parent != row->id) continue;
    r = sd_bus_message_open_container(m, 'v', "(ia{sv}av)");
    if (r >= 0) r = st_layout_row(m, t, &t->rows[i], depth < 0 ? depth : depth - 1, wanted);
    if (r >= 0) r = sd_bus_message_close_container(m);
  }
  if (r >= 0) r = sd_bus_message_close_container(m);
  return r < 0 ? r : sd_bus_message_close_container(m);
}
static void st_free_names(char **names) {
  for (char **n = names; n && *n; n++) free(*n);
  free(names);
}
static int st_get_layout(sd_bus_message *m, void *data, sd_bus_error *error) {
  struct st_tray *t = data;
  int parent, depth;
  char **wanted = NULL;
  int r = sd_bus_message_read(m, "ii", &parent, &depth);
  if (r >= 0) r = sd_bus_message_read_strv(m, &wanted);
  const struct st_row *row = parent ? st_find(t, parent) : &st_root;
  sd_bus_message *reply = NULL;
  if (r >= 0 && !row) r = sd_bus_error_set(error, SD_BUS_ERROR_INVALID_ARGS, "No such menu item");
  if (r >= 0) r = sd_bus_message_new_method_return(m, &reply);
  if (r >= 0) r = sd_bus_message_append(reply, "u", t->revision);
  if (r >= 0) r = st_layout_row(reply, t, row, depth, wanted);
  if (r >= 0) r = sd_bus_send(NULL, reply, NULL);
  sd_bus_message_unref(reply);
  st_free_names(wanted);
  return r;
}
static int st_group(sd_bus_message *m, void *data, sd_bus_error *error) {
  (void)error;
  struct st_tray *t = data;
  const void *ids = NULL;
  size_t bytes = 0;
  char **wanted = NULL;
  sd_bus_message *reply = NULL;
  int r = sd_bus_message_read_array(m, 'i', &ids, &bytes);
  if (r >= 0) r = sd_bus_message_read_strv(m, &wanted);
  if (r >= 0) r = sd_bus_message_new_method_return(m, &reply);
  if (r >= 0) r = sd_bus_message_open_container(reply, 'a', "(ia{sv})");
  size_t count = bytes / 4;
  for (size_t i = 0; r >= 0 && i < (count ? count : t->count + 1); i++) {
    int32_t id = count ? ((const int32_t *)ids)[i] : i ? t->rows[i - 1].id : 0;
    const struct st_row *row = id ? st_find(t, id) : &st_root;
    if (!row) continue;
    r = sd_bus_message_open_container(reply, 'r', "ia{sv}");
    if (r >= 0) r = sd_bus_message_append(reply, "i", id);
    if (r >= 0) r = st_row_properties(reply, t, row, wanted);
    if (r >= 0) r = sd_bus_message_close_container(reply);
  }
  if (r >= 0) r = sd_bus_message_close_container(reply);
  if (r >= 0) r = sd_bus_send(NULL, reply, NULL);
  sd_bus_message_unref(reply);
  st_free_names(wanted);
  return r;
}
static int st_get_property(sd_bus_message *m, void *data, sd_bus_error *error) {
  struct st_tray *t = data;
  int id;
  const char *name;
  int r = sd_bus_message_read(m, "is", &id, &name);
  if (r < 0) return r;
  const struct st_row *row = id ? st_find(t, id) : &st_root;
  if (row && !strcmp(name, "label")) return sd_bus_reply_method_return(m, "v", "s", id ? t->labels + row->label : "");
  if (row && !strcmp(name, "enabled")) return sd_bus_reply_method_return(m, "v", "b", !!(row->flags & ST_ENABLED));
  if (row && !strcmp(name, "visible")) return sd_bus_reply_method_return(m, "v", "b", 1);
  if (row && !strcmp(name, "toggle-state") && row->flags & ST_RADIO)
    return sd_bus_reply_method_return(m, "v", "i", !!(row->flags & ST_CHECKED));
  return sd_bus_error_set(error, SD_BUS_ERROR_INVALID_ARGS, "No such menu property");
}
static void st_click(struct st_tray *t, int32_t id, const char *what) {
  const struct st_row *row = st_find(t, id);
  if (row && row->flags & ST_ENABLED && !(row->flags & ST_MENU) && !strcmp(what, "clicked")) st_event(t, id);
}
static int st_menu_event(sd_bus_message *m, void *data, sd_bus_error *error) {
  (void)error;
  int id;
  const char *what;
  int r = sd_bus_message_read(m, "is", &id, &what);
  if (r < 0) return r;
  st_click(data, id, what);
  return sd_bus_reply_method_return(m, NULL);
}
static int st_menu_events(sd_bus_message *m, void *data, sd_bus_error *error) {
  (void)error;
  int id;
  const char *what;
  int r = sd_bus_message_enter_container(m, 'a', "(isvu)");
  while (r >= 0 && (r = sd_bus_message_enter_container(m, 'r', "isvu")) > 0) {
    r = sd_bus_message_read(m, "is", &id, &what);
    if (r >= 0) st_click(data, id, what);
    if (r >= 0) r = sd_bus_message_skip(m, "vu");
    if (r >= 0) r = sd_bus_message_exit_container(m);
  }
  return r < 0 ? r : sd_bus_reply_method_return(m, "ai", 0);
}
static int st_about(sd_bus_message *m, void *data, sd_bus_error *error) {
  (void)data; (void)error;
  return sd_bus_reply_method_return(m, "b", 0);
}
static int st_about_group(sd_bus_message *m, void *data, sd_bus_error *error) {
  (void)data; (void)error;
  return sd_bus_reply_method_return(m, "aiai", 0, 0);
}
static int st_menu(sd_bus *bus, const char *path, const char *interface, const char *name, sd_bus_message *m, void *data,
                   sd_bus_error *error) {
  (void)bus; (void)path; (void)interface; (void)data; (void)error;
  if (!strcmp(name, "Version")) return sd_bus_message_append(m, "u", 3);
  if (!strcmp(name, "TextDirection")) return sd_bus_message_append(m, "s", "ltr");
  if (!strcmp(name, "Status")) return sd_bus_message_append(m, "s", "normal");
  return sd_bus_message_append(m, "as", 0);
}
static const sd_bus_vtable st_menu_table[] = {
  SD_BUS_VTABLE_START(0),
  SD_BUS_PROPERTY("Version", "u", st_menu, 0, 0), SD_BUS_PROPERTY("TextDirection", "s", st_menu, 0, 0),
  SD_BUS_PROPERTY("Status", "s", st_menu, 0, 0), SD_BUS_PROPERTY("IconThemePath", "as", st_menu, 0, 0),
  SD_BUS_METHOD("GetLayout", "iias", "u(ia{sv}av)", st_get_layout, SD_BUS_VTABLE_UNPRIVILEGED),
  SD_BUS_METHOD("GetGroupProperties", "aias", "a(ia{sv})", st_group, SD_BUS_VTABLE_UNPRIVILEGED),
  SD_BUS_METHOD("GetProperty", "is", "v", st_get_property, SD_BUS_VTABLE_UNPRIVILEGED),
  SD_BUS_METHOD("Event", "isvu", "", st_menu_event, SD_BUS_VTABLE_UNPRIVILEGED),
  SD_BUS_METHOD("EventGroup", "a(isvu)", "ai", st_menu_events, SD_BUS_VTABLE_UNPRIVILEGED),
  SD_BUS_METHOD("AboutToShow", "i", "b", st_about, SD_BUS_VTABLE_UNPRIVILEGED),
  SD_BUS_METHOD("AboutToShowGroup", "ai", "aiai", st_about_group, SD_BUS_VTABLE_UNPRIVILEGED),
  SD_BUS_SIGNAL("LayoutUpdated", "ui", 0), SD_BUS_SIGNAL("ItemsPropertiesUpdated", "a(ia{sv})a(ias)", 0),
  SD_BUS_SIGNAL("ItemActivationRequested", "iu", 0),
  SD_BUS_VTABLE_END};

/* ---------- the connection ---------- */
static int st_registered(sd_bus_message *m, void *data, sd_bus_error *error) {
  (void)error;
  ((struct st_tray *)data)->hosted = !sd_bus_message_is_method_error(m, NULL);
  return 0;
}
static void st_register(struct st_tray *t) {
  if (sd_bus_call_method_async(t->bus, NULL, WATCHER, "/StatusNotifierWatcher", WATCHER, "RegisterStatusNotifierItem",
                               st_registered, t, "s", t->name) < 0) t->hosted = 0;
}
static int st_watcher(sd_bus_message *m, void *data, sd_bus_error *error) {
  (void)error;
  const char *name, *old, *new;
  if (sd_bus_message_read(m, "sss", &name, &old, &new) < 0) return 0;
  if (*new) st_register(data); else ((struct st_tray *)data)->hosted = 0;
  return 0;
}
void st_close(uint64_t tray) {
  struct st_tray *t = (struct st_tray *)(uintptr_t)tray;
  if (!t) return;
  if (t->bus) sd_bus_flush_close_unref(t->bus);
  for (size_t i = 0; i < t->pending; i++) free(t->events[i].token);
  free(t->title); free(t->tip); free(t->labels); free(t->token); free(t->icon); free(t->rows);
  free(t);
}
uint64_t st_open(void) {
  struct st_tray *t = calloc(1, sizeof(*t));
  if (!t) return 0;
  t->hosted = -1;
  t->title = strdup(""); t->tip = strdup(""); t->labels = strdup("");
  t->icon = calloc(1, ST_ICON_BYTES);
  snprintf(t->name, sizeof(t->name), ITEM "-%d-1", (int)getpid());
  if (!t->title || !t->tip || !t->labels || !t->icon || sd_bus_open_user(&t->bus) < 0 ||
      sd_bus_add_object_vtable(t->bus, NULL, "/StatusNotifierItem", ITEM, st_item_table, t) < 0 ||
      sd_bus_add_object_vtable(t->bus, NULL, "/MenuBar", MENU, st_menu_table, t) < 0 ||
      sd_bus_request_name(t->bus, t->name, 0) < 0 ||
      sd_bus_add_match_async(t->bus, NULL, "type='signal',sender='org.freedesktop.DBus',interface='org.freedesktop.DBus',"
                             "member='NameOwnerChanged',arg0='" WATCHER "'", st_watcher, NULL, t) < 0) {
    st_close((uint64_t)(uintptr_t)t);
    return 0;
  }
  return (uint64_t)(uintptr_t)t;
}
/* Shows this from now on. Labels are one after the other, each ending in NUL. */
int32_t st_show(uint64_t tray, const char *title, const char *tip, int32_t attention, const uint8_t *icon, size_t icon_bytes,
                const struct st_row *rows, size_t count, const char *labels, size_t label_bytes) {
  struct st_tray *t = (struct st_tray *)(uintptr_t)tray;
  if (!t || icon_bytes != ST_ICON_BYTES || !label_bytes || labels[label_bytes - 1]) return 0;
  for (size_t i = 0; i < count; i++) if (rows[i].label >= label_bytes) return 0;
  char *new_title = strdup(title), *new_tip = strdup(tip), *new_labels = malloc(label_bytes);
  uint8_t *new_icon = malloc(icon_bytes);
  struct st_row *new_rows = malloc(sizeof(*rows) * (count + 1));
  if (!new_title || !new_tip || !new_labels || !new_icon || !new_rows) {
    free(new_title); free(new_tip); free(new_labels); free(new_icon); free(new_rows);
    return 0;
  }
  memcpy(new_labels, labels, label_bytes);
  memcpy(new_icon, icon, icon_bytes);
  memcpy(new_rows, rows, sizeof(*rows) * count);
  bool first = !t->revision, other_icon = memcmp(t->icon, icon, icon_bytes), other_attention = t->attention != !!attention;
  free(t->title); free(t->tip); free(t->labels); free(t->icon); free(t->rows);
  t->title = new_title; t->tip = new_tip; t->labels = new_labels; t->icon = new_icon; t->rows = new_rows;
  t->count = count;
  t->attention = attention;
  t->revision++;
  if (first) { st_register(t); return 1; }
  if (other_icon) {
    sd_bus_emit_signal(t->bus, "/StatusNotifierItem", ITEM, "NewTitle", "");
    sd_bus_emit_signal(t->bus, "/StatusNotifierItem", ITEM, "NewToolTip", "");
    sd_bus_emit_signal(t->bus, "/StatusNotifierItem", ITEM, "NewIcon", "");
    sd_bus_emit_signal(t->bus, "/StatusNotifierItem", ITEM, "NewAttentionIcon", "");
  }
  if (other_attention) sd_bus_emit_signal(t->bus, "/StatusNotifierItem", ITEM, "NewStatus", "s", attention ? "NeedsAttention" : "Active");
  sd_bus_emit_signal(t->bus, "/MenuBar", MENU, "LayoutUpdated", "ui", t->revision, 0);
  return 1;
}
/* -1 when the bus is gone, else whether a tray shows LinX: 2 not known yet. */
int32_t st_poll(uint64_t tray) {
  struct st_tray *t = (struct st_tray *)(uintptr_t)tray;
  if (!t) return -1;
  int r;
  while ((r = sd_bus_process(t->bus, NULL)) > 0) {}
  if (r < 0) return -1;
  /* The click that brought the token may have come just before it. */
  for (size_t i = t->pending; i-- > 0 && t->token;)
    if (!t->events[i].token) { t->events[i].token = t->token; t->token = NULL; }
  return t->hosted < 0 ? 2 : t->hosted;
}
/* The next click: a row, -2 for the icon itself, 0 for none. */
int32_t st_next(uint64_t tray, uint8_t *token, size_t room, uint32_t *used) {
  struct st_tray *t = (struct st_tray *)(uintptr_t)tray;
  *used = 0;
  if (!t || !t->pending) return 0;
  struct st_event e = t->events[0];
  memmove(t->events, t->events + 1, --t->pending * sizeof(e));
  size_t n = e.token ? strlen(e.token) : 0;
  if (n && n <= room) { memcpy(token, e.token, n); *used = (uint32_t)n; }
  free(e.token);
  return e.id;
}
