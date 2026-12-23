#!/usr/bin/env bash
# Makes the files of the AUR package `pinakin` for a release (D109): the
# release's PKGBUILD, which has the source tarball's real sha256 (D104), its
# .SRCINFO, and LICENSE (0BSD, for the files in the AUR repository, as the
# AUR submission guidelines encourage). It also runs namcap on the PKGBUILD.
# README.md here says how to push them to the AUR.
#
#   packaging/aur/prepare.sh 0.1.0 OUTDIR       # the PKGBUILD of the published release
#   packaging/aur/prepare.sh FILE OUTDIR        # or a PKGBUILD from a dry run, to try it
#
# makepkg writes .SRCINFO and refuses to run as root, so off Arch, or as
# root, it runs in an archlinux container with podman, as a user made there.
set -euo pipefail

usage="usage: prepare.sh VERSION|PKGBUILD OUTDIR"
what="${1:?$usage}"
out="$(mkdir -p "${2:?$usage}" && cd "$2" && pwd)"
here="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"

if [ -f "$what" ]; then
  cp "$what" "$out/PKGBUILD"
else
  curl -fsSL -o "$out/PKGBUILD" "https://github.com/youngoat911/pinakin/releases/download/v${what}/PKGBUILD"
fi
if grep -q "^sha256sums=('SKIP')" "$out/PKGBUILD"; then
  echo "prepare.sh: this PKGBUILD says SKIP; use the copy a release (or a dry run) attaches, which has the real sum" >&2
  exit 1
fi
install -m644 "$here/LICENSE" "$out/LICENSE"

if command -v makepkg >/dev/null && command -v namcap >/dev/null && [ "$(id -u)" != 0 ]; then
  (cd "$out" && makepkg --printsrcinfo > .SRCINFO && namcap PKGBUILD)
else
  podman run --rm -i docker.io/library/archlinux:latest bash -c '
    set -e
    pacman -Sy --noconfirm --needed namcap >/dev/null
    useradd -m builder
    install -d -o builder /tmp/aur
    cat > /tmp/aur/PKGBUILD
    cd /tmp/aur
    namcap PKGBUILD >&2
    su builder -c "makepkg --printsrcinfo"' < "$out/PKGBUILD" > "$out/.SRCINFO"
fi

echo "The AUR files are in $out:"
ls -A "$out"
grep -E '^\s*(pkgver|pkgrel|source|sha256sums) =' "$out/.SRCINFO"
