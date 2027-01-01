# LinX Blood port milestones

**0.2.0 Beta 3 · 2027-01-01.** The [engine](../engine) is now Blood too, so the
beta contains no Rust. It uses Blood 0.0.29 and Plasma UI main `4fbe069e`.

**0.2.0 Beta 2 · 2026-12-30.** This release uses Blood 0.0.28. Its console
and Wayland activation adapter use Plasma UI 0.3.0. The [private checks](../experiments/blood-console/README.md#validation)
cover the new viewer. The [optional Orca integration](../integrations/orca)
keeps gain announcements in dB on the separate reader build.

**M7 and M9 · Blood selected for daily use on the owner's desktop.**
The owner confirmed [cable pulses](../experiments/blood-console/README.md#cable-motion)
for Everything and then confirmed the [Spotify fix](#sound-map-cables-2026-12-28)
with Speakers as the default. The menu and background login entry now use
a persistent [local bundle](../experiments/blood-console/README.md#local-desktop-bundle)
with Rust `b38679fd` and Blood `7da9b11c`. The running session stayed
open. All 36 links and the saved audio settings matched across the
launcher change. The packaged Rust app remains available for rollback.

**Fader follow-up.** The owner noticed buttons flashing during a drag.
The revised viewer keeps Pause, Use BEACN Studio and the footer steady
during gain changes. It passed the private drag and startup checks.
The daily desktop and open window now use the same verified viewer.
The audio engine stayed open and all 34 current links matched.

**Next up** is the first normal login. Check one tray owner, the first
Sound Map opening, shortcut focus return and saved routes. Background
mode reopens the audio engine on the first window request. The local bundle and
[archive](../packaging/PREVIEW.md) need manual updates. The separate
[linx-preview package](../packaging/preview-linux.md) uses dnf, apt or pacman.

The [optional reader](../experiments/blood-console/README.md#private-orca-test)
now exposes native sliders and individual apps in both map layouts.
With the [LinX script for Orca](../integrations/orca/README.md), focus
announces each fader's dB value or Silent once. M8 fixed
[slow startup](#slow-desktop-startup-2026-12-27) and removed repeated
[drag label allocations](#sound-map-drag-labels-2026-12-27). The latest
[private comparison](#virtual-presentation-and-main-thread-scheduling-2026-12-27)
measures the time to virtual presentation and main-thread scheduling. Keep
[GPU sharing](#sound-map-device-reuse-2026-12-27) opt-in and investigate
the earlier four-app timeout if it recurs. Distribution still awaits validation.

**Previous baseline · 2026-12-28.** The console and meter used Blood 0.0.25.
The [paused mixer](../experiments/blood-console/README.md#validation)
measured zero CPU time over ten seconds each on private X11 and Wayland.
The monitor remains read-only. The separate opt-in Blood desktop sends
requests to Rust, which owns audio, settings and device state. The
installed launcher and login configuration are unchanged.

| Milestone | Status | Finish line |
| --- | --- | --- |
| M0 · Offline foundation | Verified offline | Plasma console, two map views and read-only transport |
| M1 · Sound Map feel | Both layouts, keyboard, motion and idle redraw passed offline | Badges and cables move together and settle correctly |
| M2 · App and output identity | Verified with synthetic inventory | A stale drag or picker action can never reach a replacement |
| M3 · Routing and undo | Private moves, external reassignment and scoped undo passed | The engine confirms or rejects every action |
| M4 · Picker and mixer | Private mixer, native sliders and map speech passed with the LinX Orca script | All apps, channels and local outputs are controllable |
| M5 · Desktop integration | Private primary, shortcuts, activation and fallback passed | Sound Map opens from anywhere, with one LinX session |
| M6 · Combined verification | Isolated graph, desktop and input suites passed | The finished source passes isolated checks |
| M7 · Live validation | Owner confirmed music response for Everything and Spotify alone. Fader fix live. Login, focus and recovery checks remain | Real music, assignments and recovery verified |
| M8 · Rust vs Blood | Mixer, memory, Map and picker measured. Startup fixed. Cable update measured against previous Blood build | Watch for repeat timeouts. Physical display timing and finer GPU utilization remain open |
| M9 · Delivery | Per-user launchers switched, original package retained. Beta installer and rollback tested in isolation | Normal login and physical Studio checks on the distribution build |

M1–M5 source and test cases were completed before the combined M6 build.
M8 can run after M6 while M7 awaits an attended session. Keep routing off
by default. Neither this plan nor an offline pass authorizes live changes.

## M0 · Verified baseline

- [x] Compare [Blood meter math](../experiments/blood-meter/README.md)
  with Rust using identical synthetic stereo readings.
- [x] Exercise the [console and Sound Map](../experiments/blood-console/README.md)
  with faders, mutes, selection, undo, Orbit, Minimal, translucent fades and
  peak-driven cable motion. Check desktop transparency on private Sway.
- [x] Exercise the [Rust sender](../app-core/src/link/monitor.rs) and
  [Blood reader](../experiments/blood-console/console/monitor.blood)
  with synthetic inventory changes, lost data, recovery and clean shutdown.

## M1 · Sound Map feel

The [motion code](../experiments/blood-console/console/map_motion.blood)
and [interaction tests](../experiments/blood-console/console/map_motion_tests.blood)
passed offline. The private Sway run exercised the Orbit drag through
release, confirmation and undo. In a separate eight-frame LXV2 capture
with synthetic peaks, the Link In 1 Studio cable and Music lead changed
between each pair of frames. Adjacent stationary areas did not change.
Both layouts passed the offline interaction matrix. The M8 drag test
also exposed a caption overlapping Everything. A moving app now takes
priority during a crossing. The pill and its hit area return together
after the app moves away or settles. Both layouts have regression tests.

- [x] Move the grabbed badges and cable endpoints together. Match Rust's
  18% pull toward the hovered target and time-based easing on release.
  Keep hit testing at the pointer. Hover must never change a route.
- [x] Cover single, group, box and Everything gestures in both layouts.
  Check drop, Escape, focus loss, second button, target removal and undo.
  Keep the pulsing lines in Orbit and drag-only lines in Minimal.
- [x] Restore keyboard navigation and aliases, timed feedback and the
  reduced drawing mode for slow frames. Verify idle redraws stop after
  settling when no cable or meter needs animation.

## M2 · App and output identity

The [sender](../app-core/src/link/monitor.rs) and
[reader](../experiments/blood-console/console/monitor.blood) now use LXV2.
The private M6 probe exercised the paired build on Sway and X11. The offline map resolves captured row IDs at release. The
[Rust worker](../app-core/src/link/map.rs) assigns identities at each
observation, including views skipped by the sender. It binds a proposed
drop to the displayed view and checks the entire selection and target
against a fresh graph snapshot. The reply contains a count or a rejection.
It cannot authorize a later move.

Changing pages cancels a drag and clears the selection. Everything covers
all pages, including inactive apps. A changed stream set gives an app a new
identity. A stale or truncated group fails as a whole. The
[synthetic cases](../app-core/src/link/map/tests.rs) passed at M6.

- [x] Keep app row IDs stable across reordering within a monitor session.
- [x] Carry output instance identity from the graph through
  [LinkView](../app-core/src/link.rs) to the UI. Replace display-only
  slots as action targets. Invalidate old identities after reconnect.
- [x] Snapshot the group at grab. Recheck every member and the current
  target on drop and again at the engine. Reject same-name replacements,
  removals and stale pages. Reorder, icon refresh and meter ticks alone
  must preserve the drag.
- [x] Exercise more than four apps and two outputs. Define selection
  across pages and ensure Everything includes apps outside the visible page.

## M3 · Routing and undo

The [private routing trial](../experiments/blood-console/README.md#synthetic-routing-trial)
uses the [synthetic worker](../app-core/src/link/map/trial.rs) and a
[separate request socket](../app-core/src/link/map/trial/wire.rs).
[Blood](../experiments/blood-console/console/map_trial.blood) waits for a
matching receipt and display revision. A partial move or restore invalidates
undo and leaves the observed state visible. The production worker rejects
trial requests. No native control or hardware result is implied.

The [native snapshot](../native/link_bus.c) and
[Rust comparison](../src/link_bus/routing.rs) now distinguish a stream
following the effective desktop default from one explicitly pinned to that
same sink. The [worker](../app-core/src/link/map/observation.rs) compares
the exact captured group after a possible layout change. A missing link,
mixed destinations or a changed default cannot confirm a whole move.
This measures graph state only. It does not establish who changed the graph,
whether settings were saved or whether sound was audible.

The opt-in `guarded-map` feature adds [move and undo requests](../app-core/src/link/map/guarded.rs)
to the existing worker. It is off by default. Neither the monitor nor the
private trial can send these requests to the native service. The
[engine](../src/link_engine/guarded.rs) captures each stream's actual target,
the effective and configured defaults, remembered channels and saved pins
including closed apps. The [native batch](../native/link_bus_guarded.inc)
rechecks the observation under the PipeWire loop lock, validates all members
and checks the deadline before the first write. A metadata service rebind
invalidates the old generation even if the numeric ID is reused.

The lock covers the client cache and submission. WirePlumber applies the
properties asynchronously and a group can move only partly. The worker
checks subsequent snapshots for up to 750 ms from enqueue. Confirmation
requires matching metadata and playback links for every stream, persistence
and publication. A paused stream with no links can prevent confirmation.
On an uncertain result the worker rereads the graph, drops undo and does
not resubmit. One confirmed move can be undone if the graph and saved
policy still match. The final native check conservatively rejects even
unrelated routing changes during submission. It ignores level, icon and
output label updates.

- [x] Use a dedicated guarded control socket to the existing Rust worker.
  Check request IDs, validation and confirmed state with one audio owner.
- [x] Move groups and Everything between virtual devices. Check unlink,
  default switching and undo against port links and saved pins. Refuse
  Link 1–4 and Studio requests when no Studio is present.
- [x] Exercise rejection, timeout, disconnect and partial group failures.
  Check late links, persistence, undo revocation and no automatic replay.
- [x] Test external reassignment on the private graph. Display the observed
  route when all streams agree. Reject the stale group drop and Undo
  without writing or changing saved pins. Preserve an unrelated external
  move when undoing a Music-only assignment.
- [ ] Cover Link 1–4 and return to remembered Studio channels at M7.
  Verify restored placements and defaults and report incomplete restoration.
- [x] In native recording tests, recheck the stream and destination
  instances at the actual write. The existing `lb_route_named` in
  [link_bus.c](../native/link_bus.c) intentionally falls back to the default
  during recovery. Reject missing or replaced drop targets instead. Use
  the same route comparison as `observe_map_drop` for each stream after
  the session manager responds.
  Include saved pins for closed apps in the undo design
  because [set_default_output](../src/link_engine.rs) clears those too.

## M4 · Picker and mixer

The [Applications page](../experiments/blood-console/console/picker_view.blood)
uses [stable row IDs](../experiments/blood-console/console/picker.blood) across
all LXV2 pages. Search, keyboard navigation and a six-row viewport passed
on private Xvfb at 660 × 470. App moves and undo share Sound Map's fixture state, synthetic
worker or guarded route client. The monitor can only browse. The
picker clears selection when an app vanishes. A same-name replacement
gets a new ID. Assigning to closed apps would need a separate identity
from the Rust owner because LXV2 carries only current streams.

The [Sound output panel](../experiments/blood-console/console/outputs_view.blood)
combines devices across pages, marks the default and offers hide and show.
The offline demo and isolated trial share route undo with Sound Map. An
output with an assigned app stays on the map even if hidden in the menu.
Rust keeps durable visibility by private device name and sends the monitor
only the public label, state and short-lived token. The trial can load and
return an isolated settings snapshot. The demo keeps changes in memory.

The [mixer controls](../experiments/blood-console/console/mix.blood)
use a [shared decoder](../app-core/src/link/map/levels.rs) for synthetic
and guarded requests.
Link sends and the current local device have separate gain and mute.
Sound Map wheel and middle-click address individual apps. A bounded queue
keeps the latest value per control while preserving routing undo. The
monitor only displays the reported levels.

The [guarded client](../app-core/src/link/map/guarded/client.rs) has a
[separate protocol](../experiments/blood-console/README.md#guarded-route-client).
The primary GPUI instance can opt in through `blood-control` and a trusted
client path. Nothing enables it by default. Moves refer to a sent display
revision and stable row and device IDs. Everything has an explicit flag.
The worker checks live identity and placement before writing. Blood
requires the matching publication and receipt before showing success.
The owner can retire undo even when the displayed names stay the same.

The [guarded output menu](../app-core/src/link/map/guarded/client/menu.rs)
requires an explicit capability. The GPUI settings owner rechecks the
output and any competing edits before saving. Only a confirmed save
changes the list. Visibility preserves existing route undo. The
[menu switch](../src/link_engine/guarded.rs) uses the same captured
default, streams, pins and undo checks as Everything. Only an explicit
menu switch accepts zero apps. A stream arriving after capture or a
replacement device invalidates the original operation.

Guarded level edits require an explicit capability in the display feed.
The [worker](../app-core/src/link/map/guarded/mix.rs) retains each
stream's identity, gain and mute behind the app summary. The
[native preflight](../native/link_bus_guarded.inc) checks a fresh snapshot
under the loop lock before any write. The [engine](../src/link_engine/guarded/mixer.rs)
waits for matching readback on the selected send, effective local default
or every stream of the app. A partial edit cancels queued proposals
without consuming the last route undo. No level edit changes saved routing.

- [x] Verify the guarded client against the worker. Check owner lifetime,
  displayed IDs, matching confirmation and undo revocation. Keep the
  monitor one-way and the synthetic trial isolated.
- [x] Verify searchable assignment and unlink in both themes. Preserve
  selection through filtering and refresh. Reject stale actions, duplicate
  IDs across pages, truncated inventories and same-name replacements.
- [x] Verify switching, restoring Studio and reloading saved visibility in fixtures.
  Reject stale IDs, missing identities, ambiguous outputs and older feeds.
  Check the primary settings owner, failed saves and superseded edits.
- [x] Verify gain, silent stop, mute and local output readback on null
  sinks. Exercise app wheel volume and middle-click mute through Blood
  and verify both streams of the app and the untouched third stream.
- [ ] Confirm independent returns, physical level readback and externally
  initiated changes at M7.
- [x] Check keyboard focus, readable app names with missing icons, both
  themes and narrow layouts with synthetic inventory.
- [x] Check roles and values in a [private Orca session](../experiments/blood-console/README.md#private-orca-test).
  The normal Linux build exposed no application tree. The temporary
  Plasma AT-SPI build exposed the fader names and values, the mute
  state, search and the selected route.
- [x] Check both mute states on activation and refocus with Plasma's
  optional AT-SPI toggle bridge. LinX now requires the toggle button
  role, matching pressed state and one correct synthesis command.
- [x] Verify the native slider role, numeric −60…0 dB range and formatted
  value. Rapid refocus speaks Silent, −59 dB and 0 dB after Home, Up and
  End. The old button description could repeat −5 dB after Home. The new
  Plasma bridge publishes the current value through AT-SPI Value.
- [x] Check the staged Plasma slider v1 marker before building the private
  reader. Missing and wrong-version markers stopped the reader test before
  compilation. The stock suite passed 127/127 with an older bridge present,
  including stable fader labels and separate values in both themes. All five
  Orca groups passed with the marked bridge on Blood 0.0.25.
- [x] Expose full names, routes and selection for individual Sound Map
  graphics in Orbit and Minimal. Check that keyboard focus, selection,
  moving Firefox to Speakers and undoing to Link In 1 each produce one
  correct announcement. The shared input plane retains keyboard actions.
- [x] Resolve the extra percentage on slider focus in the opt-in reader.
  The LinX Orca script omits the calculated percentage for gain sliders.
  All four faders retain the native slider role, signed bounds and value
  text. Individual Sound Map graphics still use shared keyboard actions.

**Plasma coordination.** Reuse Slider, Toggle, Level and DragSession.
LinX owns geometry, gestures' routing effects and identity checks. Use
keyed rows and controlled selection while Plasma's dedicated app picker,
list and icon APIs are pending. The app picker uses Plasma's editor styling
and buttons. The shared searchable select labels its filter “Filter devices”
and cannot render a route beside each hit. These gaps were sent to Plasma.
Record the package digest with each verification run.

## M5 · Desktop integration

The [Rust listener](../app-gpui/src/hotkey.rs) keeps the existing XDG
GlobalShortcuts session. The [primary](../app-gpui/src/link_ui.rs)
can forward a press to a [ready guarded child](../app-core/src/link/map/guarded/client/shortcut.rs).
The [Blood windows](../experiments/blood-console/console/main.blood) read
the toggle on the current feed, even when only meters changed. GPUI
keeps its own open map and handles presses when the child is unavailable.

The tray, both console buttons and second launches share that decision.
The [window protocol](../experiments/blood-console/README.md#guarded-window-messages)
acknowledges overlay creation, dismissal and failure independently of
audio requests. Tray Show and Map keep separate tokens. A failed Blood
open falls back to the native map once unless another press canceled
the launch.

**Wayland trial (2026-12-27).** The stock SDK at `41b020de` lacks
`xdg_activation_v1`. [Blood #4823](https://github.com/anomalyco/blood/issues/4823)
tracks upstream support. The [opt-in desktop](../experiments/blood-console/README.md#wayland-desktop-trial)
stages Plasma's temporary adapter and keeps the GPUI fallback. Plasma
reported private KWin focus transfers and X11 refusal with its fixture.
The [LinX KWin probe](../experiments/blood-console/README.md#private-focus-test)
verified separate Show and Map submissions with fresh tokens. In each case
the issuer lost keyboard focus. An exclusive layer may take focus on open.
The [graphical primary test](../experiments/blood-console/README.md#private-graphical-primary-test)
also verified tray and second-launch Show and Map. A test-owned Wayland
client reported keyboard leave and return around the overlay. A fast
close after the first frame no longer triggers a native reopen. Show
offers carry the last Map turn for peers that opt in, so an older Show
cannot dismiss a map that opened while the offer was in transit.
Concurrent Show and Map passed on the Blood and GPUI paths. KWin kept
the issuing client focused after an invalid token, then accepted a fresh
Show. [Cage](../experiments/blood-console/README.md#private-wayland-fallback-and-input-tests)
offered neither layer shell nor activation. The guarded desktop left
both tokens with the primary. The standalone viewer opened, dismissed
and reopened a single opaque fullscreen map.

The primary owns hidden login, tray and Quit. A tray reopen starts a new
console lifetime on the same worker. Pause, Connect and Retry require the
negotiated desktop, a fresh proposal and a [worker publication](../app-core/src/link/map/guarded/client/desktop.rs).
A cold map launch and minimized login without a tray still use GPUI.

The [primary appearance owner](../app-core/src/preferences/appearance.rs)
restores theme, accent and Sound Map layout. The opt-in console uses a
[separate settings socket](../experiments/blood-console/README.md#appearance-preferences).
The demo, read-only viewer and benchmarks keep edits in memory.

- [x] **M5.1 · Shortcut.** With a simulated portal, verify denial, a rebound key, repeated
  presses, reopening during dismissal, teardown and focus return.
- [x] **M5.2 · Window activation.** Verify single ownership across the tray,
  console buttons, shortcut and second launch. Check startup, activation
  tokens, layer failure, native fallback and rapid cancellation.
- [x] **M5.3 · Background lifecycle.** Verify hidden login, tray Show,
  Pause and Quit with a private primary. Exercise reconnect on one
  worker with the isolated graph.
- [x] **M5.4 · Preferences.** Restore theme and layout on launch using
  the primary settings owner. Keep the trial's settings isolated.

## M6 · Combined verification

- [x] Check disk space and use the shared Blood lock. Run the
  [console checks, tests and build](../experiments/blood-console/README.md#local-trial),
  focused Rust tests and the integrated Studio build on the same source.
  Include the two icon accessibility edits made after M0.
- [x] Run the [settings fixtures](../app-core/tests/preferences.rs),
  [appearance transport](../app-core/src/preferences/appearance/companion.rs)
  and [console cases](../experiments/blood-console/console/appearance_tests.blood).
  In the private `private_appearance_window` probe, confirm Light, Violet
  and Minimal before changing to Dark, Amber and Orbit. Close and reopen
  on the same synthetic worker and verify all three changes survive.
- [x] Run the core `link::map::tests` and `link::monitor::tests` with
  `blood-monitor,perf-harness`. Run the ignored LXV2 private window probe
  separately against the matching Blood viewer.
- [x] From the repository root run
  `cargo test --lib --features guarded-map,native-test-faults link_bus::`
  for the [recording writer](../native/link_bus_tests.inc) and
  [snapshot comparisons](../src/link_bus/routing/tests.rs), then
  `cargo test --lib --features guarded-map,native-test-faults link_engine::guarded::`
  for [routing and undo](../src/link_engine/guarded/tests.rs).
  Use `cargo test --manifest-path app-core/Cargo.toml --features blood-control,perf-harness --lib link::map::`
  for the worker and receipt cases.
- [x] Use the [private graph](../experiments/blood-console/README.md#private-pipewire-graph-test)
  to check deadlines, delayed links, partial submission, service loss
  and persistence failures. Run both the test peer and Blood companion.
- [x] Run the [guarded Rust cases](../app-core/src/link/map/guarded/client/tests.rs)
  and [Blood cases](../experiments/blood-console/console/control_tests.blood).
  Exercise both socket pairs with an isolated owner. Check the primary
  instance gate, conflicting modes, rejected trial messages, off-page
  assignments, explicit Everything, replaced targets, busy and lost
  replies, failed saves, newer publications, revoked undo and teardown
  with a queued move. Confirm no second worker or automatic retry.
- [x] Run the [shortcut transport](../app-core/src/link/map/guarded/client/shortcut/tests.rs)
  and [Blood window cases](../experiments/blood-console/console/shortcut_tests.blood).
  Use a private display, bus and simulated portal. Check one subscription,
  denial, an alternate trigger, rapid toggles, wrong session and ID,
  focus return and session closure. Leave the desktop binding untouched.
- [x] Open the native map from a hidden primary without a companion.
  With a Blood map open from the shortcut, simulate sudden child loss,
  verify keyboard return and reopen the console on the same primary.
- [x] Toggle the map through the worker during a captured drag and a
  pending move. Verify cancellation before release and confirmation
  while hidden after release. Reopen the map and undo.
- [x] Run the [tray](../app-core/src/tray.rs), [single-instance](../app-gpui/src/single_instance.rs)
  and [native launch](../app-gpui/src/sound_map.rs) cases. Check fragmented
  requests, canceled opens, Blood setup failure, a Show during Map,
  dismissal during pause and expiration of unspent requests.
- [x] Verify concurrent Show and Map on both token-aware GPUI backends.
- [x] Stage the activation adapter on the private M6 build and enable it
  on a synthetic primary. Record both hashes and compositor support.
- [x] Check the mapped X11 panel bounds, forced WM resize, fullscreen
  fallback and cancellation. Exercise Wayland fullscreen confirmation
  and missing confirmation in a private Sway fixture.
- [x] In a private Wayland session, verify tray Show and
  second-launch activation for new and existing Blood windows. Check
  actual keyboard focus separately from token submission. Run
  [handoff cases](../app-core/src/link/map/guarded/client/shortcut/activation.rs)
  for overlapping IDs, malformed packets, expiry and duplicate pulls.
- [x] Check a compositor without layer shell, adapter unavailability and
  denied activation. Confirm one map owner and no retries.
- [x] Verify hidden login with and without a tray, startup timeout,
  console close and reopen, tray Pause, Quit and loss of the tray host.
- [x] Replace the socket peer during an unfinished write. Check sequence
  restart, Busy while settling, refusal of the previous undo and a fresh
  action on the same worker. Check guarded Pause, failed Connect, Retry,
  server loss mid-write and a stale capture after graph replacement.
- [x] Close the actual Blood console while a default switch is pending.
  Start a replacement before resuming WirePlumber. Verify the old switch
  finishes without granting the new window undo, its first request has
  sequence one and the worker keeps the same graph lifetime.
- [x] Run `link::map::trial::tests` and the Blood monitor cases. Separately
  drive a move and Ctrl+Z in the ignored `private_routing_window` probe
  on a private display.
- [x] Check stale replies, repagination, drag lines after reorder, an
  output-only page and loss of the feed together in a private window.
  Check stationary pointer geometry in Orbit and Minimal with fixtures.
- [x] Run the [picker cases](../experiments/blood-console/console/picker_tests.blood)
  and try the Applications page with the synthetic worker. Find an idle app
  from page two, assign it, undo and verify that page one stayed unchanged.
  Check keyboard focus, wheel and page navigation at 660 × 470.
- [x] Verify search with an input method editor and composed text.
- [x] Verify read-only mixer, map and picker input emits no requests.
- [x] Run the [Sound output](../experiments/blood-console/console/outputs_tests.blood)
  and [guarded menu](../experiments/blood-console/console/guarded_output_tests.blood)
  cases with the Rust monitor, [decoder](../app-core/src/link/map/output.rs),
  [preference owner](../app-core/src/link/map/guarded/client/menu/tests.rs),
  [engine](../src/link_engine/guarded/tests/outputs.rs) and trial cases.
  Check the current default on a later page, duplicate labels, closed
  pins, undo across a visibility edit and failure to save. Check that the
  [native recorder](../src/link_bus/routing/tests.rs) sees only a default
  change with no apps and no writes if a stream appears after capture.
  Confirm that installed settings are untouched.
- [x] Run the [trial](../experiments/blood-console/console/mix_tests.blood)
  and [guarded mixer cases](../experiments/blood-console/console/guarded_mix_tests.blood)
  with the Rust trial, client, [readback](../src/link_engine/guarded/tests/levels.rs)
  and native recording cases above. Check rapid drag reversal, overlapping
  mute and scroll input, both receipt orders, feed loss, a replaced default
  and route undo after a level change. Exercise a second stream joining,
  a missing Props reading, second-write failure, stale metadata and a
  competing GPUI edit. Check the horizontal fader and four
  independent synthetic returns in both themes at 660 × 470.
- [x] Use private windows, a private bus, test settings and synthetic data.
  Exercise M1–M5, including feed loss, denied commands and recovery. Record
  results separately for Wayland overlay, X11 fallback and unsupported
  environments. Verify the monitor cannot issue commands.

## M7 · Attended live validation

- [x] Prepare the Rust Studio build with `blood-monitor` and the local
  Blood console with Wayland activation. Verify the Rust feature list
  and executable help without starting Studio. Leave control disabled.
- [x] Record the pre-session state and start the read-only viewer after
  an approved restart. Check that the original routes, defaults, stored
  settings, device volumes and mutes survive startup.
- [x] Restore the desktop vertical Speakers fader, Studio shortcut, four
  strips with per-channel application pickers, output popover, appearance
  dialog and connection status. Verify the new monitor privately.
- [x] Restore Everything and individual bubble drags in the monitor. Test
  cable capture, release, cancellation, and transparent Wayland composition.
  Viewer drops must never submit commands.
- [x] Restore the integrated minimize and close buttons. Check title drag,
  edge resize, minimize, restore and close under private KWin, and check
  that the guarded primary can reopen the console from the tray.
- [x] Launch the revised monitor with the matching read-only Rust sender.
  Compare live and settled state to the snapshot immediately before restart.
- [x] Match the Rust console's 788 × 568 visible size, one-point border
  and ten-point corner radius. Reproduce the ultrawide app drag and
  keep its cable on the output between targets. Verify privately.
- [x] Launch the frame and cable revision in read-only mode. Verify the
  Rust sender connection and compare the settled audio graph with the
  snapshot immediately before the restart.
- [x] Reproduce a saved 840 × 576 placement for the preview's old title
  in private KWin. Verify that the independent monitor ID opens at
  788 × 568 and still respects manual resize. Check the Orbit glows
  during a drag and with changing synthetic peaks.
- [x] Launch the new monitor ID and Orbit glows in the live read-only
  session. Check the sender connection and compare audio state immediately
  after startup and again after settling.
- [x] Compare the revised window size with Rust on the owner's desktop
  with the existing placement extension enabled. Both frames match.
- [x] Measure local output and Everything glows separately from Studio
  channel peaks on the private compositor. Check all four return groups.
- [x] Close the read-only monitor and reopen twice from the private tray.
  Verify one replacement, the same primary and read-only Settings.
- [x] Compare the live session after the Settings viewer closed. The same
  Rust primary retained all 34 links, 21 nodes, one stream, 18 endpoints,
  four profiles, both defaults and eight file hashes from the settled
  snapshot. No process name normalization was needed.
- [x] Launch the tray-enabled sender from a stopped session and verify
  the read-only child, connection and settled LinX graph.
- [x] Associate the separate monitor ID with the LinX icon. Check the
  icon on private KWin after launch and two tray reopens, and verify
  the X11 window classes for the reader and guarded desktop.
- [ ] Try **Open LinX** from the tray after closing the guarded desktop.
  Compare the primary and audio state across the window's exit and return.
- [x] Verify Settings, Sound output and Applications fades and exercise
  the startup, update and quit controls in an isolated desktop.
- [x] Start the live read-only Settings preview. Verify the settings
  descriptor and compare startup and settled snapshots to the new baseline.
- [x] Review the revised Settings layout on the owner's desktop. The
  owner liked the panel and noticed the disabled controls. The read-only
  sender supplies switch states and blocks settings commands.
- [x] Snapshot the current session, switch to the control-enabled Rust
  owner and verify the Blood desktop, five private channels, LinX icon,
  tray and settled audio state. Leave live changes to the owner.
- [x] Verify music response on both cable segments in a private window.
  Check two independent channels, constant peaks with changing RMS,
  release to silence, delayed packets and recovery after a slow opening.
- [x] Launch the verified cable build and compare the settled audio graph
  with the previous live session. The previous primary had already exited.
- [x] Compare the original pulse and the stronger response to smaller
  changes on a sustained Link 2 signal in the guarded client.
- [x] Measure dot travel independently of brightness on both cable segments
  in the private captures. Check which executable the desktop is showing.
- [x] Close only the old viewer, reopen from the live tray, verify the new
  executable, channel descriptors, window identity and unchanged audio state.
- [x] Test a single Spotify move with Speakers still selected. Verify
  send activity, stale readings, both cable segments and both glows privately.
- [x] Restart both processes with the verified local bundle. Verify the
  tray, icon, five private channels, loaded library and saved audio state.
- [x] Confirm music response after moving Spotify alone with Speakers
  still selected. The owner confirmed the fix on the updated live pair.
- [x] Reproduce the button and footer flashes during both local and Studio
  gain changes. Verify stable rendering, command exclusion and timeout feedback.
- [x] Update the daily viewer and reopen it from the existing tray. Verify
  both viewer hashes, the unchanged audio owner and the settled graph.
- [x] Confirm the revised fader behavior on the daily desktop.
- [ ] Review the revised build on the desktop. Confirm the connection
  indicator against the Rust sender and retest performance on this layout.
  Compare the displayed switches with the Rust settings and confirm
  owner-initiated changes.
- [ ] Check the actual app and output inventory, then open Sound Map in the
  Blood window. Verify transparency, music pulses, silence and return meters.
  Local playback can leave the Studio send meters quiet.
- [x] Keep the approved Blood desktop running and retain the packaged
  app. Compare the audio state across the launcher change.
- [ ] Check desktop shortcut activation and focus return for Blood as
  the primary UI.
- [ ] Before authorized routing changes, snapshot settings, channels,
  routes, defaults, levels, mutes and persistent-state hashes. Exercise
  routing both ways, local output, undo and recovery. Restore owned
  changes and compare the final state. Keep private evidence outside Git.

## M8 · Rust vs Blood performance

The [paired runner](../experiments/blood-console/README.md#paired-sound-map-benchmarks)
uses the [Rust fixture](../app-core/src/link.rs) and the [Blood map](../experiments/blood-console/compare/map.blood).
Each client opens its actual Sound Map on the same private 1280 × 800
desktop. The [Rust harness](../app-gpui/src/perf_harness.rs) uses the
Blood demo's four input levels, stereo envelopes and 33 ms time base.
Both clients use their own full-quality visuals, layout and frame scheduler.
In particular, the Rust Minimal view uses columns and Blood uses rows.
Matching the task does not make the rendering cost identical.

- [x] Compare the cable change against the previous Blood scene and a
  private variant with fewer glow layers. Retain full glow detail.
- [x] Match the four-app map inventory. Verify active GPUI renders after
  warmup and idle GPUI stops repainting. Refuse a four-app scrolling run.
- [x] Check all four envelopes at four points, use initials for every app
  and remove the underlying mixer. Use both release profiles on software
  Vulkan. Leave production rendering and icon lookup policies intact.
- [x] Exercise pulsing Orbit, idle Orbit, settled Minimal and captured
  Firefox drag. Verify motion, settled frames and actual badge movement
  before accepting a result. Track frame submissions with the same
  [Vulkan layer](../experiments/blood-console/compare/present.c).
- [x] Match [active and idle mixer and 32-app picker](../experiments/blood-console/README.md#paired-mixer-and-picker-benchmarks).
  Check smoothed stereo sends and returns, visible movement and idle
  submissions. Compare the ordered app list and wheel input timeline.
- [x] Separate main-thread and Mesa software rendering costs in a
  [second set of trials](#private-mixer-and-picker-measurements-2026-12-27).
- [x] Match [repeated Sound Map opening and closing](../experiments/blood-console/README.md#paired-sound-map-reopening)
  over the active mixer. Verify each new layer receives buffers and is
  destroyed. Check that the same mixer resumes drawing.
- [x] Separate meter strokes from the cost of redrawing the complete mixer
  with the [rendering profile](../experiments/blood-console/README.md#mixer-rendering-cost).
- [x] [Reduce mixer overdraw](#mixer-background-and-meter-cost-2026-12-27)
  without changing the meter cadence or the fixed active image.
- [x] Compare the [full process tree](#full-desktop-and-worker-2026-12-27) with the same synthetic Rust worker.
  Feed both UIs from the eight [meter mailboxes](../src/metering.rs) at
  the same cadence. Verify active and idle frames and the single visible
  window. Report GPUI with its in-process worker, then the Rust parent,
  Blood child and their sum. Match process identities across the sample
  and check child teardown. Keep compositor CPU out of the client totals.
- [x] Repeat the worker test on hardware Vulkan. Check which process
  renders the mixer and sample its NVIDIA framebuffer memory.
- [x] Trace live Vulkan blocks in both mixers and compare the difference
  with the NVIDIA framebuffer readings.
- [x] Test smaller wgpu allocations in a private library. Compare steady
  device-local reservations with the startup peak and idle mixer pixels.
- [x] Compare hardware Sound Map opening costs with both configurations
  and check the mixer's CPU cost in separate uninstrumented trials.
- [x] [Profile the interval from layer creation to first buffer](#sound-map-device-reuse-2026-12-27).
  Compare independent and shared devices on NVIDIA, then check sharing
  with the stock graphics library. Check transparency and teardown.
- [x] [Reproduce and fix premature fallback](#slow-desktop-startup-2026-12-27)
  when the display socket fills before the first frame. Retain the
  handshake timeout and the stall guard for active and legacy readers.
- [x] [Remove repeated allocations during a drag](#sound-map-drag-labels-2026-12-27)
  while keeping app and output names current across inventory edits.
- [ ] If the original four-app timeout recurs, compare startup events
  and the primary's ownership diagnostics before attributing the cause.
- [x] Match spaced Sound Map drags and picker scrolls to presentation feedback in both
  clients. Reject lost or ambiguous samples. Keep the Vulkan return timestamp
  separate from the compositor timestamp.
- [x] Measure main-thread [resumptions after blocking](#virtual-presentation-and-main-thread-scheduling-2026-12-27)
  separately from preemption during active Orbit, idle Orbit and settled Minimal.
- [ ] Measure GPU utilization and physical input-to-display timing where
  supported. Rerun after each optimization and retain measured improvements.

### Virtual presentation and main-thread scheduling, 2026-12-27

These [private trials](../experiments/blood-console/README.md#wayland-presentation-and-scheduler-measurements)
ran on Fedora 44, Sway 1.11, one 1280 × 800 headless output, Pixman and
Mesa 26.3.2 software Vulkan. Releases used Rust 1.100.1 GPUI `81a94f24`
and Blood 0.0.25 `99afee85` with Plasma `285ed251`. The Blood benchmark
uses a single window and the stock SDK host. It runs without the parent
window, a real worker or the console's staged Linux wait change.

Each client received 20 virtual pointer requests 240 ms apart per round.
The second round reversed client order. Each timed request had one
successful Vulkan submission and a matching `wp_presentation` timestamp
before the next input. Values are milliseconds from issuing the request.

| Scene | Client | Inputs | Vulkan return median | Return p95 | Presentation median | Presentation p95 |
| --- | --- | ---: | ---: | ---: | ---: | ---: |
| Orbit drag | Rust GPUI | 40 | 47.10 | 84.72 | 47.76 | 86.00 |
| Orbit drag | Blood | 40 | 22.56 | 39.02 | 23.53 | 40.21 |
| Picker scroll | Rust GPUI | 40 | 25.42 | 43.72 | 26.18 | 45.10 |
| Picker scroll | Blood | 40 | 27.05 | 50.15 | 27.20 | 50.14 |

Sway presented six Blood and eight GPUI drag frames before the respective
Vulkan calls returned. All presentation feedback flags were zero. These virtual
timestamps establish neither hardware scanout nor physical input latency.
Other work shared the host. GPUI's drag round medians were 34.91 and 54.42 ms,
Blood's were 20.18 and 25.09 ms. These are measurements of the two UI
implementations under this load.

**Probe controls.** A separate run without presentation feedback reversed
the drag ranking at Vulkan return. The median was 24.58 ms for GPUI and
28.15 ms for Blood over 40 inputs each. It measured no presentation times.
A second control interleaved ten calls with feedback and ten without in
each trial. Over two rounds the respective Vulkan return medians were
33.61 and 37.12 ms for GPUI, 28.07 and 28.76 ms for Blood. The direction
of the difference changed between rounds for both clients. No consistent
per-request penalty emerged. Session load and shared setup costs remain
possible contributors. The drag results describe these runs and do not
establish a reliable latency advantage.

For picker scrolling, the order changed between rounds. GPUI's presentation
medians were 15.65 and 31.06 ms, Blood's were 32.45 and 26.37 ms. The
one-millisecond pooled difference is smaller than this variation. GPUI
used 44.0 ms of client CPU per submission and Blood used 66.5 ms. Both
clients showed the same 32-app inventory and returned to the top after
ten wheel steps down and ten back up. Scroll distances differ.

**Main thread.** A separate two-round run used Linux perf switch records.
The observer counted returns after a non-preempted switch-out during
each five-second sample. It reported returns after preemption separately.
A private pipe test counted all 12 intended wakeups. The observer kept
three preemptions out of that count. The main-thread measurements exclude
worker threads and cannot identify the cause of each resume.

| Scene | Client | Submissions/s | Resumes/s | After preemption/s | CPU ms/submission |
| --- | --- | ---: | ---: | ---: | ---: |
| Active Orbit | Rust GPUI | 17.9 | 92.99 | 36.3 | 262.18 |
| Active Orbit | Blood | 30.4 | 119.89 | 18.7 | 69.84 |
| Idle Orbit | Rust GPUI | 0 | 5.0 | 1.0 | — |
| Idle Orbit | Blood | 0 | 0.4 | 0 | — |
| Settled Minimal | Rust GPUI | 0 | 5.0 | 3.1 | — |
| Settled Minimal | Blood | 0 | 0.4 | 0 | — |

Each idle sample had 25 main-thread resumes in GPUI and two in Blood.
This is consistent with the [GPUI graph check](../app-gpui/src/sound_map.rs)
every 200 ms and the [Blood benchmark](../experiments/blood-console/compare/map.blood)
waiting up to two seconds. The full desktop overlay also services its
parent and a live feed has separate deadlines. In active Orbit, Blood
resumed more often per second while submitting more frames. Its main
thread resumed 3.94 times per submission versus 5.20 in GPUI. CPU time
includes all client threads and software rasterization.

### Private Sound Map measurements, 2026-12-27

The release comparison used one private Sway session, software Vulkan
(Mesa llvmpipe) and the same solid desktop. Two rounds of five seconds
per scene reversed client order. All 16 signal checkpoint values matched
exactly. CPU is client process time in logical cores, including software
rasterization. Memory is proportional set size (PSS).

| Scene | Client | Submissions/s | CPU cores | PSS MiB |
| --- | --- | ---: | ---: | ---: |
| Active Orbit | Rust GPUI | 19.6 | 5.11 | 181.58 |
| Active Orbit | Blood | 30.3 | 2.17 | 138.28 |
| Idle Orbit | Rust GPUI | 0 | <0.01 | 177.13 |
| Idle Orbit | Blood | 0 | <0.01 | 144.39 |
| Settled Minimal | Rust GPUI | 0 | <0.01 | 172.33 |
| Settled Minimal | Blood | 0 | <0.01 | 143.75 |
| Spaced drag | Rust GPUI | 4 | 1.00 | 175.27 |
| Spaced drag | Blood | 4 | 0.28 | 140.99 |

Each client submitted once per timed move in both rounds. Across 40
moves per client, virtual pointer request to Vulkan return took 34.44 ms
median and 70.37 ms p95 for GPUI, 5.81 ms median and 11.10 ms p95 for
Blood. The pointer moved every 240 ms over a still map. Faster motion
could coalesce several requests. Neither scanout nor audio latency was
measured. Other jobs shared the machine. These observations compare two
implementations with different visuals and scheduling on this renderer.

### Private mixer and picker measurements, 2026-12-27

Both release clients ran on a private 1280 × 800 Sway output using
Mesa software Vulkan. Two rounds reversed client order. The mixer
used four named apps and the same four fader gains. At ticks 1, 16,
45 and 90, all 192 smoothed peak, RMS and hold readings agreed to
0.01 dB. The designs use different rail lengths. GPUI draws a fixed
height mixer and Blood fills the available height.

The 32 playing apps appeared in the same order with the same routes
in both pickers. The test drove 10 wheel steps down and 10 back up at
240 ms intervals. Blood advanced 10 rows. GPUI scrolled 690 pixels.
Each returned to the top. Each submitted once per wheel input.

| Scene | Client | Submissions/s | CPU cores | PSS MiB |
| --- | --- | ---: | ---: | ---: |
| Active mixer | Rust GPUI | 29.7 | 1.08 | 165.08 |
| Active mixer | Blood | 30.4 | 2.38 | 133.65 |
| Idle mixer | Rust GPUI | 0.0 | <0.01 | 161.24 |
| Idle mixer | Blood | 0.0 | <0.01 | 129.26 |
| Picker scroll | Rust GPUI | 4.0 | 0.19 | 176.97 |
| Picker scroll | Blood | 4.0 | 0.28 | 135.65 |

Across 40 wheel inputs per client, median and p95 times to Vulkan
submission were 12.62 and 16.97 ms for GPUI and 6.92 and 11.98 ms for Blood.
These results include the clients' own scroll behavior. They do not
establish input-to-display latency.

**Where the CPU time went.** A separate eight-trial run with
`--threads --scenes mixer-active picker-scroll` matched all thread
IDs and start times across each sample. Times here are accumulated
thread CPU milliseconds per successful submission. Multiple threads
can run at once, so these figures do not measure elapsed frame time.

| Scene | Client | Main | llvmpipe workers | Other |
| --- | --- | ---: | ---: | ---: |
| Active mixer | Rust GPUI | 1.819 | 28.473 | 0.986 |
| Active mixer | Blood | 0.550 | 74.977 | 0.833 |
| Picker scroll | Rust GPUI | 9.330 | 32.851 | 2.255 |
| Picker scroll | Blood | 0.537 | 66.518 | 0.609 |

Blood used less main-thread time in these two workloads. The additional
software rendering time more than offset the difference. The main
thread can run driver code. Neither this breakdown nor the Sound Map
result establishes hardware GPU cost or a general language ranking.

### Mixer background and meter cost, 2026-12-27

The [mixer](../experiments/blood-console/console/view.blood) originally
painted the background under four opaque strips on every redraw. It now
paints the header, footer, outer margins and gaps between the strips.
The backgrounds overlap each strip edge by one logical point to cover
fractional widths. The local output view retains its full background.
Faders, meter strokes, marker positions and smoothing are unchanged.

Two five-second samples per case on each revision, with the second
round in reverse order, used the same Plasma package, Blood compiler
and private 1280 × 800 Sway desktop. Values are **summed llvmpipe
worker CPU milliseconds per successful Vulkan submission**.

| Rendering case | Before | After |
| --- | ---: | ---: |
| Moving meters | 75.983 | 54.326 |
| Redraw at fixed tick 45 | 76.232 | 53.481 |
| Omit only meter strokes in a diagnostic build | 70.958 | 48.924 |

The meter strokes accounted for about 5 ms per submission in this test.
Avoiding the hidden fill saved 21.657 ms (28.5%) in the active case.
Total client CPU fell from 77.02 to 55.50 ms per submission, with 302
submissions on each revision. The main thread used 0.500 and 0.520 ms
respectively. All 192 reference readings matched across the 12 runs.
The fixed-value screenshots were byte-identical. The diagnostic screenshots
also matched across revisions and differed from the full mixer only in
the 12 meter regions. These costs are specific to software rendering.
The experiment did not measure hardware GPU time or battery life.

The previous and updated ordinary releases also produced identical
paused mixer pixels in private Xvfb at 660 × 470, 840 × 548, 1001 × 617,
1002 × 618 and 1280 × 800, in both themes. A separate 1,000-update
headless run measured 90.657 µs per mixer update with zero heap
allocations. This excludes drawing to a real window.

**Fresh paired run.** The same optimized Blood probe ran against GPUI
on private Sway. Both mixers were idle for two five-second intervals
with zero submissions. The active samples gave the following results.

| Client | Submissions/s | Client CPU cores | CPU ms/submission | Main ms/submission | llvmpipe ms/submission | PSS MiB |
| --- | ---: | ---: | ---: | ---: | ---: | ---: |
| Blood | 30.2 | 1.68 | 55.70 | 0.460 | 54.451 | 154.19 |
| Rust GPUI | 26.9 | 0.97 | 36.17 | 1.671 | 33.600 | 185.69 |

Blood used less main-thread time and memory. GPUI still used less total
CPU per submission with this renderer. Neither test included the cost
of a separate Rust controller feeding the Blood UI.

### Full desktop and worker, 2026-12-27

The [worker comparison](../experiments/blood-console/README.md#full-desktop-and-worker-comparison)
ran the same primary and synthetic Rust worker in both configurations.
GPUI displayed the mixer in the primary. For Blood, the primary fed
one child over the regular guarded bridge. The totals include both
processes and exclude Sway and the private desktop services. The mixer
used four assigned apps, two local outputs and the grouped Studio output.
Eight independent mailboxes carried synthetic sends and returns at 33 ms
intervals. The idle worker stayed connected without publishing samples.

Each renderer ran two rounds with reversed client order on private
1280 × 800 Sway. Each row combines two five-second active intervals
after warmup. The observer counted mixer buffers received by Sway.
The same two release binaries were used on both renderers.

| Renderer | Mixer with worker | Buffers | Buffers/s | CPU cores | CPU ms/buffer | PSS MiB | NVIDIA FB MB |
| --- | --- | ---: | ---: | ---: | ---: | ---: | ---: |
| NVIDIA 620.85.02 | Rust GPUI | 294 | 29.39 | 0.0680 | 2.313 | 142.97 | 58 |
| NVIDIA 620.85.02 | Blood | 301 | 30.09 | 0.0280 | 0.930 | 148.65 | 222 |
| Software Vulkan | Rust GPUI | 289 | 28.89 | 0.9326 | 32.284 | 166.36 | — |
| Software Vulkan | Blood | 301 | 30.09 | 1.5982 | 53.123 | 172.28 | — |

On NVIDIA, Blood used about 60% less CPU per buffer. Its Rust parent
accounted for 0.100 ms/buffer and 38.65 MiB PSS, and the child for
0.831 ms/buffer and 110.01 MiB. The combined PSS was 5.68 MiB above GPUI.
On software Vulkan, GPUI used less CPU. Mesa's llvmpipe threads alone
used 29.33 ms/buffer for GPUI and 51.84 for Blood. The Blood parent used
0.066 ms/buffer and 38.55 MiB, and the child 53.056 ms/buffer and
133.73 MiB. PSS totals use simultaneous samples before taking medians.

All eight idle intervals had **zero mixer buffer commits**. Linux CPU
ticks have 10 ms resolution here. Small idle differences are noisy.

| Renderer | Mixer with worker | Idle cores | Idle PSS MiB | Rust parent cores / MiB | Blood child cores / MiB |
| --- | --- | ---: | ---: | ---: | ---: |
| NVIDIA | Rust GPUI | 0.004 | 140.69 | — | — |
| NVIDIA | Blood | 0.006 | 145.65 | 0.004 / 38.05 | 0.002 / 107.60 |
| Software Vulkan | Rust GPUI | 0.002 | 162.29 | — | — |
| Software Vulkan | Blood | 0.004 | 170.48 | 0.003 / 38.71 | 0.001 / 131.77 |

The NVIDIA framebuffer readings stayed at 58 MB for GPUI and 222 MB for
the Blood child in all 20 samples per mixer, including idle. The driver
gave no separate row for the Rust parent. Keep these figures separate
from PSS. Utilization was unavailable in 38 of 40 samples. The remaining
two readings cannot establish GPU load or power. Scheduler wakeup counts
were unavailable with the host settings.

An interrupted pilot exposed disabled faders with the local-only fixture.
After adding the grouped Studio entry, all 16 accepted trials checked the
requested window owner, visible meter behavior, sample sequences, stable
process identities and teardown. Blood also had to show four enabled rails.
The NVIDIA presentation probe required the vendor modeset device. Headless
Sway logged a missing backend DRM descriptor with no DRM card exposed.
The mixer images and buffer checks passed. These trials measured a virtual
output and synthetic data. Physical scanout, listening and hardware routing
remain untested.

### Vulkan memory reservations, 2026-12-27

Four additional [instrumented trials](../experiments/blood-console/README.md#optional-nvidia-worker-comparison)
used the same release binaries and NVIDIA driver. Both active and idle
mixers had the following live allocations for the entire sample. The
timing tables above exclude these runs.

| Mixer | Device-local only, type 1 | Device-local and host-visible, type 5 | Total reserved | Driver FB |
| --- | ---: | ---: | ---: | ---: |
| Rust GPUI | 8 + 16 MiB | 4 MiB | 28 MiB | 58 MB |
| Blood | 128 MiB | 64 MiB | 192 MiB | 222 MB |

**Observed.** The [Vulkan layer](../experiments/blood-console/compare/allocations.inc)
recorded all ten successful allocations before the measurement intervals
and all ten frees after them, by process exit. No new blocks appeared
in the five-second intervals. The Rust parent of the Blood child created
no Vulkan device. The 164 MiB reservation difference matches the numeric
gap in NVIDIA's FB column. These are blocks reserved for suballocation.
The trace cannot distinguish used space from spare capacity within them
or measure the driver's internal costs.

**Source check.** GPUI's `gpui_renderer_wgpu` 0.3.0 selects
`MemoryHints::MemoryUsage` in `src/wgpu_context.rs`. Its pinned
`wgpu-hal` 31.0.1 starts at 8 MiB and 4 MiB. Both clients use
`gpu-allocator` 0.28.0, which doubles the next general block size up
to a limit and treats host-visible memory separately. The Blood
`wgpu-native` v29.0.1.1 release source uses `Default::default()` in
`src/conv.rs` for the device descriptor. Its locked `wgpu-types` 29.0.3
defaults to `Performance`, with 128 MiB and 64 MiB initial pools in
`wgpu-hal` 29.0.3. This agrees with the installed binary's allocations.

**Why blocks can persist at idle.** In `gpu-allocator` 0.28.0,
`src/vulkan/mod.rs:475–479` chooses the host size for any host-visible
memory type. Type 5 on this adapter is both host-visible and device-local.
The allocator keeps the last general block of each memory type available
for reuse even if all its suballocations have been freed
(`src/vulkan/mod.rs:666–680`). This explains how a 128 MiB type 1 block
and a 64 MiB type 5 block can stay reserved while the mixer draws nothing.
The trace cannot tell whether either block is empty or fully resident.

**Initial renderer resources.** Blood 0.0.24 SDK `41b020de` requests seven
buffers totaling 2,490,384 bytes plus a 2048 × 2048 R8 glyph atlas.
Together they account for 6,684,688 bytes (6.38 MiB) per renderer before
alignment, growth, uploads, swapchain and driver costs. This is a source
calculation from `pkg/ui/linux/wgpu_linux.c:46–52,687–707`,
`pkg/ui/linux/ui_linux.h:133` and the size assertions in `pkg/ui/mac/ui_types.h`.
The renderer can place these resources inside reserved blocks. Adding
the two figures would double-count memory.

### Smaller Vulkan pools, 2026-12-27

The installed C header's `WGPUDeviceExtras` exposes only a trace path.
The [trial build](../experiments/blood-console/README.md#testing-smaller-gpu-memory-pools)
made the hint selectable in one private library. The two configurations
used the same renderer, GPUI and Blood binaries in a private 1280 × 800
Sway session on NVIDIA 620.85.02. The host library and SDK were unchanged.

| Mixer | Peak device-local MiB | Steady device-local MiB | Driver FB MB |
| --- | ---: | ---: | ---: |
| Blood, default | 192 | 192 | 222 |
| Blood, MemoryUsage | 20 | 16 | 46 |
| Rust GPUI | 28 | 28 | 58 |

All eight instrumented trials passed. The smaller pools used an 8 MiB
device-only block and two host-visible device-local blocks of 4 and 8 MiB.
The 4 MiB block was freed before the first sample. The other two remained
throughout each five-second interval. Counting every allocation as live
would overstate steady usage. The allocation trace and per-process NVIDIA
readings both showed the same reduction in active and idle runs. All
observed blocks were freed by exit. The idle Blood mixer pixels matched.

**Mixer CPU without the allocation layer.** Each row combines two
five-second active windows. The same Rust primary, eight synthetic
mailboxes and 33 ms clock ran in each case. CPU and PSS include the
Rust parent of the Blood mixer. The two GPUI runs are controls with
identical code. Both configurations reversed the client order on the
second round.

| Client | Buffers/s | CPU cores | CPU ms/buffer | PSS MiB | Active FB MB |
| --- | ---: | ---: | ---: | ---: | ---: |
| Blood, default | 30.09 | 0.028 | 0.930 | 148.53 | 222 |
| Blood, MemoryUsage | 30.09 | 0.024 | 0.797 | 148.09 | 46 |
| Rust GPUI, default comparison | 29.70 | 0.062 | 2.088 | 143.05 | 58 |
| Rust GPUI, MemoryUsage comparison | 27.30 | 0.048 | 1.758 | 142.41 | 58 |

The smaller pools preserved the Blood cadence and CPU advantage in this
sample. The unchanged GPUI control varied too. With 10 ms CPU ticks and
short runs, the 0.133 ms change in Blood alone cannot establish a CPU
speedup from the hint. All eight idle intervals had zero buffer commits.
The default Blood child reported 222 MB in nine idle samples and 76 MB
in one. One parent thread also changed between snapshots in that trial.
The cause is unknown. CPU totals use whole processes, independent of
the supplemental per-thread breakdown. MemoryUsage held at 46 MB for
all ten idle samples. The two untraced idle mixer images matched exactly.

An earlier MemoryUsage run stopped on the fifth launch. The primary never
confirmed the requested Blood console within six seconds. The trial
library had logged the correct hint. No cause was established. The partial
run was excluded. The sampler now logs the private processes and their
surface counts during a slow start. A fresh two-round run passed without
changing either executable, the library, the readiness deadline or the
fallback checks. Keep the startup failure open until it is explained.

**Readiness follow-up.** The sampler now records mixer creation, first
buffer and observation of the primary's ready message relative to spawning
the primary. A separate two-round run used the failed trial's binaries,
driver and MemoryUsage library. All eight launches passed, including the
fifth launch (Blood active, ready observed after 780.29 ms). Each idle
measurement had zero buffers. The original failure did not recur. These
are whole desktop starts with fresh homes and synthetic data. The primary
still has six seconds to confirm ownership. The sampler checks the log
every 20 ms, so the last column includes observation delay.

| Client, four launches each | Creation median ms | First buffer median ms | Observed ready median (range) ms |
| --- | ---: | ---: | ---: |
| Blood with Rust primary | 39.57 | 647.54 | 767.69 (651.78–867.89) |
| Rust GPUI | 216.96 | 682.08 | 722.81 (585.92–887.56) |

**Sound Map.** Each configuration also ran six openings and dismissals
per client with synthetic levels. Every opening created a fresh Orbit
layer and continued drawing after the fade. All closes destroyed the
layer and restored the original mixer. The table shows the FB readings
while Orbit was visible and after mixer drawing resumed, and medians for
the five subsequent openings in each process. Each FB reading was constant
across all six cycles. Open time runs from the virtual pointer release
request to the first layer buffer, which may still be transparent.

| Client | Map open MB | Restored MB | To layer creation ms | Creation to buffer ms | Total open ms |
| --- | ---: | ---: | ---: | ---: | ---: |
| Blood, default | 436 | 222 | 2.31 | 106.33 | 108.64 |
| Blood, MemoryUsage | 84 | 46 | 2.31 | 104.84 | 107.79 |
| Rust GPUI, default comparison | 76 | 58 | 0.83 | 32.47 | 32.75 |
| Rust GPUI, MemoryUsage comparison | 76 | 58 | 0.55 | 29.67 | 31.26 |

The two GPUI runs use its existing renderer. Only Blood selects a hint.
Medians of the parts need not sum to the median total. Changing the hint
cut the open map's reported FB usage by 352 MB. The opening delay remained
concentrated after layer creation. The private library acknowledged one
device descriptor at mixer startup and one per opening. For each of six
cycles per setting, subtracting the restored mixer reading from the open
map reading gives 214 MB extra with the default and 38 MB extra with
MemoryUsage. These are differences in per-process driver readings.
The Vulkan trace covered the mixer only.

After each close the file descriptor counts held at 51 for
Blood and 73 for GPUI. In the two saved Blood Orbit images, only 33 pixels
differed, all within the third strip's moving meter area. This comparison
does not establish long-term memory stability or physical input latency.

### Sound Map drag labels, 2026-12-27

The [headless test](../experiments/blood-console/bench.blood) alternates
between Speakers and Headset. Each move updates a captured drag, advances
the simulated audio clock and lays out the scene. Formatting “Release
to move …” on every redraw cost 2,000 Blood heap allocations and 128,000
bytes over 1,000 measured moves in each layout. A temporary constant
footer eliminated those allocations in both layouts.

LinX now [formats a destination once](../experiments/blood-console/console/map_motion.blood)
when first visited during a grab. An inventory refresh recalculates the
current hint even with a stationary pointer. Cancel and release discard
the text. Hit testing and routing still resolve live identities at release.

| Layout | Before µs/move | After µs/move | After allocations per 1,000 moves |
| --- | ---: | ---: | ---: |
| Orbit | 74.815 | 75.716 | 0 |
| Minimal | 65.347 | 65.538 | 0 |

These single runs on Blood 0.0.24 used the same Plasma package
(`285ed251`). The improvement measured here is allocation count.
The small timing differences do not establish a speed change. The
20-move warmup covers both destinations. New names, first visits,
native rendering and the optional speech adapter are outside the sample.

On private Sway, Firefox was dragged to Speakers with the existing Blood
console (`33d295a1`) and the temporary release (`803c6be3`). All pixels
in the 1280 × 48 footer matched between builds in both layouts. A separate
test renamed and reordered a captured app with the pointer stationary,
checked the updated hint and released the original app by its stable ID.

### Slow desktop startup, 2026-12-27

**Reproduction.** With 16 synthetic apps and the same Blood executable,
the [private KWin test](../experiments/blood-console/check-primary.py)
delayed the child's exec by 2.6 seconds. The original Rust primary fell
back to GPUI before Blood could present. The updated primary kept the
Blood child, observed its first frame and restored the same window on
Show. All 19 cases passed, including the unresponsive-client fallback.

**Why inventory size matters.** The [bridge](../app-core/src/link/map/guarded/client.rs)
sends a complete snapshot every 33 ms. The child first reads that socket
after renderer setup. On this host a private datagram pair accepted 93
one-page packets (728 bytes each), 49 four-page packets (2,264 bytes each)
or six full packets (32,984 bytes each) before it would block. In the
four-page case, 48 intervals plus the 500 ms stall guard allow about
2.1 seconds before disconnection. This estimate depends on the kernel's
queue size and scheduling.

**Change.** The first frame now uses the original four-second activation
deadline. The first HELLO starts the 500 ms display guard. Duplicate
HELLOs cannot refresh it. Legacy readers still use that guard from launch.
The six-second benchmark limit is unchanged. A timeout now records the
selected UI, readiness, first presentation and native window count.

**Normal launches.** Eight full desktop trials passed on NVIDIA with
the same Blood release and private MemoryUsage library. Four Blood starts
had a median first buffer at 456.74 ms and observed readiness at 544.10 ms
(542.66–843.68 ms). GPUI medians were 500.04 and 533.67 ms. No idle
interval had a buffer commit. Only one of 40 GPU utilization samples
had a numeric reading. A separate interrupted run stopped after three
trials and was excluded. The earlier six-second timeout involved a
smaller four-app inventory. Its cause remains unproven.

### Sound Map device reuse, 2026-12-27

The [private probe](../experiments/blood-console/README.md#sound-map-device-reuse-and-first-frame-timing)
timed the regular offline console and its Wayland Orbit layer under
headless Sway at 1280 × 800 on NVIDIA 620.85.02. The unmodified host
shares a wgpu instance, then requests a device for each window. The
probe clocked one mixer and six overlays. The first opening was excluded
from these five warm phase medians. Calls include any time waiting for
their callbacks. This measures host time, including scheduling delays.

| Interval after layer creation | Median ms |
| --- | ---: |
| Initial configure and host work before renderer | 0.075 |
| Instance, enumeration and surface | 0.911 |
| Adapter request and wait | 1.448 |
| Limits, device request and wait | 69.822 |
| Queue, surface format and text | 6.064 |
| Shader module | 3.584 |
| Layouts | 0.135 |
| Six pipeline creation calls | 5.079 |
| Initial resources | 0.190 |
| Window and scene through entry to first draw | 0.775 |
| Swapchain setup | 4.396 |
| Frame preparation | 0.026 |
| Frame acquisition | 0.016 |
| Encoding | 1.152 |
| Submission through entry to present | 0.065 |
| Present entry to first buffer at Sway | 0.135 |

**Matched comparison.** Both releases used Blood 0.0.24, the same Plasma
sources and the private MemoryUsage library. Neither had phase timing.
Two rounds reversed client order. Each fresh process opened and dismissed
Orbit six times over the active mixer. First opens are listed separately.
Warm time is the median of the ten remaining openings per row. Close time
covers all twelve dismissals through destruction of the overlay surface.
The two GPUI controls use the same executable and show run-to-run variation.

| Client | First opens ms | Warm ms | Close ms | Map / restored FB MB |
| --- | --- | ---: | ---: | ---: |
| Blood, independent | 97.47, 104.25 | 88.81 | 216.36 | 84 / 46 |
| Blood, sharing | 24.71, 25.49 | 13.38 | 186.07 | 80 / 46 |
| GPUI during independent run | 30.97, 39.01 | 33.15 | 204.26 | 76 / 58 |
| GPUI during sharing run | 31.07, 31.34 | 29.45 | 198.69 | 76 / 58 |

Sharing cut the warm median by 75.44 ms (85%). The device request was the
largest interval in the independent profile. The change also reuses the
adapter, shader, layouts and pipelines, so the total saving includes all
of those. Each shared process requested one device for the mixer and
retained it for each fresh layer. The layer still has its own surface,
swapchain, alpha mode, buffers, images, atlas and text state. The first
and last post-close descriptor counts agreed in every run.

**Stock graphics library.** A separate run used the same sharing release
and the installed wgpu-native library. Twelve cycles per client passed.
Blood opened in 21.55 ms initially and 17.97 ms over eleven warm openings
(12.25–33.85 ms). FB was 240 MB open and 222 MB restored. The corresponding
GPUI figures were 33.36 ms, 50.80 ms and 76 / 58 MB. This run checks
compatibility independently of the private memory hint.

In these comparisons every layer kept drawing after the entrance fade,
closed and returned to the same mixer. A pixel check on eight saved frame
pairs found the underlying Link 4 Out heading visible at reduced contrast.
The same release also passed four openings per client on software Vulkan
with that check enabled on every Blood opening. In virtual KWin the Rust
primary passed all 18 desktop cases. Seven Map requests through the
private shortcut portal, tray and secondary launcher each had one new
sharing marker. The suite also exercised denied activation, return of
keyboard focus, loss of the companion and native fallback.
The moving meters and cables differ between captures. These measurements
end at Sway's first buffer, which can still be transparent. Physical
input-to-display timing, long-term stability and real audio remain open.
The host change stays local to an opt-in build.

### Private Sound Map reopening, 2026-12-27

Two rounds of eight cycles per client reversed the order on private
1280 × 800 Sway with Mesa software Vulkan. The four synthetic sends
and returns ran in the mixer. Each opening used the real mixer button
and each dismissal used an empty area of the map. The test observed
32 distinct overlay lifetimes. All kept drawing after the fade and
were destroyed before the next opening. Every original mixer resumed
drawing in the same Sway container. Each application exited cleanly.

| Median time in ms | Rust GPUI | Blood |
| --- | ---: | ---: |
| First opening in a process, 2 samples each | 320.43 | 73.78 |
| Subsequent opening, 14 samples each | 66.28 | 64.38 |
| Closing, 16 samples each | 217.99 | 192.85 |

Opening ends when the compositor receives the first layer commit with
a new buffer. It can still be transparent. Closing ends when Wayland
destroys the surface. Both begin at the pointer release request.
The two first opens took 306.90 and 333.96 ms for GPUI, 70.02 and
77.54 ms for Blood. Later opening times overlap. These samples do not
establish the speed of a visible transition on hardware.

After the eighth close, Blood PSS was 188.70 and 188.39 MiB across
the two runs. GPUI measured 210.57 and 184.16 MiB. The file descriptor
counts after each close stayed at 12 for Blood and 33 for GPUI.

A separate 20-cycle run per client used byte-identical executables.
Blood PSS rose from 176.74 MiB after the first close to 210.12 MiB
after the twentieth. Over the last ten closes, it ranged from 209.63
to 210.12 MiB. GPUI spanned 206.67 to 207.53 MiB over that same
interval. Both descriptor counts remained flat. PSS varies with shared
pages and other processes. The short run cannot rule out slow growth.

The initial screenshot showed the long Rust hint pushing the header
controls offscreen. The [Rust header](../app-gpui/src/sound_map.rs)
now wraps the hint and reserves space for Devices, Minimal view and
Close. The private test checks the Close glyph at this resolution.
The earlier map-only benchmark predates the layout change.

## M9 · Delivery and backend decision

- [x] Stage a private directory containing the native primary, Blood viewer
  and matching wgpu-native. Verify release startup without the SDK checkout,
  a second launch, Settings login round trips, hidden and headless startup,
  a missing viewer and the ordinary GPUI path in isolated KWin.
- [x] Switch the per-user menu and login entry with owner approval.
  Preserve background mode and the installed package. Verify the loaded
  login command and rehearse restoration of both entries in isolation.
- [ ] At the next normal desktop login, verify the background owner,
  first window handoff, saved assignments, defaults and shortcut.
- [x] Pin the [Blood and Plasma inputs](releasing.md#opt-in-blood-preview).
  Exercise the per-user installer, upgrade, settings preservation and rollback
  in a private home. Keep regular package feeds separate.
- [x] Publish the opt-in package as `linx-preview`. Confirm signed repository
  metadata, public files and independent package selection on all three managers.
- [ ] Before stable distribution, repeat the hardware checklist on the
  packaged build, including reconnection and an extended session.
- [ ] Use the results to decide whether to port the remaining Rust audio
  engine to Blood. If selected, track protocol, graph ownership, recovery
  and hardware validation independently before replacing the worker.

### Sound Map cables, 2026-12-28

**One app on Studio with a local default.** The native graph already
meters each Link sink. The old Rust sender cleared the activity mask and
withheld every send meter under a local default. Blood separately skipped
all four readings. The sender now checks the running app's observed
channel and displayed placement. Blood accepts active sends in Orbit
while leaving mixer selection alone. GPUI fallback also checks observed
channels. The routing policy and native taps are unchanged.

In private Sway, dragging only Spotify from Speakers to Link 2 produced
a one-app request for the right row. A synthetic peer acknowledged it
and kept Discord on Speakers. In 210 frames at 30 fps, the median speed
ratios on the app and Studio segments were 3.13× and 3.62× on quieter
accents and 1.52× and 1.54× on compressed accents. Both halos brightened
and faded. These are private display measurements with synthetic levels.

**Follow-up after desktop feedback.** In a private 3440 × 1440 Sway
session, the guarded window received synthetic snapshots for one running
app on Link 2. A peak rise from 0.22 to 0.31 with RMS rising from 0.07 to
0.11 previously thickened the line by only 0.126 points. The revised
client also responds to the size of the rise relative to the recent
channel level. A sustained reading no longer maintains the extra boost.
Halos and cable endpoints are unchanged.

Two seven-second captures used identical input sequences. For six
quieter accents, the ratio of median peak to median settled bright
pixel count in a fixed app lead sample rose from 1.20 to 4.68. The
Studio segment rose from 1.31 to 5.45. For six louder accents with a
smaller relative rise, the ratios went from 1.30 to 1.70 and 1.10 to
1.65. These are blue-channel counts above 150 in a private recording.
They measure visibility in this scene, not perceived intensity or latency.

The desktop still had `34745617` mapped when the owner reported nearly
constant speed. Opening Sound Map again reuses the same viewer. A fresh
viewer from the tray loads `c7791074` without restarting the audio owner.

For a separate motion check, subtract each location's minimum brightness
over the capture and track dot centers along the cubic. Compare median
speed over frames 1–5 after each accent with frames 10–14 at 30 fps.
Use the first five accents of each input to avoid the change of signal.
Values below are ratios of on-beat speed to speed between beats.

| Synthetic Link 2 input | App to Link, prior | App to Link, revised | Link to Studio, prior | Link to Studio, revised |
| --- | ---: | ---: | ---: | ---: |
| Quieter | 1.05× | 2.98× | 1.09× | 3.21× |
| Louder, compressed | 1.01× | 1.57× | 0.96× | 1.59× |

These are measurements of the rendered dots in two seven-second private
recordings. The response during actual music still needs a desktop check.

**Initial cable build.**

The GPUI map changes both bead speeds and the Link-to-Studio opacity.
App-to-Link opacity was fixed in both clients. Blood now varies stroke
width, dot size and brightness on both segments. Glow intensity and
travel speed still follow the same peak response. The monitor validates
each datagram once and measures motion from the elapsed time. It still
discards superseded packets, so transients between readings can be missed.

On private Sway at 3440 × 1440, a synthetic right-channel peak of 0.94
stayed fixed while RMS rose from 0.14 to 0.46. Averaged over five captures
per value, the number of pixels with green above 135 in fixed samples
of the app and Studio leads rose from 141 to 208 and 420 to 541. In the
previous build those samples stayed near 109 and 284. The second channel
stayed steady. A separate seven-second capture showed 11 and 6 pulses on
independently timed inputs. The process used zero measured CPU ticks
over three seconds with both apps stopped. A running app sending zeros
still animates. This measures the display client with synthetic readings.

In a separate headless comparison, each of the six orderings ran all
three release builds for 1,000 moves per layout after warmup. Median
Orbit time per move was 84.532 µs before and 84.533 µs after, within
run-to-run variation. A private variant using one halo layer per four
points of reach, clamped to 6–12 layers, took 81.065 µs. All three had
zero measured Blood heap allocations during the moves. This small
scene-construction saving alone doesn't justify changing the glows.
GPU cost and banding with fewer layers remain unmeasured. The timing
fixture uses the offline clock and excludes transport and presentation.

## Evidence and handoff

When work changes, update **Next up**, the status table and the relevant
checkboxes together. Mark untested code **Source ready**. Check a box
only after its stated verification passes. Record the date, source and
dependency versions, environment, outcome and any remaining gap below.

| Date | Scope | Evidence | Remaining gap |
| --- | --- | --- | --- |
| 2027-01-01 | M6/M9 · Blood 0.0.30 SDK `c28f0905`, Plasma UI 0.5.0 `6f64ae65`, Rust 1.100.1 | Fedora 44. The engine (`f2e0030c`) and window are byte for byte the 0.0.29 builds. The 0.0.30 compiler gave the same bytes from an empty cache with Plasma UI `7903ca8c`. 220,000 engine cases, 4,000 sessions and 20,000 pretend Studios matched Rust. 153 console tests passed with and without GPU reuse, as did seven meter tests, the private PipeWire, KWin, window and update checks, and Orca. | No Debian build, physical Studio test, install or publication. |
| 2026-12-31 | M6/M9 · Blood 0.0.29 SDK `e81cbcb1`, Plasma UI main `4fbe069e`, Rust 1.100.1 | 151 console tests passed on Fedora 44, with and without GPU reuse. Seven meter tests, 20 private PipeWire checks, 19 KWin checks, Settings and Orca passed. Japanese composition, commit, copy and Backspace passed in the picker with IBus Anthy on private KWin. Fractional scaling checked at 125%, 150% and 200%. | No Debian build, physical Studio test, hardware GPU run, install or publication. |
| 2026-12-30 | M4 · LinX script for Orca 50.3, private Xvfb, reader `a77c0d49` | All four faders announced one gain value without a percentage. Eleven adjustments, refocus at both bounds, mute, search and both Sound Map layouts passed. App volume percentages remained intact. | Requires the optional reader build and Orca script. Synthesizer commands checked, no audio captured. |
| 2026-12-30 | M6/M9 · Blood 0.0.28 SDK `c3b7430d`, Plasma UI 0.3.0 `dccb42dd`, Rust 1.100.1 | 151 console tests passed on Fedora 44 and Debian 13. Seven meter tests, private Xvfb Settings, Orca, Sway input and KWin desktop checks passed. Debian viewer requires glibc 2.38. | No physical Studio test, install or publication. |
| 2026-12-28 | M7/M9 · Approved viewer refresh, Blood 0.0.25 `7da9b11c`, Plasma `285ed251` | The installed viewer and the viewer reopened from the tray matched the tested binary. Verified the KWin identity, five private channels, menu and login commands. The same Rust `b38679fd` process kept the session. Both comparisons matched all 34 links, 21 nodes, one stream, 18 endpoints, four profiles, two defaults and eight saved file hashes. | No live fader movement or volume changes during the refresh. |
| 2026-12-28 | M7 · Fader drag, Blood 0.0.25 `18ab3cc2` → `7da9b11c`, Plasma `285ed251`, same Rust `b38679fd` | Private Sway at 788 × 568 used synthetic snapshots and receipts for eight pointer moves each on Speakers and Link Out. Previously, each confirmation changed 410 header pixels and 959 footer pixels, plus 1,103 in the local Studio shortcut region. The revised viewer changed zero pixels in those regions, with the same eight gain requests per layout. Mute was steady throughout. Check, lint, all 151 Blood tests and five private KWin cases passed. The regression test covers both themes, blocked competing actions and timeout feedback. | Controlled response timing. The live viewer has not yet been refreshed. |
| 2026-12-28 | M7/M9 · Owner confirmed individual Spotify pulses and approved daily use. LinX 0.1.13, Rust `b38679fd`, Blood 0.0.25 `18ab3cc2`, wgpu-native `be0d8270` | Verified all three installed hashes. Five private KWin cases passed on the persistent copy. The isolated launcher test restored the original entries and refused a changed login file. Desktop validation, menu lookup, KDE cache and the loaded background login command passed. The primary and viewer stayed open. All 36 links, 22 nodes, two streams, 18 endpoints, four profiles and both defaults matched before, immediately after and after settling. Of eight saved files only the login entry changed. | No logout, live fallback or public packaging test. The local copy is outside the packaged updater. |
| 2026-12-28 | M7 · Live local bundle restart, Rust 1.100.1 `b38679fd`, Blood 0.0.25 `18ab3cc2`, Plasma `285ed251`, wgpu-native v29.0.1.1 | Verified one primary, one viewer, five private channels, bundled graphics library, tray and KWin icon. All 34 prior links and 21 nodes matched after normalizing the three internal PID suffixes. One additional stream used two new links to the default output. Spotify, 18 endpoints, four profiles, both defaults and the final eight file hashes matched the backup. A transient WirePlumber rewrite preserved the parsed values. In a five-second uncontrolled sample, the primary used 0.8% of one core and 45.55 MiB PSS. The viewer used zero measured CPU ticks and 80.87 MiB PSS. | No live drag or playback test during the restart. Installed launchers unchanged. |
| 2026-12-28 | M7/M9 · Local default with an individual Link send, Rust 1.100.1 `b38679fd`, Blood 0.0.25 `daa7e9d8` (`18ab3cc2` with bundle RUNPATH), Plasma `285ed251` | Clean Blood check and lint, 150 tests passed. Rust passed 89 guarded core cases, 40 overlapping monitor cases and 8 GPUI tests. The private PipeWire integration test passed 20 checks and private KWin passed five bundle checks. The separate Sway test measured both segments after a one-app drop. | The device-free graph refuses physical Studio targets. Hardware playback still requires the updated Rust primary and viewer together. |
| 2026-12-28 | M9 · Private bundle, LinX 0.1.13, Rust 1.100.1 `b0a165ab`, Blood 0.0.25 `22392f21` after RUNPATH change, wgpu-native v29.0.1.1 `be0d8270` | Five release startup and fallback checks passed in a device-free KWin session. Seven Settings groups and six Rust single-instance and update tests passed. Four invalid command lines rejected. Staging refused an existing directory and preserved all hashes. | Private home, virtual KWin, simulated tray and portal. No host login, package upgrade or distribution test. |
| 2026-12-28 | M7 · Live viewer refresh, Rust `9446c81b`, Blood `34745617` → `c7791074` | KWin closed the old viewer and Open LinX launched the new one with five private channels. Same primary and service invocation. All 36 links, 22 nodes, 2 streams, 18 devices, 4 profiles, 2 defaults and 8 saved file hashes matched immediately before and after. Later one non-LinX stream disappeared along with its two links. All remaining links matched. | Real music and shortcut feedback pending. |
| 2026-12-28 | M7 · Guarded Link 2, Blood 0.0.25 `34745617` and `c7791074`, Plasma `285ed251` | 149 Blood tests passed, clean check and lint, release built. Private 210-frame captures verified both segments. Staged the new client for the next tray open. Running processes, all 34 links, defaults, profiles, devices, streams, nodes and saved files stayed unchanged. | The open window still had the prior build at staging time. Live visibility after reopening awaits feedback. |
| 2026-12-28 | M7 · Live cable build, Rust `9446c81b`, Blood `34745617`, KDE Wayland | Started from stopped after saving a fresh baseline. Verified one Rust primary, the new guarded window, five private channels, icon and tray. Both running snapshots matched the previous active session across all 34 links, 21 nodes, profiles, endpoints, streams, defaults and eight saved files. | Owner playback check pending. This was a fresh start, so tray reopen remains unverified on the live desktop. |
| 2026-12-28 | M7/M8 · [Cable pulse checks](#sound-map-cables-2026-12-28), Fedora 44, LinX 0.1.13 over `ee71079`, Blood 0.0.25 `34745617`, Plasma `285ed251` | 148 Blood tests passed. Console and comparison map check and lint clean. Release build passed the private PipeWire graph test. Private Sway and headless runs above. Benchmark builds `d15c7aa6`, `0faf7e50`, `ad0eec9a`, readings SHA-256 `2d7f30bb6748fc40722ed04d7c8aa8c7b7be3dbe9b890715ed9798c17ec7d7a1`. | Physical listening and presentation timing remain open. Local device routes have no send meter. |
| 2026-12-28 | M7 · Live guarded desktop, Rust 1.100.1 `9446c81b`, Blood 0.0.25 `dc3c576f`, Plasma `285ed251`, KDE Wayland | 58 focused Rust tests and the private PipeWire test with the Blood release client passed. Verified one Rust owner, a guarded child with five separate sockets, the connected tray and LinX icon. At startup and after settling, 34 links, 21 nodes, one stream, 18 endpoints, four profiles, both defaults and eight file hashes matched the pre-switch snapshot after normalizing three LinX PID suffixes. | Live controls enabled for the owner. No automated hardware writes or listening test. Installed launch behavior unchanged. |
| 2026-12-28 | M7 · [Window icons](../experiments/blood-console/README.md#mixer-controls), Blood 0.0.25 `dc3c576f`, host `62e5dc4d` | The monitor's hidden desktop entry maps `io.github.linx.monitor` to the installed LinX icon. Private KWin reported `io.github.linx` as the icon for the monitor, two reopens and the guarded console. All seven private Settings checks passed. Xvfb confirmed both window classes and the unchanged synthetic fixture class. | Open windows can retain the previous generic icon until reopened. X11 checks covered the class, not a specific taskbar's rendering. |
| 2026-12-28 | M7 · Live launch from stopped, Rust Studio `6d96c0f9`, Blood `072f4c4d` | Confirmed one Rust owner and its read-only child. Studio took over the BEACN profile. The playback output stayed local and the default input changed to LinX Link In. All eight saved file hashes matched the stopped baseline. Startup and settled snapshots matched. Both defaults, device levels and mutes, profiles and 32 internal links matched the previous running session after normalizing LinX process suffixes. | No playback streams at startup. Desktop tray reopen, music and silence checks remain open. |
| 2026-12-27 | M7 · Read-only viewer recovery, Rust Studio `6d96c0f9`, Blood 0.0.25 `072f4c4d` | 15 core monitor and tray tests, a separate private Xvfb transport test, two Settings socket tests, 19 primary checks and seven private KWin Settings checks passed. Two close and reopen cycles kept one primary. The tray entry disappeared with a viewer running. Settings writes stayed disabled. The monitor-only release build passed. | The previous live sender lacked this action. Switching senders requires one attended restart. |
| 2026-12-27 | M7 · Private 3440 × 1440 Wayland playback display, Blood `072f4c4d` | With synthetic inputs the local speaker halo held steady. Everything pulsed with running apps and settled when they stopped. A right-only peak brightened Link 1 and the glow returned to baseline after silence. Removing return readings changed all four groups and no pixels outside the return strip. The Rust fixture checked individual stereo values and independent expiry across all eight pairs. | Real playback, physical return signals and listening remain unverified. |
| 2026-12-27 | M7 · Live read-only Settings trial, Rust Studio `bb3647ed`, Blood 0.0.25 `072f4c4d`, Plasma `285ed251` | Verified one Rust sender, its connection, the read-only child and the settings descriptor. Startup and settled snapshots matched all 34 links, 21 nodes, one stream, 18 endpoints, four profiles, defaults and eight file hashes after normalizing only the three LinX process suffixes. The viewer used 100.0 MiB PSS and 1.2% of one core over five seconds of uncontrolled activity. | Visual confirmation of switch states, fades and listening feedback remain open. Settings writes and routing remain disabled in the viewer. |
| 2026-12-27 | M7 · [Settings and fades](../experiments/blood-console/README.md#desktop-settings), Blood 0.0.25 `072f4c4d`, Rust monitor `bb3647ed`, Plasma `285ed251` | 144 Blood tests, three focused Rust tests, 19 private primary checks, six [private Settings checks](../experiments/blood-console/README.md#private-settings-test) and the isolated PipeWire case passed. Private KWin verified the read-only restrictions, Connect on launch, the background dependency, temporary login file, both automatic check modes, offline manual failure, dismissal and Quit. The release viewer captured all three transitions on private Wayland. On Xvfb with a fixed synthetic feed, Settings presented 15 frames opening and 13 closing. It submitted zero frames in five settled seconds (one CPU tick). Sound output and Applications each submitted zero frames in two settled seconds. | The comparison screenshot confirms matching live window bounds on the preceding build. The revised panel still needs attended review. No live settings writes, release lookup, installation or restart of the user's session during this test. |
| 2026-12-27 | M7 · Live read-only placement and glow trial, Rust Studio `9ac9a92d`, Blood 0.0.25 `2287e10c`, Plasma `285ed251` | The sender connected to the verified monitor-only child. Both startup and settled snapshots matched the pre-restart state for all 38 links, 23 nodes, three streams, 18 endpoints, four profiles, defaults and eight file hashes. Only the three LinX node name suffixes containing the sender PID were normalized. The viewer used 64.8 MiB PSS and 0.4% of one CPU core over five seconds. | Activity was uncontrolled. The new ID had no saved geometry at the time of the check. Desktop dimensions, glows and listening still need confirmation. Routing controls remained disabled. |
| 2026-12-27 | M7 · [Monitor placement](../experiments/blood-console/README.md#mixer-controls) and [Orbit glows](../experiments/blood-console/README.md#cable-motion), Blood 0.0.25 `2287e10c`, Plasma `285ed251`, Linux host `d36d7b26` | The desktop screenshot showed 840 × 576 for the viewer and 788 × 568 for Rust. Saved placements matched both sizes. A simulated restore by the old ID on private 3440 × 1440 KWin reproduced the larger size. The new viewer opened at 788 × 568 and resized to 738 × 534 on Wayland and XWayland. Private GPU captures showed Link and Studio halos rising and falling with synthetic peaks. Slow software rendering retained static highlights. All 139 Blood tests and 19 private desktop cases passed, the latter on a standalone rerun after a combined job was interrupted. | No host placement settings changed. Live placement and listening remain unverified. The colored glow approximates the Rust shadow. The headless benchmark measured 134.921 µs per Orbit move with zero Blood heap allocations over 1,000 moves. This excludes rasterization. |
| 2026-12-27 | M7 · Live read-only frame and cable trial, Rust Studio `9ac9a92d`, Blood 0.0.25 `5bb13c46`, Plasma `285ed251` | Verified the sender and monitor-only child. One extra playback stream from outside the pair added two links at startup and disappeared by the settled check. All 38 links and 23 nodes then matched after normalizing only the three LinX owner PID suffixes. All three streams, 18 endpoints, four profiles, defaults and eight file hashes matched. The viewer used 70.0 MiB PSS and accrued zero CPU ticks in a five-second sample. | Activity was uncontrolled. Desktop appearance, cable motion with music and listening quality still need owner feedback. No live control trial. |
| 2026-12-27 | M7 · Frame and [drag cables](../experiments/blood-console/README.md#drag-motion-in-the-current-source), Blood 0.0.25 `5bb13c46`, Plasma `285ed251`, Linux host `73c10f80` | Private Sway at 3440 × 1440 confirmed the 788 × 568 mixer, four transparent corners, border and a cable from the moving app to Speakers. KWin confirmed move, resize, minimize, restore and close on Wayland and XWayland. All 136 Blood tests passed with activation enabled, with and without device reuse. All 19 private primary cases passed. The isolated PipeWire run was interrupted and passed in full on a foreground rerun. | Live viewer remained on `8c7e7c61`. The synthetic drag recording does not measure playback latency. |
| 2026-12-27 | M7 · Revised live read-only trial, Rust Studio `9ac9a92d`, Blood 0.0.25 `8c7e7c61`, Plasma `285ed251` | Verified the monitor-only build and running child. The owner connected. At startup and again after settling, 36 links and 22 nodes matched after normalizing the owner PID suffix on the three internal nodes named in `native/link_bus.c`. Both streams, 18 endpoints, four profiles, defaults and eight file hashes matched the immediate pre-restart snapshot. A five-second sample measured 0.2% of one core and 66.6 MiB PSS for the viewer alone. | Uncontrolled sample. No claim of idle performance, listening quality or live routing control. |
| 2026-12-27 | M7 · [Window controls](../experiments/blood-console/README.md#mixer-controls), Blood 0.0.25 `8c7e7c61`, Plasma `285ed251`, Linux host `fc422591` | Clean check and lint. All 135 tests passed in each of three configurations (stock activation, staged activation, staged activation with device reuse). Private KWin on Wayland and XWayland minimized, restored the same viewer, moved the window, resized from 840 × 548 to 790 × 514 and closed via ×. The isolated graph test passed including narrow picker close. The guarded primary reopened a new companion via second launch and tray while retaining the same Rust owner. | Private synthetic data. The read-only live trial launches its viewer only once. Live review of these controls is pending. |
| 2026-12-27 | M7 · Desktop and Sound Map revision, Blood 0.0.25 `cb2d800b`, Plasma `285ed251` | Console and benchmark check and lint clean, 133 Blood tests passed. Private Xvfb exercised both output modes, settings, and app and Everything drags. The isolated PipeWire graph passed guarded moves, reorder, cancellations, Undo and read-only suppression. Sway at 3440 × 1440 showed the synthetic mixer through the overlay while dragging. The private Orca suite passed with the known extra percentage. | No update to the running monitor, physical routing, listening or new performance comparison. |
| 2026-12-27 | M7 · Live read-only startup on KDE Wayland, Rust Studio `cfc47583`, Blood 0.0.25 `e5674031` | One Rust owner and a monitor-only child. Both initial and settled snapshots matched the baseline for persistence, profiles, defaults, volume and mute settings, streams and links. Only the process suffixes on three LinX internal node names were normalized for the graph comparison. | Owner feedback on the display and sound, post-trial restoration and separate routing tests remain open. |
| 2026-12-27 | M8 · [Virtual presentation and scheduling](#virtual-presentation-and-main-thread-scheduling-2026-12-27), Blood 0.0.25, Plasma `285ed251`, Rust 1.100.1 | 38 comparison tests passed. 28 private trials included 160 fully matched input and presentation pairs, 160 inputs in two controls and 12 scheduler trials. Both clients presented zero frames in idle samples. | Submission timing varied between sessions. Virtual output only. No physical latency or live audio measurement. |
| 2026-12-27 | M6 · Blood 0.0.25, SDK `427981f4`, Plasma `285ed251`, Rust 1.100.1 | Clean check and lint. 127/127 tests each with activation off, on and on with GPU reuse. 74 release inputs matched. Meter 7/7, comparison 33/33, default Rust 154/154. Private KWin 19/19 with each GPU configuration, graph 20/20, activation, Cage, IME and all three Sway fixtures passed. | Private displays and silent streams only. M7 remains open. |
| 2026-12-27 | M4 · Blood 0.0.25, AT-SPI inputs `30a67fe7`, reader `1f48f381`, Orca 50.3 | Five private checks passed, including native sliders with the correct dB range and 11 spoken adjustments, both map layouts and teardown. | Orca still adds an incorrect percentage on focus. |
| 2026-12-27 | M8 · Blood 0.0.25, console `e5674031` | The Linux host capped idle waits at two seconds. With the staged fix the paused offline mixer had zero timeouts, zero frame submissions and zero process CPU ns over ten seconds each on Xvfb and Sway. Both resumed at 31 frames in the next measured second. | A live monitor has feed deadlines. These measurements cover the offline mixer only. |
| 2026-12-27 | M6/M7 · Local release preparation, Plasma `285ed251`, Blood 0.0.24, Rust 1.100.1 | Final suite 126/126, comparison tests 33/33. All 19 private KWin cases passed with the default Blood trial `0adac5b5` and again with GPU sharing `39488353` using Rust test primary `00d47f54`. Verified 74 package and workspace inputs. Built Rust Studio `cfc47583` with `blood-monitor`, no control or benchmark features. Verified Cargo metadata and CLI help. | The KWin primary used a synthetic worker. The local Rust Studio release has not opened the hardware. GPU sharing remains opt-in. |
| 2026-12-27 | M4 · [Native sliders](../experiments/blood-console/README.md#private-orca-test), Blood 0.0.24, Plasma `285ed251`, AT-SPI inputs `66a2468f`, reader `989b6b91`, Orca 50.3 | Correct name, slider role, range, numeric dB and formatted text on private Xvfb. Eleven keyboard adjustments produced the expected synthesis commands. Both map layouts, mute, picker and teardown passed. | Extra percentage when focusing sliders. No speech or input on the owner's desktop. |
| 2026-12-27 | M8 · [Drag labels](#sound-map-drag-labels-2026-12-27), same Plasma, desktop `803c6be3` | Zero Blood heap allocations over 1,000 warmed moves per layout. Both footer images matched. 126 tests, 19 KWin cases and map and benchmark check and lint passed. | First visits and refreshes can still allocate. |
| 2026-12-27 | M4 · [Private Orca](../experiments/blood-console/README.md#private-orca-test), Blood 0.0.24, Plasma `285ed251`, AT-SPI `a3f79783`, reader `13de6f29`, desktop `d4ab9c93` | Check and lint clean. 126 console tests and 19 private KWin cases passed. On Xvfb the synthesis log confirmed immediate fader refocus, mute, search and seven keyboard announcements per layout, including move and undo. Clean window and application teardown. | Test-only X11 bridge. Faders still reported as buttons. Speech commands do not establish audibility. |
| 2026-12-27 | M8 · [Delayed startup](#slow-desktop-startup-2026-12-27), Rust 1.100.1, GPUI tests `1ae7ae4b` → `00d47f54`, new harness `81a94f24`, Blood `33d295a1` | 42 focused core tests passed, three ignored. Six GPUI tests, 19 KWin cases and eight NVIDIA trials passed. Report SHA-256 `11efa75cea5129faa743ef1d1f31191347cd2a2f7403066414334efa144db73c`. | No attribution of the earlier four-app timeout. |
| 2026-12-27 | M8 · [Desktop readiness](#smaller-vulkan-pools-2026-12-27), GPUI `c4540e37`, Blood `33d295a1`, NVIDIA 620.85.02, library `40885cef` | 8/8 launches, original deadline. Report SHA-256 `e253e9d6c2d373441106f807b4381ddc2f4ae528c3a54ce3336d6ae8766bc1a8`. | The earlier timeout remains unexplained. |
| 2026-12-27 | M8 · [Orbit timing and device reuse](#sound-map-device-reuse-2026-12-27), Fedora 44 over `ee71079`, GPUI `c4540e37`, Blood 0.0.24 `e480e909`, SDK `41b020de`. Phase probe `13bc7441` on Plasma `ea99bd69`. Matched `33d295a1` / `4d4e52c0` on Plasma `172c4414`. | 84 NVIDIA and eight software Vulkan cycles across both clients. Report SHA-256 prefixes for phase, control, reuse, stock reuse and software are `e75d62b0`, `ce0cbcb7`, `d52e08b4`, `936bb416` and `2428779f`. KWin 18/18 with test binary `1ae7ae4b`. Clean Blood check and lint, 124/124 console tests, 33 comparison tests, five invalid combinations refused, C ownership fixture passed under Clang ASan and UBSan. | Private staged host only. Keep the installed SDK, library and default renderer unchanged. |
| 2026-12-27 | M8 · [Untraced memory comparison](#smaller-vulkan-pools-2026-12-27), same binaries as the allocation trial | 16 completed trials, 26 sampler tests and seven invalid setup refusals passed. Verified raw CPU ticks, cadence, PSS and FB samples. Timing JSON SHA-256 default `a8c55d79baf42c4cd75d07aa26be427669d5e78a9faaa6a2f578da147fe29359`, memory `4c03882b01089c3cb6644bc6b40521b5bacf4d67ec992faf95a24fd923015a0d`. Combined report `b3941b8c381689eff8b7ea85c969bad2b083056a6bd20e2ba7ad9c1f3a3ec03a`. | One incomplete earlier run failed readiness. One idle FB outlier in a completed trial. No live audio or scanout. |
| 2026-12-27 | M8 · [Smaller Vulkan pools](#smaller-vulkan-pools-2026-12-27), same GPUI `c4540e37` and Blood `33d295a1` releases, Rust 1.100.1 private wgpu-native `6aed5095`, library SHA-256 `40885cef8218d0cecb48dc7f601ba9006305c0105e6706d3facfe10d28e90c47` | Eight allocation trials and 24 Orbit cycles passed. Recomputed lifetimes, window timing and GPU samples. Allocation JSON SHA-256 default `f8e16bc72b18aa01a31105cddd56b390dc47586fa2080e991310df53d6cfef45`, memory `f78b07e2164d510cc1a3269c080b3c9c480a75555a26474816c713582641d47e`. Orbit default `947be18eafcccc7dab50fe39579db19ff743b90692c44a5b078b4a39fa8290ef`, memory `6ac389cea1b5831c7453a57c08f8c4adfb7e151741d66965ff083527e616de03`. | Isolated comparison only. The installed C API does not expose this setting. No change to the default renderer. |
| 2026-12-27 | M8 · [Vulkan reservations](#vulkan-memory-reservations-2026-12-27), same binaries and driver as the full desktop comparison. `libwgpu_native.so` SHA-256 `be0d8270dd9d78e1039eeb413ee21be8a89776a752e56d6b0f57eefbbc2d749c` | Four isolated worker trials passed. Recomputed live device-local bytes and checked all ten block lifetimes. JSON SHA-256 `4027829e024a372db822fae7827a98ddd8a58609c9be3af218f156839ab217b2`. 19 sampler tests passed. Separate private software Vulkan probes saw five successful presentations and five allocations with matching frees. | Block reservations only. No smaller-pool trial or timing claim from the instrumented runs. |
| 2026-12-27 | M8 · [Full desktop and worker](#full-desktop-and-worker-2026-12-27), Fedora 44 over `ee71079`, Rust 1.100.1 GPUI `c4540e37`, Blood 0.0.24 `e480e909`, Plasma package `eb3bda7b`, Blood release `33d295a1` | Eight software and eight NVIDIA trials passed. Recomputed CPU, PSS and cadence and checked NVIDIA samples. JSON SHA-256 software `baa12bd53c5bc8491a5ff8a79464dd936c8afc2818ae4ba7fc71daa5397affe9`, NVIDIA `57c525fdb08076192fb7de7c18966d80cefe03838f680b634afae0671f02cfc2`. Clean Blood check and lint, 11 Rust release tests, four metering tests, 18 sampler tests and eight invalid CLI refusals passed. | Private headless Sway, one NVIDIA driver, synthetic input. GPU allocation sources, utilization, wakeups and physical display latency remain open. |
| 2026-12-27 | M8 · [Mixer overdraw](#mixer-background-and-meter-cost-2026-12-27), Fedora 44 over `ee71079`, Blood 0.0.24 `e480e909`, Plasma `d61bc4a0`, probes `34a4785d` → `0e7159bc`, GPUI `a75a2267` | 12 profile runs, eight paired runs, 124 Blood tests, 11 sampler tests and six invalid setup refusals passed. Check and lint clean. Recalculated thread CPU, submission counts and trace equality. JSON SHA-256 before `72dfb5846098d29308bb0e16d5a4d841dfe5af3a566c528b8c937d19c18679a4`, after `11b20c907ce169daaa5e11e42e99ee925c4f11807f9bedf4aeef6735ea1dd3dc`, paired `f933b071aa1e7755625c932efb2a68bb21b0c172b73f1745cb090defecac12b2`. All ten Xvfb comparisons passed on ordinary releases `a0b52984` → `33d295a1`. | Synthetic, software-rendered clients. Physical GPU cost and whole-process measurements remain open. |
| 2026-12-27 | M8 · [Extended reopening check](#private-sound-map-reopening-2026-12-27), Plasma `5dd52045`, same GPUI and Blood executable hashes as the two-round comparison | All 40 additional cycles passed. Rechecked the event times, warm reopen medians, memory and descriptor counts. JSON SHA-256 `2c2ced9cda14f5aa06326a2e312dd4ab7c54ca5564b0fd92ba3c1b9f9ae8439a`. | One process per client, 40 seconds each. No long-duration stability claim. |
| 2026-12-27 | M8 · [Sound Map reopening](#private-sound-map-reopening-2026-12-27), Fedora 44 over `ee71079`, GPUI `a75a2267`, Blood 0.0.24 `e480e909`, Plasma `f05cf6cf`, temporary release `012f6726` | All 32 cycles passed. Recalculated input spacing, opening and closing medians, CPU and resource samples from JSON SHA-256 `58ad044e0d9dbf8ecbecf9c4ef7eca974f2d6b456a4f396a735b45cac59abf64`. Blood check and lint clean. Ten focused Rust release tests and eight sampler tests passed. | Isolated compositor and synthetic app data. Sampled normal Blood window lifecycle and GPUI performance fixture. No hardware or audio timing. |
| 2026-12-27 | M8 · [Mixer and picker measurements](#private-mixer-and-picker-measurements-2026-12-27), Fedora 44 over `ee71079`, Rust 1.100.1 GPUI `6f3647a1`, Blood 0.0.24 `e480e909`, Plasma `c2bba980`, Blood probe `b4ba3abd` | 12 paired client runs and 8 thread profiles passed. Independently recomputed CPU, PSS, submissions, wheel timings and thread totals. Report SHA-256 `cae1ccb861064a7b678039556830208ab6ab530a7027d4b2af273cfd1992ca0f`, profile `a1872b726e1e12b592ad18e218183c747dbb9599a87a38762e3b007bbea20bb7`. Clean Blood check and lint, 10 focused Rust release tests, 6 invalid fixture refusals and 5 sampler tests passed. | Separate synthetic clients on llvmpipe. No hardware, audio or desktop session measurements. The original Sound Map report remains unchanged. |
| 2026-12-27 | M4 · [Orca mute regression](../experiments/blood-console/README.md#private-orca-test), Blood 0.0.24, Plasma `1ecfb2a8`, AT-SPI inputs `e35927dd`, temporary release `6abfdf1d` | Check and lint clean. Private Xvfb at 660 × 470 confirmed the toggle role, pressed state and speech after Space, Enter and both refocuses. Gain keyboard changes, picker filtering, Firefox's route, two Sound Map cycles and clean teardown passed. | Null output. The normal executable has no AT-SPI bridge. Fader roles and individual map items remain open. |
| 2026-12-27 | M8 · [Paired measurements](#private-sound-map-measurements-2026-12-27), Fedora 44 over `ee71079`, Rust 1.100.1 GPUI `04d0feab`, Blood 0.0.24 `e480e909`, Plasma `b05631c0`, Blood probe `5e62a1f4` | All 16 trials passed. Rechecked pulse equality, order, durations, submissions, CPU, memory and drag statistics against the saved readings (JSON SHA-256 `3aa079387fdfa55f24e2e78aec2730a7ae1ec3b2e24f80e7afa1d2a990bbbd12`). Blood check and lint clean, 123 tests passed including the Everything overlap regression. Three focused Rust release tests passed. | Software Vulkan, isolated windows, synthetic input. The desktop executable and installed routing were untouched. |
| 2026-12-27 | M4 · [Repeatable Orca test](../experiments/blood-console/README.md#private-orca-test), Blood 0.0.24, Plasma `d89c6268`, AT-SPI inputs `b47ed25d`, temporary release `cb7cfd30` | Private Xvfb at 660 × 470. After a stale reading in an earlier run, the client now waits for the gain description before moving focus. Confirmed −6 to −5 dB on Up and back on Down. Orca sent the changed value on refocus, the second fader value, search and Firefox's route. Checked both mute states in the tree, two map frames opened and dismissed in succession, and clean exit. | Faders still report as buttons. No “checked” command when muting or returning to the control. Unmuted focus included “unchecked”. Null sink, no waveform or listening check. |
| 2026-12-27 | M4 · Standard adapter with Wayland activation, Blood 0.0.24, Plasma `6b6465ac` for check and `51a5735e` for tests and temporary release `3d6e0b3c` | Clean check and lint, 122 tests passed. No direct ATK or AT-SPI dependency. Private Sway passed preedit, commit and dead-key composition. Cage passed activation fallback and both fullscreen map cycles. | The reader adapter remains test-only. The existing development executable was preserved. |
| 2026-12-27 | M8 · Fedora 44 over `ee71079`, Sway 1280 × 800, software Vulkan, Rust 1.100.1 GPUI development benchmark `b8ae2035`, staged Blood release `a0b52984` | Both map windows showed Firefox, Spotify, Discord and Steam on channels 1–4 and the same two output names. After three seconds of warmup, the original reduced active GPUI scene rendered zero times in five seconds. The fixed full scene rendered 73 times when active and zero when idle. The compact and 32-app fixture test passed with 99 other Rust core tests. The CLI rejected four-app scrolling and five-app map requests. | Workload validation only. Separate Blood headless runs with Plasma `6b0b28a9` measured 1,000 updates and 1,000 drags per layout, with 0 allocations per mixer update and 2 per drag move. No comparative timing claim. |
| 2026-12-27 | M4 · Private Xvfb at 660 × 470, Orca and a private speech dispatcher with null output. Stock release `a0b52984` and a separate temporary Plasma `6b0b28a9` build with `plasma.atspi` inputs `b47ed25d` | The isolated trial `b9fe27f8` registered LinX with 87 nodes on the test desktop. Orca sent Link Out, −6 dB, mute unchecked, Link 2 Out, −14 dB, Search apps, Firefox and Playing, Link In 1 to its dispatcher. The map opened as a separate frame. No speech was played or captured. | Stock build absent from AT-SPI. The optional bridge was exercised on temporary staged sources only. Faders reported the button role. |
| 2026-12-27 | M6 · [desktop and input](../experiments/blood-console/README.md#private-wayland-fallback-and-input-tests), Fedora 44 over `ee71079`, Rust 1.100.1, Blood 0.0.24, Plasma `036064c7`, staged host `306a3910`, LinX inputs `a4db529e`, wayland-scanner 1.26.0 | Release SHA256 `a0b5298442f0da32102bed4797047ec77c4ae372eca2556807168582fc49a7fd` passed check, lint and 122 tests. Studio GPUI built. Rust passed 99 core and 7 GPUI tests. Both private graph runs passed again with the new console. All 18 virtual KWin checks passed, including conflicting modes, missing instance guard, simultaneous opens and focus denial. Cage 0.3.1 passed two fullscreen cycles without layer shell. Sway verified IME composition and private clipboard readback. Xvfb measured zero presentations and 20 poll timeouts in each five-second idle interval. | Synthetic worker and portal, software rendering. The later picker unlink assertions also passed in the 122-test suite with Plasma `b8e96fff`. Hardware and matched performance remain open. |
| 2026-12-27 | M6 · [competing edits and private windows](../experiments/blood-console/README.md#validation), Fedora 44 over `ee71079`, Rust 1.100.1, PipeWire 1.6.12, WirePlumber 0.5.19, Blood 0.0.24, Plasma `22eb53a8`, staged host `306a3910`, LinX inputs `878664ba` | Release SHA256 `821a5bac0d088dcd414e09d1c38434a32641d8f0ef7fcae99bb581c95b9e62ec` passed check, lint and 121 tests. Studio GPUI with blood-control built. Rust passed 99 core, 28 native and 48 overlapping monitor-only cases. Both graph runs passed external moves, scoped Undo, stream joins and competing level edits. Private Xvfb passed reorder, late reply, output-only drag, feed loss, narrow mixer in both themes and read-only input. | Silent streams, null sinks and synthetic returns. The later Plasma `7a7179c9` passed stock console and benchmark check and lint only. Desktop fallback, composed input and hardware remain open. |
| 2026-12-27 | M6 · [private PipeWire graph](../experiments/blood-console/README.md#private-pipewire-graph-test), Fedora 44 over `ee71079`, Rust 1.100.1, PipeWire 1.6.12, WirePlumber 0.5.19, Blood 0.0.24, Plasma `22eb53a8`, staged host `306a3910`, LinX inputs `878664ba` | Blood release SHA256 `64612f778346fd9f6b3faacea8b715a798ba7f4bdc29e991f61bb3ea5582931d` passed check, lint and 118 tests. Studio GPUI with blood-control built. Rust passed 99 core, 27 native and 48 overlapping monitor-only cases. A device-free worker passed the private graph test with and without the Blood window. Xvfb verified the 5% wheel step, mute, Everything, interrupted drag, pending dismissal and undo. Save failure and recovery cleared only the matching warning. | Silent streams and software rendering. The peer handled the failure injections. No physical Studio, user graph, real portal or music. |
| 2026-12-27 | M6 · [private primary](../experiments/blood-console/README.md#private-graphical-primary-test), Fedora 44 over `ee71079`, Rust 1.100.1, Blood 0.0.24, Plasma `22eb53a8`, activation stage `306a3910`, host inputs `878664ba` | Blood release SHA256 `b51d638feed6b1a76e955384fe749d86a1cb9e2b2bd65b247cae9d9ef13ba99f`. Blood check and lint clean with and without the staged adapter, 116 Blood, 94 focused core and seven GPUI tests passed. Studio debug build passed. Private KWin exercised the GPUI primary, synthetic worker, D-Bus tray, second launches, simulated GlobalShortcuts and real compositor focus. Verified immediate close and reopen, Pause dismissal, failed launch, startup timeout, tray loss and minimized login. | Portal and tray host simulated. No system shortcut, physical device or live routing. Guarded recovery, the alternative GPUI backend and a compositor without layer shell remain open. |
| 2026-12-27 | M6 · [map placement](../experiments/blood-console/README.md#validation), Blood 0.0.24, Plasma `22eb53a8`, activation stage `306a3910`, final Linux host inputs `878664ba61fb061f36ed5a300b5a3c6cfea5273879add0dc193056132dc83fe0` | Release SHA256 `86ebc4fb8cf29fb22d3b82071b7625265d028fef2698178098270d55b545a41b`. Checks and lints passed for both console configurations and the benchmark. 115/115 Blood tests passed. Private Xwayland retained transparency at 1280 × 800. A forced 735 × 481 panel recovered to one opaque fullscreen window. Bare Xvfb opened and dismissed the map. Sway reopen and KWin activation passed. | Temporary Sway fixtures skipped layer negotiation and separately suppressed fullscreen. Both success and refusal were observed. Another compositor without layer shell and the graphical primary entry points remain open. |
| 2026-12-27 | M6 · joint build over `ee71079`, Fedora 44, Rust 1.100.1, Blood 0.0.24, Plasma `22eb53a8f12083420fffb37c2635eb8ce49e61997429b473cdc99e0a5b08a0e5`, staged host `306a39107561ab05c5a7d64be110553f36a35b3b0d04249fca87212110a3392b` | Release Blood console SHA256 `2c9bda143bba0a6e6da4e0cf0f0aae2dad6db174d288f674e44b9a495f6192a8` and debug GPUI Studio with blood-control built. Blood passed 113/113. Rust passed 91 core cases, 6 preferences, 27 bus and engine, 7 GPUI. A separate monitor-only configuration passed 23 overlapping tests. | Native recording fixtures and synthetic workers only. Guarded graph writes, real audio, physical devices and user settings were outside this check. |
| 2026-12-27 | M6 · private desktop with software rendering | Sway showed a single transparent map, drag to Link In 4, confirmed undo, LXV2 interruption and recovery, Light/Violet/Minimal to Dark/Amber/Orbit across reopen. Xvfb exercised the picker, wheel, page navigation, idle Editor assignment and undo. Xwayland showed a transparent display-sized map. KWin accepted two separate handoffs and the focus source lost keyboard focus for each. | Test issuer bypassed the tray and second-launch entry points. No desktop shortcut registration, ordinary Wayland toplevel-only compositor or live audio tested. |
| 2026-12-27 | M5.4 · appearance preferences, Rust 1.100.1, Blood 0.0.24, Plasma `22eb53a8f12083420fffb37c2635eb8ce49e61997429b473cdc99e0a5b08a0e5` | Console, benchmark and staged desktop check and lint passed. C syntax, warnings, Clang analysis and Rust Analyzer diagnostics without build scripts passed. Added settings, transport, restore and private reopen cases. | Source checks only at the end of M5. Verification follows in M6. |
| 2026-12-27 | M5.2–M5.3 · Wayland and desktop source on Fedora 44 over `ee71079`, Blood 0.0.24, Plasma `22eb53a8f12083420fffb37c2635eb8ce49e61997429b473cdc99e0a5b08a0e5`, staged host `306a39107561ab05c5a7d64be110553f36a35b3b0d04249fca87212110a3392b`, Rust 1.100.1 | Stock console, staged console and benchmark passed check and lint with zero findings. The LinX C adapter passed warning, syntax and Clang analysis checks. Rust Analyzer found no errors in five core and protocol configurations and the standalone launcher module with tests, with build scripts and procedural macros disabled. Rustfmt checked changed core modules and parsed the worker and GPUI sources. Offline Studio dependency resolution passed. Added 13 Rust and eight Blood cases. | Source only. Run the tests, compile both clients and verify cross-process focus, session transitions and teardown at M6. No desktop, portal, settings, audio or hardware access. |
| 2026-12-27 | M5.2 · Sound Map window activation on Fedora 44, working tree over `ee71079`, Blood 0.0.24, Plasma `22eb53a8f12083420fffb37c2635eb8ce49e61997429b473cdc99e0a5b08a0e5`, Rust 1.100.1 | Blood check and lint passed for console and benchmark after marking the overlay result copyable. C syntax and warnings passed for the adapter. Rust Analyzer reported no errors in four core and protocol configurations including status-tray, plus the standalone single-instance module with tests. Build scripts and procedural macros were disabled. Rustfmt checked the modified core modules, headless and single-instance sources and parsed the GPUI edits. | Source only. M6 must compile GPUI and run the cases, verify focus and simulate setup failure. No window, token, settings, portal or audio operations on the desktop. |
| 2026-12-27 | M5.1 · Sound Map shortcut handoff on Fedora 44, working tree over `ee71079`, Blood 0.0.24, Plasma `4203006f440433c2f22acd245721f21eb9a03d7afa0788d2c4048176ec5f739d`, Rust 1.100.1 | The console and benchmark passed Blood check and lint. Rust Analyzer found no errors in three core and protocol configurations with build scripts and procedural macros disabled. Rustfmt checked the bridge modules and parsed the worker and GPUI edits. C syntax and warnings passed for the console adapter. Added two Rust and four Blood cases. | No builds, test execution, portal registration or windows. Verify shortcut delivery, focus and fade reversal at M6. Tray and second-launch activation still go to GPUI. |
| 2026-12-27 | M4 · guarded Sound output source on Fedora 44, working tree over `ee71079`, Blood 0.0.24, Plasma `4203006f440433c2f22acd245721f21eb9a03d7afa0788d2c4048176ec5f739d`, Rust 1.100.1, PipeWire 1.6.12 headers | Blood check and lint passed on the console and benchmark sources. Rust Analyzer found no errors across six core and protocol configurations with build scripts and procedural macros disabled. Rustfmt checked the changed modules and parsed the Link worker and GPUI source. C syntax and warnings passed for the adapter and four bus configurations. Clang 22 static analysis of the guarded bus and fixtures reported no findings. Added eight Blood and twelve Rust cases including native recordings. | Source only. GPUI still needs compilation and M6 must run the cases. No live routing, settings changes or device access. |
| 2026-12-27 | M4 · guarded mixer source on Fedora 44, working tree over `ee71079`, Blood 0.0.24, Plasma `4cdb9a268ac1ebdf09d427bc7ce981e5bac57a147cc164e5fdc3d366e61a12a0`, Rust 1.100.1, PipeWire 1.6.12 headers | Console and benchmark checks and lint passed with zero findings. Rust Analyzer reported no errors across six core and protocol configurations with build scripts and procedural macros off. Rustfmt checked the mixer modules and parsed the Link worker. C syntax and warnings passed in four bus configurations and for the console adapter. Clang 22 static analysis of the guarded bus with fixtures reported no findings. Added six Blood and nine Rust cases including native recording scenarios. | Source only. Build, test execution and private windows await M6. No physical audio, settings edits or live routing. Guarded Sound output controls remain open. |
| 2026-12-27 | M4 · guarded route client source on Fedora 44, working tree over `ee71079`, Blood 0.0.24, Plasma `4cdb9a268ac1ebdf09d427bc7ce981e5bac57a147cc164e5fdc3d366e61a12a0`, Rust 1.100.1 | Console and benchmark sources passed check and lint with zero findings. Rust Analyzer reported no errors across six core and protocol configurations with build scripts and procedural macros disabled. Rustfmt checked map and monitor and parsed the worker and GPUI edits. C syntax and warnings passed. Added seven Blood and eleven Rust cases, including a blocked display socket. | Builds, tests and window checks await M6. No live control or device access. Guarded mixer and output edits remain open. |
| 2026-12-27 | M4 · synthetic mixer source on Fedora 44, working tree over `ee71079`, Blood 0.0.24, Plasma `4cdb9a268ac1ebdf09d427bc7ce981e5bac57a147cc164e5fdc3d366e61a12a0`, Rust 1.100.1 | Console and benchmark sources passed check and lint with zero findings. Rust Analyzer reported no errors across five core and protocol configurations with build scripts disabled. Rustfmt checked the monitor and map modules and parsed the Link worker. Added ten Blood and five Rust regression cases. | No builds, test execution or visual checks until M6. The opt-in client and native level controls remain open. |
| 2026-12-27 | M4 · sound output source on Fedora 44, working tree over `ee71079`, Blood 0.0.24, Plasma `d0cd6ee163dbafc1adf017026fa7fa3b39663dee7282ba64ab0dab31777612fc`, Rust 1.100.1 | Console and benchmark sources passed Blood check and lint. Rust Analyzer reported no errors across four core and protocol configurations with build scripts disabled. Rustfmt checked the map and monitor modules and parsed the GPUI edits. Added nine Blood cases and seven Rust cases. | No build or test execution. Verification waits for M6. Mixer controls and the guarded client remain open. |
| 2026-12-27 | M4 · app picker source, Blood 0.0.24, Plasma `d0cd6ee163dbafc1adf017026fa7fa3b39663dee7282ba64ab0dab31777612fc`, Rust 1.100.1 | Console and benchmark source checks and lints passed. Rust formatting and Rust Analyzer diagnostics with build scripts disabled passed for the trial cases. Added seven Blood cases and one Rust case. | Builds, test execution, visual review and desktop interaction await M6. Output selection, saved visibility, mixer controls and the native client remain open. |
| 2026-12-27 | M3 · guarded worker source on Fedora 44, Rust 1.100.1 and PipeWire 1.6.12 headers, working tree over `ee71079` | All four C syntax and warning configurations passed. Clang 22 static analysis and Rust Analyzer diagnostics with build scripts disabled found no errors. Added native recording, engine, gesture and receipt cases. | No build, test execution or live access. M4 still needs a separate Blood control client. M6 must verify the cases and exercise isolated routing. |
| 2026-12-26 | M3 · read-only route observation, Rust 1.100.1 and PipeWire 1.6.12 headers | C syntax and warning checks passed with and without test fixtures. Clang static analysis and Rust Analyzer with build scripts disabled reported no errors. Added five bus tests and four worker cases. | Source only. Compile and run fixtures at M6. No live routes, playback or device access. Guarded writes and native undo remain open. |
| 2026-12-26 | M3 · synthetic control source, Rust 1.100.1, Blood 0.0.24, local Plasma `230a848f…` | Console and benchmark source checks passed. Console lint had zero findings. C syntax, Rust formatting and Rust Analyzer diagnostics with build scripts disabled passed. Added eight Rust cases, five Blood cases and a private window probe. | No builds, executed tests or UI sessions. M6 will exercise the synthetic path. Native observation and routing remain open. |
| 2026-12-26 | M2 · worker identity checks, Rust 1.100.1, Blood 0.0.24, local Plasma `230a848f…` | Blood check and lint passed. Rust formatting and Rust Analyzer diagnostics passed for the resolver and test sources with build scripts disabled. Added cases for stale pages, same-name replacements, group changes, reconnects, truncated views and a worker without a graph. | Source checks only. Compile and run at M6. No control channel or live routing. |
| 2026-12-26 | M1 and M2 · source only, Blood 0.0.24, local Plasma `230a848f…` | Console and benchmark type and ownership checks passed. Console lint found zero issues. Rust monitor formatting passed. Added cases for motion, cancellation, idle timers, replacement, reorder and reconnect. | No new executable. Rust compilation, behavior tests, visual checks and the paired LXV2 probe wait for M6. |
| 2026-12-26 | M0 · Blood 0.0.24, Rust 1.100.1, local Plasma `230a848f…` | Clean Blood check and lint, 27/27 tests, five Rust monitor tests, GPUI feature check and private Sway synthetic feed probe passed | Latest icon annotations in `map_rows.blood` and `map_view.blood` await M6. No physical audio verified. |
| 2026-12-26 | M8 · Blood headless baseline | 1,000 iterations each, zero Blood heap allocations. Console 90.483 µs/update, Orbit 73.870 µs/move, Minimal 64.479 µs/move | Excludes native rendering and presentation. No matched application comparison yet. |
