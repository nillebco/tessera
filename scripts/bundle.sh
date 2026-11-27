#!/bin/sh
# Wraps a built binary into Tessera.app: macOS only lets tessera activate and register as a
# login item from a bundle.
#
# usage: bundle.sh <binary> <path/to/Tessera.app>
#
# Env:
#   TESSERA_SIGN_IDENTITY  code signing identity. "-" (the default) ad-hoc signs, which is
#                          fine locally but changes on every build; a real identity
#                          ("Developer ID Application: nillebco (S8T2KKG4YP)") is signed
#                          with the hardened runtime and a trusted timestamp, which is what
#                          notarization needs and what keeps the Accessibility grant.
#   TESSERA_VERSION        version for Info.plist, default the one in Cargo.toml.
set -eu
binary="$1"
app="$2"
root=$(cd "$(dirname "$0")/.." && pwd)
if [ -n "${TESSERA_VERSION:-}" ]; then
    version="$TESSERA_VERSION"
else
    version="$(sed -n 's/^version = "\(.*\)"/\1/p' "$root/Cargo.toml" | head -1)"
fi
identity="${TESSERA_SIGN_IDENTITY:--}"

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

if [ "$identity" = "-" ]; then
    codesign --force --sign - "$app"
else
    codesign --force --options runtime --timestamp --sign "$identity" "$app"
fi
