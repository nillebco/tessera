//! Reads Spaces through the private SkyLight API (no SIP change or permission needed).
use core_foundation::array::{CFArray, CFArrayGetCount, CFArrayGetValueAtIndex, CFArrayRef};
use core_foundation::base::{CFType, TCFType};
use core_foundation::dictionary::{CFDictionaryGetValueIfPresent, CFDictionaryRef};
use core_foundation::number::CFNumber;
use core_foundation::string::CFString;
use std::ffi::c_void;
use std::ptr::null;

extern "C" {
    fn SLSMainConnectionID() -> i32;
    fn SLSCopyManagedDisplaySpaces(cid: i32) -> CFArrayRef;
    fn SLSCopySpacesForWindows(cid: i32, mask: i32, windows: CFArrayRef) -> CFArrayRef;
}

const TYPE_DESKTOP: i64 = 0;
const ALL_SPACES_MASK: i32 = 7;

#[derive(Debug, Clone, PartialEq)]
pub struct Space {
    pub id: i64,
    pub kind: i64,
    /// Mission Control desktop number; fullscreen Spaces have none.
    pub desktop: Option<u32>,
}

#[derive(Debug, Clone)]
pub struct Display {
    pub id: String,
    pub current: i64,
    pub spaces: Vec<Space>,
}

/// Numbers desktops consecutively across displays, skipping fullscreen Spaces.
pub fn number_desktops(displays: &mut [Display]) {
    let mut n = 0;
    for s in displays.iter_mut().flat_map(|d| d.spaces.iter_mut()) {
        s.desktop = (s.kind == TYPE_DESKTOP).then(|| {
            n += 1;
            n
        });
    }
}

pub(crate) unsafe fn get(dict: CFDictionaryRef, key: &str) -> Option<CFType> {
    let key = CFString::new(key);
    let mut value: *const c_void = null();
    let found = CFDictionaryGetValueIfPresent(dict, key.as_concrete_TypeRef() as *const c_void, &mut value);
    (found != 0).then(|| CFType::wrap_under_get_rule(value as _))
}

unsafe fn get_i64(dict: CFDictionaryRef, key: &str) -> Option<i64> {
    get(dict, key)?.downcast::<CFNumber>()?.to_i64()
}

/// The Spaces a window is on, whether or not they are showing.
pub fn spaces_of_window(window: u32) -> Vec<i64> {
    let ids = CFArray::from_CFTypes(&[CFNumber::from(window as i64)]);
    let mut found = Vec::new();
    unsafe {
        let raw = SLSCopySpacesForWindows(SLSMainConnectionID(), ALL_SPACES_MASK, ids.as_concrete_TypeRef());
        if raw.is_null() {
            return found;
        }
        let _owner = CFType::wrap_under_create_rule(raw as _);
        for i in 0..CFArrayGetCount(raw) {
            let n = CFType::wrap_under_get_rule(CFArrayGetValueAtIndex(raw, i) as _);
            found.extend(n.downcast::<CFNumber>().and_then(|n| n.to_i64()));
        }
    }
    found
}

pub fn read_displays() -> Result<Vec<Display>, String> {
    let mut displays = Vec::new();
    unsafe {
        let raw = SLSCopyManagedDisplaySpaces(SLSMainConnectionID());
        if raw.is_null() {
            return Err("SLSCopyManagedDisplaySpaces returned nothing".into());
        }
        let owner = CFType::wrap_under_create_rule(raw as _);
        for i in 0..CFArrayGetCount(raw) {
            let d = CFArrayGetValueAtIndex(raw, i) as CFDictionaryRef;
            let id = get(d, "Display Identifier")
                .and_then(|v| v.downcast::<CFString>())
                .map(|s| s.to_string())
                .unwrap_or_default();
            let current = get(d, "Current Space")
                .and_then(|c| get_i64(c.as_CFTypeRef() as CFDictionaryRef, "ManagedSpaceID"))
                .unwrap_or(-1);
            let mut spaces = Vec::new();
            if let Some(list) = get(d, "Spaces") {
                let list = list.as_CFTypeRef() as CFArrayRef;
                for j in 0..CFArrayGetCount(list) {
                    let s = CFArrayGetValueAtIndex(list, j) as CFDictionaryRef;
                    spaces.push(Space {
                        id: get_i64(s, "ManagedSpaceID").unwrap_or(-1),
                        kind: get_i64(s, "type").unwrap_or(-1),
                        desktop: None,
                    });
                }
            }
            displays.push(Display { id, current, spaces });
        }
        drop(owner);
    }
    number_desktops(&mut displays);
    Ok(displays)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn space(id: i64, kind: i64) -> Space {
        Space { id, kind, desktop: None }
    }

    #[test]
    fn numbering_spans_displays_and_skips_fullscreen() {
        let mut d = vec![
            Display { id: "a".into(), current: 1, spaces: vec![space(1, 0), space(2, 4), space(3, 0)] },
            Display { id: "b".into(), current: 4, spaces: vec![space(4, 0)] },
        ];
        number_desktops(&mut d);
        let got: Vec<_> = d.iter().flat_map(|d| d.spaces.iter().map(|s| s.desktop)).collect();
        assert_eq!(got, [Some(1), None, Some(2), Some(3)]);
    }
}
