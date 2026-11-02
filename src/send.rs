//! Sends the focused window to a desktop. No public or unprivileged API can move another
//! app's window between Spaces, so this does what a person would: holds the window by its
//! title bar, and changes Space (and display, if needed) while still holding it.
use crate::focus::{display_bounds, focused_window, move_window_to};
use crate::spaces::{read_displays, spaces_of_window};
use crate::switch::{hotkey, post};
use core_graphics::event::{CGEvent, CGEventFlags, CGEventTapLocation, CGEventType, CGMouseButton};
use core_graphics::event_source::{CGEventSource, CGEventSourceStateID};
use core_graphics::geometry::CGPoint;
use std::thread::sleep;
use std::time::Duration;

const DRAG_STEPS: u32 = 12;
const STEP: Duration = Duration::from_millis(12);
const SETTLE: Duration = Duration::from_millis(150);
const NUDGE: f64 = 6.0;
const POLL: Duration = Duration::from_millis(100);
const POLLS: u32 = 25;
const MODIFIER_POLLS: u32 = 30;

extern "C" {
    fn AXIsProcessTrusted() -> bool;
    fn CGEventSourceFlagsState(state: i32) -> u64;
    fn CGWarpMouseCursorPosition(point: CGPoint) -> i32;
}

const HID_STATE: i32 = 1;

fn mouse(kind: CGEventType, at: CGPoint) -> Result<(), String> {
    let source = CGEventSource::new(CGEventSourceStateID::HIDSystemState).map_err(|_| "no event source")?;
    let event = CGEvent::new_mouse_event(source, kind, at, CGMouseButton::Left).map_err(|_| "no mouse event")?;
    event.set_flags(CGEventFlags::CGEventFlagNull);
    event.post(CGEventTapLocation::HID);
    Ok(())
}

fn drag(from: CGPoint, to: CGPoint) -> Result<(), String> {
    for i in 1..=DRAG_STEPS {
        let t = i as f64 / DRAG_STEPS as f64;
        let at = CGPoint::new(from.x + (to.x - from.x) * t, from.y + (to.y - from.y) * t);
        mouse(CGEventType::LeftMouseDragged, at)?;
        sleep(STEP);
    }
    Ok(())
}

/// A held Ctrl turns the click into a right click, so wait for the shortcut's keys to be released.
fn wait_modifiers_released() {
    let held = (CGEventFlags::CGEventFlagShift | CGEventFlags::CGEventFlagControl | CGEventFlags::CGEventFlagAlternate).bits();
    for _ in 0..MODIFIER_POLLS {
        if unsafe { CGEventSourceFlagsState(HID_STATE) } & held == 0 {
            return;
        }
        sleep(POLL);
    }
}

fn wait_until(mut done: impl FnMut() -> bool) -> bool {
    for _ in 0..POLLS {
        if done() {
            return true;
        }
        sleep(POLL);
    }
    false
}

/// `expect` refuses to touch any window but this app's, for scripts and tests.
pub fn send_to(n: u32, expect: Option<&str>) -> Result<(), String> {
    if !unsafe { AXIsProcessTrusted() } {
        return Err("needs Accessibility permission".into());
    }
    let displays = read_displays()?;
    let (target_display, target) = displays
        .iter()
        .find_map(|d| d.spaces.iter().find(|s| s.desktop == Some(n)).map(|s| (d, s.id)))
        .ok_or_else(|| format!("no desktop {n}"))?;
    let needs_switch = target_display.current != target;
    if needs_switch && n > 16 {
        return Err("macOS only has shortcuts for desktops 1-16".into());
    }
    let shortcut = if needs_switch { Some(hotkey(n)?) } else { None };

    wait_modifiers_released();
    let mut window = focused_window()?;
    if let Some(expected) = expect {
        if window.owner != expected {
            return Err(format!("focused window belongs to {}, not {expected}", window.owner));
        }
    }
    if spaces_of_window(window.id).contains(&target) {
        return Ok(());
    }

    let screen = display_bounds(&target_display.id)?;
    let on_target_display = window.grab.x >= screen.origin.x
        && window.grab.x < screen.origin.x + screen.size.width
        && window.grab.y >= screen.origin.y
        && window.grab.y < screen.origin.y + screen.size.height;
    if !on_target_display {
        let centered = CGPoint::new(
            screen.origin.x + (screen.size.width - window.frame.size.width).max(0.0) / 2.0,
            screen.origin.y + (screen.size.height - window.frame.size.height).max(0.0) / 2.0,
        );
        move_window_to(&window, centered)?;
        sleep(SETTLE);
        window = focused_window()?;
    }

    if let Some((code, mods)) = shortcut {
        unsafe { CGWarpMouseCursorPosition(window.grab) };
        sleep(SETTLE);
        mouse(CGEventType::LeftMouseDown, window.grab)?;
        sleep(SETTLE);
        let nudged = CGPoint::new(window.grab.x + NUDGE, window.grab.y + NUDGE);
        let held = hold_through_switch(window.grab, nudged, code, mods, target);
        // The press must always end, or the whole desktop stays stuck in a drag.
        let released = mouse(CGEventType::LeftMouseUp, nudged);
        held?;
        released?;
    }

    if !wait_until(|| spaces_of_window(window.id).contains(&target)) {
        return Err(format!("{} did not move: it may not be draggable from its title bar", window.owner));
    }
    println!("sent {} to desktop {n}", window.owner);
    Ok(())
}

fn hold_through_switch(grab: CGPoint, nudged: CGPoint, code: u16, mods: u64, target: i64) -> Result<(), String> {
    drag(grab, nudged)?;
    sleep(SETTLE);
    post(code, mods)?;
    if !wait_until(|| read_displays().is_ok_and(|ds| ds.iter().any(|d| d.current == target))) {
        return Err("the target Space never appeared while holding the window".into());
    }
    sleep(SETTLE);
    Ok(())
}
