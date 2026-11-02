//! Numbered tiles on each display, one per Space. Purely visual: it never takes
//! focus or mouse events, and the resident process owns the keys while it shows.
use crate::focus::{display_bounds, display_label};
use crate::keys::Config;
use crate::spaces::read_displays;
use core_graphics::display::CGDisplay;
use core_graphics::geometry::CGPoint;
use objc2::rc::Retained;
use objc2::{MainThreadMarker, MainThreadOnly};
use objc2_app_kit::{
    NSApplication, NSBackingStoreType, NSBox, NSBoxType, NSColor, NSFont, NSPanel, NSTextAlignment, NSTextField, NSTitlePosition,
    NSView, NSWindow, NSWindowCollectionBehavior, NSWindowStyleMask,
};
use objc2_foundation::{NSPoint, NSRect, NSSize, NSString};

const TILE: f64 = 96.0;
const GAP: f64 = 12.0;
const PAD: f64 = 20.0;
const HEADER: f64 = 36.0;
const NUMBER_HEIGHT: f64 = 60.0;
const OVERLAY_LEVEL: isize = 1000;
const HOLDER_SIDE: f64 = 40.0;
const HOLDER_ALPHA: f64 = 0.06;

fn rect(x: f64, y: f64, w: f64, h: f64) -> NSRect {
    NSRect::new(NSPoint::new(x, y), NSSize::new(w, h))
}

fn add_box(parent: &NSView, frame: NSRect, fill: &NSColor, radius: f64, mtm: MainThreadMarker) {
    let b = NSBox::initWithFrame(NSBox::alloc(mtm), frame);
    b.setBoxType(NSBoxType::Custom);
    b.setTitlePosition(NSTitlePosition::NoTitle);
    b.setBorderWidth(0.0);
    b.setCornerRadius(radius);
    b.setFillColor(fill);
    parent.addSubview(&b);
}

fn add_label(parent: &NSView, text: &str, frame: NSRect, size: f64, color: &NSColor, mtm: MainThreadMarker) {
    let l = NSTextField::labelWithString(&NSString::from_str(text), mtm);
    l.setFont(Some(&NSFont::boldSystemFontOfSize(size)));
    l.setTextColor(Some(color));
    l.setAlignment(NSTextAlignment::Center);
    l.setFrame(frame);
    parent.addSubview(&l);
}

/// Shows one panel per display and returns them; order them out to hide.
pub fn show(mtm: MainThreadMarker) -> Result<Vec<Retained<NSPanel>>, String> {
    let primary_height = CGDisplay::main().bounds().size.height;
    let white = NSColor::whiteColor();
    let panel_fill = NSColor::colorWithSRGBRed_green_blue_alpha(0.08, 0.08, 0.1, 0.92);
    let tile_fill = NSColor::colorWithSRGBRed_green_blue_alpha(0.22, 0.22, 0.26, 1.0);
    let current_fill = NSColor::colorWithSRGBRed_green_blue_alpha(0.16, 0.42, 0.9, 1.0);

    let config = Config::load()?;
    let mut panels = Vec::new();
    for d in read_displays()? {
        let screen = display_bounds(&d.id)?;
        let count = d.spaces.len() as f64;
        let width = (PAD * 2.0 + count * TILE + (count - 1.0).max(0.0) * GAP).max(320.0);
        let height = PAD * 2.0 + HEADER + TILE;
        // CoreGraphics measures from the top-left of the main display, AppKit from its bottom-left.
        let x = screen.origin.x + (screen.size.width - width) / 2.0;
        let y = primary_height - screen.origin.y - screen.size.height + (screen.size.height - height) / 2.0;

        let panel = NSPanel::initWithContentRect_styleMask_backing_defer(
            NSPanel::alloc(mtm),
            rect(x, y, width, height),
            NSWindowStyleMask::Borderless | NSWindowStyleMask::NonactivatingPanel,
            NSBackingStoreType::Buffered,
            false,
        );
        unsafe { panel.setReleasedWhenClosed(false) };
        panel.setLevel(OVERLAY_LEVEL);
        panel.setOpaque(false);
        panel.setBackgroundColor(Some(&NSColor::clearColor()));
        panel.setIgnoresMouseEvents(true);
        panel.setCollectionBehavior(
            NSWindowCollectionBehavior::CanJoinAllSpaces
                | NSWindowCollectionBehavior::Stationary
                | NSWindowCollectionBehavior::FullScreenAuxiliary,
        );

        let content = panel.contentView().ok_or("panel has no content view")?;
        add_box(&content, rect(0.0, 0.0, width, height), &panel_fill, 16.0, mtm);
        add_label(&content, &display_label(&d.id), rect(PAD, PAD + TILE + 6.0, width - PAD * 2.0, 24.0), 16.0, &white, mtm);

        let row = count * TILE + (count - 1.0).max(0.0) * GAP;
        let mut tile_x = (width - row) / 2.0;
        for (s, label) in d.spaces.iter().zip(config.labels_of(&d)) {
            let fill = if s.id == d.current { &current_fill } else { &tile_fill };
            add_box(&content, rect(tile_x, PAD, TILE, TILE), fill, 12.0, mtm);
            let text = label.unwrap_or_else(|| if s.desktop.is_none() { "FS".into() } else { "·".into() });
            add_label(&content, &text, rect(tile_x, PAD + (TILE - NUMBER_HEIGHT) / 2.0, TILE, NUMBER_HEIGHT), 44.0, &white, mtm);
            tile_x += TILE + GAP;
        }
        panel.orderFrontRegardless();
        panels.push(panel);
    }
    Ok(panels)
}

/// A near-invisible window on an empty display, for other apps to open there. Taking focus
/// is not enough: macOS only moves its active display on a click, so the window must catch
/// one. Below about 5% opacity clicks pass through to the wallpaper, which activates Finder. Only a titled window can become key, and it must land on the Space
/// that is showing right now.
/// macOS only lets this app activate when it runs from its bundle, not as a bare binary.
pub fn hold_focus(uuid: &str, mtm: MainThreadMarker) -> Result<Retained<NSWindow>, String> {
    let primary_height = CGDisplay::main().bounds().size.height;
    let screen = display_bounds(uuid)?;
    let x = screen.origin.x + (screen.size.width - HOLDER_SIDE) / 2.0;
    let y = primary_height - screen.origin.y - screen.size.height + (screen.size.height - HOLDER_SIDE) / 2.0;
    let window = unsafe {
        NSWindow::initWithContentRect_styleMask_backing_defer(
            NSWindow::alloc(mtm),
            rect(x, y, HOLDER_SIDE, HOLDER_SIDE),
            NSWindowStyleMask::Titled,
            NSBackingStoreType::Buffered,
            false,
        )
    };
    unsafe { window.setReleasedWhenClosed(false) };
    window.setAlphaValue(HOLDER_ALPHA);
    window.setCollectionBehavior(NSWindowCollectionBehavior::MoveToActiveSpace | NSWindowCollectionBehavior::Transient);
    let app = NSApplication::sharedApplication(mtm);
    window.setFrameOrigin(NSPoint::new(x, y));
    window.makeKeyAndOrderFront(None);
    #[allow(deprecated)]
    app.activateIgnoringOtherApps(true);
    Ok(window)
}

/// Where to click a window, in CoreGraphics coordinates. macOS may place it elsewhere than
/// asked, and a click that misses it lands on the wallpaper.
pub fn window_center(window: &NSWindow) -> CGPoint {
    let primary_height = CGDisplay::main().bounds().size.height;
    let f = window.frame();
    CGPoint::new(f.origin.x + f.size.width / 2.0, primary_height - f.origin.y - f.size.height / 2.0)
}
