# Pinakin

A screen recorder and screenshot tool for Linux Wayland, written in Rust. AI agents such as Claude Code and Codex can capture real screenshots and recordings of the app over MCP, so they can see their own UI work without anyone pasting images.

> **Status:** 0.1.0, the first release. Pinakin has been used day to day only on Fedora 44 with niri. Capture on Hyprland and COSMIC is untested, and GNOME has had one short check. See [docs/release-checklist.md](docs/release-checklist.md) for what has been checked where.

## Features (planned for v1)

- Screenshots of the full screen, a display, or an area you drag out on the screen, like the Snipping Tool
- Screen recording to MP4 (H.264) with hardware encoding when available
- Agent control over MCP, with private mode, approval, scoped captures, and an audit log
- Desktop UI (Tauri 2) for captures, gallery, agent activity, and settings
- Targets Hyprland, niri, and COSMIC; GNOME Wayland has had limited capture testing

## Supported platforms

| Distro                     | Compositor             |
| -------------------------- | ---------------------- |
| Arch, CachyOS, EndeavourOS | Hyprland, niri, COSMIC |
| Fedora                     | Hyprland, niri, COSMIC |
| Debian, Ubuntu, Pop!\_OS   | Hyprland, niri, COSMIC |
| openSUSE                   | Hyprland, niri, COSMIC |

Pinakin needs a Wayland session. X11-only sessions are not supported.

GNOME uses the Mutter compositor. Pinakin detects GNOME in the Shortcuts page, including Ubuntu's `ubuntu:GNOME` desktop value. On one Ubuntu GNOME Wayland session, an earlier build successfully listed the display and used MCP to take a screenshot, record a short video, and extract a frame. That was a single-monitor check, not full GNOME support testing. The newer scoped-capture safeguards below have not yet been tested on GNOME.

To check your current session, run:

```sh
printf 'Desktop: %s\nSession: %s\n' "$XDG_CURRENT_DESKTOP" "$XDG_SESSION_TYPE"
```

For example, `ubuntu:GNOME` and `wayland` indicate an Ubuntu GNOME Wayland session, not Hyprland, niri, or COSMIC.

## Requirements

- PipeWire and WirePlumber
- `xdg-desktop-portal`, plus the backend for your compositor:
  - Hyprland: `xdg-desktop-portal-hyprland`
  - niri: `xdg-desktop-portal-gnome`
  - COSMIC: `xdg-desktop-portal-cosmic`
  - GNOME Wayland (limited testing): `xdg-desktop-portal-gnome`
- GStreamer with the PipeWire plugin and encoder plugins (`x264enc`, or a hardware encoder)
- Rust stable (to build from source); the desktop app needs Rust 1.92 or later
- For the desktop app: WebKitGTK 4.1, libsoup 3 and an AppIndicator library (Fedora: `webkit2gtk4.1-devel libsoup3-devel libappindicator-gtk3-devel`)

Package names differ by distro. Search your package manager if a name doesn't match.

## Installation

### From a package

Each [release](https://github.com/youngoat911/pinakin/releases) has a package for Fedora 44 and 45, openSUSE Tumbleweed and Leap 16.0, Arch, Debian 13, and Ubuntu 24.04 and 26.04, for x86_64. The release notes give one install command per distro. On Fedora 45, for example:

```sh
sudo dnf install https://github.com/youngoat911/pinakin/releases/download/v0.1.0/pinakin-0.1.0-1.fc45.x86_64.rpm
```

The packages use your distro's GStreamer and encoders, and install the menu entry and the daemon's systemd user unit. They aren't signed or in a repository yet, so they don't update with your system; the release notes show how to check a download against `SHA256SUMS` and its build attestation. [docs/install.md](docs/install.md) has the command for every distro, the video encoders each distro offers, and how the daemon starts. Then install the portal backend for your compositor (see [Requirements](#requirements)).

### From source

The install script builds Pinakin from source and installs everything: the system packages (it asks for your password), Rust if needed, then `pinakin`, the `pinakin-app` window, a menu entry and the daemon's systemd user unit in `~/.local`. It works on Arch, Fedora, Debian/Ubuntu and openSUSE.

```sh
curl -fsSL https://raw.githubusercontent.com/youngoat911/pinakin/main/packaging/install.sh | bash
```

Or from a clone:

```sh
git clone https://github.com/youngoat911/pinakin.git && cd pinakin && ./packaging/install.sh
```

Options:

| Option | What it does |
| --- | --- |
| `--no-app` | Builds only the CLI, daemon and MCP server (no WebKitGTK needed) |
| `--no-deps` | Skips the system packages |
| `--deps-only` | Installs the packages and Rust, then stops (for contributors) |
| `--prefix DIR` | Installs under `DIR` instead of `~/.local` |
| `--yes` | Doesn't ask before installing packages |
| `--uninstall` | Removes what the script installed; keeps your captures and config |
| `--verbose` | Shows the full output of every step |

It installs only the packages you're missing, and the portal backend for your compositor if it can tell which one you run. On GNOME, it selects `xdg-desktop-portal-gnome`. Each step shows as one line; the output of the package manager, git and cargo goes to `~/.local/state/pinakin/install.log`, and if a step fails the script prints the end of that log. It warns if `~/.local/bin` isn't on your `PATH`, or if no H.264 encoder is found.

To build by hand instead:

```sh
cargo build --release -p pinakin-cli -p pinakin-app
install -Dm755 target/release/pinakin target/release/pinakin-app -t ~/.local/bin
```

## Usage

```sh
pinakin shot        # take a screenshot
pinakin toggle      # start or stop a recording
pinakin private     # switch private mode (or: private on | private off)
pinakin daemon      # run the background service
pinakin mcp         # run the MCP server for agents
pinakin status      # show daemon and recording state
```


### Desktop app

```sh
pinakin-app            # open the window (a second run shows the open one)
pinakin-app --toggle   # show or hide the window, for a keybind
pinakin-app --hidden   # start in the tray, for autostart
pinakin-app --select   # drag out an area of the screen and save it (Super+Shift+S)
pinakin-app --select-record  # drag out an area and record it
```

The window has four pages:
- **Home:** take a screenshot, select an area or record, switch private mode, and see what is being captured and for whom.
- **Gallery:** your captures with thumbnails. Filter them by kind and by source (you or an agent), and open, copy, show in the folder or delete them.
- **Agent activity:** the audit log, live.
- **Settings:** the config file's settings. It also connects Claude Code or Codex in one click, lists the agents you approved (so you can revoke one), and shows the keybinds to paste for your compositor.

The tray icon is grey when idle, red while recording, and violet in private mode. Its menu has the quick actions and Quit. Closing the window keeps the app in the tray. Quitting the app never stops the daemon or a recording. The theme follows your system's dark or light setting.

`shot` and `toggle` take `--display NAME` or `--region X,Y,W,H` (compositor coordinates). `toggle` also takes `--fps N` (1 to 120). Without `--display` or `--region`, `toggle` records the monitor you choose in the portal dialog. After the first time, Pinakin remembers your choice and skips the dialog. Recordings are saved as MP4 (H.264) in `~/Videos/Pinakin/`.

Display- and region-scoped recordings require the portal to report the shared monitor's position and size; otherwise they fail with `source_unverified`. Scoped screenshots, and areas selected with `pinakin-app --select`, are unavailable when display scales differ or cannot be determined, because their crop cannot be verified safely.

### Keyboard shortcuts

Wayland doesn't let apps grab global keys, so the binds live in your compositor's config.

**niri:** open Settings › Shortcuts in the app. It reads your niri config, shows which keys are free, and saves the binds to `~/.config/niri/pinakin.kdl`. Then add this line to `~/.config/niri/config.kdl` once:

```kdl
include "pinakin.kdl"
```

niri reloads its config as soon as you save it. Or write the binds yourself:

```kdl
binds {
    Mod+Shift+S { spawn "pinakin-app" "--select"; }
    Mod+Shift+A { spawn "pinakin" "shot"; }
    Mod+Alt+V { spawn "pinakin" "toggle"; }
}
```

**Hyprland 0.57 and newer** read only Lua. Save the binds as `~/.config/hypr/pinakin.lua` and add `require("pinakin")` to `hyprland.lua`:

```lua
hl.bind("SUPER + SHIFT + S", hl.dsp.exec_cmd("pinakin-app --select"))
hl.bind("SUPER + SHIFT + A", hl.dsp.exec_cmd("pinakin shot"))
hl.bind("SUPER + ALT + V", hl.dsp.exec_cmd("pinakin toggle"))
```

**Hyprland 0.56 and older** (`~/.config/hypr/hyprland.conf`):

```
bind = $mainMod SHIFT, S, exec, pinakin-app --select
bind = $mainMod SHIFT, A, exec, pinakin shot
bind = $mainMod ALT, V, exec, pinakin toggle
```

**COSMIC:** add the commands in Settings → Keyboard → Keyboard Shortcuts → Custom. Menu names vary by version.

**GNOME:** open Settings › Shortcuts in Pinakin for the commands and keys, then add them in GNOME's keyboard settings as custom shortcuts. Check for clashes with existing shortcuts first.

On Hyprland and COSMIC, check for clashes with your existing binds first. Hyprland's default config uses Super+Shift+S to move a window to the special workspace: remove that bind, or give Pinakin's area screenshot other keys. Settings › Shortcuts in the app has the lines for every action.

### Portal backends

Each compositor's package normally ships its portal config. Copies, with notes, are in [`config/portals/`](config/portals); [docs/compositors.md](docs/compositors.md) explains when you need one.

| Compositor | Backend                       | Entry                  |
| ---------- | ----------------------------- | ---------------------- |
| Hyprland   | `xdg-desktop-portal-hyprland` | `default=hyprland;gtk` |
| niri       | `xdg-desktop-portal-gnome`    | `default=gnome;gtk`    |
| COSMIC     | `xdg-desktop-portal-cosmic`   | `default=cosmic;gtk`   |

## Configuration

Settings live in `~/.config/pinakin/config.toml`. The UI edits the same file.

```toml
[output]
screenshot_dir = "~/Pictures/Pinakin"
video_dir      = "~/Videos/Pinakin"
screenshot_format = "png"

[recording]
fps       = 30
container = "mp4"

[privacy]
private_mode       = false        # private mode when the daemon starts
agent_approval     = "ask-once"   # "always" | "ask-once" | "never"
agent_full_display = false        # let agents capture without a display or region
audit_log_days     = 30           # 0 keeps the audit log forever
```

The daemon reads the file on every request, so changes apply without a restart. Private mode itself is switched at runtime with `pinakin private`.

## Agent integration (MCP)

Pinakin exposes its capture tools over MCP, so agents can see the screen.

```sh
# Claude Code
claude mcp add pinakin -- pinakin mcp
```

For Codex, add this to `~/.codex/config.toml`:

```toml
[mcp_servers.pinakin]
command = "pinakin"
args = ["mcp"]
```

Add `--scope user` to the Claude Code command to make the server available in every project. Check each client's documentation for the current syntax. The server starts the daemon on its first tool call. More, including the errors agents may see: [docs/mcp.md](docs/mcp.md).

Tools:

| Tool                           | Purpose                                              |
| ------------------------------ | ---------------------------------------------------- |
| `screenshot`                   | Capture the screen, a display or a region, and return the image |
| `record_start` / `record_stop` | Start and stop a recording                                      |
| `record_status`                | List active recordings                                          |
| `latest_screenshots`           | Return recent screenshots as images (default 5)                 |
| `extract_frames`               | Return frames from a recording at given timestamps              |
| `list_displays`                | List monitors with position, size and scale                     |
| `list_captures`                | List recent screenshots and recordings                          |

Images sent to the agent are scaled to at most 1920 px on the longer edge. The saved files keep full resolution. `extract_frames` reads only recordings in Pinakin's video folder. Errors come back as JSON with a code, such as `{"error": {"code": "no_display", ...}}`.

Agents must pass a `display` or `region`, unless you set `agent_full_display = true`. The first time an agent captures, a desktop notification asks you to allow it. Every agent call is written to the audit log, and private mode refuses them all.

## Privacy

The full privacy model, including what each setting does, is in [docs/privacy.md](docs/privacy.md).

**Approval is a guardrail, not a security boundary.** Client names are self-reported, and any program running as you can call the CLI or edit the config. To keep an agent out for sure, run it as another user or in a sandbox.

- Captures happen only through the desktop portal, so the compositor asks for consent.
- **Private mode** blocks all capture from any source: `pinakin private on`, or bind `pinakin private` to a key. Switching it on stops a running recording.
- Agents must pass a display or region. Windows are not supported. Full-display capture for agents must be enabled with `agent_full_display = true`.
- **Approval:** the first capture by each agent shows a notification with Allow and Deny (`agent_approval = "ask-once"`). Allowed agents are remembered in `~/.local/state/pinakin/approvals.json`. Delete an entry to be asked again.
- A visible indicator shows when something is being captured, and which client is doing it.
- The audit log is stored locally in `~/.local/state/pinakin/audit.jsonl`: time, client, tool, arguments and result. Image pixels are not logged.
- No telemetry and no network access.

Limitation: on Wayland, apps cannot identify each other's windows. Pinakin cannot automatically exclude password managers or other sensitive windows. Use private mode or region scope when that matters.

## Development

```sh
cargo build           # build all crates except the app
cargo test            # run unit and integration tests
cargo clippy          # lint
cargo fmt             # format (CI checks it, with rustfmt.toml)
cargo run -p pinakin-app   # build and run the desktop app
cargo test --workspace     # include the app's tests
```

Layout:

```
pinakin/
├── crates/
│   ├── core/      # capture, portal, encoding, paths
│   ├── daemon/    # state, IPC server, consent, audit log
│   ├── mcp/       # MCP server
│   └── cli/       # command-line entry point
├── app/           # Tauri UI: src-tauri/ (Rust) and ui/ (HTML, CSS, JS)
├── config/        # example compositor binds and portals config
├── packaging/     # install.sh, the rpm spec, PKGBUILD, .deb builder, systemd unit, release scripts
└── docs/          # install, compositors, MCP, privacy, decisions, releasing, release checklist
```

## Roadmap

- [x] M1: core screenshot (merged to `main`)
- [x] M2: daemon and IPC (merged to `main`)
- [x] M3: recording (merged to `main`)
- [x] M4: MCP server (merged to `main`)
- [x] M5: consent, privacy, audit (merged to `main`)
- [x] M6: UI (merged to `main`)
- [x] M7: packaging and docs (merged to `main`)
- [ ] 0.1.0: the first release, built by the release workflow ([docs/releasing.md](docs/releasing.md))

## Contributing

Contributions are welcome. See [docs/CONTRIBUTING.md](docs/CONTRIBUTING.md) to set up in one command, run the tests and open a pull request. Issues labelled `good first issue` are a good place to start.

## Out of scope (v1)

Audio capture, webcam overlay, cursor overlay, pause and resume, in-app editing, cloud upload, scheduled recording, GIF export, Windows and macOS, Flatpak and Snap packaging, X11-only sessions, and a plugin system.

## License

Pinakin is licensed under either of [Apache License 2.0](LICENSE-APACHE) or [MIT](LICENSE-MIT), at your option. The packages don't bundle GStreamer or any encoder: they use your distro's, under those packages' own licences.
