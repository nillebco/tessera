//! Starting at login, through the macOS login items list, so it also shows in System
//! Settings. macOS holds the state, and it only applies to the signed app bundle.
use objc2_service_management::{SMAppService, SMAppServiceStatus};

pub fn enabled() -> bool {
    unsafe { SMAppService::mainAppService().status() == SMAppServiceStatus::Enabled }
}

pub fn set(on: bool) -> Result<(), String> {
    let service = unsafe { SMAppService::mainAppService() };
    let done = unsafe {
        if on {
            service.registerAndReturnError()
        } else {
            service.unregisterAndReturnError()
        }
    };
    done.map_err(|e| format!("cannot change start at login: {}", e.localizedDescription()))
}

pub fn command(args: &[String]) -> Result<(), String> {
    match args {
        [] => {}
        [a] if a == "status" => {}
        [a] if a == "on" => set(true)?,
        [a] if a == "off" => set(false)?,
        _ => return Err("usage: tessera login on|off|status".into()),
    }
    println!("start at login: {}", if enabled() { "on" } else { "off" });
    Ok(())
}
