# Tessera

A macOS window manager built around real Mission Control Spaces, rather than virtual workspaces of its own, and without disabling SIP. It lives in the menu bar and gives every Space its own key.

Early software: it relies on private macOS APIs and on simulated input, so expect rough edges.

## Install

Download `Tessera-<version>.zip` from the [latest release](https://github.com/nillebco/tessera/releases/latest) — one universal build for Apple Silicon and Intel — then:

```sh
mkdir -p ~/Applications
ditto -xk ~/Downloads/Tessera-<version>.zip ~/Applications
open ~/Applications/Tessera.app
```

Releases are signed with a Developer ID certificate and notarized by Apple, so macOS opens them without a Gatekeeper bypass. Check the zip against `sha256sums.txt` first.

Grant Accessibility when prompted, under System Settings > Privacy & Security. Because the signature is stable, the grant survives upgrades.

To run it from a terminal, add an alias for `~/Applications/Tessera.app/Contents/MacOS/tessera`.

### From source

```sh
sh scripts/install.sh
```

This needs a Rust toolchain and installs into `~/Applications`. Set `TESSERA_SIGN_IDENTITY` to a code signing identity to keep the Accessibility grant across rebuilds.

### Releasing

```sh
scripts/release 0.2.0 --publish
```

Builds a universal bundle, signs it with the nillebco Developer ID identity (hardened runtime, trusted timestamp), notarizes and staples it, and creates the GitHub release `v0.2.0` with `Tessera-0.2.0.zip` and `sha256sums.txt`. Pushing a matching `v*` tag runs the same pipeline on GitHub Actions, which needs the `DEVELOPER_ID_P12_BASE64`, `DEVELOPER_ID_P12_PASSWORD`, `ASC_KEY_P8_BASE64`, `ASC_KEY_ID` and `ASC_ISSUER_ID` repository secrets; see `nillebco/Documentation/macOS app distribution - Developer ID and notarization.md`.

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
