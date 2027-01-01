# LinX engine in Blood

The start of moving LinX's Rust engine to Blood. LinX doesn't use this yet.
The Rust engine still runs everything.

| File | What it does | Rust original |
|---|---|---|
| `wire.blood` | BEACN Link messages | `src/lib.rs`, `src/session.rs` |
| `rules.blood` | Which application plays where | `src/link_engine.rs` |
| `settings.blood` | Text of LinX's saved files | `app-core/src/link.rs`, `preferences` |
| `store.blood` | Safe replacement of a settings file | `app-core/src/preferences.rs` |
| `main.blood` | Answers comparison cases | |

The older planner and executor modules in `src/` aren't used by the running
app, so they aren't ported.

## Check it

```sh
./run.sh --test   # Blood checks and tests
./run.sh          # also compares 200,000 random cases with the Rust engine
```

It needs Blood 0.0.29, Rust and the PipeWire and libusb development files.
`LINX_ENGINE_CASES` and `LINX_ENGINE_SEED` choose other cases. The comparison
covers messages, rules and saved text. `store.blood` has its own test.
No audio, USB device or LinX setting is touched.

## Next

1. Done: messages, rules and saved settings.
2. Watch the audio graph read-only and compare with what Rust reports.
3. Routing, volume, mute and undo, on a private PipeWire first.
4. Studio USB setup and reconnecting.
5. Tray, shortcut, start at login, updates and single window.
6. Switch over in a beta, with the Rust engine kept as the fallback.
