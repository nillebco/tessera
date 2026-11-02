//! Adds a Space to the focused display. Only Dock can create Spaces without SIP changes,
//! so this presses that display's "add desktop" button inside Mission Control.
use crate::focus::{ax_attr, display_id, focused_display};
use crate::keys::Config;
use crate::spaces::read_displays;
use crate::switch::hotkey;
use core_foundation::array::{CFArrayGetCount, CFArrayGetValueAtIndex, CFArrayRef};
use core_foundation::base::{CFType, CFTypeRef, TCFType};
use core_foundation::number::CFNumber;
use core_foundation::string::{CFString, CFStringRef};
use std::ffi::c_void;
use std::process::Command;
use std::thread::sleep;
use std::time::Duration;

type AXUIElementRef = *const c_void;

const POLL: Duration = Duration::from_millis(100);
const POLLS: u32 = 25;
const CLOSE_SETTLE: Duration = Duration::from_millis(500);

extern "C" {
    fn AXUIElementCreateApplication(pid: i32) -> AXUIElementRef;
    fn AXUIElementPerformAction(el: AXUIElementRef, action: CFStringRef) -> i32;
}

fn toggle_mission_control() -> Result<(), String> {
    let status = Command::new("/usr/bin/open").args(["-a", "Mission Control"]).status().map_err(|e| e.to_string())?;
    status.success().then_some(()).ok_or_else(|| "cannot open Mission Control".to_string())
}

fn dock_pid() -> Result<i32, String> {
    let out = Command::new("/usr/bin/pgrep").args(["-x", "Dock"]).output().map_err(|e| e.to_string())?;
    String::from_utf8_lossy(&out.stdout).lines().next().and_then(|l| l.parse().ok()).ok_or("Dock is not running".to_string())
}

unsafe fn children(el: AXUIElementRef) -> Vec<CFType> {
    let Some(list) = ax_attr(el, "AXChildren") else { return Vec::new() };
    let raw = list.as_CFTypeRef() as CFArrayRef;
    (0..CFArrayGetCount(raw)).map(|i| CFType::wrap_under_get_rule(CFArrayGetValueAtIndex(raw, i) as CFTypeRef)).collect()
}

unsafe fn identifier(el: AXUIElementRef) -> Option<String> {
    ax_attr(el, "AXIdentifier")?.downcast::<CFString>().map(|s| s.to_string())
}

/// Depth-first search for elements with this identifier.
unsafe fn find_all(el: AXUIElementRef, id: &str, found: &mut Vec<CFType>) {
    for child in children(el) {
        let raw = child.as_CFTypeRef() as AXUIElementRef;
        if identifier(raw).as_deref() == Some(id) {
            found.push(child.clone());
        }
        find_all(raw, id, found);
    }
}

/// The add button of one display, once Mission Control has finished opening.
unsafe fn add_button(dock: AXUIElementRef, display: u32) -> Option<CFType> {
    let mut displays = Vec::new();
    find_all(dock, "mc.display", &mut displays);
    let d = displays.into_iter().find(|d| {
        ax_attr(d.as_CFTypeRef() as AXUIElementRef, "AXDisplayID")
            .and_then(|v| v.downcast::<CFNumber>())
            .and_then(|n| n.to_i64())
            == Some(display as i64)
    })?;
    let mut buttons = Vec::new();
    find_all(d.as_CFTypeRef() as AXUIElementRef, "mc.spaces.add", &mut buttons);
    buttons.into_iter().next()
}

fn space_count(uuid: &str) -> Result<usize, String> {
    let displays = read_displays()?;
    let d = displays.iter().find(|d| d.id.eq_ignore_ascii_case(uuid)).ok_or("focused display has no Spaces")?;
    Ok(d.spaces.len())
}

fn press_add(display: u32, uuid: &str, before: usize) -> Result<(), String> {
    let pid = dock_pid()?;
    unsafe {
        let dock = AXUIElementCreateApplication(pid);
        let _dock = CFType::wrap_under_create_rule(dock as CFTypeRef);
        let mut button = None;
        for _ in 0..POLLS {
            button = add_button(dock, display);
            if button.is_some() {
                break;
            }
            sleep(POLL);
        }
        let button = button.ok_or("Mission Control has no add button for this display")?;
        let press = CFString::new("AXPress");
        if AXUIElementPerformAction(button.as_CFTypeRef() as AXUIElementRef, press.as_concrete_TypeRef()) != 0 {
            return Err("Dock refused the add button".into());
        }
    }
    for _ in 0..POLLS {
        if space_count(uuid)? > before {
            return Ok(());
        }
        sleep(POLL);
    }
    Err("pressed add, but no new Space appeared".into())
}

pub fn add_space() -> Result<(), String> {
    let uuid = focused_display().ok_or("cannot tell which display has focus")?;
    let display = display_id(&uuid).ok_or("focused display is not active")?;
    let before = space_count(&uuid)?;

    toggle_mission_control()?;
    let added = press_add(display, &uuid, before);
    // Mission Control must always close again, or it keeps covering every display.
    let closed = toggle_mission_control();
    added?;
    closed?;
    sleep(CLOSE_SETTLE);

    let config = Config::load()?;
    let displays = read_displays()?;
    let d = displays.iter().find(|d| d.id.eq_ignore_ascii_case(&uuid)).ok_or("focused display has no Spaces")?;
    let key = config.labels_of(d).last().cloned().flatten().unwrap_or_else(|| "no key".into());
    println!("added Space on key {key}");
    // Numbering runs across displays, so every desktop after this one has just moved up too.
    let highest = displays.iter().flat_map(|d| &d.spaces).filter_map(|s| s.desktop).max().unwrap_or(0);
    if let Err(hint) = (1..=highest.min(16)).try_for_each(|n| hotkey(n).map(|_| ())) {
        println!("to reach every Space: {hint}");
    }
    Ok(())
}
