#!/usr/bin/env bash
# Builds the .deb from a release build (D93, D94). Run from the source root,
# on the release it is for, after
#   cargo build --release --locked -p pinakin-cli -p pinakin-app
#
#   packaging/deb/build-deb.sh OUTDIR
#
# Each supported release gets its own .deb, built on it (D102), whose
# version names it: 0.1.0-1+deb13, 0.1.0-1+ubuntu24.04, 0.1.0-1+ubuntu26.04.
# The revision (the 1) is the rpm spec's Release, which check-version.sh
# keeps in step with the PKGBUILD's pkgrel. The libraries the binaries link
# come from dpkg-shlibdeps; the GStreamer plugins, the portal and the tray
# library are listed below. Package names were checked in Debian 13 and
# Ubuntu 24.04 and 26.04. The package passes lintian (D103).
set -euo pipefail

out="${1:?usage: build-deb.sh OUTDIR}"
maintainer='Ankit Kumar <ankitgia336@gmail.com>'
upstream="$(sed -n '/^\[workspace\.package\]/,/^\[/ s/^version = "\(.*\)"$/\1/p' Cargo.toml)"
revision="$(sed -n 's/^Release:[[:space:]]*\([0-9]*\).*/\1/p' packaging/rpm/pinakin.spec)"
. /etc/os-release
case "$ID" in
  debian) suffix="+deb${VERSION_ID}" ;;
  ubuntu) suffix="+ubuntu${VERSION_ID}" ;;
  *) echo "build-deb.sh: build on Debian or Ubuntu, not $ID" >&2; exit 2 ;;
esac
version="${upstream}-${revision}${suffix}"
arch="$(dpkg --print-architecture)"
work="$(mktemp -d)"
trap 'rm -rf "$work"' EXIT
root="$work/root"
doc="$root/usr/share/doc/pinakin"

packaging/stage.sh "$root"
# What dh_strip does: release builds keep their symbol tables otherwise.
strip --remove-section=.comment --remove-section=.note --strip-unneeded \
  "$root/usr/bin/pinakin" "$root/usr/bin/pinakin-app"
install -Dm644 packaging/deb/copyright "$doc/copyright"
# The date is the source's: Cargo.toml's time, which git archive sets to
# the commit's.
cat > "$work/changelog.Debian" <<CHANGELOG
pinakin (${version}) ${VERSION_CODENAME}; urgency=medium

  * Pinakin ${upstream} for ${PRETTY_NAME}. The release notes:
    https://github.com/youngoat911/pinakin/releases/tag/v${upstream}

 -- ${maintainer}  $(LC_ALL=C date -u -R -r Cargo.toml)
CHANGELOG
gzip -9n -c "$work/changelog.Debian" > "$doc/changelog.Debian.gz"
chmod 644 "$doc/changelog.Debian.gz"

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
(cd "$root" && find usr -type f -print0 | sort -z | xargs -0 md5sum > DEBIAN/md5sums)
cat > "$root/DEBIAN/control" <<CONTROL
Package: pinakin
Version: ${version}
Architecture: ${arch}
Maintainer: ${maintainer}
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
dpkg-deb --root-owner-group -Zxz --build "$root" "$out/pinakin_${version}_${arch}.deb"
