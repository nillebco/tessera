//! The menu bar process: Ctrl+Alt+Space shows the overlay, a Space's key switches, Esc closes.
//! Ctrl+Alt+key switches directly. Shift+Ctrl+Alt+key sends the focused window to that
//! Space. Ctrl+Alt+= adds a Space.
//! Plain keys and Esc are only grabbed while the overlay shows, so they keep working elsewhere.
use crate::keys::{resolve, Config};
use crate::{add_space, focus, login, overlay, send, spaces, switch};
use global_hotkey::hotkey::{Code, HotKey, Modifiers};
use global_hotkey::{GlobalHotKeyEvent, GlobalHotKeyManager, HotKeyState};
use objc2::rc::Retained;
use objc2::MainThreadMarker;
use objc2_app_kit::{NSPanel, NSWindow};
use std::sync::mpsc;
use std::time::{Duration, Instant};
use tao::event::{Event, StartCause};
use tao::event_loop::{ControlFlow, EventLoopBuilder};
use tao::platform::macos::{ActivationPolicy, EventLoopExtMacOS};
use tray_icon::menu::{CheckMenuItem, Menu, MenuEvent, MenuItem};
use tray_icon::{TrayIcon, TrayIconBuilder};

const OVERLAY_TIMEOUT: Duration = Duration::from_secs(5);
const TITLE_REFRESH: Duration = Duration::from_secs(1);
const TICK: Duration = Duration::from_millis(30);
const HOLDER_SETTLE: Duration = Duration::from_millis(150);

fn key_code(key: char) -> Option<Code> {
    Some(match key {
        '0' => Code::Digit0, '1' => Code::Digit1, '2' => Code::Digit2, '3' => Code::Digit3, '4' => Code::Digit4,
        '5' => Code::Digit5, '6' => Code::Digit6, '7' => Code::Digit7, '8' => Code::Digit8, '9' => Code::Digit9,
        'A' => Code::KeyA, 'B' => Code::KeyB, 'C' => Code::KeyC, 'D' => Code::KeyD, 'E' => Code::KeyE,
        'F' => Code::KeyF, 'G' => Code::KeyG, 'H' => Code::KeyH, 'I' => Code::KeyI, 'J' => Code::KeyJ,
        'K' => Code::KeyK, 'L' => Code::KeyL, 'M' => Code::KeyM, 'N' => Code::KeyN, 'O' => Code::KeyO,
        'P' => Code::KeyP, 'Q' => Code::KeyQ, 'R' => Code::KeyR, 'S' => Code::KeyS, 'T' => Code::KeyT,
        'U' => Code::KeyU, 'V' => Code::KeyV, 'W' => Code::KeyW, 'X' => Code::KeyX, 'Y' => Code::KeyY,
        'Z' => Code::KeyZ,
        _ => return None,
    })
}

fn bindings(modifiers: Option<Modifiers>) -> Vec<(HotKey, char)> {
    let keys = Config::load().map(|c| c.all_keys()).unwrap_or_else(|e| {
        eprintln!("tessera: {e}");
        Config::default().all_keys()
    });
    keys.into_iter()
        .filter_map(|c| key_code(c).map(|code| (HotKey::new(modifiers, code), c)))
        .collect()
}

struct Overlay {
    panels: Vec<Retained<NSPanel>>,
    shown_at: Instant,
    keys: Vec<(HotKey, Option<char>)>,
}

fn hide(overlay: &mut Option<Overlay>, manager: &GlobalHotKeyManager) {
    if let Some(o) = overlay.take() {
        for p in &o.panels {
            p.orderOut(None);
        }
        for (k, _) in &o.keys {
            let _ = manager.unregister(*k);
        }
    }
}

fn show(overlay: &mut Option<Overlay>, manager: &GlobalHotKeyManager, mtm: MainThreadMarker) {
    let panels = match overlay::show(mtm) {
        Ok(p) => p,
        Err(e) => return eprintln!("tessera: {e}"),
    };
    let mut keys: Vec<(HotKey, Option<char>)> = vec![(HotKey::new(None, Code::Escape), None)];
    keys.extend(bindings(None).into_iter().map(|(k, c)| (k, Some(c))));
    for (k, _) in &keys {
        if let Err(e) = manager.register(*k) {
            eprintln!("tessera: cannot grab key: {e}");
        }
    }
    *overlay = Some(Overlay { panels, shown_at: Instant::now(), keys });
}

/// Switches off the main thread, because it waits for the animation. An empty display comes
/// back on the channel, since only the main thread can open the window that holds its focus.
fn spawn_switch(key: String, empty: mpsc::Sender<String>) {
    std::thread::spawn(move || match resolve(&key).and_then(switch::switch_to) {
        Ok(Some(display)) => {
            let _ = empty.send(display);
        }
        Ok(None) => {}
        Err(e) => eprintln!("tessera: {e}"),
    });
}

/// The menu bar shows the focused display's current key.
fn current_title() -> Option<String> {
    let focused = focus::focused_display()?;
    let config = Config::load().ok()?;
    let displays = spaces::read_displays().ok()?;
    let d = displays.iter().find(|d| d.id.eq_ignore_ascii_case(&focused))?;
    let i = d.spaces.iter().position(|s| s.id == d.current)?;
    Some(config.labels_of(d)[i].clone().unwrap_or_else(|| "FS".into()))
}

pub fn run() -> Result<(), String> {
    let mtm = MainThreadMarker::new().ok_or("must run on the main thread")?;
    if !focus::request_accessibility() {
        eprintln!("tessera: waiting for Accessibility permission");
    }
    let mut event_loop = EventLoopBuilder::new().build();
    event_loop.set_activation_policy(ActivationPolicy::Accessory);

    let manager = GlobalHotKeyManager::new().map_err(|e| e.to_string())?;
    let trigger = HotKey::new(Some(Modifiers::CONTROL | Modifiers::ALT), Code::Space);
    manager.register(trigger).map_err(|e| format!("cannot register Ctrl+Alt+Space: {e}"))?;

    let add_key = HotKey::new(Some(Modifiers::CONTROL | Modifiers::ALT), Code::Equal);
    manager.register(add_key).map_err(|e| format!("cannot register Ctrl+Alt+=: {e}"))?;
    let switch_keys = bindings(Some(Modifiers::CONTROL | Modifiers::ALT));
    for (k, c) in &switch_keys {
        if let Err(e) = manager.register(*k) {
            eprintln!("tessera: cannot register switch to {c}: {e}");
        }
    }
    let send_keys = bindings(Some(Modifiers::SHIFT | Modifiers::CONTROL | Modifiers::ALT));
    for (k, c) in &send_keys {
        if let Err(e) = manager.register(*k) {
            eprintln!("tessera: cannot register send to {c}: {e}");
        }
    }

    let show_item = MenuItem::new("Show Spaces (Ctrl+Alt+Space)", true, None);
    let login_item = CheckMenuItem::new("Start at Login", true, login::enabled(), None);
    let quit_item = MenuItem::new("Quit tessera", true, None);
    let menu = Menu::new();
    menu.append(&show_item).map_err(|e| e.to_string())?;
    menu.append(&login_item).map_err(|e| e.to_string())?;
    menu.append(&quit_item).map_err(|e| e.to_string())?;

    // Asking apps who is frontmost can block on a hung app, so it stays off the main thread.
    let (title_tx, title_rx) = mpsc::channel();
    std::thread::spawn(move || loop {
        if let Some(t) = current_title() {
            if title_tx.send(t).is_err() {
                return;
            }
        }
        std::thread::sleep(TITLE_REFRESH);
    });

    let (empty_tx, empty_rx) = mpsc::channel::<String>();
    let mut holder: Option<Retained<NSWindow>> = None;
    let mut tray: Option<TrayIcon> = None;
    let mut overlay: Option<Overlay> = None;
    let mut menu = Some(menu);

    event_loop.run(move |event, _, flow| {
        *flow = ControlFlow::WaitUntil(Instant::now() + TICK);

        if let Event::NewEvents(StartCause::Init) = event {
            let built = TrayIconBuilder::new()
                .with_menu(Box::new(menu.take().expect("menu is built once")))
                .with_title("T")
                .build();
            match built {
                Ok(t) => tray = Some(t),
                Err(e) => eprintln!("tessera: no menu bar item: {e}"),
            }
        }

        while let Ok(display) = empty_rx.try_recv() {
            match overlay::hold_focus(&display, mtm) {
                Ok(window) => {
                    let at = overlay::window_center(&window);
                    holder = Some(window);
                    std::thread::spawn(move || {
                        std::thread::sleep(HOLDER_SETTLE);
                        if let Err(e) = focus::click_at(at) {
                            eprintln!("tessera: {e}");
                        }
                    });
                }
                Err(e) => eprintln!("tessera: {e}"),
            }
        }

        while let Ok(title) = title_rx.try_recv() {
            if let Some(t) = &tray {
                t.set_title(Some(title));
            }
        }

        while let Ok(e) = MenuEvent::receiver().try_recv() {
            if e.id == *login_item.id() {
                if let Err(e) = login::set(login_item.is_checked()) {
                    eprintln!("tessera: {e}");
                }
                // A click flips the checkbox even when macOS refused, so show the real state.
                login_item.set_checked(login::enabled());
            } else if e.id == *quit_item.id() {
                hide(&mut overlay, &manager);
                *flow = ControlFlow::Exit;
            } else if e.id == *show_item.id() && overlay.is_none() {
                show(&mut overlay, &manager, mtm);
            }
        }

        while let Ok(e) = GlobalHotKeyEvent::receiver().try_recv() {
            if e.state != HotKeyState::Pressed {
                continue;
            }
            if e.id == trigger.id() {
                if overlay.is_some() {
                    hide(&mut overlay, &manager);
                } else {
                    show(&mut overlay, &manager, mtm);
                }
                continue;
            }
            if e.id == add_key.id() {
                std::thread::spawn(|| {
                    if let Err(e) = add_space::add_space() {
                        eprintln!("tessera: {e}");
                    }
                });
                continue;
            }
            if let Some((_, c)) = switch_keys.iter().find(|(k, _)| k.id() == e.id) {
                if let Some(w) = holder.take() {
                    w.orderOut(None);
                }
                spawn_switch(c.to_string(), empty_tx.clone());
                continue;
            }
            if let Some((_, c)) = send_keys.iter().find(|(k, _)| k.id() == e.id) {
                let key = c.to_string();
                std::thread::spawn(move || {
                    if let Err(e) = resolve(&key).and_then(|n| send::send_to(n, None)) {
                        eprintln!("tessera: {e}");
                    }
                });
                continue;
            }
            let pressed = overlay.as_ref().and_then(|o| o.keys.iter().find(|(k, _)| k.id() == e.id).map(|(_, n)| *n));
            if let Some(target) = pressed {
                hide(&mut overlay, &manager);
                if let Some(c) = target {
                    if let Some(w) = holder.take() {
                        w.orderOut(None);
                    }
                    spawn_switch(c.to_string(), empty_tx.clone());
                }
            }
        }

        if overlay.as_ref().is_some_and(|o| o.shown_at.elapsed() > OVERLAY_TIMEOUT) {
            hide(&mut overlay, &manager);
        }
    })
}
