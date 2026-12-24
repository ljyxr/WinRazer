// SPDX-License-Identifier: GPL-2.0-or-later
// WinRazer local API server. Bridges the native HID controller to the
// Leptos WASM UI over a small REST API bound to 127.0.0.1 only.
#![cfg_attr(windows, windows_subsystem = "windows")]

use axum::extract::{DefaultBodyLimit, Query, State};
use axum::http::header;
use axum::response::{IntoResponse, Redirect, Response};
use axum::routing::{get, post, put};
use axum::{Json, Router};
use base64::Engine;
use clap::Parser;
use serde::{Deserialize, Serialize};
use std::net::SocketAddr;
use std::path::PathBuf;
use std::process::Command;
use std::sync::{Arc, Mutex};
use tower_http::cors::{Any, CorsLayer};
use winrazer::config::{ButtonBinding, ButtonConfig, Config, GameRule, LightingEffect, SmartPollingConfig, Theme};
use winrazer::device_store::{DeviceRuntime, DeviceStoreManager, StoreBundle, StoreStatus};
use winrazer::controller::MouseController;
use winrazer::protocol::commands::{consts, Rgb};
use winrazer::smart_poll::{SmartPollingEngine, SmartPollState};
use winrazer::transport::mock::MockTransport;
use winrazer::transport::{hidwin, TransportError};
use winrazer::VENDOR_ID;

mod button_layout;
mod desktop;
mod embedded;
mod mouse_image;
mod tray;
use winrazer::startup;
use winrazer_api_types::*;

#[derive(Parser, Debug)]
#[command(name = "winrazer-server", version, about = "WinRazer local GUI API server")]
struct Args {
    /// TCP port for the local server
    #[arg(short, long, default_value_t = 8731)]
    port: u16,
    /// Use the simulated mouse instead of real HID hardware
    #[arg(long)]
    simulate: bool,
    /// Do not open the browser automatically
    #[arg(long)]
    no_browser: bool,
    /// Start in the background with only a taskbar tray icon
    #[arg(long)]
    tray: bool,
    /// Do not create a tray icon (development / headless testing)
    #[arg(long)]
    no_tray: bool,
}

/// A controller over either the real HID device or the simulator.
enum AnyController {
    Real(Box<MouseController<hidwin::WindowsHidDevice>>),
    Mock(Box<MouseController<MockTransport>>),
}

impl AnyController {
    fn refresh(&mut self) -> Result<(), TransportError> {
        match self {
            Self::Real(c) => c.refresh(),
            Self::Mock(c) => c.refresh(),
        }
    }
    fn refresh_dpi(&mut self) -> Result<(), TransportError> {
        match self {
            Self::Real(c) => c.refresh_dpi().map(|_| ()),
            Self::Mock(c) => c.refresh_dpi().map(|_| ()),
        }
    }
    fn refresh_battery(&mut self) -> Result<u32, TransportError> {
        match self {
            Self::Real(c) => c.refresh_battery(),
            Self::Mock(c) => c.refresh_battery(),
        }
    }
    fn charging(&self) -> bool {
        match self {
            Self::Real(c) => c.state.charging,
            Self::Mock(c) => c.state.charging,
        }
    }
    fn mock_set_battery(&mut self, raw: u8, charging: bool) -> bool {
        match self {
            Self::Real(_) => false,
            Self::Mock(c) => {
                let state = c.transport_mut().state();
                let mut st = state.lock().unwrap();
                st.battery_raw = raw;
                st.charging = charging;
                true
            }
        }
    }
    fn dpi_snapshot(&self) -> (Vec<u32>, Vec<u32>, usize) {
        let s = match self {
            Self::Real(c) => &c.state,
            Self::Mock(c) => &c.state,
        };
        (s.dpi_stages.clone(), s.dpi_y_stages.clone(), s.active_dpi_stage)
    }
    fn polling_hz(&self) -> u32 {
        match self {
            Self::Real(c) => c.state.polling_hz,
            Self::Mock(c) => c.state.polling_hz,
        }
    }
    fn has_lighting(&self) -> bool {
        match self {
            Self::Real(c) => c.state.has_lighting,
            Self::Mock(c) => c.state.has_lighting,
        }
    }
    fn set_polling_hz(&mut self, hz: u32) -> Result<u32, TransportError> {
        match self {
            Self::Real(c) => c.set_polling_hz(hz),
            Self::Mock(c) => c.set_polling_hz(hz),
        }
    }
    fn set_dpi(&mut self, stages: &[u32], stages_y: &[u32], active: usize) -> Result<(), TransportError> {
        match self {
            Self::Real(c) => c.set_dpi_stages_xy(stages, stages_y, active),
            Self::Mock(c) => c.set_dpi_stages_xy(stages, stages_y, active),
        }
    }
    fn cycle_dpi(&mut self) -> Result<(), TransportError> {
        match self {
            Self::Real(c) => c.cycle_dpi_stage(),
            Self::Mock(c) => c.cycle_dpi_stage(),
        }
    }
    fn set_lighting(&mut self, effect: LightingEffect, color: Rgb, brightness: u32) -> Result<(), TransportError> {
        match self {
            Self::Real(c) => c.set_lighting(effect, color, brightness),
            Self::Mock(c) => c.set_lighting(effect, color, brightness),
        }
    }
    fn set_brightness(&mut self, pct: u32) -> Result<(), TransportError> {
        match self {
            Self::Real(c) => c.set_brightness(pct),
            Self::Mock(c) => c.set_brightness(pct),
        }
    }
    fn set_idle(&mut self, seconds: u16) -> Result<(), TransportError> {
        match self {
            Self::Real(c) => c.set_idle_time(seconds),
            Self::Mock(c) => c.set_idle_time(seconds),
        }
    }
    fn set_low_battery(&mut self, pct: u8) -> Result<(), TransportError> {
        match self {
            Self::Real(c) => c.set_low_battery_threshold(pct),
            Self::Mock(c) => c.set_low_battery_threshold(pct),
        }
    }
    fn device_mode(&mut self) -> Result<u16, TransportError> {
        match self {
            Self::Real(c) => c.get_device_mode(),
            Self::Mock(c) => c.get_device_mode(),
        }
    }
    fn set_device_mode(&mut self, mode: u8) -> Result<(), TransportError> {
        match self {
            Self::Real(c) => c.set_device_mode(mode),
            Self::Mock(c) => c.set_device_mode(mode),
        }
    }
    fn snapshot(
        &self,
    ) -> (&str, u16, &str, Option<&str>, u32, &[u32], &[u32], usize, u32) {
        match self {
            Self::Real(c) => (
                &c.state.product_name, c.state.product_id, &c.state.firmware,
                c.state.serial.as_deref(), c.state.battery_percent,
                &c.state.dpi_stages, &c.state.dpi_y_stages,
                c.state.active_dpi_stage, c.state.brightness,
            ),
            Self::Mock(c) => (
                &c.state.product_name, c.state.product_id, &c.state.firmware,
                c.state.serial.as_deref(), c.state.battery_percent,
                &c.state.dpi_stages, &c.state.dpi_y_stages,
                c.state.active_dpi_stage, c.state.brightness,
            ),
        }
    }
}

struct AppState {
    controller: Mutex<AnyController>,
    /// Serializes all HID writes (including the hardware watcher's re-assert)
    /// with the preference commit so toggles cannot fight each other.
    write_lock: Mutex<()>,
    config: Mutex<Config>,
    /// Synapse-style per-device JSON cache + runtime broadcast.
    store: Mutex<DeviceStoreManager>,
    engine: Mutex<SmartPollingEngine>,
    simulated: bool,
}

/// Read the authoritative live hardware state for cache synchronization.
fn device_runtime(ctrl: &AnyController) -> DeviceRuntime {
    let (name, pid, fw, serial, battery, dpi, dpi_y, active, brightness) = ctrl.snapshot();
    DeviceRuntime {
        product_name: name.to_string(),
        product_id: pid,
        firmware: fw.to_string(),
        serial: serial.map(str::to_string),
        polling_hz: ctrl.polling_hz(),
        dpi_stages: dpi.to_vec(),
        dpi_y_stages: dpi_y.to_vec(),
        active_dpi_stage: active,
        brightness,
        battery_percent: battery,
    }
}

/// Commit the current config + hardware state into the per-device cache and
/// publish a runtime snapshot (Synapse's `saveRuntimeDataToWindowStorage`).
/// Lock order: controller (released) -> config -> store (never the reverse).
fn commit_store(state: &AppState) {
    let runtime = device_runtime(&state.controller.lock().unwrap());
    let cfg = state.config.lock().unwrap();
    let mut mgr = state.store.lock().unwrap();
    let mut store = match mgr.load_current() {
        Some(s) => s,
        None => mgr.sync_from_hardware(&runtime, &cfg),
    };
    store.apply_config(&cfg, &runtime);
    if let Err(e) = mgr.save_current(&store) {
        log::warn!("device store commit failed: {e}");
    }
    mgr.broadcast(&runtime, &cfg);
}

fn err_msg(e: TransportError) -> String {
    format!("{e:?}")
}

fn parse_effect(s: &str) -> LightingEffect {
    match s.to_ascii_lowercase().as_str() {
        "off" => LightingEffect::Off,
        "breathing" => LightingEffect::Breathing,
        "spectrum" => LightingEffect::Spectrum,
        "wave" => LightingEffect::Wave,
        _ => LightingEffect::Static,
    }
}

fn effect_name(e: LightingEffect) -> String {
    match e {
        LightingEffect::Off => "off",
        LightingEffect::Static => "static",
        LightingEffect::Breathing => "breathing",
        LightingEffect::Spectrum => "spectrum",
        LightingEffect::Wave => "wave",
    }
    .to_string()
}

fn theme_name(t: Theme) -> String {
    match t {
        Theme::System => "system",
        Theme::Dark => "dark",
        Theme::Light => "light",
        Theme::RazerGreen => "razer-green",
    }
    .to_string()
}

fn parse_theme(s: &str) -> Theme {
    match s.to_ascii_lowercase().as_str() {
        "dark" => Theme::Dark,
        "light" => Theme::Light,
        "razer-green" => Theme::RazerGreen,
        _ => Theme::System,
    }
}

fn smart_state_string(state: SmartPollState, cfg: &SmartPollingConfig) -> String {
    match state {
        SmartPollState::Disabled => "Disabled".to_string(),
        SmartPollState::Idle { rate } => format!("Idle ({rate} Hz)"),
        SmartPollState::Gaming { rate, game } => {
            let label = cfg
                .games
                .get(game)
                .and_then(|g| g.label.clone().or_else(|| Some(g.process.clone())))
                .unwrap_or_else(|| "game".to_string());
            format!("Gaming: {label} \u{2192} {rate} Hz")
        }
    }
}

fn build_status(state: &AppState) -> DeviceStatus {
    let ctrl = state.controller.lock().unwrap();
    let engine = state.engine.lock().unwrap();
    let cfg = state.config.lock().unwrap();
    let (name, pid, fw, serial, battery, dpi, dpi_y, active, brightness) = ctrl.snapshot();
    let smart = engine.state();
    let rate2 = cfg.force_polling_rate2.unwrap_or(false);
    let identical_stages = !dpi.is_empty()
        && dpi.iter().all(|&v| v == dpi[0])
        && (dpi_y.is_empty() || dpi_y.iter().all(|&v| v == dpi[0]));
    let levels_on = cfg.dpi_levels_enabled(serial).unwrap_or_else(|| {
        // Without an explicit preference: count=1, or 5 identical stages caused
        // by Synapse normalizing count=1, both mean "sensitivity levels OFF".
        dpi.len() > 1 && !identical_stages
    });
    DeviceStatus {
        connected: true,
        simulated: state.simulated,
        product_name: name.to_string(),
        product_id: pid,
        firmware: fw.to_string(),
        serial: serial.map(str::to_string),
        battery_percent: battery,
        charging: ctrl.charging(),
        polling_hz: ctrl.polling_hz(),
        dpi_stages: dpi.to_vec(),
        dpi_y_stages: dpi_y.to_vec(),
        active_dpi_stage: active,
        brightness,
        has_lighting: ctrl.has_lighting(),
        uses_rate2: rate2,
        smart_state: smart_state_string(smart, &cfg.smart_polling),
        smart_enabled: cfg.smart_polling.enabled,
        dpi_levels_enabled: levels_on,
        saved_dpi_stages: cfg.saved_dpi_stages(serial).map(|s| SavedDpiStagesDto {
            stages_x: s.stages_x.clone(),
            stages_y: s.stages_y.clone(),
            active: s.active,
            xy_y_saved: s.xy_y_saved.clone(),
        }),
    }
}

async fn get_status(State(state): State<Arc<AppState>>) -> Json<ApiResult<DeviceStatus>> {
    Json(ApiResult::ok(build_status(&state)))
}

async fn get_settings(State(state): State<Arc<AppState>>) -> Json<ApiResult<SettingsDto>> {
    let cfg = state.config.lock().unwrap();
    let sp = &cfg.smart_polling;
    let dto = SettingsDto {
        theme: theme_name(cfg.theme),
        start_with_windows: cfg.start_with_windows,
        start_in_background: cfg.start_in_background,
        play_sounds_on_connect: cfg.play_sounds_on_connect,
        smart_polling: SmartPollingDto {
            enabled: sp.enabled,
            idle_hz: sp.idle_hz,
            scan_interval_ms: sp.scan_interval_ms,
            enter_debounce: sp.enter_debounce,
            leave_debounce: sp.leave_debounce,
            foreground_only: sp.foreground_only,
            games: sp.games.iter().map(|g| GameRuleDto {
                process: g.process.clone(),
                label: g.label.clone(),
                polling_hz: g.polling_hz,
            }).collect(),
        },
    };
    Json(ApiResult::ok(dto))
}

async fn put_settings(
    State(state): State<Arc<AppState>>,
    Json(dto): Json<SettingsDto>,
) -> Json<ApiResult<Empty>> {
    let mut cfg = state.config.lock().unwrap();
    cfg.theme = parse_theme(&dto.theme);
    cfg.start_with_windows = dto.start_with_windows;
    cfg.start_in_background = dto.start_in_background;
    cfg.play_sounds_on_connect = dto.play_sounds_on_connect;
    // Smart polling is managed by its own scoped endpoints so unrelated saves
    // (theme, master switch, config dialog, game rules) cannot overwrite each other.
    if let Err(e) = cfg.save() {
        return Json(ApiResult::err(format!("Config save failed: {e}")));
    }
    if let Err(e) = startup::set_run_at_startup(cfg.start_with_windows) {
        log::warn!("Failed to sync Windows startup entry: {e}");
        return Json(ApiResult::err(format!("开机自启设置失败: {e}")));
    }
    state.engine.lock().unwrap().set_config(cfg.smart_polling.clone());
    drop(cfg);
    commit_store(&state);
    Json(ApiResult::ok(Empty {}))
}

/// Save only the startup preferences (HKCU Run + tray-only background launch).
async fn put_startup(
    State(state): State<Arc<AppState>>,
    Json(dto): Json<StartupSettingsDto>,
) -> Json<ApiResult<Empty>> {
    if let Err(e) = startup::set_run_at_startup(dto.enabled) {
        return Json(ApiResult::err(format!("开机启动设置失败: {e}")));
    }
    {
        let mut cfg = state.config.lock().unwrap();
        cfg.start_with_windows = dto.enabled;
        // Startup launches into the background with only a taskbar tray icon.
        cfg.start_in_background = dto.enabled;
        if let Err(e) = cfg.save() {
            return Json(ApiResult::err(format!("Config save failed: {e}")));
        }
    }
    commit_store(&state);
    Json(ApiResult::ok(Empty {}))
}

/// Save only the tuning fields shown inside the smart-polling config dialog.
async fn put_smart_poll_tuning(
    State(state): State<Arc<AppState>>,
    Json(dto): Json<SmartPollTuningDto>,
) -> Json<ApiResult<Empty>> {
    let mut cfg = state.config.lock().unwrap();
    let sp = &mut cfg.smart_polling;
    sp.scan_interval_ms = dto.scan_interval_ms.clamp(100, 10_000);
    sp.enter_debounce = dto.enter_debounce.clamp(1, 10);
    sp.leave_debounce = dto.leave_debounce.clamp(1, 10);
    sp.foreground_only = dto.foreground_only;
    if let Err(e) = cfg.save() {
        return Json(ApiResult::err(format!("Config save failed: {e}")));
    }
    state.engine.lock().unwrap().set_config(cfg.smart_polling.clone());
    drop(cfg);
    commit_store(&state);
    Json(ApiResult::ok(Empty {}))
}

/// Commit the game rules list immediately when a rule is added or removed.
async fn put_game_rules(
    State(state): State<Arc<AppState>>,
    Json(dto): Json<GameRulesDto>,
) -> Json<ApiResult<Empty>> {
    let mut cfg = state.config.lock().unwrap();
    cfg.smart_polling.games = dto.games.into_iter().map(|g| GameRule {
        process: g.process,
        label: g.label,
        polling_hz: g.polling_hz,
    }).collect();
    if let Err(e) = cfg.save() {
        return Json(ApiResult::err(format!("Config save failed: {e}")));
    }
    state.engine.lock().unwrap().set_config(cfg.smart_polling.clone());
    drop(cfg);
    commit_store(&state);
    Json(ApiResult::ok(Empty {}))
}

/// Master switch for smart polling.
async fn put_smart_poll_enabled(
    State(state): State<Arc<AppState>>,
    Json(dto): Json<SmartPollEnabledDto>,
) -> Json<ApiResult<Empty>> {
    let mut cfg = state.config.lock().unwrap();
    cfg.smart_polling.enabled = dto.enabled;
    if let Err(e) = cfg.save() {
        return Json(ApiResult::err(format!("Config save failed: {e}")));
    }
    state.engine.lock().unwrap().set_config(cfg.smart_polling.clone());
    drop(cfg);
    commit_store(&state);
    Json(ApiResult::ok(Empty {}))
}

/// Read the custom button layout (standard + Hypershift + LED indicator).
async fn get_buttons(State(state): State<Arc<AppState>>) -> Json<ApiResult<ButtonConfigDto>> {
    let cfg = state.config.lock().unwrap();
    let b = &cfg.buttons;
    let to_dto = |list: &Vec<ButtonBinding>| list.iter().map(|x| ButtonBindingDto {
        id: x.id.clone(),
        action: x.action.clone(),
    }).collect::<Vec<_>>();
    Json(ApiResult::ok(ButtonConfigDto {
        standard: to_dto(&b.standard),
        hypershift: to_dto(&b.hypershift),
        led_indicator: b.led_indicator.clone(),
    }))
}

/// Save the custom button layout. Values are persisted to config.json; the
/// hardware key-remap protocol is not exposed by this device, so bindings are
/// stored for profile/driver use rather than written to the mouse firmware.
async fn put_buttons(
    State(state): State<Arc<AppState>>,
    Json(dto): Json<ButtonConfigDto>,
) -> Json<ApiResult<Empty>> {
    const LED_MODES: [&str; 3] = ["connection", "battery", "charging"];
    if !LED_MODES.contains(&dto.led_indicator.as_str()) {
        return Json(ApiResult::err("Invalid LED indicator mode"));
    }
    let from_dto = |list: Vec<ButtonBindingDto>| list.into_iter().map(|x| ButtonBinding {
        id: x.id,
        action: x.action,
    }).collect::<Vec<_>>();
    let mut cfg = state.config.lock().unwrap();
    cfg.buttons = ButtonConfig {
        standard: from_dto(dto.standard),
        hypershift: from_dto(dto.hypershift),
        led_indicator: dto.led_indicator,
    };
    if let Err(e) = cfg.save() {
        return Json(ApiResult::err(format!("Config save failed: {e}")));
    }
    drop(cfg);
    commit_store(&state);
    Json(ApiResult::ok(Empty {}))
}

/// A user-selected polling rate (GUI selector or applied profile) is also the
/// idle rate used by smart polling, and the rate restored when games close.
/// Lock order: controller first (released), then config (released), then engine.
fn note_manual_rate(state: &AppState, hz: u32) -> Result<(), String> {
    {
        let mut cfg = state.config.lock().unwrap();
        cfg.smart_polling.idle_hz = hz;
        cfg.save().map_err(|e| format!("Config save failed: {e}"))?;
    }
    state.engine.lock().unwrap().set_idle_rate(hz);
    commit_store(state);
    Ok(())
}

async fn set_polling(
    State(state): State<Arc<AppState>>,
    Json(req): Json<SetPollingRequest>,
) -> Json<ApiResult<NumericValue>> {
    if req.hz == 0 {
        return Json(ApiResult::err("Polling rate must be > 0"));
    }
    // Hold write_lock across HID write + idle-rate bookkeeping so the smart
    // polling thread cannot interleave a stale restore action in between.
    let _guard = state.write_lock.lock().unwrap();
    let mut ctrl = state.controller.lock().unwrap();
    let applied = match ctrl.set_polling_hz(req.hz) {
        Ok(hz) => hz,
        Err(e) => return Json(ApiResult::err(err_msg(e))),
    };
    if applied != req.hz {
        log::warn!("polling write requested {} Hz but device reported {} Hz", req.hz, applied);
    }
    drop(ctrl);
    // Persist the user's configured rate, not a transient read-back, so game
    // exit always restores what the user selected; idle self-heal re-asserts it.
    if let Err(e) = note_manual_rate(&state, req.hz) {
        return Json(ApiResult::err(e));
    }
    Json(ApiResult::ok(NumericValue { value: req.hz }))
}

async fn set_dpi(
    State(state): State<Arc<AppState>>,
    Json(req): Json<SetDpiRequest>,
) -> Json<ApiResult<Empty>> {
    if req.stages.is_empty() {
        return Json(ApiResult::err("At least one DPI stage is required"));
    }
    // Hold the write lock across preference + HID write so hw-watch and any
    // overlapping toggle cannot interleave and revert the user's choice.
    let _guard = state.write_lock.lock().unwrap();
    let serial = {
        let ctrl = state.controller.lock().unwrap();
        let (_, _, _, serial, ..) = ctrl.snapshot();
        serial.map(str::to_string)
    };
    if let Some(levels_on) = req.levels_enabled {
        let mut cfg = state.config.lock().unwrap();
        cfg.set_dpi_levels_enabled(serial.as_deref(), levels_on);
        if let Err(e) = cfg.save() {
            log::warn!("dpi levels preference save failed: {e}");
        }
    }
    let result = {
        let mut ctrl = state.controller.lock().unwrap();
        ctrl.set_dpi(
            &req.stages,
            &req.stages_y,
            req.active.min(req.stages.len() - 1),
        )
    };
    match result {
        Ok(_) => {
            commit_store(&state);
            {
                let mut cfg = state.config.lock().unwrap();
                cfg.note_dpi_write(
                    serial.as_deref(),
                    &req.stages,
                    &req.stages_y,
                    req.active,
                    if req.xy_y_saved.is_empty() {
                        None
                    } else {
                        Some(&req.xy_y_saved)
                    },
                );
                if let Err(e) = cfg.save() {
                    log::warn!("dpi stages snapshot save failed: {e}");
                }
            }
            // Synapse's background manager may normalize a count=1 write into a
            // 5-stage table of identical values. One bounded readback + re-assert
            // keeps the single-stage OFF state from silently flipping back, while
            // preserving the single stage's independent Y value.
            if req.stages.len() == 1 {
                let state = Arc::clone(&state);
                let single = req.stages[0];
                let single_y = req.stages_y.first().copied().unwrap_or(single);
                std::thread::spawn(move || {
                    std::thread::sleep(std::time::Duration::from_millis(700));
                    let _guard = state.write_lock.lock().unwrap();
                    let needs_fix = {
                        let mut ctrl = state.controller.lock().unwrap();
                        if ctrl.refresh_dpi().is_err() {
                            false
                        } else {
                            let snap = ctrl.dpi_snapshot();
                            snap.0.len() > 1 && snap.0.iter().all(|v| *v == single)
                        }
                    };
                    if needs_fix {
                        let fixed = {
                            let mut ctrl = state.controller.lock().unwrap();
                            ctrl.set_dpi(&[single], &[single_y], 0).is_ok()
                        };
                        if fixed {
                            log::info!("re-asserted single DPI stage after Synapse normalization");
                            commit_store(&state);
                        }
                    }
                });
            }
            Json(ApiResult::ok(Empty {}))
        }
        Err(e) => Json(ApiResult::err(err_msg(e))),
    }
}

/// Persist the "sensitivity levels" switch without touching HID. The UI sends
/// the switch together with the DPI write in `/api/dpi` so preference and
/// hardware state are committed atomically.
async fn set_dpi_levels(
    State(state): State<Arc<AppState>>,
    Json(req): Json<SetDpiLevelsRequest>,
) -> Json<ApiResult<Empty>> {
    let _guard = state.write_lock.lock().unwrap();
    let serial = {
        let ctrl = state.controller.lock().unwrap();
        let (_, _, _, serial, ..) = ctrl.snapshot();
        serial.map(str::to_string)
    };
    {
        let mut cfg = state.config.lock().unwrap();
        cfg.set_dpi_levels_enabled(serial.as_deref(), req.enabled);
        if let Err(e) = cfg.save() {
            log::warn!("dpi levels preference save failed: {e}");
        }
    }
    Json(ApiResult::ok(Empty {}))
}

async fn cycle_dpi(State(state): State<Arc<AppState>>) -> Json<ApiResult<Empty>> {
    let mut ctrl = state.controller.lock().unwrap();
    match ctrl.cycle_dpi() {
        Ok(_) => Json(ApiResult::ok(Empty {})),
        Err(e) => Json(ApiResult::err(err_msg(e))),
    }
}

async fn set_lighting(
    State(state): State<Arc<AppState>>,
    Json(req): Json<SetLightingRequest>,
) -> Json<ApiResult<Empty>> {
    let color = match Rgb::from_hex(&req.color) {
        Some(c) => c,
        None => return Json(ApiResult::err("Invalid color; use rrggbb")),
    };
    let result = {
        let mut ctrl = state.controller.lock().unwrap();
        ctrl.set_lighting(parse_effect(&req.effect), color, req.brightness)
    };
    match result {
        Ok(_) => {
            commit_store(&state);
            Json(ApiResult::ok(Empty {}))
        }
        Err(e) => Json(ApiResult::err(err_msg(e))),
    }
}

async fn set_brightness(
    State(state): State<Arc<AppState>>,
    Json(req): Json<SetBrightnessRequest>,
) -> Json<ApiResult<Empty>> {
    let result = {
        let mut ctrl = state.controller.lock().unwrap();
        ctrl.set_brightness(req.percent.min(100))
    };
    match result {
        Ok(_) => {
            commit_store(&state);
            Json(ApiResult::ok(Empty {}))
        }
        Err(e) => Json(ApiResult::err(err_msg(e))),
    }
}

async fn set_idle(
    State(state): State<Arc<AppState>>,
    Json(req): Json<IdleRequest>,
) -> Json<ApiResult<Empty>> {
    let result = {
        let mut ctrl = state.controller.lock().unwrap();
        ctrl.set_idle(req.seconds)
    };
    match result {
        Ok(_) => {
            commit_store(&state);
            Json(ApiResult::ok(Empty {}))
        }
        Err(e) => Json(ApiResult::err(err_msg(e))),
    }
}

async fn set_low_battery(
    State(state): State<Arc<AppState>>,
    Json(req): Json<LowBatteryRequest>,
) -> Json<ApiResult<Empty>> {
    let result = {
        let mut ctrl = state.controller.lock().unwrap();
        ctrl.set_low_battery(req.percent.min(100))
    };
    match result {
        Ok(_) => {
            commit_store(&state);
            Json(ApiResult::ok(Empty {}))
        }
        Err(e) => Json(ApiResult::err(err_msg(e))),
    }
}

/// Simulated-only battery/charging control for exercising the charging icon
/// and Synapse SMIL animation without plugging/unplugging the real mouse.
#[derive(Deserialize)]
struct SimBatteryRequest {
    battery_raw: u8,
    charging: bool,
}

async fn set_sim_battery(
    State(state): State<Arc<AppState>>,
    Json(req): Json<SimBatteryRequest>,
) -> Json<ApiResult<Empty>> {
    let mut ctrl = state.controller.lock().unwrap();
    if !ctrl.mock_set_battery(req.battery_raw, req.charging) {
        return Json(ApiResult::err("simulated mode only"));
    }
    if let Err(e) = ctrl.refresh_battery() {
        return Json(ApiResult::err(err_msg(e)));
    }
    Json(ApiResult::ok(Empty {}))
}

async fn get_device_mode(State(state): State<Arc<AppState>>) -> Json<ApiResult<DeviceModeDto>> {
    let mut ctrl = state.controller.lock().unwrap();
    match ctrl.device_mode() {
        Ok(v) => Json(ApiResult::ok(DeviceModeDto { value: v })),
        Err(e) => Json(ApiResult::err(err_msg(e))),
    }
}

async fn set_device_mode(
    State(state): State<Arc<AppState>>,
    Json(req): Json<DeviceModeRequest>,
) -> Json<ApiResult<Empty>> {
    let mut ctrl = state.controller.lock().unwrap();
    match ctrl.set_device_mode(req.mode) {
        Ok(_) => Json(ApiResult::ok(Empty {})),
        Err(e) => Json(ApiResult::err(err_msg(e))),
    }
}

async fn get_profiles(State(state): State<Arc<AppState>>) -> Json<ApiResult<Vec<ProfileDto>>> {
    let cfg = state.config.lock().unwrap();
    let mut out: Vec<ProfileDto> = cfg.profiles.values().map(|p| ProfileDto {
        name: p.name.clone(),
        polling_hz: p.polling_hz,
        dpi_stages: p.dpi_stages.clone(),
        active_dpi_stage: p.active_dpi_stage,
        effect: effect_name(p.effect),
        color: format!("{:02x}{:02x}{:02x}", p.color.r, p.color.g, p.color.b),
        brightness: p.brightness,
    }).collect();
    out.sort_by(|a, b| a.name.cmp(&b.name));
    Json(ApiResult::ok(out))
}

async fn apply_profile(
    State(state): State<Arc<AppState>>,
    Json(req): Json<ApplyProfileRequest>,
) -> Json<ApiResult<Empty>> {
    let profile = {
        let cfg = state.config.lock().unwrap();
        match cfg.profiles.values().find(|p| p.name == req.name).cloned() {
            Some(p) => p,
            None => return Json(ApiResult::err("Profile not found")),
        }
    };
    let _guard = state.write_lock.lock().unwrap();
    let mut ctrl = state.controller.lock().unwrap();
    // Polling rate is the core of a profile and must succeed. DPI stages and
    // lighting are best-effort: some devices reject a requested DPI table or
    // have no LEDs at all. A failure in an optional capability must not turn
    // an otherwise-applied profile into an error (polling was already written).
    let result = ctrl.set_polling_hz(profile.polling_hz);
    match result {
        Err(e) => return Json(ApiResult::err(err_msg(e))),
        Ok(_) => {}
    }
    if let Err(e) = ctrl.set_dpi(&profile.dpi_stages, &[], profile.active_dpi_stage) {
        log::warn!("profile DPI stages rejected by device: {e}");
    }
    if ctrl.has_lighting() {
        if let Err(e) = ctrl.set_lighting(profile.effect, profile.color, profile.brightness) {
            log::warn!("profile lighting rejected by device: {e}");
        }
    }
    drop(ctrl);
    if let Err(e) = note_manual_rate(&state, profile.polling_hz) {
        log::warn!("could not persist profile idle rate: {e}");
    }
    Json(ApiResult::ok(Empty {}))
}

async fn refresh_device(State(state): State<Arc<AppState>>) -> Json<ApiResult<DeviceStatus>> {
    {
        let mut ctrl = state.controller.lock().unwrap();
        if let Err(e) = ctrl.refresh() {
            return Json(ApiResult::err(err_msg(e)));
        }
    }
    // Synapse MW attach/refresh path: read live hardware state, write it back
    // into the per-device Local Storage cache, then broadcast the runtime.
    {
        let runtime = device_runtime(&state.controller.lock().unwrap());
        let cfg = state.config.lock().unwrap();
        let mut mgr = state.store.lock().unwrap();
        mgr.sync_from_hardware(&runtime, &cfg);
        mgr.broadcast(&runtime, &cfg);
    }
    Json(ApiResult::ok(build_status(&state)))
}

async fn get_store_status(State(state): State<Arc<AppState>>) -> Json<ApiResult<StoreStatus>> {
    let runtime = device_runtime(&state.controller.lock().unwrap());
    let cfg = state.config.lock().unwrap();
    let mut mgr = state.store.lock().unwrap();
    let store = mgr.sync_from_hardware(&runtime, &cfg);
    let status = mgr.status(&store);
    Json(ApiResult::ok(status))
}

async fn export_store(State(state): State<Arc<AppState>>) -> Json<ApiResult<StoreBundle>> {
    let cfg = state.config.lock().unwrap();
    let mgr = state.store.lock().unwrap();
    Json(ApiResult::ok(mgr.export_bundle(&cfg)))
}

async fn import_store(
    State(state): State<Arc<AppState>>,
    Json(bundle): Json<StoreBundle>,
) -> Json<ApiResult<StoreStatus>> {
    let mut cfg = state.config.lock().unwrap();
    let result = {
        let mut mgr = state.store.lock().unwrap();
        mgr.import_bundle(&bundle)
    };
    let (imported, count) = match result {
        Ok(v) => v,
        Err(e) => return Json(ApiResult::err(format!("导入失败: {e}"))),
    };
    *cfg = imported;
    if let Err(e) = cfg.save() {
        return Json(ApiResult::err(format!("Config save failed: {e}")));
    }
    let smart = cfg.smart_polling.clone();
    drop(cfg);
    state.engine.lock().unwrap().set_config(smart);
    let runtime = device_runtime(&state.controller.lock().unwrap());
    let cfg = state.config.lock().unwrap();
    let mut mgr = state.store.lock().unwrap();
    let store = mgr.sync_from_hardware(&runtime, &cfg);
    mgr.broadcast(&runtime, &cfg);
    let status = mgr.status(&store);
    log::info!("imported {count} device configuration(s)");
    Json(ApiResult::ok(status))
}

#[derive(Debug, Deserialize)]
struct MouseImageQuery {
    refresh: Option<String>,
    meta: Option<String>,
}

fn query_flag(v: Option<&String>) -> bool {
    matches!(v.map(|s| s.as_str()), Some("1") | Some("true") | Some("TRUE"))
}

/// Serve the official product image of the currently identified mouse.
/// `?meta=1` returns JSON metadata instead of bytes; `?refresh=1` forces a
/// fresh network download. On failure the image request redirects to the
/// bundled fallback so the custom tab never shows a broken picture.
async fn get_mouse_image(
    State(state): State<Arc<AppState>>,
    Query(q): Query<MouseImageQuery>,
) -> Response {
    let (pid, name, serial) = {
        let ctrl = state.controller.lock().unwrap();
        let (name, pid, _, serial, ..) = ctrl.snapshot();
        (pid, name.to_string(), serial.map(str::to_string))
    };
    let refresh = query_flag(q.refresh.as_ref());
    let want_meta = query_flag(q.meta.as_ref());
    let result = tokio::task::spawn_blocking(move || {
        mouse_image::resolve(pid, &name, serial.as_deref(), refresh)
    })
    .await;
    match result {
        Ok(Ok(img)) => {
            if want_meta {
                Json(ApiResult::ok(MouseImageMetaDto {
                    model: img.model,
                    url: img.url,
                    cached: img.cached,
                    query: img.query,
                    source: img.source.to_string(),
                }))
                .into_response()
            } else {
                (
                    [
                        (header::CONTENT_TYPE, img.mime),
                        (header::CACHE_CONTROL, "public, max-age=86400".to_string()),
                    ],
                    img.bytes,
                )
                    .into_response()
            }
        }
        Ok(Err(e)) => {
            log::warn!("official mouse image unavailable: {e}");
            if want_meta {
                Json(ApiResult::<MouseImageMetaDto>::err(e)).into_response()
            } else {
                Redirect::temporary("/mouse.png").into_response()
            }
        }
        Err(e) => {
            if want_meta {
                Json(ApiResult::<MouseImageMetaDto>::err(e.to_string())).into_response()
            } else {
                Redirect::temporary("/mouse.png").into_response()
            }
        }
    }
}

/// Return the Synapse 4 button diagram resolved for the connected mouse.
async fn get_button_layout(
    State(state): State<Arc<AppState>>,
    Query(q): Query<MouseImageQuery>,
) -> Json<ApiResult<ButtonLayoutDto>> {
    let (pid, name, serial) = {
        let ctrl = state.controller.lock().unwrap();
        let (name, pid, _, serial, ..) = ctrl.snapshot();
        (pid, name.to_string(), serial.map(str::to_string))
    };
    let refresh = query_flag(q.refresh.as_ref());
    let dto = tokio::task::spawn_blocking(move || {
        button_layout::resolve(pid, &name, serial.as_deref(), refresh)
    })
    .await
    .unwrap_or_else(|_| button_layout::fallback_layout(0));
    Json(ApiResult::ok(dto))
}

/// Serve the official `prd-3x` product render used by Synapse 4's Custom Keys
/// view; its 300x340 display box is exactly aligned with the hotspot canvas.
async fn get_button_image(
    State(state): State<Arc<AppState>>,
    Query(q): Query<MouseImageQuery>,
) -> Response {
    let (pid, name, serial) = {
        let ctrl = state.controller.lock().unwrap();
        let (name, pid, _, serial, ..) = ctrl.snapshot();
        (pid, name.to_string(), serial.map(str::to_string))
    };
    let refresh = query_flag(q.refresh.as_ref());
    let result = tokio::task::spawn_blocking(move || {
        button_layout::resolve_button_image(pid, &name, serial.as_deref(), refresh)
    })
    .await;
    match result {
        Ok(Some((bytes, mime))) => (
            [
                (header::CONTENT_TYPE, mime),
                (header::CACHE_CONTROL, "public, max-age=86400".to_string()),
            ],
            bytes,
        )
            .into_response(),
        _ => Redirect::temporary("/api/mouse-image").into_response(),
    }
}

#[derive(Serialize)]
struct DiscoverEntry {
    vid: u16,
    pid: u16,
    name: String,
    path: String,
}

async fn discover_devices(State(state): State<Arc<AppState>>) -> Json<ApiResult<Vec<DiscoverEntry>>> {
    if state.simulated {
        return Json(ApiResult::ok(vec![DiscoverEntry {
            vid: VENDOR_ID,
            pid: consts::PID_HYPERSPEED_WIRELESS,
            name: "Simulated Cobra HyperSpeed".to_string(),
            path: "mock://".to_string(),
        }]));
    }
    match hidwin::discover(VENDOR_ID) {
        Ok(devs) => {
            let out = devs.into_iter().map(|d| DiscoverEntry {
                vid: d.vid,
                pid: d.pid,
                name: winrazer::protocol::devices::profile_for_pid(d.pid).name.to_string(),
                path: d.path.to_string_lossy().to_string(),
            }).collect();
            Json(ApiResult::ok(out))
        }
        Err(e) => Json(ApiResult::err(err_msg(e))),
    }
}

// ---------- Local executable browser for game rules ----------

#[derive(Debug, Deserialize)]
struct BrowseGamesQuery {
    path: Option<String>,
}

fn default_game_root() -> PathBuf {
    PathBuf::from(r"C:\")
}

fn game_root_entries() -> Vec<GameFileEntry> {
    let mut paths = vec![
        default_game_root(),
        PathBuf::from(r"C:\Program Files"),
        PathBuf::from(r"C:\Program Files (x86)"),
    ];
    if let Some(home) = std::env::var_os("USERPROFILE") {
        paths.push(PathBuf::from(home).join("Desktop"));
    }
    paths
        .into_iter()
        .filter(|p| p.is_dir())
        .map(|p| GameFileEntry {
            name: p
                .file_name()
                .map(|n| n.to_string_lossy().to_string())
                .unwrap_or_else(|| p.to_string_lossy().to_string()),
            path: p.to_string_lossy().to_string(),
            is_dir: true,
        })
        .collect()
}

fn browse_dir(requested: PathBuf) -> Result<GameBrowseDto, String> {
    let dir = if requested.as_os_str().is_empty() || !requested.is_dir() {
        default_game_root()
    } else {
        requested
    };
    let mut entries = Vec::new();
    for item in std::fs::read_dir(&dir).map_err(|e| e.to_string())? {
        let item = item.map_err(|e| e.to_string())?;
        let name = item.file_name().to_string_lossy().to_string();
        let is_dir = item.file_type().map_err(|e| e.to_string())?.is_dir();
        if !is_dir && !name.to_ascii_lowercase().ends_with(".exe") {
            continue;
        }
        entries.push(GameFileEntry {
            name,
            path: item.path().to_string_lossy().to_string(),
            is_dir,
        });
    }
    entries.sort_by(|a, b| match (a.is_dir, b.is_dir) {
        (true, false) => std::cmp::Ordering::Less,
        (false, true) => std::cmp::Ordering::Greater,
        _ => a.name.to_ascii_lowercase().cmp(&b.name.to_ascii_lowercase()),
    });
    let parent = dir
        .parent()
        .map(|p| p.to_string_lossy().to_string())
        .filter(|p| !p.is_empty());
    Ok(GameBrowseDto {
        path: dir.to_string_lossy().to_string(),
        parent,
        entries,
        roots: game_root_entries(),
    })
}

async fn browse_games(Query(q): Query<BrowseGamesQuery>) -> Json<ApiResult<GameBrowseDto>> {
    let requested = q.path.map(PathBuf::from).unwrap_or_else(default_game_root);
    match tokio::task::spawn_blocking(move || browse_dir(requested)).await {
        Ok(Ok(dto)) => Json(ApiResult::ok(dto)),
        Ok(Err(e)) => Json(ApiResult::err(e)),
        Err(e) => Json(ApiResult::err(e.to_string())),
    }
}

const ICON_SCRIPT: &str = r#"
[Console]::OutputEncoding = [System.Text.Encoding]::UTF8
$OutputEncoding = [System.Text.Encoding]::UTF8
Add-Type -AssemblyName System.Drawing
$p = $env:GAME_EXE_PATH
$item = Get-Item -LiteralPath $p
$vi = $item.VersionInfo
$name = $vi.FileDescription
if ([string]::IsNullOrWhiteSpace($name)) { $name = $vi.ProductName }
if ([string]::IsNullOrWhiteSpace($name)) { $name = [System.IO.Path]::GetFileNameWithoutExtension($p) }
$iconB64 = ''
try {
  $icon = [System.Drawing.Icon]::ExtractAssociatedIcon($p)
  if ($null -ne $icon) {
    $bmp = $icon.ToBitmap()
    $ms = New-Object System.IO.MemoryStream
    $bmp.Save($ms, [System.Drawing.Imaging.ImageFormat]::Png)
    $iconB64 = [Convert]::ToBase64String($ms.ToArray())
    $bmp.Dispose()
    $ms.Dispose()
    $icon.Dispose()
  }
} catch { }
"NAME=$name`nICON=$iconB64"
"#;

fn ps_value(text: &str, prefix: &str) -> Option<String> {
    text.lines()
        .find_map(|line| line.trim().strip_prefix(prefix))
        .map(|v| v.trim().to_string())
}

fn inspect_exe(path: PathBuf) -> Result<GameInfoDto, String> {
    let is_exe = path
        .extension()
        .map(|e| e.eq_ignore_ascii_case("exe"))
        .unwrap_or(false);
    if !is_exe || !path.is_file() {
        return Err("请选择一个 .exe 文件".to_string());
    }
    let stem = path
        .file_stem()
        .map(|s| s.to_string_lossy().to_string())
        .unwrap_or_else(|| "game".to_string());
    let output = Command::new("powershell.exe")
        .args(["-NoProfile", "-NonInteractive", "-Command", ICON_SCRIPT])
        .env("GAME_EXE_PATH", &path)
        .output()
        .map_err(|e| format!("无法读取图标: {e}"))?;
    let text = String::from_utf8_lossy(&output.stdout);
    let name = ps_value(&text, "NAME=")
        .filter(|v| !v.is_empty())
        .unwrap_or_else(|| stem.clone());
    let icon_b64 = ps_value(&text, "ICON=").unwrap_or_default();
    let icon = if icon_b64.is_empty() {
        String::new()
    } else {
        format!("data:image/png;base64,{icon_b64}")
    };
    Ok(GameInfoDto {
        name: name.chars().take(80).collect(),
        process: stem,
        icon,
    })
}

async fn inspect_game(Json(req): Json<InspectGameRequest>) -> Json<ApiResult<GameInfoDto>> {
    let path = PathBuf::from(req.path);
    match tokio::task::spawn_blocking(move || inspect_exe(path)).await {
        Ok(Ok(info)) => Json(ApiResult::ok(info)),
        Ok(Err(e)) => Json(ApiResult::err(e)),
        Err(e) => Json(ApiResult::err(e.to_string())),
    }
}

/// Inspect an exe chosen in the browser's native file dialog. The file is
/// uploaded as base64, written briefly to a temp file, and read with the same
/// Windows icon/version-info code used by the path-based endpoint.
async fn inspect_upload(Json(req): Json<InspectUploadRequest>) -> Json<ApiResult<GameInfoDto>> {
    if !req.name.to_ascii_lowercase().ends_with(".exe") {
        return Json(ApiResult::err("请选择一个 .exe 文件".to_string()));
    }
    let bytes = match base64::engine::general_purpose::STANDARD.decode(&req.data) {
        Ok(b) => b,
        Err(e) => return Json(ApiResult::err(format!("文件数据无效: {e}"))),
    };
    let original = req.name.clone();
    match tokio::task::spawn_blocking(move || {
        let stem = PathBuf::from(&original)
            .file_stem()
            .map(|s| s.to_string_lossy().to_string())
            .unwrap_or_else(|| "game".to_string());
        let safe: String = original
            .chars()
            .map(|c| {
                if c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '-') {
                    c
                } else {
                    '_'
                }
            })
            .collect();
        let stamp = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_nanos())
            .unwrap_or(0);
        let dir = std::env::temp_dir().join("winrazer-game-upload");
        std::fs::create_dir_all(&dir).map_err(|e| format!("无法创建临时目录: {e}"))?;
        let path = dir.join(format!("{}_{}.{}", std::process::id(), stamp, safe));
        std::fs::write(&path, &bytes).map_err(|e| format!("无法保存临时文件: {e}"))?;
        let temp_stem = path
            .file_stem()
            .map(|s| s.to_string_lossy().to_string())
            .unwrap_or_default();
        let result = inspect_exe(path.clone());
        let _ = std::fs::remove_file(&path);
        let mut info = result?;
        info.process = stem.clone();
        if info.name == temp_stem {
            info.name = stem;
        }
        Ok::<GameInfoDto, String>(info)
    })
    .await
    {
        Ok(Ok(info)) => Json(ApiResult::ok(info)),
        Ok(Err(e)) => Json(ApiResult::err(e)),
        Err(e) => Json(ApiResult::err(e.to_string())),
    }
}

/// Background task: periodically tick the smart-polling engine and apply a
/// rate change only when the engine requests one (event-driven, low overhead).
fn spawn_smart_thread(state: Arc<AppState>) {
    std::thread::Builder::new()
        .name("smart-poll".to_string())
        .spawn(move || {
            loop {
                let interval_ms = state.config.lock().unwrap().smart_polling.scan_interval_ms;
                std::thread::sleep(std::time::Duration::from_millis(interval_ms.max(100)));

                // Serialize with manual polling writes so a user selection can
                // never be clobbered by a stale restore action (and vice versa).
                let _guard = state.write_lock.lock().unwrap();
                let mouse_rate = state.controller.lock().unwrap().polling_hz();
                let action = {
                    let mut engine = state.engine.lock().unwrap();
                    if engine.scan_due() {
                        Some(engine.tick(mouse_rate))
                    } else {
                        None
                    }
                };
                if let Some(winrazer::smart_poll::EngineAction::SetRate(hz)) = action {
                    let mut ctrl = state.controller.lock().unwrap();
                    if ctrl.polling_hz() != hz {
                        if let Err(e) = ctrl.set_polling_hz(hz) {
                            // Engine keeps an Idle state that re-asserts the
                            // configured rate on the next scan; nothing lost.
                            log::warn!("smart polling failed to set {hz} Hz: {e:?}");
                        }
                    }
                }
            }
        })
        .expect("failed to spawn smart polling thread");
}

/// Low-overhead watcher for DPI changes made outside WinRazer (Razer Synapse
/// or the physical DPI button). Only the DPI stage report is read, and the
/// device cache is updated only when the hardware snapshot actually changes.
fn spawn_hw_watch_thread(state: Arc<AppState>) {
    std::thread::Builder::new()
        .name("hw-watch".to_string())
        .spawn(move || {
            let mut last_reassert =
                std::time::Instant::now() - std::time::Duration::from_secs(10);
            let mut tick = 0usize;
            loop {
                std::thread::sleep(std::time::Duration::from_millis(2000));
                tick += 1;
                // Serialize with user DPI writes so the watcher never reads a
                // transitional state or re-asserts count=1 right after the user
                // turned levels ON.
                let _guard = state.write_lock.lock().unwrap();
                let (changed, snap) = {
                    let mut ctrl = state.controller.lock().unwrap();
                    // Refresh battery + charging state every ~8s so the tab and
                    // overview badges track live charging without extra polling.
                    if tick % 4 == 0 {
                        let _ = ctrl.refresh_battery();
                    }
                    let before = ctrl.dpi_snapshot();
                    if ctrl.refresh_dpi().is_err() {
                        continue;
                    }
                    let after = ctrl.dpi_snapshot();
                    (after != before, after)
                };
                let serial = {
                    let ctrl = state.controller.lock().unwrap();
                    let (_, _, _, serial, ..) = ctrl.snapshot();
                    serial.map(str::to_string)
                };
                // No explicit preference yet: 5 identical stages are the
                // normalized form of levels OFF, so re-assert count=1 too.
                let levels_off = state
                    .config
                    .lock()
                    .unwrap()
                    .dpi_levels_enabled(serial.as_deref())
                    != Some(true);
                let mut reasserted = false;
                // Synapse's background manager can rewrite our count=1 back into
                // 5 identical stages. While the user's switch is OFF, re-assert
                // count=1 (at most once every 4s) so Synapse and the cache stay OFF.
                if levels_off
                    && snap.0.len() > 1
                    && snap.0.iter().all(|&v| v == snap.0[0])
                    && (snap.1.is_empty() || snap.1.iter().all(|&v| v == snap.0[0]))
                    && last_reassert.elapsed() >= std::time::Duration::from_secs(4)
                {
                    let i = snap.2.min(snap.0.len() - 1);
                    let x = snap.0[i];
                    let y = snap.1.get(i).copied().unwrap_or(x);
                    let fixed = {
                        let mut ctrl = state.controller.lock().unwrap();
                        ctrl.set_dpi(&[x], &[y], 0).is_ok()
                    };
                    if fixed {
                        last_reassert = std::time::Instant::now();
                        reasserted = true;
                        log::info!("hw-watch re-asserted single DPI stage (levels OFF)");
                    }
                }
                if changed || reasserted || tick % 4 == 0 {
                    let runtime = device_runtime(&state.controller.lock().unwrap());
                    let cfg = state.config.lock().unwrap();
                    let mut mgr = state.store.lock().unwrap();
                    mgr.sync_from_hardware(&runtime, &cfg);
                    mgr.broadcast(&runtime, &cfg);
                }
            }
        })
        .expect("failed to spawn hardware watch thread");
}

/// Minimal logger (replaces env_logger + jiff to keep the single-file exe small).
/// honours RUST_LOG=off|error|warn|info|debug|trace (default: info).
struct MiniLogger;

impl log::Log for MiniLogger {
    fn enabled(&self, metadata: &log::Metadata) -> bool {
        metadata.level() <= log::max_level()
    }
    fn log(&self, record: &log::Record) {
        if self.enabled(record.metadata()) {
            let line = format!("[{}] {}", record.level(), record.args());
            eprintln!("{line}");
            // With windows_subsystem="windows" stderr is invisible, so persist
            // a small log file for diagnostics.
            let path = winrazer::config::Config::path()
                .parent()
                .unwrap_or_else(|| std::path::Path::new("."))
                .join("winrazer.log");
            if let Ok(meta) = std::fs::metadata(&path) {
                if meta.len() > 512 * 1024 {
                    let _ = std::fs::remove_file(&path);
                }
            }
            if let Ok(mut f) = std::fs::OpenOptions::new()
                .create(true)
                .append(true)
                .open(&path)
            {
                use std::io::Write;
                let _ = writeln!(f, "{line}");
            }
        }
    }
    fn flush(&self) {}
}

fn init_logger() {
    let level = match std::env::var("RUST_LOG")
        .unwrap_or_default()
        .to_ascii_lowercase()
    {
        s if s.contains("off") => log::LevelFilter::Off,
        s if s.contains("error") => log::LevelFilter::Error,
        s if s.contains("warn") => log::LevelFilter::Warn,
        s if s.contains("trace") => log::LevelFilter::Trace,
        s if s.contains("debug") => log::LevelFilter::Debug,
        _ => log::LevelFilter::Info,
    };
    static LOGGER: MiniLogger = MiniLogger;
    let _ = log::set_logger(&LOGGER);
    log::set_max_level(level);
}

fn main() {
    init_logger();
    let args = Args::parse();
    let shutdown = Arc::new(std::sync::atomic::AtomicBool::new(false));
    let (ready_tx, ready_rx) = std::sync::mpsc::channel::<(String, bool)>();

    let bg_shutdown = Arc::clone(&shutdown);
    std::thread::Builder::new()
        .name("winrazer-backend".into())
        .spawn(move || {
            let rt = tokio::runtime::Builder::new_multi_thread()
                .enable_all()
                .build()
                .expect("tokio runtime");
            rt.block_on(run_server(args, bg_shutdown, ready_tx));
        })
        .expect("spawn backend thread");

    let Ok((url, show_on_start)) = ready_rx.recv() else {
        return;
    };
    if let Err(e) = desktop::run(&url, "WinRazer", show_on_start, Arc::clone(&shutdown)) {
        log::error!("Desktop window error: {e}");
    }
    shutdown.store(true, std::sync::atomic::Ordering::Relaxed);
}

async fn run_server(
    args: Args,
    shutdown: Arc<std::sync::atomic::AtomicBool>,
    ready_tx: std::sync::mpsc::Sender<(String, bool)>,
) {

    if args.simulate {
        Config::set_config_file_name("config-sim.json");
    }
    let mut config = Config::load_or_default();
    // Keep the HKCU Run entry consistent with the persisted preference.
    match startup::is_run_at_startup() {
        Ok(actual) if actual != config.start_with_windows => {
            if let Err(e) = startup::set_run_at_startup(config.start_with_windows) {
                log::warn!("Failed to sync Windows startup entry: {e}");
            }
        }
        Err(e) => log::warn!("Failed to read Windows startup entry: {e}"),
        _ => {}
    }
    let force_rate2 = config.force_polling_rate2;

    let mut controller = if args.simulate {
        log::info!("Using SIMULATED mouse");
        AnyController::Mock(Box::new(MouseController::new(
            MockTransport::new(consts::PID_HYPERSPEED_WIRELESS),
            force_rate2,
        )))
    } else {
        log::info!("Opening real HID mouse (VID {:#06x})", VENDOR_ID);
        match hidwin::open_best(VENDOR_ID) {
            Ok(dev) => AnyController::Real(Box::new(MouseController::new(dev, force_rate2))),
            Err(e) => {
                log::warn!("No real device available ({e:?}); falling back to SIMULATED mouse");
                AnyController::Mock(Box::new(MouseController::new(
                    MockTransport::new(consts::PID_HYPERSPEED_WIRELESS),
                    force_rate2,
                )))
            }
        }
    };

    // Initial device read MUST happen before deriving the device key: the
    // controller's PID/serial are populated by `refresh()`.
    if let Err(e) = controller.refresh() {
        log::warn!("Initial device refresh failed: {e:?}");
    }
    let simulated = matches!(controller, AnyController::Mock(_));
    let serial = controller.snapshot().3.map(str::to_string);
    let pid = controller.snapshot().1;
    // When the hardware rate matches the active device profile's rate, that is
    // the authoritative original configuration: align smart polling's idle
    // target so game exit restores it rather than a stale idle_hz.
    let hw_hz = controller.polling_hz();
    let profile_hz = config.profile_for(serial.as_deref().unwrap_or("")).polling_hz;
    if config.smart_polling.enabled
        && hw_hz > 0
        && hw_hz == profile_hz
        && config.smart_polling.idle_hz != hw_hz
    {
        log::info!(
            "syncing smart-polling idle rate {} -> profile/device {} Hz",
            config.smart_polling.idle_hz,
            hw_hz
        );
        config.smart_polling.idle_hz = hw_hz;
        if let Err(e) = config.save() {
            log::warn!("failed to persist synced idle rate: {e}");
        }
    }
    let smart_config = config.smart_polling.clone();
    let store = DeviceStoreManager::open(pid, serial.as_deref());
    let state = Arc::new(AppState {
        controller: Mutex::new(controller),
        write_lock: Mutex::new(()),
        config: Mutex::new(config),
        store: Mutex::new(store),
        engine: Mutex::new(SmartPollingEngine::new(smart_config)),
        simulated,
    });

    // Synapse attach sequence: read live HID state, materialize/merge the
    // per-device cache, then publish the runtime.
    {
        let runtime = device_runtime(&state.controller.lock().unwrap());
        let cfg = state.config.lock().unwrap();
        let mut mgr = state.store.lock().unwrap();
        let cached = mgr.sync_from_hardware(&runtime, &cfg);
        mgr.broadcast(&runtime, &cfg);
        log::info!(
            "Device store {} ready (schema v{}, {} profile(s))",
            mgr.current_key,
            cached.schema_version,
            cached.profiles.len()
        );
    }

    spawn_smart_thread(Arc::clone(&state));
    if !simulated {
        spawn_hw_watch_thread(Arc::clone(&state));
    }

    let api = Router::new()
        .route("/api/status", get(get_status))
        .route("/api/settings", get(get_settings).put(put_settings))
        .route("/api/startup", put(put_startup))
        .route("/api/smart-poll/config", put(put_smart_poll_tuning))
        .route("/api/smart-poll/games", put(put_game_rules))
        .route("/api/smart-poll/enabled", put(put_smart_poll_enabled))
        .route("/api/buttons", get(get_buttons).put(put_buttons))
        .route("/api/polling", post(set_polling))
        .route("/api/dpi", post(set_dpi))
        .route("/api/dpi/levels", post(set_dpi_levels))
        .route("/api/dpi/cycle", post(cycle_dpi))
        .route("/api/lighting", post(set_lighting))
        .route("/api/brightness", post(set_brightness))
        .route("/api/idle", post(set_idle))
        .route("/api/low-battery", post(set_low_battery))
        .route("/api/sim/battery", post(set_sim_battery))
        .route("/api/device-mode", get(get_device_mode).post(set_device_mode))
        .route("/api/profiles", get(get_profiles))
        .route("/api/profiles/apply", post(apply_profile))
        .route("/api/refresh", post(refresh_device))
        .route("/api/store", get(get_store_status))
        .route("/api/store/export", get(export_store))
        .route("/api/store/import", post(import_store))
        .route("/api/mouse-image", get(get_mouse_image))
        .route("/api/button-layout", get(get_button_layout))
        .route("/api/button-image", get(get_button_image))
        .route("/api/discover", get(discover_devices))
        .route("/api/games/browse", get(browse_games))
        .route("/api/games/inspect", post(inspect_game))
        .route("/api/games/inspect_upload", post(inspect_upload))
        .layer(DefaultBodyLimit::max(512 * 1024 * 1024))
        .with_state(Arc::clone(&state));

    let cors = CorsLayer::new().allow_origin(Any).allow_methods(Any).allow_headers(Any);
    let app = Router::new()
        .merge(api)
        .fallback(embedded::serve_asset)
        .layer(cors);

    let addr = SocketAddr::from(([127, 0, 0, 1], args.port));
    let url = format!("http://127.0.0.1:{}", args.port);

    // Reuse an already running instance: focus its desktop window instead of
    // stacking a second tray icon or binding the same port twice.
    if std::net::TcpStream::connect_timeout(&addr, std::time::Duration::from_millis(400)).is_ok() {
        log::info!("WinRazer already running at {url}; showing existing window");
        desktop::show_existing();
        return;
    }

    if !args.no_tray {
        if let Err(e) = tray::spawn(url.clone(), Arc::clone(&state), Arc::clone(&shutdown)) {
            log::warn!("Failed to create tray icon: {e}");
        }
    }

    let listener = tokio::net::TcpListener::bind(addr).await.expect("failed to bind");
    let actual_url = format!(
        "http://127.0.0.1:{}",
        listener.local_addr().map(|a| a.port()).unwrap_or(args.port)
    );
    log::info!("WinRazer desktop listening on {actual_url}");
    // Manual launch always opens the desktop window; only background/tray
    // startup (`--tray` or `--no-browser`) keeps it hidden in the taskbar.
    let show_on_start = !args.no_browser && !args.tray;
    let _ = ready_tx.send((actual_url, show_on_start));

    let shutdown_wait = Arc::clone(&shutdown);
    axum::serve(listener, app)
        .with_graceful_shutdown(async move {
            loop {
                if shutdown_wait.load(std::sync::atomic::Ordering::Relaxed) {
                    break;
                }
                tokio::time::sleep(std::time::Duration::from_millis(200)).await;
            }
        })
        .await
        .expect("server error");
    shutdown.store(true, std::sync::atomic::Ordering::Relaxed);
}
