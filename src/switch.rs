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

/// Returns (keycode, modifier flags) for an enabled "Switch to Desktop N" shortcut.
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

pub fn hotkey(n: u32) -> Result<(u16, u64), String> {
    let hint = format!("enable \"Switch to Desktop {n}\" in System Settings > Keyboard > Keyboard Shortcuts > Mission Control");
    if hotkey_field(n, "enabled").as_deref() != Some("true") {
        return Err(hint);
    }
    let code = hotkey_field(n, "value:parameters:1").and_then(|v| v.parse().ok());
    let mods = hotkey_field(n, "value:parameters:2").and_then(|v| v.parse().ok());
    code.zip(mods).ok_or(hint)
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

pub fn switch_to(n: u32) -> Result<(), String> {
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
    let app = focus_display(&display)?;
    println!("desktop {n}: focused {app}");
    Ok(())
}
