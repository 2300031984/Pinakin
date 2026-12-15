# Decisions

Choices made where review.md is ambiguous. Each entry gives the milestone, the choice, and why.

## M1

### D1. Only the crates M1 needs exist so far
Only `crates/core` and `crates/cli` were created. `daemon`, `mcp`, `app/`, `packaging/`, `config/` and the root `tests/` are added in the milestones that need them, in the places section 4 gives. Empty placeholder crates would add nothing that can be tested.

### D2. The M1 integration test lives in `crates/cli/tests/`
Section 4 reserves the root `tests/` for daemon and MCP integration tests. The M1 test runs the `pinakin` binary, and Cargo exposes `CARGO_BIN_EXE_pinakin` only to tests in the same package. The mock portal is in `crates/cli/tests/support/`. When the daemon tests need it in M2, it can be moved to a shared location.

### D3. The mock portal runs on a private `dbus-daemon`
Tests start their own `dbus-daemon` with no service directories and point `DBUS_SESSION_BUS_ADDRESS` at it. This means the real portal is never contacted and nothing is auto-activated. Running the tests requires `dbus-daemon`.

### D4. M1 screenshots are full screen, non-interactive PNGs
M1 lists only "portal screenshot, paths, timestamps", so `pinakin shot` takes a full-screen capture (`interactive=false`) and saves a PNG. Display and region selection, JPEG output and clipboard copy (section 5.1) are not assigned to a milestone. They are not implemented yet: see the M1 report.

### D5. The output folder is a `--dir` flag, defaulting to `$XDG_PICTURES_DIR/Pinakin`
Section 5.1 asks for a configurable folder, and the config file (5.5) is not assigned to a milestone. The simplest option that satisfies M1 is a flag, with `~/Pictures/Pinakin` as the fallback when the XDG picture dir is unset.

### D6. File names are `pinakin-YYYY-MM-DD_HH-MM-SS.png` in local time
These names sort chronologically. On a collision within the same second, `-2`, `-3` and so on is appended. Files are created with `create_new`, so an existing file is never overwritten.

### D7. The portal's own file is moved, not copied
The portal writes its image to a location chosen by the backend (on niri via xdg-desktop-portal-gnome, `~/Pictures/Screenshots/`). Pinakin copies it into the output folder and then deletes the portal's file, so each capture leaves exactly one file. Only the file the portal returned for this request is removed.

### D8. Portal results are checked for the PNG signature
The portal does not state the image format. Saving as `.png` requires the PNG signature; otherwise the error code is `unexpected_format`, nothing is written, and the portal's file is kept.

### D9. Errors carry a stable code
Every core error has a `code()` (`portal_denied`, `portal_cancelled`, `portal_unavailable`, and so on), and the CLI prints `pinakin: error [code]: message`. This prepares for the structured errors that 5.3 requires, and it gives the "clear message when the portal denies access" from 5.4.

### D10. Logging goes to stderr, with `--verbose` raising the level to debug
Section 6 asks for structured logs to the journal. A process run by systemd has its stderr routed to the journal, so M1 uses `tracing` to stderr (default level `warn`, overridable by `RUST_LOG`). A native journald writer can be added with the daemon if it's needed.

### D11. Portal response codes map to errors
Code 1 maps to `portal_cancelled`, and any other non-zero code maps to `portal_denied`. The portal spec uses 2 for "other", which covers permission denial.
