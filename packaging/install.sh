#!/usr/bin/env bash
# Installs Pinakin from source in one command, on Arch, Fedora,
# Debian/Ubuntu and openSUSE:
#
#   ./packaging/install.sh             # from a clone
#   curl -fsSL https://raw.githubusercontent.com/youngoat911/pinakin/main/packaging/install.sh | bash
#
# It installs the system packages (with sudo), Rust (with rustup, if
# needed), builds `pinakin` and the `pinakin-app` window, and puts them in
# ~/.local/bin with a menu entry. Run with --help for the options.

set -euo pipefail

REPO_URL="https://github.com/youngoat911/pinakin.git"
APP_RUST="1.92"   # the app's rust-version; the CLI needs 1.89

prefix="${HOME}/.local"
with_app=1
with_deps=1
build=1
uninstall=0
assume_yes=0
verbose=0

usage() {
  cat <<'EOF'
Usage: install.sh [options]

  --no-app        build only the `pinakin` CLI, daemon and MCP server
  --no-deps       don't install system packages (you have them already)
  --deps-only     install system packages and Rust, then stop (for contributors)
  --prefix DIR    install under DIR instead of ~/.local
  --yes           don't ask before installing packages
  --uninstall     remove what this script installed
  -v, --verbose   show the full output of every step (it goes to a log otherwise)
  -h, --help      show this help
EOF
}

while [ $# -gt 0 ]; do
  case "$1" in
    --no-app) with_app=0 ;;
    --no-deps) with_deps=0 ;;
    --deps-only) build=0 ;;
    --prefix) prefix="${2:?--prefix needs a folder}"; shift ;;
    --prefix=*) prefix="${1#--prefix=}" ;;
    --yes|-y) assume_yes=1 ;;
    --uninstall) uninstall=1 ;;
    -v|--verbose) verbose=1 ;;
    -h|--help) usage; exit 0 ;;
    *) echo "install.sh: unknown option $1 (see --help)" >&2; exit 2 ;;
  esac
  shift
done

bold() { printf '\033[1m%s\033[0m\n' "$*"; }
info() { printf '  %s\n' "$*"; }
warn() { printf '  \033[33m!\033[0m %s\n' "$*" >&2; }
die() { printf '  \033[31m✗\033[0m %s\n' "$*" >&2; exit 1; }
ok() { printf '  \033[32m✓\033[0m %s\n' "$*"; }

# Each step's own output goes to this log, not the terminal (unless
# --verbose). A failed step prints the end of the log.
log="${XDG_STATE_HOME:-${HOME}/.local/state}/pinakin/install.log"
mkdir -p "$(dirname "$log")"
: > "$log"

# The terminal, for questions: stdin is the script itself under `curl | bash`.
tty_ok=0
if [ -t 1 ] && { : < /dev/tty; } 2>/dev/null; then tty_ok=1; fi

elapsed() {
  local s=$1
  if [ "$s" -ge 60 ]; then printf '%dm %02ds' $((s / 60)) $((s % 60)); else printf '%ds' "$s"; fi
}

spin_pid=
stop_spinner() {
  if [ -n "$spin_pid" ]; then
    kill "$spin_pid" 2>/dev/null || true
    wait "$spin_pid" 2>/dev/null || true
    spin_pid=
    printf '\r\033[K'
  fi
}
trap stop_spinner EXIT
trap 'exit 130' INT TERM

spinner() {
  local label=$1 start=$2 frames='⠋⠙⠹⠸⠼⠴⠦⠧⠇⠏' i=0
  while :; do
    printf '\r  \033[36m%s\033[0m %s \033[2m%s\033[0m\033[K' "${frames:i++%10:1}" "$label" "$(elapsed $((SECONDS - start)))"
    sleep 0.1
  done
}

# step "Label" command...: runs the command with its output in the log,
# shows a spinner meanwhile, then prints ✓ or ✗. The command reads
# /dev/null, so under `curl | bash` it can't eat the rest of the script.
step() {
  local label=$1; shift
  printf '\n==> %s\n' "$label" >> "$log"
  if [ "$verbose" = 1 ]; then
    bold "$label"
    if "$@" < /dev/null 2>&1 | tee -a "$log"; then return 0; else die "$label failed (log: $log)"; fi
  fi
  local start=$SECONDS status=0
  if [ -t 1 ]; then spinner "$label" "$start" & spin_pid=$!; fi
  "$@" < /dev/null >> "$log" 2>&1 || status=$?
  stop_spinner
  local took=$((SECONDS - start))
  if [ "$status" = 0 ]; then
    if [ "$took" -ge 5 ]; then ok "$label $(printf '\033[2m(%s)\033[0m' "$(elapsed "$took")")"; else ok "$label"; fi
    return 0
  fi
  printf '  \033[31m✗\033[0m %s\n\n' "$label" >&2
  tail -n 25 "$log" | sed 's/^/    /' >&2
  printf '\n  The full log is in %s\n' "$log" >&2
  exit 1
}

# Asks for sudo's password once, on the terminal, before a quiet step.
need_sudo() {
  [ "$(id -u)" = 0 ] && return 0
  sudo -n true 2>/dev/null && return 0
  printf '  Installing packages needs your password.\n'
  sudo -v < /dev/tty || die "sudo failed"
}

bindir="${prefix}/bin"
appdir="${prefix}/share/applications"
icondir="${prefix}/share/icons/hicolor/512x512/apps"
# The daemon's systemd user unit (D90), where the user manager looks for it.
unitdir="${XDG_DATA_HOME:-${HOME}/.local/share}/systemd/user"

# ---------- Uninstall ----------

if [ "$uninstall" = 1 ]; then
  bold "Removing Pinakin from ${prefix}"
  if [ -f "${unitdir}/pinakin.service" ] && command -v systemctl >/dev/null; then
    # Stopping lets a running recording finish its file.
    systemctl --user disable --now pinakin.service >/dev/null 2>&1 || true
  fi
  rm -f "${bindir}/pinakin" "${bindir}/pinakin-app" \
    "${appdir}/io.github.youngoat911.pinakin.desktop" "${icondir}/pinakin.png" "${unitdir}/pinakin.service"
  command -v systemctl >/dev/null && systemctl --user daemon-reload >/dev/null 2>&1 || true
  ok "Removed pinakin, pinakin-app, the menu entry and the systemd unit"
  info "Your captures, config (~/.config/pinakin) and logs (~/.local/state/pinakin) are kept."
  exit 0
fi

# ---------- System packages ----------

distro_family() {
  [ -r /etc/os-release ] || { echo unknown; return; }
  # shellcheck disable=SC1091
  . /etc/os-release
  for id in ${ID:-} ${ID_LIKE:-}; do
    case "$id" in
      arch|cachyos|endeavouros|manjaro) echo arch; return ;;
      fedora|rhel|centos) echo fedora; return ;;
      debian|ubuntu|pop|linuxmint) echo debian; return ;;
      opensuse*|suse|sles) echo suse; return ;;
    esac
  done
  echo unknown
}

family="$(distro_family)"

packages() {
  case "$family" in
    arch)
      echo git base-devel pkgconf curl gstreamer gst-plugins-base gst-plugins-good gst-plugins-bad \
        gst-plugins-ugly gst-plugin-pipewire pipewire wireplumber xdg-desktop-portal
      [ "$with_app" = 1 ] && echo webkit2gtk-4.1 libsoup3 libappindicator-gtk3 ;;
    fedora)
      echo git gcc pkgconf-pkg-config curl gstreamer1-devel gstreamer1-plugins-base-devel \
        gstreamer1-plugins-good gstreamer1-plugins-bad-free pipewire-gstreamer xdg-desktop-portal
      [ "$with_app" = 1 ] && echo webkit2gtk4.1-devel libsoup3-devel libappindicator-gtk3 ;;
    debian)
      echo git build-essential pkg-config curl libgstreamer1.0-dev libgstreamer-plugins-base1.0-dev \
        gstreamer1.0-gl gstreamer1.0-plugins-good gstreamer1.0-plugins-bad gstreamer1.0-plugins-ugly gstreamer1.0-pipewire \
        xdg-desktop-portal
      [ "$with_app" = 1 ] && echo libwebkit2gtk-4.1-dev libsoup-3.0-dev libayatana-appindicator3-1 ;;
    suse)
      echo git gcc pkg-config curl gstreamer-devel gstreamer-plugins-base-devel gstreamer-plugins-good \
        gstreamer-plugins-bad gstreamer-plugin-pipewire xdg-desktop-portal
      [ "$with_app" = 1 ] && echo webkit2gtk3-devel libsoup-devel libappindicator3-1 ;;
  esac
}

# The portal backend for the running compositor (section 5.7).
portal_backend() {
  case "${XDG_CURRENT_DESKTOP:-}" in
    *niri*) echo xdg-desktop-portal-gnome ;;
    *Hyprland*|*hyprland*) echo xdg-desktop-portal-hyprland ;;
    *COSMIC*|*cosmic*) echo xdg-desktop-portal-cosmic ;;
    *GNOME*|*gnome*) echo xdg-desktop-portal-gnome ;;
  esac
}

# Whether a package is installed already.
installed() {
  case "$family" in
    arch) pacman -Q "$1" >/dev/null 2>&1 ;;
    fedora|suse) rpm -q "$1" >/dev/null 2>&1 ;;
    debian) grep -q 'install ok installed' <<<"$(dpkg-query -W -f='${Status}' "$1" 2>/dev/null)" ;;
    *) return 1 ;;
  esac
}

pkg_install() {
  case "$family" in
    arch) sudo pacman -S --needed --noconfirm "$@" ;;
    # A broken third-party repo shouldn't stop the install.
    fedora) sudo dnf install -y --setopt=skip_if_unavailable=True "$@" ;;
    debian) sudo apt-get update -q && sudo DEBIAN_FRONTEND=noninteractive apt-get install -y "$@" ;;
    suse) sudo zypper --non-interactive install "$@" ;;
  esac
}

if [ "$with_deps" = 1 ]; then
  if [ "$family" = unknown ]; then
    warn "Unknown distro: install GStreamer (with the PipeWire plugin), xdg-desktop-portal and, for the app, WebKitGTK 4.1 yourself, then rerun with --no-deps."
  else
    backend="$(portal_backend)"
    missing=()
    # shellcheck disable=SC2046
    for pkg in $(packages) $backend; do
      installed "$pkg" || missing+=("$pkg")
    done
    if [ "${#missing[@]}" = 0 ]; then
      ok "System packages are already installed"
    else
      printf '  These packages are needed: %s\n' "${missing[*]}"
      if [ "$assume_yes" = 0 ] && [ "$tty_ok" = 1 ]; then
        printf '  Install them? [Y/n] '
        read -r answer < /dev/tty || answer=n
        case "$answer" in [nN]*) die "Stopped. Install them yourself, then rerun with --no-deps." ;; esac
      fi
      need_sudo
      step "Installing ${#missing[@]} system package(s)" pkg_install "${missing[@]}"
    fi
    if [ -n "$backend" ]; then info "Screen sharing goes through ${backend}."; fi
  fi
fi

# ---------- Rust ----------

need_rust="1.89"
[ "$with_app" = 1 ] && need_rust="$APP_RUST"

version_ge() { [ "$(printf '%s\n%s\n' "$2" "$1" | sort -V | head -n1)" = "$2" ]; }

if [ -f "${HOME}/.cargo/env" ]; then
  # shellcheck disable=SC1091
  . "${HOME}/.cargo/env"
fi

have_rust="$(rustc --version 2>/dev/null | awk '{print $2}' || true)"
install_rustup() {
  curl --proto '=https' --tlsv1.2 -sSf https://sh.rustup.rs | sh -s -- -y --profile minimal
}

if [ -z "$have_rust" ]; then
  step "Installing Rust" install_rustup
  # shellcheck disable=SC1091
  . "${HOME}/.cargo/env"
elif ! version_ge "$have_rust" "$need_rust"; then
  if command -v rustup >/dev/null; then
    step "Updating Rust from ${have_rust}" rustup update stable
  else
    die "Rust ${have_rust} is too old; Pinakin needs ${need_rust}. Update it, or install rustup."
  fi
else
  ok "Rust ${have_rust}"
fi

if [ "$build" = 0 ]; then
  printf '\n'
  bold "Done: the build tools are installed."
  info "Build with: cargo build --workspace    Test with: cargo test --workspace"
  exit 0
fi

# ---------- Source ----------

script_dir="$(cd "$(dirname "${BASH_SOURCE[0]:-$0}")" 2>/dev/null && pwd || true)"
if [ -n "$script_dir" ] && [ -f "${script_dir}/../Cargo.toml" ] && grep -q 'crates/cli' "${script_dir}/../Cargo.toml"; then
  src="$(cd "${script_dir}/.." && pwd)"
else
  # Piped from curl: fetch the source.
  src="${XDG_DATA_HOME:-${HOME}/.local/share}/pinakin/src"
  if [ -d "${src}/.git" ]; then
    step "Updating the source" git -C "$src" pull --ff-only
  else
    mkdir -p "$(dirname "$src")"
    step "Downloading the source" git clone --depth 1 "$REPO_URL" "$src"
  fi
fi

# ---------- Build and install ----------

cd "$src"
crates=(-p pinakin-cli)
[ "$with_app" = 1 ] && crates+=(-p pinakin-app)
step "Building Pinakin (a few minutes the first time)" cargo build --release --locked "${crates[@]}"

install -Dm755 target/release/pinakin "${bindir}/pinakin"
# The unit runs this copy of pinakin, wherever --prefix put it.
mkdir -p "$unitdir"
sed "s|^ExecStart=/usr/bin/pinakin |ExecStart=${bindir}/pinakin |" packaging/systemd/pinakin.service \
  > "${unitdir}/pinakin.service"
if command -v systemctl >/dev/null && systemctl --user daemon-reload >/dev/null 2>&1; then
  ok "Installed the systemd user unit (logs: journalctl --user -u pinakin)"
fi
if [ "$with_app" = 1 ]; then
  install -Dm755 target/release/pinakin-app "${bindir}/pinakin-app"
  install -Dm644 app/src-tauri/icons/icon.png "${icondir}/pinakin.png"
  mkdir -p "$appdir"
  cat > "${appdir}/io.github.youngoat911.pinakin.desktop" <<EOF
[Desktop Entry]
Type=Application
Name=Pinakin
GenericName=Screen recorder
Comment=Screenshots and screen recordings, for you and your AI agents
Exec=${bindir}/pinakin-app
Icon=pinakin
Terminal=false
Categories=AudioVideo;Video;Recorder;
Keywords=screenshot;screen;recording;capture;mcp;agent;
StartupWMClass=pinakin-app
EOF
  command -v update-desktop-database >/dev/null && update-desktop-database -q "$appdir" 2>/dev/null || true
  ok "Installed pinakin and pinakin-app in ${bindir/#$HOME/\~}, with a menu entry"
else
  ok "Installed pinakin in ${bindir/#$HOME/\~}"
fi

# ---------- Checks ----------

if command -v gst-inspect-1.0 >/dev/null && ! gst-inspect-1.0 x264enc >/dev/null 2>&1 \
  && ! gst-inspect-1.0 vah264enc >/dev/null 2>&1 && ! gst-inspect-1.0 openh264enc >/dev/null 2>&1; then
  case "$family" in
    fedora) hint="gstreamer1-plugin-openh264, or gstreamer1-plugins-ugly from RPM Fusion" ;;
    arch) hint="gst-plugins-ugly" ;;
    debian) hint="gstreamer1.0-plugins-ugly" ;;
    suse) hint="libopenh264-8 from openSUSE's openh264 repository, or gstreamer-plugins-ugly-codecs from Packman" ;;
    *) hint="the GStreamer plugin with x264enc or openh264enc" ;;
  esac
  warn "No H.264 encoder found, so recording won't work. Install ${hint}."
fi
case ":${PATH}:" in
  *":${bindir}:"*) ;;
  *) warn "${bindir} isn't on your PATH. Add it with: echo 'export PATH=\"${bindir}:\$PATH\"' >> ~/.profile" ;;
esac

printf '\n'
bold "Pinakin is installed."
if [ "$with_app" = 1 ]; then
  info "Open Pinakin from your app menu, or run: pinakin-app"
fi
info "From a terminal: pinakin shot, pinakin toggle (start or stop recording)"
uninstall_cmd="${src}/packaging/install.sh --uninstall"
[ "$prefix" = "${HOME}/.local" ] || uninstall_cmd+=" --prefix ${prefix}"
info "Remove it with: ${uninstall_cmd}"
