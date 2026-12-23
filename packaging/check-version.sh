#!/usr/bin/env bash
# Checks that every file that names Pinakin's version agrees with
# Cargo.toml, and with the tag when one is given (D101). The release
# workflow runs it before anything else; run it before tagging:
#
#   packaging/check-version.sh           # the files agree
#   packaging/check-version.sh v0.1.0    # and they match the tag
#
# README.md's release links count too. It also checks that the rpm's
# Release and the PKGBUILD's pkgrel agree, since the .deb's revision is
# taken from the spec too (D103).
set -euo pipefail
cd "$(dirname "${BASH_SOURCE[0]}")/.."

tag="${1:-}"
failed=0
version="$(sed -n '/^\[workspace\.package\]/,/^\[/ s/^version = "\(.*\)"$/\1/p' Cargo.toml)"
if [ -z "$version" ]; then
  echo "check-version.sh: no version in [workspace.package] in Cargo.toml" >&2
  exit 1
fi

check() { # check WHAT FOUND [WANTED]
  local want="${3:-$version}"
  if [ "$2" = "$want" ]; then
    printf '  ok    %-44s %s\n' "$1" "$2"
  else
    printf '  FAIL  %-44s %s, but it should be %s\n' "$1" "${2:-nothing}" "$want"
    failed=1
  fi
}

spec=packaging/rpm/pinakin.spec
echo "Cargo.toml says $version"
if [ -n "$tag" ]; then
  check "the tag" "$tag" "v$version"
fi
check "app/src-tauri/tauri.conf.json" "$(sed -n 's/^  "version": "\(.*\)",$/\1/p' app/src-tauri/tauri.conf.json)"
for crate in pinakin-core pinakin-daemon pinakin-mcp pinakin-cli pinakin-app; do
  check "Cargo.lock: $crate" "$(awk -v n="name = \"$crate\"" '$0 == n { getline; gsub(/^version = "|"$/, ""); print }' Cargo.lock)"
done
check "$spec: Version" "$(sed -n 's/^Version:[[:space:]]*//p' "$spec")"
# The newest entry is the first: "* Wed Dec 23 2026 Name <email> - 0.1.0-1".
changelog="$(sed -n '/^%changelog/,$ { /^\* / { s/.* - \([^ ]*\)$/\1/p; q } }' "$spec")"
check "$spec: newest %changelog entry" "${changelog%-*}"
check "packaging/arch/PKGBUILD: pkgver" "$(sed -n 's/^pkgver=//p' packaging/arch/PKGBUILD)"
# README.md's install commands link to the release's files (D111): every
# release link and package name in it must carry this version.
check "README.md: release links" "$(grep -oE 'releases/(download|tag)/v[0-9][0-9A-Za-z.]*|pinakin[-_][0-9]+\.[0-9]+\.[0-9]+' README.md \
  | sed -E 's#^releases/(download|tag)/v##; s#^pinakin[-_]##' | sort -u | paste -sd' ' -)"

release="$(sed -n 's/^Release:[[:space:]]*\([0-9]*\).*/\1/p' "$spec")"
check "$spec: %changelog release" "${changelog##*-}" "$release"
check "packaging/arch/PKGBUILD: pkgrel" "$(sed -n 's/^pkgrel=//p' packaging/arch/PKGBUILD)" "$release"

if [ "$failed" != 0 ]; then
  echo "The version differs between files. docs/releasing.md lists every place to change." >&2
  exit 1
fi
if [ -n "${GITHUB_OUTPUT:-}" ]; then
  echo "version=$version" >> "$GITHUB_OUTPUT"
fi
