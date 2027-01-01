# LinX Blood console

See the [Blood port milestones](../../docs/blood-milestones.md) for the
next task, verification status and remaining work.

This Linux experiment uses Plasma UI 0.5.0 on Blood 0.0.30. The default
standalone mode uses four application fixtures. The eight stereo
meters use synthetic envelopes and the [Blood meter implementation](../blood-meter/meter.blood)
tested against Rust. Blood does no audio playback, capture, USB access or
settings file I/O. The read-only monitor mirrors an existing Rust Link worker.
A private trial exercises routing, undo and mixer controls against an
in-memory Rust worker. A separate, disabled-by-default client can request
Sound Map moves, app assignments, level changes and Sound output edits
from the primary Rust instance. Guarded control has been exercised on a
[private PipeWire graph](#private-pipewire-graph-test) with silent streams.
The installed desktop and physical Studio remain outside that test.

## Local trial

From this directory, with a trusted Plasma checkout and the native Blood UI
prerequisites (Clang, wgpu-native, Vulkan and Linux UI development headers):

```sh
./run.sh --check
./run.sh --check-bench
./run.sh --test
./run.sh --bench
./run.sh --build
./build/linx-console
```

The two check commands perform source checks and lint without building.
All launcher commands take the shared Blood lock. The commands above need
no display until the final executable opens a window. Use the window manager
to close it. The separate [reader test](#private-orca-test) starts its own X server.

The script looks for a sibling `plasma-ui` checkout of
[v0.5.0](https://github.com/zomlit/plasma-ui/tree/v0.5.0),
its `build/blood-0.0.30` SDK source and the existing lab wgpu-native compiler
wrapper. Set `PLASMA_DIR`, `BLOOD_SOURCE` and `BLOOD_CC` to override these
locations. Other Plasma versions are refused.
Plasma stays a staged workspace member. A Git dependency would fetch the
stock `ui` package, which conflicts with the LinX host changes below.
The build follows Plasma's Linux staging approach to let Clang
use a local wgpu-native installation. It assembles a temporary workspace
from the whole local Plasma package, native UI packages and LinX sources.
It adjusts the workspace pin and dependency grants only in that temporary
copy. The generated `build/sources.sha256` records the staged consumer, meter
and Plasma inputs. `build/plasma.sha256` records the whole package identifier
before staging edits, using `sha256sum *.blood | sha256sum` in the copied
Plasma directory. Local builds check the package version and use the working
tree. The [preview builder](../../docs/releasing.md#opt-in-blood-preview)
exports the tagged sources.
For the [Wayland desktop trial](#wayland-desktop-trial), set
`LINX_WAYLAND_ACTIVATION=1` on the individual check, test or build
invocation. This calls Plasma's `scripts/stage-activation` instead of
copying `pkg/ui`. It checks four host files against Blood 0.0.30, then
uses the installed protocol XML and `wayland-scanner` to generate private
bindings. The console uses [the Wayland adapter](adapters/wayland.blood)
in the resulting workspace. The helper prints a separate host digest and
includes its inputs in the build manifest. The original SDK and Plasma
package stay unchanged. Every console build stages the LinX
[geometry query](adapters/map_geometry.inc) after checking the Blood
0.0.30 Linux shell source and header hashes. The launcher prints the
resulting host digest separately and includes the query in the manifest.

The stock Linux shell caps waits at two seconds. The staged shell accepts
one longer timeout (`INT_MAX` milliseconds) for a paused offline mixer
with no work due. Input and window events still wake the poll. An active
animation, pending frame or scene deadline keeps the normal scheduling
path. The monitor retains its own feed and disconnect checks. This change
is confined to the temporary build directory.

Blood 0.0.30 has Wayland text input code but ships without the optional
v3 bindings. For the console, the launcher generates both bindings with
`wayland-scanner` from the installed wayland-protocols or Qt 6 XML. Override
the location with `LINX_TEXT_INPUT_XML`. If the scanner or XML is absent,
the launcher reports that Wayland IME support is unavailable. An explicitly
requested XML must work. The manifest includes both generated files.
Benchmarks always use the stock host.

The first Sound Map trial used package digest
`230a848f588e79e5744f183339d02226dc5433356dc44c63e4ae125902199daf`.
Each new Sound Map window reads four optional app icons from the system
Papirus theme. Blood renders the SVGs once per window. If the theme is missing,
orbit badges use initials and the app names remain available in both views.

## Read-only monitor

The experimental Rust feature `blood-monitor` adds an optional viewer to
the graphical Studio session. It is off by default. Build the Blood console
as above and enable `blood-monitor` alongside the usual Rust Studio features.
At the next intentional start of that Rust build, set `LINX_BLOOD_MONITOR`
for that process only to the absolute path of the trusted `linx-console`
executable. This causes Rust to launch that executable. Never point it at
untrusted software. An already running instance cannot acquire this feature
without a restart. The separate headless session has no viewer.

The local read-only trial was built from this directory with the following
commands. The Cargo build uses the normal release path, which is also the
path used by the comparison harness when built with different features.

```sh
LINX_WAYLAND_ACTIVATION=1 LINX_MAP_GPU_REUSE=0 ./run.sh --build
cargo build --manifest-path ../../app-gpui/Cargo.toml --locked --offline \
    --release --bin beacn-linx-gpui --features studio,blood-monitor
```

The viewer receives a copy of the inventory. The Rust Studio primary
still owns the hardware session, tray and desktop shortcut. Restarting
Studio can interrupt audio even with a read-only viewer. Keep live
startup separate from building and use an attended session.

The worker passes its child a private Unix datagram socket on stdin. Only
the latest complete snapshot matters. The monitor has no routing or settings
commands. It shows read-only channel levels, gain, mute, apps and local
devices. In Sound Map, drag a bubble or Everything to preview a destination.
The read-only viewer draws the cables and target, then springs back without
sending a command or changing its route snapshot. Use the arrow buttons or
Left/Right to browse pages. Each page contains up to four apps and two devices. A device can
appear on several pages. Channel totals and Studio pulses span all pages.
The 64-page limit is indicated in the footer if exceeded. Display labels
are shortened for the available space. The icon loader accepts theme names
only and falls back to a letter when Papirus lacks an icon.

The owner samples its eight existing aggregate mailboxes, discarding stale
sequences after 250 ms. A monitor that stops hearing from the owner clears
its display after 500 ms and exits after three seconds. A clean shutdown
also sends an immediate exit message. Neither audio samples nor internal
application keys travel over this connection. The monitor never starts its
own Link service or opens PipeWire, USB or the desktop shortcut portal.

The current source uses the private LXV2 format. Build the sender and viewer
together. An LXV1 viewer cannot read it. Header byte 5 uses bit values
1 for local playback, 2 for truncated inventory and 4 for output details.
When details are present, 8 means Studio is listed, 16 marks it current,
32 marks it hidden and 64 means Studio is ready. Bit 128 identifies the
mixer extension. The local default's linear volume uses the two padding
bytes at offsets 18–19 as an unsigned 16-bit fraction of full scale.
Byte 26 is 0 for unknown, 1 for known and 3 for known and muted.
The output record marked current supplies its identity. The four send
levels, sixteen stereo meter channels and revision keep their offsets.
Older feeds cannot issue level requests.

The first send meter reserves bytes 49–51 for display metadata. Byte 49 is
zero for an older sender, 1 for channel information, 2 when the Studio is
present but the BEACN App is not responding, and 3 when the App is connected.
Bytes 50–51 carry the little-endian count of linked apps across the inventory.
These fields can refresh without changing the route revision. A viewer with an
older sender omits the count and never infers a connection from Studio readiness.

Each 512-byte page starts with two 48-byte output records. With output
details, bytes 0–41 contain a NUL-terminated label, byte 42 is 0 for
visible, 1 for current or 2 for hidden, and byte 43 stays zero. Older LXV2
senders use all 44 bytes for the label and allow browsing only in Sound
output. The little-endian 32-bit token remains at offset 44. The four app
records and the 32,984-byte packet limit are unchanged.

App and output IDs survive reordering. The worker keeps the PipeWire node,
object serial and connection lifetime in Rust. A replacement gets a new
token even when the display name is unchanged. Adding or removing a stream
also renews its app's token. Outputs with duplicate node names or missing
serials get token zero and can only be displayed. An output repeated on two
pages keeps its token. Changing pages clears the selection and cancels any
drag. Everything includes inactive apps and apps on other pages.

The [Rust identity check](../../app-core/src/link/map.rs) is internal to
the owner. The monitor has no way to call it. Retain the immutable view
from grab, resolve any picker index in that view and bind the selected IDs
and release target with `LinkView::capture_map_drop`. Page numbers start
at zero. `LinkWorker::check_map_drop` queues a read-only check against a
fresh graph snapshot and returns a receiver for the count or rejection.
If a selected stream changed or the output was replaced, the entire group
fails. A later routing command must repeat the check before applying a move.

The worker also has a read-only [route comparison](../../app-core/src/link/map/observation.rs).
`LinkWorker::observe_map_drop` checks the original stream identities, the
actual sink links and explicit PipeWire targets in one observation. Pinning
an app to Speakers differs from following the default even when Speakers
is the default. Everything on a device expects the desktop default to switch
and the streams to follow it. Everything on Studio expects the first owned
Link sink as default and each assigned app on its remembered channel.

The result counts matched, waiting, differing and unknown streams. A stream
with only a capture tap has no playback link. A partial stereo link or stale
target cannot confirm the move. The comparison is internal to Rust and sends
no commands, settings or object identifiers over the display feed.

The isolated integration probe `link::monitor::tests::private_window` in
the Rust core requires a private compositor and `LINX_TEST_PREVIEW` pointing
to the built viewer. It sends synthetic LinkView frames including a removed
output and a temporary feed interruption. It does not start the worker.
A successful probe establishes transport and rendering only.

### Native worker boundary

The Rust core has a separate, disabled-by-default `guarded-map` feature.
Its [in-process API](../../app-core/src/link/map/guarded.rs) accepts a
captured drop and a strictly increasing request ID. It returns a receipt
after the worker checks the graph. Undo requires the ID of the last
confirmed move. A timeout after submission or a partial move invalidates
undo. The monitor has no control socket and the synthetic trial cannot
submit to this API.

## Guarded route client

The [companion](../../app-core/src/link/map/guarded/client.rs) shares the
primary GPUI instance's Link worker. It creates no second audio service.
Starting it requires the nondefault GPUI feature `blood-control`, successful
single-instance ownership and an absolute path to a trusted client in
the process-local `LINX_BLOOD_CONTROL`. Setting `LINX_BLOOD_MONITOR` also
prevents guarded startup and leaves the read-only launcher in effect.
The feature includes `blood-monitor` and the core's `guarded-map`.
Live operation is opt-in for the attended M7 trial. With the Wayland
desktop enabled, the **DEV** badge in **LinX · Guarded routing** means
the window can change real routes, volumes and settings. Closing it
keeps Rust running in the tray. Choose **Open LinX** to reopen it.

The parent sets `LINX_MAP_CONTROL=1` for its own child. The child inherits
two private Unix datagram sockets, one on stdin for LXV2 and one on stdout
for requests and replies. The opt-in desktop has a third private socket
for window activation, a fourth for appearance and a fifth for
[desktop settings](#desktop-settings). There is no listening address or
reattach.
The client supports Sound Map moves, Applications assignments, undo,
[mixer requests](#mixer-requests) and [Sound output](#sound-output).
Everything requires at least one app across the full inventory. Only an
explicit menu switch may change the default with no apps.

The guarded protocol uses little-endian fields. Unused bytes must be zero.

| Packet | Fields by byte offset |
| --- | --- |
| LXC1 move · 44 bytes | 4 action (0 unlink, 1–4 Link In, 5 device, 7 Studio), 5 row count, 6 source page, 7 Everything flag, 8 request ID, 16 captured display revision, 24 device token, 28 up to four row tokens |
| LXC1 undo · 44 bytes | 4 action 8, 8 request ID, 16 confirmed move ID, 28 latest display revision |
| LXC1 output · 44 bytes | 4 action (9 hide device, 10 show device, 11 hide Studio, 12 show Studio, 13 switch device, 14 return to Studio), 6 source page, 8 request ID, 16 latest display revision, 24 device token |
| LXC1 level · 44 bytes | 4 action 15–20, 5 absolute value, 6 source page, 8 request ID, 16 latest display revision, 24 send number or device or app token |
| LXC1 session · 44 bytes | 4 action (21 Pause, 22 Connect or Retry), 8 request ID, 16 latest display revision |
| LXA1 · 32 bytes | 4 outcome, 8 request ID, 16 published revision, 24 undoable move ID or zero |

Request IDs start at one in each console lifetime and advance by one.
A replacement waits for previous work to settle. A retired client cannot
give the new one its undo or authorize a delayed command.
Only one request can be
pending. Everything requires both zero rows and flag 1. A selection has
one to four rows and flag 0. The parent retains the last 16 distinct
display revisions sent to the child, including the private identities and
placements behind each page. A change of worker, connection, metadata
generation or phase retires that history. The worker rechecks the live
graph before writing. Losing the companion invalidates queued requests.
An edit already submitted still needs reconciliation.

With guarded routing, the badge shows the observed output when metadata
and playback links agree for every stream of the app. Idle, mixed or
unsettled streams fall back to the saved placement. An external move
does not rewrite saved pins. If it changes a stream covered by Undo,
the worker withdraws Undo on publication. A move of an unrelated app
can leave Undo available. The worker still checks the graph at submission.

The guarded output menu requires LXV2 byte 35 to be 1 and the output
details bit in byte 5. Menu actions carry no rows or Everything flag.
Studio uses page and token zero. A device needs a nonzero token on its
source page. The [shared decoder](../../app-core/src/link/map/output.rs)
rejects ambiguous and current outputs. Hidden outputs must be shown
before switching. A menu action always refers to the latest revision.

Outcomes 0–6 mean confirmed, unchanged, rejected, incomplete, expired,
undo unavailable and worker unavailable. Outcome 7 means busy. Outcome 8
reports a save failure. A route may already have changed, while a failed
visibility save leaves the previous preferences in effect. A successful
route receipt must match the worker's published route state and the exact revision displayed in
Blood. Only that receipt can grant undo. In a guarded LXV2 frame byte 27
is 1 while the owner has an undo, or 0 to clear it. A timeout never
automatically repeats a move. A stalled feed or lost worker receipt ends
the companion session. The [Rust cases](../../app-core/src/link/map/guarded/client/tests.rs)
and [Blood cases](console/control_tests.blood) passed with fixtures.

## Synthetic routing trial

The [trial driver](../../app-core/src/link/map/trial/wire.rs) creates its own
synthetic worker. It cannot take an existing audio worker. The normal viewer
never receives the control socket, and the production worker rejects trial
commands even if both Rust features are enabled. The synthetic worker
accepts LXM1. The guarded worker accepts LXC1. Reset gains and the
local demo pause are unavailable in the synthetic trial.

In Sound Map, use the arrow keys to focus an app, Space to select, PgUp or PgDn to change
pages, and Ctrl+Z to undo the last confirmed move. Dragging selected apps to
a device leaves the desktop default alone. Everything can change the simulated
default across all pages. Dropping selected apps on Studio restores their
remembered channels, with Link In 1 as the fallback. Everything on Studio
leaves unassigned apps following the default.

The trial uses one private Unix datagram pair for the existing LXV2 display
feed on stdin and a second pair on stdout for requests and receipts. Only
the isolated driver sets `LINX_MAP_TRIAL=1`. Fields are little endian.

| Packet | Fields by byte offset |
| --- | --- |
| LXM1 · 44 bytes | 4 action, 5 row count or level value, 6 zero-based page, 7 reserved, 8 request ID, 16 displayed revision or move ID to undo, 24 target token, 28 four row tokens |
| LXR1 · 32 bytes | 4 outcome, 5–7 reserved, 8 request ID, 16 published revision, 24 undoable move ID or zero |

Map actions are 0 unlink, 1–4 Link In, 5 device, 7 Studio and 8 undo.
For a map move, zero rows means Everything. The sound output menu uses
9 and 10 to hide and show a device, 11 and 12 to hide and show Studio,
13 to switch to a device and 14 to restore Studio. Menu requests require
the latest revision, zero rows and the device's original page and token.
Studio uses page and token zero. Only a menu switch can change the default
with no applications. Unused fields must be zero. The driver retains
16 display revisions and rejects stale grabs. Receipts distinguish confirmed,
unchanged, rejected, incomplete, timed out, unavailable undo and unavailable
worker (0–6). Blood waits for the matching ID and at least the indicated
revision. A timeout clears the pending request without replaying it.

### Mixer requests

| Action | Target at byte 24 | Page | Value at byte 5 |
| --- | --- | --- | --- |
| 15 gain, 16 mute | Link send 1–4 | 0 | Fader step or mute |
| 17 gain, 18 mute | Current local device token | Source device page | Fader step or mute |
| 19 volume, 20 mute | One application token | Source app page | Percent or mute |

Fader step 0 selects silence and steps 1–60 represent −59 through 0 dB.
App volume is 0–100. Mute is the desired state, 0 or 1. Byte 7 and bytes
28–43 must be zero. The [trial worker](../../app-core/src/link/map/trial/levels.rs)
and [guarded client](../../app-core/src/link/map/guarded/mix.rs) share
[packet and identity checks](../../app-core/src/link/map/levels.rs).
They require the latest revision and recheck the owner, graph generation,
page, target identity and prior reading. Level changes preserve route undo.

Guarded controls additionally require LXV2 byte 34 to be 1 or 3 and the
mixer extension to be present. A missing level on any playback stream
disables both controls for its app. The [native writer](../../native/link_bus_guarded.inc)
compares the entire fresh snapshot under the PipeWire loop lock. Even
an unrelated change between observation and submission can reject the
edit. It checks every endpoint and the deadline before writing one
property. A failed batch may be partial. It is never replayed.

The [Rust engine](../../src/link_engine/guarded/mixer.rs) checks the
subsequent Props readings for every affected stream or sink, including
the property that should have stayed unchanged. Send and output gains
allow one millionth of linear gain for serialization. The silent stop
requires a zero reading. App volumes use the worker's thousandths scale.
Blood requires an exact display revision and matching value on both
confirmed and unchanged receipts. A newer conflicting publication cancels
the queue. Hardware behavior remains unverified.

[Blood](console/mix.blood) keeps one request in flight and coalesces newer
values per target and property. The slider thumb tracks input during a drag.
Labels, mute buttons and Sound Map rings follow the published state.
Repeated wheel steps and mute clicks use the latest proposal. The next
request waits for the matching receipt and display revision, then checks
the target again. A mismatch, timeout or feed loss cancels queued changes.
The normal monitor has no command path.

Run the [trial cases](../../app-core/src/link/map/trial/tests.rs)
with the core features `blood-monitor,perf-harness`. For the ignored
`private_routing_window` probe, use a private compositor, a private bus and
the matching `LINX_TEST_PREVIEW` binary. Open Sound Map, move the first app
to Link In 4 and undo within 30 seconds using isolated test input. The probe
checks both confirmations and the restored inventory. All state is synthetic.

## Applications

Choose **Manage** in the desktop footer, **Applications** in the standalone
demo, or press Ctrl+F. Each desktop strip also opens the picker on its channel
and selects the first matching row when available. Search spans all
received pages. Use the wheel, arrow keys, Home, End, Page Up and Page
Down to browse. Click a result or press Enter to select it. Choosing a
row only shows its route. On the focused, selected row, 1–4 assign a
channel and 0 unlinks. The buttons at the right do the same thing.
**Undo move** shares the last move with Sound Map. Ctrl+Z edits text when
the search field has focus. Escape returns to the mixer.

The [picker](console/picker.blood) keeps existing rows in place while open.
Filtering can hide a selection without losing it. A hidden selection cannot
be assigned. An app that disappears loses its selection. New streams have
new IDs even when names match. The read-only monitor supports search and
browsing. The demo changes only its fixtures. In both the synthetic trial
and guarded client the picker sends the original page, row token and inventory revision without
switching map pages. It waits for the same confirmation as a drag.
The [picker cases](console/picker_tests.blood) passed. The private 660 × 470
Xvfb trial also assigned an idle app from page two and undid the change.

## Sound output

Choose **Sound output** from the mixer. The [output list](console/outputs.blood)
combines repeated devices across pages and distinguishes identical labels.
The current default stays visible. Scroll or use Page Up and Page Down to
browse. **Manage** shows hidden devices. Hiding a device leaves its routes
intact, and Sound Map keeps showing it while an app uses it. Press Escape
to return to the mixer.

In the demo, synthetic trial or guarded client, **Use output** moves all apps to
the selected device. Choosing Studio restores remembered channels. Ctrl+Z
restores the previous routing and default without undoing visibility edits.
Both Rust-backed controls wait for the receipt and corresponding display revision. Stale
actions, incomplete inventories and unidentified devices cannot switch
outputs. The normal monitor and older guarded feeds only display choices.

GPUI owns the existing hidden-outputs file keyed by private device names.
The [guarded menu](../../app-core/src/link/map/guarded/client/menu.rs)
queues one proposal for the primary UI tick. GPUI rechecks identity,
the current default, deadline and competing edits before saving. Only a
successful save publishes the change. The bridge sends that display
before confirming it. Visibility never enters the audio queue or grants
undo. A switch follows the guarded route path and checks the entire app
set again, including when it was empty.

The demo keeps changes for the session. The isolated trial can
round-trip its own settings with `Trial::saved_visibility` and
`Trial::with_saved_visibility`. It never opens the installed settings.
The [output cases](console/outputs_tests.blood) and
[guarded cases](console/guarded_output_tests.blood) passed against fixtures.

## Mixer controls

The Rust-fed desktop groups Sound Map, Sound output and Settings beside
**−** and **×**. Minimize keeps the same viewer attached. Close follows
the native close path and leaves the Rust audio owner running. In the
guarded desktop integration, Show opens a fresh companion from the tray.
In a read-only trial, right-click the LinX tray icon and choose
**Reopen read-only monitor** after the viewer exits. The entry disappears
while the viewer is running. Each new viewer gets the current inventory
and a fresh one-way Settings connection. The same Rust worker keeps
audio running. **Open LinX** still opens the native console in this mode.

The companion requests 788 × 568 logical points, matching the Rust
console's visible frame. Wayland compositors and placement extensions
can restore a different size. The desktop console uses the installed
`io.github.linx` identity. The read-only viewer uses `io.github.linx.monitor`
for its Wayland app ID and X11 window class so it keeps separate placement.
Later desktop resize requests are honored. The mixer and Applications share a one-point
border and ten-point corner radius. Rounded corners use the desktop
behind the window on composited displays with alpha support. Drag the
left side of the header to move the window or drag an edge to resize it. The
[private Linux adapter](adapters/window.inc) requests client decorations
only for the companion. It uses the compositor's Wayland move, resize and
minimize requests or the corresponding X11 window manager messages.
[Staging](adapters/stage_window.py) leaves the installed SDK untouched.
The window manager decides whether to honor these requests. Sound Map
keeps its separate surface. The standalone four-channel fixture keeps
its native frame, lab toolbar and Reset gains.

To give the monitor the installed LinX icon, register its
[hidden desktop entry](io.github.linx.monitor.desktop) before opening it.
The entry has no launch command and adds no application menu item.

```sh
install -Dm644 io.github.linx.monitor.desktop \
    "${XDG_DATA_HOME:-$HOME/.local/share}/applications/io.github.linx.monitor.desktop"
```

If the compositor cached a generic icon, close just the monitor and use
**Reopen read-only monitor** from the tray. The audio owner can stay up.

The [Settings sheet](#desktop-settings) shows the primary's startup and
update preferences alongside theme and accent choices. The read-only
session accepts appearance changes for that session only.

On the desktop, Settings and Sound output fade together with their
backdrops. Applications keeps its frame and fades the contents. Each
transition uses the original console's 160 ms cubic entrance and quadratic
exit. An early dismissal starts at the last drawn opacity. During exit the
sheet stays mounted and ignores control input, then restores focus to its
trigger. The transition stops requesting frames when settled. The separate
Sound Map window keeps its own timing.

- With Studio selected, each send has a separate gain and mute. With a local
  device selected, the mixer shows a vertical system fader, mute, and
  **Use BEACN Studio**. **Studio returns** reveals all four stereo return
  pairs. The shortcut uses the same device and revision checks as the
  output menu. Each new synthetic output starts at half
  amplitude and retains its level across switches for that instance.
- Drag, click or scroll a fader, or focus it and use the arrows for 1 dB
  steps. Home selects the silent stop. End selects 0 dB.
- During a live fader drag, the thumb follows your input and the dB
  readout shows the last confirmed level. Pause and Use BEACN Studio
  keep their usual appearance. LinX temporarily blocks those actions
  while it waits for a gain change. A failed adjustment or timeout
  still appears in the footer.
- Mute affects only that send. The IN bars show independent returns.
  Plasma Level draws RMS, peak and held peak on the stereo rails. Levels
  decay after a cut. The warning and danger bands begin at −18 and −6 dBFS.
  Each IN bar shows the higher RMS and higher peak of the two sides.
  LinX owns timing, smoothing and the conversion to the visible −60 to 0
  dBFS scale. The meters are decorative and do not announce each update.
- In the demo, Reset gains restores the initial send levels and preserves mutes. Pause clears
  the meters, disables mix controls and suspends the 33 ms update deadline.
  Resume restores the previous mix. The theme can change while paused.

## Sound Map

Choose **Sound Map** in the console header or press Ctrl+Alt+M while the
console has focus. The same shortcut closes the map. It is local to the trial
and leaves desktop shortcuts alone. Switch between **Orbit view** and
**Minimal view** to use the same placements. Return with **Console**, Escape
or a short click on empty space. While the map covers the mixer, the same
33 ms clock supplies the map with synthetic stereo peaks and skips updates
to the hidden meter bars. Both views use the same assignments, app volume,
mute and channel gain. Returns stay independent. Nothing persists across runs.

On Wayland compositors with layer shell, the map opens a fullscreen overlay
with keyboard focus. The desktop shows through a dimming gradient (72% to
66% opacity in dark mode, 84% to 82% in light mode). The panel fades in over
160 ms and out over 180 ms. Minimal view centers its controls within a
960 × 464 maximum area.

LinX checks the open console's panel positioning capability so a fallback
to X11 is recognized even in a Wayland session. On X11 it sizes and
positions a hidden activating panel using the full logical frame of the
display under the pointer, falling back to the console's display. After
showing the panel, it verifies that its mapped client bounds match the
requested frame in root pixels for 34 ms. Transparency requires both an
ARGB visual and a compositor.

Blood 0.0.30 refuses fullscreen requests on floating panels. If placement
fails or Wayland layer shell is unavailable, LinX closes the panel and
opens a standard opaque window. The first buffer lets the window manager
process fullscreen. The [opening code](console/main.blood) checks X11
bounds or Wayland's acknowledged fullscreen state before announcing the
map or requesting a focus token. Each attempt has a 350 ms configuration
deadline. Escape cancels setup. Routing input stays disabled until the
window is ready. A refusal leaves an error in the standalone console or
lets the guarded primary use its native fallback.

- Drag one app, Ctrl/Shift-click to extend the selection, or drag a box.
  Drag **Everything** to move all four apps. Escape during a drag cancels it.
- Scroll over an app to change its volume by five percentage points per
  wheel notch. LinX converts Blood 0.0.30's 120 points per notch to
  40 points per step, including fractional wheel motion. Precise
  touchpad events keep their original scale.
  Middle-click toggles
  its mute. These controls are separate from the channel fader and mute.
  The trial requires a known app volume for scrolling. The guarded client
  also requires known volumes for middle-click mute. A level gesture
  during a captured drag cannot change the app's level.
- Use arrows to focus an app, Space to toggle its selection and A to select
  all. Tab and Shift+Tab step through apps while the map has focus, returning
  to toolbar traversal at the ends. Press 1–4 for a Link channel, 5 for
  Speakers, 6 for Headset or 0 or N to unlink. S or B restores each app's
  remembered Link channel. Hold Shift with a destination to move everything.
  Undo or Ctrl+Z reverses the last move. Move feedback lasts five seconds.
- To exercise invalidation, hold an app over Speakers and press D to remove
  the device or R to replace it at the same position under the same name.
  Release the mouse. The old drag must have no effect. D reconnects a
  missing speaker. The fixture unlinks apps on the removed instance and
  clears its undo history. This is a test policy for synthetic devices.

Plasma handles pointer capture events and drag state. LinX owns the layout,
hit tests, selection snapshot and placement rules. An inventory change
invalidates the entire drag, including any surviving members of a group.
A reorder preserves IDs and the release rechecks the current destination.

### Drag motion in the current source

The grabbed badge or group follows the pointer from the original grab
offset. A hovered target pulls the displayed badges 18% toward its center.
The pointer determines the drop. Everything is a separate draggable bubble
in Orbit and a compact handle in Minimal. It gathers the apps' cables.
On wide displays, Orbit centers the original 1280 × 800 design with a scale
cap of 1.4. The same coordinates determine placement and hit testing.
**Devices** reveals hidden destinations on that page. Only authorized
sessions can change visibility, and in-use devices stay visible.
Between targets, a dragged app stays connected to its current output.
Over a new target the cable, color and pulse follow that destination,
even when the app covers its center. The **Not linked** preview has no
cable. Minimal draws leads behind the moving chips.

Orbit places each local output's name and key outside the ring. The
target ring and glow stay behind the moving badge. If the feed reorders
apps under a stationary pointer, both layouts reposition the badges and
leads using the captured IDs and recompute the hover target. The footer
shows the current source and target. Releasing still requires the original
identities. Changing pages cancels a grab. A fresh Everything drag works
even on a page containing only outputs.

On release, cancel or undo, each remaining offset decays by
`exp(-13.4 × elapsed_seconds)` until it is within half a logical pixel.
This has its own deadline so paused and idle scenes finish moving. Slow
opening frames can switch that window to static glows and a shorter
110 ms exit. The trigger is a median interval above 26 ms with at least
three samples after two warmup frames. Closing the window clears this
decision so a transient stall cannot disable pulses on later openings.
A private Sway run exercised the moving lead, hover, drop and undo with
the Rust trial worker. Live audio and slow physical displays remain untested.

### Cable motion

Orbit draws separate app-to-destination and Link-to-Studio cables. As in
[the Rust map](../../app-gpui/src/sound_map.rs), the louder linear stereo
peak drives each channel's glow and base bead speed. The level rises
immediately and closes 10% of the remaining gap per 33 ms tick on release.
Each Link halo follows its channel.
The Studio glow uses the loudest channel and goes dark when no apps are
assigned, except during a Studio drop preview. Local devices keep a soft
steady rim. Everything pulses on the existing cable clock and brightens
during a drag. Hovering a destination enlarges its face and brightens
its glow without enlarging the hit area. Volume rings show the app volume.

Both halves of a Link route also pulse in brightness and size. Blood uses
the existing channel reading, so apps sharing a Link pulse together.
The cable response mixes 40% peak with 60% of twice the larger stereo RMS,
bounded by the peak. This keeps changes visible even when successive beats
have similar peaks. It rises immediately and releases 35% of the remaining
gap per 33 ms. The base line width ranges from 2 to 3.5 points and the
base dot radius from 2.6 to 4.2 points.

A rise above the channel's recent level gives both segments a short
burst of brightness and motion. The strongest attack adds 1.8 points
to line width and dot radius, and 4.5 bead spacings per second to
travel speed. It decays by 35% per 33 ms. A steady tone settles back
to the base speed. The first reading sets the reference without an
artificial burst. Muted apps stay dim even on a busy channel.
If Speakers is the desktop default and only one app moves to Link 2,
both halves of its route still use Link 2's meter. The other apps on
Speakers keep their steady local leads. The mixer continues to control
Speakers and the Studio faders stay locked. Studio returns never drive
these cables.

LXV2 byte 7 marks active sends across all pages, with bit 0 for Link 1.
An app must be running, unmuted and observed on the displayed channel.
A zero volume or a saved assignment alone cannot light a cable. With a
local default, the sender includes only active send meters and the viewer
reads them for Orbit without redrawing hidden mixer strips. Update both
executables together. Earlier versions independently suppressed the
meter at each end of this connection.

The [Orbit painter](console/orbit.blood) uses rounded paint marks on
the shared plane to approximate GPUI's colored shadows. They sit behind
cables and labels and add no controls, layout nodes or animation deadlines.
Minimal skips these marks. Slow presenters keep the static highlights
and drop feedback while the pulse clock is suspended.

| Path | Base behavior between attacks |
| --- | --- |
| Link to Studio | Speed is 0.6 + 1.6 × level, dot opacity is 0.35 + 0.65 × cable response. Inactive paths stay dim and still. |
| App to Link | Speed is 0.8 + 1.5 × level, dot opacity is 0.55 + 0.45 × cable response. Hover previews the target channel while the original channel still feeds Studio. |
| App to local device | Steady speed of 1.25 bead spacings per second. |
| Everything drag | All active leads converge at 2 bead spacings per second. |

[Flow](console/map_flow.blood) integrates speed over elapsed time between
snapshots so a level change cannot send a bead backwards. A gap over
500 ms resets motion. Only the latest packet contributes audio levels.
Each cubic path has up to 44 beads to keep four long
cables inside Blood's canvas limit. Muted and silent fixtures stop moving.
Minimal shows a cable only while dragging. Pause, a fully unlinked map and
an idle Minimal view suspend the pulse clock.

### Remaining differences from Rust

- The default demo uses four fixtures and two local devices. The read-only
  monitor displays the owner’s inventory, device visibility and telemetry.
  The guarded test covers two virtual outputs. Link sends and hardware
  recovery still need an attended test.
- The standalone trial lacks the desktop-wide shortcut, native per-app
  accessibility and Rust's extra device keys 7–9. The opt-in graphical
  primary provides the shortcut.

### Desktop shortcut integration

The [Rust listener](../../app-gpui/src/hotkey.rs) uses a dedicated XDG
GlobalShortcuts session for `sound-map`. Ctrl+Alt+M is a suggested binding.
Blood 0.0.30's Linux `register_hotkey` returns zero. Plasma has no adapter
scheduled. The offline trial leaves the desktop session alone.
The listener verifies the returned binding and matches the session path
and shortcut ID. A different trigger assigned by the desktop is valid.
Denial, an empty binding or a closed session leaves the tray and
second-launch paths available.

The [primary](../../app-gpui/src/link_ui.rs) handles the shortcut, the
tray, both console buttons and [later launches](../../app-gpui/src/single_instance.rs).
A second launch sends a newline-terminated request for a simple printable
ASCII token or no token. Other UTF-8 tokens use a zero byte, destination
(1 Show or 2 Map), a little-endian 16-bit length and the exact bytes.
The primary buffers partial requests across UI ticks for up to 500 ms.
It accepts at most
16 pending clients and rejects malformed or unfinished requests.
[Tray actions](../../app-core/src/tray.rs) keep the Show and Sound Map
activation tokens separate.

The [window decision](../../app-gpui/src/sound_map.rs) keeps an opening,
active or fading map with its current owner. With a running session and a
ready guarded child, a new map normally opens in Blood. GPUI handles
startup before readiness, an unavailable child and token-bearing opens
on stock Blood. The desktop trial below adds a path for a configured
Wayland destination. Activation tokens never enter display or audio packets.

#### Guarded window messages

LXV2 byte 42 set to 2 advertises the [window protocol](../../app-core/src/link/map/guarded/client/shortcut.rs).
The child sends six bytes on the private control socket. Bytes 0–3 are
`LXK2`, byte 4 is the event below and byte 5 echoes the toggle bit in
display byte 43. These events have no audio request ID or receipt.

| Event | Meaning |
| --- | --- |
| 0 | Console window ready, with initial bit 0 |
| 1 | Console button asks the primary to toggle the map |
| 2 | Overlay configured or still active during a toggle, including fade-out |
| 3 | Overlay closed or an open refused after the session paused |
| 4 | Layer creation, fullscreen fallback or initial configuration failed |

The primary sends one toggle at a time. Byte 43 repeats until acknowledged,
so a coalesced meter frame still carries the press. While a toggle is in
flight, two additional presses cancel. The bit has no effect on the
inventory revision or undo. The [active window](console/main.blood) can
reverse a dismissal at its current opacity. Blood reports a failed open
after releasing the window. Unless another press canceled it, the primary
tries the native map once. Further map requests use GPUI for that child
session. The console and mixer remain available.

The [transport](../../app-core/src/link/map/guarded/client/shortcut/tests.rs)
and [window cases](console/shortcut_tests.blood) passed offline. The
[private primary](#private-graphical-primary-test) exercised the tray and
a simulated portal. The system portal remains untested.

### Local desktop bundle

For the public x86_64 preview, use the [install and rollback guide](../../packaging/PREVIEW.md).
The [release build](../../docs/releasing.md#opt-in-blood-preview) pins its inputs.

For a private trial, build a release primary with `studio,blood-control`
and a viewer with the [Wayland adapter](#wayland-desktop-trial). The
[staging script](../../packaging/stage-blood-desktop.sh) takes those
two trusted executables, the matching `libwgpu_native.so` and a new
directory. It copies the binaries, sets the viewer's ELF RUNPATH to
`$ORIGIN` with `patchelf`, and records all three hashes. No desktop
entries are installed. The bundle still needs the usual system graphics,
audio and desktop libraries. Keep the directory private to the user.

From this directory with no active development primary using the Cargo
release path, set `LINX_WGPU_DIR` to the library directory and
`kde_fake_input_xml` to KDE's version 5 or newer `fake-input.xml`.

```bash
set -eo pipefail
LINX_WAYLAND_ACTIVATION=1 ./run.sh --build
primary=$(cargo build --manifest-path ../../app-gpui/Cargo.toml --release \
    --locked --offline --features studio,blood-control --bin beacn-linx-gpui \
    --message-format=json-render-diagnostics | python3 -c '
import json, sys
paths = [row["executable"] for row in map(json.loads, sys.stdin)
         if row.get("executable") and row["target"]["name"] == "beacn-linx-gpui"]
assert len(paths) == 1
print(paths[0])')
../../packaging/stage-blood-desktop.sh "$primary" build/linx-console \
    "$LINX_WGPU_DIR/libwgpu_native.so" build/desktop
./check-settings.sh --bundle build/desktop "$kde_fake_input_xml"
```

The test mounts the release directory at a different location inside
Bubblewrap. KWin runs without host devices, network, session sockets or
the build tree. The test checks the loaded library, second-launch
forwarding, both login entries written by Settings, tray Show, a
headless-to-graphical handoff and GPUI fallback with a missing viewer.
It also exercises the ordinary Rust launch without the opt-in.

The desktop command for this layout is `linx --studio --blood-desktop`
using the absolute path to the bundle's `linx`. Only select it for a
trusted bundle. It uses the adjacent `linx-console` and preserves the
option when Settings rewrites the login entry. A read-only monitor
cannot be combined with this flag. `--start-hidden` keeps the graphical
primary running without a viewer. With `--headless`, the existing
background worker stops and reopens the engine on the first request
for a window, which can briefly interrupt audio. The ordinary
`linx --studio` path selects GPUI in a fresh session with no trial
environment. A second launch forwards to the existing session.

This is a local development bundle. Keep it outside the managed
`~/.local/bin/linx` and `/usr/bin/linx` paths. The packaged updater
does not upgrade the bundle. Distribution requires a separate review
of runtime dependencies, notices and upgrade behavior.

### Wayland desktop trial

For private verification, use the staged client and
set `LINX_WAYLAND_ACTIVATION=1` on the guarded graphical primary as well.
The primary still needs `blood-control`, exclusive instance ownership and
a trusted absolute `LINX_BLOOD_CONTROL` path. The ordinary build uses
[the stock backend](console/activation_backend.blood). Neither path
changes the global toolchain or registers a second shortcut.

The primary holds Show until the console submits its first frame and
announces a live Wayland target. A hidden login starts no console until
Show. Login without a tray retains the minimized native fallback. A cold
map launch uses GPUI. Closing a Blood console releases the child. With
a tray, the next Show starts a fresh console on the same Link worker.
A missing handshake times out after four seconds. While the Blood window
initializes, the display socket can fill before its first read. During
that interval only the handshake deadline applies. The first HELLO starts
the usual 500 ms feed deadline. Subsequent successful display sends reset
that deadline. Duplicate HELLO messages have no effect. Legacy readers
without an activation channel still use the feed deadline from launch.
GPUI can take over a pending open after the child has been reaped. The primary remembers a
successful first frame even if the child closes between two primary
polls. This prevents a quick close from reopening a native console.
Tray Quit stops the owner,
joins the companion and shuts down the worker.

The [Rust handoff](../../app-core/src/link/map/guarded/client/shortcut/activation.rs)
and [Blood receiver](console/activation.blood) use an inherited, unnamed
Unix datagram pair. Only the descriptor number travels in
`LINX_ACTIVATION_FD`. The child restores close-on-exec before opening a
window. Every LXF1 header contains magic at 0, event at 4, target at 5,
two reserved zero bytes and a little-endian u64 at 8.

| Event | Direction | Meaning |
| --- | --- | --- |
| 1 | Child to primary | Live console after first presentation, target 1 and ID 0 |
| 2 or 5 | Primary to child | Show offer with or without a token, target 1 and increasing Show ID |
| 3 | Child to primary | Pull once for restored Show or the newly presented map (target 2) |
| 4 | Primary to child | Matching target and ID, followed by 1–4095 UTF-8 bytes without NUL |
| 6 or 7 | Child to primary | Queued or refused for that target and ID, with no token bytes |
| 8 | Child to primary | Before event 1 only, opt into ordered Show offers, target 1 and ID 0 |

The map ID counts consumed shortcut changes, including rejected presses.
A repeated parity bit alone cannot retrieve a token. With event 8, events
2 and 5 append the current Map count as a little-endian u64 at byte 16.
The display and activation sockets can deliver requests in different
orders. A newer map cancels a pending Show and ignores any older offer
already in transit. Older peers still use 16-byte offers. A new Show
dismisses a covering map before the console can pull its own offer. Each destination
rechecks the live surface. Dismissal, replacement, expiration and teardown
retire outstanding transfers. The sender removes its ticket before sending.
The receiver disarms before submitting and clears its buffer even on a
rejection. A setup failure can return an unsent token to GPUI. There is
no retry after transfer. Queued means only that a request was submitted.
Measure keyboard focus separately and keep Wayland protocol logging off.

After the desktop handshake, LXV2 byte 34 becomes 3. The guarded console
can propose Pause while running, Connect when paused or Retry during
reconnection. The [session handler](../../app-core/src/link/map/guarded/client/desktop.rs)
checks the rendered revision, phase, worker identity, graph lifetime and
deadline before using the normal Rust commands. A receipt requires the
published phase and matching graph. No session action grants undo. The
read-only viewer, older client and synthetic worker retain their prior
capabilities.

### Appearance preferences

The graphical primary restores light or dark mode, the Orbit or Minimal
Sound Map and the accent (Mint, Blue, Violet, Amber or Rose). The defaults
are dark, Orbit and Mint. The [settings owner](../../app-core/src/preferences/appearance.rs)
stores changes in `$XDG_CONFIG_HOME/linx/appearance` with the usual
`$HOME/.config` fallback. It writes only after an edit. Malformed files,
symlinks and competing changes are preserved. If saving fails, the change
lasts for the session and the UI reports that it was not saved. Auto-connect
uses a separate file. The demo, read-only viewer and benchmarks never save
appearance changes.

The opt-in desktop inherits `LINX_APPEARANCE_FD` for a single console
lifetime. The primary seeds the console before its first frame and collects
pending changes on close. The [Blood client](console/appearance.blood) and
[Rust peer](../../app-core/src/preferences/appearance/companion.rs) exchange
16-byte little-endian datagrams. Bytes 0–3 are `LXP1`. Byte 4 carries the
edit mask (1 theme, 2 layout, 4 accent) or the primary status (128 saved,
129 session-only). Byte 5 packs light mode in bit 0, Minimal in bit 1 and
the accent index in bits 2–4. Bytes 6–7 are zero. Bytes 8–15 carry the
edit sequence. The first snapshot uses zero. The primary merges only the
edited fields and echoes its current state. This channel has no activation
tokens or audio commands.

### Desktop settings

The [Rust primary](../../app-gpui/src/link_ui/settings.rs) supplies the
[Blood sheet](console/sheets.blood) with Connect on launch, Launch at
login, Background at login, automatic update checks and the update phase.
The read-only viewer's end of this socket has writes shut down. It cannot
change these preferences, check for updates or quit the primary. Without
a sender, the switches show dashes. Closing the viewer still leaves the
audio worker running.

Only an opted-in guarded desktop receives a writable peer. The Rust owner
uses its existing Link worker, autostart entry, updater and normal stop
path. **Quit LinX** stops routing and exits the primary. The window's
**×** only dismisses the window. **Check now** requests a release check.
Downloading, installation and relaunch remain with Rust.

Each console lifetime gets a private Unix datagram pair. The 16-byte
`LXS1` message is separate from the inventory, appearance and activation
channels. It contains no paths, links, tokens, IDs for audio objects or
free-form error strings.

| Bytes | Meaning |
| --- | --- |
| 0–3 | `LXS1` |
| 4 | Snapshot 0, connect 1, login 2, background 3, automatic checks 4, check now 5, quit 6 |
| 5 | Bits 0–3 are the four switch states. Bit 4 permits settings commands. |
| 6 | Idle 0, checking 1, current 2, available 3, failed 4, busy 5 |
| 7 | Last action succeeded or no result 0, failed 1 |
| 8–15 | Nonzero little-endian snapshot sequence |

Blood echoes the latest snapshot with only byte 4 changed. Rust checks the
entire record against current state. Background requires login and the
updater must be idle for another check. Each accepted request consumes
its sequence. The child waits for the next owner snapshot before enabling
further changes and never retries an action automatically. An inventory
refresh cannot acknowledge a settings change.

### Private focus test

[check-focus.sh](check-focus.sh) runs an ignored Rust test with a synthetic
worker and the staged desktop console. It creates a virtual KWin session,
private bus and temporary home. The [test issuer](focus-test.c) opens a
separate window, requests a fresh token on keyboard entry and sends it
through an inherited socket. It stays mapped until KWin takes focus away.
The test requires the corresponding Blood queue acknowledgement as well
as the issuer's keyboard leave. A newly mapped exclusive layer can already
take focus on its own.

Build the opt-in console as described above. From this directory, use
Cargo's reported test executable, including when using a shared build cache.

```bash
core_test=$(cargo test --manifest-path ../../app-core/Cargo.toml --locked --offline \
    --features blood-control,perf-harness,status-tray --lib --no-run \
    --message-format=json-render-diagnostics | python3 -c '
import json,sys
for item in map(json.loads,sys.stdin):
    if item.get("reason")=="compiler-artifact" and item.get("executable") and item["profile"]["test"]:
        print(item["executable"])')
./check-focus.sh "$core_test"
```

The test uses KWin, Wayland tools, a C compiler, libwayland-client,
xdg-shell and xdg-activation XML, a software Vulkan driver and wgpu-native.
Set `LINX_TEST_ICD` and `LINX_WGPU_DIR` when the local paths differ.
Keep protocol tracing off. No activation tokens are written to test logs.

### Private graphical primary test

[check-primary.py](check-primary.py) uses the same virtual KWin and private
bus. It supplies a StatusNotifierWatcher and GlobalShortcuts portal,
observes windows through a private KWin script and launches the
[ignored GPUI case](../../app-gpui/src/link_ui/private_desktop.rs).
The test runs the graphical primary with an in-memory worker and disables
update checks. Secondary processes use the same lock, socket and request
acknowledgements as a normal launch. Python needs dbus-python and PyGObject.

```bash
primary_test=$(cargo test --manifest-path ../../app-gpui/Cargo.toml --locked --offline \
    --features studio,blood-control,perf-harness --lib --no-run \
    --message-format=json-render-diagnostics | python3 -c '
import json,sys
for item in map(json.loads,sys.stdin):
    if item.get("reason")=="compiler-artifact" and item.get("executable") and item["profile"]["test"]:
        print(item["executable"])')
./check-focus.sh --primary "$primary_test"
```

The probe separately checks the primary's window owner, KWin's console
PID and the issuer's keyboard leave and return. The private portal assigns
Super+F9 and emits signals directly. It never binds a physical key.
The slow-start case delays execution of the real Blood client by 2.6 s,
preserving its PID and inherited descriptors. The primary publishes the
16-app fixture throughout the delay. The test checks the owning executable,
its parent, the first frame acknowledgment and a subsequent Show request.
The unresponsive-client fixture drains the feed without a desktop handshake.
The crash case checks the private child's executable, parent and start
time before terminating that child through its own Linux pidfd.

Two simultaneous second-launch connections use distinct Show and Map
tokens. The test pauses only its own primary long enough to queue both
frames, resumes it and requires both acknowledgements. It checks the
original Blood console and the GPUI fallback separately. A request with
an unissued token has to leave the issuer focused. A fresh token can
then restore the existing console. The fixture also checks startup
without the instance guard and with both companion modes requested.

### Private Settings test

Use the graphical primary test binary built above and the KDE
`fake-input.xml` protocol definition (version 5 or newer). The
[Settings runner](check-settings.sh) uses Bubblewrap, software Vulkan
and a private KWin instance. It requires the console built with the
Wayland activation adapter and uses the same shared build lock.

```sh
./check-settings.sh "$primary_test" "$kde_fake_input_xml" build/linx-console
```

The normal primary suite uses an isolated updater. This separate test
uses the real updater with a disposable configuration and no external
network. It closes and reopens the read-only monitor twice through the
private tray, verifies that one primary owns a single replacement each
time and checks that the replacement cannot issue settings commands.
It checks the offline failure path for **Check now**, the worker's auto-connect
value, reads back the temporary login entry and update preference,
then distinguishes dismissing Settings from quitting the primary.
All input stays inside the test compositor.

### Private Wayland fallback and input tests

Both scripts use Bubblewrap with their own PID, network, device and
filesystem views, software rendering and virtual keyboards. Use the
release console from the Wayland desktop trial. As above, get `core_test`
from Cargo. The two compositors serve different purposes.

```sh
./check-cage.sh "$core_test"
./check-input.sh /path/to/wlroots/protocol/input-method-unstable-v2.xml
```

[Cage](check-cage.sh) needs Cage, wlrctl, wtype and wayland-info. It
checks the actual registry for absence of layer shell and activation.
The guarded worker must keep both original tokens for native fallback.
The standalone window must open one active, confirmed fullscreen Sound
Map, dismiss on Escape and do so again with focus back on its opener.

The [picker test](check-input.sh) needs Sway, swaymsg, wtype, wl-paste,
wayland-info, a C compiler, Wayland development files and wayland-scanner.
For a local Sway binary, `LINX_WLROOTS` can point to its matching shared
library. The [input method](input-test.c) uses the wlroots v2 input-method
protocol on the compositor side. Blood uses v3 text input on the client
side. The test commits a replacement for a preedit, then types a dead
acute accent followed by e. It checks both results on the private clipboard.
No host input method, clipboard or display is accessible in the sandbox.

### Private Orca test

```sh
LINX_WAYLAND_ACTIVATION=1 ./run.sh --test-reader
```

This checks and lints the console, builds a temporary release with the
[Linux reader adapter](adapters/atspi.blood) and runs the offline demo.
The staged workspace grants `plasma.atspi.Host` to the window code.
Each window observes input, publishes its committed scene, honors the
bridge's poll deadline and closes its bridge before releasing the window.
The [regular build](console/access_backend.blood) still uses Blood's
standard input loop. Use `--build-reader` to retain the tested binary as
`build/linx-console-reader`. Both modes leave `build/linx-console` and its
manifests alone. The activation flag matches the desktop trial's build configuration.
The test itself runs on X11.

The [sandbox](check-reader.sh) uses Bubblewrap, a private Xvfb display,
test settings, software Vulkan, separate D-Bus and AT-SPI services,
Orca, Speech Dispatcher, eSpeak NG and an ALSA null sink. It needs the
local Plasma Linux AT-SPI package and compiler wrapper, ATK 2.50 or later,
ATK Bridge, GIO, X11 and XTest development files, GCC, pkg-config, Python
with PyGObject and Atspi 2.0, xdpyinfo and Mesa lavapipe. It assumes the
Fedora service paths. `LINX_WGPU_DIR` overrides the wgpu-native library
directory. The sandbox has no access to the desktop or audio devices.

The [test client](check-reader.py) checks the focused control against
new synthesis commands for each keyboard action. It checks gain readback
on adjustment and refocus, mute state, picker search and the filtered Firefox route.
It opens and dismisses Sound Map twice, switches layouts and checks
that both frames and the application disappear on close.
Only commands sent to the synthesizer count. No PCM is saved or checked.
The test cannot establish audibility or intelligibility.

This test requires Plasma's Linux toggle bridge. The first Mute control
must expose a toggle button with the pressed state. Orca must send
“pressed” on Space and “not pressed” on Enter. On each refocus the
test checks the control name and the combined role and state phrase.
It rejects missing, duplicate and contradictory announcements.

The launcher copies the complete Plasma `linux/atspi` directory and
checks its staged `slider.h` for `PLASMA_ATSPI_SLIDER_VALUE_V1 1`.
If the marker is missing, point `PLASMA_DIR` at a checkout with native
slider support. The ordinary build and headless tests still work without
the bridge. They keep the channel name and formatted value separate
on Blood's button representation.

The bridge must expose Link Out and Link 2 Out as sliders with their
channel names, numeric range from −60 to 0 and current dB values. The
test compares the AT-SPI Value text with the expected display string.
Each of 11 keyboard adjustments on Link Out must produce one correct
value announcement. Home must reach Silent, Up must then reach −59 dB
and End must reach 0 dB. Each is checked again on immediate refocus.
The test restores the initial −6 dB. The desktop bridge reports committed
values and keyboard events still go through the actual Plasma slider.

Orca 50.3 adds “−10 percent” after “−6 dB” on focus. The sandbox loads
the [LinX application script](../../integrations/orca/README.md) in its
private Orca profile. It omits the derived percentage for gain faders.
The test rejects extra percentages on focus, refocus and adjustment,
and checks that the actual slider stays determinate with its signed range.
The desktop's Orca configuration is untouched.

[Sound Map](console/map_access.blood) exposes each app's full name,
route and selection state in Orbit and Minimal. Keyboard control stays
on the shared input plane. The test adapter announces the focused app,
route, level or mute, position and selection. The test checks all four
graphics and counts speech commands for arrows, Space, a move to Speakers
and Ctrl+Z back to Link In 1 in both layouts.
Animation and meter changes must not repeat the announcement. Individual
graphics have no separate AT-SPI action.

### Private PipeWire graph test

[check-graph.sh](check-graph.sh) runs an ignored
[Rust integration case](../../app-core/src/link/map/guarded/client/private_graph.rs)
inside Bubblewrap. It starts a private D-Bus session, PipeWire, WirePlumber
in the policy profile and three silent stereo streams across two apps.
The sandbox has its own home, runtime, network, PID namespace, empty sysfs
and private device tree. It cannot see the session's audio server or USB
devices. The test uses the production Rust worker and native writer. A
test-only counter can fail one selected metadata write. The Rust test peer
uses the actual LXV2 and LXC1 socket pairs, checks saved placements, and
checks both channels of every stream independently with `pw-link`.
It also moves Voice with an independent `pw-metadata` client, temporarily
adds a second Voice stream and issues a competing volume change through
the ordinary GPUI command path.

Run from this directory on Fedora x86-64 with Bubblewrap, user namespaces,
D-Bus tools, PipeWire tools, WirePlumber, Python 3 and the Rust development
dependencies. The test starts its own services.

```bash
graph_test=$(cargo test --manifest-path ../../app-core/Cargo.toml --locked --offline \
    --features private-graph-test --lib --no-run \
    --message-format=json-render-diagnostics | python3 -c '
import json,sys
for item in map(json.loads,sys.stdin):
    if item.get("reason")=="compiler-artifact" and item.get("executable") and item["profile"]["test"]:
        print(item["executable"])')
./check-graph.sh "$graph_test"
```

For the window checks, build the [console](#local-trial) first, then run
`./check-graph.sh "$graph_test" --console`. This repeats the graph cases
and opens the Blood child on the same worker. The X server, software
rendering and input helper run inside the sandbox. This mode needs Xvfb,
xdpyinfo, Mesa lavapipe, GCC, X11 and XTest development files, the local
Plasma checkout and wgpu-native. Set `PLASMA_DIR` and `LINX_WGPU_DIR` to
override their locations. It exercises the primary's shortcut entry point
directly, leaving the desktop binding alone.

After the worker and private graph stop, a [window test](../../app-core/src/link/map/guarded/client/private_graph/window.rs)
uses the same display with synthetic LXV2 frames and controlled receipts.
This lets the test reorder rows during a grab, delay a reply past a newer
view and interrupt the feed without closing the sockets. A separate
read-only viewer exercises map, mixer and picker input.

### Validation

On 2027-01-01 the console moved to Blood 0.0.30 (SDK `c28f0905`) with
Plasma UI 0.5.0 (`6f64ae65`). The patched host files didn't change, and the
release build is byte for byte the same as on Blood 0.0.29.

On 2026-12-31 the console moved to Blood 0.0.29 (SDK `e81cbcb1`) with
Plasma UI main (`4fbe069e`). All four patched host files and the two GPU
files changed, so their hashes were reviewed and pinned again. Blood now
draws color emoji with a separate pipeline, which the optional
[device sharing](adapters/map_device.inc) also retains. The
[milestone table](../../docs/blood-milestones.md#evidence-and-handoff)
lists the checks that passed.

On 2026-12-30 the console used Blood 0.0.28 (SDK `c3b7430d`) with
Plasma UI 0.3.0 (`dccb42dd`). Blood moved the Wayland service to
`pkg/ui/wayland.blood`. The activation extension stays under `pkg/ui/window`.
Both files are in the build manifest. The console, benchmark and map checks
passed with zero lint findings. All 151 console tests passed with Wayland
activation on Fedora 44 and inside Debian 13. The Debian viewer required
glibc 2.38. The seven meter tests passed on Fedora.

On private Xvfb, switching Dark → Light → Dark restored the original Settings
image byte for byte. The private Orca checks passed with the LinX speech
script. On private Sway, the picker copied both the
committed search text and the composed accented character in three runs.
The test sends each Ctrl shortcut in a separate `wtype` invocation because
Blood's Linux shortcut handling can remap the second key in a sparse keymap.

On private KWin, all 19 primary window checks passed with the default
renderer and again with Sound Map GPU sharing enabled. The staged Fedora
release bundle passed five startup and fallback checks using a disposable
home. These checks used software rendering and no physical Studio.

On 2026-12-27 Blood 0.0.25 (SDK `427981f4`) with Plasma `285ed251`
passed check and lint. All 127 console tests passed in each configuration
with activation off, activation on and activation plus GPU reuse. The
Linux UI sources matched the previous SDK byte for byte. All existing
host source hash checks remain in force.

Before the wait change, the paused mixer woke five times on private Xvfb
in ten seconds. It presented zero frames but used 142,101 ns of process
CPU. After the change, the release console `e5674031` on private Xvfb and
headless Sway used zero measured process CPU time, presented zero frames
and had zero poll timeouts in ten settled seconds per backend. Both runs
presented 31 frames in the first measured second after resuming. These
measurements cover the paused synthetic mixer. A live feed has separate
deadlines.

Earlier on 2026-12-27 the staged Blood 0.0.24 console passed check, lint and
122 tests. In both map layouts the new cases covered single, extended,
box-selected and Everything drags through drop and Undo, Escape, pointer
cancel and device removal. On private Xvfb, a presentation counter recorded
31 frames in one second in active Orbit. After settling, Minimal and unlinked
Orbit each presented zero frames over five seconds with 20 poll timeouts.
Undo resumed animation with 30 presentations in one second. All five
measurement intervals had zero failed presentations. These measurements
used synthetic signals and software rendering.

The KWin primary passed 18 cases including simultaneous Show and Map,
focus denial and recovery, instance ownership and conflicting modes.
Cage 0.3.1 passed both fullscreen cycles and declined the guarded desktop
handshake without consuming either request. On headless Sway, the
Applications field showed underlined `fir` without filtering the four
apps, then showed one match on the `Firefox` commit. The private
clipboard returned exactly `Firefox` and `é` in sequence.

An earlier Blood 0.0.24 console passed 121 tests and
clean check and lint. PipeWire 1.6.12 and WirePlumber 0.5.19 confirmed
group and default changes, undo, app and output gain, mute and the
silent stop. Link 1–4 and Studio requests were refused without hardware.
The peer exercised an expired request, delayed links, a late change after
timeout, first and second metadata failures, an unsuccessful placement
save followed by a successful save, companion replacement, Pause,
failed Connect, Retry and server loss mid-write. An unconfirmed change
could alter links without earning persistence or undo. No timed-out move
was automatically submitted again.

An external Voice move updated the badge and invalidated the pending
group drop and Undo. Neither stale action wrote metadata. A Music-only
Undo left an unrelated Voice move intact. When a second Voice stream
joined, the old 25% edit was rejected and a fresh 65% edit reached both
streams. Removing the extra stream retired the group identity again.
A competing 75% Music edit superseded a delayed 35% receipt without
losing route Undo.

In the private 1280 × 800 Xvfb window, one wheel notch moved both Music
streams from 100% to 95%. Middle-click toggled their mute. Voice stayed
at 100% and unmuted. Shift+6 moved Everything and Ctrl+Z restored the
original default and links. A shortcut during drag canceled the gesture
before any write. Closing the map after submission let the write finish
while hidden. Reopening the map allowed undo on that same companion.
Closing the entire Blood console mid-write and launching a new one kept
the same worker and graph. The previous request settled without granting
the replacement undo. Its first new request used sequence one and restored
the original default and all six playback links.

The synthetic window kept Music selected across a reorder, refused Undo
after a late receipt, canceled a grab on page change and sent an explicit
Everything request from the output-only page. Feed loss ended the session.
Read-only input emitted no requests. At 660 × 470 both themes showed the
horizontal local fader and four distinct synthetic stereo returns. Audio
tests used silent streams and null sinks. Audible behavior, hardware
latency and physical return levels still need an attended check.

The normal Linux build exposed no LinX tree to Orca. A separate temporary
build using Plasma's optional AT-SPI bridge registered the mixer, picker
and Sound Map. On private Xvfb, Orca reported the gain in dB and the
mute state. It also read the search entry and the selected app's route.
Initially, faders were announced as buttons and only the map instructions
were exposed. The [updated private test](#private-orca-test) covers native
slider roles, individual apps and keyboard announcements. The normal
launcher still leaves the bridge disabled.

Earlier on 2026-12-27 the staged Blood 0.0.24 desktop passed 116 tests. The
paired LXV2 worker and release console ran on private software-rendered
displays. On Sway, the monitor cleared stale inventory during an interrupted
feed and recovered. The synthetic trial confirmed a pointer drag to Link
In 4 and Ctrl+Z restored the inventory. The guarded companion restored
Light, Violet and Minimal before showing the first window. Dark, Amber
and Orbit survived a close and reopen on the same worker. Separate file
fixtures verified persistence and conflicts.

Xvfb exercised the 660 × 470 picker, read-only browsing and map dismissal.
The Xwayland panel covered the private 1280 × 800 output, showed the
mixer underneath and returned to it on Escape. When Sway forced a
735 × 481 panel at (45, 55), LinX replaced it with one opaque 1280 × 800
fullscreen window. Temporary test builds skipped layer-shell negotiation
on private Sway. The standard Wayland window reached fullscreen. A
separate fixture suppressed the request to simulate refusal and left
only the console with a visible error. The later Cage test used a
compositor without layer shell and the unmodified release executable.

The private KWin primary exercised hidden login, tray and secondary
Show on new and existing Blood consoles, Map from both paths and the
shortcut, reversal during dismissal, keyboard return and dismissal
while paused. Closing the console and reopening it retained the primary.
With no console, the native map opened and returned keyboard focus.
Losing the Blood process during a shortcut opening returned focus and
the same primary could launch the console again.
The test also covered portal denial, missing bindings, wrong sessions,
session closure, failed spawn, handshake timeout, tray loss, minimized
login without a tray, native restore and Quit. Live routing and the
system portal's permission dialog remain untested.

The following observations are from the earlier LXV1 build, before the
drag motion and identity changes described above.

An isolated 1280 × 800 Sway session with software rendering exercised three
open/close cycles, drag and drop, switching views and keyboard focus return.
Changing the desktop color behind the idle map changed the composited pixels
without another LinX presentation. With synthetic peaks, Orbit presented
roughly 30 frames per second. Separate two-second checks recorded zero frames
in Minimal, with every app unlinked and with the mixer paused. This check
covers the older Wayland layer path on Sway. Hardware GPU behavior and
synchronization with live music remain unverified.

The tests exercise both sizes and themes, the real Plasma input handlers,
gain validation, pause and return independence. See the separate
[Orca checks](#private-orca-test) and
[paired mixer measurements](#paired-mixer-and-picker-benchmarks) for reader
and application-level comparisons.

## Headless measurement

`--bench` builds a separate release entry point in the disposable workspace.
It warms up for 20 ticks, then measures 1,000 complete 840 × 548 scene updates
with Blood's fake shell. It includes generation of the synthetic readings,
meter smoothing, all four channel strips, layout and the accessibility tree.
The reported allocations are Blood heap counters for the measured interval.
The clock advances by 33 ms per tick without sleeping. No display server,
native text rendering, GPU work or frame presentation is timed.
The same command then measures 1,000 captured moves per map layout through
the scene input handler, alternating between the two synthetic devices.
Each move includes a 33 ms synthetic pulse update. The benchmark checks
the release, post-drop animation deadline and paused idle state. It also
fails if either layout uses the Blood heap during the 1,000 warmed moves.
The [drag footer](console/map_motion.blood) keeps a label for each target
visited during that grab. The two initial formats happen during warmup.
This headless path uses fallback app labels and excludes native icon uploads.

### Matching the Rust map inventory

In a private benchmark session, the GPUI `perf-harness` build accepts
`--benchmark --scene map-active --apps 4 --seconds 5`. Use `map-idle`
for the corresponding idle check. With four apps, these scenes and
`drag` keep full drawing enabled even on a software renderer. Require
`fixed_full_map=true`, `light=false`, four apps and two outputs in the
result. An active run must also render during the measurement interval.
List scrolling still requires 16–64 apps. The ordinary LinX desktop
retains its normal drawing policy.

### Paired Sound Map benchmarks

From this directory, use a release build with the Rust performance harness.
The [launcher](run.sh) builds a separate [Blood executable](compare/map.blood)
in its temporary workspace. Neither side opens the normal mixer. The runner
keeps the shared Blood lock until the comparison finishes.

```bash
set -eo pipefail
gpui=$(cargo build --manifest-path ../../app-gpui/Cargo.toml --locked --offline \
    --release --bin beacn-linx-gpui --features studio,blood-control,perf-harness \
    --message-format=json-render-diagnostics | python3 -c '
import json,sys
for item in map(json.loads,sys.stdin):
    if (item.get("reason") == "compiler-artifact" and item.get("executable")
            and item["target"]["name"] == "beacn-linx-gpui"):
        print(item["executable"])')
./run.sh --check-map
./run.sh --compare-map "$gpui" --rounds 2 \
    --scenes map-active map-idle map-minimal map-drag
```

The [sandbox](compare/run.sh) needs Bubblewrap, D-Bus, Python 3 with
Pillow, Sway, swaymsg, swaybg, grim, a C compiler, Vulkan layer headers
and Mesa's x86-64 lavapipe ICD. The optional drag scene also needs
Wayland client development files, wayland-scanner and the wlroots
virtual-pointer XML. Set `LINX_POINTER_XML` to its absolute path if
outside the system wlr-protocols installation. As in the picker test,
a local Sway may require `LINX_WLROOTS`. Put its executable directory
on PATH. The normal Rust and Blood launchers remain separate. No user
display, session bus, device, settings or audio graph enters this test.

The [runner](compare/measure.py) starts one application at a time on the
same private 1280 × 800 Sway output. Even rounds reverse their order.
A fresh home and caches are used for each client. The four apps use
initials, with the same volumes and assignments on the same solid
desktop. Both use their full dark drawing paths. The designs, gradients,
effects and layout geometry still differ. The Rust process includes its
in-memory fixture thread. The Blood process generates the signal in its
UI loop. Neither run includes a live Rust worker or the compositor in
its process measurements.

- Active Orbit uses the [demo signal](console/model.blood) and the
  [Rust equivalent](../../app-gpui/src/perf_harness.rs) at 33 ms intervals.
  The runner checks four smoothed levels at ticks 1, 16, 45 and 90 to
  within 0.00002. Each UI schedules its own frames, so a slower UI can
  skip ticks. The timestamps do not align individual screenshots.
- Idle Orbit and settled Minimal must show no autonomous motion and
  submit no frames during the measured interval. The first is paused.
  Minimal keeps the assigned apps but has no flowing cables at rest.
- For drag, a [virtual pointer](compare/pointer.c) picks up Firefox in
  idle Orbit and moves it to a common starting point. It then issues
  20 moves 240 ms apart. The test checks the badge's departure and
  arrival, requires exactly one submission per timed move and releases
  after sampling. This is a spaced input test. It does not model rapid
  mouse motion, routing latency or a physical pointer.

After warmup the runner measures five seconds per client. It writes
`build/map-comparison/results.json` after all pairs succeed, with binary
hashes, per-run readings and a summary. The directory also contains
private screenshots and logs. CPU is total client CPU time divided by
wall time, with 100% representing one fully occupied logical CPU. PSS
is proportional memory from three samples per run. Its summary uses the
median of the per-run medians. Main-thread voluntary context switches
are recorded separately from CPU time. They do not count all wakeups.

The [test-only Vulkan layer](compare/present.c) timestamps successful
`vkQueuePresentKHR` returns using the same monotonic clock as the pointer.
It is scoped to one instance, device and swapchain per test client.
Reported drag delays span the virtual input request through the return
from the presentation call. The summary uses a median and nearest-rank
p95. Neither a successful submission nor this delay establishes physical
display timing. Software Vulkan CPU costs include rasterization. These
results cannot establish GPU usage or isolate language performance.

### Wayland presentation and scheduler measurements

Use the same Rust harness and private Sway setup as the
[paired map comparison](#paired-sound-map-benchmarks). These options apply
to the single-window trials. Neither probe runs in the desktop application.

```bash
./run.sh --compare-map "$gpui" --feedback --rounds 2 --scenes map-drag
./run.sh --compare-console "$gpui" --feedback --rounds 2 --scenes picker-scroll
./run.sh --compare-map "$gpui" --feedback-control --rounds 2 --scenes map-drag
./run.sh --compare-map "$gpui" --resumes --rounds 2 --scenes map-idle map-minimal map-active
```

`--feedback` needs the stable Wayland presentation-time XML. The launcher
checks wayland-protocols and Qt 6, or uses `LINX_PRESENTATION_XML` if set.
The [Vulkan probe](compare/feedback.inc) binds `wp_presentation` on a private
queue at surface creation. It requires the compositor to use the same
monotonic clock as the pointer helper. Each call to present requests
feedback for the next buffer on that surface. The compositor supplies
the timestamp, so dispatching the response later does not extend the
measured delay. No synchronous round trip runs in the sampling loop.

Use only one of the two spaced input scenes. The runner matches callbacks
by submission ID and requires one successful call and one presented buffer
per input before the next request. Missing, duplicate, discarded or
ambiguous samples invalidate the trial. The report preserves the original
Vulkan return times and adds `presented_ns` relative to the sample start,
`presentation_flags`, `pointer_to_present_ms`, `present_median_ms` and
`present_p95_ms`. A buffer can be presented before the call returns.
These times end at the virtual output. They exclude a physical mouse,
display scanout and pixel response.

For a within-run control, `--feedback-control` requests feedback for two
of every four calls on the same surface. Each timed trial has ten requests
of each kind. The report pairs each Vulkan return delay with the boolean
`feedback_requested` and gives the two groups' medians. It rejects
missing feedback for a measured call and unexpected feedback on a control
call. Both groups share queue setup, dispatch and any effects carried over
from the previous frame. This checks for a large difference in submission
delay associated with a feedback request. It cannot isolate the total cost
of the probe or supply presentation times for the control frames.

`--resumes` uses [Linux perf switch records](compare/switches.c) for the
test child's main thread. It requires per-task user-space perf access and
support for `PERF_FORMAT_LOST`. The runner stops on denied access, lost
records or an unmatched resume. It makes no system configuration changes.
It counts returns to the CPU after non-preempted switch-outs and reports
returns after preemption separately. The switch-in must occur during the
sample. A thread already asleep at the start can contribute a resume if
the probe saw its switch-out during warmup. This measures scheduling of
one thread. It cannot identify the source of a wakeup or count all worker
threads, system interrupts or CPU power-state exits.

The launcher adds `-feedback`, `-feedback-control` or `-resumes` to the evidence directory
before any `LINX_COMPARE_TAG` suffix. Keep timing and scheduler runs
separate when comparing the costs of instrumentation.

### Paired mixer and picker benchmarks

With the release GPUI binary and private tools from the
[Sound Map setup](#paired-sound-map-benchmarks), run these checks from
the same directory. The console suite needs the virtual pointer tools.
It writes to `build/console-comparison` so the earlier map report and
screenshots survive a console run.

```bash
python3 -B compare/test_measure.py
./run.sh --compare-console "$gpui" --rounds 2
```

- `mixer-active` uses the same four assigned apps and strip gains in
  both clients. A synthetic signal feeds the regular meter path for
  four stereo sends and four independent stereo returns. The Rust
  fixture supplies readings in the UI refresh loop, without opening
  a native mailbox. Both use a 33 ms signal clock and keep their own
  frame scheduling. Each strip must change visibly during warmup.
- `mixer-idle` keeps the strips in view with no incoming readings.
  Both it and the active case replay a reference trace before startup.
  At ticks 1, 16, 45 and 90, compare both channels of peak, RMS and
  hold on all eight pairs, allowing up to 0.02 dB after rounding.
  This tests the smoothed values at fixed times. Frames can land at
  different points in the trace.
- `picker-scroll` uses the all-apps view with 32 playing apps. Blood
  reads eight synthetic LXV2 pages. Rust opens its channel-zero
  application manager. The runner checks names, order, playback and
  routes, sends ten downward wheel steps followed by ten upward steps
  240 ms apart, and checks movement and return to the top. The same
  private pointer drives both clients. Blood advances one row per
  step and GPUI tracks a pixel offset. The number and styling of
  visible rows differ.

Restrict a run with `--scenes mixer-active mixer-idle` or
`--scenes picker-scroll`. The JSON includes relative input and
Vulkan return times in nanoseconds. The same CPU, memory, renderer
and latency limits apply as for the map tests above. If interrupted,
`incomplete.json` contains only finished trials. The runner removes it
after writing the full report.

To investigate renderer cost, add `--threads`. This uses a separate
`build/console-comparison-threads` directory. Just outside the regular
sample interval, the runner reads each thread's Linux `schedstat` runtime.
It matches thread ID and start time at the two boundaries. It separates
the main thread from threads named `llvmpipe-*` and other helpers. The
main thread can also run driver code. Counts can differ from the process
total due to timing, rounding or short-lived threads. Check
`unmatched_threads` before interpreting these readings.

### Mixer rendering cost

Run the Blood-only profile from this directory with the same private
Sway and software Vulkan tools. It requires neither the GPUI executable
nor a virtual pointer. Give each revision a different evidence tag.

```bash
python3 -B -m unittest discover -s compare
LINX_COMPARE_TAG=baseline ./run.sh --profile-mixer --rounds 2
```

The launcher builds two temporary releases. The second calls
`Ctx.begin()` at the end of the **staged** Plasma Level painter, clearing
its strokes while preserving canvas size and layout. Both use the
ordinary 33 ms sample clock. No installed SDK or Plasma files change.
The [sampler](compare/measure.py) runs three cases in reverse order on
alternate rounds.

| Case | What reaches the screen |
| --- | --- |
| `mixer-active` | The normal mixer with moving meters |
| `mixer-fixed` | A full redraw showing the same values from tick 45 each time |
| `mixer-no-ink` | The mixer without meter strokes, with the same faders, labels and tick marks |

Each five-second sample must have 148–154 successful submissions and
complete thread accounting. The sampler checks motion, the reference
meter trace, absence of ink on all eight vertical and four horizontal
meters, and equality of every pixel outside their bounds. Compare
`thread_ms_per_submit.llvmpipe` in
`build/raster-comparison-baseline/results.json` with the same field
under the next tag. This is summed software worker CPU time. Compare
the two `blood-mixer-fixed.png` files for visual changes independently
of timing. Use the [paired benchmark](#paired-mixer-and-picker-benchmarks)
for the subsequent comparison with Rust.

### Paired Sound Map reopening

Use the GPUI release binary and private Sway tools from the
[paired setup](#paired-sound-map-benchmarks), including the virtual
pointer dependencies and Wayland server development headers.

```bash
python3 -B -m unittest discover -s compare
LINX_WAYLAND_ACTIVATION=1 ./run.sh --compare-reopen "$gpui" --rounds 2 --cycles 8
```

This builds a temporary copy of the regular Blood application with
[its own window loop](console/main.blood). The runner starts it in
offline mode. Rust uses the four-app `map-reopen` performance fixture.
Both mixers begin with their meters moving. The test hides the system
icon directory so both maps use initials. A private pointer clicks
the Sound Map button on each mixer, then clicks the same empty spot
on Orbit one second later. Each cycle lasts two seconds. The second
round reverses the client order with fresh processes and home directories.

The [server observer](compare/layers.c) runs in the private headless Sway
process. It records the owning process, a fresh number for each surface
lifetime, the surface type and monotonic event times. It ignores empty
setup commits. The [runner](compare/reopen.py) checks that each click
creates one new overlay and that it keeps drawing after the entrance
fade. Every close must destroy the overlay and leave the original mixer
drawing in the same Sway container. The runner also compares the restored
header and checks for a clear desktop after each process exits. At
1280 × 800 it checks that the Rust Close glyph fits in the header.
For Blood it measures whether the mixer's Link 4 Out lettering remains
visible at reduced contrast through the overlay on every opening.

The report under `build/reopen-comparison` keeps raw cycle measurements
and separates first openings from subsequent openings. Opening time
runs from the virtual button release request until Sway receives the
first overlay commit carrying a buffer. That buffer can be transparent
during the fade. Closing time ends at destruction of the overlay surface.
These are compositor events. They do not measure scanout, the end of the
fade or physical input latency. The test measures process CPU, proportional
memory and open file descriptors in the client. A short sequence cannot
establish long-term memory stability.

To preserve earlier reports and screenshots, set `LINX_COMPARE_TAG`
to a short label using lowercase letters, digits and hyphens. For
example, this writes a separate `build/reopen-comparison-long` report.

```bash
LINX_COMPARE_TAG=long LINX_WAYLAND_ACTIVATION=1 ./run.sh --compare-reopen "$gpui" --rounds 1 --cycles 20
```

#### Sound Map device reuse and first-frame timing

The two switches below apply only to the private staged host. Neither
changes the shared SDK, Plasma or the default build. Use the same Plasma
package, GPUI release and graphics library for both sides. See the
[NVIDIA prerequisites](#optional-nvidia-worker-comparison) and the
[private library setup](#testing-smaller-gpu-memory-pools) first.
Omit `LINX_COMPARE_HINT` to use the stock library.

```bash
(
    export LINX_WAYLAND_ACTIVATION=1 LINX_COMPARE_NVIDIA=1 LINX_COMPARE_HINT=memory
    LINX_COMPARE_STARTUP=1 ./run.sh --compare-reopen "$gpui" --rounds 1 --cycles 6
    LINX_COMPARE_TAG=control ./run.sh --compare-reopen "$gpui" --rounds 2 --cycles 6
    LINX_MAP_GPU_REUSE=1 ./run.sh --compare-reopen "$gpui" --rounds 2 --cycles 6
    python3 -B compare/reuse.py
)
```

The final [summary command](compare/reuse.py) needs all three NVIDIA
MemoryUsage reports. It checks the GPUI and library hashes, driver,
run order, cycle counts, device markers, saved transparency and timing
data. It compares the two uninstrumented runs. Skip this command for
stock-library checks. Keep the launcher's Plasma package digest with
each result to verify that the two releases used the same package.

The [timing probe](compare/startup.py) checks the Blood 0.0.30 renderer
hash before inserting monotonic timestamps. It logs once after the first
successful present per window. The sampler matches the mixer and each
fresh overlay to Sway's clock and lifetime. Each cycle's `startup_ns`
holds cumulative offsets from layer creation. The last offset ends at
the first buffer commit. The return from the asynchronous present call
can fall on either side of that event, so `present_call_ns` is separate.
The initial opening is excluded from the warm medians. The timing probe
and reuse switch require separate runs.

The [staging script](adapters/stage_map_gpu.py) marks only a Wayland
layer-shell overlay opened by the mixer. The [parent lookup](adapters/map_parent.inc)
consumes the generation-checked mixer handle once on the UI thread.
The [device adapter](adapters/map_device.inc) requires the same instance,
a live device and a compatible surface and view format. On refusal the
ordinary renderer setup runs. A shared map retains the device, queue,
adapter, loss flag, shader, layouts and pipelines. It owns its own
surface, transparency, swapchain, text, atlas, images and draw buffers.
Normal window destruction drops the references. The comparison checks
one sharing marker per opening and, with the private library, exactly one
device request per mixer process. Reports use separate `-startup`,
`-control` and `-reuse` directories. See the
[measured results](../../docs/blood-milestones.md#sound-map-device-reuse-2026-12-27).

For a local check, use the test executable from the
[private graphical primary test](#private-graphical-primary-test).
The primary test builds a temporary activation-enabled console, leaving
`build/linx-console` untouched. It checks actual sharing on shortcut,
tray and second-launch Map requests in virtual KWin.

```bash
mkdir -p build
clang -std=c11 -Wall -Wextra -Werror -fsanitize=address,undefined -g \
    compare/test_map_device.c -o build/test-map-device
build/test-map-device
LINX_MAP_GPU_REUSE=1 LINX_WAYLAND_ACTIVATION=1 ./run.sh --test
LINX_MAP_GPU_REUSE=1 ./run.sh --test-primary "$primary_test"
```

### Full desktop and worker comparison

Use the GPUI release command and private Sway dependencies from the
[paired setup](#paired-sound-map-benchmarks), plus the Wayland server
development headers and Plasma activation adapter. The launcher stages
the ordinary Blood console with activation enabled. No pointer is needed.

```bash
python3 -B -m unittest discover -s compare
./run.sh --compare-worker "$gpui" --rounds 2
```

The [private desktop entry point](../../app-gpui/src/link_ui/worker_benchmark.rs)
uses the same single-instance primary and synthetic Rust LinkWorker
in both cases. In the Rust run the primary displays the GPUI mixer. In
the Blood run the primary starts one console through its regular
[guarded bridge](../../app-core/src/link/map/guarded/client.rs). The
test sends no control requests. Both see four assigned applications,
two local outputs and the grouped Studio output. The private bus has
no shortcut portal or tray host. Update checks are off.

- `worker-active` publishes the same synthetic stereo envelopes every
  33 ms to four send and four return [mailboxes](../../src/metering.rs).
  Each UI consumes the latest readings through its normal path. Timing
  can differ between the producer and either UI. The test checks the
  eight final sequence numbers and visible movement in each strip's
  sends and return. It also checks the four colored Blood fader rails.
- `worker-idle` leaves all eight mailboxes empty and stays connected.
  No new mixer buffers may reach Sway during the sample. Desktop services
  and the Blood feed can still do work between frames.

The [sampler](compare/worker.py) takes five seconds of measurements
after warmup. It checks the process tree and executable identities at
both boundaries and at three memory samples, verifies the owner of the
1280 × 800 mixer, and checks surface destruction and process exit. A
GPUI fallback in the Blood run fails the test. The [Sway observer](compare/layers.c)
counts new buffers committed to the mixer. These counts have a different
endpoint from Vulkan submission times and do not measure scanout.

`build/worker-comparison/results.json` records each process and the sum.
Each trial also reports the elapsed time from spawning the primary to
mixer creation, the first Sway buffer and the first observed
`WORKER_READY` line. Readiness is sampled every 20 ms and may precede
the compositor event. A slow launch logs private process identities,
CPU ticks and surface activity. The primary's six-second deadline and
the checks for fallback and replaced processes remain in force.
CPU uses Linux process ticks across all threads. The main and renderer
thread readings are supplemental. Sum simultaneous PSS values before
taking the per-run median, then take the median across runs. Separate
medians need not add up to the median of the sums. Services outside the
LinX process tree are excluded. The default uses Mesa software Vulkan
and a Pixman compositor.

#### Optional NVIDIA worker comparison

To use the same worker workload with hardware Vulkan and a GLES2
compositor, run on a single NVIDIA adapter with the x86-64 NVIDIA ICD
and `nvidia-smi` installed.

```bash
LINX_COMPARE_NVIDIA=1 LINX_COMPARE_TAG=wayland ./run.sh --compare-worker "$gpui" --rounds 2
```

The worker and Sound Map reopening suites accept this option. The sandbox gives the driver
access to `/dev/dri/renderD128`, `/dev/nvidia0`, `/dev/nvidiactl`,
`/dev/nvidia-uvm`, `/dev/nvidia-modeset` and read-only driver metadata.
With driver 620.85.02 even a headless Wayland client needed the modeset
node to present. Sway still uses its own virtual output. The sandbox
excludes DRM card nodes, desktop sockets and sound devices.

The sampler checks the mixer owner's NVIDIA handle, rejects active
llvmpipe rendering and requests five samples from `nvidia-smi pmon`
per trial. The example writes `build/worker-comparison-nvidia-wayland/results.json`.
Each process's `nvidia` array keeps only its own readings. The driver's
`fb` column is framebuffer memory in MB. Keep it separate from Linux
PSS in MiB. Missing `sm` or `mem` utilization readings are JSON `null`
and cannot establish idle or active GPU load. Neither mode measures
physical display timing or live audio processing.

Only the worker suite supports the Vulkan allocation trace. It needs
the Vulkan loader layer headers.
Run it separately from the timing test.

```bash
LINX_COMPARE_NVIDIA=1 LINX_COMPARE_ALLOCATIONS=1 ./run.sh --compare-worker "$gpui" --rounds 1
```

This produces `build/worker-comparison-nvidia-allocations/results.json`.
The [private layer](compare/allocations.inc) records successful
`vkAllocateMemory` calls and matching frees in the mixer process. Only the
test clients load it. The sampler discards device handles. It saves block
sizes, Vulkan memory type indices and property flags, and times relative
to the start of the five-second sample under the owner's `vulkan` field.
Negative times indicate allocations made during startup or warmup.
`local_start_bytes` and `local_end_bytes` sum blocks with the device-local
property, including any that the host can also map. A block can hold
many smaller resources. This measures the amount reserved through the API.
It cannot establish how much space those resources used inside a block,
how much was resident, or how much the driver allocated internally.

#### Testing smaller GPU memory pools

The [trial build](compare/build-memory.sh) prepares one private
`wgpu-native` v29.0.1.1 library for both sides of the comparison.
It checks the archive and matching lab headers, uses the release's
Cargo lockfile and changes the device descriptor's memory hint in the
ignored build directory. The default still selects wgpu's default.
The memory option selects `wgpu::MemoryHints::MemoryUsage`. Neither
changes LinX drawing, meter cadence, the SDK or the shared library
in the lab installation.

The first command downloads the pinned source and missing locked Rust
dependencies. Subsequent builds can omit `--fetch` to work offline.
The default header location is the lab's `include/webgpu` directory.
Override it with `LINX_WGPU_HEADERS` when necessary. Use the GPUI
release and the pointer setup from the paired benchmarks above.

```bash
./compare/build-memory.sh --fetch
for hint in default memory; do
    LINX_COMPARE_HINT=$hint LINX_COMPARE_NVIDIA=1 LINX_COMPARE_ALLOCATIONS=1 \
        ./run.sh --compare-worker "$gpui" --rounds 1
    LINX_COMPARE_HINT=$hint LINX_COMPARE_NVIDIA=1 \
        ./run.sh --compare-worker "$gpui" --rounds 2
    LINX_COMPARE_HINT=$hint LINX_COMPARE_NVIDIA=1 LINX_WAYLAND_ACTIVATION=1 \
        ./run.sh --compare-reopen "$gpui" --rounds 1 --cycles 6
done
python3 -B compare/memory.py
```

`LINX_COMPARE_HINT` selects the private library from Cargo's recorded
artifact path for that run. With the option unset, the normal library
selection still applies. The runner separates results by hint, records
the renderer SHA-256 and rejects absent or conflicting device markers.
The [comparison](compare/memory.py) checks that all six reports used
the same executables, renderer and NVIDIA driver. It verifies identical
idle Blood mixer pixels and computes CPU results only from untraced runs.
For tagged runs, pass the same `--tag` to the comparison.

If the release binaries are already built, the same tests can reuse
them directly. Use an activation-enabled Blood release for all trials
and hold the shared lock for each invocation. For example, the following
reuses the existing console for the untraced low-memory mixer's two rounds.

```bash
LINX_COMPARE_HINT=memory LINX_COMPARE_NVIDIA=1 \
    flock "$HOME/.cache/blood-heavy.lock" ./compare/run.sh "$gpui" build/linx-console worker --rounds 2
```

On NVIDIA each reopening cycle also samples the owning process's FB
column while Orbit is visible and again after the original mixer has
resumed drawing. The observer checks those intervals against layer
creation, buffer commits and destruction. These samples can miss
short-lived allocations that occur between readings.
