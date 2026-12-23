#!/usr/bin/env bash
# Builds the .deb from a release build (D93, D94). Run from the source root
# on the oldest supported release (Ubuntu 24.04), after
#   cargo build --release --locked -p pinakin-cli -p pinakin-app
#
#   packaging/deb/build-deb.sh OUTDIR
#
# The libraries the binaries link come from dpkg-shlibdeps; the GStreamer
# plugins, the portal and the tray library are listed below. Package names
# were checked in Debian 13 and Ubuntu 24.04 and 26.04.
set -euo pipefail

out="${1:?usage: build-deb.sh OUTDIR}"
version="$(sed -n 's/^version = "\(.*\)"/\1/p' Cargo.toml | head -n1)"
arch="$(dpkg --print-architecture)"
work="$(mktemp -d)"
trap 'rm -rf "$work"' EXIT
root="$work/root"

packaging/stage.sh "$root"
install -Dm644 packaging/deb/copyright "$root/usr/share/doc/pinakin/copyright"

# dpkg-shlibdeps wants a debian/control to read.
mkdir -p "$work/debian"
printf 'Source: pinakin\n\nPackage: pinakin\nArchitecture: any\n' > "$work/debian/control"
shlibs="$(cd "$work" && dpkg-shlibdeps -O -e"$root/usr/bin/pinakin" -e"$root/usr/bin/pinakin-app" \
  | sed -n 's/^shlibs:Depends=//p')"

depends="$shlibs"
# GL elements are in gstreamer1.0-gl; h264parse, VA and openh264enc in -bad.
for pkg in gstreamer1.0-plugins-base gstreamer1.0-gl gstreamer1.0-plugins-good gstreamer1.0-plugins-bad \
  gstreamer1.0-pipewire xdg-desktop-portal libayatana-appindicator3-1; do
  depends+=", $pkg"
done

mkdir -p "$root/DEBIAN"
cat > "$root/DEBIAN/control" <<CONTROL
Package: pinakin
Version: ${version}-1
Architecture: ${arch}
Maintainer: Pinakin contributors <https://github.com/youngoat911/pinakin/issues>
Installed-Size: $(du -sk --exclude=DEBIAN "$root" | cut -f1)
Depends: ${depends}
Recommends: gstreamer1.0-plugins-ugly, gstreamer1.0-libav
Section: video
Priority: optional
Homepage: https://github.com/youngoat911/pinakin
Description: Screenshots and screen recordings for Wayland, for AI agents too
 Pinakin takes screenshots and records the screen on Wayland compositors
 (Hyprland, niri, COSMIC) through the desktop portal. AI agents such as
 Claude Code and Codex can capture the screen over MCP, with private mode,
 per-agent approval, scoped captures and an audit log. It has a desktop app
 with a tray icon, and a daemon that runs as a systemd user service.
CONTROL

mkdir -p "$out"
dpkg-deb --root-owner-group -Zxz --build "$root" "$out/pinakin_${version}-1_${arch}.deb"
