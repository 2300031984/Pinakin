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

usage() {
  cat <<'EOF'
Usage: install.sh [options]

  --no-app        build only the `pinakin` CLI, daemon and MCP server
  --no-deps       don't install system packages (you have them already)
  --deps-only     install system packages and Rust, then stop (for contributors)
  --prefix DIR    install under DIR instead of ~/.local
  --yes           don't ask before installing packages
  --uninstall     remove what this script installed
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
    -h|--help) usage; exit 0 ;;
    *) echo "install.sh: unknown option $1 (see --help)" >&2; exit 2 ;;
  esac
  shift
done

bold() { printf '\033[1m%s\033[0m\n' "$*"; }
info() { printf '  %s\n' "$*"; }
warn() { printf '\033[33mwarning:\033[0m %s\n' "$*" >&2; }
die() { printf '\033[31merror:\033[0m %s\n' "$*" >&2; exit 1; }

bindir="${prefix}/bin"
appdir="${prefix}/share/applications"
icondir="${prefix}/share/icons/hicolor/512x512/apps"

# ---------- Uninstall ----------

if [ "$uninstall" = 1 ]; then
  bold "Removing Pinakin from ${prefix}"
  rm -fv "${bindir}/pinakin" "${bindir}/pinakin-app" \
    "${appdir}/io.github.youngoat911.pinakin.desktop" "${icondir}/pinakin.png"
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
        gstreamer1.0-plugins-good gstreamer1.0-plugins-bad gstreamer1.0-plugins-ugly gstreamer1.0-pipewire \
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
  esac
}

pkg_install() {
  local yes=()
  case "$family" in
    arch) [ "$assume_yes" = 1 ] && yes=(--noconfirm); sudo pacman -S --needed "${yes[@]}" "$@" ;;
    fedora) [ "$assume_yes" = 1 ] && yes=(-y); sudo dnf install "${yes[@]}" "$@" ;;
    debian) [ "$assume_yes" = 1 ] && yes=(-y); sudo apt-get update && sudo apt-get install "${yes[@]}" "$@" ;;
    suse) [ "$assume_yes" = 1 ] && yes=(-y); sudo zypper install "${yes[@]}" "$@" ;;
  esac
}

if [ "$with_deps" = 1 ]; then
  bold "Installing system packages"
  if [ "$family" = unknown ]; then
    warn "unknown distro: install GStreamer (with the PipeWire plugin), xdg-desktop-portal and, for the app, WebKitGTK 4.1 yourself, then rerun with --no-deps."
  else
    # shellcheck disable=SC2046
    pkg_install $(packages) || die "installing packages failed"
    backend="$(portal_backend)"
    if [ -n "$backend" ]; then
      info "Your compositor uses ${backend} for screenshots and screen sharing."
      pkg_install "$backend" || warn "couldn't install ${backend}; install it yourself (see the README's Portal backends)."
    fi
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
if [ -z "$have_rust" ]; then
  bold "Installing Rust with rustup"
  curl --proto '=https' --tlsv1.2 -sSf https://sh.rustup.rs | sh -s -- -y --profile minimal
  # shellcheck disable=SC1091
  . "${HOME}/.cargo/env"
elif ! version_ge "$have_rust" "$need_rust"; then
  if command -v rustup >/dev/null; then
    bold "Updating Rust (have ${have_rust}, need ${need_rust})"
    rustup update stable
  else
    die "Rust ${have_rust} is too old; Pinakin needs ${need_rust}. Update it, or install rustup."
  fi
fi

if [ "$build" = 0 ]; then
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
  bold "Fetching the source into ${src}"
  if [ -d "${src}/.git" ]; then
    git -C "$src" pull --ff-only
  else
    mkdir -p "$(dirname "$src")"
    git clone --depth 1 "$REPO_URL" "$src"
  fi
fi

# ---------- Build and install ----------

cd "$src"
crates=(-p pinakin-cli)
[ "$with_app" = 1 ] && crates+=(-p pinakin-app)
bold "Building (this takes a few minutes the first time)"
cargo build --release --locked "${crates[@]}"

bold "Installing into ${prefix}"
install -Dm755 target/release/pinakin "${bindir}/pinakin"
info "${bindir}/pinakin"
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
  info "${bindir}/pinakin-app, with a menu entry"
  command -v update-desktop-database >/dev/null && update-desktop-database -q "$appdir" 2>/dev/null || true
fi

# ---------- Checks ----------

if command -v gst-inspect-1.0 >/dev/null && ! gst-inspect-1.0 x264enc >/dev/null 2>&1 \
  && ! gst-inspect-1.0 vah264enc >/dev/null 2>&1; then
  warn "no H.264 encoder found: recordings need x264enc (gstreamer plugins-ugly) or vah264enc (VA-API driver)."
fi
case ":${PATH}:" in
  *":${bindir}:"*) ;;
  *) warn "${bindir} isn't on your PATH. Add it, e.g.: echo 'export PATH=\"${bindir}:\$PATH\"' >> ~/.profile" ;;
esac

bold "Pinakin is installed."
cat <<EOF
  pinakin shot          take a screenshot
  pinakin toggle        start or stop a recording
  pinakin-app           open the window (Settings > Shortcuts has binds to paste,
                        Settings > Connect agents connects Claude Code or Codex)
  pinakin mcp           the MCP server, for agents

  Uninstall with: install.sh --uninstall (in packaging/ of the source)
EOF
