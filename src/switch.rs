//! Switches Spaces by posting the "Switch to Desktop N" shortcut, since a normal
//! process cannot focus a Space directly. macOS only exposes desktops 1-16 this way.
use crate::focus::focus_display;
use crate::spaces::read_displays;
use core_graphics::event::{CGEvent, CGEventFlags, CGEventTapLocation};
use core_graphics::event_source::{CGEventSource, CGEventSourceStateID};
use std::process::Command;
use std::thread::sleep;
use std::time::Duration;

const SPACE_ANIMATION_MS: u64 = 700;
const HID_STATE: i32 = 1;
const ACTIVATE_SETTINGS: &str = "/System/Library/PrivateFrameworks/SystemAdministration.framework/Resources/activateSettings";
const HOTKEY_APPLY: Duration = Duration::from_millis(300);
/// macOS virtual key codes for the digits 0-9, which are not in numeric order.
const DIGIT_KEYCODES: [u16; 10] = [29, 18, 19, 20, 21, 23, 22, 26, 28, 25];
const MOD_SHIFT: u64 = 1 << 17;
const MOD_CTRL: u64 = 1 << 18;
const MOD_ALT: u64 = 1 << 19;
const MOD_CMD: u64 = 1 << 20;
const MODIFIER_POLLS: u32 = 30;
const MODIFIER_POLL: Duration = Duration::from_millis(50);

extern "C" {
    fn AXIsProcessTrusted() -> bool;
    fn CGEventSourceFlagsState(state: i32) -> u64;
}

fn hotkey_field(n: u32, field: &str) -> Option<String> {
    let home = std::env::var("HOME").ok()?;
    let out = Command::new("/usr/libexec/PlistBuddy")
        .args(["-c", &format!("Print :AppleSymbolicHotKeys:{}:{field}", 117 + n)])
        .arg(format!("{home}/Library/Preferences/com.apple.symbolichotkeys.plist"))
        .output()
        .ok()?;
    out.status.success().then(|| String::from_utf8_lossy(&out.stdout).trim().to_string())
}

/// Keys still held from the triggering shortcut would corrupt anything posted now: macOS
/// ignores the Desktop shortcut under them, and a held Ctrl turns a click into a right click.
pub fn wait_modifiers_released() {
    let held = (CGEventFlags::CGEventFlagShift | CGEventFlags::CGEventFlagControl | CGEventFlags::CGEventFlagAlternate).bits();
    for _ in 0..MODIFIER_POLLS {
        if unsafe { CGEventSourceFlagsState(HID_STATE) } & held == 0 {
            return;
        }
        sleep(MODIFIER_POLL);
    }
}

/// A key for "Switch to Desktop N" when the user has none: Ctrl+digit like macOS suggests up
/// to 10. Past that, macOS would suggest Ctrl+Alt+digit, which tessera uses for switching.
fn default_hotkey(n: u32) -> Option<(u32, u16, u64)> {
    let digit = if n <= 10 { n % 10 } else { n - 10 };
    let code = DIGIT_KEYCODES[digit as usize];
    let mods = if n <= 10 { MOD_CTRL } else { MOD_CTRL | MOD_ALT | MOD_SHIFT | MOD_CMD };
    (1..=16).contains(&n).then_some((48 + digit, code, mods))
}

/// Writes the shortcut as enabled and asks macOS to apply it, no logout needed.
fn enable_hotkey(n: u32, ascii: u32, code: u16, mods: u64) -> Result<(), String> {
    let entry = format!(
        "<dict><key>enabled</key><true/><key>value</key><dict><key>parameters</key><array>\
         <integer>{ascii}</integer><integer>{code}</integer><integer>{mods}</integer></array>\
         <key>type</key><string>standard</string></dict></dict>"
    );
    let written = Command::new("/usr/bin/defaults")
        .args(["write", "com.apple.symbolichotkeys", "AppleSymbolicHotKeys", "-dict-add", &(117 + n).to_string(), &entry])
        .status()
        .map_err(|e| e.to_string())?;
    if !written.success() {
        return Err(format!("could not write the shortcut for Desktop {n}"));
    }
    let applied = Command::new(ACTIVATE_SETTINGS).arg("-u").status().map_err(|e| e.to_string())?;
    applied.success().then_some(()).ok_or_else(|| format!("could not apply the shortcut for Desktop {n}"))
}

/// Returns (keycode, modifier flags) for "Switch to Desktop N", enabling it if needed
/// and keeping a key the user already chose.
pub fn hotkey(n: u32) -> Result<(u16, u64), String> {
    let number = |field: &str| hotkey_field(n, &format!("value:parameters:{field}")).and_then(|v| v.parse::<u64>().ok());
    let existing = number("1").zip(number("2")).map(|(c, m)| (c as u16, m));
    if hotkey_field(n, "enabled").as_deref() == Some("true") {
        if let Some(found) = existing {
            return Ok(found);
        }
    }
    let (ascii, code, mods) = default_hotkey(n).ok_or_else(|| format!("macOS has no shortcut for Desktop {n}"))?;
    let ascii = number("0").map_or(ascii, |a| a as u32);
    let (code, mods) = existing.unwrap_or((code, mods));
    enable_hotkey(n, ascii, code, mods)?;
    sleep(HOTKEY_APPLY);
    Ok((code, mods))
}

pub fn post(code: u16, mods: u64) -> Result<(), String> {
    for down in [true, false] {
        let source = CGEventSource::new(CGEventSourceStateID::HIDSystemState).map_err(|_| "no event source")?;
        let event = CGEvent::new_keyboard_event(source, code, down).map_err(|_| "no key event")?;
        event.set_flags(CGEventFlags::from_bits_truncate(mods));
        event.post(CGEventTapLocation::HID);
    }
    Ok(())
}

/// Returns the display's UUID when it has no window to take focus.
pub fn switch_to(n: u32) -> Result<Option<String>, String> {
    let (display, target) = read_displays()?
        .into_iter()
        .find_map(|d| d.spaces.iter().find(|s| s.desktop == Some(n)).map(|s| (d.id.clone(), s.id)))
        .ok_or_else(|| format!("no desktop {n}"))?;
    if !unsafe { AXIsProcessTrusted() } {
        return Err("needs Accessibility permission".into());
    }
    let is_current = || -> Result<bool, String> { Ok(read_displays()?.iter().any(|d| d.current == target)) };
    if !is_current()? {
        if n > 16 {
            return Err("macOS only has shortcuts for desktops 1-16".into());
        }
        let (code, mods) = hotkey(n)?;
        wait_modifiers_released();
        post(code, mods)?;
        let mut switched = false;
        for _ in 0..20 {
            sleep(Duration::from_millis(100));
            if is_current()? {
                switched = true;
                break;
            }
        }
        if !switched {
            return Err(format!("posted the shortcut but desktop {n} never became current"));
        }
        // Windows of the new Space only list as on-screen once the animation ends.
        sleep(Duration::from_millis(SPACE_ANIMATION_MS));
    }
    match focus_display(&display)? {
        Some(app) => {
            println!("desktop {n}: focused {app}");
            Ok(None)
        }
        None => {
            println!("desktop {n}: display is empty, cursor moved");
            Ok(Some(display))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn default_keys_follow_macos_up_to_ten_and_avoid_ctrl_alt_after() {
        assert_eq!(default_hotkey(3), Some((51, 20, MOD_CTRL)));
        assert_eq!(default_hotkey(10), Some((48, 29, MOD_CTRL)));
        assert_eq!(default_hotkey(11), Some((49, 18, MOD_CTRL | MOD_ALT | MOD_SHIFT | MOD_CMD)));
        assert_eq!(default_hotkey(17), None);
    }
}
