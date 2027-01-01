# Preparing a LinX release

LinX is experimental. Releases are built locally (see below) and published on GitHub.

## Release scope

Describe it as **LinX — unofficial BEACN Link app for Linux**, and say that
the Windows streaming PC still uses BEACN App. List only features verified on
the release build, plus the limits in the README. Do not bundle BEACN
software, device firmware or proprietary fonts.

## Opt-in Blood preview

The [per-user preview](../packaging/PREVIEW.md) uses a Linux x86_64 tarball
and the tag `blood-preview-<version>`. Keep that prefix. The deployed 0.1.13
updater considers tags beginning with `v` even on GitHub prereleases.
Always publish packages under the separate name `linx-preview` and leave
the regular `linx` package and GitHub Latest release in place.

Run `packaging/preview.sh` from a clean commit on a Linux x86_64 host with
Podman, Rust 1.100.1, Blood 0.0.29, the Wayland development tools,
patchelf, desktop-file-utils and the [private KWin test dependencies](../experiments/blood-console/README.md).
Set these paths in the environment.

- `BLOOD_DIST` selects the extracted 0.0.29 compiler distribution and defaults
  to `~/.blood/toolchains/v0.0.29`.
- `BLOOD_SOURCE` points to [Blood v0.0.29](https://github.com/anomalyco/blood/tree/v0.0.29).
- `PLASMA_REPO` points to a [Plasma UI](https://github.com/zomlit/plasma-ui)
  Git checkout containing main at `4fbe069e`. The v0.4.0 tag targets
  Blood 0.0.28 and does not build here. The package and Wayland
  activation adapter come from the same commit.
- `WGPU_ROOT` points to the extracted [wgpu-native v29.0.1.1](https://github.com/gfx-rs/wgpu-native/releases/tag/v29.0.1.1)
  Linux x86_64 release zip. `WGPU_SOURCE` points to its source at
  `6aed50955d934ac36049ba8d002034841633ae02`. Fetch the locked Cargo
  dependencies for this source and app-gpui before collecting offline notices.
- `KDE_FAKE_INPUT_XML` points to the Plasma fake-input protocol for testing.
  Set `PLASMA_ACTIVATION_XML` and `LINX_TEXT_INPUT_XML` if the standard
  wayland-protocols XML files are installed in a different directory.

The builder compiles both programs inside Debian 13, checks the glibc
requirements of all three binaries, collects notices, then tests an extracted
archive with a private home and KWin session. Verify the checksums, the corresponding source commit
and the uploaded files before making a GitHub prerelease public. Document
unverified hardware and login cases in the release notes.

## Package the preview

After verification of the tagged archive, run `packaging/preview-packages.sh`.
The wrapper and desktop entry start the verified primary and viewer from
`/usr/lib/linx-preview`. The package deliberately uses its own launcher,
icon and udev filename. It has no install hook that triggers a USB device.
See [switching versions](../packaging/preview-linux.md).

1. Run `packaging/check-preview-packages.sh` and verify the extracted payloads
   and launchers on the x86_64 build host. Confirm that the package file lists
   do not overlap the regular version. The script uses Fedora's lib64 layout.
2. Sign the staged RPM with the LinX key. Run
   `packaging/publish-repo.sh --preview --no-push` to prepare the dedicated
   dnf and apt repositories for inspection. Without `--preview` a beta
   version is rejected. Preview retention and stable retention are separate.
3. Stage the same three packages with the combined repository publisher.
   Verify the RPM and pacman signatures, both signed repository indexes,
   all file hashes and the selected versions of both package names. Publish
   payloads before indexes on the mirror. Verify the remote hashes and
   compare public downloads from both hosts.
4. If also uploading individual packages to GitHub, sign the checksum file
   using the **downloaded names**. GitHub converted the tilde to a dot in
   the Beta 1 RPM and Debian filenames. Retain the original filenames in
   package repositories. The package manager handles preview upgrades.
   The in-app update check follows regular releases only.

## Before tagging a regular release

1. Build the exact commit with the pinned toolchain and locked dependencies,
   using the `studio` feature.
2. With the Studio attached and BEACN App running on the streaming PC, check:
   audio on all four Link In channels, assignment from LinX and from BEACN
   App, faders and mute, media pause/resume, Pause/Connect, unplug and replug,
   and a long session. Confirm applications return to their previous outputs
   after Pause and Quit.
3. Update the README and real screenshots from that build
   ([screenshot guide](screenshots.md)).
4. Check the GPLv3 license and third-party notices for the distributed
   dependencies, and review changed trust boundaries (USB access, control
   socket) before distribution.

## Build the packages

```sh
packaging/release.sh
```

From a clean checkout of the release commit this builds, in
`local/release/v<version>/`:

- `linx-<version>-1.fc<N>.x86_64.rpm`, built natively on Fedora;
- `linx_<version>-1_amd64.deb` and `linx-<version>-x86_64-linux.tar.gz`, built
  in a Debian 13 container (podman) so the binary runs on glibc 2.41 and
  newer;
- `linx-<version>-1-x86_64.pkg.tar.zst`, that same tree packaged with makepkg
  in an Arch Linux container;
- `THIRD_PARTY_NOTICES.txt` (shipped in every package) and `SHA256SUMS`.

All packages install `/usr/bin/linx` (tarball: `~/.local` or `/usr/local`), the
desktop entry and icon, and the udev rule. GitHub Actions stay disabled;
publish the reviewed files with `gh release create v<version> ... --notes-file`.
Every package also includes the README and the optional WirePlumber 96 kHz
rule with its guide under `usr/share/doc/linx/wireplumber`. The rule remains
documentation only: installation does not enable it or restart WirePlumber.
For dependencies whose crate archive has no license file, the notices list the
declared license expression and append the standard SPDX text
(`packaging/licenses`, license-list-data v3.27.0), marked as such. Packages are
built with `studio,native-control`: the control socket stays off unless LinX
is started with `--control-socket`.

## Publish the package repositories

After the GitHub release is published:

```sh
packaging/publish-repo.sh
```

`release.sh` signs the RPM with the LinX package key (fingerprint
`E72D6EE9C417012ECE280124E14B87807621D25D`; `--unsigned` skips it for builds
without the key). `publish-repo.sh` adds the release's RPM and Debian package
to the dnf and apt repositories, keeps the newest three versions, signs the
repository metadata (`repomd.xml.asc`, `InRelease`, `Release.gpg`), commits
to the `gh-pages` branch from a checkout in `local/pages`, and pushes it to
GitHub Pages (https://joenilan.github.io/beacn-link-linux/). It then adds the
release's `.rpm`, `.deb` and `.pkg.tar.zst` to the combined "joenilan apps"
repository through `scripts/publish-packages.sh` in the `joenilan.github.io`
checkout (`$JOENILAN_SITE`, default `../joenilan.github.io`), which pushes
that site and mirrors it to apps.zombie.digital/downloads/packages. Both scripts ask
for the key's passphrase through gpg-agent. It needs `createrepo_c` and
`rpm-sign`; `--no-push` builds and commits locally only. Keep an offline
backup of the secret key and its revocation certificate.

## Collect dependency notices

```sh
python3 scripts/collect_notices.py
```

The collector runs Cargo metadata with `--locked --offline` for
`x86_64-unknown-linux-gnu` and the `studio` feature, and writes
`local/THIRD_PARTY_NOTICES.txt` and `local/third-party-notices.json`. Review
every warning and compare the package list with the actual artifact before
distribution; the output is a candidate, not a legal determination.

An optional offline file can add verified upstream license texts for exact
package versions whose crate archives lack them:

```sh
python3 scripts/collect_notices.py --supplemental local/supplemental-notices.json
```

Each supplied text must match its package name, version, license expression,
repository and pinned commit, byte count and SHA-256; entries that do not
match add nothing.
