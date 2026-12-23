#!/usr/bin/env bash
# Builds a Pinakin package inside a clean container of the target distro,
# as root (D95), from the source tarball (D102). CI runs it; to run it here:
#
#   packaging/make-source.sh dist/source
#   podman run --rm -v "$PWD":/src:ro,z -v "$PWD/dist":/out:z -w /src \
#     fedora:45 packaging/build-package.sh rpm /out /out/source
#
#   rpm   on fedora:44, fedora:45, opensuse/tumbleweed or opensuse/leap:16.0
#   arch  on archlinux:latest
#   deb   on debian:trixie, ubuntu:24.04 or ubuntu:26.04
#
# SOURCEDIR holds pinakin-VERSION.tar.gz and, for arch, the PKGBUILD with
# its sum, as make-source.sh writes them. Without it, the script makes them
# from the working tree, uncommitted changes included. Each package is
# built on the release it is for, and its file name names that release.
#
# GStreamer and the encoders are never bundled; the packages depend on the
# distro's own. Where the distro's Rust is older than the app needs (1.92),
# rustup installs a newer one for the build only. The .deb has to pass
# lintian with no errors (D103); the Arch package is checked with namcap.
set -euo pipefail

usage="usage: build-package.sh rpm|arch|deb OUTDIR [SOURCEDIR]"
kind="${1:?$usage}"
out="$(mkdir -p "${2:?$usage}" && cd "$2" && pwd)"
src="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
need_rust=1.92
version="$(sed -n '/^\[workspace\.package\]/,/^\[/ s/^version = "\(.*\)"$/\1/p' "$src/Cargo.toml")"
name="pinakin-${version}"

say() { printf '\n==> %s\n' "$*"; }
version_ge() { [ "$(printf '%s\n%s\n' "$2" "$1" | sort -V | head -n1)" = "$2" ]; }

work="$(mktemp -d)"
if [ -n "${3:-}" ]; then
  sources="$(cd "$3" && pwd)"
else
  sources="$work/source"
  "$src/packaging/make-source.sh" "$sources" >/dev/null
fi
tarball="$sources/${name}.tar.gz"
if [ ! -f "$tarball" ]; then
  echo "build-package.sh: $tarball is missing; make it with packaging/make-source.sh" >&2
  exit 2
fi
say "Building from $(basename "$tarball") ($(sha256sum "$tarball" | cut -c1-16)…)"
# Build output goes in this copy, never in the mounted source.
tar -C "$work" -xzf "$tarball"
tree="$work/$name"

case "$kind" in
  rpm)
    . /etc/os-release
    spec="$tree/packaging/rpm/pinakin.spec"
    say "Installing build tools ($PRETTY_NAME)"
    if command -v dnf >/dev/null; then
      dnf -y -q install rpm-build tar gzip 'dnf-command(builddep)'
      dnf -y -q builddep "$spec"
    else
      zypper -n -q install rpm-build tar gzip
      mapfile -t reqs < <(rpmspec -q --buildrequires "$spec" | tr -d ' ')
      zypper -n -q install "${reqs[@]}"
    fi
    top="$work/rpmbuild"
    mkdir -p "$top/SOURCES"
    cp "$tarball" "$top/SOURCES/"
    say "Building the rpm"
    rpmbuild -bb --define "_topdir $top" "$spec"
    cp "$top"/RPMS/*/pinakin-*.rpm "$out/"
    ;;
  arch)
    say "Installing build tools (Arch)"
    pacman -Syu --noconfirm --needed base-devel rust sudo namcap >/dev/null
    useradd -m builder 2>/dev/null || true
    echo 'builder ALL=(ALL) NOPASSWD: /usr/bin/pacman' > /etc/sudoers.d/builder
    build="$work/arch"
    mkdir -p "$build"
    if [ ! -f "$sources/PKGBUILD" ]; then
      echo "build-package.sh: $sources/PKGBUILD is missing; make it with packaging/make-source.sh" >&2
      exit 2
    fi
    # makepkg finds the tarball here instead of downloading it, and checks
    # it against the sum in this PKGBUILD.
    cp "$sources/PKGBUILD" "$tarball" "$build/"
    chown -R builder "$work"
    say "Building the package"
    (cd "$build" && sudo -u builder makepkg -s --noconfirm)
    shopt -s nullglob
    pkgs=("$build"/pinakin-[0-9]*.pkg.tar.zst)
    shopt -u nullglob
    if [ "${#pkgs[@]}" != 1 ]; then
      echo "build-package.sh: expected one package, got: ${pkgs[*]:-none}" >&2
      exit 1
    fi
    pkg="$(basename "${pkgs[0]}")"
    say "namcap"
    namcap "$build/PKGBUILD" "$build/$pkg" | tee "$work/namcap.txt"
    if grep -q ' E: ' "$work/namcap.txt"; then
      echo "build-package.sh: namcap found errors" >&2
      exit 1
    fi
    # makepkg's name doesn't say Arch; the release's file names name their
    # distro (D102). pacman -U reads the package, not its name.
    cp "$build/$pkg" "$out/${pkg%.pkg.tar.zst}.archlinux.pkg.tar.zst"
    ;;
  deb)
    say "Installing build tools (Debian/Ubuntu)"
    export DEBIAN_FRONTEND=noninteractive
    apt-get update -q >/dev/null
    apt-get install -y -q --no-install-recommends build-essential pkg-config curl ca-certificates dpkg-dev \
      libgstreamer1.0-dev libgstreamer-plugins-base1.0-dev libgtk-3-dev libwebkit2gtk-4.1-dev \
      libsoup-3.0-dev lintian >/dev/null
    have="$(rustc --version 2>/dev/null | awk '{print $2}' || true)"
    if [ -z "$have" ] || ! version_ge "$have" "$need_rust"; then
      say "Installing Rust with rustup (the distro has ${have:-none}; the app needs ${need_rust})"
      curl --proto '=https' --tlsv1.2 -sSf https://sh.rustup.rs | sh -s -- -y -q --profile minimal
      . "$HOME/.cargo/env"
    fi
    say "Building with $(rustc --version)"
    (cd "$tree" && cargo build --release --locked -p pinakin-cli -p pinakin-app \
      && packaging/deb/build-deb.sh "$work/deb")
    say "lintian"
    lintian --fail-on error --display-info "$work"/deb/pinakin_*.deb
    cp "$work"/deb/pinakin_*.deb "$out/"
    ;;
  *)
    echo "build-package.sh: unknown kind $kind (rpm, arch or deb)" >&2
    exit 2
    ;;
esac

say "Built:"
ls -l "$out"
