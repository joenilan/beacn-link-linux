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
| `routing.blood` | Where each stream points and is linked | `src/link_bus/routing.rs` |
| `bus.blood` | The calls that change audio | `src/link_bus.rs`; `native/link_bus.c` is reused as is |
| `link.blood` | Remembers, places and returns applications | `LinkService` in `src/link_engine.rs` |
| `change.blood`, `levels.blood` | Checked moves and volume changes, and undo | `src/link_engine/guarded.rs`, `guarded/mixer.rs` |
| `studio.blood` | Finds the Studio and exchanges messages with BEACN App | `src/session.rs`, `src/usb_descriptors.rs`, `src/link_engine.rs` |
| `usb.c` | The USB calls, for the Studio's control channel only | `src/native_usb.rs` |
| `host.blood` | Keeps the Studio connected beside the audio work | `control_loop` and `tick` in `src/link_engine.rs` |
| `meters.blood`, `meters.c` | Level meters | `src/metering.rs` |
| `autostart.blood` | Start at login | `app-core/src/autostart.rs` |
| `run.blood` | LinX without a window: link, tray and saved places | `app-gpui/src/headless.rs`, `run` in `app-core/src/link.rs` |
| `tray.blood`, `tray.c`, `icon.blood` | Tray icon and menu, through systemd's bus library | `app-core/src/tray.rs`, `icon.rs` |
| `instance.blood`, `instance.c` | One LinX at a time, shared with the Rust one | `app-gpui/src/single_instance.rs` |
| `memory.blood` | Loads and saves LinX's files | the stores in `app-core/src/link.rs` |
| `watch.blood`, `watch.c` | Looks at the audio graph, never changes it | `native/link_bus.c`, reused as is |
| `report.blood` | Prints what was seen, for comparing | |
| `main.blood`, `drive.blood`, `usb_drive.blood` | Comparison cases and scripted actions | |
| `fake_bus.c` | Test only: a made-up desktop behind the same calls | |
| `fake_usb.c` | Test only: a made-up Studio in place of libusb | |

The older planner and executor modules in `src/` aren't used by the running
app, so they aren't ported.

## Check it

```sh
./run.sh --test   # Blood checks and tests
./run.sh          # also compares 200,000 random cases with the Rust engine
./run-changes.sh  # 4,000 random sessions of changes through both engines
./run-usb.sh      # after run.sh: 20,000 pretend Studios through both engines
./check-graph.sh  # after run.sh: real changes on a private PipeWire
```

It needs Blood 0.0.29, Rust and the PipeWire, libusb and systemd development files.
`LINX_ENGINE_CASES` and `LINX_ENGINE_SEED` choose other cases. The comparison
covers messages, rules, saved text, the audio graph's text, USB descriptors, meter
readings and the start at login file. `store.blood`
has its own test. No real audio, USB device or LinX setting is touched.

`run-changes.sh` runs both engines over `fake_bus.c`, which invents a desktop:
applications come and go, devices are unplugged, somebody else moves things, and
calls stall or fail halfway. Every result, state and call to C must be identical.
This is also where moves to a Link channel with a Studio are checked.

`run-usb.sh` lets both engines find, open and talk to a pretend Studio. Half of
them have something wrong: bad files in `/sys`, a second Studio, failed or short
transfers, damaged replies, or a replug halfway. Every answer and USB call must
be identical.

`check-graph.sh` makes fake outputs and applications on a real PipeWire in a
sandbox, and runs these checks side by side:

- The Rust engine changes things and the Blood watcher must see the same.
  PipeWire must refuse the watcher any routing, volume, mute or default output
  change. It can't refuse creating or deleting objects, so the watcher has no
  code for that.
- The Blood engine changes things, and PipeWire's own tools must show the result:
  placing, volume, mute, undo, level meters, quitting and a crash.
- Each engine gets a pretend Studio that is plugged in, answers, moves an
  application, goes quiet, and is unplugged and plugged in elsewhere. Slow USB
  must never hold up the audio work, even on one processor.

- An installed Rust LinX and the Blood one each run without a window. Both must
  show the same tray icon and menu, save the same files, refuse to run beside
  each other and close properly. `LINX_RUST` names the Rust one. Without it,
  only the Blood one is checked.

They also need PipeWire, WirePlumber, D-Bus, PyGObject and Bubblewrap.

`build/engine run` is LinX without a window. Its tray can't open one yet.

`build/engine trial` uses the real Studio and real audio for the number of
seconds in `LINX_TRIAL_SECONDS`. Close LinX first. It reads LinX's saved places
and never writes them.

## Next

1. Done: messages, rules and saved settings.
2. Done on a private PipeWire: watch the audio graph and compare with Rust.
3. Done on a private PipeWire: routing, volume, mute and undo.
4. Done with a pretend Studio: USB setup and reconnecting. A first look with a
   real one connected, but BEACN App wasn't answering.
5. Started: level meters, start at login, tray, single window and saved places.
   Still to do: shortcut, updates and opening the window.
6. Switch over in a beta, with the Rust engine kept as the fallback.
