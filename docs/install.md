# Installing Pinakin

Pinakin runs on Wayland compositors: Hyprland, niri and COSMIC. It needs
PipeWire, `xdg-desktop-portal` with the backend for your compositor, and
GStreamer. The packages pull in everything except the portal backend, which
depends on your compositor (see [compositors.md](compositors.md)).

## From a package

Each [release](https://github.com/youngoat911/pinakin/releases) has a
package for each distro below, for x86_64, built and install-tested on
that release. They install `pinakin`, `pinakin-app`, the menu entry, the
icons, a systemd user unit for the daemon, the example configs in
`/usr/share/pinakin/examples/`, and the licences. They never bundle
GStreamer or an encoder: those come from your distro.

The release notes have these commands with the full download link; the
file names below are those of 0.1.0. Download the file first, or give dnf
or zypper the link instead of `./FILE`. pacman needs the file: given a
link, it also looks for a signature, which these packages don't have yet.

| Distro | Package | Install | Remove |
| --- | --- | --- | --- |
| Fedora 44 | `pinakin-0.1.0-1.fc44.x86_64.rpm` | `sudo dnf install ./FILE` | `sudo dnf remove pinakin` |
| Fedora 45 | `pinakin-0.1.0-1.fc45.x86_64.rpm` | `sudo dnf install ./FILE` | `sudo dnf remove pinakin` |
| openSUSE Tumbleweed | `pinakin-0.1.0-1.suse.tw.x86_64.rpm` | `sudo zypper install --allow-unsigned-rpm ./FILE` | `sudo zypper remove pinakin` |
| openSUSE Leap 16.0 | `pinakin-0.1.0-1.suse.lp160.x86_64.rpm` | `sudo zypper install --allow-unsigned-rpm ./FILE` | `sudo zypper remove pinakin` |
| Arch, CachyOS, EndeavourOS | `pinakin-0.1.0-1-x86_64.archlinux.pkg.tar.zst` | `sudo pacman -U ./FILE` | `sudo pacman -R pinakin` |
| Debian 13 | `pinakin_0.1.0-1+deb13_amd64.deb` | `sudo apt install ./FILE` | `sudo apt purge pinakin` |
| Ubuntu 24.04, Pop!_OS 24.04 | `pinakin_0.1.0-1+ubuntu24.04_amd64.deb` | `sudo apt install ./FILE` | `sudo apt purge pinakin` |
| Ubuntu 26.04 | `pinakin_0.1.0-1+ubuntu26.04_amd64.deb` | `sudo apt install ./FILE` | `sudo apt purge pinakin` |

Each package installs only on the release it was built for. On Arch, the
release's `PKGBUILD` builds the same package from source with
`makepkg -si`.

The packages aren't signed with a key yet, which is why openSUSE needs
`--allow-unsigned-rpm`, and they aren't in a repository, so they don't
update with your system. To check a download, get `SHA256SUMS` from the same
release, and run `sha256sum --check --ignore-missing SHA256SUMS` in the
folder with the file. Each file also has a build attestation from GitHub,
which shows that the release workflow built it from the tagged commit:

```sh
gh attestation verify FILE --repo youngoat911/pinakin --signer-workflow youngoat911/pinakin/.github/workflows/release.yml
```

Removing a package keeps your captures, your config (`~/.config/pinakin`)
and the audit log (`~/.local/state/pinakin`).

Then install the portal backend for your compositor if you don't have it:
`xdg-desktop-portal-gnome` for niri, `xdg-desktop-portal-hyprland` for
Hyprland, or `xdg-desktop-portal-cosmic` for COSMIC.

### Video encoders

Recordings are H.264. Pinakin uses the first encoder that works, in this
order: VA-API hardware encoding (`vah264enc`), then `x264enc`, then OpenH264
(`openh264enc`). The packages install a software encoder where the distro's
default repositories have one:

| Distro | Installed with Pinakin | Optional, from other repositories |
| --- | --- | --- |
| Fedora | `gstreamer1-plugin-openh264` (recommended; its library comes from Fedora's Cisco repository, which is on by default) | `gstreamer1-plugins-ugly` from RPM Fusion, for x264enc |
| openSUSE | OpenH264 through `gstreamer-plugins-bad`; it needs `libopenh264-8` from openSUSE's openh264 repository, which is on by default | `gstreamer-plugins-ugly-codecs` from Packman, for x264enc |
| Arch | `gst-plugins-ugly` (x264enc) and `gst-plugins-bad` (OpenH264) | `gst-plugin-va`, for VA-API |
| Debian, Ubuntu | `gstreamer1.0-plugins-bad` (OpenH264); `gstreamer1.0-plugins-ugly` (x264enc) is recommended | |

Hardware encoding also needs your GPU's VA-API driver, such as
`intel-media-driver` for recent Intel GPUs. If no encoder works, recording
fails with `encoder_unavailable`, and the message names the package to
install for your distro. The daemon logs which encoder it picked:
`journalctl --user -u pinakin | grep encoder`.

## From source

`packaging/install.sh` installs the build dependencies (it asks for your
password), Rust if needed, and builds and installs Pinakin into `~/.local`:
`pinakin`, the `pinakin-app` window, a menu entry and the daemon's systemd
user unit, in `~/.local/share/systemd/user/`. It works on Arch, Fedora,
Debian/Ubuntu and openSUSE.

```sh
curl -fsSL https://raw.githubusercontent.com/youngoat911/pinakin/main/packaging/install.sh | bash
```

Or from a clone:

```sh
git clone https://github.com/youngoat911/pinakin.git && cd pinakin && ./packaging/install.sh
```

Run it with `--help` for the options, and `--uninstall` to remove it; that
keeps your captures and config.

It installs only the packages you're missing, and the portal backend for
your compositor if it can tell which one you run. On GNOME, it selects
`xdg-desktop-portal-gnome`. Each step shows as one line; the output of the
package manager, git and cargo goes to `~/.local/state/pinakin/install.log`,
and if a step fails the script prints the end of that log. It warns if
`~/.local/bin` isn't on your `PATH`, or if no H.264 encoder is found.

To build by hand instead, you need Rust 1.92 or later, GStreamer with the
PipeWire plugin, and for the desktop app WebKitGTK 4.1, libsoup 3 and an
AppIndicator library (on Fedora: `webkit2gtk4.1-devel libsoup3-devel
libappindicator-gtk3-devel`). Package names differ by distro.

```sh
cargo build --release -p pinakin-cli -p pinakin-app
install -Dm755 target/release/pinakin target/release/pinakin-app -t ~/.local/bin
```

## The daemon

The daemon owns the screen capture. You don't start it yourself: the CLI,
the app and the MCP server start it when they need it.

- When the systemd user unit is installed and the user manager knows your
  Wayland display, they start it with `systemctl --user start pinakin`. Its
  logs then go to the journal: `journalctl --user -u pinakin`.
- Otherwise they start it as a background process, whose logs are
  discarded. Run `pinakin daemon --verbose` in a terminal to see them.

The user manager knows your display when the compositor imports it, as
niri does, and Hyprland does under uwsm. To check yours:
`systemctl --user show-environment | grep WAYLAND_DISPLAY`.

You can start the daemon with your session instead:
`systemctl --user enable pinakin`. That works on compositors that start
`graphical-session.target`.

## Starting the app at login

Settings › General › "Start in the tray when you log in" adds an autostart
entry in `~/.config/autostart/`. It is off by default. The entry runs
`pinakin-app --hidden`, which starts in the tray without opening the window.
niri runs autostart entries. Hyprland doesn't by itself, so add
`pinakin-app --hidden` to its start-up commands instead (or use uwsm); see
[compositors.md](compositors.md#hyprland) for Hyprland 0.57's Lua and for
older versions.
On COSMIC, check after your next login; if the app didn't start, add
`pinakin-app --hidden` to your session's startup apps.

## Next

- [usage.md](usage.md): the commands, the app and the config file.
- [compositors.md](compositors.md): portal backends and keybinds.
- [mcp.md](mcp.md): connecting Claude Code and Codex.
- [privacy.md](privacy.md): what agents can see, and what the controls do.
