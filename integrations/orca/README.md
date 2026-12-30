# LinX gain announcements in Orca

The optional [reader build](../../experiments/blood-console/README.md#private-orca-test)
exposes the mixer through Plasma UI's Linux AT-SPI bridge. Orca 50.3
announces the supplied value and then calculates a percentage when focus
enters a slider. For a gain of −6 dB it adds “−10 percent”. A position on
the logarithmic fader does not describe a linear volume percentage.

[LinX.py](linx-apps/LinX.py) is an Orca application script. It skips that
second announcement for Plasma UI sliders with LinX's −60 to 0 range and
gain labels. The slider still exposes its name, role, signed numeric value,
bounds and formatted text. The script leaves Sound Map volume percentages
and other applications alone.

## Try it in isolation

From the repository root, run the following with the
[reader prerequisites](../../experiments/blood-console/README.md#private-orca-test).

```sh
LINX_WAYLAND_ACTIVATION=1 experiments/blood-console/run.sh --test-reader
```

This starts a private Xvfb session with the integration mounted read-only
in a disposable Orca profile. It checks the actual commands sent to the
speech synthesizer. No user settings change. Use `--build-reader` in place
of `--test-reader` to keep the verified executable as
`experiments/blood-console/build/linx-console-reader`. Run it without
arguments for a synthetic mixer. The regular preview omits the AT-SPI bridge.

## Optional user setup

Orca loads Python code from its own data directory at startup. On Fedora 44
with Orca 50.3 this is `${XDG_DATA_HOME:-$HOME/.local/share}/orca`.
Review both Python files before enabling them. Keep the directory private
and use only trusted scripts.

1. Place [LinX.py](linx-apps/LinX.py) in a dedicated `linx-apps` subdirectory
   of that Orca directory. Keep unrelated files out of this search path.
2. Add the contents of [orca-customizations.py](orca-customizations.py)
   to the Orca directory's `orca-customizations.py`, preserving existing
   customizations. This adds the directory after Orca's built-in scripts.
3. At the next Orca start, open the reader build and Tab to Link Out.
   With the initial fixture, expect “Link Out, slider, −6 dB”. Home should
   announce “Silent” and End should announce “0 dB”.

To disable the integration, remove just the added customization and
`linx-apps/LinX.py`, then restart Orca when convenient. The application
script uses Orca's version-specific speech generator methods. Repeat the
isolated test when upgrading Orca.
