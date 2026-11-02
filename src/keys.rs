//! Per-display keys from ~/.config/tessera/config.toml: each Space on a display takes the
//! next key. Displays not listed keep their Mission Control desktop number.
use crate::focus::display_name;
use crate::spaces::{read_displays, Display};
use serde::Deserialize;

#[derive(Debug, Default, Deserialize)]
pub struct Config {
    #[serde(default)]
    display: Vec<DisplayKeys>,
}

#[derive(Debug, Deserialize)]
struct DisplayKeys {
    name: String,
    keys: String,
}

impl Config {
    pub fn load() -> Result<Config, String> {
        let home = std::env::var("HOME").map_err(|e| e.to_string())?;
        let path = format!("{home}/.config/tessera/config.toml");
        match std::fs::read_to_string(&path) {
            Ok(text) => toml::from_str(&text).map_err(|e| format!("{path}: {e}")),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(Config::default()),
            Err(e) => Err(format!("{path}: {e}")),
        }
    }

    /// Every configured key, or digits when nothing is configured.
    pub fn all_keys(&self) -> Vec<char> {
        let mut keys: Vec<char> = self.display.iter().flat_map(|d| d.keys.chars()).map(|c| c.to_ascii_uppercase()).collect();
        if keys.is_empty() {
            keys = "1234567890".chars().collect();
        }
        keys.sort_unstable();
        keys.dedup();
        keys
    }

    fn keys_for(&self, display: &str) -> Option<&str> {
        self.display.iter().find(|d| d.name.eq_ignore_ascii_case(display)).map(|d| d.keys.as_str())
    }

    /// The key of each Space on a display, in order. Fullscreen Spaces and Spaces past the
    /// end of the key list have none, unless the display is unconfigured.
    pub fn labels(&self, display_name: &str, desktops: &[Option<u32>]) -> Vec<Option<String>> {
        match self.keys_for(display_name) {
            None => desktops.iter().map(|d| d.map(|n| n.to_string())).collect(),
            Some(keys) => {
                let mut keys = keys.chars();
                desktops
                    .iter()
                    .map(|d| d.and_then(|_| keys.next()).map(|c| c.to_ascii_uppercase().to_string()))
                    .collect()
            }
        }
    }

    pub fn labels_of(&self, d: &Display) -> Vec<Option<String>> {
        let desktops: Vec<_> = d.spaces.iter().map(|s| s.desktop).collect();
        self.labels(&display_name(&d.id), &desktops)
    }
}

/// Finds the Mission Control desktop number a key currently stands for.
pub fn resolve(key: &str) -> Result<u32, String> {
    let config = Config::load()?;
    for d in read_displays()? {
        for (space, label) in d.spaces.iter().zip(config.labels_of(&d)) {
            if label.is_some_and(|l| l.eq_ignore_ascii_case(key)) {
                return space.desktop.ok_or_else(|| format!("{key} is a fullscreen Space"));
            }
        }
    }
    Err(format!("no Space on key {key}"))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn config() -> Config {
        toml::from_str("[[display]]\nname = \"Color LCD\"\nkeys = \"12\"\n[[display]]\nname = \"PA32QCV\"\nkeys = \"ab\"\n").unwrap()
    }

    #[test]
    fn keys_restart_on_each_display_and_skip_fullscreen() {
        let c = config();
        assert_eq!(c.labels("pa32qcv", &[Some(1), None, Some(2)]), [Some("A".to_string()), None, Some("B".to_string())]);
        assert_eq!(c.labels("Color LCD", &[Some(3)]), [Some("1".to_string())]);
    }

    #[test]
    fn spaces_past_the_key_list_have_no_key() {
        assert_eq!(config().labels("Color LCD", &[Some(1), Some(2), Some(3)]).last().unwrap(), &None);
    }

    #[test]
    fn unconfigured_display_keeps_desktop_numbers() {
        assert_eq!(config().labels("Other", &[Some(4), None]), [Some("4".to_string()), None]);
    }

    #[test]
    fn all_keys_are_uppercase_and_unique() {
        assert_eq!(config().all_keys(), ['1', '2', 'A', 'B']);
        assert_eq!(Config::default().all_keys().len(), 10);
    }
}
