# Vendored crates patched for LinX

Applied through `[patch.crates-io]` in `app-gpui/Cargo.toml`. Each directory is
the published crate source with the changes below; licenses are unchanged.

- `gpui_platform_linux` 0.3.0 (Apache-2.0; modified), the Linux platform of
  official GPUI 0.3.0 that `gpui-kit` 1.0.0 runs on by default: adds
  `gpui_platform_linux::set_pending_activation_token`. On Wayland the next new
  toplevel window, or the next `activate` of an existing one, uses that
  xdg-activation token so the compositor raises and focuses the window instead
  of only marking it urgent. Also adds
  `gpui_platform_linux::request_launch_activation_token`: the next `activate`
  asks the compositor for a token from the latest click instead, for a process
  LinX starts (the updater's *Restart LinX*), so the new window opens in front.

  Both let a tray click bring LinX's window to the front on Wayland (KWin's
  focus stealing prevention otherwise only marks it as wanting attention);
  verified earlier with WAYLAND_DEBUG: a tray click activates with KDE's own
  token. Official GPUI 0.3.0 already uses the standard
  `ext_background_effect_v1` blur protocol, so the older blur patch is no
  longer needed; the Sound map now paints its own universal backdrop and
  does not request compositor blur.

- `gpui-fast-linux` 0.1.23 (Apache-2.0, Longbridge; modified), the Linux
  platform for the optional GPUI Fast backend: the same two
  activation-token functions as above. Upstream already supports the standard
  background-blur protocol, which LinX no longer requests.

- `gpui-fast` 0.1.23 (Apache-2.0, Longbridge; modified): experimental,
  opt-in backend patch. Upstream 0.1.23 now carries a node-count budget for
  inactive list rows (`LIST_ROW_NODE_LINGER_MAX`, 8192) and per-cache byte
  limits for its three path caches. LinX adds a single total payload budget
  across those caches and diagnostic probe counters behind `linx-path-probe`,
  forwarded only by the opt-in `perf-harness` build when Fast is selected; see
  `gpui-fast/LINX_PATCH.md`. `fast-memory-review` labels a separate ordinary DEV
  candidate and does not enable the synthetic benchmark harness. The default
  release backend stays GPUI Kit 1.0.0 on official GPUI.

Removed vendored crates after the GPUI Kit 1.0 upgrade:

- `ksni` 0.3.6: upstream 0.3.9 implements
  `org.kde.StatusNotifierItem.ProvideXdgActivationToken` and exposes
  `ksni::current_xdg_activation_token()`, which the tray now reads inside its
  click callbacks.
- `gpui-component` 0.8.0: upstream 1.0.0 implements rounded client-side window
  corners through `Theme::window_radius` and `window.set_client_corner_radii`;
  LinX sets the theme window radius to 10px.
- `gpui-pre-linux` 0.3.9: superseded by `gpui_platform_linux` 0.3.0 when
  `gpui-kit` 1.0.0 moved its default backend from the `gpui-pre` snapshot to
  official GPUI 0.3.0.
