# LinX 0.2.0 Beta 2 for Linux x86_64

This opt-in build replaces the LinX console and Sound Map with a Blood and
Plasma UI desktop. The existing Rust engine owns audio and settings. LinX is
unofficial. The streaming PC still runs Windows and BEACN App.

**This build controls real audio.** It shares your LinX assignments, volumes
and preferences. Save your work before switching. Quitting LinX can briefly
interrupt audio. Closing the window alone leaves the tray and audio running.

Beta 2 uses Blood 0.0.28 and Plasma UI 0.3.0. The optional Orca integration
is available [with the source](https://github.com/joenilan/beacn-link-linux/tree/blood-preview-0.2.0-beta.2/integrations/orca).
It requires a separate reader build. The packaged desktop leaves your
screen reader configuration untouched.

## Requirements

Use a Linux x86_64 desktop with glibc 2.39 or newer, PipeWire, WirePlumber,
USB access to BEACN Studio, Python 3.10 or newer, Vulkan drivers and the
usual Wayland/X11 desktop libraries. The archive includes wgpu-native.
An existing working LinX installation is recommended. The preview installer
does not install drivers, system packages or USB rules. For a missing library,
check the output of `ldd ./linx` and `ldd ./linx-console` inside the archive
after verifying it. Hardware and compositor support vary.

## Install for your account

Download the tarball and `SHA256SUMS` from the same GitHub preview. With
those files together in a directory, verify the archive before extracting it.

```sh
grep -F '  linx-blood-preview-0.2.0-beta.2-x86_64-linux.tar.gz' SHA256SUMS | sha256sum --check -
tar -xzf linx-blood-preview-0.2.0-beta.2-x86_64-linux.tar.gz
cd linx-blood-preview-0.2.0-beta.2-x86_64-linux
```

Check that the **tarball** reports OK. Quit LinX from its tray, then run
`python3 preview.py install` as your desktop user, without sudo. Open LinX
from the application menu. Look for the BETA badge and check your output
before changing a fader. The first window opened after background login can
briefly interrupt routing while the engine reopens.

The installer writes to `~/.local/lib/linx-blood-preview`, adds a per-user
menu entry and redirects a recognized LinX login entry if you already have
one. It keeps a previous menu entry for rollback. Your regular executable
and system packages stay in place. Custom login commands or unsupported
home paths can prevent automatic setup. For a one-off trial, fully quit
LinX and run `./linx --studio --blood-desktop` from the extracted directory.
Keep the folder intact and leave login settings alone during a one-off trial.

## What to try

- Drag a fader slowly on Speakers and on a Link send. The thumb follows your
  hand. The dB readout follows the confirmed level.
- Open Sound Map with the orbit button. With Speakers as default, move one
  playing app to a Link channel. Check both cables and the glows, then undo
  with Ctrl+Z. Everything moves the group.
- Check your shortcut, focus return and saved assignments after login.
  Global shortcuts depend on the desktop portal. Transparent overlays
  depend on the compositor.

## Update or roll back

Preview updates are manual. Settings checks the regular releases. To upgrade,
quit LinX and run the next verified preview's installer. To return to your
previous installation, quit LinX from the tray and run the following command.

```sh
python3 "$HOME/.local/lib/linx-blood-preview/preview.py" rollback
```

Reopen LinX from the menu if you had it installed. If the menu still shows
the old entry, refresh your desktop's application cache. Rollback preserves
audio settings and assignments, including changes you made while testing.
If you turned off login, it stays off. With no previous installation, rollback
removes the preview launchers. For the original Rust UI in the extracted
folder, run `./linx --studio` after fully quitting.

Please report issues at https://github.com/joenilan/beacn-link-linux/issues
with the build version, distribution, desktop, output mode and steps. Remove
private app names or device details before sharing screenshots or logs.
