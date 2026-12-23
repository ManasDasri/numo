#!/bin/sh
# Builds target/Numo.app and a zip of it. Set SIGN_AS to a Developer ID to sign it for other Macs.
set -eu
cd "$(dirname "$0")/.."
cargo build --release --locked -p numo

version=$(cargo pkgid -p numo | sed 's/.*[#@]//')
app=target/Numo.app
rm -rf "$app"
mkdir -p "$app/Contents/MacOS" "$app/Contents/Resources"
cp target/release/numo "$app/Contents/MacOS/numo"
cp assets/Numo.icns "$app/Contents/Resources/Numo.icns"
sed "s/VERSION/$version/" assets/Info.plist > "$app/Contents/Info.plist"
# Calls need the mic, which the hardened runtime blocks without this.
codesign --force --options runtime --entitlements assets/Numo.entitlements --sign "${SIGN_AS:--}" "$app"
ditto -c -k --keepParent "$app" target/Numo.zip
echo target/Numo.zip
