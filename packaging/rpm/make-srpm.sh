#!/usr/bin/env bash
# Makes a source rpm that builds with no network, for COPR (D108). COPR's
# "make srpm" method runs it through .copr/Makefile. To run it here, in a
# Fedora container:
#
#   podman run --rm -v "$PWD":/src:ro,z -v "$PWD/dist":/out:z fedora:45 bash -c \
#     'dnf -y install git-core cargo rpm-build && /src/packaging/rpm/make-srpm.sh /out'
#
# It makes the source tarball with make-source.sh, puts every crate that
# Cargo.lock names into a second tarball (cargo vendor), and switches on the
# spec's vendored build, so rpmbuild needs no network: COPR's builders have
# none unless the project turns it on.
set -euo pipefail

out="$(mkdir -p "${1:?usage: make-srpm.sh OUTDIR}" && cd "$1" && pwd)"
src="$(cd "$(dirname "${BASH_SOURCE[0]}")/../.." && pwd)"
version="$(sed -n '/^\[workspace\.package\]/,/^\[/ s/^version = "\(.*\)"$/\1/p' "$src/Cargo.toml")"
name="pinakin-${version}"
work="$(mktemp -d)"
trap 'rm -rf "$work"' EXIT

# COPR runs this as root in a clone that root may not own; let git read it.
export GIT_CONFIG_COUNT=1 GIT_CONFIG_KEY_0=safe.directory GIT_CONFIG_VALUE_0="$src"
"$src/packaging/make-source.sh" "$work" >/dev/null
tar -C "$work" -xzf "$work/${name}.tar.gz"
(cd "$work/$name" && cargo vendor --locked --versioned-dirs vendor >/dev/null)
tar -C "$work/$name" -cJf "$work/${name}-vendor.tar.xz" vendor

sed 's/^%bcond_with vendored$/%bcond_without vendored/' "$work/$name/packaging/rpm/pinakin.spec" > "$work/pinakin.spec"
if ! grep -qx '%bcond_without vendored' "$work/pinakin.spec"; then
  echo "make-srpm.sh: the spec has no '%bcond_with vendored' line to switch on" >&2
  exit 1
fi
rpmbuild -bs --define "_sourcedir $work" --define "_srcrpmdir $out" "$work/pinakin.spec"
