# Privacy

Pinakin lets AI agents see your screen. This page explains what they can
see, what the controls do, and where those controls stop.

**Approval is a guardrail, not a security boundary.** It stops an agent
from capturing your screen by surprise, and it records what happened. It
cannot stop a program that is determined to see your screen, because every
program you run has the same rights as you:

- **Client names are self-reported.** An MCP client tells Pinakin its own
  name, such as `claude-code`, and approvals are remembered by that name. A
  program can give any name, including one you already allowed. A program
  can also talk to the daemon's socket directly and say it is you rather
  than an agent, and then none of the agent rules apply.
- **A program running as you can call the CLI or edit the config.** An
  agent that can run shell commands can run `pinakin shot` or
  `pinakin private off`, set `agent_approval = "never"` in
  `~/.config/pinakin/config.toml`, or add itself to
  `~/.local/state/pinakin/approvals.json`.

If you need a hard boundary, run the agent as another user, in a container
or sandbox without access to your session, or on another machine.

## What Pinakin does with your screen

- Captures go through the desktop portal only, so your compositor knows
  about each one, and the share dialog asks before the first recording.
- Screenshots are saved to `~/Pictures/Pinakin/` and recordings to
  `~/Videos/Pinakin/` (configurable).
- To select an area (`pinakin-app --select`), the daemon first takes one
  screenshot of the whole desktop, the "frozen frame", for the overlay to
  show. It stays in `$XDG_RUNTIME_DIR/pinakin/frozen/`, readable only by
  you, and only the area you drag is saved. The frame is deleted when you
  save or cancel, when private mode comes on, after 5 minutes if the app
  went away, and when the daemon stops or starts. The portal's own copy is
  deleted even if freezing fails. Private mode refuses a selection before
  anything is captured, and agents can't start one.
- Pinakin has no network access and no telemetry. But an image an agent
  captures goes to that agent, and from there to its model provider, under
  that provider's terms.

## The controls

### Private mode

`pinakin private on`, the switch on Home, the tray, or a keybind. While it
is on:

- every agent request fails with `private_mode`, including listing your
  captures;
- your own screenshots and recordings are refused too;
- switching it on stops and saves a running recording.

Agents can't switch it (`agent_not_allowed`), but see above: a program that
runs commands as you can run `pinakin private off`.

Private mode lives in the daemon's memory. When the daemon restarts (after
a crash, a logout, or `systemctl --user restart pinakin`), it starts from
`private_mode` in the config again. Set `private_mode = true` under
`[privacy]` to keep it on across restarts.

### Scope

An agent must name a display or a region. A `screenshot` or `record_start`
without one fails with `scope_denied`, unless you set
`agent_full_display = true`. Pinakin can't capture single windows: on
Wayland, apps can't identify each other's windows. For the same reason it
can't hide a password manager or other sensitive window from a capture.
Use private mode, or point agents at a display or region that doesn't show
it.

### Approval

`agent_approval` under `[privacy]` decides when Pinakin asks you. Asking
means a desktop notification, "Allow <agent> to see your screen?", with
Allow and Deny buttons. It needs a notification server that shows buttons.

Requests that ask: `screenshot`, `record_start`, `latest_screenshots`,
`list_captures` and `extract_frames`. Requests that never ask:
`list_displays`, `record_status` and `record_stop`.

| Value | What it does |
| --- | --- |
| `"ask-once"` (default) | Asks on an agent's first request that needs approval. Allow is remembered for that agent's name in `~/.local/state/pinakin/approvals.json`; Deny isn't, so you're asked again next time. |
| `"always"` | Asks on every request that needs approval. Nothing is remembered. |
| `"never"` | Never asks, and doesn't read or change `approvals.json`. Any agent that passes the scope rule can capture as soon as it asks. Private mode, the scope rule and the audit log still apply. |

If nobody answers within 60 s, the request fails with `approval_timeout`.
If no notification server with buttons is running, it fails with
`approval_unavailable`. Neither counts as an answer.

To take back an approval, remove the agent in Settings › Privacy, or delete
its line from `approvals.json`.

### The audit log

`~/.local/state/pinakin/audit.jsonl` (readable by you only) has one line
per request: the time, the client and its kind (agent or user), the tool,
the arguments, and the result or error. It never holds image data. Every
agent request is logged, including refused ones. Your own requests are
logged too, except the status checks the app makes every 2 s. Agent
activity in the app shows the same log.

Entries older than `audit_log_days` (default 30) are removed; `0` keeps
everything. Like the rest of your files, the log can be edited by any
program running as you, so treat it as a record, not as proof.

### Indicators

The tray icon is red while recording and violet in private mode. Home shows
what is being captured and for which client, as does `pinakin status`.
Your compositor may show its own screen-sharing indicator as well.
