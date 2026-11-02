//! tessera: list macOS Mission Control Spaces and switch between them, across displays.
mod add_space;
mod focus;
mod keys;
mod layout;
mod login;
mod overlay;
mod resident;
mod send;
mod spaces;
mod switch;

use std::process::ExitCode;

fn list() -> Result<(), String> {
    let focused = focus::focused_display();
    let config = keys::Config::load()?;
    for d in spaces::read_displays()? {
        let has_focus = focused.as_deref().is_some_and(|f| f.eq_ignore_ascii_case(&d.id));
        println!("{}{}", focus::display_label(&d.id), if has_focus { "  <- focus" } else { "" });
        for (s, label) in d.spaces.iter().zip(config.labels_of(&d)) {
            let mark = if s.id == d.current { "*" } else { " " };
            let key = label.unwrap_or_else(|| "-".into());
            match s.desktop {
                Some(n) => println!("  {mark} {key:<3} desktop {n:<2}  space {}", s.id),
                None => println!("  {mark} {key:<3} fullscreen  space {}", s.id),
            }
        }
    }
    Ok(())
}

/// Launched from Tessera.app, where macOS passes no arguments.
fn in_app_bundle() -> bool {
    std::env::current_exe().is_ok_and(|e| e.to_string_lossy().contains(".app/Contents/MacOS/"))
}

fn run(args: &[String]) -> Result<(), String> {
    match args {
        [] if in_app_bundle() => resident::run(),
        [cmd] if cmd == "list" => list(),
        [cmd] if cmd == "run" => resident::run(),
        [cmd] if cmd == "add" => add_space::add_space(),
        [cmd, key] if cmd == "switch" => switch::switch_to(keys::resolve(key)?).map(|_| ()),
        [cmd, key] if cmd == "send" => send::send_to(keys::resolve(key)?, None),
        [cmd, key, flag, owner] if cmd == "send" && flag == "--expect" => send::send_to(keys::resolve(key)?, Some(owner)),
        [cmd, rest @ ..] if cmd == "layout" => layout::command(rest),
        [cmd, rest @ ..] if cmd == "login" => login::command(rest),
        _ => Err("usage: tessera list | switch <key> | send <key> | add | run | layout save|restore|list | login on|off|status".into()),
    }
}

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    match run(&args) {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("tessera: {e}");
            ExitCode::FAILURE
        }
    }
}
