# Decisions

Choices made where review.md is ambiguous. Each entry gives the milestone, the choice, and why. Entries replaced by a later decision are marked **Superseded** and kept for history. R-numbers refer to the "Resolved decisions" table in review.md.

## M1

### D1. Crates are added in the milestone that needs them
M1 created `core` and `cli`, and M2 adds `daemon`. `mcp`, `app/`, `packaging/` and `config/` come later, in the places section 4 gives.

### D2. Test locations — *Superseded by R12 and R14*
CLI tests live in `crates/cli/tests/`, and daemon tests in `crates/daemon/tests/`. There is no root `tests/` folder. See D16 for the shared mock portal.

### D3. The mock portal runs on a private `dbus-daemon`
Tests start their own `dbus-daemon` with no service directories and point the code under test at it. This means the real portal is never contacted and nothing is auto-activated. Running the tests requires `dbus-daemon`.

### D4. M1 screenshots are full-screen PNGs — *Superseded by R7 and R16 (M2)*

### D5. Output folder as a flag — *Superseded by D20 (config file, M2)*
`--dir` still exists and overrides the config.

### D6. File names are `pinakin-YYYY-MM-DD_HH-MM-SS.<ext>` in local time
These names sort chronologically. On a collision within the same second, `-2`, `-3` and so on is appended. Files are created with `create_new`, so an existing file is never overwritten.

### D7. The portal's own file is moved, not copied (confirmed by R9)
After saving, Pinakin deletes the image the portal wrote for that request, and only that file. If saving fails, the portal's file is kept.

### D8. Portal PNG check — *Superseded by D24 (M2)*

### D9. Errors carry a stable code
Every error has a machine-readable code, and the CLI prints `pinakin: error [code]: message`. The codes so far are:

`no_session_bus`, `portal_unavailable`, `portal_cancelled`, `portal_denied`, `portal_timeout`, `portal_protocol`, `unsupported_uri`, `no_display`, `invalid_region`, `invalid_request`, `config_invalid`, `image_error`, `no_output_dir`, `io`, `daemon_unavailable`, `daemon_protocol`, `daemon_start`, `internal`.

### D10. Logging goes to stderr, with `--verbose` raising the level to debug
A process run by systemd has its stderr routed to the journal. `RUST_LOG` overrides the level. Also see open issue O2.

### D11. Portal response codes map to errors
Code 1 maps to `portal_cancelled`, and any other non-zero code maps to `portal_denied`.

## M2

### D12. The IPC protocol is one JSON line each way, one request per connection
The client writes one JSON object and a newline, the daemon answers the same way, then closes the connection. A request may be at most 64 KiB. Requests are `{"cmd":"screenshot", ...}` or `{"cmd":"status"}`. Unknown commands and unknown fields are rejected with `invalid_request`. Replies are `{"ok":{...}}` or `{"error":{"code","message"}}`. This is the simplest framing that gives structured errors (5.3), and the MCP server can reuse it in M4. The protocol types and the client live in the `daemon` crate, because both the CLI and MCP need them.

### D13. Socket, permissions and single instance
- **Paths:** the socket is `$XDG_RUNTIME_DIR/pinakin/daemon.sock` and the lock file is `$XDG_RUNTIME_DIR/pinakin/daemon.lock`.
- **Permissions:** the directory is `0700` and the socket `0600` (section 6).
- **Single instance:** a daemon takes an exclusive lock on the lock file and writes its pid into it. A second daemon finds the lock held, prints "already running" and exits with status 0. Only the lock holder may delete a leftover socket, so a stale socket from a crash is replaced safely.
- **Shutdown:** the daemon stops on SIGINT or SIGTERM and removes its socket.

### D14. Portal captures run one at a time
Screenshot requests wait their turn for the portal. `status` and request validation don't wait. This is how "two clients can call the daemon concurrently without conflicts" is met: each client gets its own correct result and file, and the portal never sees overlapping requests (tested in `crates/daemon/tests/daemon.rs` and `crates/cli/tests/shot.rs`).

### D15. Auto-starting the daemon (R17)
If the socket doesn't answer, `pinakin shot` runs its own executable as `pinakin daemon` in a new process group, with stdin, stdout and stderr closed. It then polls the socket every 50 ms for up to 5 s, and otherwise fails with `daemon_unavailable`. When several clients start at once, they may each spawn a daemon. The lock (D13) makes all but one exit. `pinakin status` never starts the daemon. It prints `daemon: not running` and exits with status 1.

### D16. The mock portal lives in `crates/daemon/tests/support/`
The CLI tests include it with `#[path = "../../daemon/tests/support/mod.rs"]`. R14 rules out a test-only crate, and copying it would leave two mocks to keep in sync.

### D17. Test seams are constructor options, not environment variables
`server::Options` takes the D-Bus address, the portal timeout and the display source. Tests pass a private bus, a 300 ms timeout and a fixed monitor list. The real daemon uses the session bus, 30 s (R8) and Wayland. The CLI tests use only standard variables (`XDG_RUNTIME_DIR`, `XDG_CONFIG_HOME` and `DBUS_SESSION_BUS_ADDRESS`), and unset `WAYLAND_DISPLAY`.

### D18. On timeout, the pending portal request is closed
After 30 s, the daemon calls `Request.Close` on the pending request, so the portal drops it. It waits at most 1 s for that call and ignores any error. The client gets `portal_timeout`.

### D19. Regions are in compositor logical coordinates
`--region X,Y,W,H` uses the same coordinates that `niri msg outputs` and `hyprctl monitors` show. Width and height must be positive, and the region must lie inside the desktop, otherwise the error is `invalid_region`. `--display` and `--region` can't be combined: clap rejects the pair, and the daemon returns `invalid_request` for it. Displays are named by connector (e.g. `eDP-1`), from `wl_output.name` or the `xdg-output` name.

### D20. Config file: README key layout, re-read on every request
- **Location:** `$XDG_CONFIG_HOME/pinakin/config.toml`, normally `~/.config/pinakin/config.toml`.
- **Keys:** they follow the README example: `[output] screenshot_dir, video_dir, screenshot_format`, `[recording] fps`, `[privacy] private_mode, agent_approval, audit_log_days`, and a `[hotkeys]` table of strings kept for reference.
- **Values:** `agent_approval` takes `always`, `ask-once` (the default, per R3) or `never`, as the README lists them. Folders must be absolute or start with `~/`.
- **Missing or unknown keys:** a missing file means all defaults. Unknown keys are ignored. In particular, `[recording] container` waits on open decision 3.
- **Reloading:** the daemon reads the file again for each request. This meets "the daemon reloads on change" (5.5) with no file watcher. If the file is invalid, the request fails with `config_invalid`. There is no fallback to the last good config, so a mistake shows up at once.
- **Placement:** the config code is in `core`, so the UI can use it in M6.
- **Scope:** M2 only *uses* `screenshot_dir` and `screenshot_format`. The other settings are parsed and validated now and used by their own milestones.

### D21. Cropping maps logical coordinates onto the portal image (R16)
The portal image is taken to cover the bounding box of all monitors. Pixels per logical unit is the image size divided by that box, computed separately for x and y. This is exact for uniform scales, such as the tested 1× and the 2× in the tests. Setups that mix scales are untested: see O3.

### D22. JPEG output
JPEGs are saved at quality 90, with the `.jpg` extension, and any alpha channel is dropped. `--format` accepts `png`, `jpeg` or `jpg`. In the config, `screenshot_format` takes `png` or `jpeg`, with `jpg` as an alias.

### D23. A relative `--dir` is resolved by the CLI
The daemon's working directory isn't the caller's, so the CLI makes `--dir` absolute before sending the request. The daemon rejects any relative `dir` with `invalid_request`.

### D24. An uncropped PNG is copied byte for byte; anything else is re-encoded
A full-screen PNG keeps the portal's exact bytes. A crop, a JPEG, or a portal image that isn't a PNG is decoded and re-encoded with the `image` crate. A file that can't be decoded gives `image_error`, nothing is written, and the portal's file is kept.

### D25. Minimum Rust version 1.89
`File::try_lock`, used for the single-instance lock, is stable from 1.89.

## M3

### D26. Full-screen recording means one monitor (resolves 5.2 vs section 10)
Section 5.2 allows full-screen recording, and section 10 rules out recording several displays at once. Decided by the user on 2026-12-16: without `--display` or `--region`, the user picks one monitor in the portal dialog. The portal is asked for monitors only (`types = 1`, `multiple = false`). Windows are not offered (R4).

### D27. Restore tokens are built in M3 (5.4)
Decided by the user on 2026-12-16. Sessions ask for `persist_mode = 2` (until revoked). The token from `Start` is saved, and passed to the next `SelectSources` so the picker is skipped.
- **Location:** `$XDG_STATE_HOME/pinakin/restore-tokens.json`, normally `~/.local/state/pinakin/`, mode `0600`, written atomically.
- **Keys:** one token per display name, plus `"*"` for "the user picks". A `--display B` recording never reuses the token for `A`.
- **Bad tokens:** an unreadable file means no tokens. Tokens are a convenience, so file errors are logged, not returned.

### D28. The shared monitor is checked against the one requested
With `--display` or `--region`, the stream's `position` and `size` must match the monitor's logical rectangle. Properties the portal doesn't report aren't checked. On a mismatch the session is closed, that display's token is dropped, and the error is `wrong_source`. The next attempt shows the picker again.

### D29. One recording at a time
A second `record_start` gets `already_recording`. `record_stop` without a recording gets `not_recording`, and with another id gets `unknown_recording`. The recording id is the file name without `.mp4`, e.g. `pinakin-2026-12-16_21-29-33`, so ids are unique wherever file names are (D6).

### D30. IPC: `record_start`, `record_stop`, and recordings in `status`
- `{"cmd":"record_start","display"?,"region"?,"fps"?,"dir"?}` replies `{"ok":{"kind":"recording_started","id","path","fps","elapsed_secs"}}`.
- `{"cmd":"record_stop","id"?}` replies `{"ok":{"kind":"recording_saved","id","path","duration_secs","size_bytes"}}`.
- `status` gains `recordings`, a list of active recordings with elapsed time.

There is no separate `record_status` command. The MCP `record_status` tool (M4) can read `status`.

### D31. `pinakin toggle` tries to start, and stops on `already_recording`
This needs no extra IPC command. A recording that ended on its own (D34) is reported by the next stop, so a toggle after the compositor closed the stream still prints the saved file. Output: `recording started: <path>`, then `recording saved: <path> (<secs> s, <bytes> bytes)`. `toggle` takes `--display`, `--region`, `--fps` and `--dir`, which only matter when starting.

### D32. Regions must lie inside one monitor; the crop happens in GStreamer
A region is recorded from the monitor that contains it, so a region across two monitors gets `invalid_region` (section 10 excludes multi-monitor recording). The crop is computed from the stream's real pixel size when its caps arrive, so HiDPI streams crop correctly. Every frame is trimmed to even width and height, which H.264 4:2:0 needs.

### D33. Encoders: VA-API first, x264 as the fallback (5.2, R5)
- **Order:** `vah264enc`, then `vah264lpenc`, then `x264enc`. The first one that encodes a 3-frame test clip is used for the life of the daemon. `openh264enc` isn't used, because 5.2 names x264 as the fallback. If none works, the error is `encoder_unavailable`.
- **Bitrate:** 8000 kbit/s at 30 fps, scaled with fps and kept between 2000 and 50000. A keyframe every 2 s.
- **x264 settings:** `speed-preset=veryfast`, `tune=zerolatency`.

### D34. A recording finishes cleanly in every case (5.2)
To finish, EOS is sent into the queue right after the source, so `mp4mux` writes its index. The triggers are:
- `record_stop` or `toggle`
- daemon shutdown on SIGINT, SIGTERM or SIGHUP
- the portal's `Session.Closed` signal, which is what a compositor exit looks like
- an error from the PipeWire source

A source that sends EOS itself is finished as well. The pipeline gets 10 s to write the file. If anything fails, the partial file is deleted and the error is `recording_failed`. That includes stopping before the first frame, which reports "no frames were received".

### D35. Constant frame rate
`pipewiresrc` timestamps frames as they arrive (`do-timestamp`), and resends the last frame every second while the screen is still (`keepalive-time=1000`). `videorate` then produces exactly `fps` frames per second, so the file plays at real speed. The reported duration runs from the first frame to the stop.

### D36. Frame rate is 1 to 120
Both the config (`[recording] fps`) and requests are checked. A value outside the range gives `config_invalid` or `invalid_request`, and the CLI rejects it before calling the daemon.

### D37. The cursor is not requested — *Superseded by D41*

### D38. Test seams for recording are constructor options (as D17)
- **`Options.video_source`:** `PipeWire` in the real daemon. Tests use `TestPattern`, which still runs the whole portal flow (session, token, PipeWire remote) and records a moving test pattern of the stream's size, optionally ending after N frames.
- **`Options.restore_tokens`:** the token file path.
- **Mock portal:** the shared mock implements ScreenCast and Session, including the `Closed` signal.
- **Tool checks:** recording tests check files with `ffprobe` (R15) and need it installed, as they need `dbus-daemon`.

### D39. Portal error messages are generic
Screenshot and ScreenCast share the portal errors, so their messages no longer say "screenshot". The codes are unchanged.

New error codes: `already_recording`, `not_recording`, `unknown_recording`, `wrong_source`, `encoder_unavailable`, `recording_failed`.

## M3 follow-ups (2026-12-21)

### D40. The picker step has a 120 s timeout (closes O6)
Decided by the user on 2026-12-21. `ScreenCast.Start` shows the picker and waits for a person, so it gets 120 s (`Options.picker_timeout`). Every other portal call keeps the 30 s of R8. Either way, a timeout gives `portal_timeout`.

### D41. The compositor draws the cursor into recordings (closes O8)
Decided by the user on 2026-12-21. If the portal's `AvailableCursorModes` includes embedded (2), `SelectSources` asks for `cursor_mode = 2`. Otherwise, including portals without that property, the portal's default is kept. Pinakin draws nothing itself, so section 10's "cursor overlay" stays out.

### D42. Recordings are fragmented MP4 (closes O9)
Decided by the user on 2026-12-21. `mp4mux` writes 1 s fragments (`fragment-duration=1000`), so a recording cut off by SIGKILL or a power loss still plays up to its last full fragment. A clean stop (D34) still writes the full index. Tested by stopping a pipeline without EOS and reading the file with `ffprobe`. These files play in browsers, VLC, mpv and ffmpeg. Very old players may not support fragmented MP4.

## Open issues

- **O1. Hyprland is unchecked (R11).** `pinakin shot` has been checked on niri only. The user will check Hyprland after setting up dual boot, around 2026-12-18 to 2026-12-19. Each milestone also needs COSMIC.
- **O2. An auto-started daemon's logs are discarded.** Its stderr is closed (D15), so logs are lost until the systemd unit in M7 sends them to the journal. Run `pinakin daemon --verbose` by hand to debug.
- **O3. Mixed-scale monitors are untested.** D21 assumes one scale across the portal image. This needs a two-monitor check with different scales.
- **O4. The monitor layout is read per request, not cached.** The Wayland query runs for each display or region capture. That's cheap and always current. Revisit only if it shows up in profiles.
- **O5. M3 is not yet checked on a real screen.** On niri, `pinakin toggle` reached the portal's picker dialog (CreateSession and SelectSources succeeded), but nobody was there to choose a monitor, so it timed out. The exit criterion (a 60 s recording plays at the correct speed) must be run by hand on niri, Hyprland and COSMIC. See "Manual M3 check" below.
- **O6.** *Closed by D40.*
- **O7. CPU use is not measured yet (section 6).** Method: record 60 s of 1080p30 with a changing screen, and run `pidstat -u -p $(cat $XDG_RUNTIME_DIR/pinakin/daemon.lock) 1 60` alongside it. Report the average `%CPU` (100% = one core) and the encoder used (logged at `info`). The target is under 15% with hardware encoding.
- **O8.** *Closed by D41.*
- **O9.** *Closed by D42.*

## Manual M3 check

Run this on each compositor:

1. `pinakin toggle`, then choose a monitor in the dialog. It prints `recording started: <path>`.
2. Play a video or move windows for 60 s, timed with a stopwatch.
3. `pinakin toggle`. It prints `recording saved: <path> (60.x s, ...)`.
4. `ffprobe -v error -count_frames -show_entries stream=codec_name,width,height,nb_read_frames:format=duration -of default=nw=1 <path>`: the duration should be 60 ± 0.5 s and the frames about 1800 at 30 fps.
5. Play the file and check that motion runs at real speed.
6. Run `pinakin toggle` again. No dialog should appear (restore token), and the second recording should start straight away.
