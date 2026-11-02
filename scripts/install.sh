#!/bin/sh
# Builds Tessera.app into ~/Applications and restarts it. Set TESSERA_SIGN_IDENTITY to sign
# with a real identity: macOS keeps the Accessibility grant across rebuilds only then.
set -eu
cd "$(dirname "$0")/.."
cargo build --release
app="$HOME/Applications/Tessera.app"
sh scripts/bundle.sh target/release/tessera "$app"
pkill -x tessera || true
sleep 1
log="$HOME/Library/Logs/tessera.log"
open --stdout "$log" --stderr "$log" "$app"
