#!/bin/sh
# Builds Tessera.app into ~/Applications and restarts it. Set TESSERA_SIGN_IDENTITY to sign
# with a real identity: macOS keeps the Accessibility grant across rebuilds only then.
set -eu
cd "$(dirname "$0")/.."
cargo build --release
app="$HOME/Applications/Tessera.app"
mkdir -p "$app/Contents/MacOS"
cp target/release/tessera "$app/Contents/MacOS/tessera"
cat > "$app/Contents/Info.plist" <<'PLIST'
<?xml version="1.0" encoding="UTF-8"?>
<plist version="1.0"><dict>
<key>CFBundleExecutable</key><string>tessera</string>
<key>CFBundleIdentifier</key><string>co.nillebco.tessera</string>
<key>CFBundleName</key><string>Tessera</string>
<key>CFBundlePackageType</key><string>APPL</string>
<key>LSUIElement</key><true/>
</dict></plist>
PLIST
codesign --force --deep --sign "${TESSERA_SIGN_IDENTITY:--}" "$app"
pkill -x tessera || true
sleep 1
log="$HOME/Library/Logs/tessera.log"
open --stdout "$log" --stderr "$log" "$app"
