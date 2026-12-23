#!/usr/bin/env bash
# Installs a built Pinakin into DESTDIR with the same layout for every
# package (D93). Run from the source root after
#   cargo build --release --locked -p pinakin-cli -p pinakin-app
#
#   packaging/stage.sh DESTDIR [LICENSE_DIR]
#
# LICENSE_DIR (relative to DESTDIR, e.g. usr/share/licenses/pinakin) gets
# the licence files; leave it out when the package format places them.
set -euo pipefail

dest="${1:?usage: stage.sh DESTDIR [LICENSE_DIR]}"
license_dir="${2:-}"
target="${CARGO_TARGET_DIR:-target}/release"

install -Dm755 "$target/pinakin" "$dest/usr/bin/pinakin"
install -Dm755 "$target/pinakin-app" "$dest/usr/bin/pinakin-app"
install -Dm644 packaging/io.github.youngoat911.pinakin.desktop \
  "$dest/usr/share/applications/io.github.youngoat911.pinakin.desktop"
for icon in 32x32:32x32 128x128:128x128 256x256:128x128@2x 512x512:icon; do
  install -Dm644 "app/src-tauri/icons/${icon#*:}.png" "$dest/usr/share/icons/hicolor/${icon%%:*}/apps/pinakin.png"
done
install -Dm644 packaging/systemd/pinakin.service "$dest/usr/lib/systemd/user/pinakin.service"
install -Dm644 -t "$dest/usr/share/pinakin/examples" config/niri.kdl config/hyprland.lua config/hyprland.conf
install -Dm644 -t "$dest/usr/share/pinakin/examples/portals" config/portals/*.conf
if [ -n "$license_dir" ]; then
  install -Dm644 -t "$dest/$license_dir" LICENSE-MIT LICENSE-APACHE
fi
