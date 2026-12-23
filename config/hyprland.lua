-- Pinakin's keybinds for Hyprland 0.57 and newer. Load them with require("pinakin") in hyprland.lua.
--
-- Hyprland 0.57 reads only Lua (~/.config/hypr/hyprland.lua). Copy this file
-- to ~/.config/hypr/pinakin.lua and add this line to hyprland.lua once:
--
--     require("pinakin")
--
-- For Hyprland 0.56 and older, which read hyprland.conf, use hyprland.conf
-- from this folder instead. Check that the keys aren't bound already
-- (hyprctl binds lists them). Hyprland's own default config binds
-- SUPER + SHIFT + S to move a window to the special workspace: remove that
-- line, or give Pinakin's area screenshot other keys. Settings › Shortcuts in the app shows the
-- same lines with your keys.

hl.bind("SUPER + SHIFT + S", hl.dsp.exec_cmd("pinakin-app --select"))
hl.bind("SUPER + SHIFT + A", hl.dsp.exec_cmd("pinakin shot"))
hl.bind("SUPER + ALT + A", hl.dsp.exec_cmd("pinakin-app --select-record"))
hl.bind("SUPER + ALT + V", hl.dsp.exec_cmd("pinakin toggle"))
hl.bind("SUPER + SHIFT + X", hl.dsp.exec_cmd("pinakin private"))
hl.bind("SUPER + SHIFT + O", hl.dsp.exec_cmd("pinakin-app --toggle"))

-- Start Pinakin in the tray at login. Hyprland doesn't run XDG autostart
-- entries by itself, so the app's "Start in the tray" switch needs this
-- (or uwsm). The second command lets Pinakin start its daemon through
-- systemd, with logs in the journal (not needed under uwsm):
--
-- hl.on("hyprland.start", function()
--   hl.exec_cmd("pinakin-app --hidden")
--   hl.exec_cmd("dbus-update-activation-environment --systemd WAYLAND_DISPLAY XDG_CURRENT_DESKTOP")
-- end)
