# Tessera

A macOS window manager built around real Mission Control Spaces, rather than virtual workspaces of its own, and without disabling SIP. It lives in the menu bar and gives every Space its own key.

Early software: it relies on private macOS APIs and on simulated input, so expect rough edges.

## Install

Download the zip for your Mac from the [latest release](https://github.com/nillebco/tessera/releases/latest), `aarch64` for Apple Silicon or `x86_64` for Intel, then:

```sh
mkdir -p ~/Applications
ditto -xk ~/Downloads/tessera-aarch64-apple-darwin.zip ~/Applications
xattr -d com.apple.quarantine ~/Applications/Tessera.app
open ~/Applications/Tessera.app
```

Releases are ad-hoc signed and not notarized, which is why macOS needs the quarantine flag cleared. Check the zip against `sha256sums.txt` first.

Grant Accessibility when prompted, under System Settings > Privacy & Security. Each upgrade needs this grant again, because an ad-hoc signature changes with every build.

To run it from a terminal, add an alias for `~/Applications/Tessera.app/Contents/MacOS/tessera`.

### From source

```sh
sh scripts/install.sh
```

This needs a Rust toolchain and installs into `~/Applications`. Set `TESSERA_SIGN_IDENTITY` to a code signing identity to keep the Accessibility grant across rebuilds.

## Shortcuts

| Shortcut | Action |
|---|---|
| Ctrl+Alt+Space | Show the Spaces of every display |
| Ctrl+Alt+key | Switch to that Space |
| Shift+Ctrl+Alt+key | Send the focused window to that Space |
| Ctrl+Alt+= | Add a Space to the focused display |

Tessera turns on the macOS "Switch to Desktop N" shortcuts it needs. macOS only has these for desktops 1 to 16, counted across all displays.

## Keys per display

Without configuration, Spaces use their desktop numbers. To choose keys, list them per display in `~/.config/tessera/config.toml`. Each Space takes the next key by position, so removing a Space shifts the keys after it.

```toml
[[display]]
name = "Color LCD"
keys = "1234567890"

[[display]]
name = "PA32QCV"
keys = "ABCDEFGIMNOPQRSTUVWXYZ"
```

`tessera list` shows display names and keys.

## Layouts

```sh
tessera layout save work         # the focused Space
tessera layout save work --all   # every Space
tessera layout save work --only Zed
tessera layout restore work
tessera layout list
```

Layouts live in `~/.config/tessera/layouts/` and store each window's app, title, Space and frame, in plain text. Restoring moves windows that are already open: it does not launch apps. Window titles need Screen Recording permission, and without them, windows of one app may swap after that app restarts.

## Other commands

```sh
tessera switch <key>
tessera send <key>
tessera add
tessera login on|off|status   # Start at Login, only from the app bundle
```

Logs are in `~/Library/Logs/tessera.log`.

## License

[MIT](LICENSE)
