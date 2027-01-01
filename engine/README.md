# LinX engine in Blood

The start of moving LinX's Rust engine to Blood. LinX doesn't use this yet.
The Rust engine still runs everything.

| File | What it does | Rust original |
|---|---|---|
| `wire.blood` | BEACN Link messages | `src/lib.rs`, `src/session.rs` |
| `rules.blood` | Which application plays where | `src/link_engine.rs` |
| `settings.blood` | Text of LinX's saved files | `app-core/src/link.rs`, `preferences` |
| `store.blood` | Safe replacement of a settings file | `app-core/src/preferences.rs` |
| `graph.blood` | Reads the audio graph's text | `src/link_bus.rs` |
| `watch.blood`, `watch.c` | Looks at the audio graph, never changes it | `native/link_bus.c`, reused as is |
| `report.blood` | Prints what was seen, for comparing | |
| `main.blood` | Answers comparison cases, or runs `engine watch` | |

The older planner and executor modules in `src/` aren't used by the running
app, so they aren't ported.

## Check it

```sh
./run.sh --test   # Blood checks and tests
./run.sh          # also compares 200,000 random cases with the Rust engine
./check-graph.sh  # after run.sh: both engines watch the same private PipeWire
```

It needs Blood 0.0.29, Rust and the PipeWire and libusb development files.
`LINX_ENGINE_CASES` and `LINX_ENGINE_SEED` choose other cases. The comparison
covers messages, rules, saved text and the audio graph's text. `store.blood`
has its own test. No real audio, USB device or LinX setting is touched.

`check-graph.sh` also needs PipeWire, WirePlumber, D-Bus and Bubblewrap. It makes
fake outputs and apps in a sandbox, changes routes, volumes and defaults with the
Rust engine, and checks that the Blood watcher sees the same after each change.
It also checks that PipeWire refuses the watcher any routing, volume, mute or
default output change. PipeWire can't refuse it creating or deleting objects, so
the watcher has no code for that. Studio hardware isn't covered.

## Next

1. Done: messages, rules and saved settings.
2. Done on a private PipeWire: watch the audio graph and compare with Rust.
3. Routing, volume, mute and undo, on a private PipeWire first.
4. Studio USB setup and reconnecting.
5. Tray, shortcut, start at login, updates and single window.
6. Switch over in a beta, with the Rust engine kept as the fallback.
