Pinakin @VERSION@ for Linux on Wayland, x86_64.

## What Pinakin does

Pinakin takes screenshots and records the screen (H.264 MP4) on Wayland. It goes through the desktop portal, so your compositor asks before anything is captured. AI agents such as Claude Code and Codex can use it over MCP to see the apps they are building, with private mode, per-agent approval, display or region scope, and an audit log. You get the `pinakin` command, the `pinakin-app` window with a tray icon, and a daemon that runs as a systemd user service.

## Changes in this release

The first release.

## Install

Pick your distro and run its command. Each package uses your distro's own GStreamer and encoders.

@INSTALL@
Then install the portal backend for your compositor, if you don't have it: `xdg-desktop-portal-gnome` for niri, `xdg-desktop-portal-hyprland` for Hyprland, or `xdg-desktop-portal-cosmic` for COSMIC. [docs/install.md](https://github.com/youngoat911/pinakin/blob/v@VERSION@/docs/install.md) covers the video encoders, how the daemon starts and starting at login.

To remove Pinakin: `sudo dnf remove pinakin`, `sudo zypper remove pinakin`, `sudo pacman -R pinakin` or `sudo apt purge pinakin`. Your captures and settings stay.

To build from source instead, use `pinakin-@VERSION@.tar.gz` below with [the install script](https://github.com/youngoat911/pinakin/blob/v@VERSION@/packaging/install.sh), or the `PKGBUILD` with `makepkg -si`.

## Check a download

`SHA256SUMS` lists every file. In the folder with your downloads:

```sh
wget https://github.com/youngoat911/pinakin/releases/download/v@VERSION@/SHA256SUMS
sha256sum --check --ignore-missing SHA256SUMS
```

Every file also has a signed build attestation: it shows that this repository's release workflow built the file from the tagged commit. With the [GitHub CLI](https://cli.github.com/):

```sh
gh attestation verify FILE --repo youngoat911/pinakin --signer-workflow youngoat911/pinakin/.github/workflows/release.yml
```

## Known limits

- **Hyprland and COSMIC are untested.** Pinakin targets them, but nobody has captured with it on either yet, on any distro.
- **Capture is checked by hand only on niri,** on Fedora 44, with one 1920×1080 monitor at scale 1, using builds from source. GNOME had one short check of an earlier build on Ubuntu. Other compositors aren't targets.
- **The packages are tested in containers only.** For each distro, CI installs the package with the distro's own dependencies, runs it, checks every library and GStreamer element, encodes a test clip and removes the package. A container has no screen, so this doesn't test capture.
- Two monitors and fractional scales are untested. Display and region screenshots, and dragging out an area, are refused when monitors have different scales.
- The packages aren't signed with a key and aren't in a repository, so they don't update with your system. openSUSE needs `--allow-unsigned-rpm`. Check downloads as above.
- Leap 16.0 packages only niri 0.1.9, and no Hyprland or COSMIC. Fedora has no Hyprland; it comes from a COPR.
- No audio, and no windows as capture targets.

What has been checked on each distro and compositor: [docs/release-checklist.md](https://github.com/youngoat911/pinakin/blob/v@VERSION@/docs/release-checklist.md). Known issues: the open issues in [docs/decisions.md](https://github.com/youngoat911/pinakin/blob/v@VERSION@/docs/decisions.md#open-issues).
