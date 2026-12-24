// SPDX-License-Identifier: GPL-2.0-or-later
// Shared DTOs for the WinRazer local HTTP API.
// This crate depends only on serde so it compiles both on the native server
// target and on wasm32 for the Leptos UI.

use serde::{Deserialize, Serialize};

/// Live snapshot of the connected device and smart-polling engine.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct DeviceStatus {
    pub connected: bool,
    pub simulated: bool,
    pub product_name: String,
    pub product_id: u16,
    pub firmware: String,
    pub serial: Option<String>,
    pub battery_percent: u32,
    /// True when the mouse reports charging (HID 0x07/0x84).
    #[serde(default)]
    pub charging: bool,
    pub polling_hz: u32,
    pub dpi_stages: Vec<u32>,
    /// Y-axis DPI stages. Empty when the device reports no separate Y values.
    pub dpi_y_stages: Vec<u32>,
    pub active_dpi_stage: usize,
    pub brightness: u32,
    /// False for devices with no physical LEDs (e.g. DeathAdder V3 Pro).
    /// The UI hides all lighting controls when this is false.
    pub has_lighting: bool,
    pub uses_rate2: bool,
    /// Human-readable smart polling state, e.g. "Idle (125 Hz)" or
    /// "Gaming: cs2.exe -> 1000 Hz".
    pub smart_state: String,
    pub smart_enabled: bool,
    /// Server-authoritative "sensitivity levels" switch (false = single stage).
    #[serde(default = "yes")]
    pub dpi_levels_enabled: bool,
    /// Last known multi-stage X/Y table, used to restore per-stage X/Y
    /// independence when the levels switch is turned back ON.
    #[serde(default)]
    pub saved_dpi_stages: Option<SavedDpiStagesDto>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct SavedDpiStagesDto {
    pub stages_x: Vec<u32>,
    pub stages_y: Vec<u32>,
    pub active: usize,
    #[serde(default)]
    pub xy_y_saved: Vec<u32>,
}

fn yes() -> bool { true }

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct SetDpiLevelsRequest {
    pub enabled: bool,
}

/// Response envelope so the UI can distinguish success from an error without
/// relying on the HTTP status code alone.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct ApiResult<T> {
    pub ok: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub data: Option<T>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
}

impl<T> ApiResult<T> {
    pub fn ok(data: T) -> Self {
        Self { ok: true, data: Some(data), error: None }
    }
    pub fn err(msg: impl Into<String>) -> Self {
        Self { ok: false, data: None, error: Some(msg.into()) }
    }
}

/// A unit response for actions that return no data.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct Empty {}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct SetPollingRequest {
    pub hz: u32,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct SetDpiRequest {
    pub stages: Vec<u32>,
    /// Optional independent Y-axis stages. Empty means mirror X.
    #[serde(default)]
    pub stages_y: Vec<u32>,
    /// Remembered independent Y values per stage (0 = none), so turning a
    /// stage's X/Y switch OFF then ON restores the previous Y instead of X.
    #[serde(default)]
    pub xy_y_saved: Vec<u32>,
    pub active: usize,
    /// When set, persist the "sensitivity levels" switch atomically with this
    /// DPI write so the preference and hardware state cannot race.
    #[serde(default)]
    pub levels_enabled: Option<bool>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct SetLightingRequest {
    pub effect: String,
    /// Hex color, e.g. "ff0000" or "#ff0000".
    pub color: String,
    pub brightness: u32,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct SetBrightnessRequest {
    pub percent: u32,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct GameRuleDto {
    pub process: String,
    pub label: Option<String>,
    pub polling_hz: u32,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct SmartPollingDto {
    pub enabled: bool,
    pub idle_hz: u32,
    pub scan_interval_ms: u64,
    pub enter_debounce: u8,
    pub leave_debounce: u8,
    pub foreground_only: bool,
    pub games: Vec<GameRuleDto>,
}

/// Only the tuning fields shown in the "Smart Polling Config" dialog.
/// Saving this dialog must never touch the game rules or the master switch.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct SmartPollTuningDto {
    pub scan_interval_ms: u64,
    pub enter_debounce: u8,
    pub leave_debounce: u8,
    pub foreground_only: bool,
}

/// Game rules are committed immediately when added or removed.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct GameRulesDto {
    pub games: Vec<GameRuleDto>,
}

/// Master switch for smart polling, independent of the config dialog.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct SmartPollEnabledDto {
    pub enabled: bool,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct SettingsDto {
    pub theme: String,
    pub start_with_windows: bool,
    pub start_in_background: bool,
    pub play_sounds_on_connect: bool,
    pub smart_polling: SmartPollingDto,
}

/// Scoped startup preference: launch with Windows in background tray-only mode.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct StartupSettingsDto {
    pub enabled: bool,
}

/// A profile summary shown in the UI profile picker.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct ProfileDto {
    pub name: String,
    pub polling_hz: u32,
    pub dpi_stages: Vec<u32>,
    pub active_dpi_stage: usize,
    pub effect: String,
    pub color: String,
    pub brightness: u32,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct ApplyProfileRequest {
    pub name: String,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct IdleRequest {
    pub seconds: u16,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct LowBatteryRequest {
    pub percent: u8,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct DeviceModeRequest {
    pub mode: u8,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct DeviceModeDto {
    pub value: u16,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct NumericValue {
    pub value: u32,
}

/// One entry in the local executable browser used by the game-rule editor.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct GameFileEntry {
    pub name: String,
    pub path: String,
    pub is_dir: bool,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct GameBrowseDto {
    pub path: String,
    pub parent: Option<String>,
    pub entries: Vec<GameFileEntry>,
    pub roots: Vec<GameFileEntry>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct InspectGameRequest {
    pub path: String,
}

/// Executable chosen through the browser's native file dialog and uploaded to
/// the local server for name/icon extraction.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct InspectUploadRequest {
    pub name: String,
    pub data: String,
}

/// Name / process id / PNG data-URL icon extracted from a chosen executable.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct GameInfoDto {
    pub name: String,
    pub process: String,
    pub icon: String,
}

/// One physical mouse button and the action it is bound to.
/// `id` is a stable key (left, right, scroll_click, scroll_up, scroll_down,
/// button4, button5, dpi). `action` is a code understood by the UI catalog,
/// e.g. "default", "disabled", "dpi_cycle_up", "key:ctrl+c", "media:vol_up".
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct ButtonBindingDto {
    pub id: String,
    pub action: String,
}

/// Custom button layout: a standard profile plus a Hypershift layer and the
/// receiver LED indicator mode (connection / battery / charging).
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct ButtonConfigDto {
    pub standard: Vec<ButtonBindingDto>,
    pub hypershift: Vec<ButtonBindingDto>,
    pub led_indicator: String,
}

/// Summary of the Synapse-style per-device configuration cache.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct StoreStatusDto {
    pub device_key: String,
    pub path: String,
    pub schema_version: u32,
    pub active_profile: String,
    pub profile_count: usize,
    pub revision: u64,
    pub updated_at: u64,
    pub devices: usize,
    pub runtime_revision: u64,
}

/// Metadata about the official product image downloaded for the identified mouse.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct MouseImageMetaDto {
    pub model: String,
    pub url: String,
    pub cached: bool,
    pub query: String,
    #[serde(default)]
    pub source: String,
}

/// One button hotspot/callout row from the Synapse 4 device plugin.
/// Coordinates are in the plugin's 310x340 canvas space.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct ButtonLayoutItemDto {
    pub id: String,
    pub key: String,
    pub label: String,
    pub side: String,
    pub row: usize,
    pub x: f64,
    pub y: f64,
    pub enabled: bool,
}

/// Complete Synapse 4 button-diagram layout resolved for the connected mouse.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct ButtonLayoutDto {
    pub cvs_w: f64,
    pub cvs_h: f64,
    pub dot_radius: f64,
    pub circle_radius: f64,
    pub x_left: f64,
    pub x_right: f64,
    pub y_start: f64,
    pub line_length: f64,
    pub dot_gap: f64,
    pub dot_color: String,
    pub active_color: String,
    pub hyper_color: String,
    pub buttons: Vec<ButtonLayoutItemDto>,
    pub source: String,
    pub product_id: u32,
    /// Official Synapse 4 `prd-3x` top-down product render used by the Custom
    /// Keys view (300x340 display size, aligned with the hotspot canvas).
    #[serde(default)]
    pub button_image_url: String,
}
