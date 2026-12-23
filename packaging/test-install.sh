#!/usr/bin/env bash
# Installs a built package in a clean container, checks it, and removes it
# (D95). CI runs it; to run it here:
#
#   podman run --rm -v "$PWD":/src:ro,z -v "$PWD/dist":/pkgs:ro,z -w /src \
#     debian:trixie packaging/test-install.sh /pkgs/pinakin_0.1.0-1+deb13_amd64.deb
#
# What it shows: the package installs with the distro's own dependencies,
# `pinakin --version` runs, nothing the programs link is missing, every
# GStreamer element Pinakin uses is there, a software H.264 encoder makes a
# file that decodes again, and the package removes cleanly.
#
# What it can't show: screen capture. A container has no compositor, portal
# or screen, so screenshots and recordings are checked by hand
# (docs/release-checklist.md). Never report capture as tested from here.
set -euo pipefail

pkg="$(cd "$(dirname "${1:?usage: test-install.sh PACKAGE}")" && pwd)/$(basename "$1")"
. /etc/os-release
failed=0

say() { printf '\n==> %s\n' "$*"; }
pass() { printf '  ok    %s\n' "$*"; }
fail() { printf '  FAIL  %s\n' "$*"; failed=1; }

case "$pkg" in
  *.rpm) if command -v dnf >/dev/null; then family=fedora; else family=suse; fi ;;
  *.pkg.tar.zst) family=arch ;;
  *.deb) family=debian ;;
  *) echo "test-install.sh: unknown package type: $pkg" >&2; exit 2 ;;
esac

say "Installing $(basename "$pkg") on $PRETTY_NAME"
case "$family" in
  fedora) dnf -y -q install "$pkg" /usr/bin/gst-launch-1.0 /usr/bin/gst-inspect-1.0 ;;
  suse) zypper -n -q install --allow-unsigned-rpm "$pkg" gstreamer-utils ;;
  arch) pacman -Sy --noconfirm >/dev/null && pacman -U --noconfirm "$pkg" ;;
  debian)
    export DEBIAN_FRONTEND=noninteractive
    apt-get update -q >/dev/null
    apt-get install -y -q "$pkg" gstreamer1.0-tools >/dev/null
    ;;
esac

say "Programs"
if v="$(pinakin --version)"; then pass "$v"; else fail "pinakin --version"; fi
if v="$(pinakin-app --version)"; then pass "$v"; else fail "pinakin-app --version"; fi
for bin in /usr/bin/pinakin /usr/bin/pinakin-app; do
  missing="$(ldd "$bin" | grep 'not found' || true)"
  if [ -z "$missing" ]; then pass "$bin links no missing library"; else fail "$bin: $missing"; fi
done
# Loaded at run time for the tray icon, so ldd doesn't list it.
# Not `ldconfig -p | grep -q`: with pipefail, grep stopping early can fail
# the pipe.
if grep -q 'libayatana-appindicator3\.so\.1' <<<"$(ldconfig -p)"; then pass "tray library"; else fail "libayatana-appindicator3.so.1 is missing"; fi

say "Files"
for f in /usr/share/applications/io.github.youngoat911.pinakin.desktop /usr/lib/systemd/user/pinakin.service \
  /usr/share/icons/hicolor/512x512/apps/pinakin.png /usr/share/pinakin/examples/niri.kdl \
  /usr/share/pinakin/examples/hyprland.lua /usr/share/pinakin/examples/hyprland.conf \
  /usr/share/pinakin/examples/portals/niri-portals.conf \
  /usr/share/pinakin/examples/portals/hyprland-portals.conf /usr/share/pinakin/examples/portals/cosmic-portals.conf; do
  if [ -f "$f" ]; then pass "$f"; else fail "$f is missing"; fi
done
# Each format puts them in one of these; the other folder may not exist.
licenses=0
for d in /usr/share/licenses/pinakin /usr/share/doc/pinakin; do
    for f in "$d"/*; do
        if [ -f "$f" ]; then licenses=$((licenses + 1)); fi
    done
done
if [ "$licenses" -gt 0 ]; then pass "licence files"; else fail "no licence files"; fi

say "GStreamer elements"
for e in pipewiresrc glupload glcolorconvert gldownload queue capsfilter videoconvert videocrop videorate \
  videotestsrc h264parse mp4mux filesink filesrc decodebin qtdemux appsink fakesink; do
  if gst-inspect-1.0 "$e" >/dev/null 2>&1; then pass "$e"; else fail "$e is missing"; fi
done

say "H.264 encoders (hardware ones need a GPU, so they can't work here)"
tmp="$(mktemp -d)"
encoded=""
# NV12, as the recorder hands every encoder. Without a format, a 10-bit x264
# (Arch's) picks High 4:4:4 10-bit, which only gst-libav decodes.
for e in vah264enc vah264lpenc x264enc openh264enc; do
  if ! gst-inspect-1.0 "$e" >/dev/null 2>&1; then
    printf '  -     %s is not installed\n' "$e"
  elif gst-launch-1.0 -q videotestsrc num-buffers=60 ! video/x-raw,format=NV12,width=640,height=360,framerate=30/1 \
    ! videoconvert ! "$e" ! h264parse ! mp4mux ! filesink location="$tmp/$e.mp4" >/dev/null 2>&1; then
    pass "$e encodes a test pattern to MP4"
    encoded="${encoded:-$e}"
  else
    printf '  -     %s is installed but does not work here\n' "$e"
  fi
done
if [ -z "$encoded" ]; then
  fail "no H.264 encoder works"
elif gst-launch-1.0 -q filesrc location="$tmp/$encoded.mp4" ! decodebin ! videoconvert ! fakesink >/dev/null 2>&1; then
  pass "the $encoded file decodes again (for extract_frames and thumbnails)"
else
  fail "no decoder for the $encoded file"
fi

say "Removing the package"
case "$family" in
  fedora) dnf -y -q remove pinakin ;;
  suse) zypper -n -q remove pinakin ;;
  arch) pacman -R --noconfirm pinakin >/dev/null ;;
  debian) apt-get purge -y -q pinakin >/dev/null ;;
esac
for f in /usr/bin/pinakin /usr/bin/pinakin-app /usr/lib/systemd/user/pinakin.service /usr/share/pinakin; do
  if [ -e "$f" ]; then fail "$f is still there"; else pass "$f is gone"; fi
done

if [ "$failed" = 0 ]; then say "All checks passed (capture is not tested in a container)"; else say "Some checks FAILED"; fi
exit "$failed"
