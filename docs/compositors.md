# Compositor setup

Pinakin captures the screen through `xdg-desktop-portal`, so each
compositor needs its portal backend. Wayland doesn't let apps grab global
keys, so keybinds live in the compositor's config.

| Compositor | Portal backend | Portal config the compositor ships |
| --- | --- | --- |
| niri | `xdg-desktop-portal-gnome` | `niri-portals.conf`: `default=gnome;gtk;` |
| Hyprland | `xdg-desktop-portal-hyprland` | `hyprland-portals.conf`: `default=hyprland;gtk;` |
| COSMIC | `xdg-desktop-portal-cosmic` | `cosmic-portals.conf`: `default=cosmic;gtk;` |

Copies of these files are in [`config/portals/`](../config/portals) and, once
a package is installed, in `/usr/share/pinakin/examples/portals/`. The
compositor's package normally installs its file in
`/usr/share/xdg-desktop-portal/`, so you only need a copy in
`~/.config/xdg-desktop-portal/` if yours is missing or you want to change
it. Restart the portal after a change:
`systemctl --user restart xdg-desktop-portal`.

The default keys are the same everywhere:

| Action | Keys | Command |
| --- | --- | --- |
| Screenshot of an area (drag to select) | Super+Shift+S | `pinakin-app --select` |
| Screenshot of the whole screen | Super+Shift+A | `pinakin shot` |
| Record an area (drag to select) | Super+Alt+A | `pinakin-app --select-record` |
| Start or stop recording | Super+Alt+V | `pinakin toggle` |
| Switch private mode | Super+Shift+X | `pinakin private` |
| Show or hide the Pinakin window | Super+Shift+O | `pinakin-app --toggle` |

Settings › Shortcuts in the app shows these with your own keys, and warns
about keys your config already uses (on niri).

## niri

Settings › Shortcuts reads your niri config and can write the binds to
`~/.config/niri/pinakin.kdl`. Or copy [`config/niri.kdl`](../config/niri.kdl)
there yourself. Then add this line to `~/.config/niri/config.kdl` once:

```kdl
include "pinakin.kdl"
```

niri reloads its config when you save it. niri runs XDG autostart entries
and imports `WAYLAND_DISPLAY` into systemd, so the tray autostart and the
systemd unit work without more setup.

## Hyprland

Hyprland 0.57 removed its old config format and reads only Lua
(`~/.config/hypr/hyprland.lua`). Copy
[`config/hyprland.lua`](../config/hyprland.lua) to
`~/.config/hypr/pinakin.lua` and add this line to `hyprland.lua` once:

```lua
require("pinakin")
```

Hyprland 0.56 and older read `~/.config/hypr/hyprland.conf`: copy the
lines from [`config/hyprland.conf`](../config/hyprland.conf) there instead,
or copy the file next to it and add `source = ~/.config/hypr/pinakin.conf`.
Settings › Shortcuts has both. Check for clashes first: `hyprctl binds`
lists the keys in use. Hyprland's default config binds Super+Shift+S to
move a window to the special workspace; remove that bind, or give Pinakin's
area screenshot other keys.

Hyprland doesn't run XDG autostart entries by itself. To start the app in
the tray at login, and to let clients start the daemon through systemd (the
user manager needs your display; uwsm does this too), add this to
`hyprland.lua`:

```lua
hl.on("hyprland.start", function()
  hl.exec_cmd("pinakin-app --hidden")
  hl.exec_cmd("dbus-update-activation-environment --systemd WAYLAND_DISPLAY XDG_CURRENT_DESKTOP")
end)
```

On Hyprland 0.56 and older, the same is
`exec-once = pinakin-app --hidden` and
`exec-once = dbus-update-activation-environment --systemd WAYLAND_DISPLAY XDG_CURRENT_DESKTOP`
in `hyprland.conf`.

## COSMIC

Add the commands in Settings › Keyboard › Keyboard Shortcuts › Custom
Shortcuts. The menu names vary between COSMIC versions. Whether COSMIC runs
the tray autostart entry and imports `WAYLAND_DISPLAY` into systemd hasn't
been checked yet (see the release checklist).

## Checking the portal

If a capture fails with `portal_unavailable`, the backend isn't running or
isn't chosen. These show what is installed and running:

```sh
ls /usr/share/xdg-desktop-portal/ /usr/share/xdg-desktop-portal/portals/
systemctl --user status xdg-desktop-portal
```
