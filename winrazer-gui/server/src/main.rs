// SPDX-License-Identifier: GPL-2.0-or-later                                        // 开源许可证标识 GPL-2.0-or-later
// WinRazer local API server. Bridges the native HID controller to the              // WinRazer 本地 API 服务端 Bridges 原生 HID 控制器 到
// Leptos WASM UI over a small REST API bound to 127.0.0.1 only.                    // Leptos WASM UI over 小 REST API bound 到 127.0.0.1 仅
#![cfg_attr(windows, windows_subsystem = "windows")]                                // crate 级属性配置

use axum::extract::{DefaultBodyLimit, Query, State};                                // 引入 axum::extract::{DefaultBodyLimit, Query, State}
use axum::http::header;                                                             // 引入 axum::http::header
use axum::response::{IntoResponse, Redirect, Response};                             // 引入 axum::response::{IntoResponse, Redirect, Response}
use axum::routing::{get, post, put};                                                // 引入 axum::routing::{get, post, put}
use axum::{Json, Router};                                                           // 引入 axum::{Json, Router}
use base64::Engine;                                                                 // 引入 base64::Engine
use clap::Parser;                                                                   // 引入 clap::Parser
use serde::{Deserialize, Serialize};                                                // 引入 serde::{Deserialize, Serialize}
use std::net::SocketAddr;                                                           // 引入 std::net::SocketAddr
use std::os::windows::process::CommandExt;                                          // 引入 Windows 进程创建标志扩展（CREATE_NO_WINDOW）
use std::path::PathBuf;                                                             // 引入 std::path::PathBuf
use std::process::Command;                                                          // 引入 std::process::Command

const CREATE_NO_WINDOW: u32 = 0x0800_0000;                                          // Win32 CREATE_NO_WINDOW：子进程不创建控制台窗口
use std::sync::{Arc, Mutex};                                                        // 引入 std::sync::{Arc, Mutex}
use tower_http::cors::{Any, CorsLayer};                                             // 引入 tower_http::cors::{Any, CorsLayer}
use winrazer::config::{ButtonBinding, ButtonConfig, Config, GameRule, LightingEffect, SmartPollingConfig, Theme};  // 引入 winrazer::config::{ButtonBinding, ButtonConfig, Config, GameRule, LightingEffect, SmartPollingConfig, Theme}
use winrazer::device_store::{DeviceRuntime, DeviceStoreManager, StoreBundle, StoreStatus};  // 引入 winrazer::device_store::{DeviceRuntime, DeviceStoreManager, StoreBundle, StoreStatus}
use winrazer::controller::MouseController;                                          // 引入 winrazer::controller::MouseController
use winrazer::protocol::commands::{consts, Rgb};                                    // 引入 winrazer::protocol::commands::{consts, Rgb}
use winrazer::smart_poll::{SmartPollingEngine, SmartPollState};                     // 引入 winrazer::smart_poll::{SmartPollingEngine, SmartPollState}
use winrazer::transport::mock::MockTransport;                                       // 引入 winrazer::transport::mock::MockTransport
use winrazer::transport::{hidwin, TransportError};                                  // 引入 winrazer::transport::{hidwin, TransportError}
use winrazer::VENDOR_ID;                                                            // 引入 winrazer::VENDOR_ID

mod button_layout;                                                                  // 私有模块 button_layout
mod desktop;                                                                        // 私有模块 desktop
mod embedded;                                                                       // 私有模块 embedded
mod mouse_image;                                                                    // 私有模块 mouse_image
mod tray;                                                                           // 私有模块 tray
use winrazer::startup;                                                              // 引入 winrazer::startup
use winrazer_api_types::*;                                                          // 引入 winrazer_api_types::*

#[derive(Parser, Debug)]                                                            // 自动派生 Parser、Debug
#[command(name = "winrazer-server", version, about = "WinRazer local GUI API server")]  // 编译器或框架属性
struct Args {                                                                       // 结构体 Args：参数列表
    /// TCP port for the local server                                               // TCP port 为 本地 服务端
    #[arg(short, long, default_value_t = 8731)]                                     // 定义命令行参数与默认值
    port: u16,                                                                      // 函数参数 port：端口
    /// Use the simulated mouse instead of real HID hardware                        // 使用 模拟 鼠标 改为 的 真机 HID 硬件
    #[arg(long)]                                                                    // 定义命令行参数与默认值
    simulate: bool,                                                                 // 函数参数 simulate：simulate
    /// Do not open the browser automatically                                       // Do 不 打开 browser automatically
    #[arg(long)]                                                                    // 定义命令行参数与默认值
    no_browser: bool,                                                               // 函数参数 no_browser：nobrowser
    /// Start in the background with only a taskbar tray icon                       // Start 在 背景 带 仅 任务栏 托盘 icon
    #[arg(long)]                                                                    // 定义命令行参数与默认值
    tray: bool,                                                                     // 函数参数 tray：托盘
    /// Do not create a tray icon (development / headless testing)                  // Do 不 create 托盘 icon (development / headless 测试)
    #[arg(long)]                                                                    // 定义命令行参数与默认值
    no_tray: bool,                                                                  // 函数参数 no_tray：no托盘
}                                                                                   // 当前代码块结束

/// A controller over either the real HID device or the simulator.                  // 控制器 over either 真机 HID 设备 或 simulator.
enum AnyController {                                                                // 枚举 AnyController：AnyController
    Real(Box<MouseController<hidwin::WindowsHidDevice>>),                           // 调用 Real（Real）
    Mock(Box<MouseController<MockTransport>>),                                      // 调用 Mock（Mock）
}                                                                                   // 当前代码块结束

impl AnyController {                                                                // 为 AnyController 实现方法
    fn refresh(&mut self) -> Result<(), TransportError> {                           // 私有函数 refresh：刷新
        match self {                                                                // 按 self 分支匹配
            Self::Real(c) => c.refresh(),                                           // 调用 Self::Real（Self::Real）
            Self::Mock(c) => c.refresh(),                                           // 调用 Self::Mock（Self::Mock）
        }                                                                           // 当前代码块结束
    }                                                                               // 当前代码块结束
    fn refresh_dpi(&mut self) -> Result<(), TransportError> {                       // 私有函数 refresh_dpi：刷新DPI 灵敏度
        match self {                                                                // 按 self 分支匹配
            Self::Real(c) => c.refresh_dpi().map(|_| ()),                           // 调用 Self::Real（Self::Real）
            Self::Mock(c) => c.refresh_dpi().map(|_| ()),                           // 调用 Self::Mock（Self::Mock）
        }                                                                           // 当前代码块结束
    }                                                                               // 当前代码块结束
    fn refresh_battery(&mut self) -> Result<u32, TransportError> {                  // 私有函数 refresh_battery：刷新battery
        match self {                                                                // 按 self 分支匹配
            Self::Real(c) => c.refresh_battery(),                                   // 调用 Self::Real（Self::Real）
            Self::Mock(c) => c.refresh_battery(),                                   // 调用 Self::Mock（Self::Mock）
        }                                                                           // 当前代码块结束
    }                                                                               // 当前代码块结束
    fn charging(&self) -> bool {                                                    // 私有函数 charging：charging
        match self {                                                                // 按 self 分支匹配
            Self::Real(c) => c.state.charging,                                      // 调用 Self::Real（Self::Real）
            Self::Mock(c) => c.state.charging,                                      // 调用 Self::Mock（Self::Mock）
        }                                                                           // 当前代码块结束
    }                                                                               // 当前代码块结束
    fn battery_percent(&self) -> u32 {                                              // 私有函数 battery_percent：读取当前电量百分比
        match self {                                                                // 按 self 分支匹配
            Self::Real(c) => c.state.battery_percent,                               // 真机控制器缓存的电量
            Self::Mock(c) => c.state.battery_percent,                               // 模拟器电量
        }                                                                           // 当前代码块结束
    }                                                                               // 当前代码块结束
    fn mock_set_battery(&mut self, raw: u8, charging: bool) -> bool {               // 私有函数 mock_set_battery：mock设置battery
        match self {                                                                // 按 self 分支匹配
            Self::Real(_) => false,                                                 // 调用 Self::Real（Self::Real）
            Self::Mock(c) => {                                                      // 调用 Self::Mock（Self::Mock）
                let state = c.transport_mut().state();                              // 声明 state（状态）：调用 transport_mut（transportmut）
                let mut st = state.lock().unwrap();                                 // 声明可变变量 st（st）：取出内部值（失败会 panic）
                st.battery_raw = raw;                                               // 设置该对象的 battery_raw 为 原始
                st.charging = charging;                                             // 设置该对象的 charging 为 charging
                true                                                                // 布尔真
            }                                                                       // 当前代码块结束
        }                                                                           // 当前代码块结束
    }                                                                               // 当前代码块结束
    fn dpi_snapshot(&self) -> (Vec<u32>, Vec<u32>, usize) {                         // 私有函数 dpi_snapshot：DPI 灵敏度snapshot
        let s = match self {                                                        // 声明 s（s）：match self {
            Self::Real(c) => &c.state,                                              // 调用 Self::Real（Self::Real）
            Self::Mock(c) => &c.state,                                              // 调用 Self::Mock（Self::Mock）
        };                                                                          // 当前代码块结束
        (s.dpi_stages.clone(), s.dpi_y_stages.clone(), s.active_dpi_stage)          // 调用 （）
    }                                                                               // 当前代码块结束
    fn polling_hz(&self) -> u32 {                                                   // 私有函数 polling_hz：pollingHz 轮询率
        match self {                                                                // 按 self 分支匹配
            Self::Real(c) => c.state.polling_hz,                                    // 调用 Self::Real（Self::Real）
            Self::Mock(c) => c.state.polling_hz,                                    // 调用 Self::Mock（Self::Mock）
        }                                                                           // 当前代码块结束
    }                                                                               // 当前代码块结束
    fn has_lighting(&self) -> bool {                                                // 私有函数 has_lighting：has灯效
        match self {                                                                // 按 self 分支匹配
            Self::Real(c) => c.state.has_lighting,                                  // 调用 Self::Real（Self::Real）
            Self::Mock(c) => c.state.has_lighting,                                  // 调用 Self::Mock（Self::Mock）
        }                                                                           // 当前代码块结束
    }                                                                               // 当前代码块结束
    fn set_polling_hz(&mut self, hz: u32) -> Result<u32, TransportError> {          // 私有函数 set_polling_hz：设置pollingHz 轮询率
        match self {                                                                // 按 self 分支匹配
            Self::Real(c) => c.set_polling_hz(hz),                                  // 调用 Self::Real（Self::Real）
            Self::Mock(c) => c.set_polling_hz(hz),                                  // 调用 Self::Mock（Self::Mock）
        }                                                                           // 当前代码块结束
    }                                                                               // 当前代码块结束
    fn set_dpi(&mut self, stages: &[u32], stages_y: &[u32], active: usize) -> Result<(), TransportError> {  // 私有函数 set_dpi：设置DPI 灵敏度
        match self {                                                                // 按 self 分支匹配
            Self::Real(c) => c.set_dpi_stages_xy(stages, stages_y, active),         // 调用 Self::Real（Self::Real）
            Self::Mock(c) => c.set_dpi_stages_xy(stages, stages_y, active),         // 调用 Self::Mock（Self::Mock）
        }                                                                           // 当前代码块结束
    }                                                                               // 当前代码块结束
    fn cycle_dpi(&mut self) -> Result<(), TransportError> {                         // 私有函数 cycle_dpi：cycleDPI 灵敏度
        match self {                                                                // 按 self 分支匹配
            Self::Real(c) => c.cycle_dpi_stage(),                                   // 调用 Self::Real（Self::Real）
            Self::Mock(c) => c.cycle_dpi_stage(),                                   // 调用 Self::Mock（Self::Mock）
        }                                                                           // 当前代码块结束
    }                                                                               // 当前代码块结束
    fn set_lighting(&mut self, effect: LightingEffect, color: Rgb, brightness: u32) -> Result<(), TransportError> {  // 私有函数 set_lighting：设置灯效
        match self {                                                                // 按 self 分支匹配
            Self::Real(c) => c.set_lighting(effect, color, brightness),             // 调用 Self::Real（Self::Real）
            Self::Mock(c) => c.set_lighting(effect, color, brightness),             // 调用 Self::Mock（Self::Mock）
        }                                                                           // 当前代码块结束
    }                                                                               // 当前代码块结束
    fn set_brightness(&mut self, pct: u32) -> Result<(), TransportError> {          // 私有函数 set_brightness：设置brightness
        match self {                                                                // 按 self 分支匹配
            Self::Real(c) => c.set_brightness(pct),                                 // 调用 Self::Real（Self::Real）
            Self::Mock(c) => c.set_brightness(pct),                                 // 调用 Self::Mock（Self::Mock）
        }                                                                           // 当前代码块结束
    }                                                                               // 当前代码块结束
    fn set_idle(&mut self, seconds: u16) -> Result<(), TransportError> {            // 私有函数 set_idle：设置idle
        match self {                                                                // 按 self 分支匹配
            Self::Real(c) => c.set_idle_time(seconds),                              // 调用 Self::Real（Self::Real）
            Self::Mock(c) => c.set_idle_time(seconds),                              // 调用 Self::Mock（Self::Mock）
        }                                                                           // 当前代码块结束
    }                                                                               // 当前代码块结束
    fn set_low_battery(&mut self, pct: u8) -> Result<(), TransportError> {          // 私有函数 set_low_battery：设置lowbattery
        match self {                                                                // 按 self 分支匹配
            Self::Real(c) => c.set_low_battery_threshold(pct),                      // 调用 Self::Real（Self::Real）
            Self::Mock(c) => c.set_low_battery_threshold(pct),                      // 调用 Self::Mock（Self::Mock）
        }                                                                           // 当前代码块结束
    }                                                                               // 当前代码块结束
    fn device_mode(&mut self) -> Result<u16, TransportError> {                      // 私有函数 device_mode：设备mode
        match self {                                                                // 按 self 分支匹配
            Self::Real(c) => c.get_device_mode(),                                   // 调用 Self::Real（Self::Real）
            Self::Mock(c) => c.get_device_mode(),                                   // 调用 Self::Mock（Self::Mock）
        }                                                                           // 当前代码块结束
    }                                                                               // 当前代码块结束
    fn set_device_mode(&mut self, mode: u8) -> Result<(), TransportError> {         // 私有函数 set_device_mode：设置设备mode
        match self {                                                                // 按 self 分支匹配
            Self::Real(c) => c.set_device_mode(mode),                               // 调用 Self::Real（Self::Real）
            Self::Mock(c) => c.set_device_mode(mode),                               // 调用 Self::Mock（Self::Mock）
        }                                                                           // 当前代码块结束
    }                                                                               // 当前代码块结束
    fn snapshot(                                                                    // 私有函数 snapshot：snapshot
        &self,                                                                      // 语句：&self,
    ) -> (&str, u16, &str, Option<&str>, u32, &[u32], &[u32], usize, u32) {         // 参数/表达式列表结束
        match self {                                                                // 按 self 分支匹配
            Self::Real(c) => (                                                      // 调用 Self::Real（Self::Real）
                &c.state.product_name, c.state.product_id, &c.state.firmware,       // 语句：&c.state.product_name, c.state.product_id, &c.state.fi
                c.state.serial.as_deref(), c.state.battery_percent,                 // 调用 c.state.serial.as_deref（asderef）
                &c.state.dpi_stages, &c.state.dpi_y_stages,                         // 语句：&c.state.dpi_stages, &c.state.dpi_y_stages,
                c.state.active_dpi_stage, c.state.brightness,                       // 语句：c.state.active_dpi_stage, c.state.brightness,
            ),                                                                      // 参数/表达式列表结束
            Self::Mock(c) => (                                                      // 调用 Self::Mock（Self::Mock）
                &c.state.product_name, c.state.product_id, &c.state.firmware,       // 语句：&c.state.product_name, c.state.product_id, &c.state.fi
                c.state.serial.as_deref(), c.state.battery_percent,                 // 调用 c.state.serial.as_deref（asderef）
                &c.state.dpi_stages, &c.state.dpi_y_stages,                         // 语句：&c.state.dpi_stages, &c.state.dpi_y_stages,
                c.state.active_dpi_stage, c.state.brightness,                       // 语句：c.state.active_dpi_stage, c.state.brightness,
            ),                                                                      // 参数/表达式列表结束
        }                                                                           // 当前代码块结束
    }                                                                               // 当前代码块结束
}                                                                                   // 当前代码块结束

struct AppState {                                                                   // 结构体 AppState：AppState
    controller: Mutex<AnyController>,                                               // 语句：controller: Mutex<AnyController>,
    /// Serializes all HID writes (including the hardware watcher's re-assert)      // 序列化 全部 HID 写入 (including 硬件 watcher的 重新声明)
    /// with the preference commit so toggles cannot fight each other.              // 带 用户偏好 提交 因此 toggles 不能 fight 每个 其他
    write_lock: Mutex<()>,                                                          // 调用 write_lock: Mutex<（写入lock: Mutex<）
    config: Mutex<Config>,                                                          // 语句：config: Mutex<Config>,
    /// Synapse-style per-device JSON cache + runtime broadcast.                    // 雷云风格 按设备 JSON 缓存 + 运行时 广播
    store: Mutex<DeviceStoreManager>,                                               // 语句：store: Mutex<DeviceStoreManager>,
    engine: Mutex<SmartPollingEngine>,                                              // 语句：engine: Mutex<SmartPollingEngine>,
    simulated: bool,                                                                // 函数参数 simulated：simulated
}                                                                                   // 当前代码块结束

/// Read the authoritative live hardware state for cache synchronization.           // 读取 权威 实时 硬件 状态 为 缓存 synchronization.
fn device_runtime(ctrl: &AnyController) -> DeviceRuntime {                          // 私有函数 device_runtime：设备runtime
    let (name, pid, fw, serial, battery, dpi, dpi_y, active, brightness) = ctrl.snapshot();  // 调用 let（let）
    DeviceRuntime {                                                                 // 语句：DeviceRuntime {
        product_name: name.to_string(),                                             // 调用 product_name: name.to_string（to字符串）
        product_id: pid,                                                            // 语句：product_id: pid,
        firmware: fw.to_string(),                                                   // 调用 firmware: fw.to_string（to字符串）
        serial: serial.map(str::to_string),                                         // 调用 serial: serial.map（映射）
        polling_hz: ctrl.polling_hz(),                                              // 调用 polling_hz: ctrl.polling_hz（pollingHz 轮询率）
        dpi_stages: dpi.to_vec(),                                                   // 调用 dpi_stages: dpi.to_vec（to向量）
        dpi_y_stages: dpi_y.to_vec(),                                               // 调用 dpi_y_stages: dpi_y.to_vec（to向量）
        active_dpi_stage: active,                                                   // 语句：active_dpi_stage: active,
        brightness,                                                                 // 语句：brightness,
        battery_percent: battery,                                                   // 语句：battery_percent: battery,
    }                                                                               // 当前代码块结束
}                                                                                   // 当前代码块结束

/// Commit the current config + hardware state into the per-device cache and        // 提交 当前 config + 硬件 状态 到 按设备 缓存 并
/// publish a runtime snapshot (Synapse's `saveRuntimeDataToWindowStorage`).        // publish 运行时 快照 (雷云的 `saveRuntimeDataToWindowStorage`).
/// Lock order: controller (released) -> config -> store (never the reverse).       // 锁 order 控制器 (释放) -> config -> store (从不 reverse).
fn commit_store(state: &AppState) {                                                 // 私有函数 commit_store：commit存储
    let runtime = device_runtime(&state.controller.lock().unwrap());                // 声明 runtime（runtime）：调用 device_runtime（设备runtime）
    let cfg = state.config.lock().unwrap();                                         // 声明 cfg（编译配置）：取出内部值（失败会 panic）
    let mut mgr = state.store.lock().unwrap();                                      // 声明可变变量 mgr（mgr）：取出内部值（失败会 panic）
    let mut store = match mgr.load_current() {                                      // 声明可变变量 store（存储）：调用 load_current（加载current）
        Some(s) => s,                                                               // 构造 Some 值
        None => mgr.sync_from_hardware(&runtime, &cfg),                             // 分支 None 返回 调用 sync_from_hardware（同步fromhardware）
    };                                                                              // 当前代码块结束
    store.apply_config(&cfg, &runtime);                                             // 调用 store.apply_config 处理结果
    if let Err(e) = mgr.save_current(&store) {                                      // 若 mgr.save_current(&store) 失败，取出错误 e
        log::warn!("device store commit failed: {e}");                              // 调用 log::warn!（log::warn!）
    }                                                                               // 当前代码块结束
    mgr.broadcast(&runtime, &cfg);                                                  // 调用 mgr.broadcast 处理结果
}                                                                                   // 当前代码块结束

fn err_msg(e: TransportError) -> String {                                           // 私有函数 err_msg：错误消息
    format!("{e:?}")                                                                // 格式化生成字符串
}                                                                                   // 当前代码块结束

fn parse_effect(s: &str) -> LightingEffect {                                        // 私有函数 parse_effect：解析effect
    match s.to_ascii_lowercase().as_str() {                                         // 按 s.to_ascii_lowercase().as_str() 分支匹配
        "off" => LightingEffect::Off,                                               // 字符串字面量条目
        "breathing" => LightingEffect::Breathing,                                   // 字符串字面量条目
        "spectrum" => LightingEffect::Spectrum,                                     // 字符串字面量条目
        "wave" => LightingEffect::Wave,                                             // 字符串字面量条目
        _ => LightingEffect::Static,                                                // 分支 _ 返回 LightingEffect::Static,
    }                                                                               // 当前代码块结束
}                                                                                   // 当前代码块结束

fn effect_name(e: LightingEffect) -> String {                                       // 私有函数 effect_name：effect名称
    match e {                                                                       // 按 e 分支匹配
        LightingEffect::Off => "off",                                               // 语句：LightingEffect::Off => "off",
        LightingEffect::Static => "static",                                         // 语句：LightingEffect::Static => "static",
        LightingEffect::Breathing => "breathing",                                   // 语句：LightingEffect::Breathing => "breathing",
        LightingEffect::Spectrum => "spectrum",                                     // 语句：LightingEffect::Spectrum => "spectrum",
        LightingEffect::Wave => "wave",                                             // 语句：LightingEffect::Wave => "wave",
    }                                                                               // 当前代码块结束
    .to_string()                                                                    // to_string：转为 String
}                                                                                   // 当前代码块结束

fn theme_name(t: Theme) -> String {                                                 // 私有函数 theme_name：theme名称
    match t {                                                                       // 按 t 分支匹配
        Theme::System => "system",                                                  // 语句：Theme::System => "system",
        Theme::Dark => "dark",                                                      // 语句：Theme::Dark => "dark",
        Theme::Light => "light",                                                    // 语句：Theme::Light => "light",
        Theme::RazerGreen => "razer-green",                                         // 语句：Theme::RazerGreen => "razer-green",
    }                                                                               // 当前代码块结束
    .to_string()                                                                    // to_string：转为 String
}                                                                                   // 当前代码块结束

fn parse_theme(s: &str) -> Theme {                                                  // 私有函数 parse_theme：解析theme
    match s.to_ascii_lowercase().as_str() {                                         // 按 s.to_ascii_lowercase().as_str() 分支匹配
        "dark" => Theme::Dark,                                                      // 字符串字面量条目
        "light" => Theme::Light,                                                    // 字符串字面量条目
        "razer-green" => Theme::RazerGreen,                                         // 字符串字面量条目
        _ => Theme::System,                                                         // 分支 _ 返回 Theme::System,
    }                                                                               // 当前代码块结束
}                                                                                   // 当前代码块结束

fn smart_state_string(state: SmartPollState, cfg: &SmartPollingConfig) -> String {  // 私有函数 smart_state_string：智能状态字符串
    match state {                                                                   // 按 state 分支匹配
        SmartPollState::Disabled => "Disabled".to_string(),                         // 调用 SmartPollState::Disabled => "Disable（to字符串）
        SmartPollState::Idle { rate } => format!("Idle ({rate} Hz)"),               // 调用 SmartPollState::Idle { rate } => for（SmartPollState::Idle { rate } => format!）
        SmartPollState::Gaming { rate, game } => {                                  // 语句：SmartPollState::Gaming { rate, game } => {
            let label = cfg                                                         // 声明 label（label）：编译配置
                .games                                                              // 语句：.games
                .get(game)                                                          // get：安全读取 game
                .and_then(|g| g.label.clone().or_else(|| Some(g.process.clone())))  // 链式调用 and_then
                .unwrap_or_else(|| "game".to_string());                             // unwrap_or_else：失败时按闭包计算兜底值
            format!("Gaming: {label} \u{2192} {rate} Hz")                           // 格式化生成字符串
        }                                                                           // 当前代码块结束
    }                                                                               // 当前代码块结束
}                                                                                   // 当前代码块结束

fn build_status(state: &AppState) -> DeviceStatus {                                 // 私有函数 build_status：build状态
    let ctrl = state.controller.lock().unwrap();                                    // 声明 ctrl（ctrl）：取出内部值（失败会 panic）
    let engine = state.engine.lock().unwrap();                                      // 声明 engine（engine）：取出内部值（失败会 panic）
    let cfg = state.config.lock().unwrap();                                         // 声明 cfg（编译配置）：取出内部值（失败会 panic）
    let (name, pid, fw, serial, battery, dpi, dpi_y, active, brightness) = ctrl.snapshot();  // 调用 let（let）
    // 硬件 iProduct 只上报基础型号，联名/限定版名称来自雷云同步的 editionId；        // 合成完整型号名供界面显示
    let display_name = match mouse_image::synced_edition_name(pid, name, serial) {   // 尝试读取雷云同步的限定版名称
        Some(edition) if !edition.eq_ignore_ascii_case(name) && !name.contains(&edition) => { // 版本名与基础型号不同且未重复
            format!("{name} · {edition}")                                           // 拼成 "基础型号 · 限定版名"
        }                                                                           // 拼接分支结束
        _ => name.to_string(),                                                      // 无版本信息时显示硬件基础型号
    };                                                                              // 显示名确定
    let smart = engine.state();                                                     // 声明 smart（智能）：调用 state（状态）
    let rate2 = cfg.force_polling_rate2.unwrap_or(false);                           // 声明 rate2（rate2）：失败时退回 false
    let identical_stages = !dpi.is_empty()                                          // 声明 identical_stages（identicalstages）：判断是否为空
        && dpi.iter().all(|&v| v == dpi[0])                                         // 调用 && dpi.iter（iter）
        && (dpi_y.is_empty() || dpi_y.iter().all(|&v| v == dpi[0]));                // 调用 &&（&&）
    let levels_on = cfg.dpi_levels_enabled(serial).unwrap_or_else(|| {              // 声明 levels_on（levelson）：调用 dpi_levels_enabled（DPI 灵敏度levels已启用）
        // Without an explicit preference: count=1, or 5 identical stages caused    // 无需 explicit 用户偏好 数量=1 或 5 完全一致 档位 caused
        // by Synapse normalizing count=1, both mean "sensitivity levels OFF".      // 通过 雷云 normalizing 数量=1 两者 mean "灵敏度 等级 OFF".
        dpi.len() > 1 && !identical_stages                                          // dpi 取长度
    });                                                                             // 当前代码块结束
    DeviceStatus {                                                                  // 语句：DeviceStatus {
        connected: true,                                                            // 语句：connected: true,
        simulated: state.simulated,                                                 // 语句：simulated: state.simulated,
        product_name: display_name,                                                 // 显示含联名/限定版的完整型号名
        product_id: pid,                                                            // 语句：product_id: pid,
        firmware: fw.to_string(),                                                   // 调用 firmware: fw.to_string（to字符串）
        serial: serial.map(str::to_string),                                         // 调用 serial: serial.map（映射）
        battery_percent: battery,                                                   // 语句：battery_percent: battery,
        charging: ctrl.charging(),                                                  // 调用 charging: ctrl.charging（charging）
        polling_hz: ctrl.polling_hz(),                                              // 调用 polling_hz: ctrl.polling_hz（pollingHz 轮询率）
        dpi_stages: dpi.to_vec(),                                                   // 调用 dpi_stages: dpi.to_vec（to向量）
        dpi_y_stages: dpi_y.to_vec(),                                               // 调用 dpi_y_stages: dpi_y.to_vec（to向量）
        active_dpi_stage: active,                                                   // 语句：active_dpi_stage: active,
        brightness,                                                                 // 语句：brightness,
        has_lighting: ctrl.has_lighting(),                                          // 调用 has_lighting: ctrl.has_lighting（has灯效）
        uses_rate2: rate2,                                                          // 语句：uses_rate2: rate2,
        smart_state: smart_state_string(smart, &cfg.smart_polling),                 // 调用 smart_state: smart_state_string（智能state: smart状态字符串）
        smart_enabled: cfg.smart_polling.enabled,                                   // 语句：smart_enabled: cfg.smart_polling.enabled,
        dpi_levels_enabled: levels_on,                                              // 语句：dpi_levels_enabled: levels_on,
        saved_dpi_stages: cfg.saved_dpi_stages(serial).map(|s| SavedDpiStagesDto {  // 调用 saved_dpi_stages: cfg.saved_dpi_stag（savedDPI 灵敏度stages）
            stages_x: s.stages_x.clone(),                                           // 调用 stages_x: s.stages_x.clone（clone）
            stages_y: s.stages_y.clone(),                                           // 调用 stages_y: s.stages_y.clone（clone）
            active: s.active,                                                       // 语句：active: s.active,
            xy_y_saved: s.xy_y_saved.clone(),                                       // 调用 xy_y_saved: s.xy_y_saved.clone（clone）
        }),                                                                         // 当前代码块结束
    }                                                                               // 当前代码块结束
}                                                                                   // 当前代码块结束

async fn get_status(State(state): State<Arc<AppState>>) -> Json<ApiResult<DeviceStatus>> {  // 私有异步函数 get_status：获取状态
    Json(ApiResult::ok(build_status(&state)))                                       // 构造 JSON 响应体
}                                                                                   // 当前代码块结束

async fn get_settings(State(state): State<Arc<AppState>>) -> Json<ApiResult<SettingsDto>> {  // 私有异步函数 get_settings：获取设置
    let cfg = state.config.lock().unwrap();                                         // 声明 cfg（编译配置）：取出内部值（失败会 panic）
    let sp = &cfg.smart_polling;                                                    // 声明 sp（sp）：&cfg.smart_polling
    let dto = SettingsDto {                                                         // 声明 dto（dto）：SettingsDto {
        theme: theme_name(cfg.theme),                                               // 调用 theme: theme_name（theme: theme名称）
        start_with_windows: cfg.start_with_windows,                                 // 语句：start_with_windows: cfg.start_with_windows,
        start_in_background: cfg.start_in_background,                               // 语句：start_in_background: cfg.start_in_background,
        play_sounds_on_connect: cfg.play_sounds_on_connect,                         // 语句：play_sounds_on_connect: cfg.play_sounds_on_connect,
        low_battery_alert_percent: cfg.low_battery_alert_percent,                   // 低电量任务栏提醒阈值
        smart_polling: SmartPollingDto {                                            // 语句：smart_polling: SmartPollingDto {
            enabled: sp.enabled,                                                    // 语句：enabled: sp.enabled,
            idle_hz: sp.idle_hz,                                                    // 语句：idle_hz: sp.idle_hz,
            scan_interval_ms: sp.scan_interval_ms,                                  // 语句：scan_interval_ms: sp.scan_interval_ms,
            enter_debounce: sp.enter_debounce,                                      // 语句：enter_debounce: sp.enter_debounce,
            leave_debounce: sp.leave_debounce,                                      // 语句：leave_debounce: sp.leave_debounce,
            foreground_only: sp.foreground_only,                                    // 语句：foreground_only: sp.foreground_only,
            games: sp.games.iter().map(|g| GameRuleDto {                            // 调用 games: sp.games.iter（iter）
                process: g.process.clone(),                                         // 调用 process: g.process.clone（clone）
                label: g.label.clone(),                                             // 调用 label: g.label.clone（clone）
                polling_hz: g.polling_hz,                                           // 语句：polling_hz: g.polling_hz,
            }).collect(),                                                           // 当前代码块结束
        },                                                                          // 当前代码块结束
    };                                                                              // 当前代码块结束
    Json(ApiResult::ok(dto))                                                        // 构造 JSON 响应体
}                                                                                   // 当前代码块结束

async fn put_settings(                                                              // 私有异步函数 put_settings：put设置
    State(state): State<Arc<AppState>>,                                             // 调用 State（状态）
    Json(dto): Json<SettingsDto>,                                                   // 构造 JSON 响应体
) -> Json<ApiResult<Empty>> {                                                       // 参数/表达式列表结束
    let _guard = state.write_lock.lock().unwrap();                                  // 与智能轮询后台线程串行，避免配置与 HID 写入交错
    let mut cfg = state.config.lock().unwrap();                                     // 声明可变变量 cfg（编译配置）：取出内部值（失败会 panic）
    cfg.theme = parse_theme(&dto.theme);                                            // 设置该对象的 theme 为 调用 parse_theme（解析theme）
    cfg.start_with_windows = dto.start_with_windows;                                // 设置该对象的 start_with_windows 为 dto.start_with_windows
    cfg.start_in_background = dto.start_in_background;                              // 设置该对象的 start_in_background 为 dto.start_in_background
    cfg.play_sounds_on_connect = dto.play_sounds_on_connect;                        // 设置该对象的 play_sounds_on_connect 为 dto.play_sounds_on_connect
    cfg.low_battery_alert_percent = dto.low_battery_alert_percent.min(100);         // 持久化低电量提醒百分比（0=关闭）
    // Smart polling is managed by its own scoped endpoints so unrelated saves      // 智能 轮询 是 managed 通过 其 own scoped endpoints 因此 unrelated 保存
    // (theme, master switch, config dialog, game rules) cannot overwrite each other.  // (theme 主 开关 config 对话框 game 规则) 不能 overwrite 每个 其他
    if let Err(e) = cfg.save() {                                                    // 若 cfg.save() 失败，取出错误 e
        return Json(ApiResult::err(format!("Config save failed: {e}")));            // 提前返回：调用 Json（JSON 数据）
    }                                                                               // 当前代码块结束
    if let Err(e) = startup::set_run_at_startup(cfg.start_with_windows) {           // 若 startup::set_run_at_startup(cfg.start_with_w 失败，取出错误 e
        log::warn!("Failed to sync Windows startup entry: {e}");                    // 调用 log::warn!（log::warn!）
        return Json(ApiResult::err(format!("开机自启设置失败: {e}")));                      // 提前返回：调用 Json（JSON 数据）
    }                                                                               // 当前代码块结束
    state.engine.lock().unwrap().set_config(cfg.smart_polling.clone());             // 调用 state.engine.lock（lock）
    let alert_pct = cfg.low_battery_alert_percent;                                  // 取出刚保存的提醒阈值
    drop(cfg);                                                                      // 调用 drop（drop）
    // Best-effort sync the hardware LED low-battery threshold when enabled;        // 启用时尽力同步硬件 LED 低电量阈值；
    // some devices reject this report, which must not block saving UI settings.    // 部分设备拒绝该报文，不应阻断普通设置保存
    if alert_pct > 0 {                                                              // 0 表示仅关闭软件提醒，保留硬件原阈值
        if let Err(e) = state.controller.lock().unwrap().set_low_battery(alert_pct) { // 尝试写入硬件阈值
            log::warn!("Hardware low-battery threshold sync failed: {e:?}");        // 仅告警，不影响软件提醒
        }                                                                           // 写入判断结束
    }                                                                               // 阈值判断结束
    commit_store(&state);                                                           // 调用 commit_store（commit存储）
    Json(ApiResult::ok(Empty {}))                                                   // 构造 JSON 响应体
}                                                                                   // 当前代码块结束

/// Save only the startup preferences (HKCU Run + tray-only background launch).     // 保存 仅 开机启动 preferences (HKCU 运行 + tray-only 背景 launch).
async fn put_startup(                                                               // 私有异步函数 put_startup：putstartup
    State(state): State<Arc<AppState>>,                                             // 调用 State（状态）
    Json(dto): Json<StartupSettingsDto>,                                            // 构造 JSON 响应体
) -> Json<ApiResult<Empty>> {                                                       // 参数/表达式列表结束
    if let Err(e) = startup::set_run_at_startup(dto.enabled) {                      // 若 startup::set_run_at_startup(dto.enabled) 失败，取出错误 e
        return Json(ApiResult::err(format!("开机启动设置失败: {e}")));                      // 提前返回：调用 Json（JSON 数据）
    }                                                                               // 当前代码块结束
    {                                                                               // 语句：{
        let mut cfg = state.config.lock().unwrap();                                 // 声明可变变量 cfg（编译配置）：取出内部值（失败会 panic）
        cfg.start_with_windows = dto.enabled;                                       // 设置该对象的 start_with_windows 为 dto.enabled
        // Startup launches into the background with only a taskbar tray icon.      // 开机启动 launches 到 背景 带 仅 任务栏 托盘 icon.
        cfg.start_in_background = dto.enabled;                                      // 设置该对象的 start_in_background 为 dto.enabled
        if let Err(e) = cfg.save() {                                                // 若 cfg.save() 失败，取出错误 e
            return Json(ApiResult::err(format!("Config save failed: {e}")));        // 提前返回：调用 Json（JSON 数据）
        }                                                                           // 当前代码块结束
    }                                                                               // 当前代码块结束
    commit_store(&state);                                                           // 调用 commit_store（commit存储）
    Json(ApiResult::ok(Empty {}))                                                   // 构造 JSON 响应体
}                                                                                   // 当前代码块结束

/// Save only the tuning fields shown inside the smart-polling config dialog.       // 保存 仅 tuning 字段 shown 内部 智能轮询 config 对话框
async fn put_smart_poll_tuning(                                                     // 私有异步函数 put_smart_poll_tuning：put智能轮询tuning
    State(state): State<Arc<AppState>>,                                             // 调用 State（状态）
    Json(dto): Json<SmartPollTuningDto>,                                            // 构造 JSON 响应体
) -> Json<ApiResult<Empty>> {                                                       // 参数/表达式列表结束
    let _guard = state.write_lock.lock().unwrap();                                  // 与智能轮询后台线程串行，避免配置与 HID 写入交错
    let mut cfg = state.config.lock().unwrap();                                     // 声明可变变量 cfg（编译配置）：取出内部值（失败会 panic）
    let sp = &mut cfg.smart_polling;                                                // 声明 sp（sp）：&mut cfg.smart_polling
    sp.scan_interval_ms = dto.scan_interval_ms.clamp(100, 10_000);                  // 设置该对象的 scan_interval_ms 为 调用 clamp（clamp）
    sp.enter_debounce = dto.enter_debounce.clamp(1, 10);                            // 设置该对象的 enter_debounce 为 调用 clamp（clamp）
    sp.leave_debounce = dto.leave_debounce.clamp(1, 10);                            // 设置该对象的 leave_debounce 为 调用 clamp（clamp）
    sp.foreground_only = dto.foreground_only;                                       // 设置该对象的 foreground_only 为 dto.foreground_only
    if let Err(e) = cfg.save() {                                                    // 若 cfg.save() 失败，取出错误 e
        return Json(ApiResult::err(format!("Config save failed: {e}")));            // 提前返回：调用 Json（JSON 数据）
    }                                                                               // 当前代码块结束
    state.engine.lock().unwrap().set_config(cfg.smart_polling.clone());             // 调用 state.engine.lock（lock）
    drop(cfg);                                                                      // 调用 drop（drop）
    commit_store(&state);                                                           // 调用 commit_store（commit存储）
    Json(ApiResult::ok(Empty {}))                                                   // 构造 JSON 响应体
}                                                                                   // 当前代码块结束

/// Commit the game rules list immediately when a rule is added or removed.         // 提交 game 规则 list immediately 当…时 规则 是 added 或 removed.
async fn put_game_rules(                                                            // 私有异步函数 put_game_rules：put游戏rules
    State(state): State<Arc<AppState>>,                                             // 调用 State（状态）
    Json(dto): Json<GameRulesDto>,                                                  // 构造 JSON 响应体
) -> Json<ApiResult<Empty>> {                                                       // 参数/表达式列表结束
    let _guard = state.write_lock.lock().unwrap();                                  // 与智能轮询后台线程串行，避免规则与 HID 写入交错
    let mut cfg = state.config.lock().unwrap();                                     // 声明可变变量 cfg（编译配置）：取出内部值（失败会 panic）
    cfg.smart_polling.games = dto.games.into_iter().map(|g| GameRule {              // 调用 cfg.smart_polling.games = dto.games.（intoiter）
        process: g.process,                                                         // 语句：process: g.process,
        label: g.label,                                                             // 语句：label: g.label,
        polling_hz: g.polling_hz,                                                   // 语句：polling_hz: g.polling_hz,
    }).collect();                                                                   // 当前代码块结束
    if let Err(e) = cfg.save() {                                                    // 若 cfg.save() 失败，取出错误 e
        return Json(ApiResult::err(format!("Config save failed: {e}")));            // 提前返回：调用 Json（JSON 数据）
    }                                                                               // 当前代码块结束
    state.engine.lock().unwrap().set_config(cfg.smart_polling.clone());             // 调用 state.engine.lock（lock）
    drop(cfg);                                                                      // 调用 drop（drop）
    commit_store(&state);                                                           // 调用 commit_store（commit存储）
    Json(ApiResult::ok(Empty {}))                                                   // 构造 JSON 响应体
}                                                                                   // 当前代码块结束

/// Master switch for smart polling.                                                // 主 开关 为 智能 轮询
async fn put_smart_poll_enabled(                                                    // 私有异步函数 put_smart_poll_enabled：put智能轮询已启用
    State(state): State<Arc<AppState>>,                                             // 调用 State（状态）
    Json(dto): Json<SmartPollEnabledDto>,                                           // 构造 JSON 响应体
) -> Json<ApiResult<Empty>> {                                                       // 参数/表达式列表结束
    let _guard = state.write_lock.lock().unwrap();                                  // 与智能轮询后台线程串行，避免开关与 HID 写入交错
    let mut cfg = state.config.lock().unwrap();                                     // 声明可变变量 cfg（编译配置）：取出内部值（失败会 panic）
    cfg.smart_polling.enabled = dto.enabled;                                        // 语句：cfg.smart_polling.enabled = dto.enabled;
    if let Err(e) = cfg.save() {                                                    // 若 cfg.save() 失败，取出错误 e
        return Json(ApiResult::err(format!("Config save failed: {e}")));            // 提前返回：调用 Json（JSON 数据）
    }                                                                               // 当前代码块结束
    state.engine.lock().unwrap().set_config(cfg.smart_polling.clone());             // 调用 state.engine.lock（lock）
    drop(cfg);                                                                      // 调用 drop（drop）
    commit_store(&state);                                                           // 调用 commit_store（commit存储）
    Json(ApiResult::ok(Empty {}))                                                   // 构造 JSON 响应体
}                                                                                   // 当前代码块结束

/// Read the custom button layout (standard + Hypershift + LED indicator).          // 读取 custom 按钮 layout (标准 + Hypershift + LED 灯 indicator).
async fn get_buttons(State(state): State<Arc<AppState>>) -> Json<ApiResult<ButtonConfigDto>> {  // 私有异步函数 get_buttons：获取buttons
    let cfg = state.config.lock().unwrap();                                         // 声明 cfg（编译配置）：取出内部值（失败会 panic）
    let b = &cfg.buttons;                                                           // 声明 b（b）：&cfg.buttons
    let to_dto = |list: &Vec<ButtonBinding>| list.iter().map(|x| ButtonBindingDto {  // 声明 to_dto（todto）：调用 iter（iter）
        id: x.id.clone(),                                                           // 调用 id: x.id.clone（clone）
        action: x.action.clone(),                                                   // 调用 action: x.action.clone（clone）
    }).collect::<Vec<_>>();                                                         // 当前代码块结束
    Json(ApiResult::ok(ButtonConfigDto {                                            // 构造 JSON 响应体
        standard: to_dto(&b.standard),                                              // 调用 standard: to_dto（standard: todto）
        hypershift: to_dto(&b.hypershift),                                          // 调用 hypershift: to_dto（hypershift: todto）
        led_indicator: b.led_indicator.clone(),                                     // 调用 led_indicator: b.led_indicator.clone（clone）
    }))                                                                             // 当前代码块结束
}                                                                                   // 当前代码块结束

/// Save the custom button layout. Values are persisted to config.json; the         // 保存 custom 按钮 layout. 取值 是 已持久化 到 config.json
/// hardware key-remap protocol is not exposed by this device, so bindings are      // 硬件 key-remap protocol 是 不 exposed 通过 此 设备 因此 bindings 是
/// stored for profile/driver use rather than written to the mouse firmware.        // stored 为 配置档案/driver 使用 rather than 已写入 到 鼠标 firmware.
async fn put_buttons(                                                               // 私有异步函数 put_buttons：putbuttons
    State(state): State<Arc<AppState>>,                                             // 调用 State（状态）
    Json(dto): Json<ButtonConfigDto>,                                               // 构造 JSON 响应体
) -> Json<ApiResult<Empty>> {                                                       // 参数/表达式列表结束
    const LED_MODES: [&str; 3] = ["connection", "battery", "charging"];             // 常量 LED_MODES = ["connection", "battery", "charging"]
    if !LED_MODES.contains(&dto.led_indicator.as_str()) {                           // 若 !LED_MODES.contains(&dto.led_indicator.as_str()) 成立
        return Json(ApiResult::err("Invalid LED indicator mode"));                  // 提前返回：调用 Json（JSON 数据）
    }                                                                               // 当前代码块结束
    let from_dto = |list: Vec<ButtonBindingDto>| list.into_iter().map(|x| ButtonBinding {  // 声明 from_dto（fromdto）：调用 into_iter（intoiter）
        id: x.id,                                                                   // 语句：id: x.id,
        action: x.action,                                                           // 语句：action: x.action,
    }).collect::<Vec<_>>();                                                         // 当前代码块结束
    let mut cfg = state.config.lock().unwrap();                                     // 声明可变变量 cfg（编译配置）：取出内部值（失败会 panic）
    cfg.buttons = ButtonConfig {                                                    // 设置该对象的 buttons 为 ButtonConfig {
        standard: from_dto(dto.standard),                                           // 调用 standard: from_dto（standard: fromdto）
        hypershift: from_dto(dto.hypershift),                                       // 调用 hypershift: from_dto（hypershift: fromdto）
        led_indicator: dto.led_indicator,                                           // 语句：led_indicator: dto.led_indicator,
    };                                                                              // 当前代码块结束
    if let Err(e) = cfg.save() {                                                    // 若 cfg.save() 失败，取出错误 e
        return Json(ApiResult::err(format!("Config save failed: {e}")));            // 提前返回：调用 Json（JSON 数据）
    }                                                                               // 当前代码块结束
    drop(cfg);                                                                      // 调用 drop（drop）
    commit_store(&state);                                                           // 调用 commit_store（commit存储）
    Json(ApiResult::ok(Empty {}))                                                   // 构造 JSON 响应体
}                                                                                   // 当前代码块结束

/// A user-selected polling rate (GUI selector or applied profile) is also the      // user-selected 轮询 轮询率 (GUI selector 或 applied 配置档案) 是 也
/// idle rate used by smart polling, and the rate restored when games close.        // 空闲 轮询率 用于 通过 智能 轮询 并 轮询率 restored 当…时 games 关闭
/// Lock order: controller first (released), then config (released), then engine.   // 锁 order 控制器 首个 (释放), 再 config (释放), 再 引擎
fn note_manual_rate(state: &AppState, hz: u32) -> Result<(), String> {              // 私有函数 note_manual_rate：notemanual轮询率
    {                                                                               // 语句：{
        let mut cfg = state.config.lock().unwrap();                                 // 声明可变变量 cfg（编译配置）：取出内部值（失败会 panic）
        cfg.smart_polling.idle_hz = hz;                                             // 语句：cfg.smart_polling.idle_hz = hz;
        cfg.save().map_err(|e| format!("Config save failed: {e}"))?;                // 调用 cfg.save 处理结果
    }                                                                               // 当前代码块结束
    state.engine.lock().unwrap().set_idle_rate(hz);                                 // 调用 state.engine.lock（lock）
    commit_store(state);                                                            // 调用 commit_store（commit存储）
    Ok(())                                                                          // 返回成功结果
}                                                                                   // 当前代码块结束

async fn set_polling(                                                               // 私有异步函数 set_polling：设置polling
    State(state): State<Arc<AppState>>,                                             // 调用 State（状态）
    Json(req): Json<SetPollingRequest>,                                             // 构造 JSON 响应体
) -> Json<ApiResult<NumericValue>> {                                                // 参数/表达式列表结束
    if req.hz == 0 {                                                                // 若 req.hz == 0 成立
        return Json(ApiResult::err("Polling rate must be > 0"));                    // 提前返回：调用 Json（JSON 数据）
    }                                                                               // 当前代码块结束
    // Hold write_lock across HID write + idle-rate bookkeeping so the smart        // Hold write_lock 跨 HID 写入 + idle-rate bookkeeping 因此 智能
    // polling thread cannot interleave a stale restore action in between.          // 轮询 线程 不能 interleave 过期 恢复 action 在 between.
    let _guard = state.write_lock.lock().unwrap();                                  // 声明 _guard（guard）：取出内部值（失败会 panic）
    let mut ctrl = state.controller.lock().unwrap();                                // 声明可变变量 ctrl（ctrl）：取出内部值（失败会 panic）
    let applied = match ctrl.set_polling_hz(req.hz) {                               // 声明 applied（applied）：调用 set_polling_hz（设置pollingHz 轮询率）
        Ok(hz) => hz,                                                               // 返回成功结果
        Err(e) => return Json(ApiResult::err(err_msg(e))),                          // 返回错误结果
    };                                                                              // 当前代码块结束
    if applied != req.hz {                                                          // 若 applied != req.hz 成立
        log::warn!("polling write requested {} Hz but device reported {} Hz", req.hz, applied);  // 调用 log::warn!（log::warn!）
    }                                                                               // 当前代码块结束
    drop(ctrl);                                                                     // 调用 drop（drop）
    // Persist the user's configured rate, not a transient read-back, so game       // 持久化 user的 configured 轮询率 不 transient read-back 因此 game
    // exit always restores what the user selected; idle self-heal re-asserts it.   // exit always 恢复 what user selected 空闲 self-heal re-asserts 它
    if let Err(e) = note_manual_rate(&state, req.hz) {                              // 若 note_manual_rate(&state, req.hz) 失败，取出错误 e
        return Json(ApiResult::err(e));                                             // 提前返回：调用 Json（JSON 数据）
    }                                                                               // 当前代码块结束
    Json(ApiResult::ok(NumericValue { value: req.hz }))                             // 构造 JSON 响应体
}                                                                                   // 当前代码块结束

async fn set_dpi(                                                                   // 私有异步函数 set_dpi：设置DPI 灵敏度
    State(state): State<Arc<AppState>>,                                             // 调用 State（状态）
    Json(req): Json<SetDpiRequest>,                                                 // 构造 JSON 响应体
) -> Json<ApiResult<Empty>> {                                                       // 参数/表达式列表结束
    if req.stages.is_empty() {                                                      // 若 req.stages.is_empty() 成立
        return Json(ApiResult::err("At least one DPI stage is required"));          // 提前返回：调用 Json（JSON 数据）
    }                                                                               // 当前代码块结束
    // Hold the write lock across preference + HID write so hw-watch and any        // Hold 写入 锁 跨 用户偏好 + HID 写入 因此 hw-watch 并 任意
    // overlapping toggle cannot interleave and revert the user's choice.           // overlapping 切换 不能 interleave 并 revert user的 choice.
    let _guard = state.write_lock.lock().unwrap();                                  // 声明 _guard（guard）：取出内部值（失败会 panic）
    let serial = {                                                                  // 声明 serial（序列号）：{
        let ctrl = state.controller.lock().unwrap();                                // 声明 ctrl（ctrl）：取出内部值（失败会 panic）
        let (_, _, _, serial, ..) = ctrl.snapshot();                                // 调用 let（let）
        serial.map(str::to_string)                                                  // serial 逐项映射转换
    };                                                                              // 当前代码块结束
    if let Some(levels_on) = req.levels_enabled {                                   // 若 req.levels_enabled 为 Some，取出 levels_on
        let mut cfg = state.config.lock().unwrap();                                 // 声明可变变量 cfg（编译配置）：取出内部值（失败会 panic）
        cfg.set_dpi_levels_enabled(serial.as_deref(), levels_on);                   // 调用 cfg.set_dpi_levels_enabled 处理结果
        if let Err(e) = cfg.save() {                                                // 若 cfg.save() 失败，取出错误 e
            log::warn!("dpi levels preference save failed: {e}");                   // 调用 log::warn!（log::warn!）
        }                                                                           // 当前代码块结束
    }                                                                               // 当前代码块结束
    let result = {                                                                  // 声明 result（结果）：{
        let mut ctrl = state.controller.lock().unwrap();                            // 声明可变变量 ctrl（ctrl）：取出内部值（失败会 panic）
        ctrl.set_dpi(                                                               // 调用 ctrl.set_dpi（设置DPI 灵敏度）
            &req.stages,                                                            // 语句：&req.stages,
            &req.stages_y,                                                          // 语句：&req.stages_y,
            req.active.min(req.stages.len() - 1),                                   // 调用 req.active.min（最小值）
        )                                                                           // 参数/表达式列表结束
    };                                                                              // 当前代码块结束
    match result {                                                                  // 按 result 分支匹配
        Ok(_) => {                                                                  // 返回成功结果
            commit_store(&state);                                                   // 调用 commit_store（commit存储）
            {                                                                       // 语句：{
                let mut cfg = state.config.lock().unwrap();                         // 声明可变变量 cfg（编译配置）：取出内部值（失败会 panic）
                cfg.note_dpi_write(                                                 // 调用 cfg.note_dpi_write（noteDPI 灵敏度写入）
                    serial.as_deref(),                                              // serial 解引用 Option 内部值
                    &req.stages,                                                    // 语句：&req.stages,
                    &req.stages_y,                                                  // 语句：&req.stages_y,
                    req.active,                                                     // 语句：req.active,
                    if req.xy_y_saved.is_empty() {                                  // 若 req.xy_y_saved.is_empty() 成立
                        None                                                        // 空值，表示不存在
                    } else {                                                        // 否则执行备选分支
                        Some(&req.xy_y_saved)                                       // 构造 Some 值
                    },                                                              // 当前代码块结束
                );                                                                  // 参数/表达式列表结束
                if let Err(e) = cfg.save() {                                        // 若 cfg.save() 失败，取出错误 e
                    log::warn!("dpi stages snapshot save failed: {e}");             // 调用 log::warn!（log::warn!）
                }                                                                   // 当前代码块结束
            }                                                                       // 当前代码块结束
            // Synapse's background manager may normalize a count=1 write into a    // 雷云的 背景 manager 可能 归一化 数量=1 写入 到
            // 5-stage table of identical values. One bounded readback + re-assert  // 5-档位 表 的 完全一致 取值 一个 bounded readback + 重新声明
            // keeps the single-stage OFF state from silently flipping back, while  // 保持 单档 OFF 状态 从 silently flipping 回 同时
            // preserving the single stage's independent Y value.                   // preserving 单个 档位的 独立 Y 值
            if req.stages.len() == 1 {                                              // 若 req.stages.len() == 1 成立
                let state = Arc::clone(&state);                                     // 声明 state（状态）：调用 Arc::clone（Arc::clone）
                let single = req.stages[0];                                         // 声明 single（single）：req.stages[0]
                let single_y = req.stages_y.first().copied().unwrap_or(single);     // 声明 single_y（singleY 轴）：失败时退回 single
                std::thread::spawn(move || {                                        // 调用 std::thread::spawn（std::thread::spawn）
                    std::thread::sleep(std::time::Duration::from_millis(700));      // 调用 std::thread::sleep（std::thread::sleep）
                    let _guard = state.write_lock.lock().unwrap();                  // 声明 _guard（guard）：取出内部值（失败会 panic）
                    let needs_fix = {                                               // 声明 needs_fix（needsfix）：{
                        let mut ctrl = state.controller.lock().unwrap();            // 声明可变变量 ctrl（ctrl）：取出内部值（失败会 panic）
                        if ctrl.refresh_dpi().is_err() {                            // 若 ctrl.refresh_dpi().is_err() 成立
                            false                                                   // 布尔假
                        } else {                                                    // 否则执行备选分支
                            let snap = ctrl.dpi_snapshot();                         // 声明 snap（snap）：调用 dpi_snapshot（DPI 灵敏度snapshot）
                            snap.0.len() > 1 && snap.0.iter().all(|v| *v == single)  // 调用 snap.0.len（长度）
                        }                                                           // 当前代码块结束
                    };                                                              // 当前代码块结束
                    if needs_fix {                                                  // 若 needs_fix 成立
                        let fixed = {                                               // 声明 fixed（fixed）：{
                            let mut ctrl = state.controller.lock().unwrap();        // 声明可变变量 ctrl（ctrl）：取出内部值（失败会 panic）
                            ctrl.set_dpi(&[single], &[single_y], 0).is_ok()         // 调用 ctrl.set_dpi 处理结果
                        };                                                          // 当前代码块结束
                        if fixed {                                                  // 若 fixed 成立
                            log::info!("re-asserted single DPI stage after Synapse normalization");  // 调用 log::info!（log::info!）
                            commit_store(&state);                                   // 调用 commit_store（commit存储）
                        }                                                           // 当前代码块结束
                    }                                                               // 当前代码块结束
                });                                                                 // 当前代码块结束
            }                                                                       // 当前代码块结束
            Json(ApiResult::ok(Empty {}))                                           // 构造 JSON 响应体
        }                                                                           // 当前代码块结束
        Err(e) => Json(ApiResult::err(err_msg(e))),                                 // 返回错误结果
    }                                                                               // 当前代码块结束
}                                                                                   // 当前代码块结束

/// Persist the "sensitivity levels" switch without touching HID. The UI sends      // 持久化 "灵敏度 等级" 开关 无需 touching HID. UI sends
/// the switch together with the DPI write in `/api/dpi` so preference and          // 开关 together 带 DPI 写入 在 `/api/dpi` 因此 用户偏好 并
/// hardware state are committed atomically.                                        // 硬件 状态 是 已提交 atomically.
async fn set_dpi_levels(                                                            // 私有异步函数 set_dpi_levels：设置DPI 灵敏度levels
    State(state): State<Arc<AppState>>,                                             // 调用 State（状态）
    Json(req): Json<SetDpiLevelsRequest>,                                           // 构造 JSON 响应体
) -> Json<ApiResult<Empty>> {                                                       // 参数/表达式列表结束
    let _guard = state.write_lock.lock().unwrap();                                  // 声明 _guard（guard）：取出内部值（失败会 panic）
    let serial = {                                                                  // 声明 serial（序列号）：{
        let ctrl = state.controller.lock().unwrap();                                // 声明 ctrl（ctrl）：取出内部值（失败会 panic）
        let (_, _, _, serial, ..) = ctrl.snapshot();                                // 调用 let（let）
        serial.map(str::to_string)                                                  // serial 逐项映射转换
    };                                                                              // 当前代码块结束
    {                                                                               // 语句：{
        let mut cfg = state.config.lock().unwrap();                                 // 声明可变变量 cfg（编译配置）：取出内部值（失败会 panic）
        cfg.set_dpi_levels_enabled(serial.as_deref(), req.enabled);                 // 调用 cfg.set_dpi_levels_enabled 处理结果
        if let Err(e) = cfg.save() {                                                // 若 cfg.save() 失败，取出错误 e
            log::warn!("dpi levels preference save failed: {e}");                   // 调用 log::warn!（log::warn!）
        }                                                                           // 当前代码块结束
    }                                                                               // 当前代码块结束
    Json(ApiResult::ok(Empty {}))                                                   // 构造 JSON 响应体
}                                                                                   // 当前代码块结束

async fn cycle_dpi(State(state): State<Arc<AppState>>) -> Json<ApiResult<Empty>> {  // 私有异步函数 cycle_dpi：cycleDPI 灵敏度
    let mut ctrl = state.controller.lock().unwrap();                                // 声明可变变量 ctrl（ctrl）：取出内部值（失败会 panic）
    match ctrl.cycle_dpi() {                                                        // 按 ctrl.cycle_dpi() 分支匹配
        Ok(_) => Json(ApiResult::ok(Empty {})),                                     // 返回成功结果
        Err(e) => Json(ApiResult::err(err_msg(e))),                                 // 返回错误结果
    }                                                                               // 当前代码块结束
}                                                                                   // 当前代码块结束

async fn set_lighting(                                                              // 私有异步函数 set_lighting：设置灯效
    State(state): State<Arc<AppState>>,                                             // 调用 State（状态）
    Json(req): Json<SetLightingRequest>,                                            // 构造 JSON 响应体
) -> Json<ApiResult<Empty>> {                                                       // 参数/表达式列表结束
    let color = match Rgb::from_hex(&req.color) {                                   // 声明 color（颜色）：调用 match Rgb::from_hex（match Rgb::fromhex）
        Some(c) => c,                                                               // 构造 Some 值
        None => return Json(ApiResult::err("Invalid color; use rrggbb")),           // 分支 None 返回 调用 return Json（return Json）
    };                                                                              // 当前代码块结束
    let result = {                                                                  // 声明 result（结果）：{
        let mut ctrl = state.controller.lock().unwrap();                            // 声明可变变量 ctrl（ctrl）：取出内部值（失败会 panic）
        ctrl.set_lighting(parse_effect(&req.effect), color, req.brightness)         // 调用 ctrl.set_lighting 处理结果
    };                                                                              // 当前代码块结束
    match result {                                                                  // 按 result 分支匹配
        Ok(_) => {                                                                  // 返回成功结果
            commit_store(&state);                                                   // 调用 commit_store（commit存储）
            Json(ApiResult::ok(Empty {}))                                           // 构造 JSON 响应体
        }                                                                           // 当前代码块结束
        Err(e) => Json(ApiResult::err(err_msg(e))),                                 // 返回错误结果
    }                                                                               // 当前代码块结束
}                                                                                   // 当前代码块结束

async fn set_brightness(                                                            // 私有异步函数 set_brightness：设置brightness
    State(state): State<Arc<AppState>>,                                             // 调用 State（状态）
    Json(req): Json<SetBrightnessRequest>,                                          // 构造 JSON 响应体
) -> Json<ApiResult<Empty>> {                                                       // 参数/表达式列表结束
    let result = {                                                                  // 声明 result（结果）：{
        let mut ctrl = state.controller.lock().unwrap();                            // 声明可变变量 ctrl（ctrl）：取出内部值（失败会 panic）
        ctrl.set_brightness(req.percent.min(100))                                   // 调用 ctrl.set_brightness 处理结果
    };                                                                              // 当前代码块结束
    match result {                                                                  // 按 result 分支匹配
        Ok(_) => {                                                                  // 返回成功结果
            commit_store(&state);                                                   // 调用 commit_store（commit存储）
            Json(ApiResult::ok(Empty {}))                                           // 构造 JSON 响应体
        }                                                                           // 当前代码块结束
        Err(e) => Json(ApiResult::err(err_msg(e))),                                 // 返回错误结果
    }                                                                               // 当前代码块结束
}                                                                                   // 当前代码块结束

async fn set_idle(                                                                  // 私有异步函数 set_idle：设置idle
    State(state): State<Arc<AppState>>,                                             // 调用 State（状态）
    Json(req): Json<IdleRequest>,                                                   // 构造 JSON 响应体
) -> Json<ApiResult<Empty>> {                                                       // 参数/表达式列表结束
    let result = {                                                                  // 声明 result（结果）：{
        let mut ctrl = state.controller.lock().unwrap();                            // 声明可变变量 ctrl（ctrl）：取出内部值（失败会 panic）
        ctrl.set_idle(req.seconds)                                                  // 调用 ctrl.set_idle 处理结果
    };                                                                              // 当前代码块结束
    match result {                                                                  // 按 result 分支匹配
        Ok(_) => {                                                                  // 返回成功结果
            commit_store(&state);                                                   // 调用 commit_store（commit存储）
            Json(ApiResult::ok(Empty {}))                                           // 构造 JSON 响应体
        }                                                                           // 当前代码块结束
        Err(e) => Json(ApiResult::err(err_msg(e))),                                 // 返回错误结果
    }                                                                               // 当前代码块结束
}                                                                                   // 当前代码块结束

async fn set_low_battery(                                                           // 私有异步函数 set_low_battery：设置lowbattery
    State(state): State<Arc<AppState>>,                                             // 调用 State（状态）
    Json(req): Json<LowBatteryRequest>,                                             // 构造 JSON 响应体
) -> Json<ApiResult<Empty>> {                                                       // 参数/表达式列表结束
    let pct = req.percent.min(100);                                                 // 夹紧阈值到 0..100
    let result = {                                                                  // 声明 result（结果）：{
        let mut ctrl = state.controller.lock().unwrap();                            // 声明可变变量 ctrl（ctrl）：取出内部值（失败会 panic）
        ctrl.set_low_battery(pct)                                                   // 调用 ctrl.set_low_battery 处理结果
    };                                                                              // 当前代码块结束
    // Keep the software alert threshold in sync with the legacy hardware endpoint. // 同步软件提醒阈值，使新旧接口保持一致
    {                                                                               // 当前代码块开始
        let mut cfg = state.config.lock().unwrap();                                 // 获取配置锁
        cfg.low_battery_alert_percent = pct;                                        // 写入提醒百分比
        if let Err(e) = cfg.save() {                                                // 持久化配置
            log::warn!("Save low-battery alert failed: {e}");                       // 仅告警
        }                                                                           // 保存判断结束
    }                                                                               // 当前代码块结束
    match result {                                                                  // 按 result 分支匹配
        Ok(_) => {                                                                  // 返回成功结果
            commit_store(&state);                                                   // 调用 commit_store（commit存储）
            Json(ApiResult::ok(Empty {}))                                           // 构造 JSON 响应体
        }                                                                           // 当前代码块结束
        Err(e) => Json(ApiResult::err(err_msg(e))),                                 // 返回错误结果
    }                                                                               // 当前代码块结束
}                                                                                   // 当前代码块结束

/// Simulated-only battery/charging control for exercising the charging icon        // Simulated-only 电量/充电 control 为 exercising 充电 icon
/// and Synapse SMIL animation without plugging/unplugging the real mouse.          // 并 雷云 SMIL animation 无需 plugging/unplugging 真机 鼠标
#[derive(Deserialize)]                                                              // 自动派生 Deserialize
struct SimBatteryRequest {                                                          // 结构体 SimBatteryRequest：SimBatteryRequest
    battery_raw: u8,                                                                // 函数参数 battery_raw：battery原始
    charging: bool,                                                                 // 函数参数 charging：charging
}                                                                                   // 当前代码块结束

async fn set_sim_battery(                                                           // 私有异步函数 set_sim_battery：设置模拟battery
    State(state): State<Arc<AppState>>,                                             // 调用 State（状态）
    Json(req): Json<SimBatteryRequest>,                                             // 构造 JSON 响应体
) -> Json<ApiResult<Empty>> {                                                       // 参数/表达式列表结束
    let mut ctrl = state.controller.lock().unwrap();                                // 声明可变变量 ctrl（ctrl）：取出内部值（失败会 panic）
    if !ctrl.mock_set_battery(req.battery_raw, req.charging) {                      // 若 !ctrl.mock_set_battery(req.battery_raw, req.charging) 成立
        return Json(ApiResult::err("simulated mode only"));                         // 提前返回：调用 Json（JSON 数据）
    }                                                                               // 当前代码块结束
    if let Err(e) = ctrl.refresh_battery() {                                        // 若 ctrl.refresh_battery() 失败，取出错误 e
        return Json(ApiResult::err(err_msg(e)));                                    // 提前返回：调用 Json（JSON 数据）
    }                                                                               // 当前代码块结束
    Json(ApiResult::ok(Empty {}))                                                   // 构造 JSON 响应体
}                                                                                   // 当前代码块结束

async fn get_device_mode(State(state): State<Arc<AppState>>) -> Json<ApiResult<DeviceModeDto>> {  // 私有异步函数 get_device_mode：获取设备mode
    let mut ctrl = state.controller.lock().unwrap();                                // 声明可变变量 ctrl（ctrl）：取出内部值（失败会 panic）
    match ctrl.device_mode() {                                                      // 按 ctrl.device_mode() 分支匹配
        Ok(v) => Json(ApiResult::ok(DeviceModeDto { value: v })),                   // 返回成功结果
        Err(e) => Json(ApiResult::err(err_msg(e))),                                 // 返回错误结果
    }                                                                               // 当前代码块结束
}                                                                                   // 当前代码块结束

async fn set_device_mode(                                                           // 私有异步函数 set_device_mode：设置设备mode
    State(state): State<Arc<AppState>>,                                             // 调用 State（状态）
    Json(req): Json<DeviceModeRequest>,                                             // 构造 JSON 响应体
) -> Json<ApiResult<Empty>> {                                                       // 参数/表达式列表结束
    let mut ctrl = state.controller.lock().unwrap();                                // 声明可变变量 ctrl（ctrl）：取出内部值（失败会 panic）
    match ctrl.set_device_mode(req.mode) {                                          // 按 ctrl.set_device_mode(req.mode) 分支匹配
        Ok(_) => Json(ApiResult::ok(Empty {})),                                     // 返回成功结果
        Err(e) => Json(ApiResult::err(err_msg(e))),                                 // 返回错误结果
    }                                                                               // 当前代码块结束
}                                                                                   // 当前代码块结束

async fn get_profiles(State(state): State<Arc<AppState>>) -> Json<ApiResult<Vec<ProfileDto>>> {  // 私有异步函数 get_profiles：获取profiles
    let cfg = state.config.lock().unwrap();                                         // 声明 cfg（编译配置）：取出内部值（失败会 panic）
    let mut out: Vec<ProfileDto> = cfg.profiles.values().map(|p| ProfileDto {       // 声明可变 out（Vec<ProfileDto>）：调用 values（values）
        name: p.name.clone(),                                                       // 调用 name: p.name.clone（clone）
        polling_hz: p.polling_hz,                                                   // 语句：polling_hz: p.polling_hz,
        dpi_stages: p.dpi_stages.clone(),                                           // 调用 dpi_stages: p.dpi_stages.clone（clone）
        active_dpi_stage: p.active_dpi_stage,                                       // 语句：active_dpi_stage: p.active_dpi_stage,
        effect: effect_name(p.effect),                                              // 调用 effect: effect_name（effect: effect名称）
        color: format!("{:02x}{:02x}{:02x}", p.color.r, p.color.g, p.color.b),      // 调用 color: format!（color: format!）
        brightness: p.brightness,                                                   // 语句：brightness: p.brightness,
    }).collect();                                                                   // 当前代码块结束
    out.sort_by(|a, b| a.name.cmp(&b.name));                                        // out 按自定义比较器排序
    Json(ApiResult::ok(out))                                                        // 构造 JSON 响应体
}                                                                                   // 当前代码块结束

async fn apply_profile(                                                             // 私有异步函数 apply_profile：apply配置档案
    State(state): State<Arc<AppState>>,                                             // 调用 State（状态）
    Json(req): Json<ApplyProfileRequest>,                                           // 构造 JSON 响应体
) -> Json<ApiResult<Empty>> {                                                       // 参数/表达式列表结束
    let profile = {                                                                 // 声明 profile（配置档案）：{
        let cfg = state.config.lock().unwrap();                                     // 声明 cfg（编译配置）：取出内部值（失败会 panic）
        match cfg.profiles.values().find(|p| p.name == req.name).cloned() {         // 按 cfg.profiles.values().find(|p| p.name == req.name).c 分支匹配
            Some(p) => p,                                                           // 构造 Some 值
            None => return Json(ApiResult::err("Profile not found")),               // 分支 None 返回 调用 return Json（return Json）
        }                                                                           // 当前代码块结束
    };                                                                              // 当前代码块结束
    let _guard = state.write_lock.lock().unwrap();                                  // 声明 _guard（guard）：取出内部值（失败会 panic）
    let mut ctrl = state.controller.lock().unwrap();                                // 声明可变变量 ctrl（ctrl）：取出内部值（失败会 panic）
    // Polling rate is the core of a profile and must succeed. DPI stages and       // 轮询 轮询率 是 core 的 配置档案 并 必须 succeed. DPI 档位 并
    // lighting are best-effort: some devices reject a requested DPI table or       // 灯效 是 best-effort 某些 devices reject requested DPI 表 或
    // have no LEDs at all. A failure in an optional capability must not turn       // 具有 无 LED 灯 在 全部 失败 在 可选 能力 必须 不 转换
    // an otherwise-applied profile into an error (polling was already written).    // otherwise-applied 配置档案 到 错误 (轮询 是 已 已写入).
    let result = ctrl.set_polling_hz(profile.polling_hz);                           // 声明 result（结果）：调用 set_polling_hz（设置pollingHz 轮询率）
    match result {                                                                  // 按 result 分支匹配
        Err(e) => return Json(ApiResult::err(err_msg(e))),                          // 返回错误结果
        Ok(_) => {}                                                                 // 返回成功结果
    }                                                                               // 当前代码块结束
    if let Err(e) = ctrl.set_dpi(&profile.dpi_stages, &[], profile.active_dpi_stage) {  // 若 ctrl.set_dpi(&profile.dpi_stages, &[], profi 失败，取出错误 e
        log::warn!("profile DPI stages rejected by device: {e}");                   // 调用 log::warn!（log::warn!）
    }                                                                               // 当前代码块结束
    if ctrl.has_lighting() {                                                        // 若 ctrl.has_lighting() 成立
        if let Err(e) = ctrl.set_lighting(profile.effect, profile.color, profile.brightness) {  // 若 ctrl.set_lighting(profile.effect, profile.co 失败，取出错误 e
            log::warn!("profile lighting rejected by device: {e}");                 // 调用 log::warn!（log::warn!）
        }                                                                           // 当前代码块结束
    }                                                                               // 当前代码块结束
    drop(ctrl);                                                                     // 调用 drop（drop）
    if let Err(e) = note_manual_rate(&state, profile.polling_hz) {                  // 若 note_manual_rate(&state, profile.polling_hz) 失败，取出错误 e
        log::warn!("could not persist profile idle rate: {e}");                     // 调用 log::warn!（log::warn!）
    }                                                                               // 当前代码块结束
    Json(ApiResult::ok(Empty {}))                                                   // 构造 JSON 响应体
}                                                                                   // 当前代码块结束

async fn refresh_device(State(state): State<Arc<AppState>>) -> Json<ApiResult<DeviceStatus>> {  // 私有异步函数 refresh_device：刷新设备
    {                                                                               // 语句：{
        let mut ctrl = state.controller.lock().unwrap();                            // 声明可变变量 ctrl（ctrl）：取出内部值（失败会 panic）
        if let Err(e) = ctrl.refresh() {                                            // 若 ctrl.refresh() 失败，取出错误 e
            return Json(ApiResult::err(err_msg(e)));                                // 提前返回：调用 Json（JSON 数据）
        }                                                                           // 当前代码块结束
    }                                                                               // 当前代码块结束
    // Synapse MW attach/refresh path: read live hardware state, write it back      // 雷云 MW attach/刷新 路径 读取 实时 硬件 状态 写入 它 回
    // into the per-device Local Storage cache, then broadcast the runtime.         // 到 按设备 本地 Storage 缓存 再 广播 运行时
    {                                                                               // 语句：{
        let runtime = device_runtime(&state.controller.lock().unwrap());            // 声明 runtime（runtime）：调用 device_runtime（设备runtime）
        let cfg = state.config.lock().unwrap();                                     // 声明 cfg（编译配置）：取出内部值（失败会 panic）
        let mut mgr = state.store.lock().unwrap();                                  // 声明可变变量 mgr（mgr）：取出内部值（失败会 panic）
        mgr.sync_from_hardware(&runtime, &cfg);                                     // 调用 mgr.sync_from_hardware 处理结果
        mgr.broadcast(&runtime, &cfg);                                              // 调用 mgr.broadcast 处理结果
    }                                                                               // 当前代码块结束
    Json(ApiResult::ok(build_status(&state)))                                       // 构造 JSON 响应体
}                                                                                   // 当前代码块结束

async fn get_store_status(State(state): State<Arc<AppState>>) -> Json<ApiResult<StoreStatus>> {  // 私有异步函数 get_store_status：获取存储状态
    let runtime = device_runtime(&state.controller.lock().unwrap());                // 声明 runtime（runtime）：调用 device_runtime（设备runtime）
    let cfg = state.config.lock().unwrap();                                         // 声明 cfg（编译配置）：取出内部值（失败会 panic）
    let mut mgr = state.store.lock().unwrap();                                      // 声明可变变量 mgr（mgr）：取出内部值（失败会 panic）
    let store = mgr.sync_from_hardware(&runtime, &cfg);                             // 声明 store（存储）：调用 sync_from_hardware（同步fromhardware）
    let status = mgr.status(&store);                                                // 声明 status（状态）：调用 status（状态）
    Json(ApiResult::ok(status))                                                     // 构造 JSON 响应体
}                                                                                   // 当前代码块结束

async fn export_store(State(state): State<Arc<AppState>>) -> Json<ApiResult<StoreBundle>> {  // 私有异步函数 export_store：export存储
    let cfg = state.config.lock().unwrap();                                         // 声明 cfg（编译配置）：取出内部值（失败会 panic）
    let mgr = state.store.lock().unwrap();                                          // 声明 mgr（mgr）：取出内部值（失败会 panic）
    Json(ApiResult::ok(mgr.export_bundle(&cfg)))                                    // 构造 JSON 响应体
}                                                                                   // 当前代码块结束

async fn import_store(                                                              // 私有异步函数 import_store：import存储
    State(state): State<Arc<AppState>>,                                             // 调用 State（状态）
    Json(bundle): Json<StoreBundle>,                                                // 构造 JSON 响应体
) -> Json<ApiResult<StoreStatus>> {                                                 // 参数/表达式列表结束
    let mut cfg = state.config.lock().unwrap();                                     // 声明可变变量 cfg（编译配置）：取出内部值（失败会 panic）
    let result = {                                                                  // 声明 result（结果）：{
        let mut mgr = state.store.lock().unwrap();                                  // 声明可变变量 mgr（mgr）：取出内部值（失败会 panic）
        mgr.import_bundle(&bundle)                                                  // 调用 mgr.import_bundle 处理结果
    };                                                                              // 当前代码块结束
    let (imported, count) = match result {                                          // 调用 let（let）
        Ok(v) => v,                                                                 // 返回成功结果
        Err(e) => return Json(ApiResult::err(format!("导入失败: {e}"))),                // 返回错误结果
    };                                                                              // 当前代码块结束
    *cfg = imported;                                                                // 语句：*cfg = imported;
    if let Err(e) = cfg.save() {                                                    // 若 cfg.save() 失败，取出错误 e
        return Json(ApiResult::err(format!("Config save failed: {e}")));            // 提前返回：调用 Json（JSON 数据）
    }                                                                               // 当前代码块结束
    let smart = cfg.smart_polling.clone();                                          // 声明 smart（智能）：创建副本
    drop(cfg);                                                                      // 调用 drop（drop）
    state.engine.lock().unwrap().set_config(smart);                                 // 调用 state.engine.lock（lock）
    let runtime = device_runtime(&state.controller.lock().unwrap());                // 声明 runtime（runtime）：调用 device_runtime（设备runtime）
    let cfg = state.config.lock().unwrap();                                         // 声明 cfg（编译配置）：取出内部值（失败会 panic）
    let mut mgr = state.store.lock().unwrap();                                      // 声明可变变量 mgr（mgr）：取出内部值（失败会 panic）
    let store = mgr.sync_from_hardware(&runtime, &cfg);                             // 声明 store（存储）：调用 sync_from_hardware（同步fromhardware）
    mgr.broadcast(&runtime, &cfg);                                                  // 调用 mgr.broadcast 处理结果
    let status = mgr.status(&store);                                                // 声明 status（状态）：调用 status（状态）
    log::info!("imported {count} device configuration(s)");                         // 调用 log::info!（log::info!）
    Json(ApiResult::ok(status))                                                     // 构造 JSON 响应体
}                                                                                   // 当前代码块结束

#[derive(Debug, Deserialize)]                                                       // 自动派生 Debug、Deserialize
struct MouseImageQuery {                                                            // 结构体 MouseImageQuery：MouseImageQuery
    refresh: Option<String>,                                                        // 函数参数 refresh：刷新
    meta: Option<String>,                                                           // 函数参数 meta：元数据
}                                                                                   // 当前代码块结束

fn query_flag(v: Option<&String>) -> bool {                                         // 私有函数 query_flag：查询词flag
    matches!(v.map(|s| s.as_str()), Some("1") | Some("true") | Some("TRUE"))        // 调用 matches!（matches!）
}                                                                                   // 当前代码块结束

/// Serve the official product image of the currently identified mouse.             // Serve 官方 产品 图片 的 当前 已识别 鼠标
/// `?meta=1` returns JSON metadata instead of bytes; `?refresh=1` forces a         // `?meta=1` 返回 JSON metadata 改为 的 字节 `?refresh=1` forces
/// fresh network download. On failure the image request redirects to the           // fresh 网络 下载 在 失败 图片 请求 redirects 到
/// bundled fallback so the custom tab never shows a broken picture.                // 内置 回退方案 因此 custom 页签 从不 显示 broken picture.
async fn get_mouse_image(                                                           // 私有异步函数 get_mouse_image：获取鼠标图片
    State(state): State<Arc<AppState>>,                                             // 调用 State（状态）
    Query(q): Query<MouseImageQuery>,                                               // 调用 Query（查询词）
) -> Response {                                                                     // 参数/表达式列表结束
    let (pid, name, serial) = {                                                     // 调用 let（let）
        let ctrl = state.controller.lock().unwrap();                                // 声明 ctrl（ctrl）：取出内部值（失败会 panic）
        let (name, pid, _, serial, ..) = ctrl.snapshot();                           // 调用 let（let）
        (pid, name.to_string(), serial.map(str::to_string))                         // 调用 （）
    };                                                                              // 当前代码块结束
    let refresh = query_flag(q.refresh.as_ref());                                   // 声明 refresh（刷新）：调用 query_flag（查询词flag）
    let want_meta = query_flag(q.meta.as_ref());                                    // 声明 want_meta（want元数据）：调用 query_flag（查询词flag）
    let result = tokio::task::spawn_blocking(move || {                              // 声明 result（结果）：调用 tokio::task::spawn_blocking（tokio::task::spawnblocking）
        mouse_image::resolve(pid, &name, serial.as_deref(), refresh)                // 调用 mouse_image::resolve（鼠标image::resolve）
    })                                                                              // 当前代码块结束
    .await;                                                                         // 异步等待该 Future 完成
    match result {                                                                  // 按 result 分支匹配
        Ok(Ok(img)) => {                                                            // 返回成功结果
            if want_meta {                                                          // 若 want_meta 成立
                Json(ApiResult::ok(MouseImageMetaDto {                              // 构造 JSON 响应体
                    model: img.model,                                               // 语句：model: img.model,
                    url: img.url,                                                   // 语句：url: img.url,
                    cached: img.cached,                                             // 语句：cached: img.cached,
                    query: img.query,                                               // 语句：query: img.query,
                    source: img.source.to_string(),                                 // 调用 source: img.source.to_string（to字符串）
                }))                                                                 // 当前代码块结束
                .into_response()                                                    // 链式调用 into_response
            } else {                                                                // 否则执行备选分支
                (                                                                   // 调用 （）
                    [                                                               // 语句：[
                        (header::CONTENT_TYPE, img.mime),                           // 调用 （）
                        (header::CACHE_CONTROL, "no-store".to_string()),           // 禁止 WebView2 缓存旧图，设备/版本切换立刻生效
                    ],                                                              // 数组/列表结束
                    img.bytes,                                                      // 语句：img.bytes,
                )                                                                   // 参数/表达式列表结束
                    .into_response()                                                // 链式调用 into_response
            }                                                                       // 当前代码块结束
        }                                                                           // 当前代码块结束
        Ok(Err(e)) => {                                                             // 返回成功结果
            log::warn!("official mouse image unavailable: {e}");                    // 调用 log::warn!（log::warn!）
            if want_meta {                                                          // 若 want_meta 成立
                Json(ApiResult::<MouseImageMetaDto>::err(e)).into_response()        // 构造 JSON 响应体
            } else {                                                                // 否则执行备选分支
                Redirect::temporary("/mouse.png").into_response()                   // 调用 Redirect::temporary（Redirect::temporary）
            }                                                                       // 当前代码块结束
        }                                                                           // 当前代码块结束
        Err(e) => {                                                                 // 返回错误结果
            if want_meta {                                                          // 若 want_meta 成立
                Json(ApiResult::<MouseImageMetaDto>::err(e.to_string())).into_response()  // 构造 JSON 响应体
            } else {                                                                // 否则执行备选分支
                Redirect::temporary("/mouse.png").into_response()                   // 调用 Redirect::temporary（Redirect::temporary）
            }                                                                       // 当前代码块结束
        }                                                                           // 当前代码块结束
    }                                                                               // 当前代码块结束
}                                                                                   // 当前代码块结束

/// Return the Synapse 4 button diagram resolved for the connected mouse.           // 返回 雷云 4 按钮 diagram 已解析 为 已连接 鼠标
async fn get_button_layout(                                                         // 私有异步函数 get_button_layout：获取按键布局
    State(state): State<Arc<AppState>>,                                             // 调用 State（状态）
    Query(q): Query<MouseImageQuery>,                                               // 调用 Query（查询词）
) -> Json<ApiResult<ButtonLayoutDto>> {                                             // 参数/表达式列表结束
    let (pid, name, serial) = {                                                     // 调用 let（let）
        let ctrl = state.controller.lock().unwrap();                                // 声明 ctrl（ctrl）：取出内部值（失败会 panic）
        let (name, pid, _, serial, ..) = ctrl.snapshot();                           // 调用 let（let）
        (pid, name.to_string(), serial.map(str::to_string))                         // 调用 （）
    };                                                                              // 当前代码块结束
    let refresh = query_flag(q.refresh.as_ref());                                   // 声明 refresh（刷新）：调用 query_flag（查询词flag）
    let dto = tokio::task::spawn_blocking(move || {                                 // 声明 dto（dto）：调用 tokio::task::spawn_blocking（tokio::task::spawnblocking）
        button_layout::resolve(pid, &name, serial.as_deref(), refresh)              // 调用 button_layout::resolve（按键layout::resolve）
    })                                                                              // 当前代码块结束
    .await                                                                          // 异步等待该 Future 完成
    .unwrap_or_else(|_| button_layout::fallback_layout(0));                         // unwrap_or_else：失败时按闭包计算兜底值
    Json(ApiResult::ok(dto))                                                        // 构造 JSON 响应体
}                                                                                   // 当前代码块结束

/// Serve the official `prd-3x` product render used by Synapse 4's Custom Keys      // Serve 官方 `prd-3x` 产品 渲染图 用于 通过 雷云 4的 Custom 按键
/// view; its 300x340 display box is exactly aligned with the hotspot canvas.       // view 其 300x340 display box 是 exactly 对齐 带 热点 画布
async fn get_button_image(                                                          // 私有异步函数 get_button_image：获取按键图片
    State(state): State<Arc<AppState>>,                                             // 调用 State（状态）
    Query(q): Query<MouseImageQuery>,                                               // 调用 Query（查询词）
) -> Response {                                                                     // 参数/表达式列表结束
    let (pid, name, serial) = {                                                     // 调用 let（let）
        let ctrl = state.controller.lock().unwrap();                                // 声明 ctrl（ctrl）：取出内部值（失败会 panic）
        let (name, pid, _, serial, ..) = ctrl.snapshot();                           // 调用 let（let）
        (pid, name.to_string(), serial.map(str::to_string))                         // 调用 （）
    };                                                                              // 当前代码块结束
    let refresh = query_flag(q.refresh.as_ref());                                   // 声明 refresh（刷新）：调用 query_flag（查询词flag）
    let result = tokio::task::spawn_blocking(move || {                              // 声明 result（结果）：调用 tokio::task::spawn_blocking（tokio::task::spawnblocking）
        button_layout::resolve_button_image(pid, &name, serial.as_deref(), refresh)  // 调用 button_layout::resolve_button_image（按键layout::resolve按键图片）
    })                                                                              // 当前代码块结束
    .await;                                                                         // 异步等待该 Future 完成
    match result {                                                                  // 按 result 分支匹配
        Ok(Some((bytes, mime))) => (                                                // 返回成功结果
            [                                                                       // 语句：[
                (header::CONTENT_TYPE, mime),                                       // 调用 （）
                (header::CACHE_CONTROL, "no-store".to_string()),                    // 禁止 WebView2 缓存旧图，重新下载后立即显示新图
            ],                                                                      // 数组/列表结束
            bytes,                                                                  // 语句：bytes,
        )                                                                           // 参数/表达式列表结束
            .into_response(),                                                       // 链式调用 into_response
        _ => Redirect::temporary("/api/mouse-image").into_response(),               // 分支 _ 返回 调用 Redirect::temporary（Redirect::temporary）
    }                                                                               // 当前代码块结束
}                                                                                   // 当前代码块结束

#[derive(Serialize)]                                                                // 自动派生 Serialize
struct DiscoverEntry {                                                              // 结构体 DiscoverEntry：DiscoverEntry
    vid: u16,                                                                       // 函数参数 vid：vid
    pid: u16,                                                                       // 函数参数 pid：USB 产品 ID
    name: String,                                                                   // 函数参数 name：名称
    path: String,                                                                   // 函数参数 path：路径
}                                                                                   // 当前代码块结束

async fn discover_devices(State(state): State<Arc<AppState>>) -> Json<ApiResult<Vec<DiscoverEntry>>> {  // 私有异步函数 discover_devices：discoverdevices
    if state.simulated {                                                            // 若 state.simulated 成立
        return Json(ApiResult::ok(vec![DiscoverEntry {                              // 提前返回：调用 Json（JSON 数据）
            vid: VENDOR_ID,                                                         // 语句：vid: VENDOR_ID,
            pid: consts::PID_HYPERSPEED_WIRELESS,                                   // 语句：pid: consts::PID_HYPERSPEED_WIRELESS,
            name: "Simulated Cobra HyperSpeed".to_string(),                         // 调用 name: "Simulated Cobra HyperSpeed".t（to字符串）
            path: "mock://".to_string(),                                            // 调用 path: "mock://".to_string（to字符串）
        }]));                                                                       // 当前代码块结束
    }                                                                               // 当前代码块结束
    match hidwin::discover(VENDOR_ID) {                                             // 按 hidwin::discover(VENDOR_ID) 分支匹配
        Ok(devs) => {                                                               // 返回成功结果
            let out = devs.into_iter().map(|d| DiscoverEntry {                      // 声明 out（输出）：调用 into_iter（intoiter）
                vid: d.vid,                                                         // 语句：vid: d.vid,
                pid: d.pid,                                                         // 语句：pid: d.pid,
                name: d.product.clone(),                                             // 优先使用硬件自报的 iProduct 型号名，与状态接口一致
                path: d.path.to_string_lossy().to_string(),                         // 调用 path: d.path.to_string_lossy（to字符串lossy）
            }).collect();                                                           // 当前代码块结束
            Json(ApiResult::ok(out))                                                // 构造 JSON 响应体
        }                                                                           // 当前代码块结束
        Err(e) => Json(ApiResult::err(err_msg(e))),                                 // 返回错误结果
    }                                                                               // 当前代码块结束
}                                                                                   // 当前代码块结束

// ---------- Local executable browser for game rules ----------                    // ---------- 本地 executable browser 为 game 规则 ----------

#[derive(Debug, Deserialize)]                                                       // 自动派生 Debug、Deserialize
struct BrowseGamesQuery {                                                           // 结构体 BrowseGamesQuery：BrowseGamesQuery
    path: Option<String>,                                                           // 函数参数 path：路径
}                                                                                   // 当前代码块结束

fn default_game_root() -> PathBuf {                                                 // 私有函数 default_game_root：默认值游戏root
    PathBuf::from(r"C:\")                                                           // 调用 PathBuf::from（PathBuf::from）
}                                                                                   // 当前代码块结束

fn game_root_entries() -> Vec<GameFileEntry> {                                      // 私有函数 game_root_entries：游戏rootentries
    let mut paths = vec![                                                           // 声明可变变量 paths（paths）：vec![
        default_game_root(),                                                        // 调用 default_game_root（默认值游戏root）
        PathBuf::from(r"C:\Program Files"),                                         // 调用 PathBuf::from（PathBuf::from）
        PathBuf::from(r"C:\Program Files (x86)"),                                   // 调用 PathBuf::from（PathBuf::from）
    ];                                                                              // 数组/列表结束
    if let Some(home) = std::env::var_os("USERPROFILE") {                           // 若 std::env::var_os("USERPROFILE") 为 Some，取出 home
        paths.push(PathBuf::from(home).join("Desktop"));                            // paths 追加 PathBuf::from(home).jo 到末尾
    }                                                                               // 当前代码块结束
    paths                                                                           // 语句：paths
        .into_iter()                                                                // into_iter：创建所有权迭代器
        .filter(|p| p.is_dir())                                                     // filter：按条件过滤
        .map(|p| GameFileEntry {                                                    // 调用 .map（映射）
            name: p                                                                 // 语句：name: p
                .file_name()                                                        // 链式调用 file_name
                .map(|n| n.to_string_lossy().to_string())                           // map：逐项映射转换
                .unwrap_or_else(|| p.to_string_lossy().to_string()),                // unwrap_or_else：失败时按闭包计算兜底值
            path: p.to_string_lossy().to_string(),                                  // 调用 path: p.to_string_lossy（to字符串lossy）
            is_dir: true,                                                           // 语句：is_dir: true,
        })                                                                          // 当前代码块结束
        .collect()                                                                  // collect：收集为集合
}                                                                                   // 当前代码块结束

fn browse_dir(requested: PathBuf) -> Result<GameBrowseDto, String> {                // 私有函数 browse_dir：browse目录
    let dir = if requested.as_os_str().is_empty() || !requested.is_dir() {          // 声明 dir（目录）：调用 as_os_str（asos字符串）
        default_game_root()                                                         // 调用 default_game_root（默认值游戏root）
    } else {                                                                        // 否则执行备选分支
        requested                                                                   // 语句：requested
    };                                                                              // 当前代码块结束
    let mut entries = Vec::new();                                                   // 声明可变变量 entries（entries）：调用 Vec::new（Vec::new）
    for item in std::fs::read_dir(&dir).map_err(|e| e.to_string())? {               // 遍历 std::fs::read_dir(&dir).map_err(|e| e.to_str，逐项记为 item
        let item = item.map_err(|e| e.to_string())?;                                // 声明 item（项目）：调用 map_err（映射错误）
        let name = item.file_name().to_string_lossy().to_string();                  // 声明 name（名称）：转为 String
        let is_dir = item.file_type().map_err(|e| e.to_string())?.is_dir();         // 声明 is_dir（is目录）：调用 file_type（文件type）
        if !is_dir && !name.to_ascii_lowercase().ends_with(".exe") {                // 若 !is_dir && !name.to_ascii_lowercase().ends_with(".exe" 成立
            continue;                                                               // 跳过本次循环剩余语句
        }                                                                           // 当前代码块结束
        entries.push(GameFileEntry {                                                // 调用 entries.push（push）
            name,                                                                   // 语句：name,
            path: item.path().to_string_lossy().to_string(),                        // 调用 path: item.path（路径）
            is_dir,                                                                 // 语句：is_dir,
        });                                                                         // 当前代码块结束
    }                                                                               // 当前代码块结束
    entries.sort_by(|a, b| match (a.is_dir, b.is_dir) {                             // entries 按自定义比较器排序
        (true, false) => std::cmp::Ordering::Less,                                  // 调用 （）
        (false, true) => std::cmp::Ordering::Greater,                               // 调用 （）
        _ => a.name.to_ascii_lowercase().cmp(&b.name.to_ascii_lowercase()),         // 分支 _ 返回 调用 to_ascii_lowercase（toasciilowercase）
    });                                                                             // 当前代码块结束
    let parent = dir                                                                // 声明 parent（parent）：目录
        .parent()                                                                   // 链式调用 parent
        .map(|p| p.to_string_lossy().to_string())                                   // map：逐项映射转换
        .filter(|p| !p.is_empty());                                                 // filter：按条件过滤
    Ok(GameBrowseDto {                                                              // 返回成功结果
        path: dir.to_string_lossy().to_string(),                                    // 调用 path: dir.to_string_lossy（to字符串lossy）
        parent,                                                                     // 语句：parent,
        entries,                                                                    // 语句：entries,
        roots: game_root_entries(),                                                 // 调用 roots: game_root_entries（roots: gamerootentries）
    })                                                                              // 当前代码块结束
}                                                                                   // 当前代码块结束

async fn browse_games(Query(q): Query<BrowseGamesQuery>) -> Json<ApiResult<GameBrowseDto>> {  // 私有异步函数 browse_games：browsegames
    let requested = q.path.map(PathBuf::from).unwrap_or_else(default_game_root);    // 声明 requested（requested）：调用 map（映射）
    match tokio::task::spawn_blocking(move || browse_dir(requested)).await {        // 按 tokio::task::spawn_blocking(move || browse_dir(reque 分支匹配
        Ok(Ok(dto)) => Json(ApiResult::ok(dto)),                                    // 返回成功结果
        Ok(Err(e)) => Json(ApiResult::err(e)),                                      // 返回成功结果
        Err(e) => Json(ApiResult::err(e.to_string())),                              // 返回错误结果
    }                                                                               // 当前代码块结束
}                                                                                   // 当前代码块结束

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
"#;                                                                                 // 字符串字面量条目

fn ps_value(text: &str, prefix: &str) -> Option<String> {                           // 私有函数 ps_value：ps值
    text.lines()                                                                    // 调用 text.lines 处理结果
        .find_map(|line| line.trim().strip_prefix(prefix))                          // 链式调用 find_map
        .map(|v| v.trim().to_string())                                              // map：逐项映射转换
}                                                                                   // 当前代码块结束

fn inspect_exe(path: PathBuf) -> Result<GameInfoDto, String> {                      // 私有函数 inspect_exe：inspectexe
    let is_exe = path                                                               // 声明 is_exe（isexe）：路径
        .extension()                                                                // 链式调用 extension
        .map(|e| e.eq_ignore_ascii_case("exe"))                                     // map：逐项映射转换
        .unwrap_or(false);                                                          // unwrap_or：失败时退回 false
    if !is_exe || !path.is_file() {                                                 // 若 !is_exe || !path.is_file() 成立
        return Err("请选择一个 .exe 文件".to_string());                                    // 提前返回错误："请选择一个 .exe 文件".to_string()
    }                                                                               // 当前代码块结束
    let stem = path                                                                 // 声明 stem（stem）：路径
        .file_stem()                                                                // 链式调用 file_stem
        .map(|s| s.to_string_lossy().to_string())                                   // map：逐项映射转换
        .unwrap_or_else(|| "game".to_string());                                     // unwrap_or_else：失败时按闭包计算兜底值
    let output = Command::new("powershell.exe")                                     // 声明 output（输出）：调用 Command::new（Command::new）
        .args(["-NoProfile", "-NonInteractive", "-Command", ICON_SCRIPT])           // 链式调用 args
        .env("GAME_EXE_PATH", &path)                                                // 链式调用 env
        .creation_flags(CREATE_NO_WINDOW)                                           // 禁止弹出 PowerShell 命令行窗口
        .output()                                                                   // output：执行命令并捕获输出
        .map_err(|e| format!("无法读取图标: {e}"))?;                                      // map_err：映射错误并补充上下文
    let text = String::from_utf8_lossy(&output.stdout);                             // 声明 text（文本）：调用 String::from_utf8_lossy（String::fromutf8lossy）
    let name = ps_value(&text, "NAME=")                                             // 声明 name（名称）：调用 ps_value（ps值）
        .filter(|v| !v.is_empty())                                                  // filter：按条件过滤
        .unwrap_or_else(|| stem.clone());                                           // unwrap_or_else：失败时按闭包计算兜底值
    let icon_b64 = ps_value(&text, "ICON=").unwrap_or_default();                    // 声明 icon_b64（图标b64）：失败时取类型默认值
    let icon = if icon_b64.is_empty() {                                             // 声明 icon（图标）：调用 is_empty（isempty）
        String::new()                                                               // 调用 String::new（String::new）
    } else {                                                                        // 否则执行备选分支
        format!("data:image/png;base64,{icon_b64}")                                 // 格式化生成字符串
    };                                                                              // 当前代码块结束
    Ok(GameInfoDto {                                                                // 返回成功结果
        name: name.chars().take(80).collect(),                                      // 调用 name: name.chars（chars）
        process: stem,                                                              // 语句：process: stem,
        icon,                                                                       // 语句：icon,
    })                                                                              // 当前代码块结束
}                                                                                   // 当前代码块结束

async fn inspect_game(Json(req): Json<InspectGameRequest>) -> Json<ApiResult<GameInfoDto>> {  // 私有异步函数 inspect_game：inspect游戏
    let path = PathBuf::from(req.path);                                             // 声明 path（路径）：调用 PathBuf::from（PathBuf::from）
    match tokio::task::spawn_blocking(move || inspect_exe(path)).await {            // 按 tokio::task::spawn_blocking(move || inspect_exe(path 分支匹配
        Ok(Ok(info)) => Json(ApiResult::ok(info)),                                  // 返回成功结果
        Ok(Err(e)) => Json(ApiResult::err(e)),                                      // 返回成功结果
        Err(e) => Json(ApiResult::err(e.to_string())),                              // 返回错误结果
    }                                                                               // 当前代码块结束
}                                                                                   // 当前代码块结束

/// Inspect an exe chosen in the browser's native file dialog. The file is          // Inspect EXE chosen 在 browser的 原生 文件 对话框 文件 是
/// uploaded as base64, written briefly to a temp file, and read with the same      // uploaded 作为 base64 已写入 briefly 到 temp 文件 并 读取 带 相同
/// Windows icon/version-info code used by the path-based endpoint.                 // Windows icon/version-info 编号 用于 通过 path-based 端点
async fn inspect_upload(Json(req): Json<InspectUploadRequest>) -> Json<ApiResult<GameInfoDto>> {  // 私有异步函数 inspect_upload：inspectupload
    if !req.name.to_ascii_lowercase().ends_with(".exe") {                           // 若 !req.name.to_ascii_lowercase().ends_with(".exe") 成立
        return Json(ApiResult::err("请选择一个 .exe 文件".to_string()));                   // 提前返回：调用 Json（JSON 数据）
    }                                                                               // 当前代码块结束
    let bytes = match base64::engine::general_purpose::STANDARD.decode(&req.data) {  // 声明 bytes（字节序列）：match base64::engine::general_purpose::STANDARD.decod...
        Ok(b) => b,                                                                 // 返回成功结果
        Err(e) => return Json(ApiResult::err(format!("文件数据无效: {e}"))),              // 返回错误结果
    };                                                                              // 当前代码块结束
    let original = req.name.clone();                                                // 声明 original（original）：创建副本
    match tokio::task::spawn_blocking(move || {                                     // 按 tokio::task::spawn_blocking(move || 分支匹配
        let stem = PathBuf::from(&original)                                         // 声明 stem（stem）：调用 PathBuf::from（PathBuf::from）
            .file_stem()                                                            // 链式调用 file_stem
            .map(|s| s.to_string_lossy().to_string())                               // map：逐项映射转换
            .unwrap_or_else(|| "game".to_string());                                 // unwrap_or_else：失败时按闭包计算兜底值
        let safe: String = original                                                 // 声明 safe（String）：original
            .chars()                                                                // chars：逐字符迭代
            .map(|c| {                                                              // 调用 .map（映射）
                if c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '-') {      // 若 c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | ' 成立
                    c                                                               // 语句：c
                } else {                                                            // 否则执行备选分支
                    '_'                                                             // 语句：'_'
                }                                                                   // 当前代码块结束
            })                                                                      // 当前代码块结束
            .collect();                                                             // collect：收集为集合
        let stamp = std::time::SystemTime::now()                                    // 声明 stamp（stamp）：调用 std::time::SystemTime::now（std::time::SystemTime::now）
            .duration_since(std::time::UNIX_EPOCH)                                  // 链式调用 duration_since
            .map(|d| d.as_nanos())                                                  // map：逐项映射转换
            .unwrap_or(0);                                                          // unwrap_or：失败时退回 0
        let dir = std::env::temp_dir().join("winrazer-game-upload");                // 声明 dir（目录）：用 "winrazer-game-upload" 拼接
        std::fs::create_dir_all(&dir).map_err(|e| format!("无法创建临时目录: {e}"))?;       // 递归创建目录
        let path = dir.join(format!("{}_{}.{}", std::process::id(), stamp, safe));  // 声明 path（路径）：调用 join（join）
        std::fs::write(&path, &bytes).map_err(|e| format!("无法保存临时文件: {e}"))?;       // 写入文件（覆盖原内容）
        let temp_stem = path                                                        // 声明 temp_stem（临时stem）：路径
            .file_stem()                                                            // 链式调用 file_stem
            .map(|s| s.to_string_lossy().to_string())                               // map：逐项映射转换
            .unwrap_or_default();                                                   // unwrap_or_default：失败时取类型默认值
        let result = inspect_exe(path.clone());                                     // 声明 result（结果）：调用 inspect_exe（inspectexe）
        let _ = std::fs::remove_file(&path);                                        // 声明 _（_）：删除文件
        let mut info = result?;                                                     // 声明可变变量 info（信息）：result?
        info.process = stem.clone();                                                // 设置该对象的 process 为 创建副本
        if info.name == temp_stem {                                                 // 若 info.name == temp_stem 成立
            info.name = stem;                                                       // 设置该对象的 name 为 stem
        }                                                                           // 当前代码块结束
        Ok::<GameInfoDto, String>(info)                                             // 调用 Ok::<GameInfoDto, String>（Ok::<GameInfoDto, String>）
    })                                                                              // 当前代码块结束
    .await                                                                          // 异步等待该 Future 完成
    {                                                                               // 语句：{
        Ok(Ok(info)) => Json(ApiResult::ok(info)),                                  // 返回成功结果
        Ok(Err(e)) => Json(ApiResult::err(e)),                                      // 返回成功结果
        Err(e) => Json(ApiResult::err(e.to_string())),                              // 返回错误结果
    }                                                                               // 当前代码块结束
}                                                                                   // 当前代码块结束

/// Background task: periodically tick the smart-polling engine and apply a         // 背景 task periodically tick 智能轮询 引擎 并 apply
/// rate change only when the engine requests one (event-driven, low overhead).     // 轮询率 change 仅 当…时 引擎 requests 一个 (event-driven low overhead).
fn spawn_smart_thread(state: Arc<AppState>) {                                       // 私有函数 spawn_smart_thread：spawn智能thread
    std::thread::Builder::new()                                                     // 调用 std::thread::Builder::new（std::thread::Builder::new）
        .name("smart-poll".to_string())                                             // 链式调用 name
        .spawn(move || {                                                            // 调用 .spawn（spawn）
            loop {                                                                  // 无限循环，等待内部条件退出
                let interval_ms = state.config.lock().unwrap().smart_polling.scan_interval_ms;  // 声明 interval_ms（intervalms）：调用 lock（lock）
                std::thread::sleep(std::time::Duration::from_millis(interval_ms.max(100)));  // 调用 std::thread::sleep（std::thread::sleep）

                // Serialize with manual polling writes so a user selection can     // 序列化 带 手动 轮询 写入 因此 user selection 可以
                // never be clobbered by a stale restore action (and vice versa).   // 从不 为 clobbered 通过 过期 恢复 action (并 vice versa).
                let _guard = state.write_lock.lock().unwrap();                      // 声明 _guard（guard）：取出内部值（失败会 panic）
                let mouse_rate = state.controller.lock().unwrap().polling_hz();     // 声明 mouse_rate（鼠标轮询率）：调用 lock（lock）
                let action = {                                                      // 声明 action（action）：{
                    let mut engine = state.engine.lock().unwrap();                  // 声明可变变量 engine（engine）：取出内部值（失败会 panic）
                    if engine.scan_due() {                                          // 若 engine.scan_due() 成立
                        Some(engine.tick(mouse_rate))                               // 构造 Some 值
                    } else {                                                        // 否则执行备选分支
                        None                                                        // 空值，表示不存在
                    }                                                               // 当前代码块结束
                };                                                                  // 当前代码块结束
                if let Some(winrazer::smart_poll::EngineAction::SetRate(hz)) = action {  // 模式匹配 Some(winrazer::smart_poll::EngineAction::SetRate(h
                    let mut ok = true;                                              // 记录本次写入是否成功并回读确认
                    {                                                               // 限定控制器锁作用域
                        let mut ctrl = state.controller.lock().unwrap();            // 声明可变变量 ctrl（ctrl）：取出内部值（失败会 panic）
                        if ctrl.polling_hz() != hz {                                // 硬件当前速率与目标不同才写入
                            match ctrl.set_polling_hz(hz) {                         // 写入并回读确认
                                Ok(applied) if applied == hz => {}                  // 写入成功且硬件确认一致
                                Ok(applied) => {                                    // 硬件回读与目标不一致
                                    log::warn!("smart polling set {hz} Hz but device reported {applied} Hz"); // 记录偏差
                                    ok = false;                                     // 标记为失败以触发重试
                                }                                                   // 回读偏差结束
                                Err(e) => {                                         // HID 写入失败（如 BUSY）
                                    log::warn!("smart polling failed to set {hz} Hz: {e:?}"); // 记录错误
                                    ok = false;                                     // 标记为失败以触发重试
                                }                                                   // 写入错误结束
                            }                                                       // match 结束
                            if !ok {                                                // 首次写入未成功
                                // USB BUSY is common right after a game exits;     // 游戏退出瞬间 HID 常短暂 BUSY
                                // one short-delayed retry avoids waiting a full    // 短间隔补写一次，避免恢复拖延一个扫描周期
                                // scan interval to restore the idle rate.          // 以上，尽快退回空闲速率
                                std::thread::sleep(std::time::Duration::from_millis(150)); // 等待 150ms 让总线空闲
                                match ctrl.set_polling_hz(hz) {                     // 补写一次
                                    Ok(applied) if applied == hz => ok = true,      // 补写成功并确认
                                    Ok(applied) => log::warn!("smart polling retry {hz} Hz reported {applied} Hz"), // 回读仍不符
                                    Err(e) => log::warn!("smart polling retry {hz} Hz failed: {e:?}"), // 补写仍失败
                                }                                                   // 补写结果结束
                            }                                                       // 重试判断结束
                        }                                                           // 速率差异判断结束
                    }                                                               // 控制器锁释放
                    state.engine.lock().unwrap().note_restore_result(ok);           // 反馈结果：失败则清除自愈冷却
                }                                                                   // 当前代码块结束
            }                                                                       // 当前代码块结束
        })                                                                          // 当前代码块结束
        .expect("failed to spawn smart polling thread");                            // expect：取出内部值，失败则报错
}                                                                                   // 当前代码块结束

/// Low-overhead watcher for DPI changes made outside WinRazer (Razer Synapse       // Low-overhead watcher 为 DPI 变更 made outside WinRazer (Razer 雷云
/// or the physical DPI button). Only the DPI stage report is read, and the         // 或 物理 DPI 按钮). 仅 DPI 档位 报文 是 读取 并
/// device cache is updated only when the hardware snapshot actually changes.       // 设备 缓存 是 已更新 仅 当…时 硬件 快照 actually 变更
fn spawn_hw_watch_thread(state: Arc<AppState>) {                                    // 私有函数 spawn_hw_watch_thread：spawnhwwatchthread
    std::thread::Builder::new()                                                     // 调用 std::thread::Builder::new（std::thread::Builder::new）
        .name("hw-watch".to_string())                                               // 链式调用 name
        .spawn(move || {                                                            // 调用 .spawn（spawn）
            let mut last_reassert =                                                 // 语句：let mut last_reassert =
                std::time::Instant::now() - std::time::Duration::from_secs(10);     // 调用 std::time::Instant::now（std::time::Instant::now）
            let mut tick = 0usize;                                                  // 声明可变变量 tick（tick）：0usize
            loop {                                                                  // 无限循环，等待内部条件退出
                std::thread::sleep(std::time::Duration::from_millis(2000));         // 调用 std::thread::sleep（std::thread::sleep）
                tick += 1;                                                          // tick 累加 1
                // Serialize with user DPI writes so the watcher never reads a      // 序列化 带 user DPI 写入 因此 watcher 从不 读取
                // transitional state or re-asserts count=1 right after the user    // transitional 状态 或 re-asserts 数量=1 right 之后 user
                // turned levels ON.                                                // turned 等级 在
                let _guard = state.write_lock.lock().unwrap();                      // 声明 _guard（guard）：取出内部值（失败会 panic）
                let (changed, snap) = {                                             // 调用 let（let）
                    let mut ctrl = state.controller.lock().unwrap();                // 声明可变变量 ctrl（ctrl）：取出内部值（失败会 panic）
                    // Refresh battery + charging state at startup and every ~8s    // 启动后尽早刷新电量，此后每 ~8 秒刷新一次
                    // so the tab, badges and low-battery alert track live battery. // 供界面、徽标与低电量提醒实时跟踪
                    if tick == 1 || tick % 4 == 0 {                                 // 首次第 2 秒刷新，之后每 4 个 tick 刷新
                        let _ = ctrl.refresh_battery();                             // 声明 _（_）：调用 refresh_battery（刷新battery）
                    }                                                               // 当前代码块结束
                    let before = ctrl.dpi_snapshot();                               // 声明 before（before）：调用 dpi_snapshot（DPI 灵敏度snapshot）
                    if ctrl.refresh_dpi().is_err() {                                // 若 ctrl.refresh_dpi().is_err() 成立
                        continue;                                                   // 跳过本次循环剩余语句
                    }                                                               // 当前代码块结束
                    let after = ctrl.dpi_snapshot();                                // 声明 after（after）：调用 dpi_snapshot（DPI 灵敏度snapshot）
                    (after != before, after)                                        // 调用 （）
                };                                                                  // 当前代码块结束
                let serial = {                                                      // 声明 serial（序列号）：{
                    let ctrl = state.controller.lock().unwrap();                    // 声明 ctrl（ctrl）：取出内部值（失败会 panic）
                    let (_, _, _, serial, ..) = ctrl.snapshot();                    // 调用 let（let）
                    serial.map(str::to_string)                                      // serial 逐项映射转换
                };                                                                  // 当前代码块结束
                // No explicit preference yet: 5 identical stages are the           // 无 explicit 用户偏好 yet 5 完全一致 档位 是
                // normalized form of levels OFF, so re-assert count=1 too.         // 归一化 form 的 等级 OFF 因此 重新声明 数量=1 too.
                let levels_off = state                                              // 声明 levels_off（levelsoff）：状态
                    .config                                                         // 语句：.config
                    .lock()                                                         // lock：获取互斥锁
                    .unwrap()                                                       // unwrap：取出内部值（失败会 panic）
                    .dpi_levels_enabled(serial.as_deref())                          // 链式调用 dpi_levels_enabled
                    != Some(true);                                                  // 调用 != Some（!= Some）
                let mut reasserted = false;                                         // 声明可变变量 reasserted（reasserted）：false
                // Synapse's background manager can rewrite our count=1 back into   // 雷云的 背景 manager 可以 rewrite our 数量=1 回 到
                // 5 identical stages. While the user's switch is OFF, re-assert    // 5 完全一致 档位 同时 user的 开关 是 OFF 重新声明
                // count=1 (at most once every 4s) so Synapse and the cache stay OFF.  // 数量=1 (在 最多 once 每个 4s) 因此 雷云 并 缓存 stay OFF.
                if levels_off                                                       // 若 levels_off 成立
                    && snap.0.len() > 1                                             // 调用 && snap.0.len（长度）
                    && snap.0.iter().all(|&v| v == snap.0[0])                       // 调用 && snap.0.iter（iter）
                    && (snap.1.is_empty() || snap.1.iter().all(|&v| v == snap.0[0]))  // 调用 &&（&&）
                    && last_reassert.elapsed() >= std::time::Duration::from_secs(4)  // 调用 && last_reassert.elapsed（elapsed）
                {                                                                   // 语句：{
                    let i = snap.2.min(snap.0.len() - 1);                           // 声明 i（i）：调用 min（最小值）
                    let x = snap.0[i];                                              // 声明 x（X 轴）：snap.0[i]
                    let y = snap.1.get(i).copied().unwrap_or(x);                    // 声明 y（Y 轴）：失败时退回 x
                    let fixed = {                                                   // 声明 fixed（fixed）：{
                        let mut ctrl = state.controller.lock().unwrap();            // 声明可变变量 ctrl（ctrl）：取出内部值（失败会 panic）
                        ctrl.set_dpi(&[x], &[y], 0).is_ok()                         // 调用 ctrl.set_dpi 处理结果
                    };                                                              // 当前代码块结束
                    if fixed {                                                      // 若 fixed 成立
                        last_reassert = std::time::Instant::now();                  // 将 调用 std::time::Instant::now（std::time::Instant::now） 赋给 last_reassert
                        reasserted = true;                                          // 将 true 赋给 reasserted
                        log::info!("hw-watch re-asserted single DPI stage (levels OFF)");  // 调用 log::info!（log::info!）
                    }                                                               // 当前代码块结束
                }                                                                   // 当前代码块结束
                if changed || reasserted || tick % 4 == 0 {                         // 若 changed || reasserted || tick % 4 == 0 成立
                    let runtime = device_runtime(&state.controller.lock().unwrap());  // 声明 runtime（runtime）：调用 device_runtime（设备runtime）
                    let cfg = state.config.lock().unwrap();                         // 声明 cfg（编译配置）：取出内部值（失败会 panic）
                    let mut mgr = state.store.lock().unwrap();                      // 声明可变变量 mgr（mgr）：取出内部值（失败会 panic）
                    mgr.sync_from_hardware(&runtime, &cfg);                         // 调用 mgr.sync_from_hardware 处理结果
                    mgr.broadcast(&runtime, &cfg);                                  // 调用 mgr.broadcast 处理结果
                }                                                                   // 当前代码块结束
            }                                                                       // 当前代码块结束
        })                                                                          // 当前代码块结束
        .expect("failed to spawn hardware watch thread");                           // expect：取出内部值，失败则报错
}                                                                                   // 当前代码块结束

/// Low-overhead taskbar alert watcher for the user-configured battery percentage.  // 低开销的低电量任务栏提醒监听线程
/// Reads only cached battery/charging values (no extra HID traffic) and fires once // 仅读取缓存的电量/充电状态（不增加 HID 读取），每次低电量过程只弹一次
/// per low-battery episode; re-arms when charging starts or battery recovers.      // 充电或电量回升后自动重新武装
/// Runs in both real-HID and simulated modes.                                      // 真机与模拟模式均运行
fn spawn_battery_alert_thread(state: Arc<AppState>) {                               // 启动低电量提醒线程
    std::thread::Builder::new()                                                     // 创建命名线程
        .name("battery-alert".to_string())                                          // 线程名便于排查
        .spawn(move || {                                                            // 线程闭包
            let mut alert_active = false;                                           // 本轮低电量是否已提醒
            let mut last_alert = std::time::Instant::now()                          // 上次提醒时间，初始 1 小时前
                - std::time::Duration::from_secs(3600);                             // 保证首次命中即可提醒
            loop {                                                                  // 无限循环
                std::thread::sleep(std::time::Duration::from_secs(2));              // 每 2 秒检查一次缓存值，开销极低
                let (battery, charging, name) = {                                   // 读取电量、充电状态与设备名
                    let ctrl = state.controller.lock().unwrap();                    // 获取控制器锁
                    (ctrl.battery_percent(), ctrl.charging(), ctrl.snapshot().0.to_string()) // 三元组
                };                                                                  // 当前代码块结束
                let threshold = state.config.lock().unwrap().low_battery_alert_percent; // 读取用户设置的提醒阈值
                let is_low = threshold > 0 && !charging && battery <= u32::from(threshold); // 是否命中低电量
                if !is_low {                                                        // 未命中：电量恢复、充电或提醒已关闭
                    alert_active = false;                                           // 重新武装，等待下次低电量
                } else if !alert_active                                             // 本轮尚未提醒
                    && last_alert.elapsed() >= std::time::Duration::from_secs(60)    // 且距上次提醒超过 60 秒，避免抖动刷屏
                {                                                                   // 触发提醒
                    alert_active = true;                                            // 标记本轮已提醒
                    last_alert = std::time::Instant::now();                         // 记录提醒时刻
                    log::info!("Low battery detected: {battery}% <= {threshold}%"); // 写入日志便于验证
                    tray::show_low_battery_balloon(                                 // 在任务栏托盘弹出提醒
                        "WinRazer 低电量提醒",                                         // 气泡标题
                        &format!("{name} 当前电量 {battery}%，低于提醒阈值 {threshold}%，请及时充电。"), // 气泡正文
                    );                                                              // 弹窗结束
                }                                                                   // 提醒判断结束
            }                                                                       // 循环结束
        })                                                                          // 线程启动结束
        .expect("failed to spawn battery alert thread");                            // 失败则报错
}                                                                                   // spawn_battery_alert_thread 结束

/// Minimal logger (replaces env_logger + jiff to keep the single-file exe small).  // Minimal logger (replaces env_logger + jiff 到 保持 single-file EXE 小).
/// honours RUST_LOG=off|error|warn|info|debug|trace (default: info).               // honours RUST_LOG=off|错误|warn|info|debug|trace (默认 info).
struct MiniLogger;                                                                  // 结构体 MiniLogger：MiniLogger

impl log::Log for MiniLogger {                                                      // 为 log 实现方法
    fn enabled(&self, metadata: &log::Metadata) -> bool {                           // 私有函数 enabled：已启用
        metadata.level() <= log::max_level()                                        // 调用 metadata.level 处理结果
    }                                                                               // 当前代码块结束
    fn log(&self, record: &log::Record) {                                           // 私有函数 log：日志
        if self.enabled(record.metadata()) {                                        // 若 self.enabled(record.metadata()) 成立
            let line = format!("[{}] {}", record.level(), record.args());           // 声明 line（line）：格式化生成字符串
            eprintln!("{line}");                                                    // 向标准错误打印一行
            // With windows_subsystem="windows" stderr is invisible, so persist     // 带 windows_subsystem="Windows" stderr 是 invisible 因此 持久化
            // a small log file for diagnostics.                                    // 小 日志 文件 为 诊断
            let path = winrazer::config::Config::path()                             // 声明 path（路径）：调用 winrazer::config::Config::path（winrazer::config::Config::path）
                .parent()                                                           // 链式调用 parent
                .unwrap_or_else(|| std::path::Path::new("."))                       // unwrap_or_else：失败时按闭包计算兜底值
                .join("winrazer.log");                                              // join：用 "winrazer.log" 拼接
            if let Ok(meta) = std::fs::metadata(&path) {                            // 若 std::fs::metadata(&path) 成功，取出 meta
                if meta.len() > 512 * 1024 {                                        // 若 meta.len() > 512 * 1024 成立
                    let _ = std::fs::remove_file(&path);                            // 声明 _（_）：删除文件
                }                                                                   // 当前代码块结束
            }                                                                       // 当前代码块结束
            if let Ok(mut f) = std::fs::OpenOptions::new()                          // 若 std::fs::OpenOptions::new() 成功，取出 mut f
                .create(true)                                                       // 链式调用 create
                .append(true)                                                       // 链式调用 append
                .open(&path)                                                        // 链式调用 open
            {                                                                       // 语句：{
                use std::io::Write;                                                 // 引入 std::io::Write
                let _ = writeln!(f, "{line}");                                      // 声明 _（_）：调用 writeln!（writeln!）
            }                                                                       // 当前代码块结束
        }                                                                           // 当前代码块结束
    }                                                                               // 当前代码块结束
    fn flush(&self) {}                                                              // 私有函数 flush：flush
}                                                                                   // 当前代码块结束

fn init_logger() {                                                                  // 私有函数 init_logger：初始化logger
    let level = match std::env::var("RUST_LOG")                                     // 声明 level（level）：调用 match std::env::var（match std::env::var）
        .unwrap_or_default()                                                        // unwrap_or_default：失败时取类型默认值
        .to_ascii_lowercase()                                                       // to_ascii_lowercase：转为小写
    {                                                                               // 语句：{
        s if s.contains("off") => log::LevelFilter::Off,                            // 调用 s if s.contains（contains）
        s if s.contains("error") => log::LevelFilter::Error,                        // 调用 s if s.contains（contains）
        s if s.contains("warn") => log::LevelFilter::Warn,                          // 调用 s if s.contains（contains）
        s if s.contains("trace") => log::LevelFilter::Trace,                        // 调用 s if s.contains（contains）
        s if s.contains("debug") => log::LevelFilter::Debug,                        // 调用 s if s.contains（contains）
        _ => log::LevelFilter::Info,                                                // 分支 _ 返回 log::LevelFilter::Info,
    };                                                                              // 当前代码块结束
    static LOGGER: MiniLogger = MiniLogger;                                         // 静态变量 LOGGER
    let _ = log::set_logger(&LOGGER);                                               // 声明 _（_）：调用 log::set_logger（log::setlogger）
    log::set_max_level(level);                                                      // 调用 log::set_max_level（log::set最大值level）
}                                                                                   // 当前代码块结束

fn main() {                                                                         // 私有函数 main：主入口
    init_logger();                                                                  // 调用 init_logger（初始化logger）
    let args = Args::parse();                                                       // 声明 args（参数列表）：调用 Args::parse（Args::parse）
    let shutdown = Arc::new(std::sync::atomic::AtomicBool::new(false));             // 声明 shutdown（shutdown）：调用 Arc::new（Arc::new）
    let (ready_tx, ready_rx) = std::sync::mpsc::channel::<(String, bool)>();        // 调用 let（let）

    let bg_shutdown = Arc::clone(&shutdown);                                        // 声明 bg_shutdown（后台shutdown）：调用 Arc::clone（Arc::clone）
    std::thread::Builder::new()                                                     // 调用 std::thread::Builder::new（std::thread::Builder::new）
        .name("winrazer-backend".into())                                            // 链式调用 name
        .spawn(move || {                                                            // 调用 .spawn（spawn）
            let rt = tokio::runtime::Builder::new_multi_thread()                    // 声明 rt（rt）：调用 tokio::runtime::Builder::new_multi_thread（tokio::runtime::Builder::newmultithread）
                .enable_all()                                                       // 链式调用 enable_all
                .build()                                                            // 链式调用 build
                .expect("tokio runtime");                                           // expect：取出内部值，失败则报错
            rt.block_on(run_server(args, bg_shutdown, ready_tx));                   // 调用 rt.block_on 处理结果
        })                                                                          // 当前代码块结束
        .expect("spawn backend thread");                                            // expect：取出内部值，失败则报错

    let Ok((url, show_on_start)) = ready_rx.recv() else {                           // 调用 let Ok（let Ok）
        return;                                                                     // 提前结束当前函数，无返回值
    };                                                                              // 当前代码块结束
    if let Err(e) = desktop::run(&url, "WinRazer", show_on_start, Arc::clone(&shutdown)) {  // 若 desktop::run(&url, "WinRazer", show_on_start 失败，取出错误 e
        log::error!("Desktop window error: {e}");                                   // 调用 log::error!（log::error!）
    }                                                                               // 当前代码块结束
    shutdown.store(true, std::sync::atomic::Ordering::Relaxed);                     // 调用 shutdown.store 处理结果
}                                                                                   // 当前代码块结束

async fn run_server(                                                                // 私有异步函数 run_server：run服务端
    args: Args,                                                                     // 语句：args: Args,
    shutdown: Arc<std::sync::atomic::AtomicBool>,                                   // 语句：shutdown: Arc<std::sync::atomic::AtomicBool>,
    ready_tx: std::sync::mpsc::Sender<(String, bool)>,                              // 调用 ready_tx: std::sync::mpsc::Sender<（readytx: std::sync::mpsc::Sender<）
) {                                                                                 // 参数/表达式列表结束

    if args.simulate {                                                              // 若 args.simulate 成立
        Config::set_config_file_name("config-sim.json");                            // 调用 Config::set_config_file_name（Config::set配置文件名称）
    }                                                                               // 当前代码块结束
    let mut config = Config::load_or_default();                                     // 声明可变变量 config（配置）：调用 Config::load_or_default（Config::loador默认值）
    // Keep the HKCU Run entry consistent with the persisted preference.            // 保持 HKCU 运行 entry consistent 带 已持久化 用户偏好
    match startup::is_run_at_startup() {                                            // 按 startup::is_run_at_startup() 分支匹配
        Ok(actual) if actual != config.start_with_windows => {                      // 返回成功结果
            if let Err(e) = startup::set_run_at_startup(config.start_with_windows) {  // 若 startup::set_run_at_startup(config.start_wit 失败，取出错误 e
                log::warn!("Failed to sync Windows startup entry: {e}");            // 调用 log::warn!（log::warn!）
            }                                                                       // 当前代码块结束
        }                                                                           // 当前代码块结束
        Err(e) => log::warn!("Failed to read Windows startup entry: {e}"),          // 返回错误结果
        _ => {}                                                                     // 分支 _ 返回 {}
    }                                                                               // 当前代码块结束
    let force_rate2 = config.force_polling_rate2;                                   // 声明 force_rate2（forcerate2）：config.force_polling_rate2

    let mut controller = if args.simulate {                                         // 声明可变变量 controller（controller）：if args.simulate {
        log::info!("Using SIMULATED mouse");                                        // 调用 log::info!（log::info!）
        AnyController::Mock(Box::new(MouseController::new(                          // 调用 AnyController::Mock（AnyController::Mock）
            MockTransport::new(consts::PID_HYPERSPEED_WIRELESS),                    // 调用 MockTransport::new（MockTransport::new）
            force_rate2,                                                            // 语句：force_rate2,
        )))                                                                         // 参数/表达式列表结束
    } else {                                                                        // 否则执行备选分支
        log::info!("Opening real HID mouse (VID {:#06x})", VENDOR_ID);              // 调用 log::info!（log::info!）
        match hidwin::open_best(VENDOR_ID) {                                        // 按 hidwin::open_best(VENDOR_ID) 分支匹配
            Ok(dev) => AnyController::Real(Box::new(MouseController::new(dev, force_rate2))),  // 返回成功结果
            Err(e) => {                                                             // 返回错误结果
                log::warn!("No real device available ({e:?}); falling back to SIMULATED mouse");  // 调用 log::warn!（log::warn!）
                AnyController::Mock(Box::new(MouseController::new(                  // 调用 AnyController::Mock（AnyController::Mock）
                    MockTransport::new(consts::PID_HYPERSPEED_WIRELESS),            // 调用 MockTransport::new（MockTransport::new）
                    force_rate2,                                                    // 语句：force_rate2,
                )))                                                                 // 参数/表达式列表结束
            }                                                                       // 当前代码块结束
        }                                                                           // 当前代码块结束
    };                                                                              // 当前代码块结束

    // Initial device read MUST happen before deriving the device key: the          // 初始 设备 读取 必须 happen 之前 deriving 设备 键
    // controller's PID/serial are populated by `refresh()`.                        // 控制器的 PID/序列号 是 populated 通过 `refresh()`.
    if let Err(e) = controller.refresh() {                                          // 若 controller.refresh() 失败，取出错误 e
        log::warn!("Initial device refresh failed: {e:?}");                         // 调用 log::warn!（log::warn!）
    }                                                                               // 当前代码块结束
    let simulated = matches!(controller, AnyController::Mock(_));                   // 声明 simulated（simulated）：调用 matches!（matches!）
    let serial = controller.snapshot().3.map(str::to_string);                       // 声明 serial（序列号）：逐项映射转换
    let pid = controller.snapshot().1;                                              // 声明 pid（USB 产品 ID）：调用 snapshot（snapshot）
    // When the hardware rate matches the active device profile's rate, that is     // 当…时 硬件 轮询率 匹配 活动 设备 配置档案的 轮询率 该 是
    // the authoritative original configuration: align smart polling's idle         // 权威 原始 configuration align 智能 轮询的 空闲
    // target so game exit restores it rather than a stale idle_hz.                 // target 因此 game exit 恢复 它 rather than 过期 idle_hz.
    let hw_hz = controller.polling_hz();                                            // 声明 hw_hz（hwHz 轮询率）：调用 polling_hz（pollingHz 轮询率）
    let profile_hz = config.profile_for(serial.as_deref().unwrap_or("")).polling_hz;  // 声明 profile_hz（配置档案Hz 轮询率）：调用 profile_for（配置档案for）
    // Guard against mistaking a gaming-state hardware rate for the user's idle    // 防止把游戏态瞬时速率误判为用户空闲基准
    // baseline when WinRazer starts while a game is running: only sync idle_hz    // 仅当硬件速率不是任何游戏规则速率、且当前没有命中游戏时才允许同步
    // from hardware if no game rule uses this rate and no configured game runs.
    let sp_init = config.smart_polling.clone();                                     // 复制启动时配置，避免后续修改 config 时借用冲突
    let hw_is_game_rate = sp_init.games.iter().any(|g| g.polling_hz == hw_hz);      // 判断硬件速率是否为某条游戏规则的目标
    let fg_init = if sp_init.foreground_only {                                      // 前台限定模式才查询前台进程
        Some(winrazer::smart_poll::foreground_process_name().to_lowercase())        // 取前台进程名并转小写
    } else {                                                                        // 非前台限定
        None                                                                        // 不传前台参数
    };                                                                              // 前台判断结束
    let game_running_at_start = winrazer::smart_poll::find_matching_game(            // 检查启动时是否有已配置游戏在运行
        &sp_init.games,                                                             // 规则列表
        &winrazer::smart_poll::running_process_names(),                             // 当前进程名列表
        fg_init.as_deref(),                                                         // 可选前台进程名
    ).is_some();                                                                    // 是否命中
    if sp_init.enabled                                                              // 若智能轮询启用
        && hw_hz > 0                                                                // 且硬件速率有效
        && hw_hz == profile_hz                                                      // 且与档案基准一致
        && sp_init.idle_hz != hw_hz                                                 // 且与配置空闲速率不同
        && !hw_is_game_rate                                                         // 且不是游戏规则速率
        && !game_running_at_start                                                   // 且当前没有游戏运行
    {                                                                               // 语句：{
        log::info!(                                                                 // 调用 log::info!（log::info!）
            "syncing smart-polling idle rate {} -> profile/device {} Hz",           // 字符串字面量条目
            config.smart_polling.idle_hz,                                           // 语句：config.smart_polling.idle_hz,
            hw_hz                                                                   // 语句：hw_hz
        );                                                                          // 参数/表达式列表结束
        config.smart_polling.idle_hz = hw_hz;                                       // 语句：config.smart_polling.idle_hz = hw_hz;
        if let Err(e) = config.save() {                                             // 若 config.save() 失败，取出错误 e
            log::warn!("failed to persist synced idle rate: {e}");                  // 调用 log::warn!（log::warn!）
        }                                                                           // 当前代码块结束
    }                                                                               // 当前代码块结束
    let smart_config = config.smart_polling.clone();                                // 声明 smart_config（智能配置）：创建副本
    let store = DeviceStoreManager::open(pid, serial.as_deref());                   // 声明 store（存储）：调用 DeviceStoreManager::open（DeviceStoreManager::open）
    let state = Arc::new(AppState {                                                 // 声明 state（状态）：调用 Arc::new（Arc::new）
        controller: Mutex::new(controller),                                         // 调用 controller: Mutex::new（controller: Mutex::new）
        write_lock: Mutex::new(()),                                                 // 调用 write_lock: Mutex::new（写入lock: Mutex::new）
        config: Mutex::new(config),                                                 // 调用 config: Mutex::new（config: Mutex::new）
        store: Mutex::new(store),                                                   // 调用 store: Mutex::new（store: Mutex::new）
        engine: Mutex::new(SmartPollingEngine::new(smart_config)),                  // 调用 engine: Mutex::new（engine: Mutex::new）
        simulated,                                                                  // 语句：simulated,
    });                                                                             // 当前代码块结束

    // Synapse attach sequence: read live HID state, materialize/merge the          // 雷云 attach sequence 读取 实时 HID 状态 materialize/merge
    // per-device cache, then publish the runtime.                                  // 按设备 缓存 再 publish 运行时
    {                                                                               // 语句：{
        let runtime = device_runtime(&state.controller.lock().unwrap());            // 声明 runtime（runtime）：调用 device_runtime（设备runtime）
        let cfg = state.config.lock().unwrap();                                     // 声明 cfg（编译配置）：取出内部值（失败会 panic）
        let mut mgr = state.store.lock().unwrap();                                  // 声明可变变量 mgr（mgr）：取出内部值（失败会 panic）
        let cached = mgr.sync_from_hardware(&runtime, &cfg);                        // 声明 cached（cached）：调用 sync_from_hardware（同步fromhardware）
        mgr.broadcast(&runtime, &cfg);                                              // 调用 mgr.broadcast 处理结果
        log::info!(                                                                 // 调用 log::info!（log::info!）
            "Device store {} ready (schema v{}, {} profile(s))",                    // 字符串字面量条目
            mgr.current_key,                                                        // 语句：mgr.current_key,
            cached.schema_version,                                                  // 语句：cached.schema_version,
            cached.profiles.len()                                                   // 调用 cached.profiles.len（长度）
        );                                                                          // 参数/表达式列表结束
    }                                                                               // 当前代码块结束

    spawn_smart_thread(Arc::clone(&state));                                         // 调用 spawn_smart_thread（spawn智能thread）
    spawn_battery_alert_thread(Arc::clone(&state));                                 // 启动低电量任务栏提醒线程（真机/模拟均生效）
    if !simulated {                                                                 // 若 !simulated 成立
        spawn_hw_watch_thread(Arc::clone(&state));                                  // 调用 spawn_hw_watch_thread（spawnhwwatchthread）
    }                                                                               // 当前代码块结束

    let api = Router::new()                                                         // 声明 api（接口）：调用 Router::new（Router::new）
        .route("/api/status", get(get_status))                                      // 注册 REST 路由 "/api/status"
        .route("/api/settings", get(get_settings).put(put_settings))                // 注册 REST 路由 "/api/settings"
        .route("/api/startup", put(put_startup))                                    // 注册 REST 路由 "/api/startup"
        .route("/api/smart-poll/config", put(put_smart_poll_tuning))                // 注册 REST 路由 "/api/smart-poll/config"
        .route("/api/smart-poll/games", put(put_game_rules))                        // 注册 REST 路由 "/api/smart-poll/games"
        .route("/api/smart-poll/enabled", put(put_smart_poll_enabled))              // 注册 REST 路由 "/api/smart-poll/enabled"
        .route("/api/buttons", get(get_buttons).put(put_buttons))                   // 注册 REST 路由 "/api/buttons"
        .route("/api/polling", post(set_polling))                                   // 注册 REST 路由 "/api/polling"
        .route("/api/dpi", post(set_dpi))                                           // 注册 REST 路由 "/api/dpi"
        .route("/api/dpi/levels", post(set_dpi_levels))                             // 注册 REST 路由 "/api/dpi/levels"
        .route("/api/dpi/cycle", post(cycle_dpi))                                   // 注册 REST 路由 "/api/dpi/cycle"
        .route("/api/lighting", post(set_lighting))                                 // 注册 REST 路由 "/api/lighting"
        .route("/api/brightness", post(set_brightness))                             // 注册 REST 路由 "/api/brightness"
        .route("/api/idle", post(set_idle))                                         // 注册 REST 路由 "/api/idle"
        .route("/api/low-battery", post(set_low_battery))                           // 注册 REST 路由 "/api/low-battery"
        .route("/api/sim/battery", post(set_sim_battery))                           // 注册 REST 路由 "/api/sim/battery"
        .route("/api/device-mode", get(get_device_mode).post(set_device_mode))      // 注册 REST 路由 "/api/device-mode"
        .route("/api/profiles", get(get_profiles))                                  // 注册 REST 路由 "/api/profiles"
        .route("/api/profiles/apply", post(apply_profile))                          // 注册 REST 路由 "/api/profiles/apply"
        .route("/api/refresh", post(refresh_device))                                // 注册 REST 路由 "/api/refresh"
        .route("/api/store", get(get_store_status))                                 // 注册 REST 路由 "/api/store"
        .route("/api/store/export", get(export_store))                              // 注册 REST 路由 "/api/store/export"
        .route("/api/store/import", post(import_store))                             // 注册 REST 路由 "/api/store/import"
        .route("/api/mouse-image", get(get_mouse_image))                            // 注册 REST 路由 "/api/mouse-image"
        .route("/api/button-layout", get(get_button_layout))                        // 注册 REST 路由 "/api/button-layout"
        .route("/api/button-image", get(get_button_image))                          // 注册 REST 路由 "/api/button-image"
        .route("/api/discover", get(discover_devices))                              // 注册 REST 路由 "/api/discover"
        .route("/api/games/browse", get(browse_games))                              // 注册 REST 路由 "/api/games/browse"
        .route("/api/games/inspect", post(inspect_game))                            // 注册 REST 路由 "/api/games/inspect"
        .route("/api/games/inspect_upload", post(inspect_upload))                   // 注册 REST 路由 "/api/games/inspect_upload"
        .layer(DefaultBodyLimit::max(512 * 1024 * 1024))                            // 附加 Axum 中间件层
        .with_state(Arc::clone(&state));                                            // 注入共享应用状态

    let cors = CorsLayer::new().allow_origin(Any).allow_methods(Any).allow_headers(Any);  // 声明 cors（cors）：调用 CorsLayer::new（CorsLayer::new）
    let app = Router::new()                                                         // 声明 app（应用）：调用 Router::new（Router::new）
        .merge(api)                                                                 // 链式调用 merge
        .fallback(embedded::serve_asset)                                            // 链式调用 fallback
        .layer(cors);                                                               // 附加 Axum 中间件层

    let addr = SocketAddr::from(([127, 0, 0, 1], args.port));                       // 声明 addr（addr）：调用 SocketAddr::from（SocketAddr::from）
    let url = format!("http://127.0.0.1:{}", args.port);                            // 声明 url（网址）：格式化生成字符串

    // Reuse an already running instance: focus its desktop window instead of       // 复用 已 running 实例 focus 其 桌面 窗口 改为 的
    // stacking a second tray icon or binding the same port twice.                  // stacking second 托盘 icon 或 binding 相同 port twice.
    if std::net::TcpStream::connect_timeout(&addr, std::time::Duration::from_millis(400)).is_ok() {  // 若 std::net::TcpStream::connect_timeout(&addr, std::time: 成立
        log::info!("WinRazer already running at {url}; showing existing window");   // 调用 log::info!（log::info!）
        desktop::show_existing();                                                   // 调用 desktop::show_existing（desktop::showexisting）
        return;                                                                     // 提前结束当前函数，无返回值
    }                                                                               // 当前代码块结束

    if !args.no_tray {                                                              // 若 !args.no_tray 成立
        if let Err(e) = tray::spawn(url.clone(), Arc::clone(&state), Arc::clone(&shutdown)) {  // 若 tray::spawn(url.clone(), Arc::clone(&state), 失败，取出错误 e
            log::warn!("Failed to create tray icon: {e}");                          // 调用 log::warn!（log::warn!）
        }                                                                           // 当前代码块结束
    }                                                                               // 当前代码块结束

    let listener = tokio::net::TcpListener::bind(addr).await.expect("failed to bind");  // 声明 listener（listener）：调用 tokio::net::TcpListener::bind（tokio::net::TcpListener::bind）
    let actual_url = format!(                                                       // 声明 actual_url（actual网址）：格式化生成字符串
        "http://127.0.0.1:{}",                                                      // 字符串字面量条目
        listener.local_addr().map(|a| a.port()).unwrap_or(args.port)                // 调用 listener.local_addr 处理结果
    );                                                                              // 参数/表达式列表结束
    log::info!("WinRazer desktop listening on {actual_url}");                       // 调用 log::info!（log::info!）
    // Manual launch always opens the desktop window; only background/tray          // 手动 launch always opens 桌面 窗口 仅 背景/托盘
    // startup (`--tray` or `--no-browser`) keeps it hidden in the taskbar.         // 开机启动 (`--tray` 或 `--no-browser`) 保持 它 隐藏 在 任务栏
    let show_on_start = !args.no_browser && !args.tray;                             // 声明 show_on_start（showonstart）：!args.no_browser && !args.tray
    let _ = ready_tx.send((actual_url, show_on_start));                             // 声明 _（_）：调用 send（send）

    let shutdown_wait = Arc::clone(&shutdown);                                      // 声明 shutdown_wait（shutdownwait）：调用 Arc::clone（Arc::clone）
    axum::serve(listener, app)                                                      // 调用 axum::serve（axum::serve）
        .with_graceful_shutdown(async move {                                        // 调用 .with_graceful_shutdown（withgracefulshutdown）
            loop {                                                                  // 无限循环，等待内部条件退出
                if shutdown_wait.load(std::sync::atomic::Ordering::Relaxed) {       // 若 shutdown_wait.load(std::sync::atomic::Ordering::Relaxe 成立
                    break;                                                          // 跳出当前循环
                }                                                                   // 当前代码块结束
                tokio::time::sleep(std::time::Duration::from_millis(200)).await;    // 调用 tokio::time::sleep（tokio::time::sleep）
            }                                                                       // 当前代码块结束
        })                                                                          // 当前代码块结束
        .await                                                                      // 异步等待该 Future 完成
        .expect("server error");                                                    // expect：取出内部值，失败则报错
    shutdown.store(true, std::sync::atomic::Ordering::Relaxed);                     // 调用 shutdown.store 处理结果
}                                                                                   // 当前代码块结束
