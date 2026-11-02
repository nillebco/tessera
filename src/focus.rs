//! Moves focus to a display: warps the cursor there and raises its frontmost window.
use crate::spaces::get;
use core_foundation::array::{CFArrayGetCount, CFArrayGetValueAtIndex, CFArrayRef};
use core_foundation::base::{CFType, CFTypeRef, TCFType};
use core_foundation::boolean::CFBoolean;
use core_foundation::dictionary::{CFDictionary, CFDictionaryRef};
use core_foundation::number::CFNumber;
use core_foundation::string::{CFString, CFStringRef};
use core_graphics::display::CGDisplay;
use core_graphics::event::{CGEvent, CGEventTapLocation, CGEventType, CGMouseButton};
use core_graphics::event_source::{CGEventSource, CGEventSourceStateID};
use core_graphics::geometry::{CGPoint, CGRect, CGSize};
use std::ffi::c_void;
use std::ptr::null;
use std::thread::sleep;
use std::time::Duration;

type AXUIElementRef = *const c_void;

const ALL_WINDOWS: u32 = 0;
const ON_SCREEN_ONLY: u32 = 1;
const EXCLUDE_DESKTOP: u32 = 16;
const AX_POINT: u32 = 1;
const AX_SIZE: u32 = 2;
const MIN_WINDOW_SIDE: f64 = 50.0;
const GRAB_Y: f64 = 3.0;
const FALLBACK_GRAB_X: f64 = 60.0;

extern "C" {
    fn CGDisplayCreateUUIDFromDisplayID(display: u32) -> CFTypeRef;
    fn CFUUIDCreateString(alloc: *const c_void, uuid: CFTypeRef) -> CFStringRef;
    static kAXTrustedCheckOptionPrompt: CFStringRef;
    fn AXIsProcessTrustedWithOptions(options: CFDictionaryRef) -> bool;
    fn CoreDisplay_DisplayCreateInfoDictionary(display: u32) -> CFDictionaryRef;
    fn CGWarpMouseCursorPosition(point: CGPoint) -> i32;
    fn CGWindowListCopyWindowInfo(option: u32, relative_to: u32) -> CFArrayRef;
    fn AXUIElementCreateApplication(pid: i32) -> AXUIElementRef;
    fn AXUIElementCopyAttributeValue(el: AXUIElementRef, attr: CFStringRef, out: *mut CFTypeRef) -> i32;
    fn AXUIElementSetAttributeValue(el: AXUIElementRef, attr: CFStringRef, value: CFTypeRef) -> i32;
    fn AXUIElementPerformAction(el: AXUIElementRef, action: CFStringRef) -> i32;
    fn AXValueCreate(kind: u32, value: *const c_void) -> CFTypeRef;
    fn AXValueGetValue(value: CFTypeRef, kind: u32, out: *mut c_void) -> bool;
}

pub struct Window {
    pub id: u32,
    pub pid: i32,
    pub owner: String,
    /// Empty without Screen Recording permission, which macOS requires to read it.
    pub title: String,
    pub bounds: CGRect,
    pub on_screen: bool,
}

/// A window belongs to the display holding its center.
fn on_display(window: &CGRect, display: &CGRect) -> bool {
    let (x, y) = (window.origin.x + window.size.width / 2.0, window.origin.y + window.size.height / 2.0);
    x >= display.origin.x
        && x < display.origin.x + display.size.width
        && y >= display.origin.y
        && y < display.origin.y + display.size.height
}

fn close_to(a: &CGRect, b: &CGRect) -> bool {
    [
        a.origin.x - b.origin.x,
        a.origin.y - b.origin.y,
        a.size.width - b.size.width,
        a.size.height - b.size.height,
    ]
    .iter()
    .all(|d| d.abs() < 2.0)
}

fn display_uuid(id: u32) -> Option<String> {
    unsafe {
        let raw = CGDisplayCreateUUIDFromDisplayID(id);
        if raw.is_null() {
            return None;
        }
        let _owner = CFType::wrap_under_create_rule(raw);
        Some(CFString::wrap_under_create_rule(CFUUIDCreateString(null(), raw)).to_string())
    }
}

pub fn display_id(uuid: &str) -> Option<u32> {
    CGDisplay::active_displays()
        .ok()?
        .into_iter()
        .find(|id| display_uuid(*id).is_some_and(|u| u.eq_ignore_ascii_case(uuid)))
}

pub fn display_bounds(uuid: &str) -> Result<CGRect, String> {
    display_id(uuid)
        .map(|id| CGDisplay::new(id).bounds())
        .ok_or_else(|| format!("display {uuid} is not active"))
}

/// Product name from CoreDisplay, whose names are keyed by locale.
pub fn display_name(uuid: &str) -> String {
    let Some(id) = display_id(uuid) else { return uuid.to_string() };
    let name = unsafe {
        let info = CoreDisplay_DisplayCreateInfoDictionary(id);
        (!info.is_null()).then(|| CFType::wrap_under_create_rule(info as CFTypeRef)).and_then(|owner| {
            let names = get(owner.as_CFTypeRef() as CFDictionaryRef, "DisplayProductName")?;
            let names = names.as_CFTypeRef() as CFDictionaryRef;
            get(names, "en_US")?.downcast::<CFString>().map(|n| n.to_string())
        })
    };
    name.unwrap_or_else(|| if CGDisplay::new(id).is_builtin() { "Built-in".into() } else { format!("Display {id}") })
}

pub fn display_label(uuid: &str) -> String {
    let name = display_name(uuid);
    let main = display_id(uuid).is_some_and(|id| CGDisplay::new(id).is_main());
    if main { format!("{name} (main)") } else { name }
}

/// The display holding the frontmost app's top window, else the one under the cursor.
pub fn focused_display() -> Option<String> {
    let ids = CGDisplay::active_displays().ok()?;
    let bounds = |id: &u32| CGDisplay::new(*id).bounds();
    let everywhere = windows_where(|_| true);
    let top = everywhere.iter().find(|w| unsafe { is_frontmost(w.pid) });
    let id = match top {
        Some(w) => ids.iter().find(|id| on_display(&w.bounds, &bounds(id))),
        None => {
            let source = CGEventSource::new(CGEventSourceStateID::HIDSystemState).ok()?;
            let at = CGEvent::new(source).ok()?.location();
            ids.iter().find(|id| {
                let b = bounds(id);
                at.x >= b.origin.x && at.x < b.origin.x + b.size.width && at.y >= b.origin.y && at.y < b.origin.y + b.size.height
            })
        }
    };
    display_uuid(*id?)
}

unsafe fn num(dict: CFDictionaryRef, key: &str) -> Option<f64> {
    get(dict, key)?.downcast::<CFNumber>()?.to_f64()
}

fn windows_on(display: &CGRect) -> Vec<Window> {
    windows_where(|b| on_display(b, display))
}

/// On-screen app windows passing the filter, frontmost first.
fn windows_where(keep: impl Fn(&CGRect) -> bool) -> Vec<Window> {
    list_windows(ON_SCREEN_ONLY | EXCLUDE_DESKTOP, keep)
}

/// App windows on every Space, frontmost first. Includes hidden helper windows.
pub fn all_windows() -> Vec<Window> {
    list_windows(ALL_WINDOWS, |_| true)
}

fn list_windows(options: u32, keep: impl Fn(&CGRect) -> bool) -> Vec<Window> {
    let mut found = Vec::new();
    unsafe {
        let raw = CGWindowListCopyWindowInfo(options, 0);
        if raw.is_null() {
            return found;
        }
        let _owner = CFType::wrap_under_create_rule(raw as CFTypeRef);
        for i in 0..CFArrayGetCount(raw) {
            let w = CFArrayGetValueAtIndex(raw, i) as CFDictionaryRef;
            if num(w, "kCGWindowLayer") != Some(0.0) || num(w, "kCGWindowAlpha").unwrap_or(1.0) <= 0.0 {
                continue;
            }
            let Some(b) = get(w, "kCGWindowBounds") else { continue };
            let b = b.as_CFTypeRef() as CFDictionaryRef;
            let (Some(x), Some(y), Some(width), Some(height), Some(pid)) =
                (num(b, "X"), num(b, "Y"), num(b, "Width"), num(b, "Height"), num(w, "kCGWindowOwnerPID"))
            else {
                continue;
            };
            let bounds = CGRect::new(&CGPoint::new(x, y), &CGSize::new(width, height));
            if width < MIN_WINDOW_SIDE || height < MIN_WINDOW_SIDE || !keep(&bounds) {
                continue;
            }
            let owner = get(w, "kCGWindowOwnerName")
                .and_then(|v| v.downcast::<CFString>())
                .map(|s| s.to_string())
                .unwrap_or_default();
            let id = num(w, "kCGWindowNumber").unwrap_or(0.0) as u32;
            if pid as u32 == std::process::id() {
                continue;
            }
            let on_screen = get(w, "kCGWindowIsOnscreen").and_then(|v| v.downcast::<CFBoolean>()).is_some_and(bool::from);
            let title = get(w, "kCGWindowName").and_then(|v| v.downcast::<CFString>()).map(|s| s.to_string()).unwrap_or_default();
            found.push(Window { id, pid: pid as i32, owner, title, bounds, on_screen });
        }
    }
    found
}

pub(crate) unsafe fn ax_attr(el: AXUIElementRef, attr: &str) -> Option<CFType> {
    let mut out: CFTypeRef = null();
    let attr = CFString::new(attr);
    (AXUIElementCopyAttributeValue(el, attr.as_concrete_TypeRef(), &mut out) == 0 && !out.is_null())
        .then(|| CFType::wrap_under_create_rule(out))
}

unsafe fn ax_frame(el: AXUIElementRef) -> Option<CGRect> {
    let mut origin = CGPoint::new(0.0, 0.0);
    let mut size = CGSize::new(0.0, 0.0);
    let p = ax_attr(el, "AXPosition")?;
    let s = ax_attr(el, "AXSize")?;
    (AXValueGetValue(p.as_CFTypeRef(), AX_POINT, &mut origin as *mut _ as *mut c_void)
        && AXValueGetValue(s.as_CFTypeRef(), AX_SIZE, &mut size as *mut _ as *mut c_void))
    .then(|| CGRect::new(&origin, &size))
}

/// Raises the AX window matching these bounds and makes its app frontmost.
/// False when the app has no such window, e.g. an invisible overlay.
pub(crate) unsafe fn raise(w: &Window) -> bool {
    let app = AXUIElementCreateApplication(w.pid);
    if app.is_null() {
        return false;
    }
    let _app = CFType::wrap_under_create_rule(app as CFTypeRef);
    let Some(list) = ax_attr(app, "AXWindows") else { return false };
    let list = list.as_CFTypeRef() as CFArrayRef;
    for i in 0..CFArrayGetCount(list) {
        let el = CFArrayGetValueAtIndex(list, i) as AXUIElementRef;
        if !ax_frame(el).is_some_and(|f| close_to(&f, &w.bounds)) {
            continue;
        }
        let yes = CFBoolean::true_value();
        AXUIElementPerformAction(el, CFString::new("AXRaise").as_concrete_TypeRef());
        AXUIElementSetAttributeValue(el, CFString::new("AXMain").as_concrete_TypeRef(), yes.as_CFTypeRef());
        AXUIElementSetAttributeValue(app, CFString::new("AXFrontmost").as_concrete_TypeRef(), yes.as_CFTypeRef());
        return true;
    }
    false
}

unsafe fn is_frontmost(pid: i32) -> bool {
    let app = AXUIElementCreateApplication(pid);
    if app.is_null() {
        return false;
    }
    let _app = CFType::wrap_under_create_rule(app as CFTypeRef);
    ax_attr(app, "AXFrontmost")
        .and_then(|v| v.downcast::<CFBoolean>())
        .is_some_and(bool::from)
}

pub(crate) unsafe fn wait_frontmost(pid: i32) -> bool {
    for _ in 0..20 {
        if is_frontmost(pid) {
            return true;
        }
        sleep(Duration::from_millis(50));
    }
    false
}

/// The focused window, with a point on its title bar that is safe to drag from.
pub struct Grabbable {
    pub id: u32,
    pub pid: i32,
    pub owner: String,
    pub frame: CGRect,
    pub grab: CGPoint,
}

/// Dragging starts above the zoom button: further right, browsers put tabs in the title bar.
pub fn focused_window() -> Result<Grabbable, String> {
    let windows = windows_where(|_| true);
    let w = windows.iter().find(|w| unsafe { is_frontmost(w.pid) }).ok_or("no focused window")?;
    unsafe {
        let app = AXUIElementCreateApplication(w.pid);
        let _app = CFType::wrap_under_create_rule(app as CFTypeRef);
        let list = ax_attr(app, "AXWindows").ok_or_else(|| format!("{} exposes no windows", w.owner))?;
        let list = list.as_CFTypeRef() as CFArrayRef;
        for i in 0..CFArrayGetCount(list) {
            let el = CFArrayGetValueAtIndex(list, i) as AXUIElementRef;
            let Some(frame) = ax_frame(el).filter(|f| close_to(f, &w.bounds)) else { continue };
            let x = ax_attr(el, "AXZoomButton")
                .and_then(|b| ax_frame(b.as_CFTypeRef() as AXUIElementRef))
                .map_or(frame.origin.x + FALLBACK_GRAB_X, |b| b.origin.x + b.size.width / 2.0);
            let grab = CGPoint::new(x, frame.origin.y + GRAB_Y);
            return Ok(Grabbable { id: w.id, pid: w.pid, owner: w.owner.clone(), frame, grab });
        }
    }
    Err(format!("cannot find the focused window of {}", w.owner))
}

/// Sets a window's position and size. Position goes twice: a window growing near a screen
/// edge gets pushed back by macOS, and only the second set lands it.
pub fn set_frame(w: &Window, frame: &CGRect) -> Result<(), String> {
    unsafe {
        let app = AXUIElementCreateApplication(w.pid);
        let _app = CFType::wrap_under_create_rule(app as CFTypeRef);
        let list = ax_attr(app, "AXWindows").ok_or_else(|| format!("{} exposes no windows", w.owner))?;
        let list = list.as_CFTypeRef() as CFArrayRef;
        for i in 0..CFArrayGetCount(list) {
            let el = CFArrayGetValueAtIndex(list, i) as AXUIElementRef;
            if !ax_frame(el).is_some_and(|f| close_to(&f, &w.bounds)) {
                continue;
            }
            let position = CFType::wrap_under_create_rule(AXValueCreate(AX_POINT, &frame.origin as *const _ as *const c_void));
            let size = CFType::wrap_under_create_rule(AXValueCreate(AX_SIZE, &frame.size as *const _ as *const c_void));
            let (p, s) = (CFString::new("AXPosition"), CFString::new("AXSize"));
            AXUIElementSetAttributeValue(el, p.as_concrete_TypeRef(), position.as_CFTypeRef());
            AXUIElementSetAttributeValue(el, s.as_concrete_TypeRef(), size.as_CFTypeRef());
            AXUIElementSetAttributeValue(el, p.as_concrete_TypeRef(), position.as_CFTypeRef());
            return Ok(());
        }
    }
    Err(format!("cannot find the window of {} to resize", w.owner))
}

/// Moving a window onto another display by position needs no drag, and lands it on
/// whichever Space that display is showing.
pub fn move_window_to(g: &Grabbable, at: CGPoint) -> Result<(), String> {
    unsafe {
        let value = AXValueCreate(AX_POINT, &at as *const _ as *const c_void);
        let value = CFType::wrap_under_create_rule(value);
        let app = AXUIElementCreateApplication(g.pid);
        let _app = CFType::wrap_under_create_rule(app as CFTypeRef);
        let list = ax_attr(app, "AXWindows").ok_or_else(|| format!("{} exposes no windows", g.owner))?;
        let list = list.as_CFTypeRef() as CFArrayRef;
        for i in 0..CFArrayGetCount(list) {
            let el = CFArrayGetValueAtIndex(list, i) as AXUIElementRef;
            if ax_frame(el).is_some_and(|f| close_to(&f, &g.frame)) {
                let attr = CFString::new("AXPosition");
                if AXUIElementSetAttributeValue(el, attr.as_concrete_TypeRef(), value.as_CFTypeRef()) != 0 {
                    return Err(format!("{} refused to move", g.owner));
                }
                return Ok(());
            }
        }
    }
    Err(format!("lost the focused window of {}", g.owner))
}

/// Gives focus to the display's frontmost window. None means the display has no window, and
/// only the cursor moved: clicking the wallpaper would activate Finder, which can pull
/// another display's Space along.
/// A real click, which is what moves macOS's active display.
pub fn click_at(at: CGPoint) -> Result<(), String> {
    for kind in [CGEventType::LeftMouseDown, CGEventType::LeftMouseUp] {
        let source = CGEventSource::new(CGEventSourceStateID::HIDSystemState).map_err(|_| "no event source")?;
        CGEvent::new_mouse_event(source, kind, at, CGMouseButton::Left).map_err(|_| "no mouse event")?.post(CGEventTapLocation::HID);
    }
    Ok(())
}

/// Asks macOS to show its Accessibility prompt if this app has not been granted it yet.
pub fn request_accessibility() -> bool {
    unsafe {
        let options = CFDictionary::from_CFType_pairs(&[(
            CFString::wrap_under_get_rule(kAXTrustedCheckOptionPrompt),
            CFBoolean::true_value(),
        )]);
        AXIsProcessTrustedWithOptions(options.as_concrete_TypeRef())
    }
}

pub fn focus_display(uuid: &str) -> Result<Option<String>, String> {
    let bounds = display_bounds(uuid)?;
    let center = CGPoint::new(bounds.origin.x + bounds.size.width / 2.0, bounds.origin.y + bounds.size.height / 2.0);
    unsafe {
        CGWarpMouseCursorPosition(center);
        let windows = windows_on(&bounds);
        for w in &windows {
            if !raise(w) {
                continue;
            }
            if wait_frontmost(w.pid) {
                return Ok(Some(w.owner.clone()));
            }
            return Err(format!("raised {} but it did not become frontmost", w.owner));
        }
        if !windows.is_empty() {
            let owners: Vec<_> = windows.iter().map(|w| w.owner.as_str()).collect();
            return Err(format!("could not raise any window on the display: {owners:?}"));
        }
    }
    Ok(None)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rect(x: f64, y: f64, w: f64, h: f64) -> CGRect {
        CGRect::new(&CGPoint::new(x, y), &CGSize::new(w, h))
    }

    #[test]
    fn window_belongs_to_display_holding_its_center() {
        let left = rect(0.0, 0.0, 1000.0, 1000.0);
        let right = rect(1000.0, 0.0, 1000.0, 1000.0);
        let straddling = rect(600.0, 0.0, 1000.0, 500.0);
        assert!(!on_display(&straddling, &left));
        assert!(on_display(&straddling, &right));
    }
}
