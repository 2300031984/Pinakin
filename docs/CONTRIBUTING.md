# Contributing to Pinakin

Thanks for helping! Pinakin is a screenshot and screen recording tool for Linux Wayland that AI agents can use over MCP. This guide covers setting up, making a change and getting it merged.

## Ways to help

- **Try it on your setup.** Pinakin targets Arch, Fedora, Debian/Ubuntu and openSUSE, on Hyprland, niri and COSMIC. Reports from real sessions are very valuable, especially for Hyprland and COSMIC. Issues labelled `needs manual check` list what still needs checking by hand.
- **Fix a bug or build a feature.** Start with issues labelled `good first issue` or `help wanted`. Comment on the issue before you start, so two people don't do the same work.
- **Improve the docs**, including this guide.

## Social Winter of Code (SWoC27)

Pinakin is a project in [Social Winter of Code](https://swoc.in/), Season 7. Its issues for the programme carry the `SWoC27` label and one difficulty: `Easy`, `Medium` or `Hard`.

1. Pick an open `SWoC27` issue that nobody is assigned to, and comment that you'd like to work on it. Start once a maintainer assigns it to you.
2. Work on one issue at a time. If an assigned issue has no activity for 7 days, a maintainer may give it to someone else.
3. Open the pull request with `Closes #NUMBER` in its description, and follow [Making a change](#making-a-change).
4. When a maintainer merges it, they add the issue's `SWoC27` and difficulty labels to the pull request.

Only pull requests merged in the coding period, 1 January to 30 March 2027, count for SWoC. swoc.in gives each merged pull request +20 points for Easy, +30 for Medium and +40 for Hard.

## Set up in one command

From a clone, this installs the system packages (it asks for your password) and Rust if needed:

```sh
git clone https://github.com/youngoat911/pinakin.git && cd pinakin && ./packaging/install.sh --deps-only
```

Leave out `--deps-only` to also build and install `pinakin` and `pinakin-app` into `~/.local/bin`. See `./packaging/install.sh --help` for the other options.

You need a Wayland session (Hyprland, niri or COSMIC) to run captures. Building and the automated tests don't need one.

## Build, run and test

```sh
cargo build                     # the CLI, daemon and MCP server
cargo test                      # their tests
cargo run -p pinakin-cli -- shot          # run a command
cargo run -p pinakin-cli -- daemon --verbose
cargo run -p pinakin-app        # the desktop app (needs WebKitGTK)
cargo test --workspace          # everything, including the app
cargo clippy --workspace --all-targets -- -D warnings
cargo fmt --all                 # format; settings in rustfmt.toml
```

CI runs `cargo fmt --all --check`, the clippy line above and `cargo test --workspace` on every pull request, on Ubuntu 24.04. It also uploads test builds of the `pinakin` CLI for Windows and macOS. These builds are unsigned test builds, not releases. Download them from the workflow run's artifacts if you want to try Pinakin on those systems. On macOS, run `chmod +x pinakin` after you download the build. Screen capture is not supported on Windows or macOS yet; those commands return `unsupported_platform`.

### Packages

CI also makes the source tarball, builds every package from it (an rpm for each Fedora and openSUSE release, the Arch package, and a .deb for each Debian and Ubuntu release), and installs each one in a clean container of the release it is for. You can run the same scripts with podman (or docker). Without a third argument, `build-package.sh` builds from your working tree, uncommitted changes included:

```sh
mkdir -p dist
podman run --rm -v "$PWD":/src:ro,z -v "$PWD/dist":/out:z -w /src fedora:45 packaging/build-package.sh rpm /out
podman run --rm -v "$PWD":/src:ro,z -v "$PWD/dist":/out:z -w /src archlinux:latest packaging/build-package.sh arch /out
podman run --rm -v "$PWD":/src:ro,z -v "$PWD/dist":/out:z -w /src debian:trixie packaging/build-package.sh deb /out
podman run --rm -v "$PWD":/src:ro,z -w /src debian:trixie packaging/test-install.sh dist/pinakin_0.1.0-1+deb13_amd64.deb
```

To build from the tarball of the last commit, as CI does, run `packaging/make-source.sh dist/source` first and add `/out/source` to each build command. The .deb build fails if lintian finds an error, and the Arch build if namcap does. Releases are made by a workflow: see [releasing.md](releasing.md).

The install test can't check screen capture: a container has no compositor. Capture is checked by hand, with [release-checklist.md](release-checklist.md).

The app isn't in the default build, so `cargo build` works without WebKitGTK. It needs Rust 1.92 or later; the other crates need 1.89.

When the app runs, it starts the daemon from the `pinakin` binary next to it. Build both (`cargo build -p pinakin-cli -p pinakin-app`) so the window and the daemon match.

## How the code is organized

```
crates/core     capture, portals, encoding, paths (Linux-only parts are cfg-gated; stubs in src/unsupported/)
crates/daemon   state, IPC server (transport.rs: socket or Windows named pipe), consent, audit log
crates/mcp      MCP server and its tools
crates/cli      the pinakin command
app/src-tauri   the desktop app's Rust side (commands, tray, live updates)
app/ui          the window: plain HTML, CSS and JS modules, with no npm or bundler
config/         example compositor binds and portal configs
docs/           the guides, decisions.md (every design choice), releasing and the release checklist
packaging/      install.sh, the rpm spec, PKGBUILD, .deb builder, systemd unit, release scripts
```

Everything goes through the daemon, which owns the portal sessions and recordings. The CLI, the MCP server and the app are its clients, over a user-only Unix socket (a named pipe on Windows). The app reads the output folders, the audit log and `config.toml` directly, so browsing doesn't fill the audit log.

[decisions.md](decisions.md) records each design choice, and why. Read the entries for the part you're changing.

## Making a change

1. **Branch from `main`.** Keep one change per pull request.
2. **Write tests with the code.** Unit tests go next to the code. Integration tests go in `crates/daemon/tests/` and `crates/mcp/tests/`. Use the mocked portal, so tests don't need a real session. The mock needs `dbus-daemon`, so those tests run on Linux only. `crates/daemon/tests/ipc.rs` runs on every system.
3. **Record choices.** If the plan is unclear and you have to pick, use the simplest option that works, and add an entry to `docs/decisions.md`.
4. **Check on a real session** when you change capture, recording, portals, the tray or keybinds. Say in the pull request which distro and compositor you used.
5. **Run the checks.** Run `cargo fmt --all`, `cargo test --workspace` and `cargo clippy --workspace --all-targets -- -D warnings` before you push. CI runs them too. On Windows or macOS, leave out `--workspace`: the app builds on Linux only for now.

### Rules that keep Pinakin trustworthy

- **No network access and no telemetry.** Pinakin never talks to the internet.
- **Agents ask first.** Anything that lets an agent see more of the screen must go through private mode, scope and approval (decisions D54 to D56).
- **The audit log never holds image data,** only paths, sizes and counts.
- **Out of scope for v1:** "Not planned for v1" under Known limits in the [README](../README.md#known-limits) lists ideas that wait until after v1, such as audio, editing and cloud upload. Please open an issue to discuss before working on one.

### Style

- Rust: `cargo fmt` style, clear names, and doc comments on public items. Errors carry a stable `code` and a message for people.
- JavaScript in `app/ui`: ES modules, with no dependencies. Put data into the page as text nodes, never as HTML.
- Text people read (errors, UI, docs): short plain sentences, saying what happened and what to do next.
- Commits: a short summary in the imperative, with a scope if it helps, such as `fix(daemon): keep the restore token after a cancel`.

## Pull requests

Fill in the template. A maintainer reviews it, may ask for changes, and merges it once the checks pass. Small pull requests are reviewed faster.

## Labels

| Label | Meaning |
| --- | --- |
| `good first issue` | A small, well-described task, good for a first contribution |
| `help wanted` | Maintainers would welcome a pull request |
| `bug`, `enhancement`, `documentation` | The kind of issue |
| `area: core`, `daemon`, `mcp`, `cli`, `app`, `packaging`, `ci` | Which part of Pinakin |
| `compositor: hyprland`, `niri`, `cosmic`, `distro-specific` | Where the problem happens |
| `privacy`, `performance`, `ux`, `accessibility`, `tests` | The topic |
| `needs triage`, `needs repro`, `needs manual check`, `blocked` | Where it stands |
| `out of scope` | Waits until after v1 |
| `SWoC27`, `Easy`, `Medium`, `Hard` | Part of Social Winter of Code, Season 7, and its difficulty (see [above](#social-winter-of-code-swoc27)) |

The labels are defined in `.github/labels.yml`. Maintainers sync them to GitHub with `.github/sync-labels.sh`, which needs the GitHub CLI.

## Reporting a security or privacy problem

If you find a way for an agent or another program to capture the screen without the user's consent, please don't open a public issue. Contact the maintainer privately through their GitHub profile.

## License

By contributing, you agree that your contribution is licensed under the project's licence, `MIT OR Apache-2.0`, as described in [LICENSE-MIT](../LICENSE-MIT) and [LICENSE-APACHE](../LICENSE-APACHE).
