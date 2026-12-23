# Installing Pinakin

Pinakin runs on Wayland compositors: Hyprland, niri and COSMIC. It needs
PipeWire, `xdg-desktop-portal` with the backend for your compositor, and
GStreamer. The packages pull in everything except the portal backend, which
depends on your compositor (see [compositors.md](compositors.md)).

## From a package

Each release has packages for Fedora, openSUSE, Arch and Debian/Ubuntu. They
install `pinakin`, `pinakin-app`, the menu entry, the icons, a systemd user
unit for the daemon, the example configs in `/usr/share/pinakin/examples/`,
and the licences. They never bundle GStreamer or an encoder: those come from
your distro.

| Distro | Install | Remove |
| --- | --- | --- |
| Fedora 44 | `sudo dnf install ./pinakin-0.1.0-1.fc44.x86_64.rpm` | `sudo dnf remove pinakin` |
| openSUSE Tumbleweed, Leap 16.0 | `sudo zypper install --allow-unsigned-rpm ./pinakin-0.1.0-1.*.x86_64.rpm` | `sudo zypper remove pinakin` |
| Arch, CachyOS, EndeavourOS | `sudo pacman -U pinakin-0.1.0-1-x86_64.pkg.tar.zst` | `sudo pacman -R pinakin` |
| Debian 13, Ubuntu 24.04 and 26.04, Pop!_OS | `sudo apt install ./pinakin_0.1.0-1_amd64.deb` | `sudo apt purge pinakin` |

The packages aren't signed yet, which is why openSUSE needs
`--allow-unsigned-rpm`. Removing a package keeps your captures, your config
(`~/.config/pinakin`) and the audit log (`~/.local/state/pinakin`).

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

`packaging/install.sh` installs the build dependencies, Rust if needed, and
builds and installs Pinakin into `~/.local`:

```sh
git clone https://github.com/youngoat911/pinakin.git && cd pinakin && ./packaging/install.sh
```

Run it with `--help` for the options, and `--uninstall` to remove it. It also
installs the systemd user unit, in `~/.local/share/systemd/user/`.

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

- [compositors.md](compositors.md): portal backends and keybinds.
- [mcp.md](mcp.md): connecting Claude Code and Codex.
- [privacy.md](privacy.md): what agents can see, and what the controls do.
