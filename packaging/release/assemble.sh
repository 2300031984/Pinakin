#!/usr/bin/env bash
# Collects a release's files from the workflow's artifacts, checks them,
# and writes SHA256SUMS and the release notes (D102, D105, D106). The
# release workflow runs it; to try it on a dry run's artifacts:
#
#   gh run download RUN_ID --dir artifacts
#   packaging/release/assemble.sh 0.1.0 artifacts release
#
# ARTIFACTS has one folder per artifact, as download-artifact leaves them:
# source/ with the tarball and the PKGBUILD, and pkg-NAME/ with one package.
# OUTDIR gets assets/, the files to upload with SHA256SUMS, and notes.md.
#
# It fails unless every release below has exactly its one package, every
# file name is unique and uses only letters, digits and . _ + -, and each
# package's name names its distro.
set -euo pipefail
export LC_ALL=C

usage="usage: assemble.sh VERSION ARTIFACTS OUTDIR"
version="${1:?$usage}"
in="${2:?$usage}"
out="${3:?$usage}"
here="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
url="https://github.com/youngoat911/pinakin/releases/download/v${version}"
v="$version"

# The releases the packages workflow builds for, in the order the notes list
# them: artifact name | distro | file name (* is the package release) |
# install command (@URL@ and @FILE@ are filled in). pacman -U fetches a
# .sig next to a URL and fails without one, and apt takes no URLs, so
# those download first: curl comes with pacman, wget with Debian's and
# Ubuntu's standard installs.
releases=(
  "fedora-44|Fedora 44|pinakin-$v-*.fc44.x86_64.rpm|sudo dnf install @URL@"
  "fedora-45|Fedora 45|pinakin-$v-*.fc45.x86_64.rpm|sudo dnf install @URL@"
  "opensuse-tumbleweed|openSUSE Tumbleweed|pinakin-$v-*.suse.tw.x86_64.rpm|sudo zypper install --allow-unsigned-rpm @URL@"
  "opensuse-leap-16.0|openSUSE Leap 16.0|pinakin-$v-*.suse.lp160.x86_64.rpm|sudo zypper install --allow-unsigned-rpm @URL@"
  "arch|Arch Linux, CachyOS, EndeavourOS|pinakin-$v-*-x86_64.archlinux.pkg.tar.zst|curl -LO @URL@ && sudo pacman -U ./@FILE@"
  "debian-13|Debian 13|pinakin_$v-*+deb13_amd64.deb|wget @URL@ && sudo apt install ./@FILE@"
  "ubuntu-24.04|Ubuntu 24.04, Pop!_OS 24.04|pinakin_$v-*+ubuntu24.04_amd64.deb|wget @URL@ && sudo apt install ./@FILE@"
  "ubuntu-26.04|Ubuntu 26.04|pinakin_$v-*+ubuntu26.04_amd64.deb|wget @URL@ && sudo apt install ./@FILE@"
)

failed=0
fail() { echo "assemble.sh: $*" >&2; failed=1; }

assets="$out/assets"
rm -rf "$out"
mkdir -p "$assets"
add() { # add FILE: copy it in, unless the name is unsafe or taken
  local name
  name="$(basename "$1")"
  if [[ ! "$name" =~ ^[A-Za-z0-9._+-]+$ ]]; then
    fail "$name: use only letters, digits and . _ + - in file names (GitHub renames others)"
  elif [ -e "$assets/$name" ]; then
    fail "two files are named $name"
  else
    cp "$1" "$assets/"
  fi
}

# The source tarball and the PKGBUILD with its sum.
for f in "pinakin-${version}.tar.gz" PKGBUILD; do
  if [ -f "$in/source/$f" ]; then add "$in/source/$f"; else fail "source/$f is missing"; fi
done
if [ -f "$in/source/PKGBUILD" ] && grep -q "^sha256sums=('SKIP')" "$in/source/PKGBUILD"; then
  fail "the PKGBUILD still says SKIP"
fi

# One package for each release, named for it.
install_md=""
declare -A known=()
for entry in "${releases[@]}"; do
  IFS='|' read -r artifact distro pattern command <<<"$entry"
  known[$artifact]=1
  shopt -s nullglob
  files=("$in/pkg-$artifact"/*)
  shopt -u nullglob
  if [ "${#files[@]}" != 1 ]; then
    fail "pkg-$artifact should hold one package, not ${#files[@]}"
    continue
  fi
  file="$(basename "${files[0]}")"
  # shellcheck disable=SC2053 # the pattern is a glob on purpose
  if [[ "$file" != $pattern ]]; then
    fail "pkg-$artifact: $file doesn't match $pattern"
    continue
  fi
  add "${files[0]}"
  cmd="${command//@URL@/$url/$file}"
  cmd="${cmd//@FILE@/$file}"
  install_md+=$'**'"$distro"$'**\n\n```sh\n'"$cmd"$'\n```\n\n'
done
for dir in "$in"/*/; do
  name="$(basename "$dir")"
  case "$name" in
    source) ;;
    pkg-*) [ -n "${known[${name#pkg-}]:-}" ] || fail "$name is not a release this script knows; add it to the list" ;;
    *) fail "unexpected artifact $name" ;;
  esac
done
if [ "$failed" != 0 ]; then
  exit 1
fi

(cd "$assets" && sha256sum -- * > SHA256SUMS)

# The notes: the template, with the version and the install commands.
while IFS= read -r line; do
  if [ "$line" = "@INSTALL@" ]; then
    printf '%s' "$install_md"
  else
    printf '%s\n' "${line//@VERSION@/$version}"
  fi
done < "$here/notes.md" > "$out/notes.md"

echo "Release files for $version:"
(cd "$assets" && ls -l)
echo
cat "$assets/SHA256SUMS"
