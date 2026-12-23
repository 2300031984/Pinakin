#!/usr/bin/env bash
# Makes the source tarball that every package is built from, and that each
# release attaches: pinakin-VERSION.tar.gz (D102). Next to it, it writes the
# PKGBUILD with that tarball's sha256 in place of SKIP (D104).
#
#   packaging/make-source.sh OUTDIR
#
# In a git checkout it archives the commit checked out (git archive HEAD),
# so only committed files go in, each with the commit's time; gzip -n leaves
# out the name and time, so one commit always gives the same tarball. With no
# git (in a build container), it archives the working tree instead, without
# build output, so local builds include uncommitted changes.
set -euo pipefail

out="$(mkdir -p "${1:?usage: make-source.sh OUTDIR}" && cd "$1" && pwd)"
src="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
version="$(sed -n '/^\[workspace\.package\]/,/^\[/ s/^version = "\(.*\)"$/\1/p' "$src/Cargo.toml")"
name="pinakin-${version}"
tarball="$out/${name}.tar.gz"

if command -v git >/dev/null && git -C "$src" rev-parse --is-inside-work-tree >/dev/null 2>&1; then
  if [ -n "$(git -C "$src" status --porcelain --untracked-files=no)" ]; then
    echo "make-source.sh: uncommitted changes are left out; the tarball is of $(git -C "$src" rev-parse --short HEAD)" >&2
  fi
  git -C "$src" archive --format=tar --prefix="${name}/" HEAD | gzip -9n > "$tarball"
else
  tar -C "$src" --exclude=./target --exclude=./.git --exclude=./dist --exclude=./app/src-tauri/gen \
    --transform "s,^\.,${name}," -cf - . | gzip -9n > "$tarball"
fi

sum="$(sha256sum "$tarball" | cut -d' ' -f1)"
sed "s/^sha256sums=('SKIP')$/sha256sums=('${sum}')/" "$src/packaging/arch/PKGBUILD" > "$out/PKGBUILD"
if ! grep -qx "sha256sums=('${sum}')" "$out/PKGBUILD"; then
  echo "make-source.sh: packaging/arch/PKGBUILD has no sha256sums=('SKIP') line to fill in" >&2
  exit 1
fi
echo "$tarball"
echo "$out/PKGBUILD"
