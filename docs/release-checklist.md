# Release checklist

Run these before each release, and write the date and the result in the
table. Anything not run says "not tested". Copy the steps from the manual
checks at the end of [decisions.md](decisions.md) and from
[CONTRIBUTING.md](CONTRIBUTING.md#packages).

Containers can't show that capture works: they have no compositor, no
portal and no screen. So the package checks (P) run in containers, and the
session checks (S) only count on a real install, logged in to that
compositor.

## Package checks

`packaging/test-install.sh` runs P2 to P6 in a clean container. The
`packages` workflow, which the release workflow also runs, does P1 to P6 for
every distro below with an image, each with its own package. To run one by
hand, see [CONTRIBUTING.md](CONTRIBUTING.md#packages).

### Fedora 44

Package: rpm. Container image: `fedora:44`.

| Check | What | Result |
| --- | --- | --- |
| P1 | The package builds from the source tarball in a clean container (`packaging/build-package.sh`), with no lintian or namcap errors | passed, 2026-12-23: built in `fedora:44`, from the source tarball, by the release dry run, run 51384065045 |
| P2 | It installs with the distro's own tool, and every dependency resolves from the default repos | passed in a container, 2026-12-23, in the release dry run, run 51384065045 |
| P3 | `pinakin --version` and `pinakin-app --version` run; `ldd` finds every library, and the tray library is installed | passed in a container, 2026-12-23, in the release dry run, run 51384065045 |
| P4 | The menu entry, icons, systemd unit, config examples and licences are in place | passed in a container, 2026-12-23, in the release dry run, run 51384065045 |
| P5 | Every GStreamer element Pinakin uses is found; an H.264 encoder from the default repos encodes a test clip that decodes again | passed in a container, 2026-12-23: openh264enc (its library from Fedora's Cisco OpenH264 repo, on by default; x264 isn't in Fedora's repos) encodes an NV12 test pattern, and the openh264enc file decodes again |
| P6 | Removing the package removes its files | passed in a container, 2026-12-23, in the release dry run, run 51384065045 |

### Fedora 45

Package: rpm. Container image: `fedora:45`.

| Check | What | Result |
| --- | --- | --- |
| P1 | The package builds from the source tarball in a clean container (`packaging/build-package.sh`), with no lintian or namcap errors | passed, 2026-12-23: built in `fedora:45`, from the source tarball, by the release dry run, run 51384065045 |
| P2 | It installs with the distro's own tool, and every dependency resolves from the default repos | passed in a container, 2026-12-23, in the release dry run, run 51384065045 |
| P3 | `pinakin --version` and `pinakin-app --version` run; `ldd` finds every library, and the tray library is installed | passed in a container, 2026-12-23, in the release dry run, run 51384065045 |
| P4 | The menu entry, icons, systemd unit, config examples and licences are in place | passed in a container, 2026-12-23, in the release dry run, run 51384065045 |
| P5 | Every GStreamer element Pinakin uses is found; an H.264 encoder from the default repos encodes a test clip that decodes again | passed in a container, 2026-12-23: openh264enc (its library from Fedora's Cisco OpenH264 repo, on by default; x264 isn't in Fedora's repos) encodes an NV12 test pattern, and the openh264enc file decodes again |
| P6 | Removing the package removes its files | passed in a container, 2026-12-23, in the release dry run, run 51384065045 |

### openSUSE Tumbleweed

Package: rpm. Container image: `registry.opensuse.org/opensuse/tumbleweed`.

| Check | What | Result |
| --- | --- | --- |
| P1 | The package builds from the source tarball in a clean container (`packaging/build-package.sh`), with no lintian or namcap errors | passed, 2026-12-23: built in `opensuse/tumbleweed`, from the source tarball, by the release dry run, run 51384065045 |
| P2 | It installs with the distro's own tool, and every dependency resolves from the default repos | passed in a container, 2026-12-23, in the release dry run, run 51384065045 |
| P3 | `pinakin --version` and `pinakin-app --version` run; `ldd` finds every library, and the tray library is installed | passed in a container, 2026-12-23, in the release dry run, run 51384065045 |
| P4 | The menu entry, icons, systemd unit, config examples and licences are in place | passed in a container, 2026-12-23, in the release dry run, run 51384065045 |
| P5 | Every GStreamer element Pinakin uses is found; an H.264 encoder from the default repos encodes a test clip that decodes again | passed in a container, 2026-12-23: openh264enc (its library from openSUSE's OpenH264 repo, on by default) encodes an NV12 test pattern, and the openh264enc file decodes again |
| P6 | Removing the package removes its files | passed in a container, 2026-12-23, in the release dry run, run 51384065045 |

### openSUSE Leap 16.0

Package: rpm. Container image: `registry.opensuse.org/opensuse/leap:16.0`.

| Check | What | Result |
| --- | --- | --- |
| P1 | The package builds from the source tarball in a clean container (`packaging/build-package.sh`), with no lintian or namcap errors | passed, 2026-12-23: built in `opensuse/leap:16.0`, from the source tarball, by the release dry run, run 51384065045 |
| P2 | It installs with the distro's own tool, and every dependency resolves from the default repos | passed in a container, 2026-12-23, in the release dry run, run 51384065045 |
| P3 | `pinakin --version` and `pinakin-app --version` run; `ldd` finds every library, and the tray library is installed | passed in a container, 2026-12-23, in the release dry run, run 51384065045 |
| P4 | The menu entry, icons, systemd unit, config examples and licences are in place | passed in a container, 2026-12-23, in the release dry run, run 51384065045 |
| P5 | Every GStreamer element Pinakin uses is found; an H.264 encoder from the default repos encodes a test clip that decodes again | passed in a container, 2026-12-23: openh264enc (its library from openSUSE's OpenH264 repo, on by default) encodes an NV12 test pattern, and the openh264enc file decodes again |
| P6 | Removing the package removes its files | passed in a container, 2026-12-23, in the release dry run, run 51384065045 |

### Arch Linux

Package: PKGBUILD. Container image: `archlinux:latest`.

| Check | What | Result |
| --- | --- | --- |
| P1 | The package builds from the source tarball in a clean container (`packaging/build-package.sh`), with no lintian or namcap errors | passed, 2026-12-23: built in `archlinux:latest` with makepkg; namcap: no errors, from the source tarball, by the release dry run, run 51384065045 |
| P2 | It installs with the distro's own tool, and every dependency resolves from the default repos | passed in a container, 2026-12-23, in the release dry run, run 51384065045 |
| P3 | `pinakin --version` and `pinakin-app --version` run; `ldd` finds every library, and the tray library is installed | passed in a container, 2026-12-23, in the release dry run, run 51384065045 |
| P4 | The menu entry, icons, systemd unit, config examples and licences are in place | passed in a container, 2026-12-23, in the release dry run, run 51384065045 |
| P5 | Every GStreamer element Pinakin uses is found; an H.264 encoder from the default repos encodes a test clip that decodes again | passed in a container, 2026-12-23: x264enc and openh264enc encode an NV12 test pattern, and the x264enc file decodes again |
| P6 | Removing the package removes its files | passed in a container, 2026-12-23, in the release dry run, run 51384065045 |

### Debian 13

Package: .deb, built on Debian 13. Container image: `debian:trixie`.

| Check | What | Result |
| --- | --- | --- |
| P1 | The package builds from the source tarball in a clean container (`packaging/build-package.sh`), with no lintian or namcap errors | passed, 2026-12-23: built in `debian:trixie`; lintian: no errors, from the source tarball, by the release dry run, run 51384065045 |
| P2 | It installs with the distro's own tool, and every dependency resolves from the default repos | passed in a container, 2026-12-23, in the release dry run, run 51384065045 |
| P3 | `pinakin --version` and `pinakin-app --version` run; `ldd` finds every library, and the tray library is installed | passed in a container, 2026-12-23, in the release dry run, run 51384065045 |
| P4 | The menu entry, icons, systemd unit, config examples and licences are in place | passed in a container, 2026-12-23, in the release dry run, run 51384065045 |
| P5 | Every GStreamer element Pinakin uses is found; an H.264 encoder from the default repos encodes a test clip that decodes again | passed in a container, 2026-12-23: x264enc and openh264enc encode an NV12 test pattern, and the x264enc file decodes again |
| P6 | Removing the package removes its files | passed in a container, 2026-12-23, in the release dry run, run 51384065045 |

### Ubuntu 24.04

Package: .deb, built on Ubuntu 24.04. Container image: `ubuntu:24.04`.

| Check | What | Result |
| --- | --- | --- |
| P1 | The package builds from the source tarball in a clean container (`packaging/build-package.sh`), with no lintian or namcap errors | passed, 2026-12-23: built in `ubuntu:24.04`; lintian: no errors, from the source tarball, by the release dry run, run 51384065045 |
| P2 | It installs with the distro's own tool, and every dependency resolves from the default repos | passed in a container, 2026-12-23, in the release dry run, run 51384065045 |
| P3 | `pinakin --version` and `pinakin-app --version` run; `ldd` finds every library, and the tray library is installed | passed in a container, 2026-12-23, in the release dry run, run 51384065045 |
| P4 | The menu entry, icons, systemd unit, config examples and licences are in place | passed in a container, 2026-12-23, in the release dry run, run 51384065045 |
| P5 | Every GStreamer element Pinakin uses is found; an H.264 encoder from the default repos encodes a test clip that decodes again | passed in a container, 2026-12-23: x264enc and openh264enc encode an NV12 test pattern, and the x264enc file decodes again |
| P6 | Removing the package removes its files | passed in a container, 2026-12-23, in the release dry run, run 51384065045 |

### Ubuntu 26.04

Package: .deb, built on Ubuntu 26.04. Container image: `ubuntu:26.04`.

| Check | What | Result |
| --- | --- | --- |
| P1 | The package builds from the source tarball in a clean container (`packaging/build-package.sh`), with no lintian or namcap errors | passed, 2026-12-23: built in `ubuntu:26.04`; lintian: no errors, from the source tarball, by the release dry run, run 51384065045 |
| P2 | It installs with the distro's own tool, and every dependency resolves from the default repos | passed in a container, 2026-12-23, in the release dry run, run 51384065045 |
| P3 | `pinakin --version` and `pinakin-app --version` run; `ldd` finds every library, and the tray library is installed | passed in a container, 2026-12-23, in the release dry run, run 51384065045 |
| P4 | The menu entry, icons, systemd unit, config examples and licences are in place | passed in a container, 2026-12-23, in the release dry run, run 51384065045 |
| P5 | Every GStreamer element Pinakin uses is found; an H.264 encoder from the default repos encodes a test clip that decodes again | passed in a container, 2026-12-23: x264enc and openh264enc encode an NV12 test pattern, and the x264enc file decodes again |
| P6 | Removing the package removes its files | passed in a container, 2026-12-23, in the release dry run, run 51384065045 |

### Pop!_OS 24.04

Package: the Ubuntu 24.04 .deb. There is no official container image, so this needs a real install.

| Check | What | Result |
| --- | --- | --- |
| P1 | The package builds from the source tarball in a clean container (`packaging/build-package.sh`), with no lintian or namcap errors | not tested |
| P2 | It installs with the distro's own tool, and every dependency resolves from the default repos | not tested |
| P3 | `pinakin --version` and `pinakin-app --version` run; `ldd` finds every library, and the tray library is installed | not tested |
| P4 | The menu entry, icons, systemd unit, config examples and licences are in place | not tested |
| P5 | Every GStreamer element Pinakin uses is found; an H.264 encoder from the default repos encodes a test clip that decodes again | not tested |
| P6 | Removing the package removes its files | not tested |

## Session checks

One table for each compositor a distro packages. Install Pinakin from that
distro's package, log in to the compositor, and go through the list.

### Fedora 44 with niri

niri: niri 26.04 from Fedora's repos.

| Check | What | Result |
| --- | --- | --- |
| S1 | `pinakin shot` saves a screenshot of every display | passed with a source build, M1 to M6 (not with the package) |
| S2 | `pinakin shot --display` and `--region` crop to the right place; with mixed scales they fail with `invalid_region` (O3) | not tested |
| S3 | A 60 s recording plays at real speed (Manual M3 check) | not tested |
| S4 | The daemon starts through the systemd unit and logs to the journal (`journalctl --user -u pinakin`) | passed with a source build and the unit installed by hand, 2026-12-23 (not with the package) |
| S5 | Recording 1080p30 uses under 15% of a core (O7) | 11% to 24% of a core in 8 s samples with `vah264enc` (O7); the 60 s run is not tested |
| S6 | The app opens in the desktop's theme, with the tray icon (Manual M6 check) | passed with an installed release build, M6 (not with the package) |
| S7 | The window's Capture button leaves the window out of the screenshot, and the window comes back (D91) | not tested |
| S8 | With "Start in the tray" on, the app is in the tray after logging in, without a window | not tested |
| S9 | The Shortcuts tab's binds work when pasted into the compositor's config | niri's binds detected and shown, D79 to D85; pasting and pressing them is not tested |
| S10 | An agent's first capture shows the approval notification (Manual M5 check) | not tested |
| S11 | Claude Code captures through MCP (Manual M4 check) | not tested |
| S12 | Private mode blocks keybinds, the CLI and agents | not tested |
| S13 | The shipped `portals.conf` example picks a working Screenshot and ScreenCast backend | not tested |
| S14 | `pinakin-app --select` and its key: the frozen screen shows on the focused monitor; the dragged area is saved and copied, without the overlay in it | partly, with a debug build on one 1920×1080 monitor at scale 1, 2026-12-23 (not with the package): a drag saved the exact area and copied it, and the frame was removed; the focused monitor on a two-monitor setup is not tested |
| S15 | `pinakin-app --select-record`: the dragged area is recorded; areas under 32×32 are refused in the overlay | with a debug build of the first version only, 2026-12-23: a dragged area was recorded; the 32×32 message on screen is not tested |
| S16 | Esc, right click, Enter and Whole screen do what the bar says; the window comes back afterwards if it was open | Esc only, with a debug build, 2026-12-23: the frame was removed and nothing saved; right click, Enter, Whole screen and the window coming back are not tested |

### Fedora 44 with Hyprland

Hyprland: not in Fedora's repos; from a COPR (O20).

| Check | What | Result |
| --- | --- | --- |
| S1 | `pinakin shot` saves a screenshot of every display | not tested |
| S2 | `pinakin shot --display` and `--region` crop to the right place; with mixed scales they fail with `invalid_region` (O3) | not tested |
| S3 | A 60 s recording plays at real speed (Manual M3 check) | not tested |
| S4 | The daemon starts through the systemd unit and logs to the journal (`journalctl --user -u pinakin`) | not tested |
| S5 | Recording 1080p30 uses under 15% of a core (O7) | not tested |
| S6 | The app opens in the desktop's theme, with the tray icon (Manual M6 check) | not tested |
| S7 | The window's Capture button leaves the window out of the screenshot, and the window comes back (D91) | not tested |
| S8 | With "Start in the tray" on, the app is in the tray after logging in, without a window | not tested |
| S9 | The Shortcuts tab's binds work when pasted into the compositor's config | not tested |
| S10 | An agent's first capture shows the approval notification (Manual M5 check) | not tested |
| S11 | Claude Code captures through MCP (Manual M4 check) | not tested |
| S12 | Private mode blocks keybinds, the CLI and agents | not tested |
| S13 | The shipped `portals.conf` example picks a working Screenshot and ScreenCast backend | not tested |
| S14 | `pinakin-app --select` and its key: the frozen screen shows on the focused monitor; the dragged area is saved and copied, without the overlay in it | not tested |
| S15 | `pinakin-app --select-record`: the dragged area is recorded; areas under 32×32 are refused in the overlay | not tested |
| S16 | Esc, right click, Enter and Whole screen do what the bar says; the window comes back afterwards if it was open | not tested |

### Fedora 44 with COSMIC

COSMIC: from Fedora's repos.

| Check | What | Result |
| --- | --- | --- |
| S1 | `pinakin shot` saves a screenshot of every display | not tested |
| S2 | `pinakin shot --display` and `--region` crop to the right place; with mixed scales they fail with `invalid_region` (O3) | not tested |
| S3 | A 60 s recording plays at real speed (Manual M3 check) | not tested |
| S4 | The daemon starts through the systemd unit and logs to the journal (`journalctl --user -u pinakin`) | not tested |
| S5 | Recording 1080p30 uses under 15% of a core (O7) | not tested |
| S6 | The app opens in the desktop's theme, with the tray icon (Manual M6 check) | not tested |
| S7 | The window's Capture button leaves the window out of the screenshot, and the window comes back (D91) | not tested |
| S8 | With "Start in the tray" on, the app is in the tray after logging in, without a window | not tested |
| S9 | The Shortcuts tab's binds work when pasted into the compositor's config | not tested |
| S10 | An agent's first capture shows the approval notification (Manual M5 check) | not tested |
| S11 | Claude Code captures through MCP (Manual M4 check) | not tested |
| S12 | Private mode blocks keybinds, the CLI and agents | not tested |
| S13 | The shipped `portals.conf` example picks a working Screenshot and ScreenCast backend | not tested |
| S14 | `pinakin-app --select` and its key: the frozen screen shows on the focused monitor; the dragged area is saved and copied, without the overlay in it | not tested |
| S15 | `pinakin-app --select-record`: the dragged area is recorded; areas under 32×32 are refused in the overlay | not tested |
| S16 | Esc, right click, Enter and Whole screen do what the bar says; the window comes back afterwards if it was open | not tested |

### Fedora 45 with niri

niri: niri 26.04 from Fedora's repos.

| Check | What | Result |
| --- | --- | --- |
| S1 | `pinakin shot` saves a screenshot of every display | not tested |
| S2 | `pinakin shot --display` and `--region` crop to the right place; with mixed scales they fail with `invalid_region` (O3) | not tested |
| S3 | A 60 s recording plays at real speed (Manual M3 check) | not tested |
| S4 | The daemon starts through the systemd unit and logs to the journal (`journalctl --user -u pinakin`) | not tested |
| S5 | Recording 1080p30 uses under 15% of a core (O7) | not tested |
| S6 | The app opens in the desktop's theme, with the tray icon (Manual M6 check) | not tested |
| S7 | The window's Capture button leaves the window out of the screenshot, and the window comes back (D91) | not tested |
| S8 | With "Start in the tray" on, the app is in the tray after logging in, without a window | not tested |
| S9 | The Shortcuts tab's binds work when pasted into the compositor's config | not tested |
| S10 | An agent's first capture shows the approval notification (Manual M5 check) | not tested |
| S11 | Claude Code captures through MCP (Manual M4 check) | not tested |
| S12 | Private mode blocks keybinds, the CLI and agents | not tested |
| S13 | The shipped `portals.conf` example picks a working Screenshot and ScreenCast backend | not tested |
| S14 | `pinakin-app --select` and its key: the frozen screen shows on the focused monitor; the dragged area is saved and copied, without the overlay in it | not tested |
| S15 | `pinakin-app --select-record`: the dragged area is recorded; areas under 32×32 are refused in the overlay | not tested |
| S16 | Esc, right click, Enter and Whole screen do what the bar says; the window comes back afterwards if it was open | not tested |

### Fedora 45 with Hyprland

Hyprland: not in Fedora's repos; from a COPR (O20).

| Check | What | Result |
| --- | --- | --- |
| S1 | `pinakin shot` saves a screenshot of every display | not tested |
| S2 | `pinakin shot --display` and `--region` crop to the right place; with mixed scales they fail with `invalid_region` (O3) | not tested |
| S3 | A 60 s recording plays at real speed (Manual M3 check) | not tested |
| S4 | The daemon starts through the systemd unit and logs to the journal (`journalctl --user -u pinakin`) | not tested |
| S5 | Recording 1080p30 uses under 15% of a core (O7) | not tested |
| S6 | The app opens in the desktop's theme, with the tray icon (Manual M6 check) | not tested |
| S7 | The window's Capture button leaves the window out of the screenshot, and the window comes back (D91) | not tested |
| S8 | With "Start in the tray" on, the app is in the tray after logging in, without a window | not tested |
| S9 | The Shortcuts tab's binds work when pasted into the compositor's config | not tested |
| S10 | An agent's first capture shows the approval notification (Manual M5 check) | not tested |
| S11 | Claude Code captures through MCP (Manual M4 check) | not tested |
| S12 | Private mode blocks keybinds, the CLI and agents | not tested |
| S13 | The shipped `portals.conf` example picks a working Screenshot and ScreenCast backend | not tested |
| S14 | `pinakin-app --select` and its key: the frozen screen shows on the focused monitor; the dragged area is saved and copied, without the overlay in it | not tested |
| S15 | `pinakin-app --select-record`: the dragged area is recorded; areas under 32×32 are refused in the overlay | not tested |
| S16 | Esc, right click, Enter and Whole screen do what the bar says; the window comes back afterwards if it was open | not tested |

### Fedora 45 with COSMIC

COSMIC: from Fedora's repos.

| Check | What | Result |
| --- | --- | --- |
| S1 | `pinakin shot` saves a screenshot of every display | not tested |
| S2 | `pinakin shot --display` and `--region` crop to the right place; with mixed scales they fail with `invalid_region` (O3) | not tested |
| S3 | A 60 s recording plays at real speed (Manual M3 check) | not tested |
| S4 | The daemon starts through the systemd unit and logs to the journal (`journalctl --user -u pinakin`) | not tested |
| S5 | Recording 1080p30 uses under 15% of a core (O7) | not tested |
| S6 | The app opens in the desktop's theme, with the tray icon (Manual M6 check) | not tested |
| S7 | The window's Capture button leaves the window out of the screenshot, and the window comes back (D91) | not tested |
| S8 | With "Start in the tray" on, the app is in the tray after logging in, without a window | not tested |
| S9 | The Shortcuts tab's binds work when pasted into the compositor's config | not tested |
| S10 | An agent's first capture shows the approval notification (Manual M5 check) | not tested |
| S11 | Claude Code captures through MCP (Manual M4 check) | not tested |
| S12 | Private mode blocks keybinds, the CLI and agents | not tested |
| S13 | The shipped `portals.conf` example picks a working Screenshot and ScreenCast backend | not tested |
| S14 | `pinakin-app --select` and its key: the frozen screen shows on the focused monitor; the dragged area is saved and copied, without the overlay in it | not tested |
| S15 | `pinakin-app --select-record`: the dragged area is recorded; areas under 32×32 are refused in the overlay | not tested |
| S16 | Esc, right click, Enter and Whole screen do what the bar says; the window comes back afterwards if it was open | not tested |

### openSUSE Tumbleweed with niri

niri: from the default repos.

| Check | What | Result |
| --- | --- | --- |
| S1 | `pinakin shot` saves a screenshot of every display | not tested |
| S2 | `pinakin shot --display` and `--region` crop to the right place; with mixed scales they fail with `invalid_region` (O3) | not tested |
| S3 | A 60 s recording plays at real speed (Manual M3 check) | not tested |
| S4 | The daemon starts through the systemd unit and logs to the journal (`journalctl --user -u pinakin`) | not tested |
| S5 | Recording 1080p30 uses under 15% of a core (O7) | not tested |
| S6 | The app opens in the desktop's theme, with the tray icon (Manual M6 check) | not tested |
| S7 | The window's Capture button leaves the window out of the screenshot, and the window comes back (D91) | not tested |
| S8 | With "Start in the tray" on, the app is in the tray after logging in, without a window | not tested |
| S9 | The Shortcuts tab's binds work when pasted into the compositor's config | not tested |
| S10 | An agent's first capture shows the approval notification (Manual M5 check) | not tested |
| S11 | Claude Code captures through MCP (Manual M4 check) | not tested |
| S12 | Private mode blocks keybinds, the CLI and agents | not tested |
| S13 | The shipped `portals.conf` example picks a working Screenshot and ScreenCast backend | not tested |
| S14 | `pinakin-app --select` and its key: the frozen screen shows on the focused monitor; the dragged area is saved and copied, without the overlay in it | not tested |
| S15 | `pinakin-app --select-record`: the dragged area is recorded; areas under 32×32 are refused in the overlay | not tested |
| S16 | Esc, right click, Enter and Whole screen do what the bar says; the window comes back afterwards if it was open | not tested |

### openSUSE Tumbleweed with Hyprland

Hyprland: from the default repos.

| Check | What | Result |
| --- | --- | --- |
| S1 | `pinakin shot` saves a screenshot of every display | not tested |
| S2 | `pinakin shot --display` and `--region` crop to the right place; with mixed scales they fail with `invalid_region` (O3) | not tested |
| S3 | A 60 s recording plays at real speed (Manual M3 check) | not tested |
| S4 | The daemon starts through the systemd unit and logs to the journal (`journalctl --user -u pinakin`) | not tested |
| S5 | Recording 1080p30 uses under 15% of a core (O7) | not tested |
| S6 | The app opens in the desktop's theme, with the tray icon (Manual M6 check) | not tested |
| S7 | The window's Capture button leaves the window out of the screenshot, and the window comes back (D91) | not tested |
| S8 | With "Start in the tray" on, the app is in the tray after logging in, without a window | not tested |
| S9 | The Shortcuts tab's binds work when pasted into the compositor's config | not tested |
| S10 | An agent's first capture shows the approval notification (Manual M5 check) | not tested |
| S11 | Claude Code captures through MCP (Manual M4 check) | not tested |
| S12 | Private mode blocks keybinds, the CLI and agents | not tested |
| S13 | The shipped `portals.conf` example picks a working Screenshot and ScreenCast backend | not tested |
| S14 | `pinakin-app --select` and its key: the frozen screen shows on the focused monitor; the dragged area is saved and copied, without the overlay in it | not tested |
| S15 | `pinakin-app --select-record`: the dragged area is recorded; areas under 32×32 are refused in the overlay | not tested |
| S16 | Esc, right click, Enter and Whole screen do what the bar says; the window comes back afterwards if it was open | not tested |

### openSUSE Tumbleweed with COSMIC

COSMIC: from the default repos.

| Check | What | Result |
| --- | --- | --- |
| S1 | `pinakin shot` saves a screenshot of every display | not tested |
| S2 | `pinakin shot --display` and `--region` crop to the right place; with mixed scales they fail with `invalid_region` (O3) | not tested |
| S3 | A 60 s recording plays at real speed (Manual M3 check) | not tested |
| S4 | The daemon starts through the systemd unit and logs to the journal (`journalctl --user -u pinakin`) | not tested |
| S5 | Recording 1080p30 uses under 15% of a core (O7) | not tested |
| S6 | The app opens in the desktop's theme, with the tray icon (Manual M6 check) | not tested |
| S7 | The window's Capture button leaves the window out of the screenshot, and the window comes back (D91) | not tested |
| S8 | With "Start in the tray" on, the app is in the tray after logging in, without a window | not tested |
| S9 | The Shortcuts tab's binds work when pasted into the compositor's config | not tested |
| S10 | An agent's first capture shows the approval notification (Manual M5 check) | not tested |
| S11 | Claude Code captures through MCP (Manual M4 check) | not tested |
| S12 | Private mode blocks keybinds, the CLI and agents | not tested |
| S13 | The shipped `portals.conf` example picks a working Screenshot and ScreenCast backend | not tested |
| S14 | `pinakin-app --select` and its key: the frozen screen shows on the focused monitor; the dragged area is saved and copied, without the overlay in it | not tested |
| S15 | `pinakin-app --select-record`: the dragged area is recorded; areas under 32×32 are refused in the overlay | not tested |
| S16 | Esc, right click, Enter and Whole screen do what the bar says; the window comes back afterwards if it was open | not tested |

### openSUSE Leap 16.0 with niri

niri: only niri 0.1.9 is packaged (O19).

| Check | What | Result |
| --- | --- | --- |
| S1 | `pinakin shot` saves a screenshot of every display | not tested |
| S2 | `pinakin shot --display` and `--region` crop to the right place; with mixed scales they fail with `invalid_region` (O3) | not tested |
| S3 | A 60 s recording plays at real speed (Manual M3 check) | not tested |
| S4 | The daemon starts through the systemd unit and logs to the journal (`journalctl --user -u pinakin`) | not tested |
| S5 | Recording 1080p30 uses under 15% of a core (O7) | not tested |
| S6 | The app opens in the desktop's theme, with the tray icon (Manual M6 check) | not tested |
| S7 | The window's Capture button leaves the window out of the screenshot, and the window comes back (D91) | not tested |
| S8 | With "Start in the tray" on, the app is in the tray after logging in, without a window | not tested |
| S9 | The Shortcuts tab's binds work when pasted into the compositor's config | not tested |
| S10 | An agent's first capture shows the approval notification (Manual M5 check) | not tested |
| S11 | Claude Code captures through MCP (Manual M4 check) | not tested |
| S12 | Private mode blocks keybinds, the CLI and agents | not tested |
| S13 | The shipped `portals.conf` example picks a working Screenshot and ScreenCast backend | not tested |
| S14 | `pinakin-app --select` and its key: the frozen screen shows on the focused monitor; the dragged area is saved and copied, without the overlay in it | not tested |
| S15 | `pinakin-app --select-record`: the dragged area is recorded; areas under 32×32 are refused in the overlay | not tested |
| S16 | Esc, right click, Enter and Whole screen do what the bar says; the window comes back afterwards if it was open | not tested |

### Arch Linux with niri

niri: from the default repos.

| Check | What | Result |
| --- | --- | --- |
| S1 | `pinakin shot` saves a screenshot of every display | not tested |
| S2 | `pinakin shot --display` and `--region` crop to the right place; with mixed scales they fail with `invalid_region` (O3) | not tested |
| S3 | A 60 s recording plays at real speed (Manual M3 check) | not tested |
| S4 | The daemon starts through the systemd unit and logs to the journal (`journalctl --user -u pinakin`) | not tested |
| S5 | Recording 1080p30 uses under 15% of a core (O7) | not tested |
| S6 | The app opens in the desktop's theme, with the tray icon (Manual M6 check) | not tested |
| S7 | The window's Capture button leaves the window out of the screenshot, and the window comes back (D91) | not tested |
| S8 | With "Start in the tray" on, the app is in the tray after logging in, without a window | not tested |
| S9 | The Shortcuts tab's binds work when pasted into the compositor's config | not tested |
| S10 | An agent's first capture shows the approval notification (Manual M5 check) | not tested |
| S11 | Claude Code captures through MCP (Manual M4 check) | not tested |
| S12 | Private mode blocks keybinds, the CLI and agents | not tested |
| S13 | The shipped `portals.conf` example picks a working Screenshot and ScreenCast backend | not tested |
| S14 | `pinakin-app --select` and its key: the frozen screen shows on the focused monitor; the dragged area is saved and copied, without the overlay in it | not tested |
| S15 | `pinakin-app --select-record`: the dragged area is recorded; areas under 32×32 are refused in the overlay | not tested |
| S16 | Esc, right click, Enter and Whole screen do what the bar says; the window comes back afterwards if it was open | not tested |

### Arch Linux with Hyprland

Hyprland: from the default repos.

| Check | What | Result |
| --- | --- | --- |
| S1 | `pinakin shot` saves a screenshot of every display | not tested |
| S2 | `pinakin shot --display` and `--region` crop to the right place; with mixed scales they fail with `invalid_region` (O3) | not tested |
| S3 | A 60 s recording plays at real speed (Manual M3 check) | not tested |
| S4 | The daemon starts through the systemd unit and logs to the journal (`journalctl --user -u pinakin`) | not tested |
| S5 | Recording 1080p30 uses under 15% of a core (O7) | not tested |
| S6 | The app opens in the desktop's theme, with the tray icon (Manual M6 check) | not tested |
| S7 | The window's Capture button leaves the window out of the screenshot, and the window comes back (D91) | not tested |
| S8 | With "Start in the tray" on, the app is in the tray after logging in, without a window | not tested |
| S9 | The Shortcuts tab's binds work when pasted into the compositor's config | not tested |
| S10 | An agent's first capture shows the approval notification (Manual M5 check) | not tested |
| S11 | Claude Code captures through MCP (Manual M4 check) | not tested |
| S12 | Private mode blocks keybinds, the CLI and agents | not tested |
| S13 | The shipped `portals.conf` example picks a working Screenshot and ScreenCast backend | not tested |
| S14 | `pinakin-app --select` and its key: the frozen screen shows on the focused monitor; the dragged area is saved and copied, without the overlay in it | not tested |
| S15 | `pinakin-app --select-record`: the dragged area is recorded; areas under 32×32 are refused in the overlay | not tested |
| S16 | Esc, right click, Enter and Whole screen do what the bar says; the window comes back afterwards if it was open | not tested |

### Arch Linux with COSMIC

COSMIC: from the default repos.

| Check | What | Result |
| --- | --- | --- |
| S1 | `pinakin shot` saves a screenshot of every display | not tested |
| S2 | `pinakin shot --display` and `--region` crop to the right place; with mixed scales they fail with `invalid_region` (O3) | not tested |
| S3 | A 60 s recording plays at real speed (Manual M3 check) | not tested |
| S4 | The daemon starts through the systemd unit and logs to the journal (`journalctl --user -u pinakin`) | not tested |
| S5 | Recording 1080p30 uses under 15% of a core (O7) | not tested |
| S6 | The app opens in the desktop's theme, with the tray icon (Manual M6 check) | not tested |
| S7 | The window's Capture button leaves the window out of the screenshot, and the window comes back (D91) | not tested |
| S8 | With "Start in the tray" on, the app is in the tray after logging in, without a window | not tested |
| S9 | The Shortcuts tab's binds work when pasted into the compositor's config | not tested |
| S10 | An agent's first capture shows the approval notification (Manual M5 check) | not tested |
| S11 | Claude Code captures through MCP (Manual M4 check) | not tested |
| S12 | Private mode blocks keybinds, the CLI and agents | not tested |
| S13 | The shipped `portals.conf` example picks a working Screenshot and ScreenCast backend | not tested |
| S14 | `pinakin-app --select` and its key: the frozen screen shows on the focused monitor; the dragged area is saved and copied, without the overlay in it | not tested |
| S15 | `pinakin-app --select-record`: the dragged area is recorded; areas under 32×32 are refused in the overlay | not tested |
| S16 | Esc, right click, Enter and Whole screen do what the bar says; the window comes back afterwards if it was open | not tested |

### Debian 13

Debian 13 packages none of niri, Hyprland or COSMIC, so there is nothing to check in a session yet.

### Ubuntu 24.04

Ubuntu 24.04 packages none of niri, Hyprland or COSMIC, so there is nothing to check in a session yet.

### Ubuntu 26.04 with Hyprland

Hyprland: 0.53.3 from universe.

| Check | What | Result |
| --- | --- | --- |
| S1 | `pinakin shot` saves a screenshot of every display | not tested |
| S2 | `pinakin shot --display` and `--region` crop to the right place; with mixed scales they fail with `invalid_region` (O3) | not tested |
| S3 | A 60 s recording plays at real speed (Manual M3 check) | not tested |
| S4 | The daemon starts through the systemd unit and logs to the journal (`journalctl --user -u pinakin`) | not tested |
| S5 | Recording 1080p30 uses under 15% of a core (O7) | not tested |
| S6 | The app opens in the desktop's theme, with the tray icon (Manual M6 check) | not tested |
| S7 | The window's Capture button leaves the window out of the screenshot, and the window comes back (D91) | not tested |
| S8 | With "Start in the tray" on, the app is in the tray after logging in, without a window | not tested |
| S9 | The Shortcuts tab's binds work when pasted into the compositor's config | not tested |
| S10 | An agent's first capture shows the approval notification (Manual M5 check) | not tested |
| S11 | Claude Code captures through MCP (Manual M4 check) | not tested |
| S12 | Private mode blocks keybinds, the CLI and agents | not tested |
| S13 | The shipped `portals.conf` example picks a working Screenshot and ScreenCast backend | not tested |
| S14 | `pinakin-app --select` and its key: the frozen screen shows on the focused monitor; the dragged area is saved and copied, without the overlay in it | not tested |
| S15 | `pinakin-app --select-record`: the dragged area is recorded; areas under 32×32 are refused in the overlay | not tested |
| S16 | Esc, right click, Enter and Whole screen do what the bar says; the window comes back afterwards if it was open | not tested |

### Pop!_OS 24.04 with COSMIC

COSMIC: Pop!_OS's own desktop.

| Check | What | Result |
| --- | --- | --- |
| S1 | `pinakin shot` saves a screenshot of every display | not tested |
| S2 | `pinakin shot --display` and `--region` crop to the right place; with mixed scales they fail with `invalid_region` (O3) | not tested |
| S3 | A 60 s recording plays at real speed (Manual M3 check) | not tested |
| S4 | The daemon starts through the systemd unit and logs to the journal (`journalctl --user -u pinakin`) | not tested |
| S5 | Recording 1080p30 uses under 15% of a core (O7) | not tested |
| S6 | The app opens in the desktop's theme, with the tray icon (Manual M6 check) | not tested |
| S7 | The window's Capture button leaves the window out of the screenshot, and the window comes back (D91) | not tested |
| S8 | With "Start in the tray" on, the app is in the tray after logging in, without a window | not tested |
| S9 | The Shortcuts tab's binds work when pasted into the compositor's config | not tested |
| S10 | An agent's first capture shows the approval notification (Manual M5 check) | not tested |
| S11 | Claude Code captures through MCP (Manual M4 check) | not tested |
| S12 | Private mode blocks keybinds, the CLI and agents | not tested |
| S13 | The shipped `portals.conf` example picks a working Screenshot and ScreenCast backend | not tested |
| S14 | `pinakin-app --select` and its key: the frozen screen shows on the focused monitor; the dragged area is saved and copied, without the overlay in it | not tested |
| S15 | `pinakin-app --select-record`: the dragged area is recorded; areas under 32×32 are refused in the overlay | not tested |
| S16 | Esc, right click, Enter and Whole screen do what the bar says; the window comes back afterwards if it was open | not tested |
