#!/usr/bin/env bash
# Builds a Pinakin package inside a clean container of the target distro,
# as root (D95). CI runs it; to run it here:
#
#   podman run --rm -v "$PWD":/src:ro,z -v "$PWD/dist":/out:z -w /src \
#     fedora:44 packaging/build-package.sh rpm /out
#
#   rpm   on fedora:44, opensuse/tumbleweed or opensuse/leap:16.0
#   arch  on archlinux:latest
#   deb   on ubuntu:24.04 (the oldest supported release; the .deb also
#         installs on Debian 13 and Ubuntu 26.04)
#
# GStreamer and the encoders are never bundled; the packages depend on the
# distro's own. Where the distro's Rust is older than the app needs (1.92),
# rustup installs a newer one for the build only.
set -euo pipefail

kind="${1:?usage: build-package.sh rpm|arch|deb OUTDIR}"
out="$(mkdir -p "${2:?usage: build-package.sh rpm|arch|deb OUTDIR}" && cd "$2" && pwd)"
src="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
need_rust=1.92
version="$(sed -n 's/^version = "\(.*\)"/\1/p' "$src/Cargo.toml" | head -n1)"
name="pinakin-${version}"

say() { printf '\n==> %s\n' "$*"; }
version_ge() { [ "$(printf '%s\n%s\n' "$2" "$1" | sort -V | head -n1)" = "$2" ]; }

# A copy of the source without build output: tauri-build writes into the
# tree, and the host's target/ must not leak in.
work="$(mktemp -d)"
copy_source() {
  mkdir -p "$work/$name"
  tar -C "$src" --exclude=./target --exclude=./.git --exclude=./dist --exclude=./app/src-tauri/gen -cf - . \
    | tar -C "$work/$name" -xf -
}

case "$kind" in
  rpm)
    . /etc/os-release
    say "Installing build tools ($PRETTY_NAME)"
    if command -v dnf >/dev/null; then
      dnf -y -q install rpm-build tar gzip 'dnf-command(builddep)'
      dnf -y -q builddep "$src/packaging/rpm/pinakin.spec"
    else
      zypper -n -q install rpm-build tar gzip
      mapfile -t reqs < <(rpmspec -q --buildrequires "$src/packaging/rpm/pinakin.spec" | tr -d ' ')
      zypper -n -q install "${reqs[@]}"
    fi
    copy_source
    top="$work/rpmbuild"
    mkdir -p "$top/SOURCES"
    tar -C "$work" -czf "$top/SOURCES/${name}.tar.gz" "$name"
    say "Building the rpm"
    rpmbuild -bb --define "_topdir $top" "$src/packaging/rpm/pinakin.spec"
    cp "$top"/RPMS/*/pinakin-*.rpm "$out/"
    ;;
  arch)
    say "Installing build tools (Arch)"
    pacman -Syu --noconfirm --needed base-devel rust sudo >/dev/null
    useradd -m builder 2>/dev/null || true
    echo 'builder ALL=(ALL) NOPASSWD: /usr/bin/pacman' > /etc/sudoers.d/builder
    copy_source
    build="$work/arch"
    mkdir -p "$build"
    cp "$src/packaging/arch/PKGBUILD" "$build/"
    # makepkg uses this file instead of downloading the release tarball.
    tar -C "$work" -czf "$build/${name}.tar.gz" "$name"
    chown -R builder "$work"
    say "Building the package"
    (cd "$build" && sudo -u builder makepkg -s --noconfirm)
    cp "$build"/pinakin-*.pkg.tar.zst "$out/"
    ;;
  deb)
    say "Installing build tools (Debian/Ubuntu)"
    export DEBIAN_FRONTEND=noninteractive
    apt-get update -q >/dev/null
    apt-get install -y -q --no-install-recommends build-essential pkg-config curl ca-certificates dpkg-dev \
      libgstreamer1.0-dev libgstreamer-plugins-base1.0-dev libgtk-3-dev libwebkit2gtk-4.1-dev \
      libsoup-3.0-dev >/dev/null
    have="$(rustc --version 2>/dev/null | awk '{print $2}' || true)"
    if [ -z "$have" ] || ! version_ge "$have" "$need_rust"; then
      say "Installing Rust with rustup (the distro has ${have:-none}; the app needs ${need_rust})"
      curl --proto '=https' --tlsv1.2 -sSf https://sh.rustup.rs | sh -s -- -y -q --profile minimal
      . "$HOME/.cargo/env"
    fi
    copy_source
    say "Building with $(rustc --version)"
    (cd "$work/$name" && cargo build --release --locked -p pinakin-cli -p pinakin-app \
      && packaging/deb/build-deb.sh "$out")
    ;;
  *)
    echo "build-package.sh: unknown kind $kind (rpm, arch or deb)" >&2
    exit 2
    ;;
esac

say "Built:"
ls -l "$out"
