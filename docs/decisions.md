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

## Open issues

- **O1. Hyprland is unchecked (R11).** `pinakin shot` has been checked on niri only. Each milestone also needs COSMIC.
- **O2. An auto-started daemon's logs are discarded.** Its stderr is closed (D15), so logs are lost until the systemd unit in M7 sends them to the journal. Run `pinakin daemon --verbose` by hand to debug.
- **O3. Mixed-scale monitors are untested.** D21 assumes one scale across the portal image. This needs a two-monitor check with different scales.
- **O4. The monitor layout is read per request, not cached.** The Wayland query runs for each display or region capture. That's cheap and always current. Revisit only if it shows up in profiles.
