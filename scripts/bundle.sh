#!/bin/sh
# Wraps a built binary into Tessera.app: macOS only lets tessera activate and register as a
# login item from a bundle. Set TESSERA_SIGN_IDENTITY to sign with a real identity, else the
# signature is ad-hoc.
# usage: bundle.sh <binary> <path/to/Tessera.app>
set -eu
binary="$1"
app="$2"
version="$(sed -n 's/^version = "\(.*\)"/\1/p' "$(dirname "$0")/../Cargo.toml" | head -1)"
mkdir -p "$app/Contents/MacOS"
cp "$binary" "$app/Contents/MacOS/tessera"
cat > "$app/Contents/Info.plist" <<PLIST
<?xml version="1.0" encoding="UTF-8"?>
<plist version="1.0"><dict>
<key>CFBundleExecutable</key><string>tessera</string>
<key>CFBundleIdentifier</key><string>co.nillebco.tessera</string>
<key>CFBundleName</key><string>Tessera</string>
<key>CFBundlePackageType</key><string>APPL</string>
<key>CFBundleShortVersionString</key><string>$version</string>
<key>CFBundleVersion</key><string>$version</string>
<key>LSUIElement</key><true/>
</dict></plist>
PLIST
codesign --force --deep --sign "${TESSERA_SIGN_IDENTITY:--}" "$app"
