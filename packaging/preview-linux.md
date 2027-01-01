# LinX Preview for Linux x86_64

Install **linx-preview** using your normal package manager once the
[LinX or joenilan repositories](https://joenilan.github.io/beacn-link-linux/) are configured.
The regular package is **linx**. They can be installed together. Each
has a separate launcher and they share your real audio and preferences.

1. Quit the running LinX from the tray. Closing the window leaves audio active.
   Switching versions can briefly interrupt audio.
2. Open **LinX Preview** or run `linx-preview`. Check for the BETA badge.
   A second launch will show the existing session. For a first install,
   reconnect Studio if your session does not yet have USB access.
3. To start this build at login, turn Launch at login off and back on
   in the preview's Settings. This choice is shared between versions.

Update through your package manager. To return to the regular release,
turn off Launch at login in Preview before quitting it, open LinX,
and re-enable login there if desired. You can remove `linx-preview`
without removing `linx`. Mix changes and assignments are retained.
If you previously installed the per-user tarball, follow its rollback
instructions to restore the regular LinX menu entry.

[Release notes and limitations](https://github.com/joenilan/beacn-link-linux/releases/tag/blood-preview-0.2.0-beta.3)
