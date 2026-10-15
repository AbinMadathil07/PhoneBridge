#!/bin/sh
# Regenerates every icon in app/icons from scripts/draw-icons.swift.
set -eu

cd "$(dirname "$0")/.."
icons=app/icons
work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT

mkdir -p "$icons"
swift scripts/draw-icons.swift "$work/icon-1024.png" "$icons/tray.png"

cp "$work/icon-1024.png" "$icons/icon.png"
sips -z 32 32 "$work/icon-1024.png" --out "$icons/32x32.png" >/dev/null
sips -z 128 128 "$work/icon-1024.png" --out "$icons/128x128.png" >/dev/null
sips -z 256 256 "$work/icon-1024.png" --out "$icons/128x128@2x.png" >/dev/null

set_dir="$work/icon.iconset"
mkdir -p "$set_dir"
for size in 16 32 128 256 512; do
  sips -z $size $size "$work/icon-1024.png" --out "$set_dir/icon_${size}x${size}.png" >/dev/null
  double=$((size * 2))
  sips -z $double $double "$work/icon-1024.png" --out "$set_dir/icon_${size}x${size}@2x.png" >/dev/null
done
iconutil -c icns "$set_dir" -o "$icons/icon.icns"

echo "Icons written to $icons"
