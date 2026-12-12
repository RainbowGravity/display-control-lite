//! Persistent app settings in %APPDATA%\DisplayControlLite\config.json.

use std::collections::BTreeMap;
use std::path::PathBuf;

use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct Config {
    /// Language code or "auto".
    pub language: String,
    /// 0 = system, 1 = light, 2 = dark
    pub theme: i32,
    pub start_minimized: bool,
    /// Action id for the monitor's G (macro) key; "" = do nothing.
    pub gkey: String,
    /// Action id → keyboard shortcut.
    pub hotkeys: BTreeMap<String, crate::hotkeys::Hotkey>,
    /// RGB lighting colours (the LED controller can't report them back).
    pub led: LedConfig,
    /// Monitor-on time counted since the last panel refresh (an estimate of the monitor's own counter).
    pub panel_use_secs: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct LedConfig {
    pub effect: u8,
    pub colors: [mc_hid::led::Rgb; mc_hid::led::LED_COUNT],
}

impl Default for LedConfig {
    fn default() -> Self {
        // GI's defaults for this LED controller: rainbow, all LEDs red
        LedConfig { effect: 26, colors: [[0xFF, 0, 0]; mc_hid::led::LED_COUNT] }
    }
}

impl Default for Config {
    fn default() -> Self {
        Config {
            language: "auto".into(),
            theme: 0,
            start_minimized: false,
            // GI's default for this monitor family: bring the app to the front
            gkey: "action.show".into(),
            hotkeys: BTreeMap::new(),
            led: LedConfig::default(),
            panel_use_secs: 0,
        }
    }
}

pub fn data_dir() -> PathBuf {
    std::env::var_os("APPDATA").map(PathBuf::from).unwrap_or_else(std::env::temp_dir).join("DisplayControlLite")
}

impl Config {
    fn path() -> PathBuf {
        data_dir().join("config.json")
    }

    pub fn load() -> Self {
        std::fs::read_to_string(Self::path()).ok().and_then(|s| serde_json::from_str(&s).ok()).unwrap_or_default()
    }

    pub fn save(&self) {
        let _ = std::fs::create_dir_all(data_dir());
        if let Ok(s) = serde_json::to_string_pretty(self) {
            let _ = std::fs::write(Self::path(), s);
        }
    }
}
