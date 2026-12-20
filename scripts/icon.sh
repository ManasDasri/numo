#!/bin/sh
# Turns assets/icon.svg into assets/Numo.icns. Run it after changing the drawing.
set -eu
cd "$(dirname "$0")/../assets"
icons=$(mktemp -d)/Numo.iconset
mkdir "$icons"
for size in 16 32 128 256 512; do
  sips -s format png -z $size $size icon.svg --out "$icons/icon_${size}x$size.png" > /dev/null
  sips -s format png -z $((size * 2)) $((size * 2)) icon.svg --out "$icons/icon_${size}x$size@2x.png" > /dev/null
done
iconutil -c icns "$icons" -o Numo.icns
