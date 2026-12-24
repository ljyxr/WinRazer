// SPDX-License-Identifier: GPL-2.0-or-later
// Persistent settings, per-device profiles, game rules and themes.

use crate::protocol::commands::Rgb;
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::OnceLock;

static CONFIG_FILE: OnceLock<String> = OnceLock::new();

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "lowercase")]
pub enum LightingEffect {
    Off,
    #[default]
    Static,
    Breathing,
    Spectrum,
    Wave,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "lowercase")]
pub enum Theme {
    #[default]
    System,
    Dark,
    Light,
    RazerGreen,
}

/// A game that triggers high polling. Match by process executable name
/// (case-insensitive) or window title substring.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct GameRule {
    /// Glob-like process name, e.g. "cs2.exe" or "*valorant*".
    pub process: String,
    /// Optional human label shown in the UI.
    #[serde(default)]
    pub label: Option<String>,
    /// Polling rate (Hz) to use while this game is running.
    pub polling_hz: u32,
}

/// A saved device profile: DPI, polling, lighting, button map.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Profile {
    pub name: String,
    pub polling_hz: u32,
    #[serde(default = "default_dpi_stages")]
    pub dpi_stages: Vec<u32>,
    #[serde(default)]
    pub active_dpi_stage: usize,
    #[serde(default = "default_color")]
    pub color: Rgb,
    #[serde(default)]
    pub effect: LightingEffect,
    #[serde(default = "default_brightness")]
    pub brightness: u32,
}

fn default_dpi_stages() -> Vec<u32> {
    vec![400, 800, 1600, 3200]
}
fn default_color() -> Rgb {
    Rgb::new(0x00, 0xff, 0x00)
}
fn default_brightness() -> u32 {
    80
}

impl Default for Profile {
    fn default() -> Self {
        Self {
            name: "Default".into(),
            polling_hz: 1000,
            dpi_stages: default_dpi_stages(),
            active_dpi_stage: 0,
            color: default_color(),
            effect: LightingEffect::Static,
            brightness: default_brightness(),
        }
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct SmartPollingConfig {
    /// Master enable for game-aware switching.
    #[serde(default = "yes")]
    pub enabled: bool,
    /// Polling rate when no configured game is running.
    #[serde(default = "default_hz")]
    pub idle_hz: u32,
    /// How often to scan running processes, in milliseconds.
    /// Low by design: default 1000 ms - a handful of syscalls per second.
    #[serde(default = "default_scan_ms")]
    pub scan_interval_ms: u64,
    /// Consecutive scans a game must be seen before switching (debounce).
    #[serde(default = "one")]
    pub enter_debounce: u8,
    /// Consecutive scans a game must be absent before restoring idle rate.
    #[serde(default = "two")]
    pub leave_debounce: u8,
    /// Games in priority order - first match wins.
    #[serde(default)]
    pub games: Vec<GameRule>,
    /// Optional: only switch when the game is the foreground window.
    #[serde(default)]
    pub foreground_only: bool,
}

fn yes() -> bool { true }
fn default_hz() -> u32 { 125 }
fn default_scan_ms() -> u64 { 1000 }
fn one() -> u8 { 1 }
fn two() -> u8 { 2 }

impl Default for SmartPollingConfig {
    fn default() -> Self {
        Self {
            enabled: true,
            idle_hz: 125,
            scan_interval_ms: 1000,
            enter_debounce: 1,
            leave_debounce: 2,
            games: vec![
                GameRule {
                    process: "cs2.exe".into(),
                    label: Some("Counter-Strike 2".into()),
                    polling_hz: 1000,
                },
                GameRule {
                    process: "valorant.exe".into(),
                    label: Some("VALORANT".into()),
                    polling_hz: 1000,
                },
                GameRule {
                    process: "apex".into(),
                    label: Some("Apex Legends".into()),
                    polling_hz: 1000,
                },
            ],
            foreground_only: false,
        }
    }
}

/// A single physical button binding. `id` is stable (see BUTTON_IDS), `action`
/// is a code from the UI catalog (default / disabled / dpi_cycle_* / key:... /
/// media:... / click:...). Kept as plain strings so the config stays forward-
/// compatible and does not need hardware protocol support to round-trip.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct ButtonBinding {
    pub id: String,
    pub action: String,
}

/// Custom-key layout with a standard and a Hypershift layer, plus the receiver
/// LED indicator mode: "connection" | "battery" | "charging".
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct ButtonConfig {
    #[serde(default = "default_standard_buttons")]
    pub standard: Vec<ButtonBinding>,
    #[serde(default = "default_hypershift_buttons")]
    pub hypershift: Vec<ButtonBinding>,
    #[serde(default = "default_led_indicator")]
    pub led_indicator: String,
}

/// Physical buttons shown in the Synapse-style mouse diagram, in display order.
pub const BUTTON_IDS: [&str; 8] = [
    "left", "right", "scroll_click", "scroll_up", "scroll_down",
    "button4", "button5", "dpi",
];

fn binding(id: &str, action: &str) -> ButtonBinding {
    ButtonBinding { id: id.to_string(), action: action.to_string() }
}

fn default_standard_buttons() -> Vec<ButtonBinding> {
    BUTTON_IDS.iter().map(|id| binding(id, "default")).collect()
}

fn default_hypershift_buttons() -> Vec<ButtonBinding> {
    // Hypershift layer defaults to the native action for every button; users
    // override individual buttons to get a second function per key.
    BUTTON_IDS.iter().map(|id| binding(id, "default")).collect()
}

fn default_led_indicator() -> String {
    "battery".to_string()
}

impl Default for ButtonConfig {
    fn default() -> Self {
        Self {
            standard: default_standard_buttons(),
            hypershift: default_hypershift_buttons(),
            led_indicator: default_led_indicator(),
        }
    }
}

/// Persisted 5-stage DPI table (X/Y per stage + active index), so turning the
/// "sensitivity levels" switch OFF and back ON can restore per-stage X/Y
/// independence even after a reload or Synapse normalization.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct DpiStagesSnapshot {
    #[serde(default)]
    pub stages_x: Vec<u32>,
    #[serde(default)]
    pub stages_y: Vec<u32>,
    #[serde(default)]
    pub active: usize,
    /// Remembered independent Y value per stage (0 = no remembered split).
    /// Turning a stage's X/Y switch OFF mirrors Y to X in hardware; turning it
    /// back ON restores this value instead of losing the user's Y setting.
    #[serde(default)]
    pub xy_y_saved: Vec<u32>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Config {
    #[serde(default = "one_u32")]
    pub version: u32,
    #[serde(default)]
    pub theme: Theme,
    #[serde(default)]
    pub start_with_windows: bool,
    /// Launch in the background with only a taskbar tray icon (no browser window).
    #[serde(default)]
    pub start_in_background: bool,
    #[serde(default = "yes")]
    pub play_sounds_on_connect: bool,
    #[serde(default)]
    pub smart_polling: SmartPollingConfig,
    /// Custom button layout (standard + Hypershift + LED indicator).
    #[serde(default)]
    pub buttons: ButtonConfig,
    /// Saved profiles, keyed by a stable device id (serial or PID hex).
    #[serde(default)]
    pub profiles: HashMap<String, Profile>,
    /// Name of the active profile per device.
    #[serde(default)]
    pub active_profile: HashMap<String, String>,
    /// Override the device's rate2 capability detection (None = auto).
    #[serde(default)]
    pub force_polling_rate2: Option<bool>,
    /// Persistent "sensitivity levels" switch per device serial (or "default").
    /// Kept server-side so Synapse normalization or a cleared browser storage
    /// cannot silently flip the UI back to 5 identical stages.
    #[serde(default)]
    pub dpi_levels: HashMap<String, bool>,
    /// Last known multi-stage DPI table per device serial (or "default").
    #[serde(default)]
    pub dpi_stages_saved: HashMap<String, DpiStagesSnapshot>,
}

fn one_u32() -> u32 { 1 }

impl Default for Config {
    fn default() -> Self {
        let mut profiles = HashMap::new();
        profiles.insert("default".into(), Profile::default());
        let mut active_profile = HashMap::new();
        active_profile.insert("default".into(), "Default".into());
        Self {
            version: 1,
            theme: Theme::System,
            start_with_windows: true,
            start_in_background: false,
            play_sounds_on_connect: true,
            smart_polling: SmartPollingConfig::default(),
            buttons: ButtonConfig::default(),
            profiles,
            active_profile,
            force_polling_rate2: None,
            dpi_levels: HashMap::new(),
            dpi_stages_saved: HashMap::new(),
        }
    }
}

impl Config {
    fn device_key(serial: Option<&str>) -> String {
        serial
            .filter(|s| !s.is_empty())
            .unwrap_or("default")
            .to_string()
    }

    pub fn dpi_levels_enabled(&self, serial: Option<&str>) -> Option<bool> {
        self.dpi_levels.get(&Self::device_key(serial)).copied()
    }

    pub fn set_dpi_levels_enabled(&mut self, serial: Option<&str>, on: bool) {
        self.dpi_levels.insert(Self::device_key(serial), on);
    }

    pub fn saved_dpi_stages(&self, serial: Option<&str>) -> Option<&DpiStagesSnapshot> {
        let snap = self.dpi_stages_saved.get(&Self::device_key(serial))?;
        if snap.stages_x.len() >= 2 {
            Some(snap)
        } else {
            None
        }
    }

    /// Record a multi-stage DPI table. In single-stage mode, only update the
    /// currently effective stage's X/Y so the other stages survive the OFF period.
    pub fn note_dpi_write(
        &mut self,
        serial: Option<&str>,
        xs: &[u32],
        ys: &[u32],
        active: usize,
        xy_y_saved: Option<&[u32]>,
    ) {
        let key = Self::device_key(serial);
        if xs.len() >= 2 {
            let mut sy = ys.to_vec();
            while sy.len() < xs.len() {
                sy.push(*xs.last().unwrap_or(&400));
            }
            let mut xy = xy_y_saved.unwrap_or(&[]).to_vec();
            if xy.is_empty() {
                if let Some(prev) = self.dpi_stages_saved.get(&key) {
                    xy = prev.xy_y_saved.clone();
                }
            }
            while xy.len() < xs.len() {
                xy.push(0);
            }
            self.dpi_stages_saved.insert(
                key,
                DpiStagesSnapshot {
                    stages_x: xs.to_vec(),
                    stages_y: sy,
                    active: active.min(xs.len() - 1),
                    xy_y_saved: xy,
                },
            );
        } else if let Some(x) = xs.first().copied() {
            let y = ys.first().copied().unwrap_or(x);
            if let Some(snap) = self.dpi_stages_saved.get_mut(&key) {
                let idx = snap.active.min(snap.stages_x.len().saturating_sub(1));
                if idx < snap.stages_x.len() {
                    snap.stages_x[idx] = x;
                    if idx < snap.stages_y.len() {
                        snap.stages_y[idx] = y;
                    }
                    if let Some(xy) = xy_y_saved {
                        while snap.xy_y_saved.len() <= idx {
                            snap.xy_y_saved.push(0);
                        }
                        if let Some(&saved_y) = xy.get(idx) {
                            snap.xy_y_saved[idx] = saved_y;
                        }
                    }
                }
            }
        }
    }

    /// Override the config filename before load/save, e.g. so a simulated
    /// instance does not overwrite the real device's persisted preferences.
    pub fn set_config_file_name(name: &str) {
        let _ = CONFIG_FILE.set(name.to_string());
    }

    pub fn path() -> PathBuf {
        let base = std::env::var_os("APPDATA")
            .map(PathBuf::from)
            .unwrap_or_else(|| PathBuf::from("."));
        let file = CONFIG_FILE.get().map(String::as_str).unwrap_or("config.json");
        base.join("WinRazer").join(file)
    }

    pub fn load_or_default() -> Self {
        let path = Self::path();
        match std::fs::read_to_string(&path) {
            Ok(text) => serde_json::from_str(&text).unwrap_or_else(|e| {
                log::warn!("Config parse failed ({}), using defaults", e);
                Self::default()
            }),
            Err(_) => Self::default(),
        }
    }

    pub fn save(&self) -> std::io::Result<()> {
        let path = Self::path();
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent)?;
        }
        let text = serde_json::to_string_pretty(self)
            .map_err(|e| std::io::Error::new(std::io::ErrorKind::InvalidData, e))?;
        std::fs::write(path, text)
    }

    pub fn profile_for(&self, device_key: &str) -> Profile {
        let name = self.active_profile.get(device_key).map(String::as_str).unwrap_or("Default");
        self.profiles
            .values()
            .find(|p| p.name == name)
            .cloned()
            .unwrap_or_else(|| self.profiles.get("default").cloned().unwrap_or_default())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn default_config_roundtrip() {
        let c = Config::default();
        let json = serde_json::to_string(&c).unwrap();
        let back: Config = serde_json::from_str(&json).unwrap();
        assert_eq!(back.smart_polling.idle_hz, 125);
        assert_eq!(back.smart_polling.games.len(), 3);
        assert!(back.smart_polling.enabled);
    }

    #[test]
    fn game_rule_parse() {
        let r: GameRule = serde_json::from_str(
            r#"{"process":"eldenring.exe","polling_hz":1000}"#,
        ).unwrap();
        assert_eq!(r.process, "eldenring.exe");
        assert_eq!(r.polling_hz, 1000);
    }
}
