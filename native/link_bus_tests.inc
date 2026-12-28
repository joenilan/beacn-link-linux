/* Synthetic registry only. Exercise the same metadata callback and snapshot
 * writer as the bus, without a PipeWire context, client, loop or device. */
#ifdef BCL_GUARDED_MAP
struct lb_test_writer {
  unsigned attempts;
  bool fail_second;
  char sent[3];
};

static int lb_test_emit(void *ctx, uint32_t subject, const char *key, const char *type,
                        const char *value) {
  struct lb_test_writer *w = ctx;
  unsigned i = w->attempts++;
  if (i >= 2 || (i == 1 && w->fail_second)) return -1;
  char op = '?';
  if (subject == 10 && spa_streq(key, "target.object")) {
    if (spa_streq(type, "Spa:Id") && spa_streq(value, "201")) op = 'T';
    if (!type && !value) op = 'U';
  } else if (subject == PW_ID_CORE && spa_streq(key, "default.configured.audio.sink")) {
    char name[256];
    lb_json_name(value, name, sizeof(name));
    if (spa_streq(type, "Spa:String:JSON") && spa_streq(name, "other")) op = 'D';
    if (!type && !value) op = 'A';
  }
  w->sent[i] = op;
  return 0;
}

static int lb_test_batch(struct link_bus *b, const char *scenario, char *out, size_t size,
                         struct lb_object *arrival) {
  char expected[4096], scratch[4096];
  if (lb_snapshot_locked(b, expected, sizeof(expected), true) != 0) return -1;
  struct lb_change changes[2] = {{
      .stream = { .node = 10, .serial = 100 }, .target = { .node = 21, .serial = 201 }
  }};
  size_t count = 1;
  int64_t deadline = INT64_MAX;
  struct lb_endpoint desktop = changes[0].target;
  struct lb_test_writer writer = {0};
  if (spa_streq(scenario, "guard-menu") || spa_streq(scenario, "guard-menu-clear") ||
      spa_streq(scenario, "guard-menu-arrival")) {
    count = 0;
    if (spa_streq(scenario, "guard-menu-clear")) desktop = (struct lb_endpoint){0};
    if (spa_streq(scenario, "guard-menu-arrival")) {
      arrival->next = b->objects;
      b->objects = arrival;
    }
  } else if (spa_streq(scenario, "guard-clear")) {
    desktop = changes[0].target = (struct lb_endpoint){0};
  } else if (spa_streq(scenario, "guard-stream")) {
    changes[0].stream.serial++;
  } else if (spa_streq(scenario, "guard-expired")) {
    deadline = 0;
  } else if (spa_streq(scenario, "guard-rebound")) {
    b->metadata_epoch++;
  } else if (spa_streq(scenario, "guard-replaced")) {
    changes[0].target.serial++;
  } else if (spa_streq(scenario, "guard-channel")) {
    changes[0].target.channel = 1;
  } else if (spa_streq(scenario, "guard-second")) {
    changes[1].stream = (struct lb_endpoint){ .node = 11, .serial = 101 };
    count++;
  } else if (spa_streq(scenario, "guard-late")) {
    lb_metadata_property(b, 10, "target.object", NULL, NULL);
  } else if (spa_streq(scenario, "guard-cosmetic")) {
    struct lb_object *s = lb_find(b, 10);
    s->level_known = true;
    s->volume = 0.375f;
    pw_properties_set(s->props, PW_KEY_APP_ICON_NAME, "refreshed");
    pw_properties_set(lb_find(b, 21)->props, PW_KEY_NODE_DESCRIPTION, "Updated label");
  } else if (spa_streq(scenario, "guard-rename")) {
    pw_properties_set(lb_find(b, 21)->props, PW_KEY_NODE_NAME, "replacement");
  } else if (spa_streq(scenario, "guard-desktop")) {
    desktop.serial++;
  } else if (spa_streq(scenario, "guard-invalid")) {
    lb_metadata_property(b, PW_ID_CORE, "default.configured.audio.sink", "Spa:String:JSON", "{}");
  } else if (spa_streq(scenario, "guard-partial")) {
    writer.fail_second = true;
  } else if (!spa_streq(scenario, "guard-valid")) return -1;
  int result = lb_guarded_locked(b, expected, strlen(expected), scratch, sizeof(scratch),
                                 count ? changes : NULL, count, &desktop, deadline, lb_test_emit, &writer);
  int n = snprintf(out, size, "%d %u [%s]", result, writer.attempts, writer.sent);
  return n > 0 && (size_t)n < size ? 0 : -1;
}

struct lb_test_level_writer {
  unsigned attempts;
  bool fail_second;
  char sent[3];
};

static int lb_test_emit_level(void *ctx, struct lb_object *o, struct lb_owned *owned,
                              float volume, int mute) {
  struct lb_test_level_writer *w = ctx;
  unsigned i = w->attempts++;
  if (i >= 2 || (i == 1 && w->fail_second)) return -1;
  w->sent[i] = owned ? 'C' : (o && o->id == 20 ? 'L' : 'S');
  (void)volume;
  (void)mute;
  return 0;
}

static int lb_test_level_batch(struct link_bus *b, const char *scenario, char *out,
                               size_t size) {
  char expected[4096], scratch[4096];
  struct lb_object stream2 = {.id = 11, .kind = LB_NODE, .serial = 101,
                              .info = true, .level_known = true, .volume = 0.5f};
  struct lb_object send = {.id = 22, .kind = LB_NODE, .serial = 202,
                           .level_known = true, .volume = 0.5f};
  struct lb_object *objects_before = b->objects;
  struct pw_proxy *sentinel = (struct pw_proxy *)&stream2;
  bool add_stream2 = spa_streq(scenario, "level-partial");
  bool add_send = spa_streq(scenario, "level-send");
  bool missing_proxy = spa_streq(scenario, "level-missing-proxy");
  if (add_stream2) {
    stream2.props = pw_properties_new(PW_KEY_MEDIA_CLASS, "Stream/Output/Audio",
                                     PW_KEY_APP_NAME, "Music", NULL);
    if (!stream2.props) return -1;
    stream2.proxy = sentinel;
    stream2.next = b->objects;
    b->objects = &stream2;
  }
  if (add_send) {
    send.props = pw_properties_new(PW_KEY_MEDIA_CLASS, "Audio/Sink",
                                  PW_KEY_NODE_NAME, "link-send", LB_OWNER, "fixture", NULL);
    if (!send.props) {
      b->objects = objects_before;
      if (stream2.props) pw_properties_free(stream2.props);
      return -1;
    }
    send.proxy = sentinel;
    send.next = b->objects;
    b->objects = &send;
    b->sinks[0].bound = true;
    b->sinks[0].id = send.id;
    b->sinks[0].proxy = sentinel;
    b->sinks[0].level_known = true;
    b->sinks[0].volume = send.volume;
  }
  struct lb_object *stream = lb_find(b, 10);
  struct lb_object *local = lb_find(b, 20);
  stream->level_known = true;
  stream->volume = 0.25f;
  local->level_known = true;
  local->volume = 0.75f;
  if (!missing_proxy) {
    stream->proxy = sentinel;
    local->proxy = sentinel;
  }
  if (lb_snapshot_locked(b, expected, sizeof(expected), true) != 0) {
    stream->proxy = NULL;
    local->proxy = NULL;
    b->objects = objects_before;
    if (stream2.props) pw_properties_free(stream2.props);
    if (send.props) pw_properties_free(send.props);
    b->sinks[0] = (struct lb_owned){0};
    return -1;
  }
  struct lb_endpoint ids[2] = {{.serial = 100, .node = 10},
                               {.serial = 200, .node = 20}};
  size_t count = 1;
  uint32_t kind = 3;
  float volume = 0.5f;
  int mute = -1;
  int64_t deadline = INT64_MAX;
  struct lb_test_level_writer writer = {0};
  if (spa_streq(scenario, "level-stream")) {
    /* One current application stream. */
  } else if (spa_streq(scenario, "level-local")) {
    kind = 2;
    ids[0] = (struct lb_endpoint){.serial = 200, .node = 20};
  } else if (spa_streq(scenario, "level-send")) {
    kind = 1;
    ids[0] = (struct lb_endpoint){.serial = 202, .node = 22, .channel = 1};
  } else if (spa_streq(scenario, "level-mute")) {
    mute = 1;
    volume = -1.0f;
  } else if (spa_streq(scenario, "level-late")) {
    lb_find(b, 10)->volume = 0.9f;
    lb_find(b, 10)->mute = true;
  } else if (spa_streq(scenario, "level-invalid-controls")) {
    volume = 1.2f;
    mute = 1;
  } else if (spa_streq(scenario, "level-missing-proxy")) {
    /* The absent stream proxy is set up before the snapshot above. */
  } else if (spa_streq(scenario, "level-replaced")) {
    lb_find(b, 10)->serial++;
  } else if (spa_streq(scenario, "level-wrong-default")) {
    lb_metadata_property(b, PW_ID_CORE, "default.audio.sink", "Spa:String:JSON",
                         "{\"name\":\"other\"}");
    kind = 2;
    ids[0] = (struct lb_endpoint){.serial = 200, .node = 20};
  } else if (spa_streq(scenario, "level-malformed")) {
    expected[0] = expected[0] == 'x' ? 'y' : 'x';
  } else if (spa_streq(scenario, "level-expired")) {
    deadline = 0;
  } else if (spa_streq(scenario, "level-invalid-second")) {
    ids[1] = (struct lb_endpoint){.serial = 101, .node = 11};
    count = 2;
  } else if (spa_streq(scenario, "level-duplicate")) {
    ids[1] = ids[0];
    count = 2;
  } else if (spa_streq(scenario, "level-partial")) {
    ids[1] = (struct lb_endpoint){.serial = 101, .node = 11};
    count = 2;
    writer.fail_second = true;
  } else {
    return -1;
  }
  int result = lb_guarded_level_locked(b, expected, strlen(expected), scratch, sizeof(scratch),
                                       ids, count, kind, volume, mute, deadline,
                                       lb_test_emit_level, &writer);
  int n = snprintf(out, size, "%d %u [%s]", result, writer.attempts, writer.sent);
  stream->proxy = NULL;
  local->proxy = NULL;
  b->objects = objects_before;
  if (stream2.props) pw_properties_free(stream2.props);
  if (send.props) pw_properties_free(send.props);
  if (add_send) b->sinks[0] = (struct lb_owned){0};
  return n > 0 && (size_t)n < size ? 0 : -1;
}
#endif

int lb_test_routing_snapshot(const char *scenario, char *out, size_t size) {
  if (!scenario || !out || size < 64) return -1;
  struct link_bus b = { .card = -1 };
  /* Presence sentinel only. The read-only writer never calls a proxy. */
  b.metadata = (void *)&b;
  struct lb_object nodes[] = {
      {.id = 10, .kind = LB_NODE, .serial = 100, .info = true},
      {.id = 20, .kind = LB_NODE, .serial = 200},
      {.id = 21, .kind = LB_NODE, .serial = 201},
      {.id = 30, .kind = LB_NODE, .serial = 300},
      {.id = 40, .kind = LB_PORT, .node = 10, .direction = PW_DIRECTION_OUTPUT},
      {.id = 41, .kind = LB_PORT, .node = 10, .direction = PW_DIRECTION_OUTPUT},
      {.id = 50, .kind = LB_PORT, .node = 20, .direction = PW_DIRECTION_INPUT},
      {.id = 51, .kind = LB_PORT, .node = 20, .direction = PW_DIRECTION_INPUT},
      {.id = 60, .kind = LB_LINK, .out_node = 10, .out_port = 40, .in_node = 20, .in_port = 50},
      {.id = 61, .kind = LB_LINK, .out_node = 10, .out_port = 41, .in_node = 20, .in_port = 51},
      /* A capture tap never supplies playback evidence. */
      {.id = 62, .kind = LB_LINK, .out_node = 10, .out_port = 40, .in_node = 30},
  };
  for (size_t i = 0; i < SPA_N_ELEMENTS(nodes); i++) {
    nodes[i].next = b.objects;
    b.objects = &nodes[i];
  }
  nodes[0].props = pw_properties_new(PW_KEY_MEDIA_CLASS, "Stream/Output/Audio",
                                    PW_KEY_APP_NAME, "Music", NULL);
  nodes[1].props = pw_properties_new(PW_KEY_MEDIA_CLASS, "Audio/Sink",
                                    PW_KEY_NODE_NAME, "local", NULL);
  nodes[2].props = pw_properties_new(PW_KEY_MEDIA_CLASS, "Audio/Sink",
                                    PW_KEY_NODE_NAME, "other", NULL);
  nodes[3].props = pw_properties_new(PW_KEY_MEDIA_CLASS, "Stream/Input/Audio", NULL);
  int result = -1;
  for (int i = 0; i < 4; i++) if (!nodes[i].props) goto done;
  lb_metadata_property(&b, PW_ID_CORE, "default.audio.sink", "Spa:String:JSON",
                       "{\"name\":\"local\"}");
  lb_metadata_property(&b, PW_ID_CORE, "default.configured.audio.sink", "Spa:String:JSON",
                       "{\"name\":\"other\"}");
  lb_metadata_property(&b, 10, "target.object", "Spa:Id", "200");
#ifdef BCL_GUARDED_MAP
  if (strncmp(scenario, "guard-", 6) == 0) {
    if (strncmp(scenario, "guard-menu", 10) == 0) {
      /* Only the two sinks exist when the menu is opened. */
      b.objects = &nodes[2];
      nodes[1].next = NULL;
      lb_metadata_property(&b, 10, "target.object", NULL, NULL);
      if (spa_streq(scenario, "guard-menu-clear")) {
        lb_metadata_property(&b, PW_ID_CORE, "default.audio.sink", "Spa:String:JSON",
                             "{\"name\":\"other\"}");
      } else {
        lb_metadata_property(&b, PW_ID_CORE, "default.configured.audio.sink", NULL, NULL);
      }
    }
    result = lb_test_batch(&b, scenario, out, size, &nodes[0]);
    goto done;
  }
  if (strncmp(scenario, "level-", 6) == 0) {
    result = lb_test_level_batch(&b, scenario, out, size);
    goto done;
  }
#endif
  if (spa_streq(scenario, "follow")) {
    lb_metadata_property(&b, 10, "target.object", NULL, NULL);
  } else if (spa_streq(scenario, "name") || spa_streq(scenario, "duplicate")) {
    lb_metadata_property(&b, 10, "target.object", "Spa:String", "local");
    if (spa_streq(scenario, "duplicate")) pw_properties_set(nodes[2].props, PW_KEY_NODE_NAME, "local");
  } else if (spa_streq(scenario, "replaced")) {
    nodes[1].serial = 999;
  } else if (spa_streq(scenario, "pending")) {
    nodes[8].out_node = nodes[9].out_node = 0;
  } else if (spa_streq(scenario, "split")) {
    nodes[9].in_node = nodes[7].node = 21;
  } else if (spa_streq(scenario, "one-side")) {
    nodes[9].out_node = 0;
  } else if (spa_streq(scenario, "stale-port")) {
    nodes[9].in_port = 99;
  } else if (spa_streq(scenario, "disagree")) {
    lb_metadata_property(&b, 10, "target.object", "Spa:Id", "201");
  } else if (spa_streq(scenario, "legacy") || spa_streq(scenario, "cleared")) {
    lb_metadata_property(&b, 10, "target.node", "Spa:Id", "21");
    lb_metadata_property(&b, 10, "target.object", NULL, NULL);
    if (spa_streq(scenario, "cleared")) lb_metadata_property(&b, 10, "target.node", NULL, NULL);
  } else if (spa_streq(scenario, "oversize")) {
    lb_metadata_property(&b, 10, "target.object", "Spa:String",
                         "12345678901234567890123456789012345678901234567890123456789012345");
  } else if (spa_streq(scenario, "property")) {
    lb_metadata_property(&b, 10, NULL, NULL, NULL);
    pw_properties_set(nodes[0].props, "target.object", "other");
  } else if (spa_streq(scenario, "incomplete")) {
    b.targets_incomplete = true;
  } else if (spa_streq(scenario, "owned")) {
    b.sinks[2].bound = true;
    b.sinks[2].id = 20;
  } else if (!spa_streq(scenario, "explicit") && !spa_streq(scenario, "ordinary")) {
    goto done;
  }
  result = lb_snapshot_locked(&b, out, size, !spa_streq(scenario, "ordinary"));
done:
  lb_targets_clear(&b, 0, true);
  for (size_t i = 0; i < SPA_N_ELEMENTS(nodes); i++) if (nodes[i].props) pw_properties_free(nodes[i].props);
  return result;
}
