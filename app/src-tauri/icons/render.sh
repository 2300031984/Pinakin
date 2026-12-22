#!/bin/sh
# Renders the PNG icons from the SVG sources. Needs ImageMagick with SVG support.
set -eu
cd "$(dirname "$0")"
svg() { magick -background none -density "$3" "src/$1" -resize "$2x$2" -depth 8 "PNG32:$4"; }
svg icon.svg 512 96 icon.png
svg icon.svg 32 96 32x32.png
svg icon.svg 128 96 128x128.png
svg icon.svg 256 96 128x128@2x.png
for state in idle recording private; do
    svg "tray-$state.svg" 64 384 "tray-$state.png"
done
