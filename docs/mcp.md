# Connecting AI agents (MCP)

`pinakin mcp` is an MCP server over stdio. Agents start it themselves; it
starts the daemon on its first tool call. Read [privacy.md](privacy.md)
before you connect one: screenshots an agent takes are sent to its model
provider.

## Claude Code

Settings › Connect agents in the app does this in one click. Or run:

```sh
claude mcp add --scope user pinakin -- pinakin mcp
claude mcp list    # pinakin should show as connected
```

Leave out `--scope user` to add it to the current project only.

## Codex

Add this to `~/.codex/config.toml`:

```toml
[mcp_servers.pinakin]
command = "pinakin"
args = ["mcp"]
```

## Other MCP clients

Any client that runs stdio servers works: the command is `pinakin`, with
the argument `mcp`. If `pinakin` isn't on the client's `PATH`, give the full
path, such as `/usr/bin/pinakin` or `~/.local/bin/pinakin`.

These commands were current when this was written. If one fails, check the
client's own documentation.

## Tools

| Tool | What it does |
| --- | --- |
| `list_displays` | Lists monitors with their name, position, size and scale |
| `screenshot` | Captures a display or a region, and returns the image |
| `record_start` / `record_stop` | Starts and stops a recording of a display or region |
| `record_status` | Lists active recordings |
| `latest_screenshots` | Returns recent screenshots as images (default 5) |
| `list_captures` | Lists recent screenshots and recordings |
| `extract_frames` | Returns frames of a Pinakin recording at given times |

- Agents must pass a `display` or `region`, unless you set
  `agent_full_display = true`. A good first call is `list_displays`.
- Images sent to the agent are scaled to at most 1920 px on the longer
  edge. The saved files keep their full size.
- `extract_frames` only reads recordings in Pinakin's video folder.
- Errors come back as JSON with a code, such as
  `{"error": {"code": "scope_denied", "message": "..."}}`.

## What the agent meets

| Code | Meaning | What to do |
| --- | --- | --- |
| `scope_denied` | No display or region was given | Call `list_displays`, then pass a display |
| `consent_denied` | You clicked Deny on the approval prompt | Ask again; you'll get the prompt again |
| `approval_timeout` | Nobody answered the prompt within 60 s | Ask again while you're at the screen |
| `approval_unavailable` | No notification server with buttons is running | Start one, or see `agent_approval` in privacy.md |
| `private_mode` | Private mode is on | Turn it off: `pinakin private off` |
| `portal_denied` / `portal_cancelled` | The share dialog was refused or closed | Try again and pick a screen |
| `encoder_unavailable` | No H.264 encoder works | Install the package the message names |
| `daemon_unavailable` | The daemon didn't start within 5 s | Run `pinakin daemon --verbose` to see why |
| `unsupported_platform` | Capture isn't available on this system yet: only Linux with Wayland | See [#15](https://github.com/youngoat911/pinakin/issues/15) |

## Checking it end to end

1. Connect the agent, then open a small page you can edit in a browser.
2. Ask the agent: "Use list_displays, take a screenshot of the display with
   the browser, describe the button, change its colour to red, then take
   another screenshot to confirm."
3. Click Allow on the approval prompt. The second screenshot should show the
   change, and `~/.local/state/pinakin/audit.jsonl` should list both calls.
