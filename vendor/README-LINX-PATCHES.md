# Vendored crates patched for LinX

Applied through `[patch.crates-io]` in `app-gpui/Cargo.toml`. Each directory is
the published crate source with the changes below; licenses are unchanged.

- `ksni` 0.3.6 (Unlicense): implements KDE's
  `org.kde.StatusNotifierItem.ProvideXdgActivationToken` and passes the token
  to the new `Tray::provide_xdg_activation_token` callback.
- `gpui-pre-linux` 0.3.9 (Apache-2.0; modified), the Linux platform
  `gpui-kit` 0.8.0 runs on (its crate name is `gpui_linux`): adds
  `gpui_linux::set_pending_activation_token`. On Wayland the next new toplevel
  window, or the next `activate` of an existing one, uses that xdg-activation
  token so the compositor raises and focuses the window. Also adds
  `gpui_linux::request_launch_activation_token`: the next `activate` asks the
  compositor for a token from the latest click instead, for a process LinX
  starts (the updater's *Restart LinX*), so the new window opens in front.

  Also: newer KWin offers blur only through the standard
  `ext_background_effect_v1` protocol, not `org_kde_kwin_blur`; a window
  with `WindowBackgroundAppearance::Blurred` now uses it when present
  (`globals.background_effect`, `update_window`). The Sound map blurs the
  desktop behind it this way.

Both let a tray click bring LinX's window to the front on Wayland (KWin's focus
stealing prevention otherwise only marks it as wanting attention). Until
0.1.10 this patch lived in `gpui-fast-linux`, which `gpui-kit` does not use
without its `gpui-fast` feature, so it never reached the windows; verified
now with WAYLAND_DEBUG: a tray click activates with KDE's own token.

- `gpui-component` 0.8.0 (Apache-2.0, Longbridge; modified): the Linux
  client-side window frame (`src/window_border.rs`) rounds all four corners at
  10px instead of drawing a square frame, border and shadow. LinX opens its
  window with a transparent root surface and paints its own rounded console,
  so the desktop shows through the corners as on Windows.

Experimental backend: `gpui-fast` 0.1.10 carries only Jawjack's inactive list-node budget (see `gpui-fast/LINX_PATCH.md`). `gpui-fast-linux` 0.1.10 carries the corresponding activation-token and standard background-blur patches ported in Wavelane. Select that platform's patch API when Fast owns the windows; GPUI Kit 0.8.0 remains on its default backend unless the app feature `gpui-fast` is enabled.

The experimental Fast backend also includes an 8 MiB two-generation tessellated-path payload limit ported from Wavelane; see `gpui-fast/LINX_PATCH.md`. The limit excludes bookkeeping and allocations still owned by rendering scenes. Its diagnostic policy override/counters are enabled only by `perf-harness`; `fast-memory-review` is an ordinary DEV build with a distinct badge and title.
