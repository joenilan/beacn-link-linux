# LinX meter comparison

The [Blood port milestones](../../docs/blood-milestones.md) track the
application comparison separately from these meter measurements.

Run `./experiments/blood-meter/run.sh` from the repository root on Linux with
Blood 0.0.25 and Rust 1.100.1. The [package manifest](package.blood) pins
Blood for this experiment. The script uses the shared Blood benchmark
lock, builds into the ignored `build/` directory and prints every round.
Pass `--test` to run the six existing Rust meter tests and the cross-language
checks without collecting timings.
No Cargo dependencies, desktop session, device access or audio data are needed.
The experiment has no effect on the LinX build.

The driver compares three implementations.

* **Rust** uses the console's [existing meter](../../app-gpui/src/meter.rs)
  with optional fields and `Instant` timestamps.
* **Blood** links the [port](meter.blood) as a static library. It keeps one
  presence flag, stereo levels and relative nanosecond timestamps per meter.
* **Compact Rust** follows [the same state model as Blood](meter.rs) and
  reuses the existing Rust math helpers. This control checks whether a change
  in implementation within Rust can shift the ranking.

Each receives identical synthetic stereo peak and RMS readings for four sends
and four returns. The driver precomputes the same timeline as instants and
nanoseconds. Every replay starts with empty meter state and writes all
display values into a preallocated buffer. The comparison
requires exact presence flags and an absolute error of at most 0.0001 dB
for each left and right peak, RMS and hold value. A mismatch or a Blood
trap stops the run before timing.

* The edge trace covers clipping, equal timestamps, the one-second hold
  boundary, a long pause, missing readings and invalid amplitudes.
* The one-return trace keeps the left side louder while the right side
  varies, followed by silence. It deliberately isolates redundant changes.
* The timed traces use a 100 ms interval for digital silence and 33 ms for
  staggered bursts, decay and missing readings. Time advances synthetically.

One tick updates all eight stereo meters. Each implementation warms up for
one batch per scene. Twelve measured rounds cover each of the six possible
orders twice. Each sample is
elapsed wall time divided by 64 replays of 2,048 ticks. It includes state
initialization, output writes and one Blood library call per Blood replay.
The comparison includes differences in math libraries, time representations,
state handling and how each variant writes the common output format.
These timings apply to the implementations here.

## What a UI comparison would add

[LinkInterface::refresh](../../app-gpui/src/link_ui.rs) checks all six values
of each meter before notifying GPUI. The [IN bar](../../app-gpui/src/console.rs)
uses only the greater of the two peaks and the greater of the two RMS values.
The driver counts ticks with any display change and ticks that still change
after projecting just the returns to those two values plus presence. The
latter keeps full state for the sends. Both assume visible strips and no
other reason to redraw. These counts model notification decisions. They
exclude rendering, coalescing and presentation.

For an application comparison, feed both GPUI and Plasma the same schedule
and validate visible updates before measuring idle wakeups, presented frames,
process CPU and proportional memory. Keep the routing engine and hardware
out of both runs. A UI that skips visible frames has done less work.
