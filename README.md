# Pinakin

Screenshots and screen recording for Linux on Wayland, written in Rust. AI agents such as Claude Code and Codex can use it over MCP to see the apps they build, without anyone pasting images.

> **0.1.0** is the first release. It has been used day to day only on niri, on Fedora 44. Hyprland and COSMIC are untested, and GNOME has had one short check. See [Known limits](#known-limits).

## Install

**1. Install the package for your distro** (x86_64). Pick yours and run its command:

<details>
<summary>Fedora 45</summary>

```sh
sudo dnf install https://github.com/youngoat911/pinakin/releases/download/v0.1.0/pinakin-0.1.0-1.fc45.x86_64.rpm
```
</details>

<details>
<summary>Fedora 44</summary>

```sh
sudo dnf install https://github.com/youngoat911/pinakin/releases/download/v0.1.0/pinakin-0.1.0-1.fc44.x86_64.rpm
```
</details>

<details>
<summary>openSUSE Tumbleweed</summary>

```sh
sudo zypper install --allow-unsigned-rpm https://github.com/youngoat911/pinakin/releases/download/v0.1.0/pinakin-0.1.0-1.suse.tw.x86_64.rpm
```
</details>

<details>
<summary>openSUSE Leap 16.0</summary>

```sh
sudo zypper install --allow-unsigned-rpm https://github.com/youngoat911/pinakin/releases/download/v0.1.0/pinakin-0.1.0-1.suse.lp160.x86_64.rpm
```
</details>

<details>
<summary>Arch Linux, CachyOS, EndeavourOS</summary>

```sh
curl -LO https://github.com/youngoat911/pinakin/releases/download/v0.1.0/pinakin-0.1.0-1-x86_64.archlinux.pkg.tar.zst && sudo pacman -U ./pinakin-0.1.0-1-x86_64.archlinux.pkg.tar.zst
```
</details>

<details>
<summary>Debian 13</summary>

```sh
wget https://github.com/youngoat911/pinakin/releases/download/v0.1.0/pinakin_0.1.0-1+deb13_amd64.deb && sudo apt install ./pinakin_0.1.0-1+deb13_amd64.deb
```
</details>

<details>
<summary>Ubuntu 24.04, Pop!_OS 24.04</summary>

```sh
wget https://github.com/youngoat911/pinakin/releases/download/v0.1.0/pinakin_0.1.0-1+ubuntu24.04_amd64.deb && sudo apt install ./pinakin_0.1.0-1+ubuntu24.04_amd64.deb
```
</details>

<details>
<summary>Ubuntu 26.04</summary>

```sh
wget https://github.com/youngoat911/pinakin/releases/download/v0.1.0/pinakin_0.1.0-1+ubuntu26.04_amd64.deb && sudo apt install ./pinakin_0.1.0-1+ubuntu26.04_amd64.deb
```
</details>

**2. Install the portal backend for your compositor,** if you don't have it:

| Compositor | Package |
| --- | --- |
| niri | `xdg-desktop-portal-gnome` |
| Hyprland | `xdg-desktop-portal-hyprland` |
| COSMIC | `xdg-desktop-portal-cosmic` |
| GNOME | `xdg-desktop-portal-gnome` |

**3. Open Pinakin** from your app menu, or run `pinakin-app`. Its background service starts by itself.

**4. Add keyboard shortcuts.** Wayland doesn't let apps set global keys, so they go in your compositor's config. In the app, Settings › Shortcuts shows the lines for your compositor, and on niri it saves them for you. Every compositor: [docs/compositors.md](docs/compositors.md).

## Use

| To | Run | Suggested keys |
| --- | --- | --- |
| Screenshot an area (drag to select) | `pinakin-app --select` | Super+Shift+S |
| Screenshot the whole screen | `pinakin shot` | Super+Shift+A |
| Record an area | `pinakin-app --select-record` | Super+Alt+A |
| Start or stop recording | `pinakin toggle` | Super+Alt+V |
| Switch private mode | `pinakin private` | Super+Shift+X |
| Show or hide the window | `pinakin-app --toggle` | Super+Shift+O |

Screenshots go to `~/Pictures/Pinakin`, and recordings (MP4) to `~/Videos/Pinakin`. Settings live in `~/.config/pinakin/config.toml`, which the app's Settings page edits. More options, the app's pages and the config file: [docs/usage.md](docs/usage.md).

## Connect an AI agent

In the app, Settings › Connect agents does it in one click. Or, for Claude Code:

```sh
claude mcp add --scope user pinakin -- pinakin mcp
```

For Codex, add this to `~/.codex/config.toml`:

```toml
[mcp_servers.pinakin]
command = "pinakin"
args = ["mcp"]
```

Agents must ask for a display or a region, and the first time an agent captures, Pinakin asks you to allow it. The tools, and the errors agents may see: [docs/mcp.md](docs/mcp.md).

## Privacy

- Every capture goes through the desktop portal, so your compositor asks first.
- Each agent needs your approval the first time, and every agent call goes into a local audit log. Screenshots an agent takes are sent to its model provider.
- Private mode blocks all capture: `pinakin private on`.
- No telemetry and no network access.

**Approval is a guardrail, not a security boundary:** any program running as you can call Pinakin. The full model: [docs/privacy.md](docs/privacy.md).

## Known limits

- Hyprland and COSMIC are untested, and GNOME has had one short check. Capture has been checked by hand only on niri, with one monitor at scale 1.
- Screenshots of a display or an area are refused when monitors have different scales.
- No capture of single windows: on Wayland, apps can't identify each other's windows.
- The packages aren't signed or in a repository yet, so they don't update with your system. To check a download, see the [release notes](https://github.com/youngoat911/pinakin/releases/tag/v0.1.0).
- Linux only for now. Windows and macOS support is in progress ([#15](https://github.com/youngoat911/pinakin/issues/15)): the CLI, daemon and MCP server build there, but capture fails with `unsupported_platform`.
- Not planned for v1: audio capture, webcam overlay, cursor overlay, pause and resume, in-app editing, cloud upload, scheduled recording, GIF export, Flatpak and Snap packaging, X11-only sessions, and a plugin system.

What has been checked where: [docs/release-checklist.md](docs/release-checklist.md).

## Remove

`sudo dnf remove pinakin`, `sudo zypper remove pinakin`, `sudo pacman -R pinakin` or `sudo apt purge pinakin`. Your captures and settings stay.

## Build from source

```sh
curl -fsSL https://raw.githubusercontent.com/youngoat911/pinakin/main/packaging/install.sh | bash
```

It installs what the build needs (it asks for your password), then puts Pinakin in `~/.local`. Its options, and building by hand: [docs/install.md](docs/install.md#from-source).

## Contributing

Contributions are welcome. [docs/CONTRIBUTING.md](docs/CONTRIBUTING.md) sets you up in one command and explains the code, the tests and pull requests. Issues labelled `good first issue` are a good place to start.

## License

Pinakin is licensed under either of [Apache License 2.0](LICENSE-APACHE) or [MIT](LICENSE-MIT), at your option. The packages don't bundle GStreamer or any encoder: they use your distro's, under those packages' own licences.
