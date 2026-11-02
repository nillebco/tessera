//! Saves where windows are and puts them back. A layout is a TOML file holding every window
//! of the focused Space, or with --all of every Space, and restoring works the same for both.
//!
//! Spaces are stored as a display name plus position on that display, so a layout survives
//! Space IDs and Mission Control numbers changing. Windows match by window ID, then by app:
//! window titles of hidden Spaces are unavailable without Screen Recording permission.
use crate::focus::{all_windows, display_name, focused_display, focused_window, raise, set_frame, wait_frontmost, Window};
use crate::send::send_to;
use crate::spaces::{read_displays, spaces_of_window, Display};
use crate::switch::switch_to;
use core_graphics::geometry::{CGPoint, CGRect, CGSize};
use serde::{Deserialize, Serialize};
use std::collections::HashSet;
use std::path::PathBuf;
use std::thread::sleep;
use std::time::Duration;

const SETTLE: Duration = Duration::from_millis(300);
const FRAME_TOLERANCE: f64 = 4.0;
const USAGE: &str = "usage: tessera layout save <name> [--all] [--only <app>] | restore <name> | list";

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SavedWindow {
    pub app: String,
    pub id: u32,
    pub display: String,
    /// Position among this display's desktops, from 0.
    pub space: usize,
    pub x: f64,
    pub y: f64,
    pub width: f64,
    pub height: f64,
}

#[derive(Debug, Default, Serialize, Deserialize)]
struct Layout {
    window: Vec<SavedWindow>,
}

fn dir() -> Result<PathBuf, String> {
    let home = std::env::var("HOME").map_err(|e| e.to_string())?;
    Ok(PathBuf::from(home).join(".config/tessera/layouts"))
}

fn path(name: &str) -> Result<PathBuf, String> {
    if name.is_empty() || name.contains(['/', '\\']) || name.starts_with('.') {
        return Err(format!("not a layout name: {name}"));
    }
    Ok(dir()?.join(format!("{name}.toml")))
}

fn desktop_position(d: &Display, space: i64) -> Option<usize> {
    d.spaces.iter().filter(|s| s.desktop.is_some()).position(|s| s.id == space)
}

/// Windows a person would count as open. Hidden helpers sit on a showing Space but off
/// screen; sticky windows are on several Spaces and have no single place to restore to.
fn session(displays: &[Display]) -> Vec<(Window, String, usize)> {
    let mut found = Vec::new();
    for w in all_windows() {
        let spaces = spaces_of_window(w.id);
        let [space] = spaces[..] else { continue };
        let Some(d) = displays.iter().find(|d| d.spaces.iter().any(|s| s.id == space)) else { continue };
        if d.current == space && !w.on_screen {
            continue;
        }
        let Some(position) = desktop_position(d, space) else { continue };
        found.push((w, display_name(&d.id), position));
    }
    found
}

/// The display name and position of the Space showing on the focused display.
fn focused_space(displays: &[Display]) -> Result<(String, usize), String> {
    let uuid = focused_display().ok_or("cannot tell which display has focus")?;
    let d = displays.iter().find(|d| d.id.eq_ignore_ascii_case(&uuid)).ok_or("focused display has no Spaces")?;
    let position = desktop_position(d, d.current).ok_or("cannot save a fullscreen Space")?;
    Ok((display_name(&d.id), position))
}

fn save(name: &str, all_spaces: bool, only_app: Option<&str>) -> Result<(), String> {
    let displays = read_displays()?;
    let scope = if all_spaces { None } else { Some(focused_space(&displays)?) };
    let window: Vec<SavedWindow> = session(&displays)
        .into_iter()
        .filter(|(_, display, space)| scope.as_ref().is_none_or(|(d, s)| d == display && s == space))
        .filter(|(w, _, _)| only_app.is_none_or(|app| w.owner == app))
        .map(|(w, display, space)| SavedWindow {
            app: w.owner,
            id: w.id,
            display,
            space,
            x: w.bounds.origin.x,
            y: w.bounds.origin.y,
            width: w.bounds.size.width,
            height: w.bounds.size.height,
        })
        .collect();
    if window.is_empty() {
        return Err("no windows to save".into());
    }
    let file = path(name)?;
    std::fs::create_dir_all(dir()?).map_err(|e| e.to_string())?;
    let text = toml::to_string(&Layout { window }).map_err(|e| e.to_string())?;
    std::fs::write(&file, &text).map_err(|e| format!("{}: {e}", file.display()))?;
    let saved: Layout = toml::from_str(&text).map_err(|e| e.to_string())?;
    println!("saved {} window(s) to {}", saved.window.len(), file.display());
    for w in &saved.window {
        println!("  {} on {} Space {}", w.app, w.display, w.space + 1);
    }
    Ok(())
}

/// Index into `live` for each saved window: same window ID first, then the same app's
/// windows in ID order, since IDs change when an app restarts.
fn match_windows(saved: &[SavedWindow], live: &[(u32, String)]) -> Vec<Option<usize>> {
    let mut claimed = HashSet::new();
    let mut result = vec![None; saved.len()];
    for (i, s) in saved.iter().enumerate() {
        if let Some(j) = live.iter().position(|(id, app)| *id == s.id && *app == s.app) {
            claimed.insert(j);
            result[i] = Some(j);
        }
    }
    for (i, s) in saved.iter().enumerate() {
        if result[i].is_some() {
            continue;
        }
        let mut same_app: Vec<usize> = (0..live.len()).filter(|j| live[*j].1 == s.app && !claimed.contains(j)).collect();
        same_app.sort_by_key(|j| live[*j].0);
        if let Some(j) = same_app.first() {
            claimed.insert(*j);
            result[i] = Some(*j);
        }
    }
    result
}

fn close(a: &CGRect, b: &CGRect) -> bool {
    [a.origin.x - b.origin.x, a.origin.y - b.origin.y, a.size.width - b.size.width, a.size.height - b.size.height]
        .iter()
        .all(|d| d.abs() <= FRAME_TOLERANCE)
}

fn window_by_id(id: u32) -> Option<Window> {
    all_windows().into_iter().find(|w| w.id == id)
}

fn desktop_of(displays: &[Display], space: i64) -> Option<u32> {
    displays.iter().flat_map(|d| &d.spaces).find(|s| s.id == space).and_then(|s| s.desktop)
}

fn restore_one(saved: &SavedWindow, id: u32) -> Result<(), String> {
    let displays = read_displays()?;
    let target_display = displays
        .iter()
        .find(|d| display_name(&d.id).eq_ignore_ascii_case(&saved.display))
        .ok_or_else(|| format!("display {} is not connected", saved.display))?;
    let target = target_display
        .spaces
        .iter()
        .filter(|s| s.desktop.is_some())
        .nth(saved.space)
        .ok_or_else(|| format!("{} no longer has a Space {}", saved.display, saved.space + 1))?;
    let frame = CGRect::new(&CGPoint::new(saved.x, saved.y), &CGSize::new(saved.width, saved.height));

    let source = *spaces_of_window(id).first().ok_or("window has no Space (minimized?)")?;
    let window = window_by_id(id).ok_or("window closed")?;
    if source == target.id && close(&window.bounds, &frame) {
        return Ok(());
    }
    // Other apps' windows can only be touched on a Space that is showing.
    if !displays.iter().any(|d| d.current == source) {
        switch_to(desktop_of(&displays, source).ok_or("window is on a fullscreen Space")?)?;
        sleep(SETTLE);
    }
    let window = window_by_id(id).ok_or("window closed")?;
    unsafe {
        if !raise(&window) || !wait_frontmost(window.pid) {
            return Err("could not focus the window".into());
        }
    }
    sleep(SETTLE);
    // send_to moves whatever has focus, so never let it act on the wrong window.
    let focused = focused_window()?;
    if focused.id != id {
        return Err(format!("{} took focus instead", focused.owner));
    }
    if source != target.id {
        send_to(target.desktop.ok_or("target is a fullscreen Space")?, Some(&saved.app))?;
        sleep(SETTLE);
    }
    set_frame(&window_by_id(id).ok_or("window closed")?, &frame)?;
    sleep(SETTLE);
    let now = window_by_id(id).ok_or("window closed")?;
    if !close(&now.bounds, &frame) {
        return Err(format!(
            "ended at {:.0},{:.0} {:.0}x{:.0}: the app may limit its size",
            now.bounds.origin.x, now.bounds.origin.y, now.bounds.size.width, now.bounds.size.height
        ));
    }
    Ok(())
}

fn restore(name: &str) -> Result<(), String> {
    let file = path(name)?;
    let text = std::fs::read_to_string(&file).map_err(|e| format!("{}: {e}", file.display()))?;
    let layout: Layout = toml::from_str(&text).map_err(|e| format!("{}: {e}", file.display()))?;

    let displays = read_displays()?;
    let live: Vec<(u32, String)> = session(&displays).into_iter().map(|(w, _, _)| (w.id, w.owner)).collect();
    let matches = match_windows(&layout.window, &live);

    let before: Vec<u32> = displays
        .iter()
        .filter_map(|d| d.spaces.iter().find(|s| s.id == d.current).and_then(|s| s.desktop))
        .collect();
    let start = focused_window().ok().map(|w| w.id);

    let mut failed = 0;
    // Back to front, so raising each window in turn rebuilds the saved stacking.
    for (saved, m) in layout.window.iter().zip(&matches).rev() {
        let outcome = match m {
            Some(j) => restore_one(saved, live[*j].0),
            None => Err("not open".to_string()),
        };
        match outcome {
            Ok(()) => println!("restored {}", saved.app),
            Err(e) => {
                failed += 1;
                println!("skipped {}: {e}", saved.app);
            }
        }
    }

    // Put back what each display was showing, ending where focus started.
    let current = read_displays()?;
    for desktop in before {
        if !current.iter().any(|d| d.spaces.iter().any(|s| s.id == d.current && s.desktop == Some(desktop))) {
            if let Err(e) = switch_to(desktop) {
                println!("could not return to desktop {desktop}: {e}");
            }
        }
    }
    if let Some(w) = start.and_then(window_by_id) {
        unsafe {
            raise(&w);
        }
    }
    if failed > 0 {
        return Err(format!("{failed} of {} window(s) not restored", layout.window.len()));
    }
    Ok(())
}

fn list() -> Result<(), String> {
    let Ok(entries) = std::fs::read_dir(dir()?) else { return Ok(()) };
    let mut names: Vec<String> = entries
        .flatten()
        .filter_map(|e| e.file_name().to_str()?.strip_suffix(".toml").map(str::to_string))
        .collect();
    names.sort();
    for n in names {
        println!("{n}");
    }
    Ok(())
}

pub fn command(args: &[String]) -> Result<(), String> {
    match args {
        [cmd] if cmd == "list" => list(),
        [cmd, name] if cmd == "restore" => restore(name),
        [cmd, name, flags @ ..] if cmd == "save" => {
            let mut all_spaces = false;
            let mut only_app = None;
            let mut rest = flags.iter();
            while let Some(flag) = rest.next() {
                match flag.as_str() {
                    "--all" => all_spaces = true,
                    "--only" => only_app = Some(rest.next().ok_or(USAGE)?.as_str()),
                    _ => return Err(USAGE.into()),
                }
            }
            save(name, all_spaces, only_app)
        }
        _ => Err(USAGE.into()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn saved(app: &str, id: u32) -> SavedWindow {
        SavedWindow { app: app.into(), id, display: "D".into(), space: 0, x: 0.0, y: 0.0, width: 1.0, height: 1.0 }
    }

    #[test]
    fn exact_ids_win_before_falling_back_to_app() {
        let s = [saved("Zen", 99), saved("Zen", 5)];
        let live = [(5, "Zen".to_string()), (7, "Zen".to_string())];
        assert_eq!(match_windows(&s, &live), [Some(1), Some(0)]);
    }

    #[test]
    fn id_reused_by_another_app_does_not_match() {
        assert_eq!(match_windows(&[saved("Zen", 5)], &[(5, "Ghostty".to_string())]), [None]);
    }

    #[test]
    fn closed_apps_and_extra_windows_stay_unmatched() {
        let s = [saved("Zen", 1), saved("Zen", 2)];
        assert_eq!(match_windows(&s, &[(8, "Zen".to_string())]), [Some(0), None]);
    }
}
